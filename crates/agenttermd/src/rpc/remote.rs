//! A remote device may consume one locally reviewed queue entry. It never
//! supplies dispatch arguments, approval decisions or a repository path.

use super::*;
use agentterm_core::protocol::RemoteTask;
use std::time::Instant;

pub(crate) struct Grant {
    digest: [u8; 32],
    expires: Instant,
    task: Option<RemoteTask>,
    consumed: bool,
}

impl Grant {
    pub(super) fn new(digest: [u8; 32]) -> Self {
        Self {
            digest,
            expires: Instant::now() + Duration::from_secs(900),
            task: None,
            consumed: false,
        }
    }

    pub(crate) fn valid(&self, digest: [u8; 32]) -> bool {
        self.digest == digest && Instant::now() < self.expires
    }
}

fn stale() -> RpcError {
    protocol::error("STALE_TASK", "本机队首、工作区或授权已变化", false)
}

fn run_state(board: &BoardService, run_id: String) -> Result<Option<WorkflowRunStatus>, RpcError> {
    board.execute(
        None,
        ChangeKind::None,
        |_| Vec::new(),
        move |repository| repository.remote_workflow_state(&run_id),
    )
}

fn candidate(
    board: &BoardService,
    digest: [u8; 32],
) -> Result<(RemoteTask, WorkflowDispatch, i64), RpcError> {
    let queue = board.workflow_queue()?;
    let entry = queue.into_iter().next().ok_or_else(stale)?;
    let sequence = entry.sequence;
    let mut dispatch = entry.dispatch;
    let snapshot = board.snapshot()?;
    let task = snapshot
        .tasks
        .iter()
        .find(|item| item.id == dispatch.task_id)
        .ok_or_else(stale)?;
    let tree = snapshot
        .worktrees
        .iter()
        .find(|item| {
            let matches_id = dispatch.worktree_id.is_empty() || item.id == dispatch.worktree_id;
            matches_id && item.task_id == task.id && !item.archived
        })
        .ok_or_else(|| invalid_params("请先为队首任务绑定独立 Worktree"))?;
    let root = canonical_project_root(&task.project_id)?;
    let path = canonical_worktree_path(&tree.path)?;
    let relative = path.strip_prefix(&root).map_err(|_| stale())?;
    if relative.as_os_str().is_empty() || !path_has_no_links(&root, relative)? {
        return Err(stale());
    }
    let sha = crate::workflow_runtime::remote_base(&path, &tree.branch).map_err(|_| stale())?;
    let binding = serde_json::to_vec(&(digest, sequence, task, tree, &dispatch, &sha))
        .map_err(|_| invalid_params("无法绑定队首任务"))?;
    dispatch.worktree_id = tree.id.clone();
    let task = RemoteTask {
        task_id: task.id.clone(),
        worktree_id: tree.id.clone(),
        base_sha: sha,
        run_id: format!("remote-{:x}", Sha256::digest(binding)),
        status: "QUEUED".into(),
    };
    dispatch.run_id = task.run_id.clone();
    Ok((task, dispatch, sequence))
}

fn pairing(state: &SharedState) -> Result<[u8; 32], RpcError> {
    let guard = state.lock().map_err(lock_error)?;
    guard
        .remote_pairing
        .as_ref()
        .filter(|grant| grant.task.is_none() && Instant::now() < grant.expires)
        .map(|grant| grant.digest)
        .ok_or_else(stale)
}

pub(super) fn preview(state: &SharedState, board: &BoardService) -> Result<RpcResult, RpcError> {
    let digest = pairing(state)?;
    let lock = board.dispatch_lock("workflow-queue");
    let _queue = lock.lock().map_err(|_| stale())?;
    let queue = board.workflow_queue()?;
    let head = queue.into_iter().next().ok_or_else(stale)?;
    if head.dispatch.worktree_id.is_empty() {
        ensure_dispatch_worktree(head.dispatch, board)?;
    }
    let (task, dispatch, _) = candidate(board, digest)?;
    Ok(RpcResult::RemotePreview {
        task,
        dispatch: Box::new(dispatch),
    })
}

pub(super) fn authorize(
    params: &serde_json::Value,
    state: &SharedState,
    board: &BoardService,
) -> Result<RpcResult, RpcError> {
    let expected: RemoteTask = parse_params(params)?;
    let digest = pairing(state)?;
    let lock = board.dispatch_lock("workflow-queue");
    let _queue = lock.lock().map_err(|_| stale())?;
    let (task, _, _) = candidate(board, digest)?;
    let mut guard = state.lock().map_err(lock_error)?;
    let grant = guard.remote_pairing.as_mut().ok_or_else(stale)?;
    if task != expected || grant.task.is_some() || !grant.valid(digest) {
        return Err(stale());
    }
    grant.task = Some(task.clone());
    Ok(RpcResult::RemoteTask(Some(task)))
}

pub(crate) fn handle(
    request: RpcRequest,
    state: &SharedState,
    board: &BoardService,
    daemon_id: &str,
    digest: [u8; 32],
) -> RpcResponse {
    match operate(&request, state, board, daemon_id, digest) {
        Ok(value) => protocol::ok_response(request.id, value),
        Err(error) => protocol::error_response(request.id, error),
    }
}

fn operate(
    request: &RpcRequest,
    state: &SharedState,
    board: &BoardService,
    daemon_id: &str,
    digest: [u8; 32],
) -> Result<RpcResult, RpcError> {
    if request.jsonrpc != "2.0" || request.id.is_empty() {
        return Err(invalid_params("远程请求无效"));
    }
    let lock = board.dispatch_lock("workflow-queue");
    let _queue = lock.lock().map_err(|_| stale())?;
    let (mut task, consumed) = {
        let guard = state.lock().map_err(lock_error)?;
        let grant = guard
            .remote_pairing
            .as_ref()
            .filter(|grant| grant.valid(digest))
            .ok_or_else(stale)?;
        (grant.task.clone().ok_or_else(stale)?, grant.consumed)
    };
    match request.method.as_str() {
        "remote/status" if request.params.is_null() || request.params == serde_json::json!({}) => {
            if consumed {
                let status = run_state(board, task.run_id.clone())?;
                task.status = status.map_or("UNKNOWN", |value| value.as_str()).into();
            } else if !candidate(board, digest).is_ok_and(|(current, _, _)| current == task) {
                task.status = "STALE".into();
            }
        }
        "remote/start" if !consumed => {
            if request.params != serde_json::json!({ "runId": task.run_id }) {
                return Err(invalid_params("启动必须绑定当前运行 ID"));
            }
            let (current, mut dispatch, sequence) =
                candidate(board, digest).map_err(|_| stale())?;
            if current != task {
                return Err(stale());
            }
            // Re-check consent at the point of admission. Never hold the
            // control mutex while launching a worker or waiting on SQLite.
            {
                let mut guard = state.lock().map_err(lock_error)?;
                let grant = guard
                    .remote_pairing
                    .as_mut()
                    .filter(|grant| grant.valid(digest) && !grant.consumed)
                    .ok_or_else(stale)?;
                grant.consumed = true;
            }
            dispatch.daemon_instance_id = daemon_id.to_owned();
            dispatch.now = now_millis();
            let result = board.promote_workflow(dispatch, sequence).map_err(|_| {
                protocol::error("RECONCILE", "请核实运行状态，禁止重放启动请求", false)
            })?;
            if !result.created || result.run.id != task.run_id {
                return Err(stale());
            }
            task.status = result.run.status.as_str().into();
        }
        _ => return Err(stale()),
    }
    Ok(RpcResult::RemoteTask(Some(task)))
}
