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
    workers: Mutex<HashMap<String, Arc<Mutex<crate::process::ManagedChild>>>>,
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

    pub fn workflow_snapshot(
        &self,
        binding: &WorkflowReadBinding,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let binding = binding.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_snapshot(&binding),
        )
    }

    pub fn workflow_upsert(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph: &WorkflowGraph,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let operation_binding = binding.clone();
        let graph = graph.clone();
        self.execute(
            Some(expected_revision),
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                let revision =
                    repository.upsert_workflow(expected_revision, &operation_binding, &graph)?;
                let read_binding = workflow_read_binding(&operation_binding);
                let mut snapshot = repository.workflow_snapshot(&read_binding)?;
                snapshot.revision = revision;
                Ok(snapshot)
            },
        )
    }

    pub fn workflow_advance(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph_id: &str,
        edge_id: &str,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let operation_binding = binding.clone();
        let graph_id = graph_id.to_owned();
        let edge_id = edge_id.to_owned();
        self.execute(
            Some(expected_revision),
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                let revision = repository.advance_workflow(
                    expected_revision,
                    &operation_binding,
                    &graph_id,
                    &edge_id,
                )?;
                let read_binding = workflow_read_binding(&operation_binding);
                let mut snapshot = repository.workflow_snapshot(&read_binding)?;
                snapshot.revision = revision;
                Ok(snapshot)
            },
        )
    }

    pub fn dispatch_workflow(
        &self,
        request: WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RpcError> {
        let max_workers = self.max_concurrent_workers;
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowDispatchResult| result.comms.clone(),
            move |repository| {
                let snapshot = repository.list_bot_comms(&BotCommsQuery::default())?;
                let already_active = snapshot.runs.iter().any(|run| {
                    run.issue_id == request.issue_id
                        && matches!(
                            run.status,
                            WorkflowRunStatus::Queued
                                | WorkflowRunStatus::Running
                                | WorkflowRunStatus::WaitingApproval
                        )
                });
                let running = snapshot
                    .runs
                    .iter()
                    .filter(|run| run.status == WorkflowRunStatus::Running)
                    .count();
                if !already_active && running >= max_workers {
                    return Err(RepositoryError::Limit(
                        "活跃 Coder 已达到全局并发上限".into(),
                    ));
                }
                repository.dispatch_workflow(&request)
            },
        )?;
        if result.created
            && result.run.status == WorkflowRunStatus::Running
            && self.workflow_runtime_enabled
        {
            crate::workflow_runtime::start_coder(self, &result)?;
        }
        Ok(result)
    }

    pub(crate) fn attach_lease_child(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
        child_pid: u32,
        child_start_ts: Option<u64>,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository
                    .attach_lease_child(
                        &worktree_id,
                        &run_id,
                        lease_epoch,
                        child_pid,
                        child_start_ts,
                        now_millis(),
                    )
                    .map(|_| ())
            },
        )
    }

    pub(crate) fn detach_lease_child(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                repository
                    .detach_lease_child(&worktree_id, &run_id, lease_epoch, now_millis())
                    .map(|_| ())
            },
        )
    }

    fn release_worktree_lease_if_present(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<bool, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.release_worktree_lease_if_present(&worktree_id, &run_id, lease_epoch)
            },
        )
    }

    pub(crate) fn assert_worktree_lease(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                repository
                    .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, now_millis())
                    .map(|_| ())
            },
        )
    }

    pub(crate) fn record_coder_result(
        &self,
        result: CoderResult,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_coder_result(&result),
        )
    }

    pub(crate) fn record_reviewer_decision(
        &self,
        result: ReviewerResult,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_reviewer_decision(&result),
        )
    }

    pub(crate) fn record_invalid_reviewer_output(
        &self,
        run_id: String,
        lease_epoch: u64,
        diagnostic: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.record_invalid_reviewer_output_with_diagnostic(
                    &run_id,
                    lease_epoch,
                    now_millis(),
                    &diagnostic,
                )
            },
        )
    }

    pub(crate) fn pause_workflow(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_workflow(&run_id, lease_epoch, &reason, now_millis())
            },
        )
    }

    pub fn set_bot_comm_policy(
        &self,
        update: BotCommPolicyUpdate,
    ) -> Result<BotCommPolicy, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.set_bot_comm_policy(&update),
        )
    }

    pub fn list_bot_comms(&self, query: BotCommsQuery) -> Result<BotCommsSnapshot, RpcError> {
        let sequence = Arc::clone(&self.bot_comm_sequence);
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                let mut snapshot = repository.list_bot_comms(&query)?;
                snapshot.seq = sequence.load(Ordering::SeqCst);
                Ok(snapshot)
            },
        )
    }

    pub fn inbox_snapshot(&self) -> Result<InboxSnapshot, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.inbox_snapshot(),
        )
    }

    pub fn request_action_approval(
        &self,
        mut request: ApprovalActionRequest,
    ) -> Result<ApprovalRequestResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        let run_id = request.run_id.clone();
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &ApprovalRequestResult| vec![result.comm.clone()],
            move |repository| repository.request_action_approval(&request),
        )?;
        if (result.created || result.approval.status == ApprovalStatus::Pending)
            && !self.terminate_run_workers(&run_id)
        {
            return Err(protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，审批请求保留以便重试",
                true,
            ));
        }
        Ok(result)
    }

    pub fn decide_action_approval(
        &self,
        mut request: ApprovalDecisionRequest,
    ) -> Result<ApprovalDecisionResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        if request.decided_by.trim().is_empty() {
            request.decided_by = "HUMAN".into();
        }
        let approve = request.approve;
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &ApprovalDecisionResult| vec![result.comm.clone()],
            move |repository| repository.decide_action_approval(&request),
        )?;
        let should_terminate =
            !result.duplicate || result.approval.status == ApprovalStatus::Rejected;
        let workers_terminated = if should_terminate {
            self.terminate_run_workers(&result.approval.run_id)
        } else {
            true
        };
        if should_terminate && !workers_terminated {
            if approve && !result.duplicate && self.workflow_runtime_enabled {
                let _ = self.pause_workflow(
                    result.run.id.clone(),
                    result.lease_epoch,
                    "WORKER_TERMINATION_FAILED".into(),
                );
            }
            return Err(protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，保留租约以便恢复",
                true,
            ));
        }
        if should_terminate && !approve {
            self.release_worktree_lease_if_present(
                result.approval.worktree_id.clone(),
                result.approval.run_id.clone(),
                result.approval.lease_epoch,
            )?;
        }
        if approve && !result.duplicate && self.workflow_runtime_enabled {
            let note = format!(
                "Human approved controlled action {}: {}. Execute only this approved action after verifying the worktree, then continue the task.",
                result.approval.action_type, result.approval.command
            );
            crate::workflow_runtime::start_coder_run(
                self,
                &result.run,
                result.lease_epoch,
                Some(&note),
                Some(&result.approval.command),
            )?;
        }
        Ok(result)
    }

    pub fn interject_workflow(
        &self,
        mut request: WorkflowInterjectRequest,
    ) -> Result<WorkflowInterjectResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        let run_id = request.run_id.clone();
        let interrupt = request.mode == InterjectionMode::InterruptAndSteer;
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowInterjectResult| vec![result.comm.clone()],
            move |repository| repository.interject_workflow(&request),
        )?;
        if result.created && interrupt {
            if !self.terminate_run_workers(&run_id) {
                let _ = self.pause_workflow(
                    result.run.id.clone(),
                    result.lease_epoch,
                    "WORKER_TERMINATION_FAILED".into(),
                );
                return Err(protocol::error(
                    "WORKER_TERMINATION_FAILED",
                    "旧 Worker 未能可靠终止，已暂停运行以便恢复",
                    true,
                ));
            }
            if self.workflow_runtime_enabled {
                let note = format!(
                    "Human interrupted the previous worker and steered the task: {}",
                    result.interjection.instruction
                );
                crate::workflow_runtime::start_coder_run(
                    self,
                    &result.run,
                    result.lease_epoch,
                    Some(&note),
                    None,
                )?;
            }
        }
        Ok(result)
    }

    pub(crate) fn take_next_interjection(
        &self,
        run_id: String,
    ) -> Result<Option<WorkflowInterjection>, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.take_next_interjection(&run_id),
        )
    }

    fn terminate_run_workers(&self, run_id: &str) -> bool {
        let prefix = format!("{run_id}:");
        let workers = {
            let registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let keys = registry
                .keys()
                .filter(|key| key.starts_with(&prefix))
                .cloned()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| registry.get(&key).map(|worker| (key, Arc::clone(worker))))
                .collect::<Vec<_>>()
        };
        let mut all_terminated = true;
        let mut terminated_keys = Vec::new();
        for (key, worker) in workers {
            let result = match worker.lock() {
                Ok(mut worker) => match worker.try_wait() {
                    Ok(Some(_)) => Ok(()),
                    _ => worker.terminate(),
                },
                Err(_) => Err(std::io::Error::other("worker lock poisoned")),
            };
            match result {
                Ok(()) => terminated_keys.push(key),
                Err(error) => {
                    all_terminated = false;
                    eprintln!("AgentTerm worker termination failed for {run_id}: {error}");
                }
            }
        }
        if !terminated_keys.is_empty() {
            let mut registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for key in terminated_keys {
                registry.remove(&key);
            }
            drop(registry);
            self.emit_runtime_change();
        }
        all_terminated
    }

    fn emit_runtime_change(&self) {
        let revision = self.revision.load(Ordering::SeqCst);
        let seq = self
            .sequence
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        broadcast(
            &self.subscribers,
            protocol::runtime_changed_seq(revision, seq),
        );
    }
}

impl BoardService {
    fn active_worker_slots(&self) -> Vec<RuntimeWorkerSlot> {
        let registry = self
            .workers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut slots = Vec::with_capacity(registry.len());
        for (key, child) in registry.iter() {
            let mut parts = key.rsplitn(4, ':');
            let role = parts.next().unwrap_or("worker").to_owned();
            let epoch_raw = parts.next().unwrap_or_default();
            let loop_raw = parts.next().unwrap_or_default();
            let run_id = parts.next().unwrap_or_default().to_owned();
            let lease_epoch = epoch_raw
                .strip_prefix("epoch-")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            let loop_index = loop_raw
                .strip_prefix("loop-")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let pid = child.lock().map(|worker| worker.pid()).unwrap_or(0);
            slots.push(RuntimeWorkerSlot {
                run_id,
                role,
                loop_index,
                lease_epoch,
                pid,
            });
        }
        slots.sort_by(|left, right| {
            left.run_id
                .cmp(&right.run_id)
                .then_with(|| left.role.cmp(&right.role))
                .then_with(|| left.loop_index.cmp(&right.loop_index))
        });
        slots
    }

    pub fn runtime_status(&self) -> Result<RuntimeStatus, RpcError> {
        let slots = self.active_worker_slots();
        let max_workers = u32::try_from(self.max_concurrent_workers).unwrap_or(u32::MAX);
        let now = now_millis();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.runtime_status_with_workers(max_workers, slots, now),
        )
    }

    pub fn report_provider_rate_limit(
        &self,
        mut report: ProviderRateLimitReport,
    ) -> Result<ProviderRateLimit, RpcError> {
        if report.now == 0 {
            report.now = now_millis();
        }
        self.execute(
            None,
            ChangeKind::Runtime,
            |_| Vec::new(),
            move |repository| repository.record_provider_rate_limit(&report),
        )
    }

    pub fn clear_provider_rate_limit(&self, provider: String) -> Result<bool, RpcError> {
        self.execute(
            None,
            ChangeKind::Runtime,
            |_| Vec::new(),
            move |repository| repository.clear_provider_rate_limit(&provider),
        )
    }

    pub fn create_thread_handoff(
        &self,
        mut request: ThreadHandoffRequest,
    ) -> Result<ThreadHandoff, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        self.execute(
            None,
            ChangeKind::Workflow,
            |handoff: &ThreadHandoff| vec![handoff.comm.clone()],
            move |repository| {
                repository
                    .create_thread_handoff(&request)
                    .map(|(handoff, _)| handoff)
            },
        )
    }

    pub fn list_thread_handoffs(
        &self,
        query: ThreadHandoffQuery,
    ) -> Result<ThreadHandoffList, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.list_thread_handoffs(&query),
        )
    }

    pub fn orchestrator_plan(
        &self,
        request: OrchestratorPlanRequest,
    ) -> Result<OrchestratorPlan, RpcError> {
        Ok(plan_orchestrator(&request))
    }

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

    pub(crate) fn register_worker(
        &self,
        key: String,
        child: Arc<Mutex<crate::process::ManagedChild>>,
    ) {
        self.workers
            .lock()
            .expect("worker registry poisoned")
            .insert(key, child);
        // Runtime slots are part of runtime.status, so slot changes must notify
        // the runtime subscribers (same channel as rate-limit updates).
        self.emit_runtime_change();
    }

    pub(crate) fn unregister_worker(&self, key: &str) {
        let removed = self
            .workers
            .lock()
            .expect("worker registry poisoned")
            .remove(key)
            .is_some();
        if removed {
            self.emit_runtime_change();
        }
    }

    pub(crate) fn workers_stopping(&self) -> bool {
        self.worker_stop.load(Ordering::SeqCst)
    }

    fn dispatch_lock(&self, key: &str) -> Arc<Mutex<()>> {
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
        protocol_version: 1,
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
        RepositoryError::StaleLease => {
            protocol::error("ERR_STALE_LEASE", "Worktree 租约 epoch 已过期", false)
        }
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

#[cfg(test)]
mod tests {
    use super::{
        BoardService, BotCommsQuery, WorkflowDispatch, WorkflowRunStatus, add_approval,
        handle_with_board, new_state,
    };
    use agentterm_core::model::{ApprovalOption, ApprovalRequest, SessionSnapshot, SessionState};
    use agentterm_core::protocol::{self, RpcRequest, RpcResponse};
    use agentterm_core::repository::{
        AttemptRecord, AttemptRole, AttemptStatus, BoardSnapshot, BoardStatus, BoardTask,
        ReviewComment, WorktreeRecord,
    };
    use agentterm_core::workflow::{
        DirectionPermission, WorkflowEdge, WorkflowEdgeType, WorkflowGraph, WorkflowNode,
        WorkflowNodeKind, WorkflowRole,
    };
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    fn board_fixture(label: &str) -> (PathBuf, BoardService) {
        let root = std::env::temp_dir().join(format!(
            "agenttermd-board-{label}-{}-{}",
            std::process::id(),
            super::now_millis()
        ));
        fs::create_dir_all(root.join("worktree")).unwrap();
        let board = BoardService::open_for_test(
            &root.join("agentterm-board.sqlite3"),
            &root.join("agentterm-board-snapshot.json"),
            "daemon-test",
        )
        .unwrap();
        (root, board)
    }

    fn temp_board_project(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "agenttermd-board-project-{label}-{}-{}",
            std::process::id(),
            super::now_millis()
        ));
        fs::create_dir_all(&root).unwrap();
        root.canonicalize().unwrap()
    }

    fn board_request(board: &BoardService, method: &str, params: serde_json::Value) -> RpcResponse {
        handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: method.into(),
                method: method.into(),
                params,
            },
            &new_state(),
            Some(board),
            "daemon-test",
        )
    }

    #[test]
    fn todo_creation_allocates_a_worktree_and_dispatches_idempotently() {
        let project = temp_board_project("todo-auto");
        let git = |args: &[&str]| {
            let status = Command::new("git")
                .arg("-C")
                .arg(&project)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        };
        git(&["init"]);
        git(&["config", "user.email", "agentterm@example.test"]);
        git(&["config", "user.name", "AgentTerm Test"]);
        fs::write(project.join("README.md"), "test\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "initial"]);

        let (_root, board) = board_fixture("todo-auto");
        let mut task = new_task(&project.to_string_lossy());
        task.id = "task-auto".into();
        let response = board_request(&board, protocol::BOARD_TASK_CREATE, json!({ "task": task }));
        assert!(response.error.is_none(), "{:?}", response.error);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let listed = loop {
            let snapshot = board.snapshot().unwrap();
            let listed = board
                .list_bot_comms(agentterm_core::automation::BotCommsQuery {
                    issue_id: Some("task-auto".into()),
                    ..Default::default()
                })
                .unwrap();
            if snapshot.worktrees.len() == 1 && listed.runs.len() == 1 {
                break listed;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{:?}",
                snapshot.task_events
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(listed.runs.len(), 1);
    }

    #[test]
    fn automation_rpc_is_idempotent_and_broadcasts_only_committed_changes() {
        let (_root, board) = board_fixture("automation-rpc");
        let mut task = new_task("project");
        task.id = "task-1".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "worktree-1".into(),
                task_id: "task-1".into(),
                path: "/tmp/automation-worktree".into(),
                branch: "automation".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        board.revision.store(2, std::sync::atomic::Ordering::SeqCst);
        let events = board.subscribe();
        let dispatch = json!({
            "dispatch": {
                "issueId": "issue-1",
                "taskId": "task-1",
                "worktreeId": "worktree-1",
                "daemonInstanceId": "daemon-test",
                "now": 1000
            }
        });
        let first = board_request(&board, protocol::WORKFLOW_DISPATCH, dispatch.clone());
        assert!(first.error.is_none(), "{:?}", first.error);
        assert_eq!(first.result.unwrap()["value"]["created"], true);
        let duplicate = board_request(&board, protocol::WORKFLOW_DISPATCH, dispatch);
        assert_eq!(duplicate.result.unwrap()["value"]["created"], false);

        let policy = board_request(
            &board,
            protocol::WORKFLOW_SET_COMM_POLICY,
            json!({
                "update": {
                    "fromRole": "REVIEWER_SNAPSHOT",
                    "toRole": "CODER",
                    "edgeType": "review_loop",
                    "allowed": false
                }
            }),
        );
        assert!(policy.error.is_none(), "{:?}", policy.error);
        let listed = board_request(
            &board,
            protocol::BOT_COMMS_LIST,
            json!({ "issueId": "issue-1" }),
        );
        let value = listed.result.unwrap()["value"].clone();
        assert_eq!(value["runs"].as_array().unwrap().len(), 1);
        assert_eq!(value["comms"].as_array().unwrap().len(), 1);
        assert_eq!(value["seq"].as_u64(), Some(1));
        assert_eq!(
            value["policies"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["fromRole"] == "REVIEWER_SNAPSHOT" && item["toRole"] == "CODER")
                .unwrap()["allowed"],
            false
        );

        let events = events.try_iter().collect::<Vec<_>>();
        let sequences = events
            .iter()
            .filter(|event| event.method != protocol::BOT_COMMS_APPENDED)
            .map(|event| event.params["seq"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert!(sequences.windows(2).all(|pair| pair[1] > pair[0]));
        let bot_comms_sequences = events
            .iter()
            .filter(|event| event.method == protocol::BOT_COMMS_APPENDED)
            .map(|event| event.params["seq"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(bot_comms_sequences, vec![1]);
    }

    #[test]
    fn approval_rpc_blocks_stale_epochs_and_releases_the_inbox_item() {
        let (_root, board) = board_fixture("approval-rpc");
        let mut task = new_task("project");
        task.id = "task-approval".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "worktree-approval".into(),
                task_id: task.id.clone(),
                path: "/tmp/approval-worktree".into(),
                branch: "approval".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        let dispatch = board_request(
            &board,
            protocol::WORKFLOW_DISPATCH,
            json!({
                "dispatch": {
                    "issueId": "issue-approval",
                    "taskId": task.id,
                    "worktreeId": "worktree-approval",
                    "daemonInstanceId": "daemon-test",
                    "now": super::now_millis()
                }
            }),
        );
        assert!(dispatch.error.is_none(), "{:?}", dispatch.error);
        let dispatch_value = dispatch.result.unwrap()["value"].clone();
        let lease_epoch = dispatch_value["lease"]["leaseEpoch"].as_u64().unwrap();
        let run_id = dispatch_value["run"]["id"].as_str().unwrap().to_owned();
        let requested = board_request(
            &board,
            protocol::WORKFLOW_REQUEST_APPROVAL,
            json!({
                "runId": run_id,
                "actionType": "git_push",
                "command": "git push origin feat/pr3",
                "leaseEpoch": lease_epoch,
                "idempotencyKey": "approval-rpc-1",
                "now": super::now_millis()
            }),
        );
        assert!(requested.error.is_none(), "{:?}", requested.error);

        let inbox = board_request(&board, protocol::INBOX_SNAPSHOT, serde_json::Value::Null);
        let inbox_value = inbox.result.unwrap()["value"].clone();
        assert_eq!(inbox_value["items"][0]["kind"], "PENDING_HIGH_RISK_ACTION");
        let approval_id = inbox_value["approvals"][0]["approvalId"]
            .as_str()
            .unwrap()
            .to_owned();
        let pending_epoch = inbox_value["approvals"][0]["leaseEpoch"].as_u64().unwrap();

        let stale = board_request(
            &board,
            protocol::WORKFLOW_DECIDE_APPROVAL,
            json!({
                "approvalId": approval_id,
                "approve": true,
                "leaseEpoch": lease_epoch,
                "idempotencyKey": "approval-decision-stale",
                "now": super::now_millis()
            }),
        );
        assert_eq!(stale.error.unwrap().code, "ERR_STALE_LEASE");

        let approved = board_request(
            &board,
            protocol::WORKFLOW_DECIDE_APPROVAL,
            json!({
                "approvalId": approval_id,
                "approve": true,
                "leaseEpoch": pending_epoch,
                "idempotencyKey": "approval-decision-1",
                "now": super::now_millis()
            }),
        );
        assert!(approved.error.is_none(), "{:?}", approved.error);
        assert_eq!(
            approved.result.unwrap()["value"]["run"]["status"],
            "RUNNING"
        );

        let inbox = board_request(&board, protocol::INBOX_SNAPSHOT, serde_json::Value::Null);
        let inbox_value = inbox.result.unwrap()["value"].clone();
        assert!(inbox_value["approvals"].as_array().unwrap().is_empty());
        assert!(inbox_value["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rejected_approval_keeps_lease_when_worker_termination_fails() {
        let (_root, board) = board_fixture("approval-termination");
        let mut task = new_task("project");
        task.id = "task-approval-termination".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "worktree-approval-termination".into(),
                task_id: task.id.clone(),
                path: "/tmp/approval-termination-worktree".into(),
                branch: "approval-termination".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        let dispatch = board_request(
            &board,
            protocol::WORKFLOW_DISPATCH,
            json!({
                "dispatch": {
                    "issueId": "issue-approval-termination",
                    "taskId": task.id,
                    "worktreeId": "worktree-approval-termination",
                    "daemonInstanceId": "daemon-test",
                    "now": super::now_millis()
                }
            }),
        );
        assert!(dispatch.error.is_none(), "{:?}", dispatch.error);
        let dispatch_value = dispatch.result.unwrap()["value"].clone();
        let lease_epoch = dispatch_value["lease"]["leaseEpoch"].as_u64().unwrap();
        let run_id = dispatch_value["run"]["id"].as_str().unwrap().to_owned();
        let requested = board_request(
            &board,
            protocol::WORKFLOW_REQUEST_APPROVAL,
            json!({
                "runId": run_id,
                "actionType": "git_push",
                "command": "git push origin feat/pr3",
                "leaseEpoch": lease_epoch,
                "idempotencyKey": "approval-termination-request",
                "now": super::now_millis()
            }),
        );
        assert!(requested.error.is_none(), "{:?}", requested.error);
        let inbox = board.inbox_snapshot().unwrap();
        let pending = inbox.approvals.first().expect("pending approval");
        let approval_id = pending.approval_id.clone();
        let pending_epoch = pending.lease_epoch;

        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
        let worker = std::sync::Arc::new(std::sync::Mutex::new(child));
        let poisoned = std::sync::Arc::clone(&worker);
        let _ = std::thread::spawn(move || {
            let _guard = poisoned.lock().expect("lock worker to poison it");
            panic!("poison worker mutex");
        })
        .join();
        let worker_key = format!("{run_id}:0:{pending_epoch}:CODER");
        board.register_worker(worker_key.clone(), worker);

        let decision = |key: &str| {
            board_request(
                &board,
                protocol::WORKFLOW_DECIDE_APPROVAL,
                json!({
                    "approvalId": approval_id,
                    "approve": false,
                    "leaseEpoch": pending_epoch,
                    "idempotencyKey": key,
                    "now": super::now_millis()
                }),
            )
        };
        let failed = decision("approval-termination-reject");
        let error = failed.error.expect("termination failure must fail");
        assert_eq!(error.code, "WORKER_TERMINATION_FAILED");
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease("worktree-approval-termination", &run_id, pending_epoch, 0)
            .expect("lease must remain while the old worker is not terminated");
        board.unregister_worker(&worker_key);
        let retried = decision("approval-termination-reject");
        assert!(retried.error.is_none(), "{:?}", retried.error);
        assert!(
            board
                .repository
                .lock()
                .unwrap()
                .assert_worktree_lease("worktree-approval-termination", &run_id, pending_epoch, 0)
                .is_err()
        );
    }

    #[test]
    fn runtime_status_routes_round_trip_and_orchestrator_plans() {
        let (_root, board) = board_fixture("runtime-routes");
        let initial = board_request(&board, protocol::RUNTIME_STATUS, json!({}));
        assert!(initial.error.is_none(), "{:?}", initial.error);
        let initial = initial.result.unwrap();
        assert_eq!(initial["kind"], "RuntimeStatus");
        assert_eq!(initial["value"]["activeWorkers"], 0);
        let reported = board_request(
            &board,
            protocol::RUNTIME_REPORT_RATE_LIMIT,
            json!({ "provider": "codex", "httpStatus": 429, "reason": "429 too many requests" }),
        );
        assert!(reported.error.is_none(), "{:?}", reported.error);
        assert_eq!(reported.result.unwrap()["kind"], "ProviderRateLimit");
        let listed = board_request(&board, protocol::RUNTIME_STATUS, json!({}));
        let listed = listed.result.unwrap();
        assert_eq!(listed["value"]["rateLimits"][0]["state"], "RATE_LIMITED");
        assert_eq!(listed["value"]["rateLimits"][0]["provider"], "codex");
        let cleared = board_request(
            &board,
            protocol::RUNTIME_CLEAR_RATE_LIMIT,
            json!({ "provider": "codex" }),
        );
        assert!(cleared.error.is_none(), "{:?}", cleared.error);
        assert_eq!(cleared.result.unwrap()["value"].as_bool(), Some(true));
        let plan = board_request(
            &board,
            protocol::ORCHESTRATOR_PLAN,
            json!({
                "input": "派发：修复登录页回归",
                "projects": [{ "id": "project-1", "name": "AgentTerm" }]
            }),
        );
        assert!(plan.error.is_none(), "{:?}", plan.error);
        let plan = plan.result.unwrap();
        assert_eq!(plan["kind"], "OrchestratorPlan");
        assert_eq!(plan["value"]["intent"], "DISPATCH_TASK");
        assert_eq!(plan["value"]["dispatch"]["projectId"], "project-1");
    }

    #[test]
    fn worker_slot_register_and_unregister_emit_runtime_changed() {
        let (_root, board) = board_fixture("runtime-worker-broadcast");
        let events = board.subscribe();
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping", "-n", "20", "127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 20"]);
            command
        };
        let child = std::sync::Arc::new(std::sync::Mutex::new(
            crate::process::ManagedChild::spawn(&mut command).unwrap(),
        ));
        let key = "run-broadcast:loop-1:epoch-1:coder".to_owned();
        board.register_worker(key.clone(), std::sync::Arc::clone(&child));
        let registered = events.try_iter().collect::<Vec<_>>();
        let runtime = registered
            .iter()
            .find(|event| event.method == protocol::RUNTIME_CHANGED)
            .expect("register must emit runtime_changed");
        assert!(runtime.params["seq"].as_u64().unwrap() >= 1);
        assert_eq!(board.runtime_status().unwrap().active_workers, 1);

        board.unregister_worker(&key);
        let unregistered = events.try_iter().collect::<Vec<_>>();
        assert!(
            unregistered
                .iter()
                .any(|event| event.method == protocol::RUNTIME_CHANGED),
            "unregister must emit runtime_changed"
        );
        assert_eq!(board.runtime_status().unwrap().active_workers, 0);

        board.unregister_worker(&key);
        assert!(
            events.try_iter().next().is_none(),
            "no event for a missing worker"
        );
        if let Ok(mut child) = child.lock() {
            let _ = child.terminate();
        }
        board.shutdown();
    }

    #[test]
    fn approved_approval_pauses_and_does_not_spawn_second_worker_when_termination_fails() {
        let root = std::env::temp_dir().join(format!(
            "agenttermd-approved-termination-{}-{}",
            std::process::id(),
            super::now_millis()
        ));
        fs::create_dir_all(root.join("worktree")).unwrap();
        let board = BoardService::open_for_test_with_runtime(
            &root.join("agentterm-board.sqlite3"),
            &root.join("agentterm-board-snapshot.json"),
            "daemon-test",
            true,
        )
        .unwrap();
        let mut task = new_task("project");
        task.id = "task-approved-termination".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "worktree-approved-termination".into(),
                task_id: task.id.clone(),
                path: root.join("worktree").to_string_lossy().into_owned(),
                branch: "approved-termination".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        let dispatch = board
            .repository
            .lock()
            .unwrap()
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: "issue-approved-termination".into(),
                task_id: task.id.clone(),
                worktree_id: "worktree-approved-termination".into(),
                daemon_instance_id: "daemon-test".into(),
                budgets: agentterm_core::automation::WorkflowBudgets::default(),
                child_pid: None,
                child_start_ts: None,
                now: super::now_millis(),
            })
            .unwrap();
        let run_id = dispatch.run.id.clone();
        let lease_epoch = dispatch.lease.lease_epoch;
        let requested = board_request(
            &board,
            protocol::WORKFLOW_REQUEST_APPROVAL,
            json!({
                "runId": run_id,
                "actionType": "git_push",
                "command": "git push origin feat/pr3",
                "leaseEpoch": lease_epoch,
                "idempotencyKey": "approved-termination-request",
                "now": super::now_millis()
            }),
        );
        assert!(requested.error.is_none(), "{:?}", requested.error);
        let inbox = board.inbox_snapshot().unwrap();
        let pending = inbox.approvals.first().expect("pending approval");
        let approval_id = pending.approval_id.clone();
        let pending_epoch = pending.lease_epoch;

        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
        let worker = std::sync::Arc::new(std::sync::Mutex::new(child));
        let poisoned = std::sync::Arc::clone(&worker);
        let _ = std::thread::spawn(move || {
            let _guard = poisoned.lock().expect("lock worker to poison it");
            panic!("poison worker mutex");
        })
        .join();
        let worker_key = format!("{run_id}:0:{pending_epoch}:CODER");
        board.register_worker(worker_key.clone(), worker);
        let workers_before = board.workers.lock().unwrap().len();

        let decided = board_request(
            &board,
            protocol::WORKFLOW_DECIDE_APPROVAL,
            json!({
                "approvalId": approval_id,
                "approve": true,
                "leaseEpoch": pending_epoch,
                "idempotencyKey": "approved-termination-approve",
                "now": super::now_millis()
            }),
        );
        let error = decided
            .error
            .expect("termination failure must fail the approval");
        assert_eq!(error.code, "WORKER_TERMINATION_FAILED");
        let workers = board.workers.lock().unwrap();
        assert_eq!(workers.len(), workers_before);
        assert!(workers.contains_key(&worker_key));
        assert!(
            workers
                .keys()
                .all(|key| key.starts_with(&format!("{run_id}:"))),
            "the approved path must not spawn a second worker while the old one is alive"
        );
        drop(workers);
        let snapshot = board
            .repository
            .lock()
            .unwrap()
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap();
        let run = snapshot
            .runs
            .iter()
            .find(|run| run.id == run_id)
            .expect("run remains");
        assert_eq!(run.status, WorkflowRunStatus::Paused);
        assert_eq!(
            run.pause_reason.as_deref(),
            Some("WORKER_TERMINATION_FAILED")
        );
        board.unregister_worker(&worker_key);
    }
    #[test]
    fn wall_clock_timeout_terminates_worker_and_releases_the_run() {
        let _env_lock = crate::workflow_runtime::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!(
            "agentterm-wall-timeout-{}-{}",
            std::process::id(),
            super::now_millis()
        ));
        let project = root.join("project");
        let data = root.join("data");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&data).unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&project)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.email", "agentterm@example.test"]);
        git(&["config", "user.name", "AgentTerm Test"]);
        fs::write(project.join("README.md"), "test\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "initial"]);

        let previous = ["AGENTTERM_CODER_BIN", "AGENTTERM_CODER_ARGS_JSON"]
            .map(|key| (key, std::env::var_os(key)));
        if cfg!(windows) {
            let script = root.join("slow.cmd");
            fs::write(&script, "@echo off\r\nping -n 30 127.0.0.1 >NUL\r\n").unwrap();
            unsafe {
                std::env::set_var("AGENTTERM_CODER_BIN", &script);
                std::env::set_var("AGENTTERM_CODER_ARGS_JSON", "[]");
            }
        } else {
            unsafe {
                std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
                std::env::set_var("AGENTTERM_CODER_ARGS_JSON", r#"["-c","sleep 30"]"#);
            }
        }
        let board = BoardService::open(
            &data.join("board.sqlite3"),
            &data.join("snapshot.json"),
            "daemon-wall-timeout",
        )
        .unwrap();
        let mut task = new_task(&project.canonicalize().unwrap().to_string_lossy());
        task.id = "task-wall".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "worktree-wall".into(),
                task_id: task.id.clone(),
                path: project
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                branch: "wall-timeout".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        let dispatch = board
            .dispatch_workflow(agentterm_core::automation::WorkflowDispatch {
                run_id: String::new(),
                issue_id: task.id.clone(),
                task_id: task.id.clone(),
                worktree_id: "worktree-wall".into(),
                daemon_instance_id: "daemon-wall-timeout".into(),
                budgets: agentterm_core::automation::WorkflowBudgets {
                    max_wall_secs: 1,
                    ..Default::default()
                },
                child_pid: None,
                child_start_ts: None,
                now: super::now_millis(),
            })
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let snapshot = board
                .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
                .unwrap();
            if snapshot.runs.first().is_some_and(|run| {
                run.status == agentterm_core::automation::WorkflowRunStatus::Paused
                    && run.pause_reason.as_deref() == Some("MAX_WALL_SECS")
            }) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{snapshot:?}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            board
                .assert_worktree_lease(
                    "worktree-wall".into(),
                    dispatch.run.id,
                    dispatch.lease.lease_epoch,
                )
                .is_err()
        );
        board.shutdown();
        for (key, value) in previous {
            unsafe {
                if let Some(value) = value {
                    std::env::set_var(key, value);
                } else {
                    std::env::remove_var(key);
                }
            }
        }
    }

    #[test]
    fn writer_survives_panics_and_drops_slow_subscribers() {
        let (_root, board) = board_fixture("writer-panic");
        let error = board
            .execute::<()>(
                None,
                super::ChangeKind::None,
                |_| Vec::new(),
                |_| panic!("simulated writer panic"),
            )
            .unwrap_err();
        assert_eq!(error.code, "INTERNAL");
        board.snapshot().unwrap();

        let subscribers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        subscribers.lock().unwrap().push(sender);
        super::broadcast(&subscribers, protocol::board_changed_seq(1, 1));
        super::broadcast(&subscribers, protocol::board_changed_seq(2, 2));
        assert!(subscribers.lock().unwrap().is_empty());
        drop(receiver);
    }

    fn board_snapshot(response: RpcResponse) -> BoardSnapshot {
        let response_error = response.error;
        assert!(response_error.is_none(), "{response_error:?}");
        let result = response.result.unwrap();
        assert_eq!(result["kind"], "Board");
        serde_json::from_value(result["value"].clone()).unwrap()
    }

    fn workflow_graph(current_node_id: &str) -> WorkflowGraph {
        WorkflowGraph {
            id: "graph-rpc".into(),
            project_id: "project".into(),
            task_id: "task-1".into(),
            worktree_id: "w1".into(),
            owner_session_id: "session-1".into(),
            current_node_id: current_node_id.into(),
            nodes: vec![
                WorkflowNode {
                    id: "coder".into(),
                    kind: WorkflowNodeKind::Bot,
                    role: WorkflowRole::Coder,
                    project_id: "project".into(),
                    task_id: "task-1".into(),
                    worktree_id: "w1".into(),
                    session_id: "session-1".into(),
                },
                WorkflowNode {
                    id: "reviewer".into(),
                    kind: WorkflowNodeKind::Bot,
                    role: WorkflowRole::Reviewer,
                    project_id: "project".into(),
                    task_id: "task-1".into(),
                    worktree_id: "w1".into(),
                    session_id: "session-2".into(),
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
                    id: "merge".into(),
                    from_node_id: "reviewer".into(),
                    to_node_id: "coder".into(),
                    edge_type: WorkflowEdgeType::Merge,
                    direction_permission: DirectionPermission::HumanGate,
                    requires_human_approval: true,
                    authorized: true,
                },
            ],
        }
    }

    #[test]
    fn workflow_rpc_cas_events_and_human_gate_use_stable_errors() {
        let (_root, board) = board_fixture("workflow-rpc");
        let mut task = new_task("project");
        task.id = "task-1".into();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: "w1".into(),
                task_id: "task-1".into(),
                path: "/tmp/workflow-w1".into(),
                branch: "workflow".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        board.revision.store(2, std::sync::atomic::Ordering::SeqCst);
        let events = board.subscribe();
        let binding = |session_id: &str, expected_revision: u64| {
            json!({
                "projectId": "project",
                "taskId": "task-1",
                "worktreeId": "w1",
                "sessionId": session_id,
                "expectedRevision": expected_revision
            })
        };
        let upsert = board_request(
            &board,
            protocol::WORKFLOW_UPSERT,
            json!({
                "binding": binding("session-1", 2),
                "graph": workflow_graph("coder")
            }),
        );
        assert!(upsert.error.is_none(), "{:?}", upsert.error);
        assert_eq!(upsert.result.as_ref().unwrap()["kind"], "Workflow");
        let event = events.try_recv().unwrap();
        assert_eq!(event.method, protocol::WORKFLOW_CHANGED);
        assert_eq!(event.params["revision"], 3);
        let resync = events.try_recv().unwrap();
        assert_eq!(resync.method, protocol::BOARD_CHANGED);
        assert_eq!(resync.params["revision"], 3);

        let advance = board_request(
            &board,
            protocol::WORKFLOW_ADVANCE,
            json!({
                "binding": binding("session-1", 3),
                "graphId": "graph-rpc",
                "edgeId": "review"
            }),
        );
        assert!(advance.error.is_none());
        let stale = board_request(
            &board,
            protocol::WORKFLOW_ADVANCE,
            json!({
                "binding": binding("session-1", 3),
                "graphId": "graph-rpc",
                "edgeId": "review"
            }),
        );
        assert_eq!(stale.error.unwrap().code, "STALE_REVISION");

        let mut merge_graph = workflow_graph("reviewer");
        merge_graph.id = "graph-merge".into();
        let upsert_merge = board_request(
            &board,
            protocol::WORKFLOW_UPSERT,
            json!({
                "binding": binding("session-1", 4),
                "graph": merge_graph
            }),
        );
        assert!(upsert_merge.error.is_none());
        let human_gate = board_request(
            &board,
            protocol::WORKFLOW_ADVANCE,
            json!({
                "binding": binding("session-2", 5),
                "graphId": "graph-merge",
                "edgeId": "merge"
            }),
        );
        assert_eq!(human_gate.error.unwrap().code, "HUMAN_APPROVAL_REQUIRED");
    }

    fn new_task(project_id: &str) -> BoardTask {
        BoardTask {
            id: "task-project-id".into(),
            project_id: project_id.into(),
            title: "项目路径校验".into(),
            status: BoardStatus::Todo,
            max_review_rounds: 1,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn board_task_create_rejects_empty_or_parent_project_id() {
        let (_root, board) = board_fixture("task-project-id");
        for project_id in ["", "   ", "..", "../outside", "project/../outside"] {
            let response = board_request(
                &board,
                protocol::BOARD_TASK_CREATE,
                json!({ "task": new_task(project_id) }),
            );
            assert_eq!(
                response.error.expect("invalid project id must fail").code,
                "INVALID_PARAMS",
                "project_id={project_id:?}"
            );
        }
        assert!(board.snapshot().unwrap().tasks.is_empty());
    }

    #[test]
    fn worktree_link_check_accepts_plain_descendants_below_project_root() {
        let project = temp_board_project("worktree-plain-descendant");
        fs::create_dir_all(project.join("worktrees").join("feature")).unwrap();
        assert!(
            super::path_has_no_links(&project, std::path::Path::new("worktrees/feature")).unwrap()
        );
    }

    #[cfg(unix)]
    #[test]
    fn worktree_link_check_ignores_project_ancestors_and_rejects_linked_children() {
        use std::os::unix::fs::symlink;

        let base = temp_board_project("worktree-link-boundary");
        let outside = temp_board_project("worktree-link-outside");
        let project_under_link = base.join("linked-ancestor");
        symlink(&outside, &project_under_link).unwrap();
        fs::create_dir_all(project_under_link.join("child")).unwrap();
        assert!(
            super::path_has_no_links(&project_under_link, std::path::Path::new("child")).unwrap()
        );

        let project = base.join("plain-project");
        fs::create_dir_all(&project).unwrap();
        symlink(&outside, project.join("linked-child")).unwrap();
        assert!(!super::path_has_no_links(&project, std::path::Path::new("linked-child")).unwrap());
    }

    #[test]
    fn board_rpc_runs_the_complete_state_machine_and_maps_stable_errors() {
        let (root, board) = board_fixture("state-machine");
        let project_root = root.canonicalize().unwrap();
        let task = BoardTask {
            id: "task-1".into(),
            project_id: project_root.to_string_lossy().into_owned(),
            title: "完整评审闭环".into(),
            status: BoardStatus::Done,
            max_review_rounds: 2,
            review_round: 2,
            human_approved: true,
            active_attempt_id: Some("forged".into()),
            writer_lease_id: Some("forged".into()),
            created_at: 1,
            updated_at: 1,
        };

        let stale = board_request(
            &board,
            protocol::BOARD_TASK_CREATE,
            json!({ "task": task, "expectedRevision": 99 }),
        );
        assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
        let created = board_snapshot(board_request(
            &board,
            protocol::BOARD_TASK_CREATE,
            json!({ "task": task }),
        ));
        assert_eq!(created.tasks[0].status, BoardStatus::Todo);
        assert_eq!(created.tasks[0].review_round, 0);
        assert!(!created.tasks[0].human_approved);
        assert_eq!(created.tasks[0].active_attempt_id, None);
        assert_eq!(created.tasks[0].writer_lease_id, None);

        let relative = board_request(
            &board,
            protocol::BOARD_WORKTREE_ATTACH,
            json!({
                "worktree": WorktreeRecord {
                    id: "bad".into(),
                    task_id: "task-1".into(),
                    path: "worktree".into(),
                    branch: "bad".into(),
                    writer_lease_id: None,
                    archived: false,
                }
            }),
        );
        assert_eq!(relative.error.unwrap().code, "INVALID_PARAMS");

        let worktree_path = root.join("worktree").canonicalize().unwrap();
        board_snapshot(board_request(
            &board,
            protocol::BOARD_WORKTREE_ATTACH,
            json!({
                "worktree": WorktreeRecord {
                    id: "worktree-1".into(),
                    task_id: "task-1".into(),
                    path: worktree_path.to_string_lossy().into_owned(),
                    branch: "review-loop".into(),
                    writer_lease_id: Some("forged".into()),
                    archived: true,
                }
            }),
        ));
        let outside = temp_board_project("outside-project");
        let cross_project = board_request(
            &board,
            protocol::BOARD_WORKTREE_ATTACH,
            json!({
                "worktree": WorktreeRecord {
                    id: "outside".into(),
                    task_id: "task-1".into(),
                    path: outside.to_string_lossy().into_owned(),
                    branch: "outside".into(),
                    writer_lease_id: None,
                    archived: false,
                }
            }),
        );
        assert_eq!(cross_project.error.unwrap().code, "INVALID_PARAMS");
        board_snapshot(board_request(
            &board,
            protocol::BOARD_LEASE_ACQUIRE,
            json!({ "worktreeId": "worktree-1", "leaseId": "lease-1" }),
        ));
        let conflict = board_request(
            &board,
            protocol::BOARD_LEASE_ACQUIRE,
            json!({ "worktreeId": "worktree-1", "leaseId": "lease-2" }),
        );
        assert_eq!(conflict.error.unwrap().code, "CONFLICT");

        let coder = |id: &str| AttemptRecord {
            id: id.into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            role: AttemptRole::Coder,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "编码自测".into(),
            started_at: 1,
            ended_at: None,
        };
        board_snapshot(board_request(
            &board,
            protocol::BOARD_ATTEMPT_START,
            json!({ "attempt": coder("coder-1"), "leaseId": "lease-1" }),
        ));
        board_snapshot(board_request(
            &board,
            protocol::BOARD_STEER,
            json!({
                "input": {
                    "taskId": "task-1",
                    "worktreeId": "worktree-1",
                    "attemptId": "coder-1",
                    "leaseId": "lease-1",
                    "instruction": "补边界测试"
                }
            }),
        ));

        let reviewer = |id: &str| AttemptRecord {
            id: id.into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            role: AttemptRole::Reviewer,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "异构评审".into(),
            started_at: 1,
            ended_at: None,
        };
        let first_reviewer = reviewer("reviewer-1");
        board_snapshot(board_request(
            &board,
            protocol::BOARD_ATTEMPT_START,
            json!({ "attempt": first_reviewer, "leaseId": null }),
        ));
        board_snapshot(board_request(
            &board,
            protocol::BOARD_COMMENT_ADD,
            json!({
                "comment": ReviewComment {
                    id: None,
                    task_id: "task-1".into(),
                    worktree_id: "worktree-1".into(),
                    attempt_id: Some(first_reviewer.id.clone()),
                    file_path: "src/lib.rs".into(),
                    line: 8,
                    side: "new".into(),
                    body: "请补测试".into(),
                    author_role: AttemptRole::Reviewer,
                    created_at: 1,
                }
            }),
        ));
        let after_reject = board_snapshot(board_request(
            &board,
            protocol::BOARD_REVIEWER_DECISION,
            json!({
                "input": {
                    "taskId": "task-1",
                    "passed": false,
                    "summary": "第一轮打回"
                }
            }),
        ));
        assert_eq!(after_reject.tasks[0].status, BoardStatus::InProgress);
        assert_eq!(after_reject.tasks[0].review_round, 1);

        board_snapshot(board_request(
            &board,
            protocol::BOARD_ATTEMPT_START,
            json!({ "attempt": coder("coder-2"), "leaseId": "lease-1" }),
        ));
        let second_reviewer = reviewer("reviewer-2");
        board_snapshot(board_request(
            &board,
            protocol::BOARD_ATTEMPT_START,
            json!({ "attempt": second_reviewer, "leaseId": null }),
        ));
        let blocked = board_snapshot(board_request(
            &board,
            protocol::BOARD_REVIEWER_DECISION,
            json!({
                "input": {
                    "taskId": "task-1",
                    "passed": false,
                    "summary": "达到轮次上限"
                }
            }),
        ));
        assert_eq!(blocked.tasks[0].status, BoardStatus::Blocked);
        assert_eq!(blocked.tasks[0].review_round, 2);

        let done = board_snapshot(board_request(
            &board,
            protocol::BOARD_HUMAN_FINALIZE,
            json!({ "taskId": "task-1" }),
        ));
        assert_eq!(done.tasks[0].status, BoardStatus::Done);
        assert!(done.tasks[0].human_approved);
        assert_eq!(done.review_comments.len(), 1);
        assert!(done.task_events.iter().any(|event| event.kind == "Steer"));
        assert!(
            done.task_events
                .iter()
                .any(|event| event.kind == "HumanApproval")
        );
    }

    #[test]
    fn board_changed_events_are_emitted_after_successful_mutations_only() {
        let (_root, board) = board_fixture("events");
        let events = board.subscribe();
        let invalid = board_request(
            &board,
            protocol::BOARD_LEASE_ACQUIRE,
            json!({ "worktreeId": "missing", "leaseId": "lease" }),
        );
        assert!(invalid.error.is_some());
        assert!(events.try_recv().is_err());

        let task = BoardTask {
            id: "task-event".into(),
            project_id: "project".into(),
            title: "事件".into(),
            status: BoardStatus::Todo,
            max_review_rounds: 1,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 1,
            updated_at: 1,
        };
        board_snapshot(board_request(
            &board,
            protocol::BOARD_TASK_CREATE,
            json!({ "task": task }),
        ));
        let event = events.try_recv().unwrap();
        assert_eq!(event.method, protocol::BOARD_CHANGED);
        assert_eq!(event.params["revision"], 1);
        assert_eq!(board.snapshot().unwrap().tasks.len(), 1);
    }

    #[test]
    fn mobile_permission_response_updates_the_same_session_state() {
        let state = new_state();
        state.lock().unwrap().sessions.push(SessionSnapshot {
            id: "s1".into(),
            project_id: None,
            tool_id: "codex".into(),
            title: None,
            state: SessionState::WaitingApproval,
            revision: 3,
        });
        add_approval(
            &state,
            ApprovalRequest {
                request_id: "a1".into(),
                session_id: "s1".into(),
                prompt: "确认".into(),
                options: vec![ApprovalOption {
                    id: "allow".into(),
                    label: "允许".into(),
                }],
                revision: 3,
            },
        )
        .unwrap();
        let response = handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "r1".into(),
                method: "acp/permissionRespond".into(),
                params: serde_json::json!({ "sessionId": "s1", "requestId": "a1", "optionId": "allow", "expectedRevision": 3 }),
            },
            &state,
            None,
            "daemon-test",
        );
        assert!(response.error.is_none());
        assert!(state.lock().unwrap().approvals.is_empty());
        assert_eq!(
            state.lock().unwrap().approval_responses[0]
                .session_id
                .as_deref(),
            Some("s1")
        );
        assert_eq!(
            state.lock().unwrap().sessions[0].state,
            SessionState::Running
        );
    }

    #[test]
    fn lan_host_requires_an_explicit_user_switch() {
        let response = handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "r1".into(),
                method: "host/register".into(),
                params: serde_json::json!({ "id": "host-1", "name": "LAN", "address": "192.168.1.4:0", "transport": "lan" }),
            },
            &new_state(),
            None,
            "daemon-test",
        );
        assert_eq!(response.error.unwrap().code, "HOST_DISABLED");
    }

    #[test]
    fn closing_and_reopening_a_client_keeps_the_daemon_session_snapshot() {
        let state = new_state();
        let register = RpcRequest {
            jsonrpc: "2.0".into(),
            id: "register".into(),
            method: "session/register".into(),
            params: serde_json::json!({ "id": "s-reconnect", "toolId": "codex", "title": "持续会话" }),
        };
        assert!(
            handle_with_board(register, &state, None, "daemon-test")
                .error
                .is_none()
        );
        let reopened = handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "list".into(),
                method: "session/list".into(),
                params: serde_json::Value::Null,
            },
            &state,
            None,
            "daemon-test",
        );
        let result = reopened.result.unwrap();
        let sessions = result.get("value").unwrap().as_array().unwrap();
        assert_eq!(
            sessions[0].get("id").and_then(serde_json::Value::as_str),
            Some("s-reconnect")
        );
    }
}
