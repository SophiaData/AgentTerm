use agentterm_core::automation::{
    ApprovalActionRequest, ApprovalDecisionRequest, ApprovalDecisionResult, ApprovalRequestResult,
    BotCommPolicy, BotCommPolicyUpdate, BotCommsQuery, BotCommsSnapshot, InboxSnapshot,
    OrchestratorPlan, OrchestratorPlanRequest, ParallelWorkflowDispatch, ParallelWorkflowResult,
    QueuedWorkflow, RuntimeStatus, ThreadHandoff, ThreadHandoffList, ThreadHandoffQuery,
    ThreadHandoffRequest, WorkflowDispatch, WorkflowDispatchResult, WorkflowInterjectRequest,
    WorkflowInterjectResult, WorkflowTransitionResult,
};
use agentterm_core::protocol::MainTaskCapacity;
use agentterm_core::repository::{
    AttemptRecord, BoardSnapshot, BoardTask, ReviewComment, TaskAssignee, TaskEvent, TaskPriority,
    WorktreeRecord,
};
use agentterm_core::workflow::{
    WorkflowBinding, WorkflowGraph, WorkflowReadBinding, WorkflowSnapshot,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SteerInput {
    pub task_id: String,
    pub worktree_id: String,
    pub attempt_id: String,
    pub lease_id: String,
    pub instruction: String,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewerDecisionInput {
    pub task_id: String,
    pub passed: bool,
    pub summary: String,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewedDeliveryInput {
    pub run_id: String,
    pub commit_sha: String,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn board_call(method: &str, params: serde_json::Value) -> Result<BoardSnapshot, String> {
    let result = crate::daemon_client::rpc_with_start(method, params)?;
    if result.get("kind").and_then(serde_json::Value::as_str) != Some("Board") {
        return Err("daemon 看板响应格式无效".into());
    }
    serde_json::from_value(
        result
            .get("value")
            .cloned()
            .ok_or("daemon 看板响应缺少 value")?,
    )
    .map_err(|error| format!("daemon 看板响应解析失败：{error}"))
}

fn workflow_call(method: &str, params: serde_json::Value) -> Result<WorkflowSnapshot, String> {
    workflow_forward(method, params, crate::daemon_client::rpc_with_start)
}

fn automation_call<T: DeserializeOwned>(
    method: &str,
    params: serde_json::Value,
    kind: &str,
) -> Result<T, String> {
    let result = crate::daemon_client::rpc_with_start(method, params)?;
    if result.get("kind").and_then(serde_json::Value::as_str) != Some(kind) {
        return Err(format!("daemon {kind} 响应格式无效"));
    }
    serde_json::from_value(
        result
            .get("value")
            .cloned()
            .ok_or_else(|| format!("daemon {kind} 响应缺少 value"))?,
    )
    .map_err(|error| format!("daemon {kind} 响应解析失败：{error}"))
}

fn workflow_forward(
    method: &str,
    params: serde_json::Value,
    call: impl FnOnce(&str, serde_json::Value) -> Result<serde_json::Value, String>,
) -> Result<WorkflowSnapshot, String> {
    let result = call(method, params)?;
    if result.get("kind").and_then(serde_json::Value::as_str) != Some("Workflow") {
        return Err("daemon 工作流响应格式无效".into());
    }
    serde_json::from_value(
        result
            .get("value")
            .cloned()
            .ok_or("daemon 工作流响应缺少 value")?,
    )
    .map_err(|error| format!("daemon 工作流响应解析失败：{error}"))
}

fn ensure_workflow_project(
    projects: &crate::projects::ProjectStore,
    project_id: &str,
) -> Result<(), String> {
    crate::projects::registered_project_dir(projects, project_id).map(|_| ())
}

fn ensure_run_project(
    projects: &crate::projects::ProjectStore,
    run_id: &str,
) -> Result<(), String> {
    let automation = automation_call::<BotCommsSnapshot>(
        agentterm_core::protocol::BOT_COMMS_LIST,
        serde_json::to_value(BotCommsQuery {
            run_id: Some(run_id.to_owned()),
            limit: Some(1),
            ..BotCommsQuery::default()
        })
        .map_err(|error| error.to_string())?,
        "BotComms",
    )?;
    let run = automation
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .ok_or_else(|| "工作流运行不存在".to_string())?;
    let board = board_call(
        agentterm_core::protocol::BOARD_SNAPSHOT,
        serde_json::Value::Null,
    )?;
    let task = board
        .tasks
        .iter()
        .find(|task| task.id == run.task_id)
        .ok_or_else(|| "工作流运行对应的任务不存在".to_string())?;
    ensure_workflow_project(projects, &task.project_id)
}

#[tauri::command(async)]
pub fn board_snapshot() -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_SNAPSHOT,
        serde_json::Value::Null,
    )
}

#[tauri::command(async)]
pub fn main_task_capacity() -> Result<MainTaskCapacity, String> {
    automation_call(
        agentterm_core::protocol::MAIN_TASK_CAPACITY,
        serde_json::Value::Null,
        "MainTaskCapacity",
    )
}

#[tauri::command(async)]
pub fn set_main_task_capacity(
    expected_revision: u64,
    capacity: u8,
) -> Result<MainTaskCapacity, String> {
    automation_call(
        agentterm_core::protocol::MAIN_TASK_SET_CAPACITY,
        serde_json::json!({
            "expectedRevision": expected_revision,
            "capacity": capacity,
        }),
        "MainTaskCapacity",
    )
}

#[tauri::command(async)]
pub fn board_create_task(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task: BoardTask,
) -> Result<BoardSnapshot, String> {
    let task = prepare_new_task(&projects, task, now_millis())?;
    board_call(
        agentterm_core::protocol::BOARD_TASK_CREATE,
        serde_json::json!({ "task": task }),
    )
}

#[tauri::command(async)]
pub fn board_import_task(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task: BoardTask,
) -> Result<BoardSnapshot, String> {
    let task = prepare_new_task(&projects, task, now_millis())?;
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
        return Err("外部任务导入必须提供 sourceSystem 和 sourceTaskId".into());
    }
    if task
        .source_url
        .as_deref()
        .is_some_and(|url| !crate::external_links::is_safe_external_url(url))
    {
        return Err("来源链接必须为有效的 HTTP(S) 链接".into());
    }
    board_call(
        agentterm_core::protocol::BOARD_TASK_IMPORT,
        serde_json::json!({ "task": task }),
    )
}

#[tauri::command(async)]
pub fn handoff_workbench_task(
    state: tauri::State<'_, crate::task_commands::TaskLedgerState>,
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<(), String> {
    let runtime = state.runtime.lock_active();
    if runtime.contains_key(&task_id) {
        return Err("任务正在执行，不能交接受管工作流".into());
    }
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot.active.as_ref().ok_or("没有当前任务")?;
    let document = store.snapshot()?;
    let pending_external_receipt = document
        .external_receipts
        .iter()
        .any(|receipt| receipt.is_unresolved());
    if document.source.is_some() {
        return Err("来源看板任务已绑定当前计划，不能再次导入看板".into());
    }
    if !active.phase.is_reserved()
        || !document.events.is_empty()
        || pending_external_receipt
        || document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("仅可交接尚未派发、没有未决外部回执且身份一致的任务计划".into());
    }
    let source_id = format!("{task_id}:{generation}");
    let description = format!(
        "工作范围：{}\n负责人：{}\n交付目录：{}",
        document.plan.scope, document.plan.owner, document.plan.output_dir
    );
    let task = prepare_new_task(
        &projects,
        BoardTask {
            id: task_id.clone(),
            project_id: document.plan.project_id,
            title: document.plan.goal,
            source_system: Some("agentterm-workbench".into()),
            source_task_id: Some(source_id.clone()),
            source_description: Some(description.clone()),
            source_url: None,
            priority: Default::default(),
            assignee: None,
            status: agentterm_core::repository::BoardStatus::Todo,
            max_review_rounds: 3,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 0,
            updated_at: 0,
        },
        now_millis(),
    )?;
    let board = board_call(
        agentterm_core::protocol::BOARD_TASK_IMPORT,
        serde_json::json!({ "task": task }),
    )?;
    if !board.tasks.iter().any(|saved| {
        saved.id == task_id
            && saved.project_id == active.project_id
            && saved.source_system.as_deref() == Some("agentterm-workbench")
            && saved.source_task_id.as_deref() == Some(source_id.as_str())
            && saved.source_description.as_deref() == Some(description.as_str())
            && saved.title == task.title
            && saved.status == agentterm_core::repository::BoardStatus::Todo
    }) {
        return Err("看板任务回读不一致，保留原任务占用".into());
    }
    state.cancel_reservation_holding_runtime(runtime, &task_id, generation, expected_revision)?;
    Ok(())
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
pub fn board_update_task_assignment(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task_id: String,
    project_id: String,
    priority: TaskPriority,
    assignee: Option<TaskAssignee>,
    prerequisite_ids: Option<Vec<String>>,
    expected_revision: u64,
) -> Result<BoardSnapshot, String> {
    ensure_workflow_project(&projects, &project_id)?;
    board_call(
        agentterm_core::protocol::BOARD_TASK_ASSIGNMENT,
        serde_json::json!({
            "taskId": task_id, "projectId": project_id, "priority": priority,
            "assignee": assignee, "prerequisiteIds": prerequisite_ids, "expectedRevision": expected_revision,
        }),
    )
}

#[tauri::command(async)]
pub fn board_attach_worktree(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    worktree: WorktreeRecord,
) -> Result<BoardSnapshot, String> {
    let snapshot = board_snapshot()?;
    let worktree = prepare_worktree_attachment(&projects, &snapshot.tasks, worktree)?;
    board_call(
        agentterm_core::protocol::BOARD_WORKTREE_ATTACH,
        serde_json::json!({ "worktree": worktree }),
    )
}

fn prepare_worktree_attachment(
    projects: &crate::projects::ProjectStore,
    tasks: &[BoardTask],
    worktree: WorktreeRecord,
) -> Result<WorktreeRecord, String> {
    let task = tasks
        .iter()
        .find(|task| task.id == worktree.task_id)
        .ok_or_else(|| "任务不存在".to_string())?;
    let project_root = crate::projects::registered_project_dir(projects, &task.project_id)?;
    let safe_path = resolve_worktree_path(&project_root, &worktree.path)?;
    let mut worktree = worktree;
    worktree.path = safe_path.to_string_lossy().into_owned();
    Ok(worktree)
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
    worktree_id: String,
    lease_id: String,
) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_LEASE_ACQUIRE,
        serde_json::json!({ "worktreeId": worktree_id, "leaseId": lease_id }),
    )
}

#[tauri::command(async)]
pub fn board_release_writer_lease(
    worktree_id: String,
    lease_id: String,
) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_LEASE_RELEASE,
        serde_json::json!({ "worktreeId": worktree_id, "leaseId": lease_id }),
    )
}

#[tauri::command(async)]
pub fn board_start_attempt(
    attempt: AttemptRecord,
    lease_id: Option<String>,
) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_ATTEMPT_START,
        serde_json::json!({ "attempt": attempt, "leaseId": lease_id }),
    )
}

#[tauri::command(async)]
pub fn board_steer(input: SteerInput) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_STEER,
        serde_json::json!({ "input": input }),
    )
}

#[tauri::command(async)]
pub fn board_add_review_comment(comment: ReviewComment) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_COMMENT_ADD,
        serde_json::json!({ "comment": comment }),
    )
}

#[tauri::command(async)]
pub fn board_reviewer_decision(input: ReviewerDecisionInput) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_REVIEWER_DECISION,
        serde_json::json!({ "input": input }),
    )
}

#[tauri::command(async)]
pub fn board_human_finalize(
    task_id: String,
    reviewed_run_id: Option<String>,
    reviewed_commit_sha: Option<String>,
    reviewed_deliveries: Option<Vec<ReviewedDeliveryInput>>,
) -> Result<BoardSnapshot, String> {
    let mut params = serde_json::json!({
        "taskId": task_id,
        "reviewedRunId": reviewed_run_id,
        "reviewedCommitSha": reviewed_commit_sha,
    });
    if let Some(deliveries) = reviewed_deliveries {
        params["reviewedDeliveries"] = serde_json::json!(deliveries);
    }
    board_call(agentterm_core::protocol::BOARD_HUMAN_FINALIZE, params)
}

#[tauri::command(async)]
pub fn workflow_parallel_dispatch(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    dispatch: ParallelWorkflowDispatch,
) -> Result<ParallelWorkflowResult, String> {
    let snapshot = board_call(
        agentterm_core::protocol::BOARD_SNAPSHOT,
        serde_json::Value::Null,
    )?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| "并行工作流对应的任务不存在".to_string())?;
    ensure_workflow_project(&projects, &task.project_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_PARALLEL_DISPATCH,
        serde_json::json!({ "dispatch": dispatch }),
        "WorkflowParallelDispatch",
    )
}

#[tauri::command(async)]
pub fn workflow_parallel_abandon(
    task_id: String,
    group_id: String,
    expected_revision: u64,
) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::WORKFLOW_PARALLEL_ABANDON,
        serde_json::json!({
            "taskId": task_id,
            "groupId": group_id,
            "expectedRevision": expected_revision,
        }),
    )
}

#[tauri::command(async)]
pub fn board_append_event(event: TaskEvent) -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_APPEND_EVENT,
        serde_json::json!({ "event": event }),
    )
}

#[tauri::command(async)]
pub fn board_export_json() -> Result<String, String> {
    let result = crate::daemon_client::rpc_with_start(
        agentterm_core::protocol::BOARD_EXPORT_JSON,
        serde_json::Value::Null,
    )?;
    if result.get("kind").and_then(serde_json::Value::as_str) != Some("BoardExport") {
        return Err("daemon 看板导出响应格式无效".into());
    }
    result
        .get("value")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "daemon 看板导出响应缺少路径".to_string())
}

#[tauri::command(async)]
pub fn board_migrate_legacy() -> Result<BoardSnapshot, String> {
    board_call(
        agentterm_core::protocol::BOARD_MIGRATE_LEGACY,
        serde_json::json!({}),
    )
}

#[tauri::command(async)]
pub fn workflow_snapshot(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    binding: WorkflowReadBinding,
) -> Result<WorkflowSnapshot, String> {
    ensure_workflow_project(&projects, &binding.project_id)?;
    workflow_call(
        agentterm_core::protocol::WORKFLOW_SNAPSHOT,
        serde_json::json!({ "binding": binding }),
    )
}

#[tauri::command(async)]
pub fn workflow_upsert(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    binding: WorkflowBinding,
    graph: WorkflowGraph,
) -> Result<WorkflowSnapshot, String> {
    ensure_workflow_project(&projects, &binding.project_id)?;
    workflow_call(
        agentterm_core::protocol::WORKFLOW_UPSERT,
        serde_json::json!({ "binding": binding, "graph": graph }),
    )
}

#[tauri::command(async)]
pub fn workflow_advance(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    binding: WorkflowBinding,
    graph_id: String,
    edge_id: String,
) -> Result<WorkflowSnapshot, String> {
    ensure_workflow_project(&projects, &binding.project_id)?;
    workflow_call(
        agentterm_core::protocol::WORKFLOW_ADVANCE,
        serde_json::json!({
            "binding": binding,
            "graphId": graph_id,
            "edgeId": edge_id
        }),
    )
}

#[tauri::command(async)]
pub fn workflow_dispatch(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    dispatch: WorkflowDispatch,
) -> Result<WorkflowDispatchResult, String> {
    let snapshot = board_call(
        agentterm_core::protocol::BOARD_SNAPSHOT,
        serde_json::Value::Null,
    )?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| "工作流派发对应的任务不存在".to_string())?;
    ensure_workflow_project(&projects, &task.project_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_DISPATCH,
        serde_json::json!({ "dispatch": dispatch }),
        "WorkflowDispatch",
    )
}

#[tauri::command(async)]
pub fn workflow_queue() -> Result<Vec<QueuedWorkflow>, String> {
    automation_call(
        agentterm_core::protocol::WORKFLOW_QUEUE,
        serde_json::Value::Null,
        "WorkflowQueue",
    )
}

#[tauri::command(async)]
pub fn workflow_enqueue(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    dispatch: WorkflowDispatch,
) -> Result<Vec<QueuedWorkflow>, String> {
    let snapshot = board_snapshot()?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or("任务不存在")?;
    ensure_workflow_project(&projects, &task.project_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_ENQUEUE,
        serde_json::json!({"dispatch": dispatch}),
        "WorkflowQueue",
    )
}

#[tauri::command(async)]
pub fn workflow_promote(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    task_id: String,
    sequence: i64,
) -> Result<WorkflowDispatchResult, String> {
    let snapshot = board_snapshot()?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or("任务不存在")?;
    ensure_workflow_project(&projects, &task.project_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_PROMOTE,
        serde_json::json!({"taskId": task_id, "sequence": sequence}),
        "WorkflowDispatch",
    )
}

#[tauri::command(async)]
pub fn workflow_cancel_queued(
    task_id: String,
    sequence: i64,
) -> Result<Vec<QueuedWorkflow>, String> {
    automation_call(
        agentterm_core::protocol::WORKFLOW_CANCEL_QUEUED,
        serde_json::json!({"taskId": task_id, "sequence": sequence}),
        "WorkflowQueue",
    )
}

#[tauri::command(async)]
pub fn workflow_set_comm_policy(update: BotCommPolicyUpdate) -> Result<BotCommPolicy, String> {
    automation_call(
        agentterm_core::protocol::WORKFLOW_SET_COMM_POLICY,
        serde_json::json!({ "update": update }),
        "BotCommPolicy",
    )
}

#[tauri::command(async)]
pub fn bot_comms_list(query: BotCommsQuery) -> Result<BotCommsSnapshot, String> {
    automation_call(
        agentterm_core::protocol::BOT_COMMS_LIST,
        serde_json::to_value(query).map_err(|error| error.to_string())?,
        "BotComms",
    )
}

#[tauri::command(async)]
pub fn inbox_snapshot() -> Result<InboxSnapshot, String> {
    automation_call(
        agentterm_core::protocol::INBOX_SNAPSHOT,
        serde_json::Value::Null,
        "Inbox",
    )
}

#[tauri::command(async)]
pub fn workflow_request_approval(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    request: ApprovalActionRequest,
) -> Result<ApprovalRequestResult, String> {
    ensure_run_project(&projects, &request.run_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_REQUEST_APPROVAL,
        serde_json::to_value(request).map_err(|error| error.to_string())?,
        "ApprovalRequest",
    )
}

#[tauri::command(async)]
pub fn workflow_decide_approval(
    request: ApprovalDecisionRequest,
) -> Result<ApprovalDecisionResult, String> {
    automation_call(
        agentterm_core::protocol::WORKFLOW_DECIDE_APPROVAL,
        serde_json::to_value(request).map_err(|error| error.to_string())?,
        "ApprovalDecision",
    )
}

#[tauri::command(async)]
pub fn workflow_interject(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    request: WorkflowInterjectRequest,
) -> Result<WorkflowInterjectResult, String> {
    ensure_run_project(&projects, &request.run_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_INTERJECT,
        serde_json::to_value(request).map_err(|error| error.to_string())?,
        "WorkflowInterject",
    )
}

/// Operator retry for a run paused with `WORKER_TERMINATION_FAILED`: it
/// terminates the still-registered Worker for the current lease epoch and
/// releases the retained worktree lease. A stale epoch is rejected by the
/// daemon before any process is touched.
#[tauri::command(async)]
pub fn workflow_pause(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    run_id: String,
    lease_epoch: u64,
    reason: String,
) -> Result<WorkflowTransitionResult, String> {
    ensure_run_project(&projects, &run_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_PAUSE,
        serde_json::json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": reason
        }),
        "WorkflowPaused",
    )
}

#[tauri::command(async)]
pub fn workflow_resume(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    run_id: String,
) -> Result<WorkflowDispatchResult, String> {
    ensure_run_project(&projects, &run_id)?;
    automation_call(
        agentterm_core::protocol::WORKFLOW_RESUME,
        serde_json::json!({ "runId": run_id }),
        "WorkflowDispatch",
    )
}

#[tauri::command(async)]
pub fn runtime_status() -> Result<RuntimeStatus, String> {
    automation_call(
        agentterm_core::protocol::RUNTIME_STATUS,
        serde_json::Value::Null,
        "RuntimeStatus",
    )
}

#[tauri::command(async)]
pub fn runtime_clear_rate_limit(provider: String) -> Result<bool, String> {
    automation_call(
        agentterm_core::protocol::RUNTIME_CLEAR_RATE_LIMIT,
        serde_json::json!({ "provider": provider }),
        "RateLimitCleared",
    )
}

#[tauri::command(async)]
pub fn thread_handoff_create(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    request: ThreadHandoffRequest,
) -> Result<ThreadHandoff, String> {
    ensure_run_project(&projects, &request.run_id)?;
    automation_call(
        agentterm_core::protocol::THREAD_HANDOFF,
        serde_json::to_value(request).map_err(|error| error.to_string())?,
        "ThreadHandoff",
    )
}

/// Narrows the daemon query to locally registered projects *before* its SQL
/// LIMIT runs, so handoffs belonging to other/unregistered projects can never
/// crowd out rows this window is allowed to show. Run-scoped queries first
/// check that the run belongs to a registered project and surface any lookup
/// error instead of silently treating it as an empty list.
fn thread_handoff_list_scoped(
    mut query: ThreadHandoffQuery,
    registered_project_ids: Vec<String>,
    ensure_project: impl FnOnce(&str) -> Result<(), String>,
    call: impl FnOnce(serde_json::Value) -> Result<ThreadHandoffList, String>,
) -> Result<ThreadHandoffList, String> {
    let run_id = query
        .run_id
        .take()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    query.project_ids = Some(registered_project_ids);
    if let Some(run_id) = run_id {
        ensure_project(&run_id)?;
        query.run_id = Some(run_id);
    }
    call(serde_json::to_value(query).map_err(|error| error.to_string())?)
}

#[tauri::command(async)]
pub fn thread_handoff_list(
    projects: tauri::State<'_, crate::projects::ProjectStore>,
    query: ThreadHandoffQuery,
) -> Result<ThreadHandoffList, String> {
    let project_ids = projects
        .list()?
        .into_iter()
        .map(|project| project.id)
        .collect::<Vec<_>>();
    thread_handoff_list_scoped(
        query,
        project_ids,
        |run_id| ensure_run_project(&projects, run_id),
        |params| {
            automation_call(
                agentterm_core::protocol::THREAD_HANDOFF_LIST,
                params,
                "ThreadHandoffList",
            )
        },
    )
}

#[tauri::command(async)]
pub fn orchestrator_plan(request: OrchestratorPlanRequest) -> Result<OrchestratorPlan, String> {
    automation_call(
        agentterm_core::protocol::ORCHESTRATOR_PLAN,
        serde_json::to_value(request).map_err(|error| error.to_string())?,
        "OrchestratorPlan",
    )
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
            source_system: None,
            source_task_id: None,
            source_description: None,
            source_url: None,
            priority: Default::default(),
            assignee: None,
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

    #[test]
    fn worktree_attachment_rejects_a_path_from_another_registered_project() {
        let first = temp_dir("first-project").canonicalize().unwrap();
        let second = temp_dir("second-project").canonicalize().unwrap();
        let projects = crate::projects::ProjectStore::default();
        let project = projects.add(first.to_str().unwrap()).unwrap();
        projects.add(second.to_str().unwrap()).unwrap();
        let task = task(&project.id);

        let error = prepare_worktree_attachment(
            &projects,
            &[task],
            WorktreeRecord {
                id: "other-project".into(),
                task_id: "task-1".into(),
                path: second.to_string_lossy().into_owned(),
                branch: "other".into(),
                writer_lease_id: None,
                archived: false,
            },
        )
        .unwrap_err();
        assert!(error.contains("相对路径"), "{error}");
    }

    #[test]
    fn workflow_commands_require_a_registered_project() {
        let root = temp_dir("workflow-project").canonicalize().unwrap();
        let projects = crate::projects::ProjectStore::default();
        let project = projects.add(root.to_str().unwrap()).unwrap();
        ensure_workflow_project(&projects, &project.id).unwrap();
        let unregistered = temp_dir("unregistered-workflow");
        let error = ensure_workflow_project(&projects, unregistered.to_str().unwrap()).unwrap_err();
        assert!(error.contains("项目未登记"), "{error}");
    }

    #[test]
    fn workflow_forward_preserves_method_binding_and_revision() {
        let params = serde_json::json!({
            "binding": {
                "projectId": "project",
                "taskId": "task",
                "worktreeId": "worktree",
                "sessionId": "session",
                "expectedRevision": 7
            },
            "graphId": "graph",
            "edgeId": "edge"
        });
        let snapshot = workflow_forward(
            agentterm_core::protocol::WORKFLOW_ADVANCE,
            params.clone(),
            |method, forwarded| {
                assert_eq!(method, agentterm_core::protocol::WORKFLOW_ADVANCE);
                assert_eq!(forwarded, params);
                Ok(serde_json::json!({
                    "kind": "Workflow",
                    "value": { "revision": 8, "graphs": [] }
                }))
            },
        )
        .unwrap();
        assert_eq!(snapshot.revision, 8);
        assert!(snapshot.graphs.is_empty());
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

    #[test]
    fn handoff_list_pushes_project_scope_and_checks_run_projects_before_querying() {
        let mut ensured = Vec::new();
        let snapshot = thread_handoff_list_scoped(
            ThreadHandoffQuery {
                run_id: Some("  run-1  ".into()),
                limit: Some(10),
                project_ids: None,
            },
            vec!["project-1".into()],
            |run_id| {
                ensured.push(run_id.to_owned());
                Ok(())
            },
            |params| {
                assert_eq!(params["runId"], "run-1");
                assert_eq!(params["limit"], 10);
                assert_eq!(params["projectIds"], serde_json::json!(["project-1"]));
                Ok(ThreadHandoffList::default())
            },
        )
        .unwrap();
        assert_eq!(ensured, vec!["run-1".to_string()]);
        assert_eq!(snapshot, ThreadHandoffList::default());

        let mut queried = false;
        let error = thread_handoff_list_scoped(
            ThreadHandoffQuery {
                run_id: Some("run-missing".into()),
                limit: None,
                project_ids: None,
            },
            vec!["project-1".into()],
            |_| Err("项目未登记".into()),
            |_| {
                queried = true;
                Ok(ThreadHandoffList::default())
            },
        )
        .unwrap_err();
        assert!(error.contains("项目未登记"), "{error}");
        assert!(!queried);

        // Other lookup failures are surfaced, never treated as "not registered".
        let mut queried_after_error = false;
        let error = thread_handoff_list_scoped(
            ThreadHandoffQuery {
                run_id: Some("run-1".into()),
                limit: None,
                project_ids: None,
            },
            vec!["project-1".into()],
            |_| Err("daemon 看板响应解析失败：timeout".into()),
            |_| {
                queried_after_error = true;
                Ok(ThreadHandoffList::default())
            },
        )
        .unwrap_err();
        assert!(error.contains("解析失败"), "{error}");
        assert!(!queried_after_error);

        // A blank run id is unscoped: the registered project scope replaces
        // any caller-supplied scope and is pushed into the daemon query.
        let filtered = thread_handoff_list_scoped(
            ThreadHandoffQuery {
                run_id: Some("   ".into()),
                limit: None,
                project_ids: Some(vec!["spoofed-project".into()]),
            },
            vec!["project-1".into(), "project-2".into()],
            |_| panic!("unscoped query must not look up a run project"),
            |params| {
                assert!(params["runId"].is_null());
                assert_eq!(
                    params["projectIds"],
                    serde_json::json!(["project-1", "project-2"])
                );
                Ok(ThreadHandoffList::default())
            },
        )
        .unwrap();
        assert!(filtered.items.is_empty());

        // An empty registered set is still an explicit empty filter, never an
        // unfiltered query.
        thread_handoff_list_scoped(
            ThreadHandoffQuery::default(),
            Vec::new(),
            |_| panic!("unscoped query must not look up a run project"),
            |params| {
                assert_eq!(params["projectIds"], serde_json::json!([]));
                Ok(ThreadHandoffList::default())
            },
        )
        .unwrap();
    }
}
