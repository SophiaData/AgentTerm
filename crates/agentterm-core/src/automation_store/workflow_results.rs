//! Recording Coder results, Reviewer decisions and invalid reviewer output
//! into the workflow state machine.

use super::bot_comms::{insert_bot_comm, system_comm};
use super::leases::{replace_lease, validate_lease};
use super::{
    bump_revision, circuit_reason, ensure_run_running, read_run, update_run, validate_nonempty,
    write_transaction,
};
use crate::automation::{
    BotComm, BotCommDeliveryStatus, BotCommEdgeType, CoderResult, LeaseOwnerRole, ReviewerResult,
    ThreadCheckpoint, WorkflowRunStatus, WorkflowTransitionResult,
};
use crate::repository::{RepositoryError, SqliteBoardRepository, TaskEvent, insert_event_tx};
use rusqlite::{OptionalExtension, params};

impl SqliteBoardRepository {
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
        let circuit = if result.exit_code != 0 {
            Some("CODER_NONZERO_EXIT".into())
        } else {
            circuit_reason(&run, result.now)
        };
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
                    "commitSha": result.commit_sha,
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

    pub fn workflow_verification_argv(&self, run_id: &str) -> Result<Vec<String>, RepositoryError> {
        let connection = self.connection_guard()?;
        let json: Option<String> = connection
            .query_row(
                "SELECT argv_json FROM workflow_verification_commands WHERE run_id = ?1",
                params![run_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(serde_json::from_str(json.as_deref().unwrap_or("[]"))?)
    }

    pub fn record_project_check(
        &self,
        run_id: &str,
        epoch: u64,
        commit_sha: &str,
        exit_code: i32,
        now: u64,
    ) -> Result<(), RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流不存在".into()))?;
        ensure_run_running(&run, "记录项目验收")?;
        let worktree_id = run
            .worktree_id
            .as_deref()
            .ok_or_else(|| RepositoryError::Invalid("缺少 Worktree".into()))?;
        validate_lease(
            &tx,
            worktree_id,
            run_id,
            epoch,
            now,
            Some(LeaseOwnerRole::ReviewerSnapshot),
        )?;
        let checkpoint_id: String = tx.query_row("SELECT checkpoint_id FROM thread_checkpoints WHERE run_id = ?1 AND commit_sha = ?2 AND turn_index = ?3", params![run_id, commit_sha, run.current_turns], |row| row.get(0))?;
        let argv_json: String = tx.query_row(
            "SELECT argv_json FROM workflow_verification_commands WHERE run_id = ?1",
            params![run_id],
            |row| row.get(0),
        )?;
        tx.execute("INSERT INTO project_check_results(checkpoint_id, argv_json, exit_code, checked_at) VALUES (?1, ?2, ?3, ?4)", params![checkpoint_id, argv_json, exit_code, now])?;
        insert_event_tx(&tx, &TaskEvent {
            id: None, task_id: run.task_id.clone(), worktree_id: run.worktree_id.clone(), attempt_id: None,
            kind: "ProjectVerification".into(),
            payload: serde_json::json!({"runId": run_id, "commitSha": commit_sha, "exitCode": exit_code, "passed": exit_code == 0}).to_string(),
            created_at: now,
        })?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Called by the native runtime only after deterministic Git verification.
    pub fn record_checkpoint_verification(
        &self,
        run_id: &str,
        epoch: u64,
        commit_sha: &str,
        now: u64,
    ) -> Result<(), RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流不存在".into()))?;
        ensure_run_running(&run, "记录检查证据")?;
        let worktree_id = run
            .worktree_id
            .as_deref()
            .ok_or_else(|| RepositoryError::Invalid("缺少 Worktree".into()))?;
        validate_lease(
            &tx,
            worktree_id,
            run_id,
            epoch,
            now,
            Some(LeaseOwnerRole::ReviewerSnapshot),
        )?;
        let checkpoint_id: String = tx.query_row(
            "SELECT checkpoint_id FROM thread_checkpoints WHERE run_id = ?1 AND loop_index = ?2 AND commit_sha = ?3 AND turn_index = ?4",
            params![run_id, run.current_loop, commit_sha, run.current_turns], |row| row.get(0),
        )?;
        super::require_project_check(&tx, run_id, &checkpoint_id)?;
        let inserted = tx.execute("INSERT OR IGNORE INTO checkpoint_verifications(checkpoint_id, checker_version, checked_at) VALUES (?1, 'git-checkpoint-v1', ?2)", params![checkpoint_id, now])?;
        if inserted != 0 {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(())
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
                let (commit_sha, checkpoint_id): (String, String) = tx.query_row(
                    "SELECT cp.commit_sha, cp.checkpoint_id FROM thread_checkpoints cp JOIN checkpoint_verifications v ON cp.checkpoint_id = v.checkpoint_id AND v.checker_version = 'git-checkpoint-v1' WHERE cp.run_id = ?1 AND cp.loop_index = ?2 AND cp.turn_index = ?3",
                    params![run.id, run.current_loop, run.current_turns], |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let script_required = super::require_project_check(&tx, &run.id, &checkpoint_id)?;
                // Reviewer approval is a checkpoint, not final task delivery.
                run.status = WorkflowRunStatus::WaitingApproval;
                run.pause_reason = Some("REVIEW_APPROVED_AWAITING_HUMAN".into());
                run.updated_at = result.now;
                update_run(&tx, &run)?;
                tx.execute(
                    "UPDATE tasks SET status = 'InReview', human_approved = 0, updated_at = ?2
                     WHERE id = ?1 AND NOT EXISTS (
                         SELECT 1 FROM workflow_parallel_groups g JOIN workflow_runs sibling
                           ON sibling.id IN (g.first_run_id, g.second_run_id)
                         WHERE g.task_id = ?1 AND g.released_at IS NULL AND (
                             sibling.status <> 'WAITING_APPROVAL' OR
                             COALESCE(sibling.pause_reason, '') <> 'REVIEW_APPROVED_AWAITING_HUMAN'
                         )
                     )",
                    params![run.task_id, result.now],
                )?;
                insert_event_tx(&tx, &TaskEvent {
                    id: None, task_id: run.task_id.clone(), worktree_id: Some(worktree_id.clone()), attempt_id: None,
                    kind: "ManagedReviewerApproved".into(),
                    payload: serde_json::json!({"runId": run.id, "commitSha": commit_sha, "summary": result.summary, "checkerVersion": "git-checkpoint-v1", "scriptRequired": script_required}).to_string(),
                    created_at: result.now,
                })?;
                let comm = insert_bot_comm(
                    &tx,
                    system_comm(
                        &run,
                        "HUMAN",
                        &format!("approved:{}:{}", run.id, run.current_loop),
                        serde_json::json!({
                            "kind": "review_approved",
                            "commitSha": commit_sha,
                            "summary": result.summary
                        }),
                        result.now,
                    ),
                )?
                .0;
                comms.push(comm);
                lease.lease_epoch = lease.lease_epoch.saturating_add(1);
                lease.owner_role = LeaseOwnerRole::Human;
                lease.child_pid = None;
                lease.child_start_ts = None;
                lease.heartbeat_at = result.now;
                lease.expires_at = result.now.saturating_add(30_000);
                replace_lease(&tx, &lease)?;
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
}
