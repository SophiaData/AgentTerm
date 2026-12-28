//! One-shot legacy JSON migration into the SQLite board tables, including
//! archive handling, tolerant field fallbacks and read-back count checks.

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{
    AttemptRole, AttemptStatus, BoardStatus, MigrationReport, RepositoryError,
    SqliteBoardRepository, TaskAssignee, TaskEvent, TaskPriority, attempt_status_name,
    board::encode_assignee, bump_board_revision, insert_event_tx, now_millis, role_name,
};

const MIGRATION_KEY: &str = "legacy_json_migration_v1";

impl SqliteBoardRepository {
    pub fn migrate_legacy_json(
        &self,
        legacy_path: &Path,
    ) -> Result<MigrationReport, RepositoryError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let migrated: Option<i64> = connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = ?1",
                params![MIGRATION_KEY],
                |row| row.get(0),
            )
            .optional()?;
        if migrated.is_some() {
            return Ok(MigrationReport {
                migrated: false,
                tasks: 0,
                worktrees: 0,
                attempts: 0,
                task_events: 0,
                review_comments: 0,
                archive_path: None,
            });
        }
        let metadata = match fs::symlink_metadata(legacy_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(MigrationReport {
                    migrated: false,
                    tasks: 0,
                    worktrees: 0,
                    attempts: 0,
                    task_events: 0,
                    review_comments: 0,
                    archive_path: None,
                });
            }
            Err(error) => return Err(error.into()),
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(RepositoryError::Invalid(
                "旧 JSON 必须是普通文件，不能是链接".into(),
            ));
        }
        let bytes = fs::read(legacy_path)?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)?;
        let legacy = legacy_data(&value)?;
        let archive = archive_legacy_json(legacy_path, &bytes)?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut report = MigrationReport {
            migrated: true,
            tasks: 0,
            worktrees: 0,
            attempts: 0,
            task_events: 0,
            review_comments: 0,
            archive_path: None,
        };
        let mut task_ids = HashSet::new();
        for record in legacy.tasks {
            let task_id = string_field(&record, &["id", "taskId"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON 任务缺少 id".into()))?;
            if !task_ids.insert(task_id.clone()) {
                continue;
            }
            let project_id =
                string_field(&record, &["projectId"]).unwrap_or_else(|| "legacy-project".into());
            let title = string_field(&record, &["title", "summary", "goal"])
                .unwrap_or_else(|| "迁移任务".into());
            let status = legacy_status(&record, "status").unwrap_or(BoardStatus::Todo);
            let max_rounds =
                u64_field(&record, &["maxReviewRounds", "max_review_rounds"]).unwrap_or(3) as u32;
            let review_round =
                u64_field(&record, &["reviewRound", "review_round"]).unwrap_or(0) as u32;
            let human_approved = bool_field(&record, &["humanApproved", "human_approved"]);
            let created_at =
                u64_field(&record, &["createdAt", "created_at"]).unwrap_or_else(now_millis);
            let updated_at = u64_field(&record, &["updatedAt", "updated_at"]).unwrap_or(created_at);
            let priority: TaskPriority = record
                .get("priority")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let assignee: Option<TaskAssignee> = record
                .get("assignee")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .flatten();
            let assignee = encode_assignee(assignee.as_ref())?;
            let changed = tx.execute(
                "INSERT OR IGNORE INTO tasks (id, project_id, title, source_system, source_task_id,
                 source_description, source_url, status, max_review_rounds, review_round, human_approved,
                 active_attempt_id, writer_lease_id, created_at, updated_at, priority, assignee)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![task_id, project_id, title, string_field(&record, &["sourceSystem", "source_system"]),
                    string_field(&record, &["sourceTaskId", "source_task_id"]),
                    string_field(&record, &["sourceDescription", "source_description"]),
                    string_field(&record, &["sourceUrl", "source_url"]), status.as_str(), max_rounds,
                    review_round, human_approved, string_field(&record, &["activeAttemptId", "active_attempt_id"]),
                    string_field(&record, &["writerLeaseId", "writer_lease_id"]), created_at, updated_at,
                    priority.as_str(), assignee],
            )?;
            if changed == 1 {
                report.tasks += 1;
            }
        }
        let mut worktree_ids = HashSet::new();
        for record in legacy.worktrees {
            let id = string_field(&record, &["id", "worktreeId"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON Worktree 缺少 id".into()))?;
            let task_id = string_field(&record, &["taskId", "task_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON Worktree 缺少 taskId".into()))?;
            if !task_ids.contains(&task_id) {
                return Err(RepositoryError::Invalid(
                    "旧 JSON Worktree 引用了未知任务".into(),
                ));
            }
            if !worktree_ids.insert(id.clone()) {
                continue;
            }
            let path = string_field(&record, &["path", "worktreePath", "worktree_path"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON Worktree 缺少 path".into()))?;
            let branch = string_field(&record, &["branch", "branchName", "branch_name"])
                .unwrap_or_else(|| id.clone());
            let changed = tx.execute("INSERT OR IGNORE INTO worktrees (id, task_id, path, branch, writer_lease_id, archived) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![id, task_id, path, branch, string_field(&record, &["writerLeaseId", "writer_lease_id"]), bool_field(&record, &["archived", "removed"])])?;
            if changed == 1 {
                report.worktrees += 1;
            }
        }
        let mut attempt_ids = HashSet::new();
        for record in legacy.attempts {
            let id = string_field(&record, &["id", "attemptId", "attempt_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON attempt 缺少 id".into()))?;
            let task_id = string_field(&record, &["taskId", "task_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON attempt 缺少 taskId".into()))?;
            let worktree_id =
                string_field(&record, &["worktreeId", "worktree_id"]).ok_or_else(|| {
                    RepositoryError::Invalid("旧 JSON attempt 缺少 worktreeId".into())
                })?;
            if !task_ids.contains(&task_id) || !worktree_ids.contains(&worktree_id) {
                return Err(RepositoryError::Invalid(
                    "旧 JSON attempt 引用了未知对象".into(),
                ));
            }
            if !attempt_ids.insert(id.clone()) {
                continue;
            }
            let role = legacy_role(&record, "role").unwrap_or(AttemptRole::Coder);
            let status =
                legacy_attempt_status(&record, "status").unwrap_or(AttemptStatus::Reported);
            let changed = tx.execute("INSERT OR IGNORE INTO attempts (id, task_id, worktree_id, role, status, session_id, summary, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![id, task_id, worktree_id, role_name(role), attempt_status_name(status), string_field(&record, &["sessionId", "session_id"]), string_field(&record, &["summary", "goal"]).unwrap_or_default(), u64_field(&record, &["startedAt", "started_at"]).unwrap_or_else(now_millis), u64_field(&record, &["endedAt", "ended_at"] )])?;
            if changed == 1 {
                report.attempts += 1;
            }
        }
        for record in legacy.events {
            let task_id = string_field(&record, &["taskId", "task_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON 事件缺少 taskId".into()))?;
            if !task_ids.contains(&task_id) {
                return Err(RepositoryError::Invalid(
                    "旧 JSON 事件引用了未知任务".into(),
                ));
            }
            insert_event_tx(
                &tx,
                &TaskEvent {
                    id: None,
                    task_id,
                    worktree_id: string_field(&record, &["worktreeId", "worktree_id"]),
                    attempt_id: string_field(&record, &["attemptId", "attempt_id"]),
                    kind: string_field(&record, &["kind", "type"])
                        .unwrap_or_else(|| "Legacy".into()),
                    payload: string_field(&record, &["payload", "summary"])
                        .unwrap_or_else(|| "{}".into()),
                    created_at: u64_field(&record, &["createdAt", "created_at"])
                        .unwrap_or_else(now_millis),
                },
            )?;
            report.task_events += 1;
        }
        for record in legacy.comments {
            let task_id = string_field(&record, &["taskId", "task_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON 批注缺少 taskId".into()))?;
            let worktree_id = string_field(&record, &["worktreeId", "worktree_id"])
                .ok_or_else(|| RepositoryError::Invalid("旧 JSON 批注缺少 worktreeId".into()))?;
            if !task_ids.contains(&task_id) || !worktree_ids.contains(&worktree_id) {
                return Err(RepositoryError::Invalid(
                    "旧 JSON 批注引用了未知对象".into(),
                ));
            }
            let changed = tx.execute("INSERT INTO review_comments (task_id, worktree_id, attempt_id, file_path, line, side, body, author_role, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![task_id, worktree_id, string_field(&record, &["attemptId", "attempt_id"]), string_field(&record, &["filePath", "file_path", "path"]).unwrap_or_else(|| "unknown".into()), u64_field(&record, &["line", "lineNumber", "line_number"]).unwrap_or(1), string_field(&record, &["side"]).unwrap_or_else(|| "new".into()), string_field(&record, &["body", "comment", "text"]).unwrap_or_default(), role_name(legacy_role(&record, "authorRole").unwrap_or(AttemptRole::Reviewer)), u64_field(&record, &["createdAt", "created_at"]).unwrap_or_else(now_millis)])?;
            if changed == 1 {
                report.review_comments += 1;
            }
        }
        verify_table_count(&tx, "tasks", report.tasks)?;
        verify_table_count(&tx, "worktrees", report.worktrees)?;
        verify_table_count(&tx, "attempts", report.attempts)?;
        verify_table_count(&tx, "task_events", report.task_events)?;
        verify_table_count(&tx, "review_comments", report.review_comments)?;
        tx.execute(
            "INSERT INTO repository_meta (key, value) VALUES (?1, ?2)",
            params![MIGRATION_KEY, now_millis() as i64],
        )?;
        if report.tasks
            + report.worktrees
            + report.attempts
            + report.task_events
            + report.review_comments
            > 0
        {
            bump_board_revision(&tx)?;
        }
        tx.commit()?;
        let mut permissions = metadata.permissions();
        permissions.set_readonly(true);
        if let Err(error) = fs::set_permissions(legacy_path, permissions) {
            eprintln!("无法设置旧 JSON 只读属性，归档仍保留：{error}");
        }
        Ok(MigrationReport {
            archive_path: Some(archive.to_string_lossy().into_owned()),
            ..report
        })
    }
}

#[derive(Default)]
struct LegacyData {
    tasks: Vec<serde_json::Map<String, serde_json::Value>>,
    worktrees: Vec<serde_json::Map<String, serde_json::Value>>,
    attempts: Vec<serde_json::Map<String, serde_json::Value>>,
    events: Vec<serde_json::Map<String, serde_json::Value>>,
    comments: Vec<serde_json::Map<String, serde_json::Value>>,
}

fn legacy_data(value: &serde_json::Value) -> Result<LegacyData, RepositoryError> {
    let source = value.get("snapshot").unwrap_or(value);
    let tasks = if source.is_array() {
        object_records(source, &[])
    } else {
        object_records(source, &["tasks"])
    }
    .or_else(|| object_records(source, &["active"]))
    .or_else(|| source.as_object().map(|object| vec![object.clone()]))
    .ok_or_else(|| RepositoryError::Invalid("旧 JSON 不包含可迁移任务记录".into()))?;
    let mut result = LegacyData {
        tasks,
        ..LegacyData::default()
    };
    result.worktrees = object_records(source, &["worktrees", "worktree"]).unwrap_or_default();
    result.attempts = object_records(source, &["attempts", "attempt"]).unwrap_or_default();
    result.events =
        object_records(source, &["taskEvents", "task_events", "events"]).unwrap_or_default();
    result.comments = object_records(
        source,
        &[
            "reviewComments",
            "review_comments",
            "annotations",
            "comments",
        ],
    )
    .unwrap_or_default();
    let task_records = result.tasks.clone();
    for task in &task_records {
        let task_id = string_field(task, &["id", "taskId"]);
        for (target, aliases) in [
            (&mut result.worktrees, &["worktrees", "worktree"][..]),
            (&mut result.attempts, &["attempts", "attempt"][..]),
            (
                &mut result.events,
                &["taskEvents", "task_events", "events"][..],
            ),
            (
                &mut result.comments,
                &[
                    "reviewComments",
                    "review_comments",
                    "annotations",
                    "comments",
                ][..],
            ),
        ] {
            if let Some(items) = object_records(&serde_json::Value::Object(task.clone()), aliases) {
                for mut item in items {
                    if let Some(task_id) = &task_id {
                        item.entry("taskId")
                            .or_insert_with(|| serde_json::Value::String(task_id.clone()));
                    }
                    target.push(item);
                }
            }
        }
    }
    Ok(result)
}

fn object_records(
    value: &serde_json::Value,
    names: &[&str],
) -> Option<Vec<serde_json::Map<String, serde_json::Value>>> {
    if names.is_empty() {
        let values = value.as_array()?.clone();
        return values
            .into_iter()
            .map(|item| item.as_object().cloned())
            .collect::<Option<Vec<_>>>();
    }
    for name in names {
        let Some(candidate) = value.get(*name) else {
            continue;
        };
        let values = candidate.as_array().cloned().or_else(|| {
            candidate
                .as_object()
                .map(|item| vec![serde_json::Value::Object(item.clone())])
        })?;
        return values
            .into_iter()
            .map(|item| item.as_object().cloned())
            .collect::<Option<Vec<_>>>();
    }
    None
}

fn u64_field(record: &serde_json::Map<String, serde_json::Value>, names: &[&str]) -> Option<u64> {
    names.iter().find_map(|name| {
        record.get(*name).and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
    })
}

fn bool_field(record: &serde_json::Map<String, serde_json::Value>, names: &[&str]) -> bool {
    names
        .iter()
        .find_map(|name| {
            record.get(*name).and_then(|value| {
                value
                    .as_bool()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
        })
        .unwrap_or(false)
}

fn legacy_status(
    record: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Option<BoardStatus> {
    record
        .get(name)
        .and_then(serde_json::Value::as_str)
        .and_then(|value| {
            BoardStatus::parse(value)
                .ok()
                .or_else(|| match value.to_ascii_lowercase().as_str() {
                    "todo" | "queued" => Some(BoardStatus::Todo),
                    "inprogress" | "running" => Some(BoardStatus::InProgress),
                    "inreview" | "review" => Some(BoardStatus::InReview),
                    "blocked" => Some(BoardStatus::Blocked),
                    "done" | "completed" => Some(BoardStatus::Done),
                    _ => None,
                })
        })
}

fn legacy_role(
    record: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Option<AttemptRole> {
    record
        .get(name)
        .and_then(serde_json::Value::as_str)
        .and_then(|value| match value.to_ascii_lowercase().as_str() {
            "planner" => Some(AttemptRole::Planner),
            "coder" | "worker" => Some(AttemptRole::Coder),
            "reviewer" | "review" => Some(AttemptRole::Reviewer),
            _ => None,
        })
}

fn legacy_attempt_status(
    record: &serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Option<AttemptStatus> {
    record
        .get(name)
        .and_then(serde_json::Value::as_str)
        .and_then(|value| match value.to_ascii_lowercase().as_str() {
            "running" => Some(AttemptStatus::Running),
            "reported" | "ready" | "completed" => Some(AttemptStatus::Reported),
            "failed" | "fail" => Some(AttemptStatus::Failed),
            "blocked" => Some(AttemptStatus::Blocked),
            "exited" => Some(AttemptStatus::Exited),
            "interrupted" => Some(AttemptStatus::Interrupted),
            _ => None,
        })
}

fn verify_table_count(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    expected: usize,
) -> Result<(), RepositoryError> {
    let actual: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })?;
    if actual < expected as i64 {
        return Err(RepositoryError::Invalid(format!(
            "迁移回读数量校验失败：{table}"
        )));
    }
    Ok(())
}

fn string_field(
    record: &serde_json::Map<String, serde_json::Value>,
    names: &[&str],
) -> Option<String> {
    names.iter().find_map(|name| {
        record
            .get(*name)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

fn archive_legacy_json(path: &Path, bytes: &[u8]) -> Result<PathBuf, RepositoryError> {
    let archive = path.with_extension("json.agentterm-archive");
    if archive.is_file() {
        if fs::read(&archive)? != bytes {
            return Err(RepositoryError::Invalid(
                "旧 JSON 归档已存在且内容不一致".into(),
            ));
        }
        return Ok(archive);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&archive)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    let mut permissions = fs::metadata(&archive)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&archive, permissions)?;
    Ok(archive)
}
