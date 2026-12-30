//! Read model: `BoardRepository::snapshot`, snapshot assembly across the board
//! tables and explicit JSON export.

use rusqlite::{Connection, OptionalExtension};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use super::{
    AttemptRecord, BoardRepository, BoardSnapshot, BoardStatus, BoardTask,
    ParallelWorkflowGroupView, RepositoryError, ReviewComment, SCHEMA_VERSION,
    SqliteBoardRepository, TaskEvent, TaskPriority, WorktreeRecord, parse_attempt_status,
    parse_role,
};

impl BoardRepository for SqliteBoardRepository {
    fn snapshot(&self) -> Result<BoardSnapshot, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        read_snapshot(&connection)
    }
}

fn read_snapshot(connection: &Connection) -> Result<BoardSnapshot, RepositoryError> {
    let mut tasks_stmt = connection.prepare("SELECT id, project_id, title, source_system, source_task_id, source_description, source_url, status, max_review_rounds, review_round, human_approved, active_attempt_id, writer_lease_id, created_at, updated_at, priority, assignee FROM tasks ORDER BY updated_at DESC")?;
    let tasks = tasks_stmt
        .query_map([], |row| {
            Ok(BoardTask {
                id: row.get(0)?,
                project_id: row.get(1)?,
                title: row.get(2)?,
                source_system: row.get(3)?,
                source_task_id: row.get(4)?,
                source_description: row.get(5)?,
                source_url: row.get(6)?,
                status: BoardStatus::parse(&row.get::<_, String>(7)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                max_review_rounds: row.get(8)?,
                review_round: row.get(9)?,
                human_approved: row.get(10)?,
                active_attempt_id: row.get(11)?,
                writer_lease_id: row.get(12)?,
                created_at: row.get(13)?,
                updated_at: row.get(14)?,
                priority: TaskPriority::parse(&row.get::<_, String>(15)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                assignee: row
                    .get::<_, Option<String>>(16)?
                    .map(|value| {
                        serde_json::from_str(&value).map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                16,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })
                    })
                    .transpose()?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
    let mut worktrees_stmt = connection.prepare(
        "SELECT id, task_id, path, branch, writer_lease_id, archived FROM worktrees ORDER BY id",
    )?;
    let worktrees = worktrees_stmt
        .query_map([], |row| {
            Ok(WorktreeRecord {
                id: row.get(0)?,
                task_id: row.get(1)?,
                path: row.get(2)?,
                branch: row.get(3)?,
                writer_lease_id: row.get(4)?,
                archived: row.get(5)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
    let mut attempts_stmt = connection.prepare("SELECT id, task_id, worktree_id, role, status, session_id, summary, started_at, ended_at FROM attempts ORDER BY started_at")?;
    let attempts = attempts_stmt
        .query_map([], |row| {
            Ok(AttemptRecord {
                id: row.get(0)?,
                task_id: row.get(1)?,
                worktree_id: row.get(2)?,
                role: parse_role(&row.get::<_, String>(3)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                status: parse_attempt_status(&row.get::<_, String>(4)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                session_id: row.get(5)?,
                summary: row.get(6)?,
                started_at: row.get(7)?,
                ended_at: row.get(8)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
    let mut events_stmt = connection.prepare("SELECT id, task_id, worktree_id, attempt_id, kind, payload, created_at FROM task_events ORDER BY id")?;
    let mut task_events = events_stmt
        .query_map([], |row| {
            Ok(TaskEvent {
                id: row.get(0)?,
                task_id: row.get(1)?,
                worktree_id: row.get(2)?,
                attempt_id: row.get(3)?,
                kind: row.get(4)?,
                payload: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
    // Old approvals lack the optional script flag. Resolve it from the original
    // run without rewriting the audit log or guessing from missing events.
    for event in &mut task_events {
        if event.kind != "ManagedReviewerApproved" {
            continue;
        }
        let Ok(mut data) = serde_json::from_str::<serde_json::Value>(&event.payload) else {
            continue;
        };
        let Some(run_id) = data["runId"].as_str() else {
            continue;
        };
        if data.get("scriptRequired").is_some() {
            continue;
        }
        let required: Option<bool> = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_verification_commands c WHERE c.run_id = run.id)
                 FROM workflow_runs run WHERE run.id = ?1 AND run.task_id = ?2 AND run.worktree_id = ?3",
                rusqlite::params![run_id, event.task_id, event.worktree_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(required) = required {
            data["scriptRequired"] = required.into();
            event.payload = data.to_string();
        }
    }
    let mut comments_stmt = connection.prepare("SELECT id, task_id, worktree_id, attempt_id, file_path, line, side, body, author_role, created_at FROM review_comments ORDER BY id")?;
    let review_comments = comments_stmt
        .query_map([], |row| {
            Ok(ReviewComment {
                id: row.get(0)?,
                task_id: row.get(1)?,
                worktree_id: row.get(2)?,
                attempt_id: row.get(3)?,
                file_path: row.get(4)?,
                line: row.get(5)?,
                side: row.get(6)?,
                body: row.get(7)?,
                author_role: parse_role(&row.get::<_, String>(8)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                created_at: row.get(9)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())?;
    let mut task_dependencies = std::collections::BTreeMap::<String, Vec<String>>::new();
    let mut statement = connection.prepare(
        "SELECT task_id, prerequisite_id FROM task_dependencies ORDER BY task_id, prerequisite_id",
    )?;
    for dependency in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))? {
        let (task_id, prerequisite_id) = dependency?;
        task_dependencies
            .entry(task_id)
            .or_default()
            .push(prerequisite_id);
    }
    let mut parallel_groups = Vec::new();
    let mut groups = connection.prepare(
        "SELECT id, task_id, released_at, first_run_id, second_run_id
         FROM workflow_parallel_groups ORDER BY id",
    )?;
    let rows = groups.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<u64>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    for group in rows {
        let (group_id, task_id, released_at, first_id, second_id) = group?;
        let read_run = |id: &str| {
            crate::automation_store::read_run(connection, id)?
                .ok_or_else(|| RepositoryError::NotFound("并行分工运行不存在".into()))
        };
        parallel_groups.push(ParallelWorkflowGroupView {
            group_id,
            task_id,
            released: released_at.is_some(),
            runs: [read_run(&first_id)?, read_run(&second_id)?],
        });
    }
    Ok(BoardSnapshot {
        revision: connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = 'board_revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64,
        schema_version: SCHEMA_VERSION as u32,
        tasks,
        worktrees,
        attempts,
        task_events,
        review_comments,
        task_dependencies,
        parallel_groups,
        workflow_admission: Some(crate::automation_store::workflow_admission(connection)?),
    })
}

impl SqliteBoardRepository {
    pub fn export_json(&self, path: &Path) -> Result<(), RepositoryError> {
        let snapshot = self.snapshot()?;
        let bytes = serde_json::to_vec_pretty(&snapshot)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }
}
