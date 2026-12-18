use agentterm_core::repository::{
    AttemptRecord, BoardRepository, BoardSnapshot, BoardTask, ReviewComment, SqliteBoardRepository,
    TaskEvent, WorktreeRecord,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

pub struct BoardState {
    repository: Mutex<Option<Arc<SqliteBoardRepository>>>,
    legacy_path: Mutex<Option<PathBuf>>,
}

impl Default for BoardState {
    fn default() -> Self {
        Self {
            repository: Mutex::new(None),
            legacy_path: Mutex::new(None),
        }
    }
}

impl BoardState {
    pub fn configure(&self, database_path: PathBuf, legacy_path: PathBuf) -> Result<(), String> {
        let repository = Arc::new(
            SqliteBoardRepository::open(&database_path).map_err(|error| error.to_string())?,
        );
        repository
            .migrate_legacy_json(&legacy_path)
            .map_err(|error| error.to_string())?;
        let mut slot = self
            .repository
            .lock()
            .map_err(|_| "SQLite repository 不可用".to_string())?;
        if slot.is_some() {
            return Err("SQLite repository 已配置，不能切换".into());
        }
        *slot = Some(repository);
        *self
            .legacy_path
            .lock()
            .map_err(|_| "迁移路径不可用".to_string())? = Some(legacy_path);
        Ok(())
    }

    fn repository(&self) -> Result<Arc<SqliteBoardRepository>, String> {
        self.repository
            .lock()
            .map_err(|_| "SQLite repository 不可用".to_string())?
            .clone()
            .ok_or_else(|| "SQLite 看板尚未初始化".to_string())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SteerInput {
    pub task_id: String,
    pub worktree_id: String,
    pub attempt_id: String,
    pub lease_id: String,
    pub instruction: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewerDecisionInput {
    pub task_id: String,
    pub passed: bool,
    pub summary: String,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[tauri::command(async)]
pub fn board_snapshot(state: tauri::State<'_, BoardState>) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .snapshot()
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn board_create_task(
    state: tauri::State<'_, BoardState>,
    mut task: BoardTask,
) -> Result<BoardSnapshot, String> {
    let timestamp = now_millis();
    if task.created_at == 0 {
        task.created_at = timestamp;
    }
    task.updated_at = timestamp;
    state
        .repository()?
        .create_task(&task)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_attach_worktree(
    state: tauri::State<'_, BoardState>,
    worktree: WorktreeRecord,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .attach_worktree(&worktree)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_acquire_writer_lease(
    state: tauri::State<'_, BoardState>,
    worktree_id: String,
    lease_id: String,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .acquire_writer_lease(&worktree_id, &lease_id)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_release_writer_lease(
    state: tauri::State<'_, BoardState>,
    worktree_id: String,
    lease_id: String,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .release_writer_lease(&worktree_id, &lease_id)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_start_attempt(
    state: tauri::State<'_, BoardState>,
    attempt: AttemptRecord,
    lease_id: Option<String>,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .start_attempt(&attempt, lease_id.as_deref())
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_steer(
    state: tauri::State<'_, BoardState>,
    input: SteerInput,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .steer(
            &input.task_id,
            &input.worktree_id,
            &input.attempt_id,
            &input.lease_id,
            &input.instruction,
            now_millis(),
        )
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_add_review_comment(
    state: tauri::State<'_, BoardState>,
    comment: ReviewComment,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .add_review_comment(&comment)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_reviewer_decision(
    state: tauri::State<'_, BoardState>,
    input: ReviewerDecisionInput,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .reviewer_decision(&input.task_id, input.passed, &input.summary, now_millis())
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_human_finalize(
    state: tauri::State<'_, BoardState>,
    task_id: String,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .human_finalize_done(&task_id, now_millis())
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_append_event(
    state: tauri::State<'_, BoardState>,
    event: TaskEvent,
) -> Result<BoardSnapshot, String> {
    state
        .repository()?
        .append_event(&event)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

#[tauri::command(async)]
pub fn board_export_json(
    state: tauri::State<'_, BoardState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let path = app
        .path()
        .local_data_dir()
        .map_err(|error| error.to_string())?
        .join(format!("agentterm-board-export-{}.json", now_millis()));
    state
        .repository()?
        .export_json(&path)
        .map_err(|error| error.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command(async)]
pub fn board_migrate_legacy(state: tauri::State<'_, BoardState>) -> Result<BoardSnapshot, String> {
    let repository = state.repository()?;
    let legacy_path = state
        .legacy_path
        .lock()
        .map_err(|_| "迁移路径不可用".to_string())?
        .clone()
        .ok_or_else(|| "旧 JSON 路径尚未配置".to_string())?;
    repository
        .migrate_legacy_json(&legacy_path)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}
