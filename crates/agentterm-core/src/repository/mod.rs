//! SQLite-backed board repository: the public contract (errors, records, trait and
//! the repository handle), shared transaction helpers and state codecs.
//!
//! Domain operations live in child modules: `store` (connection, schema, role
//! context), `board` (task/worktree/lease/attempt writes), `review` (events,
//! comments and review/human decisions), `snapshot` (read model and export),
//! `workflow` (workflow graph persistence and codecs) and `migration` (legacy
//! JSON import).

mod board;
mod dependencies;
mod migration;
mod review;
mod snapshot;
mod source;
mod store;
mod workflow;

#[cfg(test)]
mod tests;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: i64 = 6;

pub struct PendingDelivery {
    pub run_id: String,
    pub path: String,
    pub commit_sha: String,
}

pub(crate) use dependencies::{ensure_dependencies_done, ensure_not_required_by_active_tasks};
const MAX_TEXT_BYTES: usize = 8 * 1024;
const MAX_ROLE_CONTEXT_BYTES: usize = 64 * 1024;
const MAX_EVENTS_PER_TASK: i64 = 256;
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

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TaskPriority {
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

impl TaskPriority {
    fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "normal" => Some(Self::Normal),
            "high" => Some(Self::High),
            "urgent" => Some(Self::Urgent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AssigneeKind {
    Person,
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAssignee {
    pub kind: AssigneeKind,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BoardTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub source_system: Option<String>,
    #[serde(default)]
    pub source_task_id: Option<String>,
    #[serde(default)]
    pub source_description: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub priority: TaskPriority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<TaskAssignee>,
    pub status: BoardStatus,
    pub max_review_rounds: u32,
    pub review_round: u32,
    pub human_approved: bool,
    pub active_attempt_id: Option<String>,
    pub writer_lease_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeambitionPlanSource {
    pub board_task_id: String,
    pub project_id: String,
    pub source_organization_id: String,
    pub source_project_id: String,
    pub source_task_id: String,
    pub title: String,
    pub description: Option<String>,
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
pub struct WorkflowAdmissionView {
    pub managed_occupied: bool,
    pub parallel_occupied: bool,
    pub queue_pending: bool,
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
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub task_dependencies: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parallel_groups: Vec<ParallelWorkflowGroupView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_admission: Option<WorkflowAdmissionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParallelWorkflowGroupView {
    pub group_id: String,
    pub task_id: String,
    pub released: bool,
    pub runs: [crate::automation::WorkflowRun; 2],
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

fn validate_id(value: &str) -> Result<(), RepositoryError> {
    if value.is_empty() || value.len() > 256 || value.contains('\0') {
        Err(RepositoryError::Invalid("标识无效".into()))
    } else {
        Ok(())
    }
}

fn validate_text(value: &str) -> Result<(), RepositoryError> {
    if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.contains('\0') {
        Err(RepositoryError::Invalid("文本为空、过长或包含 NUL".into()))
    } else {
        Ok(())
    }
}

pub(crate) fn insert_event_tx(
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

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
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
