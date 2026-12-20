//! SQLite-backed automation store.
//!
//! The repository implementation is split by domain: schema, leases, approvals,
//! interjections, runtime telemetry, thread handoff, bot comms, workflow
//! dispatch/pause and workflow results. This module keeps only the shared row
//! mappers and transaction helpers; every module extends the single
//! SqliteBoardRepository type without changing its public signatures or the
//! SQLite schema.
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

mod approvals;
mod bot_comms;
mod handoff;
mod interjections;
mod leases;
mod runtime;
mod schema;
#[cfg(test)]
mod tests;
mod workflow_results;
mod workflow_runs;

use approvals::*;
use bot_comms::*;
use handoff::*;
use interjections::*;
use leases::*;
use runtime::*;
pub(crate) use schema::create_automation_schema;

fn write_transaction(connection: &mut Connection) -> Result<Transaction<'_>, RepositoryError> {
    Ok(connection.transaction_with_behavior(TransactionBehavior::Immediate)?)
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
