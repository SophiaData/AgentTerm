use agentterm_core::repository::{
    AttemptRecord, BoardRepository, BoardSnapshot, BoardTask, ReviewComment, SqliteBoardRepository,
    TaskEvent, WorktreeRecord,
};
use serde::Deserialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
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
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task: BoardTask,
) -> Result<BoardSnapshot, String> {
    let task = prepare_new_task(&projects, task, now_millis())?;
    state
        .repository()?
        .create_task(&task)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

fn prepare_new_task(
    projects: &crate::projects::ProjectStore,
    mut task: BoardTask,
    now: u64,
) -> Result<BoardTask, String> {
    crate::projects::registered_project_dir(projects, &task.project_id)?;
    task.status = agentterm_core::repository::BoardStatus::Todo;
    task.human_approved = false;
    task.review_round = 0;
    if task.max_review_rounds == 0 {
        return Err("maxReviewRounds 必须至少为 1".into());
    }
    task.active_attempt_id = None;
    task.writer_lease_id = None;
    if task.created_at == 0 {
        task.created_at = now;
    }
    task.updated_at = now;
    Ok(task)
}

#[tauri::command(async)]
pub fn board_attach_worktree(
    state: tauri::State<'_, BoardState>,
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    worktree: WorktreeRecord,
) -> Result<BoardSnapshot, String> {
    let task = state
        .repository()?
        .snapshot()
        .map_err(|error| error.to_string())?
        .tasks
        .into_iter()
        .find(|task| task.id == worktree.task_id)
        .ok_or_else(|| "任务不存在".to_string())?;
    let project_root = crate::projects::registered_project_dir(&projects, &task.project_id)?;
    let safe_path = resolve_worktree_path(&project_root, &worktree.path)?;
    let mut worktree = worktree;
    worktree.path = safe_path.to_string_lossy().into_owned();
    state
        .repository()?
        .attach_worktree(&worktree)
        .map_err(|error| error.to_string())?;
    board_snapshot(state)
}

fn resolve_worktree_path(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let relative = Path::new(raw.trim());
    if relative.as_os_str().is_empty() || relative.is_absolute() {
        return Err("Worktree 路径必须是项目内相对路径".into());
    }
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err("Worktree 路径不能包含绝对路径或上跳 ..".into());
    }
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current)
            .map_err(|_| "Worktree 路径不存在或无法访问".to_string())?;
        if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
            return Err("Worktree 路径不能包含符号链接或 Windows reparse point".into());
        }
    }
    let canonical = current
        .canonicalize()
        .map_err(|_| "Worktree 路径不存在或无法访问".to_string())?;
    if !canonical.is_dir() {
        return Err("Worktree 路径必须是项目内目录".into());
    }
    if !canonical.starts_with(root) {
        return Err("Worktree 路径超出项目目录".into());
    }
    Ok(canonical)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &std::fs::Metadata) -> bool {
    false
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
        .join("AgentTerm")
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

#[cfg(test)]
mod tests {
    use super::*;
    use agentterm_core::repository::BoardStatus;

    fn temp_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "agentterm-task-board-{label}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn task(project_id: &str) -> BoardTask {
        BoardTask {
            id: "task-1".into(),
            project_id: project_id.into(),
            title: "任务".into(),
            status: BoardStatus::Done,
            max_review_rounds: 3,
            review_round: 2,
            human_approved: true,
            active_attempt_id: Some("attempt".into()),
            writer_lease_id: Some("lease".into()),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn new_task_input_cannot_select_terminal_or_approved_state() {
        let root = temp_dir("create");
        let projects = crate::projects::ProjectStore::default();
        let project = projects.add(root.to_str().unwrap()).unwrap();
        let prepared = prepare_new_task(&projects, task(&project.id), 1234).unwrap();

        assert_eq!(prepared.status, BoardStatus::Todo);
        assert_eq!(prepared.review_round, 0);
        assert!(!prepared.human_approved);
        assert_eq!(prepared.active_attempt_id, None);
        assert_eq!(prepared.writer_lease_id, None);
        assert_eq!(prepared.created_at, 1234);
        assert_eq!(prepared.updated_at, 1234);

        let mut invalid = task(&project.id);
        invalid.max_review_rounds = 0;
        assert!(prepare_new_task(&projects, invalid, 1234).is_err());
    }

    #[test]
    fn new_task_requires_a_registered_project() {
        let unregistered = temp_dir("unregistered-project");
        let projects = crate::projects::ProjectStore::default();
        let error =
            prepare_new_task(&projects, task(unregistered.to_str().unwrap()), 1234).unwrap_err();
        assert!(error.contains("项目未登记"), "{error}");
    }

    #[test]
    fn worktree_path_rejects_escape_and_accepts_project_relative_directory() {
        let root = temp_dir("worktree-path");
        let root = root.canonicalize().unwrap();
        let nested = root.join("worktrees").join("feature");
        fs::create_dir_all(&nested).unwrap();

        assert_eq!(
            resolve_worktree_path(&root, "worktrees/feature").unwrap(),
            nested
        );
        assert!(resolve_worktree_path(&root, root.join("worktrees").to_str().unwrap()).is_err());
        assert!(resolve_worktree_path(&root, "../outside").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn worktree_path_rejects_symlink_component() {
        use std::os::unix::fs::symlink;

        let root = temp_dir("worktree-link-root").canonicalize().unwrap();
        let outside = temp_dir("worktree-link-outside").canonicalize().unwrap();
        symlink(&outside, root.join("linked")).unwrap();

        let error = resolve_worktree_path(&root, "linked").unwrap_err();
        assert!(error.contains("符号链接"), "{error}");
    }
}
