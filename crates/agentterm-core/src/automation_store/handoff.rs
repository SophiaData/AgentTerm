//! Structured thread handoff creation and listing.

use super::bot_comms::{insert_bot_comm, read_comm};
use super::{
    bump_revision, current_millis, read_run, stable_hash, validate_nonempty, write_transaction,
};
use crate::automation::{
    BotComm, BotCommDeliveryStatus, BotCommEdgeType, ThreadHandoff, ThreadHandoffList,
    ThreadHandoffQuery, ThreadHandoffRequest, redact_sensitive_text,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{OptionalExtension, params};

impl SqliteBoardRepository {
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
        let run_id = query
            .run_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let project_ids: Option<Vec<String>> = query.project_ids.as_ref().map(|ids| {
            ids.iter()
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty())
                .collect()
        });
        // An explicit empty project scope can never match anything.
        if project_ids.as_ref().is_some_and(Vec::is_empty) {
            return Ok(ThreadHandoffList {
                revision,
                items: Vec::new(),
            });
        }
        let connection = self.connection_guard()?;
        let mut sql = String::from(
            "SELECT c.comm_id, c.run_id, c.issue_id, c.from_actor, c.to_actor, c.edge_type,
                    c.loop_index, c.delivery_status, c.idempotency_key, c.payload_json,
                    c.created_at, c.delivered_at
             FROM bot_comms c
             JOIN workflow_runs r ON r.id = c.run_id
             JOIN tasks t ON t.id = r.task_id
             WHERE c.edge_type = 'handoff'
               AND CASE WHEN json_valid(c.payload_json)
                        THEN json_extract(c.payload_json, '$.kind') END = 'thread_handoff'",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(run_id) = run_id {
            sql.push_str(" AND c.run_id = ?");
            values.push(run_id.to_owned().into());
        }
        if let Some(project_ids) = project_ids {
            let placeholders = vec!["?"; project_ids.len()].join(", ");
            sql.push_str(&format!(" AND t.project_id IN ({placeholders})"));
            values.extend(project_ids.into_iter().map(rusqlite::types::Value::from));
        }
        sql.push_str(" ORDER BY c.created_at DESC, c.comm_id DESC LIMIT ?");
        values.push(limit.into());
        let mut statement = connection.prepare(&sql)?;
        let mapped = statement.query_map(rusqlite::params_from_iter(values), read_comm)?;
        let comms = mapped.collect::<Result<Vec<_>, _>>()?;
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

pub(super) fn handoff_from_comm(comm: BotComm) -> Result<ThreadHandoff, RepositoryError> {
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
