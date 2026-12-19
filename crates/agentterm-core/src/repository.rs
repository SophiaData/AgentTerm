use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::workflow::{
    DirectionPermission, MAX_WORKFLOW_EDGES, MAX_WORKFLOW_EVENTS, MAX_WORKFLOW_GRAPHS,
    MAX_WORKFLOW_NODES, WorkflowBinding, WorkflowEdge, WorkflowEdgeType, WorkflowEvent,
    WorkflowGraph, WorkflowGraphState, WorkflowNode, WorkflowNodeKind, WorkflowReadBinding,
    WorkflowRole, WorkflowSnapshot,
};

const SCHEMA_VERSION: i64 = 2;
const MAX_TEXT_BYTES: usize = 8 * 1024;
const MAX_ROLE_CONTEXT_BYTES: usize = 64 * 1024;
const MAX_EVENTS_PER_TASK: i64 = 256;
const MIGRATION_KEY: &str = "legacy_json_migration_v1";
const BOARD_REVISION_KEY: &str = "board_revision";

#[derive(Debug)]
pub enum RepositoryError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    Invalid(String),
    NotFound(String),
    LeaseConflict,
    StaleLease,
    Conflict(String),
    StaleRevision,
    HumanApprovalRequired,
    ReadOnlyRole,
    Limit(String),
}

impl fmt::Display for RepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "存储 I/O 失败：{error}"),
            Self::Sqlite(error) => write!(f, "SQLite 操作失败：{error}"),
            Self::Json(error) => write!(f, "JSON 迁移失败：{error}"),
            Self::Invalid(message) => f.write_str(message),
            Self::NotFound(message) => f.write_str(message),
            Self::LeaseConflict => f.write_str("Worktree 已被其他写者租约占用"),
            Self::StaleLease => f.write_str("Worktree 租约 epoch 已过期"),
            Self::Conflict(message) => f.write_str(message),
            Self::StaleRevision => f.write_str("控制面 revision 已变化，请重新读取"),
            Self::HumanApprovalRequired => f.write_str("该推进边需要人工终审放行"),
            Self::ReadOnlyRole => {
                f.write_str("Planner/Reviewer 角色只能读取 Diff 和写入结构化批注")
            }
            Self::Limit(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RepositoryError {}
impl From<std::io::Error> for RepositoryError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<rusqlite::Error> for RepositoryError {
    fn from(error: rusqlite::Error) -> Self {
        if matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        ) {
            Self::Conflict(error.to_string())
        } else {
            Self::Sqlite(error)
        }
    }
}
impl From<serde_json::Error> for RepositoryError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum BoardStatus {
    Todo,
    InProgress,
    InReview,
    Blocked,
    Done,
}

impl BoardStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "Todo",
            Self::InProgress => "InProgress",
            Self::InReview => "InReview",
            Self::Blocked => "Blocked",
            Self::Done => "Done",
        }
    }
    fn parse(value: &str) -> Result<Self, RepositoryError> {
        match value {
            "Todo" => Ok(Self::Todo),
            "InProgress" => Ok(Self::InProgress),
            "InReview" => Ok(Self::InReview),
            "Blocked" => Ok(Self::Blocked),
            "Done" => Ok(Self::Done),
            _ => Err(RepositoryError::Invalid("任务状态无效".into())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BoardTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub status: BoardStatus,
    pub max_review_rounds: u32,
    pub review_round: u32,
    pub human_approved: bool,
    pub active_attempt_id: Option<String>,
    pub writer_lease_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRecord {
    pub id: String,
    pub task_id: String,
    pub path: String,
    pub branch: String,
    pub writer_lease_id: Option<String>,
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum AttemptRole {
    Planner,
    Coder,
    Reviewer,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum AttemptStatus {
    Running,
    Reported,
    Failed,
    Blocked,
    Exited,
    Interrupted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptRecord {
    pub id: String,
    pub task_id: String,
    pub worktree_id: String,
    pub role: AttemptRole,
    pub status: AttemptStatus,
    pub session_id: Option<String>,
    pub summary: String,
    pub started_at: u64,
    pub ended_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskEvent {
    pub id: Option<i64>,
    pub task_id: String,
    pub worktree_id: Option<String>,
    pub attempt_id: Option<String>,
    pub kind: String,
    pub payload: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub id: Option<i64>,
    pub task_id: String,
    pub worktree_id: String,
    pub attempt_id: Option<String>,
    pub file_path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
    pub author_role: AttemptRole,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BoardSnapshot {
    #[serde(default)]
    pub revision: u64,
    pub schema_version: u32,
    pub tasks: Vec<BoardTask>,
    pub worktrees: Vec<WorktreeRecord>,
    pub attempts: Vec<AttemptRecord>,
    pub task_events: Vec<TaskEvent>,
    pub review_comments: Vec<ReviewComment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub migrated: bool,
    pub tasks: usize,
    pub worktrees: usize,
    pub attempts: usize,
    pub task_events: usize,
    pub review_comments: usize,
    pub archive_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RoleContext {
    pub soul: Option<String>,
    pub memory: Option<String>,
}

pub trait BoardRepository: Send + Sync {
    fn snapshot(&self) -> Result<BoardSnapshot, RepositoryError>;
}

pub struct SqliteBoardRepository {
    pub(crate) connection: Mutex<Connection>,
    pub(crate) path: PathBuf,
}

impl SqliteBoardRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RepositoryError> {
        let path = path.as_ref().to_path_buf();
        let parent = path
            .parent()
            .ok_or_else(|| RepositoryError::Invalid("SQLite 路径缺少父目录".into()))?;
        if !parent.is_dir() {
            return Err(RepositoryError::Invalid("SQLite 父目录必须已经存在".into()));
        }
        let connection = Connection::open(&path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        create_schema(&connection)?;
        Ok(Self {
            connection: Mutex::new(connection),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn board_revision(&self) -> Result<u64, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        Ok(connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = ?1",
                params![BOARD_REVISION_KEY],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64)
    }

    /// Reads the optional project role files without ever following a link or
    /// writing the files. Callers must pass the registered project root.
    pub fn read_role_context(project_root: &Path) -> Result<RoleContext, RepositoryError> {
        let root = project_root.canonicalize()?;
        if !root.is_dir() {
            return Err(RepositoryError::Invalid("项目根目录必须是目录".into()));
        }
        Ok(RoleContext {
            soul: read_role_file(&root, "SOUL.md")?,
            memory: read_role_file(&root, "MEMORY.md")?,
        })
    }

    pub fn create_task(&self, task: &BoardTask) -> Result<(), RepositoryError> {
        validate_id(&task.id)?;
        validate_id(&task.project_id)?;
        validate_text(&task.title)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO tasks (id, project_id, title, status, max_review_rounds, review_round, human_approved, active_attempt_id, writer_lease_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)", params![task.id, task.project_id, task.title, task.status.as_str(), task.max_review_rounds, task.review_round, task.human_approved, task.active_attempt_id, task.writer_lease_id, task.created_at, task.updated_at])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn attach_worktree(&self, worktree: &WorktreeRecord) -> Result<(), RepositoryError> {
        validate_id(&worktree.id)?;
        validate_id(&worktree.task_id)?;
        validate_text(&worktree.path)?;
        validate_text(&worktree.branch)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let task_exists: i64 = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
            params![worktree.task_id],
            |row| row.get(0),
        )?;
        if task_exists == 0 {
            return Err(RepositoryError::NotFound("任务不存在".into()));
        }
        tx.execute("INSERT INTO worktrees (id, task_id, path, branch, writer_lease_id, archived) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![worktree.id, worktree.task_id, worktree.path, worktree.branch, worktree.writer_lease_id, worktree.archived])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn acquire_writer_lease(
        &self,
        worktree_id: &str,
        lease_id: &str,
    ) -> Result<(), RepositoryError> {
        validate_id(worktree_id)?;
        validate_id(lease_id)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute("UPDATE worktrees SET writer_lease_id = ?1 WHERE id = ?2 AND archived = 0 AND (writer_lease_id IS NULL OR writer_lease_id = ?1)", params![lease_id, worktree_id])?;
        if changed == 0 {
            return Err(RepositoryError::LeaseConflict);
        }
        tx.execute(
            "UPDATE tasks SET writer_lease_id = NULL, updated_at = ?1 WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)",
            params![now_millis(), worktree_id],
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn release_writer_lease(
        &self,
        worktree_id: &str,
        lease_id: &str,
    ) -> Result<(), RepositoryError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE worktrees SET writer_lease_id = NULL WHERE id = ?1 AND writer_lease_id = ?2",
            params![worktree_id, lease_id],
        )?;
        if changed == 0 {
            return Err(RepositoryError::LeaseConflict);
        }
        tx.execute(
            "UPDATE tasks SET writer_lease_id = NULL, updated_at = ?1 WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)",
            params![now_millis(), worktree_id],
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn start_attempt(
        &self,
        attempt: &AttemptRecord,
        lease_id: Option<&str>,
    ) -> Result<(), RepositoryError> {
        validate_id(&attempt.id)?;
        validate_id(&attempt.task_id)?;
        validate_id(&attempt.worktree_id)?;
        validate_text(&attempt.summary)?;
        if attempt.status != AttemptStatus::Running || attempt.ended_at.is_some() {
            return Err(RepositoryError::Invalid(
                "新 Attempt 必须处于 Running 状态且尚未结束".into(),
            ));
        }
        if matches!(attempt.role, AttemptRole::Coder) && lease_id.is_none() {
            return Err(RepositoryError::LeaseConflict);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (worktree_task_id, current_lease): (String, Option<String>) = tx
            .query_row(
                "SELECT task_id, writer_lease_id FROM worktrees WHERE id = ?1",
                params![attempt.worktree_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("Worktree 不存在".into()))?;
        if worktree_task_id != attempt.task_id {
            return Err(RepositoryError::Invalid(
                "attempt 与 Worktree 不属于同一任务".into(),
            ));
        }
        let current_status: String = tx.query_row(
            "SELECT status FROM tasks WHERE id = ?1",
            params![attempt.task_id],
            |row| row.get(0),
        )?;
        let current_status = BoardStatus::parse(&current_status)?;
        let transition_allowed = match attempt.role {
            AttemptRole::Planner => current_status == BoardStatus::Todo,
            AttemptRole::Coder => {
                matches!(current_status, BoardStatus::Todo | BoardStatus::InProgress)
            }
            AttemptRole::Reviewer => current_status == BoardStatus::InProgress,
        };
        if !transition_allowed {
            return Err(RepositoryError::Invalid(format!(
                "{:?} Attempt 不能从当前任务状态启动",
                attempt.role
            )));
        }
        if matches!(attempt.role, AttemptRole::Coder) {
            let lease_id = lease_id.ok_or(RepositoryError::LeaseConflict)?;
            if current_lease.as_deref() != Some(lease_id) {
                return Err(RepositoryError::LeaseConflict);
            }
        } else if lease_id.is_some() {
            return Err(RepositoryError::ReadOnlyRole);
        }
        let task_status = match attempt.role {
            AttemptRole::Coder => Some(BoardStatus::InProgress),
            AttemptRole::Reviewer => Some(BoardStatus::InReview),
            AttemptRole::Planner => None,
        };
        if let Some(status) = task_status {
            tx.execute(
                "UPDATE tasks SET status = ?1, active_attempt_id = ?2, updated_at = ?3 WHERE id = ?4",
                params![status.as_str(), attempt.id, attempt.started_at, attempt.task_id],
            )?;
        } else {
            tx.execute(
                "UPDATE tasks SET active_attempt_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![attempt.id, attempt.started_at, attempt.task_id],
            )?;
        }
        tx.execute("INSERT INTO attempts (id, task_id, worktree_id, role, status, session_id, summary, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![attempt.id, attempt.task_id, attempt.worktree_id, role_name(attempt.role), attempt_status_name(attempt.status), attempt.session_id, attempt.summary, attempt.started_at, attempt.ended_at])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn append_event(&self, event: &TaskEvent) -> Result<i64, RepositoryError> {
        validate_id(&event.task_id)?;
        validate_text(&event.kind)?;
        validate_text(&event.payload)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = insert_event_tx(&tx, event)?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn steer(
        &self,
        task_id: &str,
        worktree_id: &str,
        attempt_id: &str,
        lease_id: &str,
        instruction: &str,
        created_at: u64,
    ) -> Result<i64, RepositoryError> {
        validate_text(instruction)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (owner, attempt_worktree, role, status): (Option<String>, String, String, String) = tx
            .query_row(
                "SELECT w.writer_lease_id, a.worktree_id, a.role, a.status FROM worktrees w JOIN attempts a ON a.id = ?1 WHERE w.id = ?2 AND w.task_id = ?3",
                params![attempt_id, worktree_id, task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("运行中的 attempt 不存在".into()))?;
        if owner.as_deref() != Some(lease_id) {
            return Err(RepositoryError::LeaseConflict);
        }
        if attempt_worktree != worktree_id || role != "Coder" || status != "Running" {
            return Err(RepositoryError::Invalid(
                "Steer 只能发送给当前 Worktree 上运行中的 Coder attempt".into(),
            ));
        }
        let event = TaskEvent {
            id: None,
            task_id: task_id.into(),
            worktree_id: Some(worktree_id.into()),
            attempt_id: Some(attempt_id.into()),
            kind: "Steer".into(),
            payload: instruction.into(),
            created_at,
        };
        let id = insert_event_tx(&tx, &event)?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn add_review_comment(&self, comment: &ReviewComment) -> Result<i64, RepositoryError> {
        if !matches!(
            comment.author_role,
            AttemptRole::Planner | AttemptRole::Reviewer
        ) {
            return Err(RepositoryError::ReadOnlyRole);
        }
        validate_id(&comment.task_id)?;
        validate_id(&comment.worktree_id)?;
        validate_text(&comment.file_path)?;
        validate_text(&comment.body)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO review_comments (task_id, worktree_id, attempt_id, file_path, line, side, body, author_role, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![comment.task_id, comment.worktree_id, comment.attempt_id, comment.file_path, comment.line, comment.side, comment.body, role_name(comment.author_role), comment.created_at])?;
        let id = tx.last_insert_rowid();
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn reviewer_decision(
        &self,
        task_id: &str,
        passed: bool,
        summary: &str,
        created_at: u64,
    ) -> Result<BoardStatus, RepositoryError> {
        validate_id(task_id)?;
        validate_text(summary)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (round, max_rounds): (u32, u32) = tx
            .query_row(
                "SELECT review_round, max_review_rounds FROM tasks WHERE id = ?1 AND status = 'InReview'",
                params![task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| {
                RepositoryError::Invalid("只有 InReview 任务才能提交 Reviewer 决定".into())
            })?;
        let (status, next_round) = if passed {
            (BoardStatus::InReview, round)
        } else {
            let next = round.saturating_add(1);
            (
                if next >= max_rounds {
                    BoardStatus::Blocked
                } else {
                    BoardStatus::InProgress
                },
                next,
            )
        };
        tx.execute(
            "UPDATE tasks SET status = ?1, review_round = ?2, updated_at = ?3 WHERE id = ?4",
            params![status.as_str(), next_round, created_at, task_id],
        )?;
        insert_event_tx(
            &tx,
            &TaskEvent {
                id: None,
                task_id: task_id.to_string(),
                worktree_id: None,
                attempt_id: None,
                kind: "ReviewerDecision".into(),
                payload: summary.into(),
                created_at,
            },
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(status)
    }

    pub fn human_finalize_done(
        &self,
        task_id: &str,
        created_at: u64,
    ) -> Result<(), RepositoryError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let status: String = tx
            .query_row(
                "SELECT status FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("任务不存在".into()))?;
        if !matches!(
            BoardStatus::parse(&status)?,
            BoardStatus::InReview | BoardStatus::Blocked
        ) {
            return Err(RepositoryError::Invalid(
                "只有 InReview 或 Blocked 任务才能由人工终审进入 Done".into(),
            ));
        }
        tx.execute(
            "UPDATE tasks SET status = 'Done', human_approved = 1, updated_at = ?1 WHERE id = ?2",
            params![created_at, task_id],
        )?;
        insert_event_tx(
            &tx,
            &TaskEvent {
                id: None,
                task_id: task_id.to_string(),
                worktree_id: None,
                attempt_id: None,
                kind: "HumanApproval".into(),
                payload: "approved".into(),
                created_at,
            },
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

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
            let changed = tx.execute("INSERT OR IGNORE INTO tasks (id, project_id, title, status, max_review_rounds, review_round, human_approved, active_attempt_id, writer_lease_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)", params![task_id, project_id, title, status.as_str(), max_rounds, review_round, human_approved, string_field(&record, &["activeAttemptId", "active_attempt_id"]), string_field(&record, &["writerLeaseId", "writer_lease_id"]), created_at, updated_at])?;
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

    pub fn export_json(&self, path: &Path) -> Result<(), RepositoryError> {
        let snapshot = self.snapshot()?;
        let bytes = serde_json::to_vec_pretty(&snapshot)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }

    pub fn workflow_snapshot(
        &self,
        binding: &WorkflowReadBinding,
    ) -> Result<WorkflowSnapshot, RepositoryError> {
        validate_workflow_read_binding(binding)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let snapshot = read_workflow_snapshot(&connection, binding)?;
        ensure_workflow_snapshot_size(&snapshot)?;
        Ok(snapshot)
    }

    pub fn upsert_workflow(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph: &WorkflowGraph,
    ) -> Result<u64, RepositoryError> {
        validate_workflow_binding(binding, expected_revision)?;
        validate_workflow_graph(graph)?;
        if graph.project_id != binding.project_id
            || graph.task_id != binding.task_id
            || graph.worktree_id != binding.worktree_id
            || graph.owner_session_id != binding.session_id
        {
            return Err(RepositoryError::Invalid(
                "工作流变更必须绑定同一 project/task/worktree/session".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_expected_revision(&tx, expected_revision)?;
        validate_workflow_storage(&tx, binding, graph)?;
        let existing = tx
            .query_row(
                "SELECT project_id, task_id, worktree_id, owner_session_id FROM workflow_graphs WHERE id = ?1",
                params![graph.id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        if let Some((project_id, task_id, worktree_id, owner_session_id)) = existing {
            if project_id != graph.project_id
                || task_id != graph.task_id
                || worktree_id != graph.worktree_id
                || owner_session_id != graph.owner_session_id
            {
                return Err(RepositoryError::Conflict(
                    "已存在的工作流图绑定不能被改写".into(),
                ));
            }
        } else {
            let count: i64 =
                tx.query_row("SELECT COUNT(*) FROM workflow_graphs", [], |row| row.get(0))?;
            if count >= MAX_WORKFLOW_GRAPHS as i64 {
                return Err(RepositoryError::Limit("工作流图数量已达到上限".into()));
            }
        }
        let advanced: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_events WHERE graph_id = ?1 AND kind = 'edge_advanced')",
            params![graph.id],
            |row| row.get(0),
        )?;
        if advanced {
            return Err(RepositoryError::Conflict(
                "已开始推进的工作流图不能改写".into(),
            ));
        }
        let now = now_millis();
        tx.execute(
            "INSERT INTO workflow_graphs (id, project_id, task_id, worktree_id, owner_session_id, current_node_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7) ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, task_id = excluded.task_id, worktree_id = excluded.worktree_id, owner_session_id = excluded.owner_session_id, current_node_id = excluded.current_node_id, updated_at = excluded.updated_at",
            params![
                graph.id,
                graph.project_id,
                graph.task_id,
                graph.worktree_id,
                graph.owner_session_id,
                graph.current_node_id,
                now
            ],
        )?;
        tx.execute(
            "DELETE FROM workflow_edges WHERE graph_id = ?1",
            params![graph.id],
        )?;
        tx.execute(
            "DELETE FROM workflow_nodes WHERE graph_id = ?1",
            params![graph.id],
        )?;
        for node in &graph.nodes {
            tx.execute(
                "INSERT INTO workflow_nodes (graph_id, id, kind, role, project_id, task_id, worktree_id, session_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    graph.id,
                    node.id,
                    workflow_node_kind(node.kind),
                    workflow_role(node.role),
                    node.project_id,
                    node.task_id,
                    node.worktree_id,
                    node.session_id
                ],
            )?;
        }
        for edge in &graph.edges {
            tx.execute(
                "INSERT INTO workflow_edges (graph_id, id, from_node_id, to_node_id, edge_type, direction_permission, requires_human_approval, authorized) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    graph.id,
                    edge.id,
                    edge.from_node_id,
                    edge.to_node_id,
                    workflow_edge_type(edge.edge_type),
                    direction_permission(edge.direction_permission),
                    edge.requires_human_approval,
                    edge.authorized
                ],
            )?;
        }
        insert_workflow_event(
            &tx,
            &WorkflowEvent {
                id: None,
                graph_id: graph.id.clone(),
                kind: "graph_upserted".into(),
                edge_id: None,
                from_node_id: None,
                to_node_id: Some(graph.current_node_id.clone()),
                session_id: graph.owner_session_id.clone(),
                created_at: now,
            },
        )?;
        let revision = bump_board_revision(&tx)?;
        ensure_workflow_snapshots_bounded(
            &tx,
            &binding.project_id,
            &binding.task_id,
            graph
                .nodes
                .iter()
                .map(|node| (node.session_id.as_str(), node.worktree_id.as_str())),
        )?;
        tx.commit()?;
        Ok(revision)
    }

    pub fn advance_workflow(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph_id: &str,
        edge_id: &str,
    ) -> Result<u64, RepositoryError> {
        validate_workflow_binding(binding, expected_revision)?;
        validate_id(graph_id)?;
        validate_id(edge_id)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_expected_revision(&tx, expected_revision)?;
        let (project_id, task_id, current_node_id): (String, String, String) = tx
            .query_row(
                "SELECT project_id, task_id, current_node_id FROM workflow_graphs WHERE id = ?1",
                params![graph_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流图不存在".into()))?;
        if project_id != binding.project_id || task_id != binding.task_id {
            return Err(RepositoryError::Invalid(
                "工作流推进绑定与已保存图不一致".into(),
            ));
        }
        let (current_project, current_task, current_worktree, current_session): (
            String,
            String,
            String,
            String,
        ) = tx
            .query_row(
                "SELECT project_id, task_id, worktree_id, session_id FROM workflow_nodes WHERE graph_id = ?1 AND id = ?2",
                params![graph_id, current_node_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        if current_project != binding.project_id
            || current_task != binding.task_id
            || current_worktree != binding.worktree_id
            || current_session != binding.session_id
        {
            return Err(RepositoryError::Invalid(
                "当前节点不属于本次调用绑定的 Worktree/session".into(),
            ));
        }
        let edge = tx
            .query_row(
                "SELECT to_node_id, edge_type, direction_permission, requires_human_approval, authorized, from_node_id FROM workflow_edges WHERE graph_id = ?1 AND id = ?2",
                params![graph_id, edge_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, bool>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流边不存在".into()))?;
        if edge.5 != current_node_id {
            return Err(RepositoryError::Invalid("只能沿当前节点的出边推进".into()));
        }
        if !edge.4 {
            return Err(RepositoryError::Invalid("该工作流边未授权".into()));
        }
        if !valid_persisted_edge(&edge.1, &edge.2, edge.3) {
            return Err(RepositoryError::Invalid(
                "工作流边的方向权限与类型不匹配".into(),
            ));
        }
        if edge.3 {
            let human_approved: bool = tx.query_row(
                "SELECT human_approved FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )?;
            if !human_approved {
                return Err(RepositoryError::HumanApprovalRequired);
            }
        }
        let now = now_millis();
        tx.execute(
            "UPDATE workflow_graphs SET current_node_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![edge.0, now, graph_id],
        )?;
        insert_workflow_event(
            &tx,
            &WorkflowEvent {
                id: None,
                graph_id: graph_id.into(),
                kind: "edge_advanced".into(),
                edge_id: Some(edge_id.into()),
                from_node_id: Some(current_node_id),
                to_node_id: Some(edge.0),
                session_id: binding.session_id.clone(),
                created_at: now,
            },
        )?;
        let revision = bump_board_revision(&tx)?;
        let bindings = {
            let mut statement = tx.prepare(
                "SELECT session_id, worktree_id FROM workflow_nodes WHERE graph_id = ?1",
            )?;
            statement
                .query_map(params![graph_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        ensure_workflow_snapshots_bounded(
            &tx,
            &project_id,
            &task_id,
            bindings
                .iter()
                .map(|(session, worktree)| (session.as_str(), worktree.as_str())),
        )?;
        tx.commit()?;
        Ok(revision)
    }
}

impl BoardRepository for SqliteBoardRepository {
    fn snapshot(&self) -> Result<BoardSnapshot, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        read_snapshot(&connection)
    }
}

fn create_schema(connection: &Connection) -> Result<(), RepositoryError> {
    connection.execute_batch("CREATE TABLE IF NOT EXISTS repository_meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL); INSERT OR IGNORE INTO repository_meta (key, value) VALUES ('schema_version', 1); CREATE TABLE IF NOT EXISTS tasks (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL, status TEXT NOT NULL, max_review_rounds INTEGER NOT NULL, review_round INTEGER NOT NULL, human_approved INTEGER NOT NULL, active_attempt_id TEXT, writer_lease_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS worktrees (id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id), path TEXT NOT NULL, branch TEXT NOT NULL, writer_lease_id TEXT, archived INTEGER NOT NULL, UNIQUE(task_id, path)); CREATE TABLE IF NOT EXISTS attempts (id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), role TEXT NOT NULL, status TEXT NOT NULL, session_id TEXT, summary TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER); CREATE TABLE IF NOT EXISTS task_events (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT REFERENCES worktrees(id), attempt_id TEXT REFERENCES attempts(id), kind TEXT NOT NULL, payload TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS review_comments (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), attempt_id TEXT REFERENCES attempts(id), file_path TEXT NOT NULL, line INTEGER NOT NULL, side TEXT NOT NULL, body TEXT NOT NULL, author_role TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS workflow_graphs (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), owner_session_id TEXT NOT NULL, current_node_id TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS workflow_nodes (graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, id TEXT NOT NULL, kind TEXT NOT NULL, role TEXT NOT NULL, project_id TEXT NOT NULL, task_id TEXT NOT NULL, worktree_id TEXT NOT NULL REFERENCES worktrees(id), session_id TEXT NOT NULL, PRIMARY KEY (graph_id, id), UNIQUE (graph_id, session_id, worktree_id)); CREATE TABLE IF NOT EXISTS workflow_edges (graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, id TEXT NOT NULL, from_node_id TEXT NOT NULL, to_node_id TEXT NOT NULL, edge_type TEXT NOT NULL, direction_permission TEXT NOT NULL, requires_human_approval INTEGER NOT NULL, authorized INTEGER NOT NULL, PRIMARY KEY (graph_id, id), FOREIGN KEY (graph_id, from_node_id) REFERENCES workflow_nodes(graph_id, id), FOREIGN KEY (graph_id, to_node_id) REFERENCES workflow_nodes(graph_id, id)); CREATE TABLE IF NOT EXISTS workflow_events (id INTEGER PRIMARY KEY AUTOINCREMENT, graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, kind TEXT NOT NULL, edge_id TEXT, from_node_id TEXT, to_node_id TEXT, session_id TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS task_events_task_idx ON task_events(task_id, id); CREATE INDEX IF NOT EXISTS review_comments_task_idx ON review_comments(task_id, id); CREATE INDEX IF NOT EXISTS workflow_graphs_binding_idx ON workflow_graphs(project_id, task_id, worktree_id, owner_session_id, updated_at DESC); CREATE INDEX IF NOT EXISTS workflow_events_graph_idx ON workflow_events(graph_id, id);")?;
    crate::automation_store::create_automation_schema(connection)?;
    connection.execute(
        "UPDATE repository_meta SET value = ?1 WHERE key = 'schema_version'",
        params![SCHEMA_VERSION],
    )?;
    Ok(())
}

fn read_snapshot(connection: &Connection) -> Result<BoardSnapshot, RepositoryError> {
    let mut tasks_stmt = connection.prepare("SELECT id, project_id, title, status, max_review_rounds, review_round, human_approved, active_attempt_id, writer_lease_id, created_at, updated_at FROM tasks ORDER BY updated_at DESC")?;
    let tasks = tasks_stmt
        .query_map([], |row| {
            Ok(BoardTask {
                id: row.get(0)?,
                project_id: row.get(1)?,
                title: row.get(2)?,
                status: BoardStatus::parse(&row.get::<_, String>(3)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                max_review_rounds: row.get(4)?,
                review_round: row.get(5)?,
                human_approved: row.get(6)?,
                active_attempt_id: row.get(7)?,
                writer_lease_id: row.get(8)?,
                created_at: row.get(9)?,
                updated_at: row.get(10)?,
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
    let task_events = events_stmt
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
    })
}

fn validate_id(value: &str) -> Result<(), RepositoryError> {
    if value.is_empty() || value.len() > 256 || value.contains('\0') {
        Err(RepositoryError::Invalid("标识无效".into()))
    } else {
        Ok(())
    }
}

fn validate_workflow_read_binding(binding: &WorkflowReadBinding) -> Result<(), RepositoryError> {
    validate_id(&binding.project_id)?;
    validate_id(&binding.task_id)?;
    validate_id(&binding.worktree_id)?;
    validate_id(&binding.session_id)
}

fn validate_workflow_binding(
    binding: &WorkflowBinding,
    expected_revision: u64,
) -> Result<(), RepositoryError> {
    validate_id(&binding.project_id)?;
    validate_id(&binding.task_id)?;
    validate_id(&binding.worktree_id)?;
    validate_id(&binding.session_id)?;
    if binding.expected_revision != expected_revision {
        return Err(RepositoryError::StaleRevision);
    }
    Ok(())
}

fn validate_workflow_graph(graph: &WorkflowGraph) -> Result<(), RepositoryError> {
    validate_id(&graph.id)?;
    validate_id(&graph.project_id)?;
    validate_id(&graph.task_id)?;
    validate_id(&graph.worktree_id)?;
    validate_id(&graph.owner_session_id)?;
    validate_id(&graph.current_node_id)?;
    if graph.nodes.is_empty() || graph.nodes.len() > MAX_WORKFLOW_NODES {
        return Err(RepositoryError::Limit("工作流节点数必须为 1 到 64".into()));
    }
    if graph.edges.len() > MAX_WORKFLOW_EDGES {
        return Err(RepositoryError::Limit("工作流边数超过上限".into()));
    }
    let mut nodes = std::collections::HashMap::new();
    let mut node_bindings = HashSet::new();
    for node in &graph.nodes {
        validate_id(&node.id)?;
        validate_id(&node.project_id)?;
        validate_id(&node.task_id)?;
        validate_id(&node.worktree_id)?;
        validate_id(&node.session_id)?;
        if node.project_id != graph.project_id || node.task_id != graph.task_id {
            return Err(RepositoryError::Invalid(
                "节点不能跨项目或跨任务绑定".into(),
            ));
        }
        if nodes.insert(node.id.as_str(), node).is_some() {
            return Err(RepositoryError::Invalid("工作流节点标识重复".into()));
        }
        if !node_bindings.insert((node.session_id.as_str(), node.worktree_id.as_str())) {
            return Err(RepositoryError::Invalid(
                "同一 Worktree 不能在同一图中重复绑定 session".into(),
            ));
        }
    }
    if !nodes.contains_key(graph.current_node_id.as_str()) {
        return Err(RepositoryError::Invalid("当前节点不存在".into()));
    }
    if !nodes.values().any(|node| {
        node.session_id == graph.owner_session_id && node.worktree_id == graph.worktree_id
    }) {
        return Err(RepositoryError::Invalid(
            "工作流 ownerSessionId/worktreeId 必须绑定到图内节点".into(),
        ));
    }
    let mut edge_ids = HashSet::new();
    for edge in &graph.edges {
        validate_id(&edge.id)?;
        validate_id(&edge.from_node_id)?;
        validate_id(&edge.to_node_id)?;
        if !edge_ids.insert(edge.id.as_str()) {
            return Err(RepositoryError::Invalid("工作流边标识重复".into()));
        }
        let Some(from) = nodes.get(edge.from_node_id.as_str()) else {
            return Err(RepositoryError::Invalid("工作流边起点不存在".into()));
        };
        let Some(to) = nodes.get(edge.to_node_id.as_str()) else {
            return Err(RepositoryError::Invalid("工作流边终点无效".into()));
        };
        if edge.from_node_id == edge.to_node_id {
            return Err(RepositoryError::Invalid("工作流边不能指向自身".into()));
        }
        if !edge.authorized {
            return Err(RepositoryError::Invalid("工作流边未授权".into()));
        }
        let valid = match edge.edge_type {
            WorkflowEdgeType::Handoff => matches!(
                edge.direction_permission,
                DirectionPermission::Write | DirectionPermission::Coordinate
            ),
            WorkflowEdgeType::Parallel => {
                edge.direction_permission == DirectionPermission::Coordinate
            }
            WorkflowEdgeType::Merge => {
                edge.direction_permission == DirectionPermission::HumanGate
                    && edge.requires_human_approval
            }
            WorkflowEdgeType::ReviewLoop => {
                edge.direction_permission == DirectionPermission::ReadOnly
            }
        };
        if !valid {
            return Err(RepositoryError::Invalid(
                "工作流边类型与方向权限不匹配".into(),
            ));
        }
        if edge.direction_permission == DirectionPermission::Write
            && (from.role != WorkflowRole::Coder || to.role != WorkflowRole::Coder)
        {
            return Err(RepositoryError::Invalid(
                "Planner/Reviewer 只读节点不能获得写方向权限".into(),
            ));
        }
    }
    Ok(())
}

fn validate_workflow_storage(
    tx: &rusqlite::Transaction<'_>,
    binding: &WorkflowBinding,
    graph: &WorkflowGraph,
) -> Result<(), RepositoryError> {
    let task_project = tx
        .query_row(
            "SELECT project_id FROM tasks WHERE id = ?1",
            params![binding.task_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(|| RepositoryError::NotFound("工作流绑定的任务不存在".into()))?;
    if task_project != binding.project_id {
        return Err(RepositoryError::Invalid(
            "工作流绑定与任务所属项目不一致".into(),
        ));
    }
    let mut worktrees = HashSet::new();
    worktrees.insert(binding.worktree_id.as_str());
    worktrees.extend(graph.nodes.iter().map(|node| node.worktree_id.as_str()));
    for worktree_id in worktrees {
        let worktree = tx
            .query_row(
                "SELECT task_id, archived FROM worktrees WHERE id = ?1",
                params![worktree_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流绑定的 Worktree 不存在".into()))?;
        if worktree.0 != binding.task_id || worktree.1 {
            return Err(RepositoryError::Invalid(
                "工作流节点只能绑定当前任务的活跃 Worktree".into(),
            ));
        }
    }
    Ok(())
}

fn valid_persisted_edge(edge_type: &str, permission: &str, requires_human: bool) -> bool {
    match (edge_type, permission) {
        ("handoff", "write")
        | ("handoff", "coordinate")
        | ("parallel", "coordinate")
        | ("review_loop", "read_only") => true,
        ("merge", "human_gate") => requires_human,
        _ => false,
    }
}

fn workflow_node_kind(kind: WorkflowNodeKind) -> &'static str {
    match kind {
        WorkflowNodeKind::Session => "session",
        WorkflowNodeKind::Bot => "bot",
    }
}

fn parse_workflow_node_kind(value: &str) -> Result<WorkflowNodeKind, RepositoryError> {
    match value {
        "session" => Ok(WorkflowNodeKind::Session),
        "bot" => Ok(WorkflowNodeKind::Bot),
        _ => Err(RepositoryError::Invalid("工作流节点类型无效".into())),
    }
}

fn workflow_role(role: WorkflowRole) -> &'static str {
    match role {
        WorkflowRole::Planner => "Planner",
        WorkflowRole::Coder => "Coder",
        WorkflowRole::Reviewer => "Reviewer",
    }
}

fn parse_workflow_role(value: &str) -> Result<WorkflowRole, RepositoryError> {
    match value {
        "Planner" => Ok(WorkflowRole::Planner),
        "Coder" => Ok(WorkflowRole::Coder),
        "Reviewer" => Ok(WorkflowRole::Reviewer),
        _ => Err(RepositoryError::Invalid("工作流节点角色无效".into())),
    }
}

fn workflow_edge_type(edge_type: WorkflowEdgeType) -> &'static str {
    match edge_type {
        WorkflowEdgeType::Handoff => "handoff",
        WorkflowEdgeType::Parallel => "parallel",
        WorkflowEdgeType::Merge => "merge",
        WorkflowEdgeType::ReviewLoop => "review_loop",
    }
}

fn parse_workflow_edge_type(value: &str) -> Result<WorkflowEdgeType, RepositoryError> {
    match value {
        "handoff" => Ok(WorkflowEdgeType::Handoff),
        "parallel" => Ok(WorkflowEdgeType::Parallel),
        "merge" => Ok(WorkflowEdgeType::Merge),
        "review_loop" => Ok(WorkflowEdgeType::ReviewLoop),
        _ => Err(RepositoryError::Invalid("工作流边类型无效".into())),
    }
}

fn direction_permission(permission: DirectionPermission) -> &'static str {
    match permission {
        DirectionPermission::ReadOnly => "read_only",
        DirectionPermission::Write => "write",
        DirectionPermission::Coordinate => "coordinate",
        DirectionPermission::HumanGate => "human_gate",
    }
}

fn parse_direction_permission(value: &str) -> Result<DirectionPermission, RepositoryError> {
    match value {
        "read_only" => Ok(DirectionPermission::ReadOnly),
        "write" => Ok(DirectionPermission::Write),
        "coordinate" => Ok(DirectionPermission::Coordinate),
        "human_gate" => Ok(DirectionPermission::HumanGate),
        _ => Err(RepositoryError::Invalid("边方向权限无效".into())),
    }
}

fn require_expected_revision(
    tx: &rusqlite::Transaction<'_>,
    expected_revision: u64,
) -> Result<(), RepositoryError> {
    let current = tx
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        .max(0) as u64;
    if current != expected_revision {
        Err(RepositoryError::StaleRevision)
    } else {
        Ok(())
    }
}

fn insert_workflow_event(
    tx: &rusqlite::Transaction<'_>,
    event: &WorkflowEvent,
) -> Result<i64, RepositoryError> {
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM workflow_events WHERE graph_id = ?1",
        params![event.graph_id],
        |row| row.get(0),
    )?;
    if count >= MAX_WORKFLOW_EVENTS as i64 {
        return Err(RepositoryError::Limit("工作流图事件已达到上限".into()));
    }
    tx.execute(
        "INSERT INTO workflow_events (graph_id, kind, edge_id, from_node_id, to_node_id, session_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            event.graph_id,
            event.kind,
            event.edge_id,
            event.from_node_id,
            event.to_node_id,
            event.session_id,
            event.created_at
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

fn read_workflow_snapshot(
    connection: &Connection,
    binding: &WorkflowReadBinding,
) -> Result<WorkflowSnapshot, RepositoryError> {
    let revision = connection
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        .max(0) as u64;
    let mut graph_stmt = connection.prepare(
        "SELECT DISTINCT g.id, g.project_id, g.task_id, g.worktree_id, g.owner_session_id, g.current_node_id FROM workflow_graphs g WHERE g.project_id = ?1 AND g.task_id = ?2 AND EXISTS (SELECT 1 FROM workflow_nodes n WHERE n.graph_id = g.id AND n.session_id = ?3 AND n.worktree_id = ?4) ORDER BY g.updated_at DESC, g.id LIMIT ?5",
    )?;
    let graph_rows = graph_stmt.query_map(
        params![
            binding.project_id,
            binding.task_id,
            binding.session_id,
            binding.worktree_id,
            MAX_WORKFLOW_GRAPHS as i64
        ],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        },
    )?;
    let mut graphs = Vec::new();
    for graph_row in graph_rows {
        let (id, project_id, task_id, worktree_id, owner_session_id, current_node_id) = graph_row?;
        let mut node_stmt = connection.prepare(
            "SELECT id, kind, role, project_id, task_id, worktree_id, session_id FROM workflow_nodes WHERE graph_id = ?1 ORDER BY id",
        )?;
        let nodes = node_stmt
            .query_map(params![&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })?
            .map(|row| {
                let (id, kind, role, project_id, task_id, worktree_id, session_id) = row?;
                Ok(WorkflowNode {
                    id,
                    kind: parse_workflow_node_kind(&kind)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    role: parse_workflow_role(&role).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    project_id,
                    task_id,
                    worktree_id,
                    session_id,
                })
            })
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        let mut edge_stmt = connection.prepare(
            "SELECT id, from_node_id, to_node_id, edge_type, direction_permission, requires_human_approval, authorized FROM workflow_edges WHERE graph_id = ?1 ORDER BY id",
        )?;
        let edges = edge_stmt
            .query_map(params![&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, bool>(6)?,
                ))
            })?
            .map(|row| {
                let (id, from, to, edge_type, permission, human, authorized) = row?;
                Ok(WorkflowEdge {
                    id,
                    from_node_id: from,
                    to_node_id: to,
                    edge_type: parse_workflow_edge_type(&edge_type)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    direction_permission: parse_direction_permission(&permission)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    requires_human_approval: human,
                    authorized,
                })
            })
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        let mut event_stmt = connection.prepare(
            "SELECT id, graph_id, kind, edge_id, from_node_id, to_node_id, session_id, created_at FROM workflow_events WHERE graph_id = ?1 ORDER BY id",
        )?;
        let events = event_stmt
            .query_map(params![&id], |row| {
                Ok(WorkflowEvent {
                    id: Some(row.get(0)?),
                    graph_id: row.get(1)?,
                    kind: row.get(2)?,
                    edge_id: row.get(3)?,
                    from_node_id: row.get(4)?,
                    to_node_id: row.get(5)?,
                    session_id: row.get(6)?,
                    created_at: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        graphs.push(WorkflowGraphState {
            graph: WorkflowGraph {
                id,
                project_id,
                task_id,
                worktree_id,
                owner_session_id,
                current_node_id,
                nodes,
                edges,
            },
            events,
        });
    }
    Ok(WorkflowSnapshot { revision, graphs })
}

fn ensure_workflow_snapshots_bounded<'a>(
    connection: &Connection,
    project_id: &str,
    task_id: &str,
    bindings: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<(), RepositoryError> {
    let bindings = bindings.collect::<HashSet<_>>();
    for (session_id, worktree_id) in bindings {
        let snapshot = read_workflow_snapshot(
            connection,
            &WorkflowReadBinding {
                project_id: project_id.to_string(),
                task_id: task_id.to_string(),
                worktree_id: worktree_id.to_string(),
                session_id: session_id.to_string(),
            },
        )?;
        ensure_workflow_snapshot_size(&snapshot)?;
    }
    Ok(())
}

fn ensure_workflow_snapshot_size(snapshot: &WorkflowSnapshot) -> Result<(), RepositoryError> {
    let bytes = serde_json::to_vec(snapshot)?;
    const RESPONSE_ENVELOPE_BYTES: usize = 4096;
    if bytes.len() > crate::limits::MAX_RPC_BYTES.saturating_sub(RESPONSE_ENVELOPE_BYTES) {
        return Err(RepositoryError::Limit("工作流快照超过 RPC 响应上限".into()));
    }
    Ok(())
}

fn insert_event_tx(
    tx: &rusqlite::Transaction<'_>,
    event: &TaskEvent,
) -> Result<i64, RepositoryError> {
    validate_id(&event.task_id)?;
    validate_text(&event.kind)?;
    validate_text(&event.payload)?;
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM task_events WHERE task_id = ?1",
        params![event.task_id],
        |row| row.get(0),
    )?;
    if count >= MAX_EVENTS_PER_TASK {
        return Err(RepositoryError::Limit("任务事件已达到有界上限".into()));
    }
    tx.execute(
        "INSERT INTO task_events (task_id, worktree_id, attempt_id, kind, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![event.task_id, event.worktree_id, event.attempt_id, event.kind, event.payload, event.created_at],
    )?;
    Ok(tx.last_insert_rowid())
}

fn bump_board_revision(tx: &rusqlite::Transaction<'_>) -> Result<u64, RepositoryError> {
    let current: i64 = tx
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let next = current.max(0).saturating_add(1);
    tx.execute(
        "INSERT INTO repository_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![BOARD_REVISION_KEY, next],
    )?;
    Ok(next as u64)
}

fn read_role_file(root: &Path, name: &str) -> Result<Option<String>, RepositoryError> {
    let path = root.join(name);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(RepositoryError::Invalid(format!(
            "{name} 必须是项目根目录内的普通文件"
        )));
    }
    let canonical = path.canonicalize()?;
    if canonical.parent() != Some(root) {
        return Err(RepositoryError::Invalid(format!(
            "{name} 路径越出项目根目录"
        )));
    }
    let file = fs::File::open(&canonical)?;
    let mut bytes = Vec::new();
    file.take(MAX_ROLE_CONTEXT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_ROLE_CONTEXT_BYTES {
        return Err(RepositoryError::Limit(format!("{name} 超过上下文大小上限")));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| RepositoryError::Invalid(format!("{name} 必须是 UTF-8 文本")))
}
fn validate_text(value: &str) -> Result<(), RepositoryError> {
    if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.contains('\0') {
        Err(RepositoryError::Invalid("文本为空、过长或包含 NUL".into()))
    } else {
        Ok(())
    }
}
fn role_name(role: AttemptRole) -> &'static str {
    match role {
        AttemptRole::Planner => "Planner",
        AttemptRole::Coder => "Coder",
        AttemptRole::Reviewer => "Reviewer",
    }
}
fn parse_role(value: &str) -> Result<AttemptRole, RepositoryError> {
    match value {
        "Planner" => Ok(AttemptRole::Planner),
        "Coder" => Ok(AttemptRole::Coder),
        "Reviewer" => Ok(AttemptRole::Reviewer),
        _ => Err(RepositoryError::Invalid("角色无效".into())),
    }
}
fn attempt_status_name(status: AttemptStatus) -> &'static str {
    match status {
        AttemptStatus::Running => "Running",
        AttemptStatus::Reported => "Reported",
        AttemptStatus::Failed => "Failed",
        AttemptStatus::Blocked => "Blocked",
        AttemptStatus::Exited => "Exited",
        AttemptStatus::Interrupted => "INTERRUPTED",
    }
}
fn parse_attempt_status(value: &str) -> Result<AttemptStatus, RepositoryError> {
    match value {
        "Running" => Ok(AttemptStatus::Running),
        "Reported" => Ok(AttemptStatus::Reported),
        "Failed" => Ok(AttemptStatus::Failed),
        "Blocked" => Ok(AttemptStatus::Blocked),
        "Exited" => Ok(AttemptStatus::Exited),
        "INTERRUPTED" => Ok(AttemptStatus::Interrupted),
        _ => Err(RepositoryError::Invalid("attempt 状态无效".into())),
    }
}
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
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

#[cfg(test)]
mod tests {
    use super::*;
    fn repo(label: &str) -> (PathBuf, SqliteBoardRepository) {
        let dir = std::env::temp_dir().join(format!(
            "agentterm-core-{label}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db = SqliteBoardRepository::open(dir.join(format!("{label}.sqlite"))).unwrap();
        (dir, db)
    }
    fn task(id: &str) -> BoardTask {
        BoardTask {
            id: id.into(),
            project_id: "project".into(),
            title: id.into(),
            status: BoardStatus::Todo,
            max_review_rounds: 2,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    fn workflow_graph(task_id: &str, worktree_id: &str) -> WorkflowGraph {
        WorkflowGraph {
            id: "graph-1".into(),
            project_id: "project".into(),
            task_id: task_id.into(),
            worktree_id: worktree_id.into(),
            owner_session_id: "session-1".into(),
            current_node_id: "coder".into(),
            nodes: vec![
                WorkflowNode {
                    id: "coder".into(),
                    kind: WorkflowNodeKind::Bot,
                    role: WorkflowRole::Coder,
                    project_id: "project".into(),
                    task_id: task_id.into(),
                    worktree_id: worktree_id.into(),
                    session_id: "session-1".into(),
                },
                WorkflowNode {
                    id: "reviewer".into(),
                    kind: WorkflowNodeKind::Bot,
                    role: WorkflowRole::Reviewer,
                    project_id: "project".into(),
                    task_id: task_id.into(),
                    worktree_id: worktree_id.into(),
                    session_id: "session-2".into(),
                },
                WorkflowNode {
                    id: "merge".into(),
                    kind: WorkflowNodeKind::Session,
                    role: WorkflowRole::Coder,
                    project_id: "project".into(),
                    task_id: task_id.into(),
                    worktree_id: worktree_id.into(),
                    session_id: "session-3".into(),
                },
            ],
            edges: vec![
                WorkflowEdge {
                    id: "review".into(),
                    from_node_id: "coder".into(),
                    to_node_id: "reviewer".into(),
                    edge_type: WorkflowEdgeType::ReviewLoop,
                    direction_permission: DirectionPermission::ReadOnly,
                    requires_human_approval: false,
                    authorized: true,
                },
                WorkflowEdge {
                    id: "parallel".into(),
                    from_node_id: "reviewer".into(),
                    to_node_id: "merge".into(),
                    edge_type: WorkflowEdgeType::Parallel,
                    direction_permission: DirectionPermission::Coordinate,
                    requires_human_approval: false,
                    authorized: true,
                },
                WorkflowEdge {
                    id: "merge".into(),
                    from_node_id: "merge".into(),
                    to_node_id: "coder".into(),
                    edge_type: WorkflowEdgeType::Merge,
                    direction_permission: DirectionPermission::HumanGate,
                    requires_human_approval: true,
                    authorized: true,
                },
            ],
        }
    }

    fn workflow_fixture(label: &str) -> (PathBuf, SqliteBoardRepository, WorkflowGraph) {
        let (dir, repo) = repo(label);
        repo.create_task(&task("task-1")).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "task-1".into(),
            path: "/tmp/workflow-w1".into(),
            branch: "workflow".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        (dir, repo, workflow_graph("task-1", "w1"))
    }

    fn workflow_binding(session_id: &str, expected_revision: u64) -> WorkflowBinding {
        WorkflowBinding {
            project_id: "project".into(),
            task_id: "task-1".into(),
            worktree_id: "w1".into(),
            session_id: session_id.into(),
            expected_revision,
        }
    }

    #[test]
    fn workflow_graph_advances_replays_and_requires_human_merge_approval() {
        let (_dir, repo, graph) = workflow_fixture("workflow-replay");
        assert_eq!(
            repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph)
                .unwrap(),
            3
        );
        assert!(matches!(
            repo.advance_workflow(2, &workflow_binding("session-1", 2), "graph-1", "review"),
            Err(RepositoryError::StaleRevision)
        ));
        repo.advance_workflow(3, &workflow_binding("session-1", 3), "graph-1", "review")
            .unwrap();
        assert!(matches!(
            repo.upsert_workflow(4, &workflow_binding("session-1", 4), &graph),
            Err(RepositoryError::Conflict(message)) if message.contains("不能改写")
        ));
        let revision = repo
            .advance_workflow(4, &workflow_binding("session-2", 4), "graph-1", "parallel")
            .unwrap();
        assert_eq!(revision, 5);
        assert!(matches!(
            repo.advance_workflow(5, &workflow_binding("session-3", 5), "graph-1", "merge"),
            Err(RepositoryError::HumanApprovalRequired)
        ));
        {
            let connection = repo.connection.lock().unwrap();
            connection
                .execute(
                    "UPDATE tasks SET human_approved = 1, status = 'Done' WHERE id = 'task-1'",
                    [],
                )
                .unwrap();
        }
        assert_eq!(
            repo.advance_workflow(5, &workflow_binding("session-3", 5), "graph-1", "merge")
                .unwrap(),
            6
        );
        let snapshot = repo
            .workflow_snapshot(&WorkflowReadBinding {
                project_id: "project".into(),
                task_id: "task-1".into(),
                worktree_id: "w1".into(),
                session_id: "session-3".into(),
            })
            .unwrap();
        assert_eq!(snapshot.revision, 6);
        assert_eq!(snapshot.graphs[0].graph.current_node_id, "coder");
        assert_eq!(snapshot.graphs[0].events.len(), 4);
        assert_eq!(
            snapshot.graphs[0].events[3].edge_id.as_deref(),
            Some("merge")
        );
    }

    #[test]
    fn workflow_rejects_unauthorized_edges_and_cross_project_bindings() {
        let (_dir, repo, mut graph) = workflow_fixture("workflow-deny");
        graph.edges[0].authorized = false;
        assert!(matches!(
            repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
            Err(RepositoryError::Invalid(message)) if message.contains("未授权")
        ));
        graph.edges[0].authorized = true;
        let mut cross_project = workflow_binding("session-1", 2);
        cross_project.project_id = "other-project".into();
        assert!(matches!(
            repo.upsert_workflow(2, &cross_project, &graph),
            Err(RepositoryError::Invalid(message)) if message.contains("同一 project")
        ));
        assert_eq!(repo.board_revision().unwrap(), 2);
    }

    #[test]
    fn planner_handoff_is_coordinate_only_and_cannot_take_write_permission() {
        let (_dir, repo, mut graph) = workflow_fixture("workflow-planner-handoff");
        graph.current_node_id = "planner".into();
        graph.nodes[0].id = "planner".into();
        graph.nodes[0].role = WorkflowRole::Planner;
        graph.nodes[1].role = WorkflowRole::Coder;
        graph.edges[0].from_node_id = "planner".into();
        graph.edges[0].edge_type = WorkflowEdgeType::Handoff;
        graph.edges[0].direction_permission = DirectionPermission::Write;
        graph.edges[2].to_node_id = "planner".into();

        assert!(matches!(
            repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
            Err(RepositoryError::Invalid(message)) if message.contains("只读")
        ));

        graph.edges[0].direction_permission = DirectionPermission::Coordinate;
        assert_eq!(
            repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph)
                .unwrap(),
            3
        );
    }

    #[test]
    fn workflow_rejects_duplicate_session_worktree_node_bindings() {
        let (_dir, repo, mut graph) = workflow_fixture("workflow-duplicate-node-binding");
        let mut duplicate = graph.nodes[1].clone();
        duplicate.id = "reviewer-duplicate".into();
        graph.nodes.push(duplicate);
        assert!(matches!(
            repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
            Err(RepositoryError::Invalid(message)) if message.contains("重复绑定")
        ));
        assert_eq!(repo.board_revision().unwrap(), 2);
    }

    #[test]
    fn workflow_rejects_more_than_the_global_graph_limit() {
        let (_dir, repo, mut graph) = workflow_fixture("workflow-graph-limit");
        for index in 0..MAX_WORKFLOW_GRAPHS {
            graph.id = format!("graph-{index}");
            let revision = 2 + index as u64;
            assert_eq!(
                repo.upsert_workflow(revision, &workflow_binding("session-1", revision), &graph)
                    .unwrap(),
                revision + 1
            );
        }
        graph.id = "graph-over-limit".into();
        let revision = 2 + MAX_WORKFLOW_GRAPHS as u64;
        assert!(matches!(
            repo.upsert_workflow(
                revision,
                &workflow_binding("session-1", revision),
                &graph
            ),
            Err(RepositoryError::Limit(message)) if message.contains("数量")
        ));
        assert_eq!(repo.board_revision().unwrap(), revision);
    }

    #[test]
    fn sqlite_uses_wal_and_schema_tables() {
        let (_dir, repo) = repo("wal");
        let snapshot = repo.snapshot().unwrap();
        assert_eq!(snapshot.schema_version, 2);
        let connection = repo.connection.lock().unwrap();
        assert_eq!(
            connection
                .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
                .unwrap()
                .to_lowercase(),
            "wal"
        );
    }
    #[test]
    fn board_revision_increments_only_for_successful_mutations() {
        let (_dir, repo) = repo("revision");
        assert_eq!(repo.board_revision().unwrap(), 0);
        repo.create_task(&task("t1")).unwrap();
        assert_eq!(repo.board_revision().unwrap(), 1);
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "t1".into(),
            path: "/tmp/w1".into(),
            branch: "main".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        assert_eq!(repo.board_revision().unwrap(), 2);
        repo.acquire_writer_lease("w1", "lease-1").unwrap();
        assert_eq!(repo.board_revision().unwrap(), 3);
        assert!(matches!(
            repo.acquire_writer_lease("w1", "lease-2"),
            Err(RepositoryError::LeaseConflict)
        ));
        assert_eq!(repo.board_revision().unwrap(), 3);
        let database = repo.path().to_path_buf();
        drop(repo);
        assert_eq!(
            SqliteBoardRepository::open(database)
                .unwrap()
                .board_revision()
                .unwrap(),
            3
        );
    }
    #[test]
    fn parallel_worktrees_allow_one_lease_each_and_reject_second_writer() {
        let (_dir, repo) = repo("leases");
        repo.create_task(&task("t1")).unwrap();
        for id in ["w1", "w2"] {
            repo.attach_worktree(&WorktreeRecord {
                id: id.into(),
                task_id: "t1".into(),
                path: format!("/tmp/{id}"),
                branch: id.into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        }
        repo.acquire_writer_lease("w1", "lease-a").unwrap();
        assert!(matches!(
            repo.acquire_writer_lease("w1", "lease-b"),
            Err(RepositoryError::LeaseConflict)
        ));
        repo.acquire_writer_lease("w2", "lease-b").unwrap();
        let snapshot = repo.snapshot().unwrap();
        assert_eq!(snapshot.tasks[0].writer_lease_id, None);
        assert_eq!(
            snapshot
                .worktrees
                .iter()
                .find(|worktree| worktree.id == "w1")
                .and_then(|worktree| worktree.writer_lease_id.as_deref()),
            Some("lease-a")
        );
        assert_eq!(
            snapshot
                .worktrees
                .iter()
                .find(|worktree| worktree.id == "w2")
                .and_then(|worktree| worktree.writer_lease_id.as_deref()),
            Some("lease-b")
        );
        repo.release_writer_lease("w1", "lease-a").unwrap();
        assert_eq!(
            repo.snapshot()
                .unwrap()
                .worktrees
                .iter()
                .find(|worktree| worktree.id == "w2")
                .and_then(|worktree| worktree.writer_lease_id.as_deref()),
            Some("lease-b")
        );
    }
    #[test]
    fn reviewer_is_read_only_and_human_approval_is_required_for_done() {
        let (_dir, repo) = repo("review");
        let mut task = task("t1");
        task.status = BoardStatus::InProgress;
        repo.create_task(&task).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "t1".into(),
            path: "/tmp/w1".into(),
            branch: "review".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        let comment = ReviewComment {
            id: None,
            task_id: "t1".into(),
            worktree_id: "w1".into(),
            attempt_id: None,
            file_path: "src/lib.rs".into(),
            line: 4,
            side: "new".into(),
            body: "请补测试".into(),
            author_role: AttemptRole::Reviewer,
            created_at: 2,
        };
        let reviewer = AttemptRecord {
            id: "reviewer-1".into(),
            task_id: "t1".into(),
            worktree_id: "w1".into(),
            role: AttemptRole::Reviewer,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "评审".into(),
            started_at: 2,
            ended_at: None,
        };
        assert!(matches!(
            repo.start_attempt(&reviewer, Some("lease")),
            Err(RepositoryError::ReadOnlyRole)
        ));
        assert!(repo.human_finalize_done("t1", 2).is_err());
        repo.start_attempt(&reviewer, None).unwrap();
        repo.add_review_comment(&comment).unwrap();
        repo.reviewer_decision("t1", true, "通过结构化评审", 3)
            .unwrap();
        repo.human_finalize_done("t1", 4).unwrap();
        assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
    }
    #[test]
    fn failed_review_hits_blocked_after_max_rounds_then_can_be_reopened() {
        let (_dir, repo) = repo("rounds");
        let mut task = task("t1");
        task.status = BoardStatus::InProgress;
        repo.create_task(&task).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "t1".into(),
            path: "/tmp/w1".into(),
            branch: "main".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        for id in ["reviewer-1", "reviewer-2"] {
            repo.start_attempt(
                &AttemptRecord {
                    id: id.into(),
                    task_id: "t1".into(),
                    worktree_id: "w1".into(),
                    role: AttemptRole::Reviewer,
                    status: AttemptStatus::Running,
                    session_id: None,
                    summary: "评审".into(),
                    started_at: 2,
                    ended_at: None,
                },
                None,
            )
            .unwrap();
            assert_eq!(
                repo.reviewer_decision("t1", false, "打回", 2).unwrap(),
                if id == "reviewer-1" {
                    BoardStatus::InProgress
                } else {
                    BoardStatus::Blocked
                }
            );
        }
        repo.human_finalize_done("t1", 4).unwrap();
        assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
    }
    #[test]
    fn coder_reviewer_fix_review_loop_is_bounded_and_requires_human_finalize() {
        let (_dir, repo) = repo("review-loop");
        let mut task = task("t1");
        task.max_review_rounds = 2;
        repo.create_task(&task).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "t1".into(),
            path: "/tmp/w1".into(),
            branch: "review-loop".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        repo.acquire_writer_lease("w1", "lease-1").unwrap();
        for id in ["coder-1", "coder-2"] {
            repo.start_attempt(
                &AttemptRecord {
                    id: id.into(),
                    task_id: "t1".into(),
                    worktree_id: "w1".into(),
                    role: AttemptRole::Coder,
                    status: AttemptStatus::Running,
                    session_id: None,
                    summary: "编码自测".into(),
                    started_at: 1,
                    ended_at: None,
                },
                Some("lease-1"),
            )
            .unwrap();
            repo.start_attempt(
                &AttemptRecord {
                    id: format!("reviewer-{id}"),
                    task_id: "t1".into(),
                    worktree_id: "w1".into(),
                    role: AttemptRole::Reviewer,
                    status: AttemptStatus::Running,
                    session_id: None,
                    summary: "异构评审".into(),
                    started_at: 2,
                    ended_at: None,
                },
                None,
            )
            .unwrap();
            assert_eq!(
                repo.reviewer_decision("t1", false, "异构 Reviewer 打回", 3)
                    .unwrap(),
                if id == "coder-1" {
                    BoardStatus::InProgress
                } else {
                    BoardStatus::Blocked
                }
            );
        }
        repo.human_finalize_done("t1", 4).unwrap();
        assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
    }
    #[test]
    fn steer_requires_writer_lease_and_is_bounded_event() {
        let (_dir, repo) = repo("steer");
        repo.create_task(&task("t1")).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "t1".into(),
            path: "/tmp/w1".into(),
            branch: "main".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        repo.acquire_writer_lease("w1", "lease").unwrap();
        repo.start_attempt(
            &AttemptRecord {
                id: "a1".into(),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Coder,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "编码".into(),
                started_at: 1,
                ended_at: None,
            },
            Some("lease"),
        )
        .unwrap();
        assert!(repo.steer("t1", "w1", "a1", "other", "修正", 2).is_err());
        repo.steer("t1", "w1", "a1", "lease", "修正", 2).unwrap();
        assert_eq!(repo.snapshot().unwrap().task_events.len(), 1);
    }
    #[test]
    fn steer_rejects_non_coder_attempt_and_mismatched_worktree() {
        let (_dir, repo) = repo("steer-boundary");
        repo.create_task(&task("t1")).unwrap();
        for id in ["w1", "w2"] {
            repo.attach_worktree(&WorktreeRecord {
                id: id.into(),
                task_id: "t1".into(),
                path: format!("/tmp/{id}"),
                branch: id.into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        }
        repo.acquire_writer_lease("w1", "lease-1").unwrap();
        repo.start_attempt(
            &AttemptRecord {
                id: "coder".into(),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Coder,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "编码".into(),
                started_at: 1,
                ended_at: None,
            },
            Some("lease-1"),
        )
        .unwrap();
        repo.start_attempt(
            &AttemptRecord {
                id: "reviewer".into(),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Reviewer,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "评审".into(),
                started_at: 2,
                ended_at: None,
            },
            None,
        )
        .unwrap();
        assert!(matches!(
            repo.steer("t1", "w1", "reviewer", "lease-1", "修正", 3),
            Err(RepositoryError::Invalid(_))
        ));

        repo.acquire_writer_lease("w2", "lease-2").unwrap();
        assert!(matches!(
            repo.steer("t1", "w2", "coder", "lease-2", "修正", 3),
            Err(RepositoryError::Invalid(_))
        ));
    }
    #[test]
    fn reviewer_decision_requires_in_review_and_rejects_terminal_tasks() {
        let (_dir, repo) = repo("state-machine");
        for (id, status) in [
            ("todo", BoardStatus::Todo),
            ("done", BoardStatus::Done),
            ("in-progress", BoardStatus::InProgress),
        ] {
            let mut record = task(id);
            record.status = status;
            repo.create_task(&record).unwrap();
            assert!(repo.reviewer_decision(id, true, "通过", 2).is_err());
            assert_eq!(
                repo.snapshot()
                    .unwrap()
                    .tasks
                    .iter()
                    .find(|item| item.id == id)
                    .unwrap()
                    .status,
                status
            );
        }
    }
    #[test]
    fn reviewer_and_human_events_obey_the_per_task_limit() {
        let (_dir, repo) = repo("event-limit");
        let mut review_task = task("review");
        review_task.status = BoardStatus::InProgress;
        repo.create_task(&review_task).unwrap();
        repo.attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "review".into(),
            path: "/tmp/w1".into(),
            branch: "main".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
        repo.start_attempt(
            &AttemptRecord {
                id: "reviewer".into(),
                task_id: "review".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Reviewer,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "评审".into(),
                started_at: 1,
                ended_at: None,
            },
            None,
        )
        .unwrap();
        for index in 0..MAX_EVENTS_PER_TASK {
            repo.append_event(&TaskEvent {
                id: None,
                task_id: "review".into(),
                worktree_id: None,
                attempt_id: None,
                kind: "Progress".into(),
                payload: index.to_string(),
                created_at: index as u64,
            })
            .unwrap();
        }
        assert!(matches!(
            repo.reviewer_decision("review", true, "通过", 300),
            Err(RepositoryError::Limit(_))
        ));
        assert_eq!(
            repo.snapshot().unwrap().tasks[0].status,
            BoardStatus::InReview
        );

        let mut human_task = task("human");
        human_task.status = BoardStatus::InReview;
        repo.create_task(&human_task).unwrap();
        for index in 0..MAX_EVENTS_PER_TASK {
            repo.append_event(&TaskEvent {
                id: None,
                task_id: "human".into(),
                worktree_id: None,
                attempt_id: None,
                kind: "Progress".into(),
                payload: index.to_string(),
                created_at: index as u64,
            })
            .unwrap();
        }
        assert!(matches!(
            repo.human_finalize_done("human", 300),
            Err(RepositoryError::Limit(_))
        ));
        let saved = repo
            .snapshot()
            .unwrap()
            .tasks
            .into_iter()
            .find(|item| item.id == "human")
            .unwrap();
        assert_eq!(saved.status, BoardStatus::InReview);
        assert!(!saved.human_approved);
    }
    #[test]
    fn migration_is_one_transaction_and_archives_read_only_json() {
        let (dir, repo) = repo("migration");
        let legacy = dir.join("legacy.json");
        fs::write(
            &legacy,
            r#"{"tasks":[{"id":"legacy-1","projectId":"p1","title":"旧任务"}]}"#,
        )
        .unwrap();
        let report = repo.migrate_legacy_json(&legacy).unwrap();
        assert!(report.migrated);
        assert_eq!(report.tasks, 1);
        assert!(
            fs::metadata(report.archive_path.unwrap())
                .unwrap()
                .permissions()
                .readonly()
        );
        assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
        assert!(!repo.migrate_legacy_json(&legacy).unwrap().migrated);
    }
    #[test]
    fn empty_snapshot_migration_is_a_successful_noop() {
        let (dir, repo) = repo("migration-empty");
        let legacy = dir.join("empty.json");
        fs::write(&legacy, r#"{"tasks":[]}"#).unwrap();
        let report = repo.migrate_legacy_json(&legacy).unwrap();
        assert!(report.migrated);
        assert_eq!(report.tasks, 0);
        assert!(repo.snapshot().unwrap().tasks.is_empty());
        assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
    }
    #[test]
    fn migration_imports_worktrees_attempts_events_and_comments_in_one_readback() {
        let (dir, repo) = repo("migration-relations");
        let legacy = dir.join("legacy.json");
        fs::write(
            &legacy,
            r#"{"tasks":[{"id":"t1","projectId":"p1","title":"旧任务","worktrees":[{"id":"w1","path":"C:/w1","branch":"legacy"}],"attempts":[{"id":"a1","worktreeId":"w1","role":"Coder","status":"Reported","summary":"完成"}],"taskEvents":[{"kind":"CoderReport","payload":"ok"}],"reviewComments":[{"worktreeId":"w1","filePath":"src/lib.rs","line":4,"body":"请补测试","authorRole":"Reviewer"}]}]}"#,
        )
        .unwrap();
        let report = repo.migrate_legacy_json(&legacy).unwrap();
        assert_eq!(
            (
                report.tasks,
                report.worktrees,
                report.attempts,
                report.task_events,
                report.review_comments
            ),
            (1, 1, 1, 1, 1)
        );
        let snapshot = repo.snapshot().unwrap();
        assert_eq!(snapshot.worktrees.len(), 1);
        assert_eq!(snapshot.attempts.len(), 1);
        assert_eq!(snapshot.task_events.len(), 1);
        assert_eq!(snapshot.review_comments.len(), 1);
        assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
    }
    #[test]
    fn corrupt_json_rolls_back_without_creating_tasks() {
        let (dir, repo) = repo("corrupt");
        let legacy = dir.join("legacy.json");
        fs::write(&legacy, b"{broken").unwrap();
        assert!(repo.migrate_legacy_json(&legacy).is_err());
        assert!(repo.snapshot().unwrap().tasks.is_empty());
    }
    #[test]
    fn invalid_later_record_rolls_back_the_whole_migration_transaction() {
        let (dir, repo) = repo("migration-rollback");
        let legacy = dir.join("invalid-relation.json");
        fs::write(
            &legacy,
            r#"{"tasks":[{"id":"t1","projectId":"p1","title":"先插入"}],"worktrees":[{"id":"w1","taskId":"missing","path":"/tmp/w1"}]}"#,
        )
        .unwrap();
        assert!(repo.migrate_legacy_json(&legacy).is_err());
        assert!(repo.snapshot().unwrap().tasks.is_empty());
    }
    #[cfg(unix)]
    #[test]
    fn migration_rejects_a_symlink_before_reading_it() {
        use std::os::unix::fs::symlink;

        let (dir, repo) = repo("migration-link");
        let target = dir.join("target.json");
        let link = dir.join("link.json");
        fs::write(&target, r#"{"tasks":[]}"#).unwrap();
        symlink(&target, &link).unwrap();
        let error = repo.migrate_legacy_json(&link).unwrap_err().to_string();
        assert!(error.contains("不能是链接"), "{error}");
        assert!(!fs::metadata(&target).unwrap().permissions().readonly());
    }
    #[test]
    fn explicit_export_is_json_and_does_not_overwrite() {
        let (dir, repo) = repo("export");
        repo.create_task(&task("t1")).unwrap();
        let output = dir.join("export.json");
        repo.export_json(&output).unwrap();
        assert!(serde_json::from_slice::<serde_json::Value>(&fs::read(&output).unwrap()).is_ok());
        assert!(repo.export_json(&output).is_err());
    }
    #[test]
    fn role_context_is_read_only_and_bounded_to_project_root() {
        let (dir, _repo) = repo("role-context");
        fs::write(dir.join("SOUL.md"), "review only").unwrap();
        fs::write(dir.join("MEMORY.md"), "project memory").unwrap();
        let context = SqliteBoardRepository::read_role_context(&dir).unwrap();
        assert_eq!(context.soul.as_deref(), Some("review only"));
        assert_eq!(context.memory.as_deref(), Some("project memory"));
    }
    #[test]
    fn role_context_read_is_limited_before_allocating_unbounded_content() {
        let (dir, _repo) = repo("role-limit");
        fs::write(dir.join("SOUL.md"), vec![b'a'; MAX_ROLE_CONTEXT_BYTES + 1]).unwrap();
        assert!(matches!(
            SqliteBoardRepository::read_role_context(&dir),
            Err(RepositoryError::Limit(_))
        ));
    }
}
