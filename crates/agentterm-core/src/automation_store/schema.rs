//! Automation schema creation and additive column upgrades.

use crate::repository::RepositoryError;
use rusqlite::Connection;
use std::collections::HashSet;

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
        CREATE TABLE IF NOT EXISTS workflow_queue (
            sequence INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id),
            issue_id TEXT NOT NULL UNIQUE,
            dispatch_json TEXT NOT NULL,
            request_id TEXT,
            cancelled INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS workflow_main_slots (
            task_id TEXT PRIMARY KEY REFERENCES tasks(id),
            project_id TEXT NOT NULL,
            owner_id TEXT NOT NULL,
            generation INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workflow_main_intents (
            task_id TEXT PRIMARY KEY,
            kind TEXT NOT NULL CHECK(kind IN ('claim', 'promote')),
            project_id TEXT NOT NULL,
            owner_id TEXT NOT NULL,
            min_generation INTEGER NOT NULL,
            generation INTEGER,
            request_id TEXT,
            sequence INTEGER,
            dispatch_json TEXT,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workflow_parallel_groups (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL REFERENCES tasks(id),
            first_run_id TEXT NOT NULL UNIQUE REFERENCES workflow_runs(id),
            second_run_id TEXT NOT NULL UNIQUE REFERENCES workflow_runs(id),
            dispatch_json TEXT NOT NULL,
            released_at INTEGER,
            CHECK (first_run_id <> second_run_id)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS workflow_parallel_one_open_group
            ON workflow_parallel_groups(task_id) WHERE released_at IS NULL;
        CREATE TABLE IF NOT EXISTS workflow_cli_bindings (
            run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
            coder_cli TEXT,
            reviewer_cli TEXT
        );
        CREATE TABLE IF NOT EXISTS workflow_usage_attempts (
            attempt_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES workflow_runs(id),
            loop_index INTEGER NOT NULL,
            lease_epoch INTEGER NOT NULL,
            role TEXT NOT NULL CHECK(role IN ('CODER', 'REVIEWER_SNAPSHOT')),
            cli TEXT,
            pid INTEGER NOT NULL,
            process_started_at INTEGER,
            recorded_at INTEGER NOT NULL,
            finished INTEGER NOT NULL DEFAULT 0 CHECK(finished IN (0, 1)),
            input_tokens INTEGER,
            output_tokens INTEGER,
            cached_input_tokens INTEGER
        );
        CREATE INDEX IF NOT EXISTS workflow_usage_run_idx ON workflow_usage_attempts(run_id);
        CREATE TABLE IF NOT EXISTS workflow_verification_commands (
            run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
            argv_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS project_check_results (
            checkpoint_id TEXT PRIMARY KEY REFERENCES thread_checkpoints(checkpoint_id),
            argv_json TEXT NOT NULL,
            exit_code INTEGER NOT NULL,
            checked_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS checkpoint_verifications (
            checkpoint_id TEXT PRIMARY KEY REFERENCES thread_checkpoints(checkpoint_id),
            checker_version TEXT NOT NULL,
            checked_at INTEGER NOT NULL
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
        CREATE INDEX IF NOT EXISTS workflow_runs_running_idx
            ON workflow_runs(id)
            WHERE status = 'RUNNING';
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
    ensure_column(connection, "workflow_queue", "request_id", "TEXT")?;
    ensure_column(
        connection,
        "workflow_queue",
        "cancelled",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    connection.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS workflow_queue_request_id_uq
            ON workflow_queue(request_id) WHERE request_id IS NOT NULL;",
    )?;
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
