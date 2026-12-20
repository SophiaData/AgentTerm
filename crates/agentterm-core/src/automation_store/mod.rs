//! SQLite-backed automation store.
//!
//! The repository implementation is split by domain: schema, leases, approvals,
//! interjections, runtime telemetry and thread handoff. Shared row mappers,
//! bot-comm helpers and the workflow state machine live here; every module
//! extends the single SqliteBoardRepository type without changing its public
//! signatures or the SQLite schema.
#![allow(unused_imports)]
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::types::Value as SqlValue;
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior, params, params_from_iter,
};

use crate::automation::{
    ApprovalAction, ApprovalActionRequest, ApprovalDecisionRequest, ApprovalDecisionResult,
    ApprovalRequestResult, ApprovalStatus, BotComm, BotCommDeliveryStatus, BotCommEdgeType,
    BotCommPolicy, BotCommPolicyUpdate, BotCommsQuery, BotCommsSnapshot, CoderResult, InboxItem,
    InboxItemKind, InboxSnapshot, InterjectionMode, LeaseOwnerRole, MAX_INITIAL_INSTRUCTION_CHARS,
    MAX_TURNS_HARD_LIMIT, MAX_WALL_SECS_HARD_LIMIT, ProviderRateLimit, ProviderRateLimitReport,
    RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS, RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS, ReviewerResult,
    RuntimeStatus, RuntimeWorkerSlot, ThreadCheckpoint, ThreadHandoff, ThreadHandoffList,
    ThreadHandoffQuery, ThreadHandoffRequest, WorkflowDispatch, WorkflowDispatchResult,
    WorkflowInterjectRequest, WorkflowInterjectResult, WorkflowInterjection, WorkflowRun,
    WorkflowRunStatus, WorkflowTransitionResult, WorktreeLease, WorktreeLeaseRequest,
    high_risk_action_type, redact_sensitive_text,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};

const DEFAULT_COMM_LIMIT: u32 = 200;
const MAX_COMM_LIMIT: u32 = 500;

mod approvals;
mod handoff;
mod interjections;
mod leases;
mod runtime;
mod schema;
#[cfg(test)]
mod tests;

use approvals::*;
use handoff::*;
use interjections::*;
use leases::*;
use runtime::*;
pub(crate) use schema::create_automation_schema;

fn write_transaction(connection: &mut Connection) -> Result<Transaction<'_>, RepositoryError> {
    Ok(connection.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

impl SqliteBoardRepository {
    fn connection_guard(&self) -> Result<std::sync::MutexGuard<'_, Connection>, RepositoryError> {
        self.connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))
    }

    /// Dispatch without a global worker cap. Callers that enforce a cap must
    /// use `dispatch_workflow_with_limit` so the count and the insert share one
    /// transaction.
    pub fn dispatch_workflow(
        &self,
        request: &WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_workflow_with_limit(request, usize::MAX)
    }

    /// Dispatch a workflow run while enforcing the global RUNNING cap in the
    /// same IMMEDIATE transaction as the insert. The earlier separate
    /// count-then-dispatch pair released the connection between the two reads,
    /// so a second dispatcher could pass the cap in that window.
    pub fn dispatch_workflow_with_limit(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        if !(1..=12).contains(&request.budgets.max_loops)
            || request.budgets.max_turns == 0
            || request.budgets.max_turns > MAX_TURNS_HARD_LIMIT
            || request.budgets.max_wall_secs == 0
            || request.budgets.max_wall_secs > MAX_WALL_SECS_HARD_LIMIT
        {
            return Err(RepositoryError::Invalid(format!(
                "max_loops 必须在 1 到 12 之间，max_turns 必须在 1 到 {MAX_TURNS_HARD_LIMIT} 之间，max_wall_secs 必须在 1 到 {MAX_WALL_SECS_HARD_LIMIT} 之间"
            )));
        }
        let initial_instruction = request
            .initial_instruction
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if initial_instruction
            .is_some_and(|text| text.chars().count() > MAX_INITIAL_INSTRUCTION_CHARS)
        {
            return Err(RepositoryError::Invalid(format!(
                "initial_instruction 不能超过 {MAX_INITIAL_INSTRUCTION_CHARS} 个字符"
            )));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_active_run_for_issue(&tx, &request.issue_id)? {
            let lease = read_lease_for_run(&tx, &existing.id)?
                .ok_or_else(|| RepositoryError::Invalid("活跃运行缺少 Worktree 租约".into()))?;
            return Ok(WorkflowDispatchResult {
                run: existing,
                lease,
                created: false,
                comms: Vec::new(),
            });
        }
        // Counted inside the same transaction as the insert below. An active
        // run of this issue was returned above, so the cap never blocks an
        // idempotent retry; a new run must fit under the global cap.
        let running: i64 = tx.query_row(
            "SELECT COUNT(*) FROM workflow_runs WHERE status = 'RUNNING'",
            [],
            |row| row.get(0),
        )?;
        if usize::try_from(running.max(0)).unwrap_or(usize::MAX) >= max_workers {
            return Err(RepositoryError::Limit(
                "活跃 Coder 已达到全局并发上限".into(),
            ));
        }
        let worktree_task = tx
            .query_row(
                "SELECT task_id FROM worktrees WHERE id = ?1 AND archived = 0",
                params![request.worktree_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("Worktree 不存在或已归档".into()))?;
        if worktree_task != request.task_id {
            return Err(RepositoryError::Invalid("Worktree 与任务绑定不一致".into()));
        }
        let run_id = if request.run_id.trim().is_empty() {
            format!(
                "run-{:016x}-{:x}",
                stable_hash(&request.issue_id),
                request.now
            )
        } else {
            request.run_id.clone()
        };
        validate_nonempty(&run_id, "run_id")?;
        tx.execute(
            "INSERT INTO workflow_runs
                (id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                 current_turns, max_turns, max_wall_secs, started_at, updated_at,
                 last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                 decision_repair_attempts)
             VALUES (?1, ?2, ?3, ?4, 'RUNNING', 1, ?5, 0, ?6, ?7, ?8, ?8,
                     NULL, NULL, 0, 0, 0)",
            params![
                run_id,
                request.issue_id,
                request.task_id,
                request.worktree_id,
                request.budgets.max_loops,
                request.budgets.max_turns,
                request.budgets.max_wall_secs,
                request.now,
            ],
        )?;
        let lease = upsert_lease(
            &tx,
            &WorktreeLeaseRequest {
                worktree_id: request.worktree_id.clone(),
                issue_id: request.issue_id.clone(),
                run_id: run_id.clone(),
                owner_role: LeaseOwnerRole::Coder,
                daemon_instance_id: request.daemon_instance_id.clone(),
                child_pid: request.child_pid,
                child_start_ts: request.child_start_ts,
                now: request.now,
            },
        )?;
        let mut dispatch_payload = serde_json::json!({
            "kind": "dispatch",
            "taskId": request.task_id,
            "worktreeId": request.worktree_id
        });
        if let Some(instruction) = initial_instruction {
            dispatch_payload["initialInstruction"] =
                serde_json::Value::String(instruction.to_owned());
        }
        let comm = insert_bot_comm(
            &tx,
            BotComm {
                comm_id: format!("comm-{:016x}", stable_hash(&format!("dispatch:{run_id}"))),
                run_id: run_id.clone(),
                issue_id: request.issue_id.clone(),
                from_actor: "SYSTEM".into(),
                to_actor: "CODER".into(),
                edge_type: BotCommEdgeType::Handoff,
                loop_index: 1,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("dispatch:{run_id}:loop:1"),
                payload_json: dispatch_payload.to_string(),
                created_at: request.now,
                delivered_at: Some(request.now),
            },
        )?
        .0;
        let mut run = read_run(&tx, &run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if comm.delivery_status == BotCommDeliveryStatus::BlockedPolicy {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some("POLICY_BLOCKED".into());
            run.updated_at = request.now;
            update_run(&tx, &run)?;
            tx.execute(
                "DELETE FROM worktree_leases
                 WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![request.worktree_id, run.id, lease.lease_epoch],
            )?;
        }
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowDispatchResult {
            run,
            lease,
            created: true,
            comms: vec![comm],
        })
    }

    pub fn pause_workflow(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_transition(run_id, lease_epoch, reason, now, false)
    }

    /// Pause a still-Running run on behalf of the drive loop. The operator
    /// `pause_workflow` is also the retry path that releases a lease retained
    /// after a Worker termination failure; the drive loop must never take that
    /// path once the run was paused outside its control. This variant checks
    /// `run.status == Running` inside the same transaction and refuses to
    /// release the retained lease otherwise.
    pub fn pause_running_workflow(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_transition(run_id, lease_epoch, reason, now, true)
    }

    fn pause_workflow_transition(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
        require_running: bool,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if require_running {
            ensure_run_running(&run, "暂停该工作流运行")?;
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = validate_lease(&tx, &worktree_id, run_id, lease_epoch, now, None)?;
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run.id, lease.lease_epoch],
        )?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    /// Pause the run while keeping its worktree lease held. Used when a Worker
    /// could not be reliably terminated: the old process may still be writing,
    /// so the lease stays with the current epoch and keeps blocking a second
    /// writer until a retry of `workflow.pause` terminates the Worker and
    /// releases it.
    pub fn pause_workflow_keeping_lease(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_keeping_lease_transition(run_id, lease_epoch, reason, now, false)
    }

    /// Operator-retry variant of `pause_workflow_keeping_lease` that also
    /// accepts an already expired lease. A failed Worker termination must still
    /// leave the run Paused, and the lease row must stay (not be released) so
    /// the operator keeps seeing the retained-lease warning until a later retry
    /// terminates the old Worker and releases the lease.
    pub fn pause_expired_workflow_keeping_lease(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_keeping_lease_transition(run_id, lease_epoch, reason, now, true)
    }

    fn pause_workflow_keeping_lease_transition(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
        allow_expired: bool,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = if allow_expired {
            read_lease_for_run_epoch(&tx, &worktree_id, run_id, lease_epoch)?
        } else {
            validate_lease(&tx, &worktree_id, run_id, lease_epoch, now, None)?
        };
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause-keep-lease:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason,
                    "leaseRetained": true
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    /// Operator retry for a retained lease that has already expired: the
    /// Workers were terminated, so the run may be paused and the stale lease
    /// row released. A missing row, a mismatched epoch or a lease now owned by
    /// another run is `StaleLease` (`ERR_STALE_LEASE`).
    pub fn pause_expired_workflow_and_release(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = read_lease_for_run_epoch(&tx, &worktree_id, run_id, lease_epoch)?;
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        tx.execute(
            "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![lease.worktree_id, run_id, lease_epoch],
        )?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason,
                    "leaseReleased": true
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    pub fn record_coder_result(
        &self,
        result: &CoderResult,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(&result.run_id, "run_id")?;
        validate_nonempty(&result.thread_id, "thread_id")?;
        validate_nonempty(&result.commit_sha, "commit_sha")?;
        validate_nonempty(&result.diff_sha, "diff_sha")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, &result.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let mut lease = validate_lease(
            &tx,
            &worktree_id,
            &run.id,
            result.lease_epoch,
            result.now,
            Some(LeaseOwnerRole::Coder),
        )?;
        ensure_run_running(&run, "记录旧 Coder 的结果")?;
        run.current_turns = run.current_turns.saturating_add(1);
        run.consecutive_nonzero_exits = if result.exit_code == 0 {
            0
        } else {
            run.consecutive_nonzero_exits.saturating_add(1)
        };
        let previous_diff = run.last_diff_sha.clone();
        run.last_diff_sha = Some(result.diff_sha.clone());
        run.noop_diff_count = if previous_diff.as_deref() == Some(result.diff_sha.as_str()) {
            run.noop_diff_count.saturating_add(1)
        } else {
            1
        };
        let checkpoint = ThreadCheckpoint {
            checkpoint_id: format!("cp-{}-{}-{}", run.id, run.current_loop, run.current_turns),
            thread_id: result.thread_id.clone(),
            run_id: run.id.clone(),
            turn_index: run.current_turns,
            loop_index: run.current_loop,
            git_ref: format!(
                "refs/agentterm/checkpoints/{}/loop-{}",
                result.thread_id, run.current_loop
            ),
            commit_sha: result.commit_sha.clone(),
            base_sha: result.base_sha.clone(),
            diff_sha: result.diff_sha.clone(),
            created_at: result.now,
        };
        run.decision_repair_attempts = 0;
        tx.execute(
            "INSERT OR IGNORE INTO thread_checkpoints
                (checkpoint_id, thread_id, run_id, turn_index, loop_index, git_ref,
                 commit_sha, base_sha, diff_sha, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                checkpoint.checkpoint_id,
                checkpoint.thread_id,
                checkpoint.run_id,
                checkpoint.turn_index,
                checkpoint.loop_index,
                checkpoint.git_ref,
                checkpoint.commit_sha,
                checkpoint.base_sha,
                checkpoint.diff_sha,
                checkpoint.created_at,
            ],
        )?;
        let circuit = circuit_reason(&run, result.now);
        if let Some(reason) = circuit {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some(reason.clone());
            run.updated_at = result.now;
            update_run(&tx, &run)?;
            tx.execute(
                "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![worktree_id, run.id, lease.lease_epoch],
            )?;
            let comm = insert_bot_comm(
                &tx,
                system_comm(
                    &run,
                    "HUMAN",
                    &format!("circuit:{reason}:{}:{}", run.id, run.current_loop),
                    serde_json::json!({
                        "kind": "circuit_breaker",
                        "reason": reason,
                        "loopIndex": run.current_loop,
                        "turns": run.current_turns,
                        "exitCode": result.exit_code,
                        "stderrTail": result.stderr_tail
                    }),
                    result.now,
                ),
            )?
            .0;
            bump_revision(&tx)?;
            tx.commit()?;
            return Ok(WorkflowTransitionResult {
                run,
                lease,
                checkpoint: Some(checkpoint),
                comms: vec![comm],
                circuit_breaker: Some(reason),
            });
        }
        update_run(&tx, &run)?;
        let (comm, _) = insert_bot_comm(
            &tx,
            BotComm {
                comm_id: String::new(),
                run_id: run.id.clone(),
                issue_id: run.issue_id.clone(),
                from_actor: "CODER".into(),
                to_actor: "REVIEWER_SNAPSHOT".into(),
                edge_type: BotCommEdgeType::ReviewLoop,
                loop_index: run.current_loop,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("coder->reviewer:{}:{}", run.id, run.current_loop),
                payload_json: serde_json::json!({
                    "kind": "review_request",
                    "checkpoint": checkpoint.git_ref,
                    "diffSha": result.diff_sha,
                    "exitCode": result.exit_code,
                    "stderrTail": result.stderr_tail
                })
                .to_string(),
                created_at: result.now,
                delivered_at: Some(result.now),
            },
        )?;
        if comm.delivery_status == BotCommDeliveryStatus::BlockedPolicy {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some("POLICY_BLOCKED".into());
            run.updated_at = result.now;
            update_run(&tx, &run)?;
            tx.execute(
                "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![worktree_id, run.id, lease.lease_epoch],
            )?;
            bump_revision(&tx)?;
            tx.commit()?;
            return Ok(WorkflowTransitionResult {
                run,
                lease,
                checkpoint: Some(checkpoint),
                comms: vec![comm],
                circuit_breaker: Some("POLICY_BLOCKED".into()),
            });
        }
        lease.lease_epoch = lease.lease_epoch.saturating_add(1);
        lease.owner_role = LeaseOwnerRole::ReviewerSnapshot;
        lease.child_pid = None;
        lease.child_start_ts = None;
        lease.heartbeat_at = result.now;
        lease.expires_at = result.now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: Some(checkpoint),
            comms: vec![comm],
            circuit_breaker: None,
        })
    }

    pub fn record_reviewer_decision(
        &self,
        result: &ReviewerResult,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(&result.run_id, "run_id")?;
        validate_nonempty(&result.summary, "summary")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, &result.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let mut lease = validate_lease(
            &tx,
            &worktree_id,
            &run.id,
            result.lease_epoch,
            result.now,
            Some(LeaseOwnerRole::ReviewerSnapshot),
        )?;
        ensure_run_running(&run, "记录旧 Reviewer 的决定")?;
        let mut comms = Vec::new();
        let mut circuit_breaker = None;
        match result.decision {
            crate::automation::ReviewDecision::Approve => {
                run.status = WorkflowRunStatus::Done;
                run.pause_reason = None;
                run.updated_at = result.now;
                update_run(&tx, &run)?;
                let comm = insert_bot_comm(
                    &tx,
                    system_comm(
                        &run,
                        "HUMAN",
                        &format!("approved:{}:{}", run.id, run.current_loop),
                        serde_json::json!({
                            "kind": "review_approved",
                            "summary": result.summary
                        }),
                        result.now,
                    ),
                )?
                .0;
                comms.push(comm);
                tx.execute(
                    "DELETE FROM worktree_leases
                     WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                    params![worktree_id, run.id, lease.lease_epoch],
                )?;
            }
            crate::automation::ReviewDecision::BlockedNeedsHuman => {
                run.status = WorkflowRunStatus::WaitingApproval;
                run.pause_reason = Some("BLOCKED_NEEDS_HUMAN".into());
                run.updated_at = result.now;
                update_run(&tx, &run)?;
                lease.lease_epoch = lease.lease_epoch.saturating_add(1);
                lease.owner_role = LeaseOwnerRole::Human;
                lease.child_pid = None;
                lease.child_start_ts = None;
                lease.heartbeat_at = result.now;
                lease.expires_at = result.now.saturating_add(30_000);
                replace_lease(&tx, &lease)?;
                let comm = insert_bot_comm(
                    &tx,
                    system_comm(
                        &run,
                        "HUMAN",
                        &format!("human-gate:{}:{}", run.id, run.current_loop),
                        serde_json::json!({
                            "kind": "needs_human",
                            "summary": result.summary
                        }),
                        result.now,
                    ),
                )?
                .0;
                comms.push(comm);
            }
            crate::automation::ReviewDecision::RequestChanges => {
                let circuit = if result.now.saturating_sub(run.started_at)
                    > run.max_wall_secs.saturating_mul(1_000)
                {
                    Some("MAX_WALL_SECS")
                } else if run.current_turns >= run.max_turns {
                    Some("MAX_TURNS")
                } else if run.current_loop >= run.max_loops {
                    Some("MAX_LOOPS")
                } else {
                    None
                };
                if let Some(reason) = circuit {
                    run.status = WorkflowRunStatus::Paused;
                    run.pause_reason = Some(reason.into());
                    run.updated_at = result.now;
                    update_run(&tx, &run)?;
                    circuit_breaker = Some(reason.into());
                    let comm = insert_bot_comm(
                        &tx,
                        system_comm(
                            &run,
                            "HUMAN",
                            &format!("budget:{reason}:{}:{}", run.id, run.current_loop),
                            serde_json::json!({
                                "kind": "circuit_breaker",
                                "reason": reason,
                                "loopIndex": run.current_loop
                            }),
                            result.now,
                        ),
                    )?
                    .0;
                    comms.push(comm);
                    tx.execute(
                        "DELETE FROM worktree_leases
                         WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                        params![worktree_id, run.id, lease.lease_epoch],
                    )?;
                } else {
                    let (comm, _) = insert_bot_comm(
                        &tx,
                        BotComm {
                            comm_id: String::new(),
                            run_id: run.id.clone(),
                            issue_id: run.issue_id.clone(),
                            from_actor: "REVIEWER_SNAPSHOT".into(),
                            to_actor: "CODER".into(),
                            edge_type: BotCommEdgeType::ReviewLoop,
                            loop_index: run.current_loop,
                            delivery_status: BotCommDeliveryStatus::Delivered,
                            idempotency_key: format!(
                                "reviewer->coder:{}:{}",
                                run.id, run.current_loop
                            ),
                            payload_json: serde_json::json!({
                                "kind": "request_changes",
                                "summary": result.summary
                            })
                            .to_string(),
                            created_at: result.now,
                            delivered_at: Some(result.now),
                        },
                    )?;
                    if comm.delivery_status == BotCommDeliveryStatus::BlockedPolicy {
                        run.status = WorkflowRunStatus::Paused;
                        run.pause_reason = Some("POLICY_BLOCKED".into());
                        run.updated_at = result.now;
                        update_run(&tx, &run)?;
                        circuit_breaker = Some("POLICY_BLOCKED".into());
                        tx.execute(
                            "DELETE FROM worktree_leases
                             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                            params![worktree_id, run.id, lease.lease_epoch],
                        )?;
                    } else {
                        run.current_loop = run.current_loop.saturating_add(1);
                        run.updated_at = result.now;
                        update_run(&tx, &run)?;
                        lease.lease_epoch = lease.lease_epoch.saturating_add(1);
                        lease.owner_role = LeaseOwnerRole::Coder;
                        lease.child_pid = None;
                        lease.child_start_ts = None;
                        lease.heartbeat_at = result.now;
                        lease.expires_at = result.now.saturating_add(30_000);
                        replace_lease(&tx, &lease)?;
                    }
                    comms.push(comm);
                }
            }
        }
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms,
            circuit_breaker,
        })
    }

    pub fn record_invalid_reviewer_output(
        &self,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.record_invalid_reviewer_output_with_diagnostic(run_id, lease_epoch, now, "")
    }

    pub fn record_invalid_reviewer_output_with_diagnostic(
        &self,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
        diagnostic: &str,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = validate_lease(
            &tx,
            &worktree_id,
            run_id,
            lease_epoch,
            now,
            Some(LeaseOwnerRole::ReviewerSnapshot),
        )?;
        ensure_run_running(&run, "记录旧 Reviewer 的无效输出")?;
        run.decision_repair_attempts = run.decision_repair_attempts.saturating_add(1);
        let circuit = if run.decision_repair_attempts >= 2 {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some("INVALID_REVIEW_DECISION".into());
            Some("INVALID_REVIEW_DECISION")
        } else {
            None
        };
        run.updated_at = now;
        update_run(&tx, &run)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "REVIEWER_SNAPSHOT",
                &format!("invalid-review:{}:{}", run.id, run.decision_repair_attempts),
                serde_json::json!({
                    "kind": "decision_repair",
                    "attempt": run.decision_repair_attempts,
                    "diagnostic": diagnostic
                }),
                now,
            ),
        )?
        .0;
        if circuit.is_some() {
            tx.execute(
                "DELETE FROM worktree_leases
                 WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![worktree_id, run_id, lease.lease_epoch],
            )?;
        }
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: circuit.map(str::to_owned),
        })
    }

    pub fn set_bot_comm_policy(
        &self,
        update: &BotCommPolicyUpdate,
    ) -> Result<BotCommPolicy, RepositoryError> {
        validate_nonempty(&update.from_role, "from_role")?;
        validate_nonempty(&update.to_role, "to_role")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        tx.execute(
            "INSERT INTO bot_comm_policies
                (from_role, to_role, edge_type, allowed, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(from_role, to_role, edge_type)
             DO UPDATE SET allowed = excluded.allowed, updated_at = excluded.updated_at",
            params![
                update.from_role,
                update.to_role,
                update.edge_type.as_str(),
                update.allowed,
                update.now,
            ],
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(BotCommPolicy {
            from_role: update.from_role.clone(),
            to_role: update.to_role.clone(),
            edge_type: update.edge_type,
            allowed: update.allowed,
            updated_at: update.now,
        })
    }

    pub fn route_bot_comm(&self, comm: &BotComm) -> Result<BotComm, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let (comm, created) = insert_bot_comm(&tx, comm.clone())?;
        if created {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(comm)
    }

    /// Full-store preconditions for `workflow.dispatch`: how many runs are
    /// currently RUNNING across all rows, and whether `issue_id` already has an
    /// active run (QUEUED / RUNNING / WAITING_APPROVAL). `list_bot_comms` is
    /// bounded to the newest rows for display, so dispatch decisions must not
    /// read its truncated snapshot.
    pub fn workflow_dispatch_counts(
        &self,
        issue_id: &str,
    ) -> Result<(usize, bool), RepositoryError> {
        validate_nonempty(issue_id, "issue_id")?;
        let connection = self.connection_guard()?;
        let running: i64 = connection.query_row(
            "SELECT COUNT(*) FROM workflow_runs WHERE status = 'RUNNING'",
            [],
            |row| row.get(0),
        )?;
        let running = usize::try_from(running.max(0)).unwrap_or(usize::MAX);
        let already_active = read_active_run_for_issue(&connection, issue_id)?.is_some();
        Ok((running, already_active))
    }

    pub fn list_bot_comms(
        &self,
        query: &BotCommsQuery,
    ) -> Result<BotCommsSnapshot, RepositoryError> {
        let connection = self.connection_guard()?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_COMM_LIMIT)
            .clamp(1, MAX_COMM_LIMIT);
        // `limit` caps the comms page; `runs` gets its own window so a caller
        // can ask for only active runs without pulling a large comms page.
        // Without an explicit `run_limit` the historical same-cap behaviour
        // is kept.
        let run_limit = query.run_limit.unwrap_or(limit).clamp(1, MAX_COMM_LIMIT);
        let mut sql = String::from(
            "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                    loop_index, delivery_status, idempotency_key, payload_json,
                    created_at, delivered_at
             FROM bot_comms",
        );
        let mut clauses = Vec::new();
        let mut values = Vec::<SqlValue>::new();
        if let Some(run_id) = &query.run_id {
            clauses.push("run_id = ?");
            values.push(SqlValue::Text(run_id.clone()));
        }
        if let Some(issue_id) = &query.issue_id {
            clauses.push("issue_id = ?");
            values.push(SqlValue::Text(issue_id.clone()));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY created_at DESC, comm_id DESC LIMIT ?");
        values.push(SqlValue::Integer(limit as i64));
        let mut statement = connection.prepare(&sql)?;
        let comms = statement
            .query_map(params_from_iter(values), read_comm)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut policy_statement = connection.prepare(
            "SELECT from_role, to_role, edge_type, allowed, updated_at
             FROM bot_comm_policies ORDER BY from_role, to_role, edge_type",
        )?;
        let policies = policy_statement
            .query_map([], |row| {
                Ok(BotCommPolicy {
                    from_role: row.get(0)?,
                    to_role: row.get(1)?,
                    edge_type: parse_edge(&row.get::<_, String>(2)?)?,
                    allowed: row.get::<_, i64>(3)? != 0,
                    updated_at: row.get(4)?,
                })
            })
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
        let mut run_sql = String::from(
            "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                    current_turns, max_turns, max_wall_secs, started_at, updated_at,
                    last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                    decision_repair_attempts
             FROM workflow_runs",
        );
        let mut run_values = Vec::<SqlValue>::new();
        let mut run_clauses = Vec::new();
        if let Some(run_id) = &query.run_id {
            run_clauses.push("id = ?");
            run_values.push(SqlValue::Text(run_id.clone()));
        }
        if let Some(issue_id) = &query.issue_id {
            run_clauses.push("issue_id = ?");
            run_values.push(SqlValue::Text(issue_id.clone()));
        }
        if let Some(run_status) = query.run_status {
            run_clauses.push("status = ?");
            run_values.push(SqlValue::Text(run_status.as_str().into()));
        }
        if let Some(worktree_id) = &query.worktree_id {
            run_clauses.push("worktree_id = ?");
            run_values.push(SqlValue::Text(worktree_id.clone()));
        }
        if !run_clauses.is_empty() {
            run_sql.push_str(" WHERE ");
            run_sql.push_str(&run_clauses.join(" AND "));
        }
        run_sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");
        run_values.push(SqlValue::Integer(run_limit.saturating_add(1) as i64));
        let mut run_statement = connection.prepare(&run_sql)?;
        let runs = run_statement
            .query_map(params_from_iter(run_values), read_run_row)?
            .collect::<Result<Vec<_>, _>>()?;
        let runs_truncated = runs.len() > run_limit as usize;
        let runs = runs
            .into_iter()
            .take(run_limit as usize)
            .collect::<Vec<_>>();
        let mut lease_sql = String::from(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at FROM worktree_leases",
        );
        let mut lease_values = Vec::<SqlValue>::new();
        let mut lease_clauses = Vec::new();
        if let Some(run_id) = &query.run_id {
            lease_clauses.push("run_id = ?");
            lease_values.push(SqlValue::Text(run_id.clone()));
        }
        if let Some(issue_id) = &query.issue_id {
            lease_clauses.push("issue_id = ?");
            lease_values.push(SqlValue::Text(issue_id.clone()));
        }
        if let Some(worktree_id) = &query.worktree_id {
            lease_clauses.push("worktree_id = ?");
            lease_values.push(SqlValue::Text(worktree_id.clone()));
        }
        if !lease_clauses.is_empty() {
            lease_sql.push_str(" WHERE ");
            lease_sql.push_str(&lease_clauses.join(" AND "));
        }
        lease_sql.push_str(" ORDER BY acquired_at DESC, worktree_id");
        let mut lease_statement = connection.prepare(&lease_sql)?;
        let leases = lease_statement
            .query_map(params_from_iter(lease_values), read_lease_row)?
            .collect::<Result<Vec<_>, _>>()?;
        let revision = connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = 'board_revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64;
        Ok(BotCommsSnapshot {
            revision,
            seq: 0,
            comms,
            policies,
            runs,
            runs_truncated,
            leases,
        })
    }
}

fn circuit_reason(run: &WorkflowRun, now: u64) -> Option<String> {
    if now.saturating_sub(run.started_at) > run.max_wall_secs.saturating_mul(1000) {
        return Some("MAX_WALL_SECS".into());
    }
    if run.current_turns >= run.max_turns {
        return Some("MAX_TURNS".into());
    }
    if run.consecutive_nonzero_exits >= 2 {
        return Some("NONZERO_EXIT".into());
    }
    if run.noop_diff_count >= 2 {
        return Some("NOOP_DIFF".into());
    }
    None
}

/// A lease epoch alone is not permission to advance a run: a pause that kept
/// its lease (WORKER_TERMINATION_FAILED) still owns the same epoch, so an old
/// drive loop could otherwise append a coder result, bump the epoch and escape
/// the paused state. Every result-recording transition requires Running.
fn ensure_run_running(run: &WorkflowRun, action: &str) -> Result<(), RepositoryError> {
    if run.status == WorkflowRunStatus::Running {
        Ok(())
    } else {
        Err(RepositoryError::Conflict(format!(
            "工作流运行当前状态为 {}，已拒绝{action}",
            run.status.as_str()
        )))
    }
}

fn read_run(connection: &Connection, run_id: &str) -> Result<Option<WorkflowRun>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                    current_turns, max_turns, max_wall_secs, started_at, updated_at,
                    last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                    decision_repair_attempts
             FROM workflow_runs WHERE id = ?1",
            params![run_id],
            read_run_row,
        )
        .optional()?)
}

fn read_active_run_for_issue(
    connection: &Connection,
    issue_id: &str,
) -> Result<Option<WorkflowRun>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                    current_turns, max_turns, max_wall_secs, started_at, updated_at,
                    last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                    decision_repair_attempts
             FROM workflow_runs
             WHERE issue_id = ?1
               AND status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
             LIMIT 1",
            params![issue_id],
            read_run_row,
        )
        .optional()?)
}

fn read_run_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowRun> {
    Ok(WorkflowRun {
        id: row.get(0)?,
        issue_id: row.get(1)?,
        task_id: row.get(2)?,
        worktree_id: row.get(3)?,
        status: WorkflowRunStatus::parse(&row.get::<_, String>(4)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        current_loop: row.get(5)?,
        max_loops: row.get(6)?,
        current_turns: row.get(7)?,
        max_turns: row.get(8)?,
        max_wall_secs: row.get(9)?,
        started_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_diff_sha: row.get(12)?,
        pause_reason: row.get(13)?,
        consecutive_nonzero_exits: row.get(14)?,
        noop_diff_count: row.get(15)?,
        decision_repair_attempts: row.get(16)?,
    })
}

fn current_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn update_run(tx: &Transaction<'_>, run: &WorkflowRun) -> Result<(), RepositoryError> {
    tx.execute(
        "UPDATE workflow_runs SET
            worktree_id = ?2, status = ?3, current_loop = ?4, max_loops = ?5,
            current_turns = ?6, max_turns = ?7, max_wall_secs = ?8, updated_at = ?9,
            last_diff_sha = ?10, pause_reason = ?11, consecutive_nonzero_exits = ?12,
            noop_diff_count = ?13, decision_repair_attempts = ?14
         WHERE id = ?1",
        params![
            run.id,
            run.worktree_id,
            run.status.as_str(),
            run.current_loop,
            run.max_loops,
            run.current_turns,
            run.max_turns,
            run.max_wall_secs,
            run.updated_at,
            run.last_diff_sha,
            run.pause_reason,
            run.consecutive_nonzero_exits,
            run.noop_diff_count,
            run.decision_repair_attempts,
        ],
    )?;
    Ok(())
}

fn insert_bot_comm(
    tx: &Transaction<'_>,
    mut comm: BotComm,
) -> Result<(BotComm, bool), RepositoryError> {
    if let Some(existing) = tx
        .query_row(
            "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                    loop_index, delivery_status, idempotency_key, payload_json,
                    created_at, delivered_at
             FROM bot_comms WHERE idempotency_key = ?1",
            params![comm.idempotency_key],
            read_comm,
        )
        .optional()?
    {
        return Ok((existing, false));
    }
    validate_nonempty(&comm.idempotency_key, "idempotency_key")?;
    if comm.comm_id.trim().is_empty() {
        comm.comm_id = format!(
            "comm-{:016x}",
            stable_hash(&format!("{}:{}", comm.idempotency_key, comm.created_at))
        );
    }
    comm.payload_json = sanitize_payload_json(&comm.payload_json)?;
    let allowed = comm.edge_type == BotCommEdgeType::System
        || tx
            .query_row(
                "SELECT allowed FROM bot_comm_policies
                 WHERE from_role = ?1 AND to_role = ?2 AND edge_type = ?3",
                params![comm.from_actor, comm.to_actor, comm.edge_type.as_str()],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_none_or(|value| value != 0);
    if !allowed {
        comm.delivery_status = BotCommDeliveryStatus::BlockedPolicy;
        comm.delivered_at = None;
    } else {
        comm.delivery_status = BotCommDeliveryStatus::Delivered;
        comm.delivered_at = Some(comm.created_at);
    }
    tx.execute(
        "INSERT INTO bot_comms
            (comm_id, run_id, issue_id, from_actor, to_actor, edge_type, loop_index,
             delivery_status, idempotency_key, payload_json, created_at, delivered_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            comm.comm_id,
            comm.run_id,
            comm.issue_id,
            comm.from_actor,
            comm.to_actor,
            comm.edge_type.as_str(),
            comm.loop_index,
            comm.delivery_status.as_str(),
            comm.idempotency_key,
            comm.payload_json,
            comm.created_at,
            comm.delivered_at,
        ],
    )?;
    Ok((comm, true))
}

fn read_comm(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotComm> {
    Ok(BotComm {
        comm_id: row.get(0)?,
        run_id: row.get(1)?,
        issue_id: row.get(2)?,
        from_actor: row.get(3)?,
        to_actor: row.get(4)?,
        edge_type: parse_edge(&row.get::<_, String>(5)?)?,
        loop_index: row.get(6)?,
        delivery_status: BotCommDeliveryStatus::parse(&row.get::<_, String>(7)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        idempotency_key: row.get(8)?,
        payload_json: row.get(9)?,
        created_at: row.get(10)?,
        delivered_at: row.get(11)?,
    })
}

fn parse_edge(value: &str) -> rusqlite::Result<BotCommEdgeType> {
    BotCommEdgeType::parse(value).ok_or(rusqlite::Error::InvalidQuery)
}

fn system_comm(
    run: &WorkflowRun,
    to_actor: &str,
    key: &str,
    payload: serde_json::Value,
    now: u64,
) -> BotComm {
    BotComm {
        comm_id: String::new(),
        run_id: run.id.clone(),
        issue_id: run.issue_id.clone(),
        from_actor: "SYSTEM".into(),
        to_actor: to_actor.into(),
        edge_type: BotCommEdgeType::System,
        loop_index: run.current_loop,
        delivery_status: BotCommDeliveryStatus::Delivered,
        idempotency_key: key.into(),
        payload_json: payload.to_string(),
        created_at: now,
        delivered_at: Some(now),
    }
}

pub fn sanitize_payload_json(payload: &str) -> Result<String, RepositoryError> {
    let value: serde_json::Value = serde_json::from_str(payload)
        .unwrap_or_else(|_| serde_json::Value::String(payload.to_owned()));
    let sanitized = sanitize_json(value);
    Ok(sanitized.to_string())
}

fn sanitize_json(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::String(text) => serde_json::Value::String(strip_terminal_control(&text)),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sanitize_json).collect())
        }
        serde_json::Value::Object(entries) => serde_json::Value::Object(
            entries
                .into_iter()
                .map(|(key, value)| (strip_terminal_control(&key), sanitize_json(value)))
                .collect(),
        ),
        other => other,
    }
}

fn strip_terminal_control(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek().is_some_and(|next| *next == '[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            } else if chars.peek().is_some_and(|next| *next == ']') {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek().is_some_and(|end| *end == '\\') {
                        chars.next();
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') {
                output.push(' ');
            }
            continue;
        }
        output.push(ch);
    }
    output
}

fn bump_revision(tx: &Transaction<'_>) -> Result<u64, RepositoryError> {
    let current = tx
        .query_row(
            "SELECT value FROM repository_meta WHERE key = 'board_revision'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0);
    let next = current.saturating_add(1);
    tx.execute(
        "INSERT INTO repository_meta (key, value) VALUES ('board_revision', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![next],
    )?;
    Ok(next.max(0) as u64)
}

fn validate_nonempty(value: &str, name: &str) -> Result<(), RepositoryError> {
    if value.trim().is_empty() || value.len() > 512 || value.contains('\0') {
        return Err(RepositoryError::Invalid(format!("{name} 无效")));
    }
    Ok(())
}

fn stable_hash(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
