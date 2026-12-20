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

mod workflow_runs;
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
