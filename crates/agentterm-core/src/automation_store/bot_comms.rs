//! Bot-comms audit rows, routing policy and the bounded snapshot listing.

use super::leases::read_lease_row;
use super::{bump_revision, read_run_row, stable_hash, validate_nonempty, write_transaction};
use crate::automation::{
    BotComm, BotCommDeliveryStatus, BotCommEdgeType, BotCommPolicy, BotCommPolicyUpdate,
    BotCommsQuery, BotCommsSnapshot, WorkflowRun,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::types::Value as SqlValue;
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter};

const DEFAULT_COMM_LIMIT: u32 = 200;
const MAX_COMM_LIMIT: u32 = 500;

pub(super) fn insert_bot_comm(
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

pub(super) fn read_comm(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotComm> {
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

pub(super) fn parse_edge(value: &str) -> rusqlite::Result<BotCommEdgeType> {
    BotCommEdgeType::parse(value).ok_or(rusqlite::Error::InvalidQuery)
}

pub(super) fn system_comm(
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

pub(super) fn sanitize_payload_json(payload: &str) -> Result<String, RepositoryError> {
    let value: serde_json::Value = serde_json::from_str(payload)
        .unwrap_or_else(|_| serde_json::Value::String(payload.to_owned()));
    let sanitized = sanitize_json(value);
    Ok(sanitized.to_string())
}

pub(super) fn sanitize_json(value: serde_json::Value) -> serde_json::Value {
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

pub(super) fn strip_terminal_control(value: &str) -> String {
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

impl SqliteBoardRepository {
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
        let run_usage = super::usage::summaries(&connection, &runs)?;
        Ok(BotCommsSnapshot {
            revision,
            seq: 0,
            comms,
            policies,
            runs,
            run_usage,
            runs_truncated,
            leases,
        })
    }
}
