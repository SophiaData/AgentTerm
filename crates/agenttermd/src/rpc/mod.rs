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
    #[serde(default)]
    pub approval_revisions: HashMap<String, u64>,
    pub hosts: Vec<Host>,
    #[serde(skip)]
    pub mobile_pairing: Option<([u8; 32], std::time::Instant)>,
    #[serde(skip)]
    pub(crate) remote_pairing: Option<remote::Grant>,
    #[serde(skip)]
    pub remote_enabled: bool,
    #[serde(skip)]
    pub mobile_endpoint: Option<String>,
    /// Opt-in daemon-managed direct PTY service. It is intentionally
    /// in-memory only and never persisted with control metadata.
    #[serde(skip)]
    pub(crate) background_pty: Option<Arc<crate::background_pty::BackgroundPtyService>>,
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
    Verifier,
    Reviewer,
}

impl WorkerRole {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Coder => "coder",
            Self::Verifier => "verifier",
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
    pub(crate) daemon_instance_id: String,
    legacy_path: std::path::PathBuf,
    main_ledger_path: std::path::PathBuf,
    writer: Mutex<Option<SyncSender<BoardWriteJob>>>,
    writer_thread: Mutex<Option<thread::JoinHandle<()>>>,
    revision: Arc<AtomicU64>,
    sequence: Arc<AtomicU64>,
    bot_comm_sequence: Arc<AtomicU64>,
    subscribers: Arc<Mutex<Vec<SyncSender<RpcEvent>>>>,
    heartbeat_stop: Arc<AtomicBool>,
    heartbeat_thread: Mutex<Option<thread::JoinHandle<()>>>,
    workflow_owner_id: String,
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

mod background_pty;
mod board;
mod control;
mod dispatch;
pub(crate) mod remote;
mod tasks;
mod workflow_ledger;
mod worktrees;
pub(crate) use background_pty::WebsocketPtyStreams;
use board::broadcast;
pub use control::{add_approval, handle_mobile_request, stopping, sync_approval};
pub use dispatch::*;
use worktrees::*;
