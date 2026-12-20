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
    InboxItemKind, InboxSnapshot, InterjectionMode, LeaseOwnerRole, ProviderRateLimit,
    ProviderRateLimitReport, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS, RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS,
    ReviewerResult, RuntimeStatus, RuntimeWorkerSlot, ThreadCheckpoint, ThreadHandoff,
    ThreadHandoffList, ThreadHandoffQuery, ThreadHandoffRequest, WorkflowDispatch,
    WorkflowDispatchResult, WorkflowInterjectRequest, WorkflowInterjectResult,
    WorkflowInterjection, WorkflowRun, WorkflowRunStatus, WorkflowTransitionResult, WorktreeLease,
    WorktreeLeaseRequest, high_risk_action_type, redact_sensitive_text,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};

const DEFAULT_COMM_LIMIT: u32 = 200;
const MAX_COMM_LIMIT: u32 = 500;

pub(crate) fn create_automation_schema(connection: &Connection) -> Result<(), RepositoryError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS workflow_runs (
            id TEXT PRIMARY KEY,
            issue_id TEXT NOT NULL,
            task_id TEXT NOT NULL REFERENCES tasks(id),
            worktree_id TEXT REFERENCES worktrees(id),
            status TEXT NOT NULL,
            current_loop INTEGER NOT NULL DEFAULT 0,
            max_loops INTEGER NOT NULL DEFAULT 3,
            current_turns INTEGER NOT NULL DEFAULT 0,
            max_turns INTEGER NOT NULL DEFAULT 8,
            max_wall_secs INTEGER NOT NULL DEFAULT 1800,
            started_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            last_diff_sha TEXT,
            pause_reason TEXT,
            consecutive_nonzero_exits INTEGER NOT NULL DEFAULT 0,
            noop_diff_count INTEGER NOT NULL DEFAULT 0,
            decision_repair_attempts INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS worktree_leases (
            worktree_id TEXT PRIMARY KEY REFERENCES worktrees(id),
            issue_id TEXT NOT NULL,
            run_id TEXT NOT NULL,
            lease_epoch INTEGER NOT NULL DEFAULT 1,
            owner_role TEXT NOT NULL,
            daemon_instance_id TEXT NOT NULL,
            child_pid INTEGER,
            child_start_ts INTEGER,
            acquired_at INTEGER NOT NULL,
            heartbeat_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS worktree_lease_epochs (
            worktree_id TEXT PRIMARY KEY,
            last_epoch INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS thread_checkpoints (
            checkpoint_id TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            run_id TEXT NOT NULL,
            turn_index INTEGER NOT NULL,
            loop_index INTEGER NOT NULL,
            git_ref TEXT NOT NULL,
            commit_sha TEXT NOT NULL,
            base_sha TEXT NOT NULL,
            diff_sha TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            UNIQUE(run_id, loop_index, turn_index)
        );
        CREATE TABLE IF NOT EXISTS bot_comms (
            comm_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            from_actor TEXT NOT NULL,
            to_actor TEXT NOT NULL,
            edge_type TEXT NOT NULL,
            loop_index INTEGER NOT NULL,
            delivery_status TEXT NOT NULL,
            idempotency_key TEXT NOT NULL UNIQUE,
            payload_json TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            delivered_at INTEGER
        );
        CREATE TABLE IF NOT EXISTS bot_comm_policies (
            from_role TEXT NOT NULL,
            to_role TEXT NOT NULL,
            edge_type TEXT NOT NULL,
            allowed INTEGER NOT NULL DEFAULT 1,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (from_role, to_role, edge_type)
        );
        CREATE TABLE IF NOT EXISTS workflow_approvals (
            approval_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            worktree_id TEXT NOT NULL,
            action_type TEXT NOT NULL,
            command TEXT NOT NULL,
            status TEXT NOT NULL,
            lease_epoch INTEGER NOT NULL,
            idempotency_key TEXT NOT NULL UNIQUE,
            decision_idempotency_key TEXT UNIQUE,
            requested_at INTEGER NOT NULL,
            decided_at INTEGER,
            decided_by TEXT
        );
        CREATE TABLE IF NOT EXISTS workflow_interjections (
            interjection_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL,
            instruction TEXT NOT NULL,
            mode TEXT NOT NULL,
            status TEXT NOT NULL,
            idempotency_key TEXT NOT NULL UNIQUE,
            lease_epoch INTEGER NOT NULL DEFAULT 0,
            loop_index INTEGER NOT NULL,
            created_at INTEGER NOT NULL,
            applied_at INTEGER
        );
        CREATE UNIQUE INDEX IF NOT EXISTS workflow_runs_one_active_issue
            ON workflow_runs(issue_id)
            WHERE status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL');
        CREATE INDEX IF NOT EXISTS workflow_runs_issue_idx
            ON workflow_runs(issue_id, updated_at DESC);
        CREATE INDEX IF NOT EXISTS bot_comms_run_idx
            ON bot_comms(run_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS bot_comms_issue_idx
            ON bot_comms(issue_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS thread_checkpoints_run_idx
            ON thread_checkpoints(run_id, loop_index DESC, turn_index DESC);
        CREATE INDEX IF NOT EXISTS workflow_approvals_run_idx
            ON workflow_approvals(run_id, requested_at DESC);
        CREATE INDEX IF NOT EXISTS workflow_approvals_status_idx
            ON workflow_approvals(status, requested_at DESC);
        CREATE INDEX IF NOT EXISTS workflow_interjections_run_idx
            ON workflow_interjections(run_id, created_at ASC);
        CREATE TABLE IF NOT EXISTS runtime_provider_limits (
            provider TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            http_status INTEGER,
            reason TEXT NOT NULL,
            attempts INTEGER NOT NULL DEFAULT 1,
            backoff_ms INTEGER NOT NULL,
            retry_at INTEGER NOT NULL,
            recorded_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS runtime_provider_limits_retry_idx
            ON runtime_provider_limits(retry_at ASC);",
    )?;
    for (column, declaration) in [
        ("current_loop", "INTEGER NOT NULL DEFAULT 0"),
        ("max_loops", "INTEGER NOT NULL DEFAULT 3"),
        ("current_turns", "INTEGER NOT NULL DEFAULT 0"),
        ("max_turns", "INTEGER NOT NULL DEFAULT 8"),
        ("max_wall_secs", "INTEGER NOT NULL DEFAULT 1800"),
        ("last_diff_sha", "TEXT"),
        ("pause_reason", "TEXT"),
        ("consecutive_nonzero_exits", "INTEGER NOT NULL DEFAULT 0"),
        ("noop_diff_count", "INTEGER NOT NULL DEFAULT 0"),
        ("decision_repair_attempts", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        ensure_column(connection, "workflow_runs", column, declaration)?;
    }
    ensure_column(
        connection,
        "workflow_interjections",
        "lease_epoch",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    connection.execute_batch(
        "INSERT OR IGNORE INTO bot_comm_policies
            (from_role, to_role, edge_type, allowed, updated_at)
         VALUES ('CODER', 'REVIEWER_SNAPSHOT', 'review_loop', 1, 0);
         INSERT OR IGNORE INTO bot_comm_policies
            (from_role, to_role, edge_type, allowed, updated_at)
         VALUES ('REVIEWER_SNAPSHOT', 'CODER', 'review_loop', 1, 0);
         INSERT OR IGNORE INTO bot_comm_policies
            (from_role, to_role, edge_type, allowed, updated_at)
         VALUES ('SYSTEM', 'HUMAN', 'system', 1, 0);
         INSERT INTO worktree_lease_epochs (worktree_id, last_epoch)
         SELECT worktree_id, lease_epoch FROM worktree_leases WHERE 1
         ON CONFLICT(worktree_id) DO UPDATE SET
            last_epoch = MAX(worktree_lease_epochs.last_epoch, excluded.last_epoch);",
    )?;
    Ok(())
}

fn ensure_column(
    connection: &Connection,
    table: &str,
    column: &str,
    declaration: &str,
) -> Result<(), RepositoryError> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<HashSet<_>, _>>()?;
    if !columns.contains(column) {
        connection.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {declaration}"),
            [],
        )?;
    }
    Ok(())
}

fn write_transaction(connection: &mut Connection) -> Result<Transaction<'_>, RepositoryError> {
    Ok(connection.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

impl SqliteBoardRepository {
    fn connection_guard(&self) -> Result<std::sync::MutexGuard<'_, Connection>, RepositoryError> {
        self.connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))
    }

    pub fn dispatch_workflow(
        &self,
        request: &WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        if !(1..=12).contains(&request.budgets.max_loops)
            || request.budgets.max_turns == 0
            || request.budgets.max_wall_secs == 0
        {
            return Err(RepositoryError::Invalid(
                "max_loops 必须在 1 到 12 之间，其余工作流预算必须大于 0".into(),
            ));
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
                payload_json: serde_json::json!({
                    "kind": "dispatch",
                    "taskId": request.task_id,
                    "worktreeId": request.worktree_id
                })
                .to_string(),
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

    pub fn acquire_worktree_lease(
        &self,
        request: &WorktreeLeaseRequest,
    ) -> Result<WorktreeLease, RepositoryError> {
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let lease = upsert_lease(&tx, request)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    pub fn heartbeat_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
        ttl_secs: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        let expires_at = now.saturating_add(ttl_secs.saturating_mul(1000));
        tx.execute(
            "UPDATE worktree_leases SET heartbeat_at = ?1, expires_at = ?2
             WHERE worktree_id = ?3 AND run_id = ?4 AND lease_epoch = ?5",
            params![now, expires_at, worktree_id, run_id, lease_epoch],
        )?;
        let mut updated = lease;
        updated.heartbeat_at = now;
        updated.expires_at = expires_at;
        tx.commit()?;
        Ok(updated)
    }

    pub fn assert_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let connection = self.connection_guard()?;
        validate_lease(&connection, worktree_id, run_id, lease_epoch, now, None)
    }

    pub fn release_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<(), RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run_id, lease_epoch],
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn release_worktree_lease_if_present(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
    ) -> Result<bool, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run_id, lease_epoch],
        )?;
        if changed > 0 {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn attach_lease_child(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        child_pid: u32,
        child_start_ts: Option<u64>,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        lease.child_pid = Some(child_pid);
        lease.child_start_ts = child_start_ts;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    /// Releases the dead child reference on a still-valid lease so the
    /// lease heartbeat keeps renewing it while a rate-limit backoff runs.
    pub fn detach_lease_child(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        lease.child_pid = None;
        lease.child_start_ts = None;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    pub fn pause_workflow(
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

    pub fn renew_daemon_leases(
        &self,
        daemon_instance_id: &str,
        now: u64,
        ttl_secs: u64,
    ) -> Result<usize, RepositoryError> {
        self.renew_daemon_leases_checked(daemon_instance_id, now, ttl_secs, |_, _| true)
    }

    pub fn renew_daemon_leases_checked(
        &self,
        daemon_instance_id: &str,
        now: u64,
        ttl_secs: u64,
        process_alive: impl Fn(u32, u64) -> bool,
    ) -> Result<usize, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let expires_at = now.saturating_add(ttl_secs.saturating_mul(1000));
        let tx = write_transaction(&mut connection)?;
        let leases = {
            let mut statement = tx.prepare(
                "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                        daemon_instance_id, child_pid, child_start_ts, acquired_at,
                        heartbeat_at, expires_at
                 FROM worktree_leases
                 WHERE daemon_instance_id = ?1 AND expires_at > ?2",
            )?;
            statement
                .query_map(params![daemon_instance_id, now], read_lease_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut renewed = 0;
        for lease in leases {
            if lease
                .child_pid
                .is_some_and(|pid| !process_alive(pid, lease.child_start_ts.unwrap_or(0)))
            {
                continue;
            }
            renewed += tx.execute(
                "UPDATE worktree_leases
                 SET heartbeat_at = ?1, expires_at = ?2
                 WHERE worktree_id = ?3 AND run_id = ?4 AND lease_epoch = ?5",
                params![
                    now,
                    expires_at,
                    lease.worktree_id,
                    lease.run_id,
                    lease.lease_epoch
                ],
            )?;
        }
        tx.commit()?;
        Ok(renewed)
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

    pub fn list_bot_comms(
        &self,
        query: &BotCommsQuery,
    ) -> Result<BotCommsSnapshot, RepositoryError> {
        let connection = self.connection_guard()?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_COMM_LIMIT)
            .clamp(1, MAX_COMM_LIMIT);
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
        let mut run_statement = connection.prepare(
            "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                    current_turns, max_turns, max_wall_secs, started_at, updated_at,
                    last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                    decision_repair_attempts
             FROM workflow_runs ORDER BY updated_at DESC, id DESC",
        )?;
        let runs = run_statement
            .query_map([], read_run_row)?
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
        })
    }

    pub fn record_provider_rate_limit(
        &self,
        report: &ProviderRateLimitReport,
    ) -> Result<ProviderRateLimit, RepositoryError> {
        let provider = report.provider.trim();
        validate_nonempty(provider, "provider")?;
        let now = if report.now == 0 {
            current_millis()
        } else {
            report.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let previous = tx
            .query_row(
                "SELECT attempts, retry_at FROM runtime_provider_limits WHERE provider = ?1",
                params![provider],
                |row| Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        let reason: String = redact_sensitive_text(report.reason.trim())
            .chars()
            .take(280)
            .collect();
        let lower_reason = reason.to_ascii_lowercase();
        let quota = lower_reason.contains("quota") || lower_reason.contains("usage limit");
        let state = if quota {
            "QUOTA_EXHAUSTED"
        } else {
            "RATE_LIMITED"
        };
        let attempts = match previous {
            // The retry fires once the previous window has elapsed, so keep
            // counting retries inside one consecutive backoff chain; only a
            // success (clear_provider_rate_limit) or a long idle gap resets it.
            Some((attempts, retry_at))
                if now <= retry_at.saturating_add(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS) =>
            {
                attempts.saturating_add(1)
            }
            _ => 1,
        }
        .max(1);
        let exponent = attempts.saturating_sub(1).min(8);
        let fallback = RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS
            .saturating_mul(1_u64 << exponent)
            .min(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS);
        let backoff_ms = report
            .retry_after_ms
            .filter(|value| *value >= 1_000)
            .unwrap_or(fallback)
            .min(RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS);
        let retry_at = now.saturating_add(backoff_ms);
        tx.execute(
            "INSERT INTO runtime_provider_limits
                (provider, state, http_status, reason, attempts, backoff_ms, retry_at, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(provider) DO UPDATE SET
                state = excluded.state, http_status = excluded.http_status, reason = excluded.reason,
                attempts = excluded.attempts, backoff_ms = excluded.backoff_ms,
                retry_at = excluded.retry_at, recorded_at = excluded.recorded_at",
            params![
                provider,
                state,
                report.http_status.map(i64::from),
                reason,
                attempts as i64,
                backoff_ms as i64,
                retry_at as i64,
                now as i64,
            ],
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ProviderRateLimit {
            provider: provider.to_owned(),
            state: state.to_owned(),
            http_status: report.http_status,
            reason,
            attempts,
            backoff_ms,
            retry_at,
            recorded_at: now,
        })
    }

    pub fn clear_provider_rate_limit(&self, provider: &str) -> Result<bool, RepositoryError> {
        let provider = provider.trim();
        validate_nonempty(provider, "provider")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let removed = tx.execute(
            "DELETE FROM runtime_provider_limits WHERE provider = ?1",
            params![provider],
        )? > 0;
        if removed {
            bump_revision(&tx)?;
            tx.commit()?;
        }
        Ok(removed)
    }

    pub fn runtime_status_snapshot(
        &self,
        max_workers: u32,
        now: u64,
    ) -> Result<RuntimeStatus, RepositoryError> {
        let revision = self.board_revision()?;
        let connection = self.connection_guard()?;
        let mut limits = {
            let mut statement = connection.prepare(
                "SELECT provider, state, http_status, reason, attempts, backoff_ms, retry_at, recorded_at
                 FROM runtime_provider_limits ORDER BY retry_at ASC, provider ASC",
            )?;
            let mapped = statement.query_map([], |row| {
                Ok(ProviderRateLimit {
                    provider: row.get(0)?,
                    state: row.get(1)?,
                    http_status: row.get::<_, Option<i64>>(2)?.map(|value| value as u16),
                    reason: row.get(3)?,
                    attempts: row.get::<_, i64>(4)? as u32,
                    backoff_ms: row.get::<_, i64>(5)? as u64,
                    retry_at: row.get::<_, i64>(6)? as u64,
                    recorded_at: row.get::<_, i64>(7)? as u64,
                })
            })?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        limits.retain(|limit| limit.retry_at > now);
        let mut status = RuntimeStatus {
            revision,
            generated_at: now,
            max_workers,
            active_workers: 0,
            workers: Vec::new(),
            rate_limits: limits,
            running_runs: 0,
            paused_runs: 0,
            waiting_approval_runs: 0,
            queued_runs: 0,
        };
        let mut statement =
            connection.prepare("SELECT status, COUNT(*) FROM workflow_runs GROUP BY status")?;
        let counts = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u32))
        })?;
        for count in counts {
            let (name, value) = count?;
            match name.as_str() {
                "RUNNING" => status.running_runs = value,
                "PAUSED" | "INTERRUPTED" => status.paused_runs += value,
                "WAITING_APPROVAL" => status.waiting_approval_runs = value,
                "QUEUED" => status.queued_runs = value,
                _ => {}
            }
        }
        Ok(status)
    }

    pub fn runtime_status_with_workers(
        &self,
        max_workers: u32,
        slots: Vec<RuntimeWorkerSlot>,
        now: u64,
    ) -> Result<RuntimeStatus, RepositoryError> {
        let mut status = self.runtime_status_snapshot(max_workers, now)?;
        status.active_workers = slots.len() as u32;
        status.workers = slots;
        Ok(status)
    }

    pub fn create_thread_handoff(
        &self,
        request: &ThreadHandoffRequest,
    ) -> Result<(ThreadHandoff, bool), RepositoryError> {
        let run_id = request.run_id.trim();
        validate_nonempty(run_id, "run_id")?;
        let idempotency = request.idempotency_key.trim();
        validate_nonempty(idempotency, "idempotency_key")?;
        let key = format!("handoff:{idempotency}");
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing = tx
            .query_row(
                "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type, loop_index,
                        delivery_status, idempotency_key, payload_json, created_at, delivered_at
                 FROM bot_comms WHERE idempotency_key = ?1",
                params![key],
                read_comm,
            )
            .optional()?;
        if let Some(existing) = existing {
            if existing.run_id != run_id {
                return Err(RepositoryError::Conflict(
                    "Handoff 幂等键已用于其他运行".into(),
                ));
            }
            return Ok((handoff_from_comm(existing)?, false));
        }
        let run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let task_title: String = tx
            .query_row(
                "SELECT title FROM tasks WHERE id = ?1",
                params![run.task_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let (worktree_id, worktree_path, branch) = match run.worktree_id.clone() {
            Some(id) => match tx
                .query_row(
                    "SELECT id, path, branch FROM worktrees WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
            {
                Some(found) => found,
                None => (id, String::new(), String::new()),
            },
            None => (String::new(), String::new(), String::new()),
        };
        let checkpoint = tx
            .query_row(
                "SELECT git_ref, commit_sha FROM thread_checkpoints WHERE run_id = ?1
                 ORDER BY loop_index DESC, turn_index DESC, created_at DESC LIMIT 1",
                params![run_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let mut reviewer_decision = None;
        let mut reviewer_summary = None;
        {
            let mut statement = tx.prepare(
                "SELECT payload_json FROM bot_comms WHERE run_id = ?1 AND edge_type = 'review_loop'
                 ORDER BY created_at DESC, comm_id DESC LIMIT 20",
            )?;
            let mut rows = statement.query(params![run_id])?;
            while let Some(row) = rows.next()? {
                let payload: String = row.get(0)?;
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&payload) else {
                    continue;
                };
                let kind = value
                    .get("kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let is_review = kind.starts_with("review_")
                    || matches!(kind, "request_changes" | "needs_human" | "circuit_breaker");
                if is_review {
                    reviewer_decision = Some(kind.to_owned());
                    reviewer_summary = value
                        .get("summary")
                        .and_then(serde_json::Value::as_str)
                        .map(|summary| redact_sensitive_text(summary).chars().take(600).collect());
                    break;
                }
            }
        }
        let goal_source = if request.goal.trim().is_empty() {
            task_title.clone()
        } else {
            request.goal.clone()
        };
        let goal: String = redact_sensitive_text(goal_source.trim())
            .chars()
            .take(400)
            .collect();
        let mut constraints: Vec<String> = Vec::new();
        for constraint in &request.constraints {
            let clean: String = redact_sensitive_text(constraint.trim())
                .chars()
                .take(240)
                .collect();
            if !clean.is_empty() && !constraints.contains(&clean) && constraints.len() < 20 {
                constraints.push(clean);
            }
        }
        let derived = [
            format!(
                "maxLoops={} currentLoop={}",
                run.max_loops, run.current_loop
            ),
            format!(
                "maxTurns={} currentTurns={}",
                run.max_turns, run.current_turns
            ),
        ];
        for item in derived {
            if constraints.len() < 24 {
                constraints.push(item);
            }
        }
        let default_actor = |value: &str, fallback: &str| -> String {
            let trimmed = value.trim();
            let chosen = if trimmed.is_empty() {
                fallback
            } else {
                trimmed
            };
            chosen.chars().take(64).collect()
        };
        let from_actor = default_actor(&request.from_actor, "CODER");
        let to_actor = default_actor(&request.to_actor, "NEXT_THREAD");
        let comm_id = format!("comm-{:016x}", stable_hash(&format!("{}:{}", key, now)));
        let payload = ThreadHandoffPayload {
            kind: "thread_handoff".into(),
            task_title: task_title.clone(),
            worktree_id: worktree_id.clone(),
            worktree_path: worktree_path.clone(),
            branch: branch.clone(),
            checkpoint_ref: checkpoint.as_ref().map(|value| value.0.clone()),
            checkpoint_commit: checkpoint.as_ref().map(|value| value.1.clone()),
            reviewer_decision: reviewer_decision.clone(),
            reviewer_summary: reviewer_summary.clone(),
            goal: goal.clone(),
            constraints: constraints.clone(),
        };
        let payload_json = serde_json::to_string(&payload).map_err(|error| {
            RepositoryError::Invalid(format!("Handoff 载荷序列化失败：{error}"))
        })?;
        let comm = BotComm {
            comm_id,
            run_id: run.id.clone(),
            issue_id: run.issue_id.clone(),
            from_actor: from_actor.clone(),
            to_actor: to_actor.clone(),
            edge_type: BotCommEdgeType::Handoff,
            loop_index: run.current_loop,
            delivery_status: BotCommDeliveryStatus::Delivered,
            idempotency_key: key,
            payload_json,
            created_at: now,
            delivered_at: None,
        };
        let (comm, created) = insert_bot_comm(&tx, comm)?;
        bump_revision(&tx)?;
        tx.commit()?;
        let handoff = ThreadHandoff {
            handoff_id: comm.comm_id.clone(),
            run_id: comm.run_id.clone(),
            issue_id: comm.issue_id.clone(),
            task_title,
            worktree_id,
            worktree_path,
            branch,
            checkpoint_ref: payload.checkpoint_ref,
            checkpoint_commit: payload.checkpoint_commit,
            reviewer_decision,
            reviewer_summary,
            goal,
            constraints,
            from_actor,
            to_actor,
            created_at: now,
            comm,
        };
        Ok((handoff, created))
    }

    pub fn list_thread_handoffs(
        &self,
        query: &ThreadHandoffQuery,
    ) -> Result<ThreadHandoffList, RepositoryError> {
        let limit = query.limit.unwrap_or(50).clamp(1, 200) as i64;
        let revision = self.board_revision()?;
        let comms: Vec<BotComm> = if let Some(run_id) = query
            .run_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            let connection = self.connection_guard()?;
            let mut statement = connection.prepare(
                "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type, loop_index,
                        delivery_status, idempotency_key, payload_json, created_at, delivered_at
                 FROM bot_comms WHERE edge_type = 'handoff' AND run_id = ?1
                   AND CASE WHEN json_valid(payload_json)
                            THEN json_extract(payload_json, '$.kind') END = 'thread_handoff'
                 ORDER BY created_at DESC, comm_id DESC LIMIT ?2",
            )?;
            let mapped = statement.query_map(params![run_id, limit], read_comm)?;
            mapped.collect::<Result<Vec<_>, _>>()?
        } else {
            let connection = self.connection_guard()?;
            let mut statement = connection.prepare(
                "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type, loop_index,
                        delivery_status, idempotency_key, payload_json, created_at, delivered_at
                 FROM bot_comms WHERE edge_type = 'handoff'
                   AND CASE WHEN json_valid(payload_json)
                            THEN json_extract(payload_json, '$.kind') END = 'thread_handoff'
                 ORDER BY created_at DESC, comm_id DESC LIMIT ?1",
            )?;
            let mapped = statement.query_map(params![limit], read_comm)?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        let mut items = Vec::with_capacity(comms.len());
        for comm in comms {
            // Workflow dispatch also uses the Handoff edge type; only the
            // structured `thread_handoff` payloads belong in this history.
            let is_thread_handoff = serde_json::from_str::<serde_json::Value>(&comm.payload_json)
                .ok()
                .and_then(|value| {
                    value
                        .get("kind")
                        .and_then(|kind| kind.as_str())
                        .map(str::to_owned)
                })
                .as_deref()
                == Some("thread_handoff");
            if !is_thread_handoff {
                continue;
            }
            items.push(handoff_from_comm(comm)?);
        }
        Ok(ThreadHandoffList { revision, items })
    }
    pub fn inbox_snapshot(&self) -> Result<InboxSnapshot, RepositoryError> {
        let connection = self.connection_guard()?;
        let approvals = {
            let mut statement = connection.prepare(
                "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                        status, lease_epoch, idempotency_key, decision_idempotency_key,
                        requested_at, decided_at, decided_by
                 FROM workflow_approvals
                 ORDER BY requested_at DESC, approval_id DESC",
            )?;
            statement
                .query_map([], read_approval_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let runs = {
            let mut statement = connection.prepare(
                "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                        current_turns, max_turns, max_wall_secs, started_at, updated_at,
                        last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                        decision_repair_attempts
                 FROM workflow_runs
                 WHERE status IN ('WAITING_APPROVAL', 'INTERRUPTED', 'PAUSED')
                 ORDER BY updated_at DESC, id DESC",
            )?;
            statement
                .query_map([], read_run_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let pending_run_ids = approvals
            .iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .map(|approval| approval.run_id.as_str())
            .collect::<HashSet<_>>();
        let mut items = Vec::new();
        for run in &runs {
            let reason = run.pause_reason.as_deref();
            let (kind, title, detail) = match run.status {
                WorkflowRunStatus::WaitingApproval if pending_run_ids.contains(run.id.as_str()) => {
                    continue;
                }
                WorkflowRunStatus::WaitingApproval => (
                    InboxItemKind::WaitingApproval,
                    "工作流等待人工审批",
                    format!("Run {} 正在等待人工决策", run.id),
                ),
                WorkflowRunStatus::Interrupted => (
                    InboxItemKind::Interrupted,
                    "工作流已中断",
                    format!("Run {} 需要人工确认是否恢复", run.id),
                ),
                WorkflowRunStatus::Paused
                    if matches!(
                        reason,
                        Some("MAX_LOOPS")
                            | Some("NOOP_DIFF")
                            | Some("MAX_WALL_SECS")
                            | Some("POLICY_BLOCKED")
                    ) =>
                {
                    (
                        InboxItemKind::CircuitPaused,
                        "工作流熔断暂停",
                        reason.unwrap_or("预算或策略触发熔断").to_owned(),
                    )
                }
                _ => continue,
            };
            items.push(InboxItem {
                id: format!("run:{}", run.id),
                kind,
                title: title.into(),
                detail,
                run_id: Some(run.id.clone()),
                task_id: Some(run.task_id.clone()),
                worktree_id: run.worktree_id.clone(),
                approval_id: None,
                reason: run.pause_reason.clone(),
                created_at: run.updated_at,
            });
        }
        for approval in approvals
            .iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
        {
            items.push(InboxItem {
                id: format!("approval:{}", approval.approval_id),
                kind: InboxItemKind::PendingHighRiskAction,
                title: format!("审批高危动作 · {}", approval.action_type),
                detail: approval.command.clone(),
                run_id: Some(approval.run_id.clone()),
                task_id: None,
                worktree_id: Some(approval.worktree_id.clone()),
                approval_id: Some(approval.approval_id.clone()),
                reason: Some("HIGH_RISK_ACTION".into()),
                created_at: approval.requested_at,
            });
        }
        let approvals = approvals
            .into_iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let revision = connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = 'board_revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64;
        Ok(InboxSnapshot {
            revision,
            items,
            approvals,
            runs,
        })
    }

    pub fn request_action_approval(
        &self,
        request: &ApprovalActionRequest,
    ) -> Result<ApprovalRequestResult, RepositoryError> {
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.action_type, "action_type")?;
        validate_nonempty(&request.command, "command")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        let expected = high_risk_action_type(&request.command).ok_or_else(|| {
            RepositoryError::Invalid("该命令不需要人工审批，或尚未纳入受控动作范围".into())
        })?;
        if expected != request.action_type {
            return Err(RepositoryError::Invalid("高危动作类型与命令不匹配".into()));
        }
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_approval_by_key(&tx, &request.idempotency_key)? {
            if existing.run_id != request.run_id
                || existing.action_type != request.action_type
                || existing.command != request.command
            {
                return Err(RepositoryError::Conflict("审批幂等键已用于其他动作".into()));
            }
            let run = read_run(&tx, &existing.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("approval:{}", existing.idempotency_key)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("审批审计记录不存在".into()))?;
            return Ok(ApprovalRequestResult {
                lease_epoch: existing.lease_epoch,
                approval: existing,
                run,
                comm,
                created: false,
            });
        }
        let mut run = read_run(&tx, &request.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if run.status != WorkflowRunStatus::Running {
            return Err(RepositoryError::Invalid(
                "只有运行中的工作流可以请求高危动作审批".into(),
            ));
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let mut lease = validate_lease(&tx, &worktree_id, &run.id, request.lease_epoch, now, None)?;
        run.status = WorkflowRunStatus::WaitingApproval;
        run.pause_reason = Some("PENDING_APPROVAL".into());
        run.updated_at = now;
        update_run(&tx, &run)?;
        lease.lease_epoch = lease.lease_epoch.saturating_add(1);
        lease.owner_role = LeaseOwnerRole::Human;
        lease.child_pid = None;
        lease.child_start_ts = None;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        let approval = ApprovalAction {
            approval_id: format!(
                "approval-{:016x}",
                stable_hash(&format!("{}:{}", run.id, request.idempotency_key))
            ),
            run_id: run.id.clone(),
            issue_id: run.issue_id.clone(),
            worktree_id,
            action_type: request.action_type.clone(),
            command: request.command.clone(),
            status: ApprovalStatus::Pending,
            lease_epoch: lease.lease_epoch,
            idempotency_key: request.idempotency_key.clone(),
            decision_idempotency_key: None,
            requested_at: now,
            decided_at: None,
            decided_by: None,
        };
        insert_approval(&tx, &approval)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("approval:{}", approval.idempotency_key),
                serde_json::json!({
                    "kind": "approval_requested",
                    "approvalId": approval.approval_id,
                    "actionType": approval.action_type,
                    "command": approval.command
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ApprovalRequestResult {
            lease_epoch: approval.lease_epoch,
            approval,
            run,
            comm,
            created: true,
        })
    }

    pub fn decide_action_approval(
        &self,
        request: &ApprovalDecisionRequest,
    ) -> Result<ApprovalDecisionResult, RepositoryError> {
        validate_nonempty(&request.approval_id, "approval_id")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut approval = read_approval(&tx, &request.approval_id)?
            .ok_or_else(|| RepositoryError::NotFound("审批事项不存在".into()))?;
        if let Some(existing_key) = approval.decision_idempotency_key.as_deref() {
            if existing_key != request.idempotency_key {
                return Err(RepositoryError::Conflict("审批已被其他决定处理".into()));
            }
            if (approval.status == ApprovalStatus::Approved) != request.approve {
                return Err(RepositoryError::Conflict(
                    "审批幂等键与既有裁决不一致".into(),
                ));
            }
            let run = read_run(&tx, &approval.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("approval:decided:{}", approval.approval_id)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("审批审计记录不存在".into()))?;
            let lease_epoch = if approval.status == ApprovalStatus::Approved {
                approval.lease_epoch.saturating_add(1)
            } else {
                approval.lease_epoch
            };
            return Ok(ApprovalDecisionResult {
                approval,
                run,
                lease_epoch,
                duplicate: true,
                comm,
            });
        }
        if approval.status != ApprovalStatus::Pending {
            return Err(RepositoryError::Conflict("审批事项已处理".into()));
        }
        let mut run = read_run(&tx, &approval.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let lease = validate_lease(
            &tx,
            &approval.worktree_id,
            &approval.run_id,
            request.lease_epoch,
            now,
            Some(LeaseOwnerRole::Human),
        )?;
        if lease.lease_epoch != approval.lease_epoch {
            return Err(RepositoryError::StaleLease);
        }
        let decided_by = if request.decided_by.trim().is_empty() {
            "HUMAN"
        } else {
            request.decided_by.trim()
        };
        approval.status = if request.approve {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        approval.decision_idempotency_key = Some(request.idempotency_key.clone());
        approval.decided_at = Some(now);
        approval.decided_by = Some(decided_by.to_owned());
        update_approval(&tx, &approval)?;
        let mut lease = lease;
        if request.approve {
            run.status = WorkflowRunStatus::Running;
            run.pause_reason = None;
            run.updated_at = now;
            update_run(&tx, &run)?;
            lease.lease_epoch = lease.lease_epoch.saturating_add(1);
            lease.owner_role = LeaseOwnerRole::Coder;
            lease.heartbeat_at = now;
            lease.expires_at = now.saturating_add(30_000);
            replace_lease(&tx, &lease)?;
        } else {
            run.status = WorkflowRunStatus::Interrupted;
            run.pause_reason = Some("APPROVAL_REJECTED".into());
            run.updated_at = now;
            update_run(&tx, &run)?;
        }
        let result_lease_epoch = if request.approve {
            lease.lease_epoch
        } else {
            approval.lease_epoch
        };
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("approval:decided:{}", approval.approval_id),
                serde_json::json!({
                    "kind": if request.approve { "approval_approved" } else { "approval_rejected" },
                    "approvalId": approval.approval_id,
                    "actionType": approval.action_type,
                    "decidedBy": decided_by,
                    "leaseEpoch": lease.lease_epoch
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ApprovalDecisionResult {
            approval,
            run,
            lease_epoch: result_lease_epoch,
            duplicate: false,
            comm,
        })
    }

    pub fn interject_workflow(
        &self,
        request: &WorkflowInterjectRequest,
    ) -> Result<WorkflowInterjectResult, RepositoryError> {
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.instruction, "instruction")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        if request.instruction.len() > 16 * 1024 {
            return Err(RepositoryError::Limit("人工插话超过 16 KiB".into()));
        }
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_interjection_by_key(&tx, &request.idempotency_key)? {
            if existing.run_id != request.run_id
                || existing.instruction != request.instruction
                || existing.mode != request.mode
            {
                return Err(RepositoryError::Conflict("插话幂等键已用于其他指令".into()));
            }
            let run = read_run(&tx, &existing.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let lease_epoch = existing.lease_epoch;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("interjection:{}", existing.idempotency_key)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("人工插话审计记录不存在".into()))?;
            return Ok(WorkflowInterjectResult {
                interjection: existing,
                run,
                lease_epoch,
                comm,
                created: false,
                worker_pid: None,
            });
        }
        let mut run = read_run(&tx, &request.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if run.status != WorkflowRunStatus::Running {
            return Err(RepositoryError::Invalid(
                "只有运行中的工作流可以接收人工插话".into(),
            ));
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease_epoch = if request.lease_epoch == 0 {
            read_lease(&tx, &worktree_id)?
                .ok_or(RepositoryError::StaleLease)?
                .lease_epoch
        } else {
            request.lease_epoch
        };
        let mut lease = validate_lease(&tx, &worktree_id, &run.id, lease_epoch, now, None)?;
        let worker_pid = lease.child_pid;
        if request.mode == InterjectionMode::InterruptAndSteer {
            lease.lease_epoch = lease.lease_epoch.saturating_add(1);
            lease.owner_role = LeaseOwnerRole::Coder;
            lease.child_pid = None;
            lease.child_start_ts = None;
            lease.heartbeat_at = now;
            lease.expires_at = now.saturating_add(30_000);
            replace_lease(&tx, &lease)?;
            run.updated_at = now;
            update_run(&tx, &run)?;
        }
        let interjection = WorkflowInterjection {
            interjection_id: format!(
                "interject-{:016x}",
                stable_hash(&format!("{}:{}", run.id, request.idempotency_key))
            ),
            run_id: run.id.clone(),
            instruction: request.instruction.clone(),
            mode: request.mode,
            status: if request.mode == InterjectionMode::InterruptAndSteer {
                "APPLIED".into()
            } else {
                "QUEUED".into()
            },
            idempotency_key: request.idempotency_key.clone(),
            lease_epoch: lease.lease_epoch,
            loop_index: run.current_loop,
            created_at: now,
            applied_at: (request.mode == InterjectionMode::InterruptAndSteer).then_some(now),
        };
        insert_interjection(&tx, &interjection)?;
        let comm = insert_bot_comm(
            &tx,
            BotComm {
                comm_id: String::new(),
                run_id: run.id.clone(),
                issue_id: run.issue_id.clone(),
                from_actor: "HUMAN".into(),
                to_actor: "CODER".into(),
                edge_type: BotCommEdgeType::Interjection,
                loop_index: run.current_loop,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("interjection:{}", request.idempotency_key),
                payload_json: serde_json::json!({
                    "kind": "interjection",
                    "mode": request.mode.as_str(),
                    "instruction": request.instruction,
                    "interjectionId": interjection.interjection_id
                })
                .to_string(),
                created_at: now,
                delivered_at: Some(now),
            },
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowInterjectResult {
            interjection,
            run,
            lease_epoch: lease.lease_epoch,
            comm,
            created: true,
            worker_pid,
        })
    }

    pub fn take_next_interjection(
        &self,
        run_id: &str,
    ) -> Result<Option<WorkflowInterjection>, RepositoryError> {
        let now = current_millis();
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let next = tx
            .query_row(
                "SELECT interjection_id, run_id, instruction, mode, status, idempotency_key,
                        lease_epoch, loop_index, created_at, applied_at
                 FROM workflow_interjections
                 WHERE run_id = ?1 AND status = 'QUEUED' AND mode = 'QUEUE_NEXT_TURN'
                 ORDER BY created_at ASC, interjection_id ASC LIMIT 1",
                params![run_id],
                read_interjection,
            )
            .optional()?;
        let Some(mut interjection) = next else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE workflow_interjections
             SET status = 'APPLIED', applied_at = ?1
             WHERE interjection_id = ?2 AND status = 'QUEUED'",
            params![now, interjection.interjection_id],
        )?;
        interjection.status = "APPLIED".into();
        interjection.applied_at = Some(now);
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(Some(interjection))
    }

    pub fn recover_orphan_leases(
        &self,
        daemon_instance_id: &str,
        now: u64,
        stop_child: impl Fn(u32, u64) -> bool,
    ) -> Result<Vec<BotComm>, RepositoryError> {
        let leases = {
            let connection = self.connection_guard()?;
            let mut statement = connection.prepare(
                "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                        daemon_instance_id, child_pid, child_start_ts, acquired_at,
                        heartbeat_at, expires_at
                 FROM worktree_leases",
            )?;
            statement
                .query_map([], read_lease_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let recoverable = leases
            .into_iter()
            .filter(|lease| {
                lease
                    .child_pid
                    .is_none_or(|pid| stop_child(pid, lease.child_start_ts.unwrap_or(0)))
            })
            .collect::<Vec<_>>();
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut comms = Vec::new();
        let mut changed = false;
        for lease in recoverable {
            let current = read_lease(&tx, &lease.worktree_id)?;
            if !current.is_some_and(|current| {
                current.run_id == lease.run_id
                    && current.lease_epoch == lease.lease_epoch
                    && current.child_pid == lease.child_pid
                    && current.child_start_ts == lease.child_start_ts
            }) {
                continue;
            }
            let worktree_path = tx
                .query_row(
                    "SELECT path FROM worktrees WHERE id = ?1",
                    params![lease.worktree_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            if let Some(path) = worktree_path {
                clear_git_index_lock(Path::new(&path));
            }
            let _ = interrupt_attempts_for_worktree(&tx, &lease.worktree_id, now)?;
            let run = read_run(&tx, &lease.run_id)?;
            if let Some(mut run) = run
                && matches!(
                    run.status,
                    WorkflowRunStatus::Queued
                        | WorkflowRunStatus::Running
                        | WorkflowRunStatus::WaitingApproval
                )
            {
                run.status = WorkflowRunStatus::Interrupted;
                run.pause_reason = Some("ORPHAN_RECOVERED".into());
                run.updated_at = now;
                update_run(&tx, &run)?;
                let comm = insert_bot_comm(
                    &tx,
                    system_comm(
                        &run,
                        "HUMAN",
                        &format!(
                            "orphan-recovery:{}:{}:{}",
                            daemon_instance_id, lease.worktree_id, lease.lease_epoch
                        ),
                        serde_json::json!({
                            "kind": "orphan_lease_recovered",
                            "worktreeId": lease.worktree_id,
                            "leaseEpoch": lease.lease_epoch,
                            "autoRestarted": false
                        }),
                        now,
                    ),
                )?
                .0;
                comms.push(comm);
            }
            tx.execute(
                "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND lease_epoch = ?2",
                params![lease.worktree_id, lease.lease_epoch],
            )?;
            changed = true;
        }
        let orphan_run_ids = {
            let mut statement = tx.prepare(
                "SELECT run.id
                 FROM workflow_runs run
                 WHERE run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                   AND NOT EXISTS (
                       SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id
                   )",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for run_id in orphan_run_ids {
            let Some(mut run) = read_run(&tx, &run_id)? else {
                continue;
            };
            run.status = WorkflowRunStatus::Interrupted;
            run.pause_reason = Some("ORPHAN_RECOVERED".into());
            run.updated_at = now;
            update_run(&tx, &run)?;
            let comm = insert_bot_comm(
                &tx,
                system_comm(
                    &run,
                    "HUMAN",
                    &format!("orphan-run:{daemon_instance_id}:{run_id}"),
                    serde_json::json!({
                        "kind": "orphan_run_recovered",
                        "runId": run_id,
                        "autoRestarted": false
                    }),
                    now,
                ),
            )?
            .0;
            comms.push(comm);
            changed = true;
        }
        let orphan_worktrees = {
            let mut statement = tx.prepare(
                "SELECT DISTINCT attempts.worktree_id
                 FROM attempts
                 WHERE attempts.status = 'Running'
                   AND NOT EXISTS (
                       SELECT 1 FROM worktree_leases lease
                       WHERE lease.worktree_id = attempts.worktree_id
                   )",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for worktree_id in orphan_worktrees {
            changed |= interrupt_attempts_for_worktree(&tx, &worktree_id, now)?;
        }
        if changed {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(comms)
    }
}

fn interrupt_attempts_for_worktree(
    tx: &Transaction<'_>,
    worktree_id: &str,
    now: u64,
) -> Result<bool, RepositoryError> {
    let changed = tx.execute(
        "UPDATE attempts SET status = 'INTERRUPTED', ended_at = ?1,
            summary = CASE WHEN summary = '' THEN 'daemon restarted' ELSE summary END
         WHERE worktree_id = ?2 AND status = 'Running'",
        params![now, worktree_id],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    tx.execute(
        "UPDATE worktrees SET writer_lease_id = NULL WHERE id = ?1",
        params![worktree_id],
    )?;
    tx.execute(
        "UPDATE tasks
         SET active_attempt_id = NULL, writer_lease_id = NULL, updated_at = ?1
         WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)
           AND active_attempt_id IN (
               SELECT id FROM attempts
               WHERE worktree_id = ?2 AND status = 'INTERRUPTED'
           )",
        params![now, worktree_id],
    )?;
    Ok(true)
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

fn upsert_lease(
    tx: &Transaction<'_>,
    request: &WorktreeLeaseRequest,
) -> Result<WorktreeLease, RepositoryError> {
    let existing = read_lease(tx, &request.worktree_id)?;
    if let Some(current) = &existing
        && current.expires_at > request.now
        && current.run_id != request.run_id
    {
        return Err(RepositoryError::LeaseConflict);
    }
    let last_epoch = tx
        .query_row(
            "SELECT last_epoch FROM worktree_lease_epochs WHERE worktree_id = ?1",
            params![request.worktree_id],
            |row| row.get::<_, u64>(0),
        )
        .optional()?
        .unwrap_or(0);
    let floor = existing
        .as_ref()
        .map(|lease| lease.lease_epoch)
        .unwrap_or(0)
        .max(last_epoch);
    let epoch = floor.saturating_add(1);
    let lease = WorktreeLease {
        worktree_id: request.worktree_id.clone(),
        issue_id: request.issue_id.clone(),
        run_id: request.run_id.clone(),
        lease_epoch: epoch,
        owner_role: request.owner_role,
        daemon_instance_id: request.daemon_instance_id.clone(),
        child_pid: request.child_pid,
        child_start_ts: request.child_start_ts,
        acquired_at: request.now,
        heartbeat_at: request.now,
        expires_at: request.now.saturating_add(30_000),
    };
    replace_lease(tx, &lease)?;
    Ok(lease)
}

fn replace_lease(tx: &Transaction<'_>, lease: &WorktreeLease) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO worktree_leases
            (worktree_id, issue_id, run_id, lease_epoch, owner_role,
             daemon_instance_id, child_pid, child_start_ts, acquired_at,
             heartbeat_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(worktree_id) DO UPDATE SET
            issue_id = excluded.issue_id,
            run_id = excluded.run_id,
            lease_epoch = excluded.lease_epoch,
            owner_role = excluded.owner_role,
            daemon_instance_id = excluded.daemon_instance_id,
            child_pid = excluded.child_pid,
            child_start_ts = excluded.child_start_ts,
            acquired_at = excluded.acquired_at,
            heartbeat_at = excluded.heartbeat_at,
            expires_at = excluded.expires_at",
        params![
            lease.worktree_id,
            lease.issue_id,
            lease.run_id,
            lease.lease_epoch,
            lease.owner_role.as_str(),
            lease.daemon_instance_id,
            lease.child_pid,
            lease.child_start_ts,
            lease.acquired_at,
            lease.heartbeat_at,
            lease.expires_at,
        ],
    )?;
    tx.execute(
        "INSERT INTO worktree_lease_epochs (worktree_id, last_epoch)
         VALUES (?1, ?2)
         ON CONFLICT(worktree_id) DO UPDATE SET
            last_epoch = MAX(worktree_lease_epochs.last_epoch, excluded.last_epoch)",
        params![lease.worktree_id, lease.lease_epoch],
    )?;
    Ok(())
}

fn validate_lease(
    connection: &Connection,
    worktree_id: &str,
    run_id: &str,
    lease_epoch: u64,
    now: u64,
    expected_owner: Option<LeaseOwnerRole>,
) -> Result<WorktreeLease, RepositoryError> {
    let lease = read_lease(connection, worktree_id)?.ok_or(RepositoryError::StaleLease)?;
    if lease.run_id != run_id
        || lease.lease_epoch != lease_epoch
        || lease.expires_at <= now
        || expected_owner.is_some_and(|expected| lease.owner_role != expected)
    {
        return Err(RepositoryError::StaleLease);
    }
    Ok(lease)
}

fn read_lease(
    connection: &Connection,
    worktree_id: &str,
) -> Result<Option<WorktreeLease>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at
             FROM worktree_leases WHERE worktree_id = ?1",
            params![worktree_id],
            read_lease_row,
        )
        .optional()?)
}

fn read_lease_for_run(
    connection: &Connection,
    run_id: &str,
) -> Result<Option<WorktreeLease>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at
             FROM worktree_leases WHERE run_id = ?1
             ORDER BY acquired_at DESC LIMIT 1",
            params![run_id],
            read_lease_row,
        )
        .optional()?)
}

fn read_lease_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorktreeLease> {
    Ok(WorktreeLease {
        worktree_id: row.get(0)?,
        issue_id: row.get(1)?,
        run_id: row.get(2)?,
        lease_epoch: row.get(3)?,
        owner_role: LeaseOwnerRole::parse(&row.get::<_, String>(4)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        daemon_instance_id: row.get(5)?,
        child_pid: row.get(6)?,
        child_start_ts: row.get(7)?,
        acquired_at: row.get(8)?,
        heartbeat_at: row.get(9)?,
        expires_at: row.get(10)?,
    })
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

fn read_approval_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalAction> {
    Ok(ApprovalAction {
        approval_id: row.get(0)?,
        run_id: row.get(1)?,
        issue_id: row.get(2)?,
        worktree_id: row.get(3)?,
        action_type: row.get(4)?,
        command: row.get(5)?,
        status: match row.get::<_, String>(6)?.as_str() {
            "PENDING" => ApprovalStatus::Pending,
            "APPROVED" => ApprovalStatus::Approved,
            "REJECTED" => ApprovalStatus::Rejected,
            _ => return Err(rusqlite::Error::InvalidQuery),
        },
        lease_epoch: row.get(7)?,
        idempotency_key: row.get(8)?,
        decision_idempotency_key: row.get(9)?,
        requested_at: row.get(10)?,
        decided_at: row.get(11)?,
        decided_by: row.get(12)?,
    })
}

fn read_approval_by_key(
    connection: &Connection,
    key: &str,
) -> Result<Option<ApprovalAction>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                    status, lease_epoch, idempotency_key, decision_idempotency_key,
                    requested_at, decided_at, decided_by
             FROM workflow_approvals WHERE idempotency_key = ?1",
            params![key],
            read_approval_row,
        )
        .optional()?)
}

fn read_approval(
    connection: &Connection,
    approval_id: &str,
) -> Result<Option<ApprovalAction>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                    status, lease_epoch, idempotency_key, decision_idempotency_key,
                    requested_at, decided_at, decided_by
             FROM workflow_approvals WHERE approval_id = ?1",
            params![approval_id],
            read_approval_row,
        )
        .optional()?)
}

fn insert_approval(tx: &Transaction<'_>, approval: &ApprovalAction) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO workflow_approvals
            (approval_id, run_id, issue_id, worktree_id, action_type, command, status,
             lease_epoch, idempotency_key, decision_idempotency_key, requested_at,
             decided_at, decided_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            approval.approval_id,
            approval.run_id,
            approval.issue_id,
            approval.worktree_id,
            approval.action_type,
            approval.command,
            approval.status.as_str(),
            approval.lease_epoch,
            approval.idempotency_key,
            approval.decision_idempotency_key,
            approval.requested_at,
            approval.decided_at,
            approval.decided_by,
        ],
    )?;
    Ok(())
}

fn update_approval(tx: &Transaction<'_>, approval: &ApprovalAction) -> Result<(), RepositoryError> {
    tx.execute(
        "UPDATE workflow_approvals
         SET status = ?2, decision_idempotency_key = ?3, decided_at = ?4, decided_by = ?5
         WHERE approval_id = ?1",
        params![
            approval.approval_id,
            approval.status.as_str(),
            approval.decision_idempotency_key,
            approval.decided_at,
            approval.decided_by,
        ],
    )?;
    Ok(())
}

fn read_interjection(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowInterjection> {
    Ok(WorkflowInterjection {
        interjection_id: row.get(0)?,
        run_id: row.get(1)?,
        instruction: row.get(2)?,
        mode: InterjectionMode::parse(&row.get::<_, String>(3)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        status: row.get(4)?,
        idempotency_key: row.get(5)?,
        lease_epoch: row.get(6)?,
        loop_index: row.get(7)?,
        created_at: row.get(8)?,
        applied_at: row.get(9)?,
    })
}

fn read_interjection_by_key(
    connection: &Connection,
    key: &str,
) -> Result<Option<WorkflowInterjection>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT interjection_id, run_id, instruction, mode, status, idempotency_key,
                    lease_epoch, loop_index, created_at, applied_at
             FROM workflow_interjections WHERE idempotency_key = ?1",
            params![key],
            read_interjection,
        )
        .optional()?)
}

fn insert_interjection(
    tx: &Transaction<'_>,
    interjection: &WorkflowInterjection,
) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO workflow_interjections
            (interjection_id, run_id, instruction, mode, status, idempotency_key,
             lease_epoch, loop_index, created_at, applied_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            interjection.interjection_id,
            interjection.run_id,
            interjection.instruction,
            interjection.mode.as_str(),
            interjection.status,
            interjection.idempotency_key,
            interjection.lease_epoch,
            interjection.loop_index,
            interjection.created_at,
            interjection.applied_at,
        ],
    )?;
    Ok(())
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

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadHandoffPayload {
    #[serde(default)]
    kind: String,
    task_title: String,
    worktree_id: String,
    worktree_path: String,
    branch: String,
    #[serde(default)]
    checkpoint_ref: Option<String>,
    #[serde(default)]
    checkpoint_commit: Option<String>,
    #[serde(default)]
    reviewer_decision: Option<String>,
    #[serde(default)]
    reviewer_summary: Option<String>,
    goal: String,
    #[serde(default)]
    constraints: Vec<String>,
}

fn handoff_from_comm(comm: BotComm) -> Result<ThreadHandoff, RepositoryError> {
    let payload: ThreadHandoffPayload = serde_json::from_str(&comm.payload_json)
        .map_err(|error| RepositoryError::Invalid(format!("Handoff 载荷无法解析：{error}")))?;
    Ok(ThreadHandoff {
        handoff_id: comm.comm_id.clone(),
        run_id: comm.run_id.clone(),
        issue_id: comm.issue_id.clone(),
        task_title: payload.task_title,
        worktree_id: payload.worktree_id,
        worktree_path: payload.worktree_path,
        branch: payload.branch,
        checkpoint_ref: payload.checkpoint_ref,
        checkpoint_commit: payload.checkpoint_commit,
        reviewer_decision: payload.reviewer_decision,
        reviewer_summary: payload.reviewer_summary,
        goal: payload.goal,
        constraints: payload.constraints,
        from_actor: comm.from_actor.clone(),
        to_actor: comm.to_actor.clone(),
        created_at: comm.created_at,
        comm,
    })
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

fn clear_git_index_lock(worktree: &Path) {
    let dot_git = worktree.join(".git");
    let git_dir = if dot_git.is_dir() {
        Some(dot_git)
    } else {
        fs::read_to_string(&dot_git).ok().and_then(|text| {
            text.strip_prefix("gitdir:")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| {
                    let path = PathBuf::from(value);
                    if path.is_absolute() {
                        path
                    } else {
                        worktree.join(path)
                    }
                })
        })
    };
    if let Some(git_dir) = git_dir {
        let lock = git_dir.join("index.lock");
        if fs::symlink_metadata(&lock).is_ok_and(|metadata| metadata.file_type().is_file()) {
            let _ = fs::remove_file(&lock);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::{
        AttemptRecord, AttemptRole, AttemptStatus, BoardRepository, BoardStatus, BoardTask,
        WorktreeRecord,
    };

    struct Fixture {
        _directory: PathBuf,
        repository: SqliteBoardRepository,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "agentterm-automation-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&directory).unwrap();
            let repository = SqliteBoardRepository::open(directory.join("board.sqlite3")).unwrap();
            repository
                .create_task(&BoardTask {
                    id: "task-1".into(),
                    project_id: "project-1".into(),
                    title: "自动流转".into(),
                    status: BoardStatus::Todo,
                    max_review_rounds: 3,
                    review_round: 0,
                    human_approved: false,
                    active_attempt_id: None,
                    writer_lease_id: None,
                    created_at: 1,
                    updated_at: 1,
                })
                .unwrap();
            repository
                .attach_worktree(&WorktreeRecord {
                    id: "worktree-1".into(),
                    task_id: "task-1".into(),
                    path: directory.join("worktree").to_string_lossy().into_owned(),
                    branch: "agentterm/task-1".into(),
                    writer_lease_id: None,
                    archived: false,
                })
                .unwrap();
            Self {
                _directory: directory,
                repository,
            }
        }

        fn dispatch(&self, daemon: &str, macro_loops: u32, now: u64) -> WorkflowDispatchResult {
            self.repository
                .dispatch_workflow(&WorkflowDispatch {
                    run_id: String::new(),
                    issue_id: "issue-1".into(),
                    task_id: "task-1".into(),
                    worktree_id: "worktree-1".into(),
                    daemon_instance_id: daemon.into(),
                    budgets: crate::automation::WorkflowBudgets {
                        max_loops: macro_loops,
                        ..Default::default()
                    },
                    child_pid: None,
                    child_start_ts: None,
                    now,
                })
                .unwrap()
        }

        fn coder(
            &self,
            run_id: &str,
            epoch: u64,
            diff: &str,
            now: u64,
        ) -> WorkflowTransitionResult {
            self.repository
                .record_coder_result(&CoderResult {
                    run_id: run_id.into(),
                    lease_epoch: epoch,
                    thread_id: "thread-1".into(),
                    commit_sha: format!("commit-{diff}"),
                    base_sha: "base".into(),
                    diff_sha: diff.into(),
                    exit_code: 0,
                    stderr_tail: String::new(),
                    now,
                })
                .unwrap()
        }

        fn review(
            &self,
            run_id: &str,
            epoch: u64,
            decision: crate::automation::ReviewDecision,
            now: u64,
        ) -> WorkflowTransitionResult {
            self.repository
                .record_reviewer_decision(&ReviewerResult {
                    run_id: run_id.into(),
                    lease_epoch: epoch,
                    decision,
                    summary: "review".into(),
                    now,
                })
                .unwrap()
        }
    }

    #[test]
    fn duplicate_dispatch_is_idempotent_while_the_issue_is_active() {
        let fixture = Fixture::new("idempotent");
        let first = fixture.dispatch("daemon-a", 3, 1_000);
        let second = fixture.dispatch("daemon-a", 3, 1_001);
        assert!(first.created);
        assert!(!second.created);
        assert_eq!(first.run.id, second.run.id);
        assert_eq!(
            fixture
                .repository
                .list_bot_comms(&BotCommsQuery::default())
                .unwrap()
                .runs
                .len(),
            1
        );
    }

    #[test]
    fn stale_lease_epoch_is_rejected() {
        let fixture = Fixture::new("stale");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let error = fixture
            .repository
            .record_coder_result(&CoderResult {
                run_id: dispatch.run.id,
                lease_epoch: dispatch.lease.lease_epoch.saturating_add(1),
                thread_id: "thread-1".into(),
                commit_sha: "commit".into(),
                base_sha: "base".into(),
                diff_sha: "diff".into(),
                exit_code: 0,
                stderr_tail: String::new(),
                now: 2_000,
            })
            .unwrap_err();
        assert!(matches!(error, RepositoryError::StaleLease));
    }

    #[test]
    fn high_risk_actions_require_idempotent_human_approval() {
        assert_eq!(
            high_risk_action_type("cd repo && git -C repo push origin main"),
            Some("git_push")
        );
        assert_eq!(
            high_risk_action_type("env CI=1 gh pr create --fill"),
            Some("gh_pr_create")
        );
        assert_eq!(
            high_risk_action_type("pnpm --filter web publish"),
            Some("package_publish")
        );
        assert_eq!(high_risk_action_type("git branch push"), None);
        assert_eq!(high_risk_action_type("echo git push"), None);

        let fixture = Fixture::new("approval-gate");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let rejected = fixture
            .repository
            .request_action_approval(&ApprovalActionRequest {
                run_id: dispatch.run.id.clone(),
                action_type: "git_push".into(),
                command: "git status".into(),
                lease_epoch: dispatch.lease.lease_epoch,
                idempotency_key: "not-high-risk".into(),
                now: 1_100,
            });
        assert!(matches!(rejected, Err(RepositoryError::Invalid(_))));

        let request = ApprovalActionRequest {
            run_id: dispatch.run.id.clone(),
            action_type: "git_push".into(),
            command: "git push origin feat/ui".into(),
            lease_epoch: dispatch.lease.lease_epoch,
            idempotency_key: "push-1".into(),
            now: 1_200,
        };
        let pending = fixture
            .repository
            .request_action_approval(&request)
            .unwrap();
        assert!(pending.created);
        assert_eq!(pending.run.status, WorkflowRunStatus::WaitingApproval);
        assert_eq!(pending.lease_epoch, dispatch.lease.lease_epoch + 1);
        let duplicate_pending = fixture
            .repository
            .request_action_approval(&request)
            .unwrap();
        assert!(!duplicate_pending.created);
        let inbox = fixture.repository.inbox_snapshot().unwrap();
        assert_eq!(inbox.approvals.len(), 1);
        assert_eq!(inbox.items.len(), 1);
        assert_eq!(inbox.items[0].kind, InboxItemKind::PendingHighRiskAction);

        let stale = fixture
            .repository
            .decide_action_approval(&ApprovalDecisionRequest {
                approval_id: pending.approval.approval_id.clone(),
                approve: true,
                lease_epoch: dispatch.lease.lease_epoch,
                idempotency_key: "approve-stale".into(),
                decided_by: "human".into(),
                now: 1_300,
            })
            .unwrap_err();
        assert!(matches!(stale, RepositoryError::StaleLease));

        let decision = ApprovalDecisionRequest {
            approval_id: pending.approval.approval_id.clone(),
            approve: true,
            lease_epoch: pending.lease_epoch,
            idempotency_key: "approve-1".into(),
            decided_by: "human".into(),
            now: 1_400,
        };
        let approved = fixture
            .repository
            .decide_action_approval(&decision)
            .unwrap();
        assert!(!approved.duplicate);
        assert_eq!(approved.run.status, WorkflowRunStatus::Running);
        assert_eq!(approved.lease_epoch, pending.lease_epoch + 1);
        let duplicate_decision = fixture
            .repository
            .decide_action_approval(&decision)
            .unwrap();
        assert!(duplicate_decision.duplicate);

        let second_pending = fixture
            .repository
            .request_action_approval(&ApprovalActionRequest {
                run_id: dispatch.run.id.clone(),
                action_type: "gh_pr_create".into(),
                command: "gh pr create --fill".into(),
                lease_epoch: approved.lease_epoch,
                idempotency_key: "pr-1".into(),
                now: 1_500,
            })
            .unwrap();
        let rejected = fixture
            .repository
            .decide_action_approval(&ApprovalDecisionRequest {
                approval_id: second_pending.approval.approval_id.clone(),
                approve: false,
                lease_epoch: second_pending.lease_epoch,
                idempotency_key: "reject-1".into(),
                decided_by: "human".into(),
                now: 1_600,
            })
            .unwrap();
        assert_eq!(rejected.run.status, WorkflowRunStatus::Interrupted);
        assert_eq!(
            rejected.run.pause_reason.as_deref(),
            Some("APPROVAL_REJECTED")
        );
        assert!(
            fixture
                .repository
                .assert_worktree_lease(
                    "worktree-1",
                    &dispatch.run.id,
                    second_pending.lease_epoch,
                    1_700,
                )
                .is_ok()
        );
        assert!(
            fixture
                .repository
                .release_worktree_lease_if_present(
                    "worktree-1",
                    &dispatch.run.id,
                    second_pending.lease_epoch,
                )
                .unwrap()
        );
        let inbox = fixture.repository.inbox_snapshot().unwrap();
        assert!(inbox.approvals.is_empty());
        assert!(
            inbox
                .items
                .iter()
                .any(|item| item.kind == InboxItemKind::Interrupted)
        );
    }

    #[test]
    fn workflow_interjection_is_idempotent_and_interrupt_advances_epoch() {
        let fixture = Fixture::new("interject");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        fixture
            .repository
            .attach_lease_child(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                4242,
                Some(77),
                1_100,
            )
            .unwrap();
        let queued = WorkflowInterjectRequest {
            run_id: dispatch.run.id.clone(),
            instruction: "下一轮补测试".into(),
            mode: InterjectionMode::QueueNextTurn,
            idempotency_key: "interject-1".into(),
            lease_epoch: dispatch.lease.lease_epoch,
            now: 1_200,
        };
        let first = fixture.repository.interject_workflow(&queued).unwrap();
        assert!(first.created);
        assert_eq!(first.interjection.status, "QUEUED");
        assert_eq!(first.lease_epoch, dispatch.lease.lease_epoch);
        let duplicate = fixture.repository.interject_workflow(&queued).unwrap();
        assert!(!duplicate.created);
        let mut conflicting = queued.clone();
        conflicting.instruction = "不同指令".into();
        assert!(matches!(
            fixture.repository.interject_workflow(&conflicting),
            Err(RepositoryError::Conflict(_))
        ));
        let applied = fixture
            .repository
            .take_next_interjection(&dispatch.run.id)
            .unwrap()
            .unwrap();
        assert_eq!(applied.status, "APPLIED");

        let interrupted = fixture
            .repository
            .interject_workflow(&WorkflowInterjectRequest {
                run_id: dispatch.run.id.clone(),
                instruction: "立即停止并转向".into(),
                mode: InterjectionMode::InterruptAndSteer,
                idempotency_key: "interject-2".into(),
                lease_epoch: dispatch.lease.lease_epoch,
                now: 1_300,
            })
            .unwrap();
        assert_eq!(interrupted.worker_pid, Some(4242));
        assert_eq!(interrupted.lease_epoch, dispatch.lease.lease_epoch + 1);
        assert!(matches!(
            fixture.repository.assert_worktree_lease(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                1_400,
            ),
            Err(RepositoryError::StaleLease)
        ));
        assert!(interrupted.comm.edge_type == BotCommEdgeType::Interjection);

        let advanced = fixture
            .repository
            .interject_workflow(&WorkflowInterjectRequest {
                run_id: dispatch.run.id.clone(),
                instruction: "再次转向".into(),
                mode: InterjectionMode::InterruptAndSteer,
                idempotency_key: "interject-3".into(),
                lease_epoch: interrupted.lease_epoch,
                now: 1_500,
            })
            .unwrap();
        assert_eq!(advanced.lease_epoch, interrupted.lease_epoch + 1);
        let replay = fixture
            .repository
            .interject_workflow(&WorkflowInterjectRequest {
                run_id: dispatch.run.id.clone(),
                instruction: "立即停止并转向".into(),
                mode: InterjectionMode::InterruptAndSteer,
                idempotency_key: "interject-2".into(),
                lease_epoch: advanced.lease_epoch,
                now: 1_600,
            })
            .unwrap();
        assert!(!replay.created);
        assert_eq!(replay.lease_epoch, interrupted.lease_epoch);
    }

    #[test]
    fn lease_epoch_stays_monotonic_after_release_and_reacquire() {
        let fixture = Fixture::new("monotonic-epoch");
        let first = fixture.dispatch("daemon-a", 3, 1_000);
        fixture
            .repository
            .release_worktree_lease("worktree-1", &first.run.id, first.lease.lease_epoch, 1_100)
            .unwrap();
        let second = fixture
            .repository
            .acquire_worktree_lease(&WorktreeLeaseRequest {
                worktree_id: "worktree-1".into(),
                issue_id: "issue-1".into(),
                run_id: "run-2".into(),
                owner_role: LeaseOwnerRole::Coder,
                daemon_instance_id: "daemon-b".into(),
                child_pid: None,
                child_start_ts: None,
                now: 2_000,
            })
            .unwrap();
        assert_eq!(first.lease.lease_epoch, 1);
        assert_eq!(second.lease_epoch, 2);
        let stale = fixture
            .repository
            .assert_worktree_lease("worktree-1", &first.run.id, first.lease.lease_epoch, 2_100)
            .unwrap_err();
        assert!(matches!(stale, RepositoryError::StaleLease));

        fixture
            .repository
            .release_worktree_lease("worktree-1", "run-2", second.lease_epoch, 2_200)
            .unwrap();
        let third = fixture
            .repository
            .acquire_worktree_lease(&WorktreeLeaseRequest {
                worktree_id: "worktree-1".into(),
                issue_id: "issue-1".into(),
                run_id: "run-3".into(),
                owner_role: LeaseOwnerRole::Coder,
                daemon_instance_id: "daemon-c".into(),
                child_pid: None,
                child_start_ts: None,
                now: 3_000,
            })
            .unwrap();
        assert_eq!(third.lease_epoch, 3);
    }

    #[test]
    fn lease_renewal_skips_a_dead_child() {
        let fixture = Fixture::new("dead-renewal");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        fixture
            .repository
            .attach_lease_child(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                4242,
                None,
                1_100,
            )
            .unwrap();
        assert_eq!(
            fixture
                .repository
                .renew_daemon_leases_checked("daemon-a", 5_000, 30, |_, _| false)
                .unwrap(),
            0
        );
        assert_eq!(
            fixture
                .repository
                .renew_daemon_leases_checked("daemon-a", 5_000, 30, |pid, started| {
                    pid == 4242 && started == 0
                })
                .unwrap(),
            1
        );
    }

    #[test]
    fn max_loops_is_bounded_for_server_dispatch() {
        let fixture = Fixture::new("max-loops-validation");
        for max_loops in [0, 13] {
            let error = fixture
                .repository
                .dispatch_workflow(&WorkflowDispatch {
                    run_id: String::new(),
                    issue_id: "issue-1".into(),
                    task_id: "task-1".into(),
                    worktree_id: "worktree-1".into(),
                    daemon_instance_id: "daemon-a".into(),
                    budgets: crate::automation::WorkflowBudgets {
                        max_loops,
                        ..Default::default()
                    },
                    child_pid: None,
                    child_start_ts: None,
                    now: 1_000,
                })
                .unwrap_err();
            assert!(matches!(error, RepositoryError::Invalid(_)));
        }
    }

    #[test]
    fn blocked_dispatch_policy_pauses_without_holding_a_lease() {
        let fixture = Fixture::new("blocked-dispatch");
        fixture
            .repository
            .set_bot_comm_policy(&BotCommPolicyUpdate {
                from_role: "SYSTEM".into(),
                to_role: "CODER".into(),
                edge_type: BotCommEdgeType::Handoff,
                allowed: false,
                now: 900,
            })
            .unwrap();
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        assert_eq!(dispatch.run.status, WorkflowRunStatus::Paused);
        assert_eq!(dispatch.run.pause_reason.as_deref(), Some("POLICY_BLOCKED"));
        assert_eq!(
            dispatch.comms[0].delivery_status,
            BotCommDeliveryStatus::BlockedPolicy
        );
        assert!(matches!(
            fixture.repository.assert_worktree_lease(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                1_100
            ),
            Err(RepositoryError::StaleLease)
        ));
    }

    #[test]
    fn startup_recovery_interrupts_runs_without_a_lease() {
        let fixture = Fixture::new("lease-less-run");
        let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
        fixture
            .repository
            .release_worktree_lease(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                1_100,
            )
            .unwrap();
        let comms = fixture
            .repository
            .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
            .unwrap();
        assert_eq!(comms.len(), 1);
        let snapshot = fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap();
        assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Interrupted);
        assert_eq!(
            snapshot.runs[0].pause_reason.as_deref(),
            Some("ORPHAN_RECOVERED")
        );
    }

    #[test]
    fn recovery_clears_lease_pointers_and_waiting_runs() {
        let fixture = Fixture::new("recovery-pointers");
        for (run_id, issue_id, status) in [
            ("run-waiting", "issue-waiting", "WAITING_APPROVAL"),
            ("run-queued", "issue-queued", "QUEUED"),
        ] {
            fixture
                .repository
                .connection_guard()
                .unwrap()
                .execute(
                    "INSERT INTO workflow_runs
                     (id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                      current_turns, max_turns, max_wall_secs, started_at, updated_at)
                     VALUES (?1, ?2, 'task-1', 'worktree-1', ?3, 1, 3, 0, 8, 1800, 10, 10)",
                    params![run_id, issue_id, status],
                )
                .unwrap();
        }
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        fixture
            .repository
            .release_worktree_lease(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                1_100,
            )
            .unwrap();
        fixture
            .repository
            .create_task(&BoardTask {
                id: "task-with-attempt".into(),
                project_id: "project-1".into(),
                title: "恢复指针".into(),
                status: BoardStatus::Todo,
                max_review_rounds: 3,
                review_round: 0,
                human_approved: false,
                active_attempt_id: None,
                writer_lease_id: None,
                created_at: 10,
                updated_at: 10,
            })
            .unwrap();
        fixture
            .repository
            .attach_worktree(&WorktreeRecord {
                id: "worktree-2".into(),
                task_id: "task-with-attempt".into(),
                path: "worktree-2".into(),
                branch: "recovery".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        fixture
            .repository
            .acquire_writer_lease("worktree-2", "lease-2")
            .unwrap();
        fixture
            .repository
            .start_attempt(
                &AttemptRecord {
                    id: "attempt-2".into(),
                    task_id: "task-with-attempt".into(),
                    worktree_id: "worktree-2".into(),
                    role: AttemptRole::Coder,
                    status: AttemptStatus::Running,
                    session_id: None,
                    summary: "running".into(),
                    started_at: 20,
                    ended_at: None,
                },
                Some("lease-2"),
            )
            .unwrap();

        fixture
            .repository
            .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
            .unwrap();
        let snapshot = fixture.repository.snapshot().unwrap();
        let task = snapshot
            .tasks
            .iter()
            .find(|task| task.id == "task-with-attempt")
            .unwrap();
        assert!(task.active_attempt_id.is_none());
        assert!(task.writer_lease_id.is_none());
        let worktree = snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == "worktree-2")
            .unwrap();
        assert!(worktree.writer_lease_id.is_none());
        let runs = fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap()
            .runs;
        for run in runs {
            assert_eq!(run.status, WorkflowRunStatus::Interrupted);
            assert_eq!(run.pause_reason.as_deref(), Some("ORPHAN_RECOVERED"));
        }
    }

    #[test]
    fn startup_recovery_calls_stop_child_when_platform_start_time_is_unknown() {
        let fixture = Fixture::new("unknown-start-time");
        let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
        fixture
            .repository
            .attach_lease_child(
                "worktree-1",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                4242,
                None,
                1_100,
            )
            .unwrap();
        let observed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_seen = std::sync::Arc::clone(&observed);
        fixture
            .repository
            .recover_orphan_leases("daemon-after-restart", 2_000, move |pid, started| {
                assert_eq!(pid, 4242);
                assert_eq!(started, 0);
                stop_seen.store(true, std::sync::atomic::Ordering::SeqCst);
                false
            })
            .unwrap();
        assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn startup_recovery_marks_orphans_interrupted_without_relaunching() {
        let fixture = Fixture::new("recovery");
        let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
        fixture
            .repository
            .acquire_writer_lease("worktree-1", "legacy-lease")
            .unwrap();
        fixture
            .repository
            .start_attempt(
                &AttemptRecord {
                    id: "attempt-1".into(),
                    task_id: "task-1".into(),
                    worktree_id: "worktree-1".into(),
                    role: AttemptRole::Coder,
                    status: AttemptStatus::Running,
                    session_id: None,
                    summary: "running".into(),
                    started_at: 1_001,
                    ended_at: None,
                },
                Some("legacy-lease"),
            )
            .unwrap();

        let comms = fixture
            .repository
            .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
            .unwrap();
        assert_eq!(comms.len(), 1);
        assert!(comms[0].payload_json.contains("\"autoRestarted\":false"));
        let snapshot = fixture.repository.snapshot().unwrap();
        assert_eq!(snapshot.attempts[0].status, AttemptStatus::Interrupted);
        let comms = fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap();
        assert_eq!(comms.runs[0].status, WorkflowRunStatus::Interrupted);
        assert_eq!(
            comms.runs[0].pause_reason.as_deref(),
            Some("ORPHAN_RECOVERED")
        );
        assert_eq!(comms.runs.len(), 1);
        assert_eq!(dispatch.lease.worktree_id, "worktree-1");
    }

    #[test]
    fn request_changes_loops_then_pauses_at_max_loops() {
        let fixture = Fixture::new("max-loops");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let run_id = dispatch.run.id;
        let mut epoch = dispatch.lease.lease_epoch;

        let first = fixture.coder(&run_id, epoch, "diff-1", 1_100);
        epoch = first.lease.lease_epoch;
        let first_review = fixture.review(
            &run_id,
            epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_200,
        );
        assert_eq!(first_review.run.current_loop, 2);
        epoch = first_review.lease.lease_epoch;

        let second = fixture.coder(&run_id, epoch, "diff-2", 1_300);
        epoch = second.lease.lease_epoch;
        let second_review = fixture.review(
            &run_id,
            epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_400,
        );
        assert_eq!(second_review.run.current_loop, 3);
        epoch = second_review.lease.lease_epoch;

        let third = fixture.coder(&run_id, epoch, "diff-3", 1_500);
        epoch = third.lease.lease_epoch;
        let third_review = fixture.review(
            &run_id,
            epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_600,
        );
        assert_eq!(third_review.run.status, WorkflowRunStatus::Paused);
        assert_eq!(third_review.run.pause_reason.as_deref(), Some("MAX_LOOPS"));
        assert_eq!(third_review.circuit_breaker.as_deref(), Some("MAX_LOOPS"));
    }

    #[test]
    fn repeated_diff_sha_pauses_with_noop_circuit_breaker() {
        let fixture = Fixture::new("noop");
        let dispatch = fixture.dispatch("daemon-a", 5, 1_000);
        let run_id = dispatch.run.id;
        let first = fixture.coder(&run_id, dispatch.lease.lease_epoch, "same", 1_100);
        let reviewed = fixture.review(
            &run_id,
            first.lease.lease_epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_200,
        );
        let second = fixture.coder(&run_id, reviewed.lease.lease_epoch, "same", 1_300);
        assert_eq!(second.run.status, WorkflowRunStatus::Paused);
        assert_eq!(second.circuit_breaker.as_deref(), Some("NOOP_DIFF"));
    }

    #[test]
    fn disabled_policy_blocks_review_loop_route_and_records_it() {
        let fixture = Fixture::new("policy");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        fixture
            .repository
            .set_bot_comm_policy(&BotCommPolicyUpdate {
                from_role: "REVIEWER_SNAPSHOT".into(),
                to_role: "CODER".into(),
                edge_type: BotCommEdgeType::ReviewLoop,
                allowed: false,
                now: 1_050,
            })
            .unwrap();
        let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
        let blocked = fixture.review(
            &dispatch.run.id,
            coder.lease.lease_epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_200,
        );
        assert_eq!(blocked.run.status, WorkflowRunStatus::Paused);
        assert_eq!(blocked.run.pause_reason.as_deref(), Some("POLICY_BLOCKED"));
        assert_eq!(
            blocked.comms[0].delivery_status,
            BotCommDeliveryStatus::BlockedPolicy
        );
    }

    #[test]
    fn heartbeat_extends_ttl_without_changing_the_fence_epoch() {
        let fixture = Fixture::new("heartbeat");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let renewed = fixture
            .repository
            .heartbeat_worktree_lease(
                &dispatch.lease.worktree_id,
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                20_000,
                crate::automation::LEASE_TTL_SECS,
            )
            .unwrap();
        assert_eq!(renewed.lease_epoch, dispatch.lease.lease_epoch);
        assert_eq!(renewed.heartbeat_at, 20_000);
        assert_eq!(renewed.expires_at, 50_000);
    }

    #[test]
    fn bot_comm_payload_removes_terminal_control_sequences() {
        let fixture = Fixture::new("payload");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let comm = fixture
            .repository
            .route_bot_comm(&BotComm {
                comm_id: String::new(),
                run_id: dispatch.run.id,
                issue_id: dispatch.run.issue_id,
                from_actor: "CODER".into(),
                to_actor: "REVIEWER_SNAPSHOT".into(),
                edge_type: BotCommEdgeType::ReviewLoop,
                loop_index: 1,
                delivery_status: BotCommDeliveryStatus::Queued,
                idempotency_key: "manual-comm".into(),
                payload_json: serde_json::json!({
                    "summary": "\u{1b}[31mred\u{1b}[0m\u{1b}]0;title\u{7}ok\u{1b}]8;;link\u{1b}\\end"
                })
                .to_string(),
                created_at: 2_000,
                delivered_at: None,
            })
            .unwrap();
        assert!(!comm.payload_json.contains('\u{1b}'));
        assert!(comm.payload_json.contains("red"));
    }

    #[test]
    fn automation_schema_upgrades_an_existing_version_one_database_in_place() {
        let fixture = Fixture::new("migration");
        let path = fixture.repository.path().to_path_buf();
        drop(fixture);
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE bot_comm_policies;
                     DROP TABLE bot_comms;
                     DROP TABLE thread_checkpoints;
                     DROP TABLE worktree_leases;
                     DROP TABLE workflow_runs;
                     UPDATE repository_meta SET value = 1 WHERE key = 'schema_version';",
                )
                .unwrap();
        }

        let reopened = SqliteBoardRepository::open(&path).unwrap();
        let snapshot = reopened.snapshot().unwrap();
        assert_eq!(snapshot.schema_version, 2);
        assert_eq!(snapshot.tasks.len(), 1);
        assert_eq!(
            reopened
                .connection_guard()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM bot_comm_policies", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            3
        );
    }

    #[test]
    fn legacy_workflow_runs_columns_are_added_incrementally() {
        let fixture = Fixture::new("legacy-columns");
        let path = fixture.repository.path().to_path_buf();
        drop(fixture);
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP TABLE workflow_runs;
                 CREATE TABLE workflow_runs (
                     id TEXT PRIMARY KEY,
                     issue_id TEXT NOT NULL,
                     task_id TEXT NOT NULL,
                     worktree_id TEXT,
                     status TEXT NOT NULL,
                     current_loop INTEGER NOT NULL DEFAULT 0,
                     max_loops INTEGER NOT NULL DEFAULT 3,
                     current_turns INTEGER NOT NULL DEFAULT 0,
                     max_turns INTEGER NOT NULL DEFAULT 8,
                     max_wall_secs INTEGER NOT NULL DEFAULT 1800,
                     started_at INTEGER NOT NULL,
                     updated_at INTEGER NOT NULL
                 );",
            )
            .unwrap();
        drop(connection);

        let reopened = SqliteBoardRepository::open(&path).unwrap();
        let columns = {
            let guard = reopened.connection_guard().unwrap();
            let mut statement = guard.prepare("PRAGMA table_info(workflow_runs)").unwrap();
            statement
                .query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<HashSet<_>, _>>()
                .unwrap()
        };
        for column in [
            "last_diff_sha",
            "pause_reason",
            "consecutive_nonzero_exits",
            "noop_diff_count",
            "decision_repair_attempts",
        ] {
            assert!(columns.contains(column), "missing {column}");
        }
    }

    #[test]
    fn malformed_reviewer_output_gets_one_repair_attempt_then_pauses() {
        let fixture = Fixture::new("review-repair");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
        let first = fixture
            .repository
            .record_invalid_reviewer_output(&dispatch.run.id, coder.lease.lease_epoch, 1_200)
            .unwrap();
        assert!(first.circuit_breaker.is_none());
        assert_eq!(first.run.decision_repair_attempts, 1);
        let second = fixture
            .repository
            .record_invalid_reviewer_output(&dispatch.run.id, coder.lease.lease_epoch, 1_300)
            .unwrap();
        assert_eq!(
            second.circuit_breaker.as_deref(),
            Some("INVALID_REVIEW_DECISION")
        );
        assert_eq!(second.run.status, WorkflowRunStatus::Paused);
    }

    #[test]
    fn wall_budget_is_checked_before_dispatching_the_next_coder_loop() {
        let fixture = Fixture::new("max-wall");
        let dispatch = fixture
            .repository
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: "issue-1".into(),
                task_id: "task-1".into(),
                worktree_id: "worktree-1".into(),
                daemon_instance_id: "daemon-a".into(),
                budgets: crate::automation::WorkflowBudgets {
                    max_loops: 3,
                    max_turns: 8,
                    max_wall_secs: 10,
                },
                child_pid: None,
                child_start_ts: None,
                now: 1_000,
            })
            .unwrap();
        let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
        let reviewed = fixture.review(
            &dispatch.run.id,
            coder.lease.lease_epoch,
            crate::automation::ReviewDecision::RequestChanges,
            12_000,
        );
        assert_eq!(reviewed.run.status, WorkflowRunStatus::Paused);
        assert_eq!(reviewed.run.pause_reason.as_deref(), Some("MAX_WALL_SECS"));
    }

    #[test]
    fn provider_rate_limit_backs_off_and_clears() {
        let fixture = Fixture::new("rate-limit");
        let report = ProviderRateLimitReport {
            provider: "codex".into(),
            http_status: Some(429),
            reason: "429 too many requests".into(),
            retry_after_ms: None,
            now: 1_000,
        };
        let first = fixture
            .repository
            .record_provider_rate_limit(&report)
            .unwrap();
        assert_eq!(first.state, "RATE_LIMITED");
        assert_eq!(first.attempts, 1);
        assert_eq!(first.retry_at, 1_000 + RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
        let status = fixture
            .repository
            .runtime_status_snapshot(2, 5_000)
            .unwrap();
        assert_eq!(status.max_workers, 2);
        assert_eq!(status.rate_limits.len(), 1);
        let second = fixture
            .repository
            .record_provider_rate_limit(&ProviderRateLimitReport {
                now: 5_000,
                ..report
            })
            .unwrap();
        assert_eq!(second.attempts, 2);
        assert!(second.backoff_ms > first.backoff_ms);
        assert!(
            fixture
                .repository
                .clear_provider_rate_limit("codex")
                .unwrap()
        );
        assert!(
            fixture
                .repository
                .runtime_status_snapshot(2, 6_000)
                .unwrap()
                .rate_limits
                .is_empty()
        );
    }

    #[test]
    fn provider_rate_limit_keeps_exponential_backoff_after_retry_deadline() {
        let fixture = Fixture::new("rate-limit-exponential");
        let report = ProviderRateLimitReport {
            provider: "codex".into(),
            http_status: Some(429),
            reason: "429 too many requests".into(),
            retry_after_ms: None,
            now: 1_000,
        };
        let first = fixture
            .repository
            .record_provider_rate_limit(&report)
            .unwrap();
        assert_eq!(first.attempts, 1);
        assert_eq!(first.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
        // Real retries happen only after the previous window has elapsed.
        let second = fixture
            .repository
            .record_provider_rate_limit(&ProviderRateLimitReport {
                now: first.retry_at,
                ..report.clone()
            })
            .unwrap();
        assert_eq!(second.attempts, 2);
        assert_eq!(second.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS * 2);
        assert_eq!(second.retry_at, first.retry_at + second.backoff_ms);
        let third = fixture
            .repository
            .record_provider_rate_limit(&ProviderRateLimitReport {
                now: second.retry_at + 250,
                ..report.clone()
            })
            .unwrap();
        assert_eq!(third.attempts, 3);
        assert_eq!(third.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS * 4);
        // An idle gap beyond the decay window starts a fresh chain.
        let stale = fixture
            .repository
            .record_provider_rate_limit(&ProviderRateLimitReport {
                now: third.retry_at + RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS + 1,
                ..report.clone()
            })
            .unwrap();
        assert_eq!(stale.attempts, 1);
        // A success clears the record, so the next 429 also starts at one.
        assert!(
            fixture
                .repository
                .clear_provider_rate_limit("codex")
                .unwrap()
        );
        let after_clear = fixture
            .repository
            .record_provider_rate_limit(&ProviderRateLimitReport {
                now: stale.retry_at + 1_000,
                ..report
            })
            .unwrap();
        assert_eq!(after_clear.attempts, 1);
        assert_eq!(after_clear.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
    }

    #[test]
    fn detached_lease_child_keeps_heartbeat_renewing_during_backoff() {
        let fixture = Fixture::new("detached-lease");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let worktree = "worktree-1";
        let run_id = dispatch.run.id.clone();
        let epoch = dispatch.lease.lease_epoch;
        fixture
            .repository
            .attach_lease_child(worktree, &run_id, epoch, 424_242, Some(1_000), 1_000)
            .unwrap();
        // While the lease still points at a dead child the heartbeat skips it.
        let skipped = fixture
            .repository
            .renew_daemon_leases_checked(
                "daemon-a",
                20_000,
                crate::automation::LEASE_TTL_SECS,
                |_, _| false,
            )
            .unwrap();
        assert_eq!(skipped, 0);
        let detached = fixture
            .repository
            .detach_lease_child(worktree, &run_id, epoch, 20_000)
            .unwrap();
        assert_eq!(detached.child_pid, None);
        assert_eq!(detached.child_start_ts, None);
        assert_eq!(detached.expires_at, 50_000);
        for (now, expected_expiry) in [(40_000, 70_000), (60_000, 90_000)] {
            let renewed = fixture
                .repository
                .renew_daemon_leases_checked(
                    "daemon-a",
                    now,
                    crate::automation::LEASE_TTL_SECS,
                    |_, _| false,
                )
                .unwrap();
            assert_eq!(renewed, 1);
            let lease = fixture
                .repository
                .assert_worktree_lease(worktree, &run_id, epoch, now)
                .unwrap();
            assert_eq!(lease.expires_at, expected_expiry);
            assert_eq!(lease.child_pid, None);
        }
        assert!(
            fixture
                .repository
                .assert_worktree_lease(worktree, &run_id, epoch, 80_000)
                .is_ok()
        );
    }

    #[test]
    fn thread_handoff_list_filters_kind_before_sql_limit() {
        let fixture = Fixture::new("thread-handoff-limit");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let run_id = dispatch.run.id.clone();
        let request = ThreadHandoffRequest {
            run_id: run_id.clone(),
            from_actor: "CODER".into(),
            to_actor: "NEXT_THREAD".into(),
            goal: "保留历史交接".into(),
            constraints: Vec::new(),
            idempotency_key: "early-handoff".into(),
            now: 2_000,
        };
        let (handoff, created) = fixture.repository.create_thread_handoff(&request).unwrap();
        assert!(created);
        {
            let mut connection = fixture.repository.connection.lock().unwrap();
            let tx = write_transaction(&mut connection).unwrap();
            for index in 0..60_u32 {
                let comm = BotComm {
                    comm_id: format!("comm-dispatch-filler-{index:02}"),
                    run_id: run_id.clone(),
                    issue_id: "issue-1".into(),
                    from_actor: "SYSTEM".into(),
                    to_actor: "CODER".into(),
                    edge_type: BotCommEdgeType::Handoff,
                    loop_index: 1,
                    delivery_status: BotCommDeliveryStatus::Delivered,
                    idempotency_key: format!("dispatch:filler:{index:02}"),
                    payload_json: serde_json::json!({ "kind": "dispatch", "taskId": "task-1" })
                        .to_string(),
                    created_at: 10_000 + u64::from(index),
                    delivered_at: None,
                };
                insert_bot_comm(&tx, comm.clone()).unwrap();
                // Also fill the per-run window with non-handoff transport rows.
                let mut per_run = comm;
                per_run.comm_id = format!("comm-run-dispatch-filler-{index:02}");
                per_run.idempotency_key = format!("dispatch:run-filler:{index:02}");
                insert_bot_comm(&tx, per_run).unwrap();
            }
            tx.commit().unwrap();
        }
        let all = fixture
            .repository
            .list_thread_handoffs(&ThreadHandoffQuery {
                run_id: None,
                limit: None,
            })
            .unwrap();
        assert_eq!(all.items.len(), 1);
        assert_eq!(all.items[0].handoff_id, handoff.handoff_id);
        let by_run = fixture
            .repository
            .list_thread_handoffs(&ThreadHandoffQuery {
                run_id: Some(run_id),
                limit: None,
            })
            .unwrap();
        assert_eq!(by_run.items.len(), 1);
        assert_eq!(by_run.items[0].handoff_id, handoff.handoff_id);
    }

    #[test]
    fn thread_handoff_uses_checkpoint_review_and_idempotency() {
        let fixture = Fixture::new("thread-handoff");
        let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
        let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
        let _reviewed = fixture.review(
            &dispatch.run.id,
            coder.lease.lease_epoch,
            crate::automation::ReviewDecision::RequestChanges,
            1_200,
        );
        let request = ThreadHandoffRequest {
            run_id: dispatch.run.id.clone(),
            from_actor: String::new(),
            to_actor: String::new(),
            goal: String::new(),
            constraints: vec![
                "必须保留现有人工审批".into(),
                "OPENAI_API_KEY=sk-test-secret-value".into(),
            ],
            idempotency_key: "handoff-1".into(),
            now: 1_300,
        };
        let (handoff, created) = fixture.repository.create_thread_handoff(&request).unwrap();
        assert!(created);
        assert_eq!(handoff.task_title, "自动流转");
        assert_eq!(handoff.goal, "自动流转");
        assert_eq!(handoff.from_actor, "CODER");
        assert_eq!(handoff.to_actor, "NEXT_THREAD");
        assert_eq!(handoff.branch, "agentterm/task-1");
        assert_eq!(handoff.worktree_id, "worktree-1");
        assert_eq!(
            handoff.checkpoint_ref.as_deref(),
            Some("refs/agentterm/checkpoints/thread-1/loop-1")
        );
        assert_eq!(handoff.checkpoint_commit.as_deref(), Some("commit-diff"));
        assert_eq!(
            handoff.reviewer_decision.as_deref(),
            Some("request_changes")
        );
        assert_eq!(handoff.reviewer_summary.as_deref(), Some("review"));
        assert!(
            handoff
                .constraints
                .iter()
                .any(|item| item.contains("[REDACTED]"))
        );
        assert!(!handoff.comm.payload_json.contains("sk-test-secret-value"));
        let (duplicate, created_again) =
            fixture.repository.create_thread_handoff(&request).unwrap();
        assert!(!created_again);
        assert_eq!(duplicate.handoff_id, handoff.handoff_id);
        let listed = fixture
            .repository
            .list_thread_handoffs(&ThreadHandoffQuery {
                run_id: Some(dispatch.run.id.clone()),
                limit: None,
            })
            .unwrap();
        assert_eq!(listed.items.len(), 1);
        assert_eq!(listed.items[0].handoff_id, handoff.handoff_id);
        let snapshot = fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap();
        assert!(
            snapshot
                .comms
                .iter()
                .any(|comm| comm.edge_type == BotCommEdgeType::Handoff)
        );
    }
}
