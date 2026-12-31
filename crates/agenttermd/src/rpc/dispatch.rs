//! JSON-RPC router and its shared parameter/error helpers. Board, worktree and
//! control-plane handlers live in their own sibling modules.

use super::*;

use super::control::{
    clear_permission, connect_host, create_mobile_pairing, create_remote_pairing,
    drain_permission_responses, forget_host, register_host, register_session, respond_permission,
    revoke_mobile_pairing, revoke_remote_pairing, sync_permission, unregister_session,
};
use super::tasks::{
    acquire_lease, add_comment, append_event, attach_worktree, create_task, human_finalize,
    import_task, release_lease, reviewer_decision, start_attempt, steer, update_task_assignment,
};
use super::worktrees::ensure_dispatch_worktree;

pub fn new_state() -> SharedState {
    Arc::new(Mutex::new(ControlState::default()))
}

pub fn capabilities(daemon_id: String) -> Capabilities {
    capabilities_for(daemon_id, false)
}

pub fn capabilities_for(daemon_id: String, background_pty: bool) -> Capabilities {
    let mut features = vec![
        "session/snapshot".to_string(),
        "acp/permissionRespond".to_string(),
        "host/list".to_string(),
        "host/forget".to_string(),
        "mobile/pairing".to_string(),
        "mobile/status".to_string(),
        "transport/loopback".to_string(),
        protocol::BOARD_SNAPSHOT.to_string(),
        protocol::BOARD_TASK_CREATE.to_string(),
        protocol::BOARD_TASK_IMPORT.to_string(),
        protocol::BOARD_TASK_ASSIGNMENT.to_string(),
        protocol::BOARD_WORKTREE_ATTACH.to_string(),
        protocol::BOARD_LEASE_ACQUIRE.to_string(),
        protocol::BOARD_LEASE_RELEASE.to_string(),
        protocol::BOARD_ATTEMPT_START.to_string(),
        protocol::BOARD_STEER.to_string(),
        protocol::BOARD_COMMENT_ADD.to_string(),
        protocol::BOARD_REVIEWER_DECISION.to_string(),
        protocol::BOARD_HUMAN_FINALIZE.to_string(),
        protocol::BOARD_APPEND_EVENT.to_string(),
        protocol::BOARD_EXPORT_JSON.to_string(),
        protocol::BOARD_MIGRATE_LEGACY.to_string(),
        protocol::BOARD_CHANGED.to_string(),
        protocol::WORKFLOW_SNAPSHOT.to_string(),
        protocol::WORKFLOW_UPSERT.to_string(),
        protocol::WORKFLOW_ADVANCE.to_string(),
        protocol::WORKFLOW_CHANGED.to_string(),
        protocol::WORKFLOW_DISPATCH.to_string(),
        protocol::WORKFLOW_PARALLEL_DISPATCH.to_string(),
        protocol::WORKFLOW_PARALLEL_ABANDON.to_string(),
        protocol::WORKFLOW_QUEUE.to_string(),
        protocol::WORKFLOW_ENQUEUE.to_string(),
        protocol::WORKFLOW_PROMOTE.to_string(),
        protocol::WORKFLOW_CANCEL_QUEUED.to_string(),
        protocol::WORKFLOW_SET_COMM_POLICY.to_string(),
        protocol::WORKFLOW_REQUEST_APPROVAL.to_string(),
        protocol::WORKFLOW_DECIDE_APPROVAL.to_string(),
        protocol::WORKFLOW_INTERJECT.to_string(),
        protocol::INBOX_SNAPSHOT.to_string(),
        protocol::INBOX_CHANGED.to_string(),
        protocol::BOT_COMMS_LIST.to_string(),
        protocol::BOT_COMMS_APPENDED.to_string(),
        protocol::RUNTIME_STATUS.to_string(),
        protocol::RUNTIME_CHANGED.to_string(),
        protocol::RUNTIME_REPORT_RATE_LIMIT.to_string(),
        protocol::RUNTIME_CLEAR_RATE_LIMIT.to_string(),
        protocol::MAIN_TASK_CAPACITY.to_string(),
        protocol::MAIN_TASK_SET_CAPACITY.to_string(),
        protocol::FEATURE_MAIN_TASK_CAPACITY.to_string(),
        protocol::THREAD_HANDOFF.to_string(),
        protocol::THREAD_HANDOFF_LIST.to_string(),
        protocol::ORCHESTRATOR_PLAN.to_string(),
        protocol::FEATURE_BOT_COMMS_RUN_FILTERS.to_string(),
        protocol::FEATURE_BOT_COMMS_WORKTREE_SCOPE.to_string(),
        protocol::FEATURE_WORKFLOW_RETAINED_LEASES.to_string(),
    ];
    if background_pty {
        features.extend([
            protocol::FEATURE_BACKGROUND_PTY.to_string(),
            protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN.to_string(),
            protocol::BACKGROUND_PTY_START.to_string(),
            protocol::BACKGROUND_PTY_LIST.to_string(),
            protocol::BACKGROUND_PTY_SNAPSHOT.to_string(),
            protocol::BACKGROUND_PTY_ATTACH.to_string(),
            protocol::BACKGROUND_PTY_INPUT.to_string(),
            protocol::BACKGROUND_PTY_RESIZE.to_string(),
            protocol::BACKGROUND_PTY_STOP.to_string(),
            protocol::BACKGROUND_PTY_BLOCK_INPUT.to_string(),
            protocol::BACKGROUND_PTY_FORGET.to_string(),
            protocol::BACKGROUND_PTY_SUBSCRIBE.to_string(),
            protocol::BACKGROUND_PTY_UNSUBSCRIBE.to_string(),
        ]);
    }
    Capabilities {
        protocol_version: protocol::PROTOCOL_VERSION,
        daemon_id,
        schema_version: agentterm_core::repository::SCHEMA_VERSION as u32,
        features,
        max_rpc_bytes: agentterm_core::limits::MAX_RPC_BYTES,
        max_event_bytes: agentterm_core::limits::MAX_EVENT_BYTES,
        max_connections: MAX_CONNECTIONS,
    }
}

pub fn handle_with_board(
    request: RpcRequest,
    state: &SharedState,
    board: Option<&BoardService>,
    daemon_id: &str,
) -> RpcResponse {
    handle_with_board_inner(request, state, board, daemon_id, None)
}

pub(crate) fn handle_websocket_with_board(
    request: RpcRequest,
    state: &SharedState,
    board: Option<&BoardService>,
    daemon_id: &str,
    streams: &mut super::WebsocketPtyStreams,
) -> RpcResponse {
    handle_with_board_inner(request, state, board, daemon_id, Some(streams))
}

fn handle_with_board_inner(
    request: RpcRequest,
    state: &SharedState,
    board: Option<&BoardService>,
    daemon_id: &str,
    streams: Option<&mut super::WebsocketPtyStreams>,
) -> RpcResponse {
    if request.jsonrpc != "2.0" || request.id.is_empty() || request.method.is_empty() {
        return protocol::error_response(
            request.id,
            protocol::error("INVALID_REQUEST", "JSON-RPC 请求格式无效", false),
        );
    }
    let result = match request.method.as_str() {
        "hello" | "capabilities" => {
            let background_pty = state
                .lock()
                .map(|guard| guard.background_pty.is_some())
                .unwrap_or(false);
            Ok(RpcResult::Capabilities(capabilities_for(
                daemon_id.to_string(),
                background_pty,
            )))
        }
        "ping" => Ok(RpcResult::Empty),
        "session/list" | "session/snapshot" => state
            .lock()
            .map(|guard| RpcResult::Sessions(guard.sessions.clone()))
            .map_err(lock_error),
        "session/register" => register_session(&request.params, state),
        "session/unregister" => unregister_session(&request.params, state),
        "host/list" => state
            .lock()
            .map(|guard| RpcResult::Hosts(guard.hosts.clone()))
            .map_err(lock_error),
        "host/connect" => connect_host(&request.params, state),
        "host/taskStatus" => control::host_request(&request.params, state, Some("remote/status")),
        "host/taskStart" => control::host_request(&request.params, state, Some("remote/start")),
        "host/forget" => forget_host(&request.params, state),
        "mobile/pairingCreate" => create_mobile_pairing(state),
        "mobile/pairingRevoke" => revoke_mobile_pairing(state),
        "remote/pairingCreate" => create_remote_pairing(state),
        "remote/pairingRevoke" => revoke_remote_pairing(state),
        "remote/preview" => board_result(board, |service| remote::preview(state, service)),
        "remote/authorize" => board_result(board, |service| {
            remote::authorize(&request.params, state, service)
        }),
        "mobile/endpoint" => state
            .lock()
            .map(|guard| RpcResult::MobileEndpoint(guard.mobile_endpoint.clone()))
            .map_err(lock_error),
        "mobile/status" => state
            .lock()
            .map(|guard| {
                RpcResult::MobileStatus(agentterm_core::protocol::MobileStatus {
                    paired: guard
                        .mobile_pairing
                        .is_some_and(|(_, expires)| std::time::Instant::now() < expires),
                    pending_approvals: guard.approvals.len(),
                    revision: guard.revision,
                })
            })
            .map_err(lock_error),
        "acp/permissionRespond" => respond_permission(&request.params, state),
        "acp/permissionSync" => sync_permission(&request.params, state),
        "acp/permissionClear" => clear_permission(&request.params, state),
        "acp/permissionList" => state
            .lock()
            .map(|guard| RpcResult::Approvals(guard.approvals.values().cloned().collect()))
            .map_err(lock_error),
        "acp/drainPermissionResponses" => drain_permission_responses(&request.params, state),
        "daemon/stop" => state
            .lock()
            .map(|mut guard| {
                guard.stopping = true;
                RpcResult::Empty
            })
            .map_err(lock_error),
        "host/register" => register_host(&request.params, state),
        protocol::BOARD_SNAPSHOT => {
            board_result(board, |service| service.snapshot().map(RpcResult::Board))
        }
        protocol::BOARD_TASK_CREATE => board_result(board, |service| {
            create_task(&request.params, service, daemon_id).map(RpcResult::Board)
        }),
        protocol::BOARD_TASK_IMPORT => board_result(board, |service| {
            import_task(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_TASK_ASSIGNMENT => board_result(board, |service| {
            update_task_assignment(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_WORKTREE_ATTACH => board_result(board, |service| {
            attach_worktree(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_LEASE_ACQUIRE => board_result(board, |service| {
            acquire_lease(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_LEASE_RELEASE => board_result(board, |service| {
            release_lease(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_ATTEMPT_START => board_result(board, |service| {
            start_attempt(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_STEER => board_result(board, |service| {
            steer(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_COMMENT_ADD => board_result(board, |service| {
            add_comment(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_REVIEWER_DECISION => board_result(board, |service| {
            reviewer_decision(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_HUMAN_FINALIZE => board_result(board, |service| {
            human_finalize(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_APPEND_EVENT => board_result(board, |service| {
            append_event(&request.params, service).map(RpcResult::Board)
        }),
        protocol::BOARD_EXPORT_JSON => board_result(board, |service| {
            service.export_json().map(RpcResult::BoardExport)
        }),
        protocol::BOARD_MIGRATE_LEGACY => board_result(board, |service| {
            let params: ExpectedRevision = parse_params(&request.params)?;
            service
                .migrate_legacy(params.expected_revision)
                .map(RpcResult::Board)
        }),
        protocol::WORKFLOW_SNAPSHOT => board_result(board, |service| {
            let params: WorkflowSnapshotParams = parse_params(&request.params)?;
            service
                .workflow_snapshot(&params.binding)
                .map(RpcResult::Workflow)
        }),
        protocol::WORKFLOW_UPSERT => board_result(board, |service| {
            let params: WorkflowUpsertParams = parse_params(&request.params)?;
            service
                .workflow_upsert(
                    params.binding.expected_revision,
                    &params.binding,
                    &params.graph,
                )
                .map(RpcResult::Workflow)
        }),
        protocol::WORKFLOW_ADVANCE => board_result(board, |service| {
            let params: WorkflowAdvanceParams = parse_params(&request.params)?;
            service
                .workflow_advance(
                    params.binding.expected_revision,
                    &params.binding,
                    &params.graph_id,
                    &params.edge_id,
                )
                .map(RpcResult::Workflow)
        }),
        protocol::WORKFLOW_DISPATCH => board_result(board, |service| {
            let params: WorkflowDispatchParams = parse_params(&request.params)?;
            let mut dispatch = params.dispatch;
            dispatch.daemon_instance_id = daemon_id.to_string();
            if dispatch.now == 0 {
                dispatch.now = now_millis();
            }
            let dispatch = ensure_dispatch_worktree(dispatch, service)?;
            service
                .dispatch_workflow(dispatch)
                .map(RpcResult::WorkflowDispatch)
        }),
        protocol::WORKFLOW_PARALLEL_DISPATCH => board_result(board, |service| {
            let params: ParallelWorkflowDispatchParams = parse_params(&request.params)?;
            service
                .dispatch_parallel_workflow(params.dispatch, daemon_id.to_string(), now_millis())
                .map(RpcResult::WorkflowParallelDispatch)
        }),
        protocol::WORKFLOW_PARALLEL_ABANDON => board_result(board, |service| {
            let params: ParallelAbandonParams = parse_params(&request.params)?;
            let closure_task_id = params.task_id.clone();
            service.execute(
                Some(params.expected_revision),
                ChangeKind::Workflow,
                |_| Vec::new(),
                move |repository| {
                    repository.abandon_parallel_workflow(
                        &params.group_id,
                        &closure_task_id,
                        now_millis(),
                    )
                },
            )?;
            service.reconcile_workflow_task_slot(&params.task_id)?;
            service.snapshot().map(RpcResult::Board)
        }),
        protocol::WORKFLOW_QUEUE => board_result(board, |service| {
            service.workflow_queue().map(RpcResult::WorkflowQueue)
        }),
        protocol::WORKFLOW_ENQUEUE => board_result(board, |service| {
            let queue_lock = service.dispatch_lock("workflow-queue");
            let queue_guard = queue_lock
                .lock()
                .map_err(|_| protocol::error("INTERNAL", "工作流队列锁不可用", true))?;
            let params: WorkflowDispatchParams = parse_params(&request.params)?;
            let result = service
                .enqueue_workflow(params.dispatch)
                .map(RpcResult::WorkflowQueue);
            drop(queue_guard);
            result
        }),
        protocol::WORKFLOW_CANCEL_QUEUED => board_result(board, |service| {
            let queue_lock = service.dispatch_lock("workflow-queue");
            let queue_guard = queue_lock
                .lock()
                .map_err(|_| protocol::error("INTERNAL", "工作流队列锁不可用", true))?;
            let params: QueuedWorkflowParams = parse_params(&request.params)?;
            let result = service
                .cancel_queued_workflow(params.task_id, params.sequence)
                .map(RpcResult::WorkflowQueue);
            drop(queue_guard);
            result
        }),
        protocol::WORKFLOW_PROMOTE => board_result(board, |service| {
            let queue_lock = service.dispatch_lock("workflow-queue");
            let queue_guard = queue_lock
                .lock()
                .map_err(|_| protocol::error("INTERNAL", "工作流队列锁不可用", true))?;
            let params: QueuedWorkflowParams = parse_params(&request.params)?;
            let mut dispatch = service
                .workflow_queue()?
                .into_iter()
                .next()
                .filter(|entry| {
                    entry.dispatch.task_id == params.task_id && entry.sequence == params.sequence
                })
                .ok_or_else(|| protocol::error("CONFLICT", "工作流队首已变化", false))?
                .dispatch;
            dispatch.daemon_instance_id = daemon_id.to_string();
            dispatch.now = now_millis();
            let dispatch = ensure_dispatch_worktree(dispatch, service)?;
            let result = service
                .promote_workflow(dispatch, params.sequence)
                .map(RpcResult::WorkflowDispatch);
            drop(queue_guard);
            result
        }),
        protocol::WORKFLOW_SET_COMM_POLICY => board_result(board, |service| {
            let params: BotCommPolicyParams = parse_params(&request.params)?;
            let mut update = params.update;
            update.now = now_millis();
            service
                .set_bot_comm_policy(update)
                .map(RpcResult::BotCommPolicy)
        }),
        protocol::WORKFLOW_REQUEST_APPROVAL => board_result(board, |service| {
            let request: ApprovalActionRequest = parse_params(&request.params)?;
            service
                .request_action_approval(request)
                .map(RpcResult::ApprovalRequest)
        }),
        protocol::WORKFLOW_DECIDE_APPROVAL => board_result(board, |service| {
            let request: ApprovalDecisionRequest = parse_params(&request.params)?;
            service
                .decide_action_approval(request)
                .map(RpcResult::ApprovalDecision)
        }),
        protocol::WORKFLOW_INTERJECT => board_result(board, |service| {
            let request: WorkflowInterjectRequest = parse_params(&request.params)?;
            service
                .interject_workflow(request)
                .map(RpcResult::WorkflowInterject)
        }),
        protocol::WORKFLOW_PAUSE => board_result(board, |service| {
            let params: WorkflowPauseParams = parse_params(&request.params)?;
            service
                .pause_workflow_rpc(params.run_id, params.lease_epoch, params.reason)
                .map(RpcResult::WorkflowPaused)
        }),
        protocol::WORKFLOW_RESUME => board_result(board, |service| {
            let params: WorkflowResumeParams = parse_params(&request.params)?;
            service
                .resume_workflow(params.run_id)
                .map(RpcResult::WorkflowDispatch)
        }),
        protocol::INBOX_SNAPSHOT => board_result(board, |service| {
            service.inbox_snapshot().map(RpcResult::Inbox)
        }),
        protocol::BOT_COMMS_LIST => board_result(board, |service| {
            let query: BotCommsQuery = parse_params(&request.params)?;
            service.list_bot_comms(query).map(RpcResult::BotComms)
        }),
        protocol::RUNTIME_STATUS => board_result(board, |service| {
            service.runtime_status().map(RpcResult::RuntimeStatus)
        }),
        protocol::RUNTIME_REPORT_RATE_LIMIT => board_result(board, |service| {
            let report: ProviderRateLimitReport = parse_params(&request.params)?;
            service
                .report_provider_rate_limit(report)
                .map(RpcResult::ProviderRateLimit)
        }),
        protocol::RUNTIME_CLEAR_RATE_LIMIT => board_result(board, |service| {
            let params: ProviderNameParams = parse_params(&request.params)?;
            service
                .clear_provider_rate_limit(params.provider)
                .map(RpcResult::RateLimitCleared)
        }),
        protocol::MAIN_TASK_CAPACITY => board_result(board, |service| {
            service
                .main_task_capacity_snapshot()
                .map(RpcResult::MainTaskCapacity)
        }),
        protocol::MAIN_TASK_SET_CAPACITY => board_result(board, |service| {
            let params: MainTaskCapacityParams = parse_params(&request.params)?;
            service
                .set_main_task_capacity(params.expected_revision, params.capacity)
                .map(RpcResult::MainTaskCapacity)
        }),
        protocol::THREAD_HANDOFF => board_result(board, |service| {
            let request: ThreadHandoffRequest = parse_params(&request.params)?;
            service
                .create_thread_handoff(request)
                .map(RpcResult::ThreadHandoff)
        }),
        protocol::THREAD_HANDOFF_LIST => board_result(board, |service| {
            let query: ThreadHandoffQuery = parse_params(&request.params)?;
            service
                .list_thread_handoffs(query)
                .map(RpcResult::ThreadHandoffList)
        }),
        protocol::ORCHESTRATOR_PLAN => board_result(board, |service| {
            let request: OrchestratorPlanRequest = parse_params(&request.params)?;
            service
                .orchestrator_plan(request)
                .map(RpcResult::OrchestratorPlan)
        }),
        method if method.starts_with("pty/") => {
            super::background_pty::handle(method, &request.params, state, streams)
        }
        _ => Err(protocol::error(
            "METHOD_NOT_FOUND",
            "控制面不支持该方法",
            false,
        )),
    };
    match result {
        Ok(value) => protocol::ok_response(request.id, value),
        Err(error) => protocol::error_response(request.id, error),
    }
}

pub(super) fn lock_error(
    _: std::sync::PoisonError<std::sync::MutexGuard<'_, ControlState>>,
) -> RpcError {
    protocol::error("INTERNAL", "控制面状态不可用", true)
}

fn board_result(
    board: Option<&BoardService>,
    operation: impl FnOnce(&BoardService) -> Result<RpcResult, RpcError>,
) -> Result<RpcResult, RpcError> {
    let board =
        board.ok_or_else(|| protocol::error("BOARD_UNAVAILABLE", "看板服务尚未启动", true))?;
    operation(board)
}

pub(super) fn repository_error(error: RepositoryError) -> RpcError {
    match error {
        RepositoryError::LeaseConflict => {
            protocol::error("CONFLICT", "Worktree 已被其他写者租约占用", false)
        }
        RepositoryError::StaleLease => protocol::error(
            protocol::ERR_STALE_LEASE,
            "Worktree 租约 epoch 已过期",
            false,
        ),
        RepositoryError::Conflict(message) => protocol::error("CONFLICT", message, false),
        RepositoryError::StaleRevision => protocol::error(
            "STALE_REVISION",
            "控制面 revision 已变化，请重新读取",
            false,
        ),
        RepositoryError::HumanApprovalRequired => {
            protocol::error("HUMAN_APPROVAL_REQUIRED", "该推进边需要人工终审放行", false)
        }
        RepositoryError::ReadOnlyRole => protocol::error(
            "READ_ONLY_ROLE",
            "Planner/Reviewer 角色只能读取 Diff 和写入结构化批注",
            false,
        ),
        RepositoryError::Invalid(message) => protocol::error("INVALID_PARAMS", message, false),
        RepositoryError::NotFound(message) => protocol::error("NOT_FOUND", message, false),
        RepositoryError::Limit(message) => {
            protocol::error(protocol::ERR_LIMIT_EXCEEDED, message, false)
        }
        RepositoryError::Io(error) => protocol::error("INTERNAL", error.to_string(), true),
        RepositoryError::Sqlite(error) => protocol::error("INTERNAL", error.to_string(), true),
        RepositoryError::Json(error) => protocol::error("INTERNAL", error.to_string(), false),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProviderNameParams {
    provider: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MainTaskCapacityParams {
    expected_revision: u64,
    capacity: u8,
}

pub(super) fn parse_params<T: for<'de> Deserialize<'de>>(
    params: &serde_json::Value,
) -> Result<T, RpcError> {
    serde_json::from_value(params.clone())
        .map_err(|_| protocol::error("INVALID_PARAMS", "方法参数无效", false))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExpectedRevision {
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowSnapshotParams {
    binding: WorkflowReadBinding,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowUpsertParams {
    binding: WorkflowBinding,
    graph: WorkflowGraph,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowAdvanceParams {
    binding: WorkflowBinding,
    graph_id: String,
    edge_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowDispatchParams {
    dispatch: WorkflowDispatch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ParallelWorkflowDispatchParams {
    dispatch: agentterm_core::automation::ParallelWorkflowDispatch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ParallelAbandonParams {
    group_id: String,
    task_id: String,
    expected_revision: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QueuedWorkflowParams {
    task_id: String,
    sequence: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowPauseParams {
    run_id: String,
    lease_epoch: u64,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkflowResumeParams {
    run_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BotCommPolicyParams {
    update: BotCommPolicyUpdate,
}

pub(super) fn workflow_read_binding(binding: &WorkflowBinding) -> WorkflowReadBinding {
    WorkflowReadBinding {
        project_id: binding.project_id.clone(),
        task_id: binding.task_id.clone(),
        worktree_id: binding.worktree_id.clone(),
        session_id: binding.session_id.clone(),
    }
}

pub(super) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn invalid_params(message: &str) -> RpcError {
    protocol::error("INVALID_PARAMS", message, false)
}
