use std::collections::HashMap;
use std::fs;
use std::ops::Deref;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use agentterm_core::automation::{
    ApprovalActionRequest, ApprovalDecisionRequest, ApprovalDecisionResult, ApprovalRequestResult,
    ApprovalStatus, BotComm, BotCommPolicy, BotCommPolicyUpdate, BotCommsQuery, BotCommsSnapshot,
    CoderResult, InboxSnapshot, InterjectionMode, LEASE_HEARTBEAT_SECS, LEASE_TTL_SECS,
    MAX_ACTIVE_WORKERS_DEFAULT, OrchestratorPlan, OrchestratorPlanRequest, ProviderRateLimit,
    ProviderRateLimitReport, ReviewerResult, RuntimeStatus, RuntimeWorkerSlot, ThreadHandoff,
    ThreadHandoffList, ThreadHandoffQuery, ThreadHandoffRequest, WorkflowDispatch,
    WorkflowDispatchResult, WorkflowInterjectRequest, WorkflowInterjectResult,
    WorkflowInterjection, WorkflowRunStatus, WorkflowTransitionResult, plan_orchestrator,
};
use agentterm_core::limits::{MAX_APPROVALS, MAX_CONNECTIONS, MAX_SESSIONS};
use agentterm_core::model::{
    ApprovalRequest, ApprovalResponse, Capabilities, Host, SessionSnapshot, SessionState,
    TransportKind,
};
use agentterm_core::protocol::{self, RpcError, RpcEvent, RpcRequest, RpcResponse, RpcResult};
use agentterm_core::repository::{
    AttemptRecord, BoardRepository, BoardSnapshot, BoardStatus, BoardTask, RepositoryError,
    ReviewComment, SqliteBoardRepository, TaskEvent, WorktreeRecord,
};
use agentterm_core::workflow::{
    WorkflowBinding, WorkflowGraph, WorkflowReadBinding, WorkflowSnapshot,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

mod runtime;
#[cfg(test)]
mod tests;
pub(crate) mod workflow;

const BOARD_EVENT_QUEUE: usize = 8;
const BOARD_WRITE_QUEUE: usize = 256;
type BoardWriteJob = Box<dyn FnOnce() + Send>;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct ControlState {
    pub sessions: Vec<SessionSnapshot>,
    pub approvals: HashMap<String, ApprovalRequest>,
    #[serde(default)]
    pub approval_responses: Vec<ApprovalResponse>,
    pub hosts: Vec<Host>,
    pub revision: u64,
    pub stopping: bool,
}

pub type SharedState = Arc<Mutex<ControlState>>;

#[derive(Clone, Copy)]
enum ChangeKind {
    None,
    Board,
    Workflow,
    Runtime,
}

/// Role of a registered workflow Worker. The runtime slot protocol keeps
/// reporting the lower-case string form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum WorkerRole {
    Coder,
    Reviewer,
}

impl WorkerRole {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Coder => "coder",
            Self::Reviewer => "reviewer",
        }
    }
}

/// Structured key of a registered Worker. Lease epochs are compared as
/// integers directly, so a bounded termination cannot misread a key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WorkerKey {
    run_id: String,
    loop_index: u32,
    lease_epoch: u64,
    role: WorkerRole,
}

impl WorkerKey {
    pub(crate) fn new(
        run_id: impl Into<String>,
        loop_index: u32,
        lease_epoch: u64,
        role: WorkerRole,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            loop_index,
            lease_epoch,
            role,
        }
    }
}

pub struct BoardState {
    repository: Arc<Mutex<SqliteBoardRepository>>,
    legacy_path: std::path::PathBuf,
    writer: Mutex<Option<SyncSender<BoardWriteJob>>>,
    writer_thread: Mutex<Option<thread::JoinHandle<()>>>,
    revision: Arc<AtomicU64>,
    sequence: Arc<AtomicU64>,
    bot_comm_sequence: Arc<AtomicU64>,
    subscribers: Arc<Mutex<Vec<SyncSender<RpcEvent>>>>,
    heartbeat_stop: Arc<AtomicBool>,
    heartbeat_thread: Mutex<Option<thread::JoinHandle<()>>>,
    max_concurrent_workers: usize,
    workflow_runtime_enabled: bool,
    workers: Mutex<HashMap<WorkerKey, Arc<Mutex<crate::process::ManagedChild>>>>,
    dispatch_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    worker_stop: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct BoardService {
    inner: Arc<BoardState>,
}

impl Deref for BoardService {
    type Target = BoardState;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl BoardService {
    pub fn open(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(database_path, legacy_path, daemon_instance_id, true)
    }

    #[cfg(test)]
    pub(crate) fn open_for_test(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(database_path, legacy_path, daemon_instance_id, false)
    }

    #[cfg(test)]
    pub(crate) fn open_for_test_with_runtime(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
        workflow_runtime_enabled: bool,
    ) -> Result<Self, RepositoryError> {
        Self::open_with_runtime(
            database_path,
            legacy_path,
            daemon_instance_id,
            workflow_runtime_enabled,
        )
    }

    #[cfg(test)]
    pub(crate) fn set_max_concurrent_workers(&mut self, limit: usize) {
        Arc::get_mut(&mut self.inner)
            .expect("a test board must be uniquely owned to change its limits")
            .max_concurrent_workers = limit;
    }

    fn open_with_runtime(
        database_path: &Path,
        legacy_path: &Path,
        daemon_instance_id: &str,
        workflow_runtime_enabled: bool,
    ) -> Result<Self, RepositoryError> {
        let repository = SqliteBoardRepository::open(database_path)?;
        repository.migrate_legacy_json(legacy_path)?;
        let revision = repository.board_revision()?;
        repository.recover_orphan_leases(
            daemon_instance_id,
            now_millis(),
            crate::process::stop_orphan,
        )?;
        let repository = Arc::new(Mutex::new(repository));
        let (writer, receiver) = sync_channel::<BoardWriteJob>(BOARD_WRITE_QUEUE);
        let writer_thread = thread::Builder::new()
            .name("agentterm-board-writer".to_string())
            .spawn(move || {
                for job in receiver {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        eprintln!("AgentTerm board writer job panicked");
                    }
                }
            })
            .map_err(RepositoryError::Io)?;
        let heartbeat_stop = Arc::new(AtomicBool::new(false));
        let max_concurrent_workers = std::env::var("AGENTTERM_MAX_CONCURRENT_WORKERS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(MAX_ACTIVE_WORKERS_DEFAULT)
            .clamp(1, 8);
        let heartbeat_thread = start_lease_heartbeat(
            Arc::clone(&repository),
            writer.clone(),
            daemon_instance_id.to_owned(),
            Arc::clone(&heartbeat_stop),
        )
        .map_err(RepositoryError::Io)?;
        Ok(Self {
            inner: Arc::new(BoardState {
                repository,
                legacy_path: legacy_path.to_path_buf(),
                writer: Mutex::new(Some(writer)),
                writer_thread: Mutex::new(Some(writer_thread)),
                revision: Arc::new(AtomicU64::new(revision)),
                sequence: Arc::new(AtomicU64::new(revision)),
                bot_comm_sequence: Arc::new(AtomicU64::new(0)),
                subscribers: Arc::new(Mutex::new(Vec::new())),
                heartbeat_stop,
                heartbeat_thread: Mutex::new(Some(heartbeat_thread)),
                max_concurrent_workers,
                workflow_runtime_enabled,
                workers: Mutex::new(HashMap::new()),
                dispatch_locks: Mutex::new(HashMap::new()),
                worker_stop: Arc::new(AtomicBool::new(false)),
            }),
        })
    }

    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<RpcEvent> {
        let (sender, receiver) = sync_channel(BOARD_EVENT_QUEUE);
        self.subscribers
            .lock()
            .expect("board subscriber lock poisoned")
            .push(sender);
        receiver
    }

    pub fn snapshot(&self) -> Result<BoardSnapshot, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.snapshot(),
        )
    }

    fn execute<T: Send + 'static>(
        &self,
        expected_revision: Option<u64>,
        change: ChangeKind,
        appended_comms: fn(&T) -> Vec<BotComm>,
        operation: impl FnOnce(&SqliteBoardRepository) -> Result<T, RepositoryError> + Send + 'static,
    ) -> Result<T, RpcError> {
        let repository = Arc::clone(&self.repository);
        let revision = Arc::clone(&self.revision);
        let sequence = Arc::clone(&self.sequence);
        let bot_comm_sequence = Arc::clone(&self.bot_comm_sequence);
        let subscribers = Arc::clone(&self.subscribers);
        let (response, receiver) = sync_channel::<Result<T, RpcError>>(1);
        let writer = self
            .writer
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "看板写队列不可用", true))?
            .clone()
            .ok_or_else(|| protocol::error("INTERNAL", "看板写队列已关闭", true))?;
        writer
            .send(Box::new(move || {
                let current = revision.load(Ordering::SeqCst);
                if expected_revision.is_some_and(|expected| expected != current) {
                    let _ = response.send(Err(repository_error(RepositoryError::StaleRevision)));
                    return;
                }
                let repository = repository
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    operation(&repository)
                })) {
                    Ok(result) => result,
                    Err(_) => {
                        let _ = response.send(Err(protocol::error(
                            "INTERNAL",
                            "看板写操作异常中止",
                            true,
                        )));
                        return;
                    }
                };
                if let Err(error) = result {
                    let _ = response.send(Err(repository_error(error)));
                    return;
                }
                let value = result.expect("checked above");
                let next_revision = repository.board_revision().unwrap_or(current);
                let comms = appended_comms(&value);
                drop(repository);
                if next_revision > current {
                    revision.store(next_revision, Ordering::SeqCst);
                    broadcast_change(&subscribers, &sequence, change, next_revision);
                }
                for comm in comms {
                    let seq = bot_comm_sequence
                        .fetch_add(1, Ordering::SeqCst)
                        .saturating_add(1);
                    broadcast(
                        &subscribers,
                        protocol::bot_comm_appended(comm, next_revision, seq),
                    );
                }
                let _ = response.send(Ok(value));
            }))
            .map_err(|_| protocol::error("INTERNAL", "看板写队列不可用", true))?;
        receiver
            .recv()
            .map_err(|_| protocol::error("INTERNAL", "看板写线程已退出", true))?
    }

    fn mutate<T: Send + 'static>(
        &self,
        expected_revision: Option<u64>,
        operation: impl FnOnce(&SqliteBoardRepository) -> Result<T, RepositoryError> + Send + 'static,
    ) -> Result<T, RpcError> {
        self.execute(
            expected_revision,
            ChangeKind::Board,
            |_| Vec::new(),
            operation,
        )
    }

    fn migrate_legacy(&self, expected_revision: Option<u64>) -> Result<BoardSnapshot, RpcError> {
        let legacy_path = self.legacy_path.clone();
        self.execute(
            expected_revision,
            ChangeKind::Board,
            |_| Vec::new(),
            move |repository| repository.migrate_legacy_json(&legacy_path),
        )?;
        self.snapshot()
    }

    fn export_json(&self) -> Result<String, RpcError> {
        let path = crate::storage::data_dir()
            .map_err(|error| protocol::error("INTERNAL", error.to_string(), true))?
            .join(format!("agentterm-board-export-{}.json", now_millis()));
        let display_path = path.to_string_lossy().into_owned();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.export_json(&path),
        )?;
        Ok(display_path)
    }
}

impl BoardService {
    pub fn shutdown(&self) {
        self.heartbeat_stop.store(true, Ordering::SeqCst);
        self.worker_stop.store(true, Ordering::SeqCst);
        if let Ok(workers) = self.workers.lock() {
            for worker in workers.values() {
                if let Ok(mut worker) = worker.lock() {
                    let _ = worker.terminate();
                }
            }
        }
        if let Some(handle) = self
            .heartbeat_thread
            .lock()
            .ok()
            .and_then(|mut handle| handle.take())
        {
            let _ = handle.join();
        }
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
        if let Some(handle) = self
            .writer_thread
            .lock()
            .ok()
            .and_then(|mut handle| handle.take())
        {
            let _ = handle.join();
        }
    }

    pub(super) fn dispatch_lock(&self, key: &str) -> Arc<Mutex<()>> {
        let mut locks = self
            .dispatch_locks
            .lock()
            .expect("dispatch lock registry poisoned");
        Arc::clone(
            locks
                .entry(key.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }
}

impl Drop for BoardService {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.shutdown();
        }
    }
}

fn start_lease_heartbeat(
    repository: Arc<Mutex<SqliteBoardRepository>>,
    writer: SyncSender<BoardWriteJob>,
    daemon_instance_id: String,
    stop: Arc<AtomicBool>,
) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("agentterm-lease-heartbeat".to_string())
        .spawn(move || {
            let interval = Duration::from_secs(LEASE_HEARTBEAT_SECS);
            loop {
                let started = std::time::Instant::now();
                while started.elapsed() < interval {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                let repository = Arc::clone(&repository);
                let daemon_instance_id = daemon_instance_id.clone();
                let (response, receiver) = sync_channel(1);
                let job = Box::new(move || {
                    let result = repository
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        result.renew_daemon_leases_checked(
                            &daemon_instance_id,
                            now_millis(),
                            LEASE_TTL_SECS,
                            crate::process::pid_alive,
                        )
                    }))
                    .unwrap_or_else(|_| {
                        Err(RepositoryError::Invalid("租约心跳写入异常中止".into()))
                    });
                    let _ = response.send(result);
                });
                if writer.send(job).is_err() || receiver.recv().is_err() {
                    return;
                }
            }
        })
}

fn broadcast_change(
    subscribers: &Mutex<Vec<SyncSender<RpcEvent>>>,
    sequence: &AtomicU64,
    change: ChangeKind,
    revision: u64,
) {
    match change {
        ChangeKind::None => {}
        ChangeKind::Board => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::board_changed_seq(revision, seq));
        }
        ChangeKind::Workflow => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::workflow_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::board_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::inbox_changed_seq(revision, seq));
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::runtime_changed_seq(revision, seq));
        }
        ChangeKind::Runtime => {
            let seq = sequence.fetch_add(1, Ordering::SeqCst).saturating_add(1);
            broadcast(subscribers, protocol::runtime_changed_seq(revision, seq));
        }
    }
}

fn broadcast(subscribers: &Mutex<Vec<SyncSender<RpcEvent>>>, event: RpcEvent) {
    subscribers
        .lock()
        .expect("board subscriber lock poisoned")
        .retain(|subscriber| match subscriber.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        });
}

pub fn new_state() -> SharedState {
    Arc::new(Mutex::new(ControlState::default()))
}

pub fn capabilities(daemon_id: String) -> Capabilities {
    Capabilities {
        protocol_version: protocol::PROTOCOL_VERSION,
        daemon_id,
        schema_version: 2,
        features: vec![
            "session/snapshot".to_string(),
            "acp/permissionRespond".to_string(),
            "host/list".to_string(),
            "transport/loopback".to_string(),
            "transport/lan".to_string(),
            "transport/tailscale".to_string(),
            protocol::BOARD_SNAPSHOT.to_string(),
            protocol::BOARD_TASK_CREATE.to_string(),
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
            protocol::THREAD_HANDOFF.to_string(),
            protocol::THREAD_HANDOFF_LIST.to_string(),
            protocol::ORCHESTRATOR_PLAN.to_string(),
            protocol::FEATURE_BOT_COMMS_RUN_FILTERS.to_string(),
            protocol::FEATURE_BOT_COMMS_WORKTREE_SCOPE.to_string(),
            protocol::FEATURE_WORKFLOW_RETAINED_LEASES.to_string(),
        ],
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
    if request.jsonrpc != "2.0" || request.id.is_empty() || request.method.is_empty() {
        return protocol::error_response(
            request.id,
            protocol::error("INVALID_REQUEST", "JSON-RPC 请求格式无效", false),
        );
    }
    let result = match request.method.as_str() {
        "hello" | "capabilities" => {
            Ok(RpcResult::Capabilities(capabilities(daemon_id.to_string())))
        }
        "ping" => Ok(RpcResult::Empty),
        "session/list" | "session/snapshot" => state
            .lock()
            .map(|guard| RpcResult::Sessions(guard.sessions.clone()))
            .map_err(lock_error),
        "session/register" => register_session(&request.params, state),
        "host/list" => state
            .lock()
            .map(|guard| RpcResult::Hosts(guard.hosts.clone()))
            .map_err(lock_error),
        "host/connect" => connect_host(&request.params, state),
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

fn lock_error(_: std::sync::PoisonError<std::sync::MutexGuard<'_, ControlState>>) -> RpcError {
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

fn repository_error(error: RepositoryError) -> RpcError {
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
        RepositoryError::Limit(message) => protocol::error("LIMIT_EXCEEDED", message, false),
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

fn parse_params<T: for<'de> Deserialize<'de>>(params: &serde_json::Value) -> Result<T, RpcError> {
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
struct TaskCreateParams {
    task: BoardTask,
    #[serde(default)]
    expected_revision: Option<u64>,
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
    #[serde(default)]
    expected_revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AppendEventParams {
    event: TaskEvent,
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
struct WorkflowPauseParams {
    run_id: String,
    lease_epoch: u64,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BotCommPolicyParams {
    update: BotCommPolicyUpdate,
}

fn workflow_read_binding(binding: &WorkflowBinding) -> WorkflowReadBinding {
    WorkflowReadBinding {
        project_id: binding.project_id.clone(),
        task_id: binding.task_id.clone(),
        worktree_id: binding.worktree_id.clone(),
        session_id: binding.session_id.clone(),
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn invalid_params(message: &str) -> RpcError {
    protocol::error("INVALID_PARAMS", message, false)
}

fn ensure_dispatch_worktree(
    mut dispatch: WorkflowDispatch,
    board: &BoardService,
) -> Result<WorkflowDispatch, RpcError> {
    if !dispatch.worktree_id.trim().is_empty() {
        return Ok(dispatch);
    }
    let initial = board.snapshot()?;
    let initial_task = initial
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    let lock = board.dispatch_lock(&format!("{}:{}", initial_task.project_id, initial_task.id));
    let _guard = lock
        .lock()
        .map_err(|_| protocol::error("INTERNAL", "Worktree 派发锁不可用", true))?;
    let snapshot = board.snapshot()?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    if let Some(worktree) = snapshot
        .worktrees
        .iter()
        .find(|worktree| worktree.task_id == task.id && !worktree.archived)
    {
        dispatch.worktree_id = worktree.id.clone();
        return Ok(dispatch);
    }

    let project_root = canonical_project_root(&task.project_id)?;
    let short_hash = hex_prefix(&format!("{}:{}", dispatch.issue_id, task.id), 12);
    let worktree_root = crate::process::short_path(&project_root)
        .join(".agentterm")
        .join("wt");
    for directory in [project_root.join(".agentterm"), worktree_root.clone()] {
        if directory.exists() {
            let metadata = fs::symlink_metadata(&directory)
                .map_err(|_| invalid_params("Worktree 根目录无法访问"))?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(invalid_params(
                    "Worktree 根目录不能包含符号链接或 reparse point",
                ));
            }
        } else {
            fs::create_dir(&directory).map_err(|error| {
                protocol::error("INTERNAL", format!("无法创建 Worktree 目录：{error}"), true)
            })?;
        }
    }
    let worktree_path = worktree_root.join(&short_hash);
    if !worktree_path.join(".git").exists() {
        let branch = format!("agentterm/{short_hash}");
        let output = Command::new("git")
            .arg("-C")
            .arg(&project_root)
            .args(["-c", "core.longpaths=true", "worktree", "add", "-b"])
            .arg(&branch)
            .arg(&worktree_path)
            .arg("HEAD")
            .output()
            .map_err(|error| {
                protocol::error("INTERNAL", format!("无法启动 git worktree：{error}"), true)
            })?;
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(protocol::error(
                "WORKTREE_CREATE_FAILED",
                if detail.is_empty() {
                    "无法创建独立 Worktree".into()
                } else {
                    detail
                },
                false,
            ));
        }
    }
    let canonical = fs::canonicalize(&worktree_path)
        .map_err(|_| invalid_params("新 Worktree 目录不存在或无法访问"))?;
    if !canonical.starts_with(&project_root) {
        return Err(invalid_params("Worktree 路径超出项目目录"));
    }
    let worktree_id = format!("wt-{short_hash}");
    let record = WorktreeRecord {
        id: worktree_id.clone(),
        task_id: task.id.clone(),
        path: canonical.to_string_lossy().into_owned(),
        branch: format!("agentterm/{short_hash}"),
        writer_lease_id: None,
        archived: false,
    };
    board.mutate(None, move |repository| repository.attach_worktree(&record))?;
    dispatch.worktree_id = worktree_id;
    Ok(dispatch)
}

fn hex_prefix(value: &str, length: usize) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(length)
        .collect()
}

fn create_task(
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
            let event = TaskEvent {
                id: None,
                task_id: failure_id,
                worktree_id: None,
                attempt_id: None,
                kind: "WorkflowDispatchFailed".into(),
                payload: format!("无法启动异步派发线程：{error}"),
                created_at: now_millis(),
            };
            let _ = board.mutate(None, move |repository| repository.append_event(&event));
        }
    }
    Ok(snapshot)
}

fn auto_dispatch_todo(board: &BoardService, task: &BoardTask, daemon_id: &str) {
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
        child_pid: None,
        child_start_ts: None,
        now: now_millis(),
    };
    let result = ensure_dispatch_worktree(dispatch, board)
        .and_then(|dispatch| board.dispatch_workflow(dispatch));
    if let Err(error) = result {
        let event = TaskEvent {
            id: None,
            task_id: task.id.clone(),
            worktree_id: None,
            attempt_id: None,
            kind: "WorkflowDispatchFailed".into(),
            payload: error.message,
            created_at: now_millis(),
        };
        let _ = board.mutate(None, move |repository| repository.append_event(&event));
    }
}

fn attach_worktree(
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

fn canonical_project_root(raw: &str) -> Result<std::path::PathBuf, RpcError> {
    let path = Path::new(raw);
    if raw.trim().is_empty()
        || !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("任务项目路径必须是规范绝对路径"));
    }
    let canonical =
        fs::canonicalize(path).map_err(|_| invalid_params("任务项目目录不存在或无法访问"))?;
    if canonical != path || !canonical.is_dir() {
        return Err(invalid_params(
            "任务项目路径必须是无符号链接或 reparse point 的目录",
        ));
    }
    Ok(canonical)
}

fn path_has_no_links(root: &Path, relative: &Path) -> Result<bool, RpcError> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current)
            .map_err(|_| invalid_params("Worktree 路径不存在或无法访问"))?;
        if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

fn canonical_worktree_path(raw: &str) -> Result<std::path::PathBuf, RpcError> {
    let path = Path::new(raw);
    if raw.trim().is_empty()
        || !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("Worktree 路径必须是项目内规范绝对路径"));
    }
    let canonical =
        fs::canonicalize(path).map_err(|_| invalid_params("Worktree 路径不存在或无法访问"))?;
    if canonical != path || !canonical.is_dir() {
        return Err(invalid_params(
            "Worktree 路径必须是无符号链接或 reparse point 的目录",
        ));
    }
    Ok(canonical)
}

fn acquire_lease(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: LeaseParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.acquire_writer_lease(&params.worktree_id, &params.lease_id)
    })?;
    board.snapshot()
}

fn release_lease(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: LeaseParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.release_writer_lease(&params.worktree_id, &params.lease_id)
    })?;
    board.snapshot()
}

fn start_attempt(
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

fn steer(params: &serde_json::Value, board: &BoardService) -> Result<BoardSnapshot, RpcError> {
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

fn add_comment(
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

fn reviewer_decision(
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

fn human_finalize(
    params: &serde_json::Value,
    board: &BoardService,
) -> Result<BoardSnapshot, RpcError> {
    let params: HumanFinalizeParams = parse_params(params)?;
    board.mutate(params.expected_revision, move |repository| {
        repository.human_finalize_done(&params.task_id, now_millis())
    })?;
    board.snapshot()
}

fn append_event(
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

fn respond_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let (session_id, request_id, response) = protocol::parse_approval(params)?;
    let mut guard = state.lock().map_err(lock_error)?;
    let approval = guard
        .approvals
        .get(&request_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "审批请求不存在或已处理", false))?;
    if approval.session_id != session_id
        || (response.revision != 0 && response.revision != approval.revision)
    {
        return Err(protocol::error(
            "STALE_REVISION",
            "审批状态已变化，请重新读取",
            false,
        ));
    }
    if guard.approval_responses.len() >= MAX_APPROVALS {
        return Err(protocol::error(
            "LIMIT",
            "审批响应队列已满，请先让桌面端接收响应",
            true,
        ));
    }
    let response = ApprovalResponse {
        revision: guard.revision.saturating_add(1),
        session_id: Some(session_id.clone()),
        ..response
    };
    guard.revision = response.revision;
    guard.approvals.remove(&request_id);
    guard.approval_responses.push(response.clone());
    if let Some(session) = guard
        .sessions
        .iter_mut()
        .find(|session| session.id == session_id)
    {
        session.state = SessionState::Running;
        session.revision = response.revision;
    }
    Ok(RpcResult::Approval(response))
}

fn sync_permission(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let request_id = required(params, "requestId")?;
    let prompt = required(params, "prompt")?;
    let options = params
        .get("options")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| protocol::error("INVALID_PARAMS", "options is required", false))?
        .iter()
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|_| protocol::error("INVALID_PARAMS", "审批选项无效", false))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let approval = ApprovalRequest {
        request_id,
        session_id,
        prompt,
        options,
        revision: params
            .get("revision")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
    };
    crate::rpc::sync_approval(state, approval)?;
    Ok(RpcResult::Empty)
}

fn clear_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let mut guard = state.lock().map_err(lock_error)?;
    guard
        .approvals
        .retain(|_, approval| approval.session_id != session_id);
    guard
        .approval_responses
        .retain(|response| response.session_id.as_deref() != Some(session_id.as_str()));
    Ok(RpcResult::Empty)
}

fn drain_permission_responses(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let mut guard = state.lock().map_err(lock_error)?;
    let mut selected = Vec::new();
    let mut remaining = Vec::new();
    for response in std::mem::take(&mut guard.approval_responses) {
        if response.session_id.as_deref() == Some(session_id.as_str()) {
            selected.push(response);
        } else {
            remaining.push(response);
        }
    }
    guard.approval_responses = remaining;
    Ok(RpcResult::ApprovalResponses(selected))
}

fn register_host(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let name = required(params, "name")?;
    let address = required(params, "address")?;
    let transport = match params.get("transport").and_then(serde_json::Value::as_str) {
        Some("loopback") => TransportKind::Loopback,
        Some("lan") => TransportKind::Lan,
        Some("tailscale") => TransportKind::Tailscale,
        _ => {
            return Err(protocol::error(
                "INVALID_PARAMS",
                "transport 必须是 loopback、lan 或 tailscale",
                false,
            ));
        }
    };
    if matches!(transport, TransportKind::Lan | TransportKind::Tailscale)
        && !params
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    {
        return Err(protocol::error(
            "HOST_DISABLED",
            "LAN/Tailscale 直连必须由用户显式启用",
            false,
        ));
    }
    let pairing_token = params
        .get("pairingToken")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if pairing_token.is_none() {
        return Err(protocol::error(
            "INVALID_PARAMS",
            "远端 Host 必须提供配对 Token",
            false,
        ));
    }
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.hosts.len() >= MAX_SESSIONS {
        return Err(protocol::error("LIMIT", "Host 数量超过上限", false));
    }
    let host = Host {
        id,
        name,
        address,
        transport,
        enabled: true,
        pairing_token,
    };
    guard.hosts.retain(|item| item.id != host.id);
    guard.hosts.push(host);
    Ok(RpcResult::Hosts(guard.hosts.clone()))
}

fn connect_host(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let host = state
        .lock()
        .map_err(lock_error)?
        .hosts
        .iter()
        .find(|host| host.id == id)
        .cloned()
        .ok_or_else(|| protocol::error("NOT_FOUND", "Host 未登记", false))?;
    if !host.enabled {
        return Err(protocol::error("HOST_DISABLED", "Host 未启用", false));
    }
    let token = host
        .pairing_token
        .ok_or_else(|| protocol::error("PAIRING_REQUIRED", "Host 需要重新配对", false))?;
    let address = host
        .address
        .parse::<std::net::SocketAddr>()
        .map_err(|_| protocol::error("INVALID_PARAMS", "Host 地址必须是 host:port", false))?;
    let mut stream =
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(3))
            .map_err(|_| protocol::error("HOST_UNREACHABLE", "无法连接远端 agenttermd", true))?;
    use std::io::Write;
    write!(
        stream,
        "GET /healthz HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        address, token
    )
    .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面连接失败", true))?;
    let mut response = String::new();
    use std::io::Read;
    stream
        .read_to_string(&mut response)
        .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面响应无效", true))?;
    if !response.starts_with("HTTP/1.1 200") {
        return Err(protocol::error(
            "HOST_AUTH_FAILED",
            "远端配对 Token 无效",
            false,
        ));
    }
    Ok(RpcResult::Empty)
}

fn register_session(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let tool_id = required(params, "toolId")?;
    let snapshot = SessionSnapshot {
        id,
        project_id: params
            .get("projectId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        tool_id,
        title: params
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        state: SessionState::Running,
        revision: 1,
    };
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.sessions.len() >= MAX_SESSIONS {
        return Err(protocol::error("LIMIT", "会话数量超过上限", false));
    }
    guard.sessions.retain(|session| session.id != snapshot.id);
    guard.sessions.push(snapshot);
    Ok(RpcResult::Sessions(guard.sessions.clone()))
}

fn required(params: &serde_json::Value, name: &str) -> Result<String, RpcError> {
    params
        .get(name)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| protocol::error("INVALID_PARAMS", format!("{name} is required"), false))
}

#[allow(dead_code)]
pub fn add_approval(state: &SharedState, approval: ApprovalRequest) -> Result<(), RpcError> {
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.approvals.len() >= MAX_APPROVALS {
        return Err(protocol::error("LIMIT", "审批请求队列已满", true));
    }
    if !guard
        .sessions
        .iter()
        .any(|session| session.id == approval.session_id)
    {
        return Err(protocol::error("NOT_FOUND", "会话不存在", false));
    }
    guard
        .approvals
        .insert(approval.request_id.clone(), approval);
    Ok(())
}

pub fn sync_approval(state: &SharedState, approval: ApprovalRequest) -> Result<(), RpcError> {
    let mut guard = state.lock().map_err(lock_error)?;
    if !guard
        .sessions
        .iter()
        .any(|session| session.id == approval.session_id)
    {
        return Err(protocol::error("NOT_FOUND", "会话不存在", false));
    }
    if guard.approvals.len() >= MAX_APPROVALS && !guard.approvals.contains_key(&approval.request_id)
    {
        return Err(protocol::error("LIMIT", "审批请求队列已满", true));
    }
    guard
        .approvals
        .insert(approval.request_id.clone(), approval);
    Ok(())
}

pub fn stopping(state: &SharedState) -> bool {
    state.lock().map(|guard| guard.stopping).unwrap_or(true)
}
