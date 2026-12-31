//! Board task, worktree attachment, lease, attempt and review RPC handlers.

use super::*;
use agentterm_core::repository::{TaskAssignee, TaskPriority};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskCreateParams {
    task: BoardTask,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskImportParams {
    task: BoardTask,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskAssignmentParams {
    task_id: String,
    project_id: String,
    priority: TaskPriority,
    assignee: Option<TaskAssignee>,
    prerequisite_ids: Option<Vec<String>>,
    expected_revision: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorktreeAttachParams {
    worktree: WorktreeRecord,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LeaseParams {
    worktree_id: String,
    lease_id: String,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AttemptStartParams {
    attempt: AttemptRecord,
    lease_id: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SteerParams {
    input: SteerInput,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SteerInput {
    task_id: String,
    worktree_id: String,
    attempt_id: String,
    lease_id: String,
    instruction: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommentAddParams {
    comment: ReviewComment,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewerDecisionParams {
    input: ReviewerDecisionInput,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewerDecisionInput {
    task_id: String,
    passed: bool,
    summary: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HumanFinalizeParams {
    task_id: String,
    reviewed_run_id: Option<String>,
    reviewed_commit_sha: Option<String>,
    #[serde(default)]
    reviewed_deliveries: Vec<ReviewedDeliveryParams>,
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewedDeliveryParams {
    run_id: String,
    commit_sha: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AppendEventParams {
    event: TaskEvent,
    #[serde(default)]
    expected_revision: Option<u64>,
}

pub(super) fn create_task(
    params: &serde_json::Value,
    board: &BoardService,
    daemon_id: &str,
) -> Result<BoardSnapshot, RpcError> {
    let params: TaskCreateParams = parse_params(params)?;
    let mut task = params.task;
    if task.project_id.trim().is_empty()
        || Path::new(&task.project_id)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("任务所属项目路径不能为空或包含 .."));
    }
    if task.max_review_rounds == 0 {
        return Err(invalid_params("maxReviewRounds 必须至少为 1"));
    }
    let now = now_millis();
    task.status = BoardStatus::Todo;
    task.human_approved = false;
    task.review_round = 0;
    task.active_attempt_id = None;
    task.writer_lease_id = None;
    task.created_at = now;
    task.updated_at = now;
    let task_id = task.id.clone();
    board.mutate(params.expected_revision, move |repository| {
        repository.create_task(&task)
    })?;
    let snapshot = board.snapshot()?;
    if let Some(task) = snapshot
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .cloned()
    {
        let dispatch_board = board.clone();
        let daemon_id = daemon_id.to_owned();
        let failure_id = task.id.clone();
        if let Err(error) = thread::Builder::new()
            .name(format!("agentterm-dispatch-{}", task_id))
            .spawn(move || auto_dispatch_todo(&dispatch_board, &task, &daemon_id))
        {
            let message = format!("无法启动异步派发线程：{error}");
            if let Err(error) = record_dispatch_failure(board, failure_id, message) {
                eprintln!("AgentTerm dispatch failure event lost: {}", error.code);
            }
        }
    }
    Ok(snapshot)
}

pub(super) fn import_task(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: TaskImportParams = parse_params(params)?;
    let mut task = params.task;
    if task.project_id.trim().is_empty()
        || Path::new(&task.project_id)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("任务所属项目路径不能为空或包含 .."));
    }
    if task
        .source_system
        .as_deref()
        .unwrap_or("")
        .trim()
        .is_empty()
        || task
            .source_task_id
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
    {
        return Err(invalid_params(
            "外部任务导入必须提供 sourceSystem 和 sourceTaskId",
        ));
    }
    if task.max_review_rounds == 0 {
        return Err(invalid_params("maxReviewRounds 必须至少为 1"));
    }
    task.status = BoardStatus::Todo;
    task.human_approved = false;
    task.review_round = 0;
    task.active_attempt_id = None;
    task.writer_lease_id = None;
    task.created_at = now_millis();
    task.updated_at = task.created_at;
    let task_id = board.mutate(params.expected_revision, move |repository| {
        repository.create_task_if_absent(&task)
    })?;
    let snapshot = board.snapshot()?;
    if !snapshot.tasks.iter().any(|item| item.id == task_id) {
        return Err(protocol::error("INTERNAL", "导入任务写入后无法回读", true));
    }
    Ok(snapshot)
}

pub(super) fn update_task_assignment(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: TaskAssignmentParams = parse_params(params)?;
    board.mutate(Some(params.expected_revision), move |repository| {
        repository.update_task_assignment(
            &params.task_id,
            &params.project_id,
            params.priority,
            params.assignee.as_ref(),
            params.prerequisite_ids.as_deref(),
        )
    })?;
    board.snapshot()
}

pub(super) fn auto_dispatch_todo(board: &BoardService, task: &BoardTask, daemon_id: &str) {
    let Ok(project_root) = canonical_project_root(&task.project_id) else {
        return;
    };
    let in_git_worktree = Command::new("git")
        .arg("-C")
        .arg(&project_root)
        .args([
            "-c",
            "core.longpaths=true",
            "rev-parse",
            "--is-inside-work-tree",
        ])
        .output()
        .is_ok_and(|output| output.status.success());
    if !in_git_worktree {
        return;
    }
    let dispatch = WorkflowDispatch {
        run_id: String::new(),
        issue_id: task.id.clone(),
        task_id: task.id.clone(),
        worktree_id: String::new(),
        daemon_instance_id: daemon_id.to_owned(),
        budgets: Default::default(),
        initial_instruction: None,
        verification_argv: Vec::new(),
        coder_cli: None,
        reviewer_cli: None,
        child_pid: None,
        child_start_ts: None,
        now: now_millis(),
    };
    let result = ensure_dispatch_worktree(dispatch, board)
        .and_then(|dispatch| board.dispatch_workflow(dispatch));
    if let Err(error) = result
        && let Err(error) = record_dispatch_failure(board, task.id.clone(), error.message)
    {
        eprintln!("AgentTerm dispatch failure event lost: {}", error.code);
    }
}

pub(super) fn record_dispatch_failure(
    board: &BoardService,
    task_id: String,
    payload: String,
) -> Result<i64, RpcError> {
    let event = TaskEvent {
        id: None,
        task_id,
        worktree_id: None,
        attempt_id: None,
        kind: "WorkflowDispatchFailed".into(),
        payload,
        created_at: now_millis(),
    };
    board.mutate(None, move |repository| repository.append_event(&event))
}

pub(super) fn attach_worktree(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: WorktreeAttachParams = parse_params(params)?;
    let mut worktree = params.worktree;
    let task = board
        .snapshot()?
        .tasks
        .into_iter()
        .find(|task| task.id == worktree.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    let project_root = canonical_project_root(&task.project_id)?;
    let worktree_path = canonical_worktree_path(&worktree.path)?;
    let relative = worktree_path
        .strip_prefix(&project_root)
        .map_err(|_| invalid_params("Worktree 路径超出任务所属项目"))?;
    if !path_has_no_links(&project_root, relative)? {
        return Err(invalid_params(
            "Worktree 路径不能包含符号链接或 Windows reparse point",
        ));
    }
    worktree.path = worktree_path.to_string_lossy().into_owned();
    worktree.writer_lease_id = None;
    worktree.archived = false;
    board.mutate(params.expected_revision, move |repository| {
        repository.attach_worktree(&worktree)
    })?;
    board.snapshot()
}

pub(super) fn acquire_lease(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: LeaseParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.acquire_writer_lease(&params.worktree_id, &params.lease_id)
    })?;
    board.snapshot()
}

pub(super) fn release_lease(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: LeaseParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.release_writer_lease(&params.worktree_id, &params.lease_id)
    })?;
    board.snapshot()
}

pub(super) fn start_attempt(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: AttemptStartParams = parse_params(params)?;
    let mut attempt = params.attempt;
    attempt.started_at = now_millis();
    attempt.ended_at = None;
    board.mutate(params.expected_revision, move |repository| {
        repository.start_attempt(&attempt, params.lease_id.as_deref())
    })?;
    board.snapshot()
}

pub(super) fn steer(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: SteerParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.steer(
            &params.input.task_id,
            &params.input.worktree_id,
            &params.input.attempt_id,
            &params.input.lease_id,
            &params.input.instruction,
            now_millis(),
        )
    })?;
    board.snapshot()
}

pub(super) fn add_comment(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: CommentAddParams = parse_params(params)?;
    let mut comment = params.comment;
    comment.created_at = now_millis();
    board.mutate(params.expected_revision, move |repository| {
        repository.add_review_comment(&comment)
    })?;
    board.snapshot()
}

pub(super) fn reviewer_decision(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: ReviewerDecisionParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.reviewer_decision(
            &params.input.task_id,
            params.input.passed,
            &params.input.summary,
            now_millis(),
        )
    })?;
    board.snapshot()
}

pub(super) fn human_finalize(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: HumanFinalizeParams = parse_params(params)?;
    let task_id = params.task_id.clone();
    board.execute(
        params.expected_revision,
        ChangeKind::Workflow,
        |_| Vec::new(),
        move |repository| {
            if let Some(deliveries) = repository.pending_parallel_delivery(&params.task_id)? {
                if params.reviewed_deliveries.len() != 2
                    || params.reviewed_run_id.is_some()
                    || params.reviewed_commit_sha.is_some()
                {
                    return Err(RepositoryError::StaleRevision);
                }
                let mut checked = Vec::with_capacity(2);
                for (delivery, reviewed) in deliveries.iter().zip(&params.reviewed_deliveries) {
                    if reviewed.run_id != delivery.run_id
                        || reviewed.commit_sha != delivery.commit_sha
                    {
                        return Err(RepositoryError::StaleRevision);
                    }
                    crate::workflow_runtime::verify_snapshot(
                        Path::new(&delivery.path),
                        &delivery.commit_sha,
                    )
                    .map_err(RepositoryError::Conflict)?;
                    checked.push((reviewed.run_id.as_str(), reviewed.commit_sha.as_str()));
                }
                return repository.human_finalize_parallel_checked(
                    &params.task_id,
                    now_millis(),
                    [checked[0], checked[1]],
                );
            }
            if !params.reviewed_deliveries.is_empty() {
                return Err(RepositoryError::StaleRevision);
            }
            let delivery = repository.pending_managed_delivery(&params.task_id)?;
            if let Some((run_id, path, commit_sha)) = delivery {
                if params.reviewed_run_id.as_deref() != Some(run_id.as_str())
                    || params.reviewed_commit_sha.as_deref() != Some(commit_sha.as_str())
                {
                    return Err(RepositoryError::StaleRevision);
                }
                crate::workflow_runtime::verify_snapshot(Path::new(&path), &commit_sha)
                    .map_err(RepositoryError::Conflict)?;
                repository.human_finalize_checked(
                    &params.task_id,
                    now_millis(),
                    Some((&run_id, &commit_sha)),
                )
            } else if params.reviewed_run_id.is_some() || params.reviewed_commit_sha.is_some() {
                Err(RepositoryError::StaleRevision)
            } else {
                repository.human_finalize_done(&params.task_id, now_millis())
            }
        },
    )?;
    board.reconcile_workflow_task_slot(&task_id)?;
    board.snapshot()
}

pub(super) fn append_event(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: AppendEventParams = parse_params(params)?;
    let mut event = params.event;
    event.created_at = now_millis();
    board.mutate(params.expected_revision, move |repository| {
        repository.append_event(&event)
    })?;
    board.snapshot()
}
