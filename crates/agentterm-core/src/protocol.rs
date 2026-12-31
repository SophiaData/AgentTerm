use serde::{Deserialize, Serialize};

use crate::automation::{
    ApprovalAction, ApprovalDecisionResult, ApprovalRequestResult, BotComm, BotCommPolicy,
    BotCommsSnapshot, InboxSnapshot, OrchestratorPlan, ParallelWorkflowResult, ProviderRateLimit,
    QueuedWorkflow, RuntimeStatus, ThreadHandoff, ThreadHandoffList, WorkflowDispatchResult,
    WorkflowInterjectResult, WorkflowTransitionResult,
};
use crate::model::{ApprovalRequest, ApprovalResponse, Capabilities, Host, SessionSnapshot};
use crate::repository::BoardSnapshot;
use crate::workflow::WorkflowSnapshot;

/// Protocol version both the daemon and the desktop client speak. Reported in
/// `capabilities` and `/healthz` and compared by the shell's compatibility
/// banner (`EXPECTED_DAEMON_PROTOCOL_VERSION` on the TypeScript side).
pub const PROTOCOL_VERSION: u32 = 1;

pub const BOARD_SNAPSHOT: &str = "board/snapshot";
pub const BOARD_TASK_CREATE: &str = "board/taskCreate";
pub const BOARD_TASK_IMPORT: &str = "board/taskImport";
pub const BOARD_TASK_ASSIGNMENT: &str = "board/taskAssignment";
pub const BOARD_WORKTREE_ATTACH: &str = "board/worktreeAttach";
pub const BOARD_LEASE_ACQUIRE: &str = "board/leaseAcquire";
pub const BOARD_LEASE_RELEASE: &str = "board/leaseRelease";
pub const BOARD_ATTEMPT_START: &str = "board/attemptStart";
pub const BOARD_STEER: &str = "board/steer";
pub const BOARD_COMMENT_ADD: &str = "board/commentAdd";
pub const BOARD_REVIEWER_DECISION: &str = "board/reviewerDecision";
pub const BOARD_HUMAN_FINALIZE: &str = "board/humanFinalize";
pub const BOARD_APPEND_EVENT: &str = "board/appendEvent";
pub const BOARD_EXPORT_JSON: &str = "board/exportJson";
pub const BOARD_MIGRATE_LEGACY: &str = "board/migrateLegacy";
pub const BOARD_CHANGED: &str = "board/changed";
pub const WORKFLOW_SNAPSHOT: &str = "workflow/snapshot";
pub const WORKFLOW_UPSERT: &str = "workflow/upsert";
pub const WORKFLOW_ADVANCE: &str = "workflow/advance";
pub const WORKFLOW_CHANGED: &str = "workflow/changed";
pub const WORKFLOW_DISPATCH: &str = "workflow.dispatch";
pub const WORKFLOW_PARALLEL_DISPATCH: &str = "workflow.parallel_dispatch";
pub const WORKFLOW_PARALLEL_ABANDON: &str = "workflow.parallel_abandon";
pub const WORKFLOW_QUEUE: &str = "workflow.queue";
pub const WORKFLOW_ENQUEUE: &str = "workflow.enqueue";
pub const WORKFLOW_PROMOTE: &str = "workflow.promote";
pub const WORKFLOW_CANCEL_QUEUED: &str = "workflow.cancel_queued";
pub const WORKFLOW_SET_COMM_POLICY: &str = "workflow.set_comm_policy";
pub const WORKFLOW_REQUEST_APPROVAL: &str = "workflow.request_approval";
pub const WORKFLOW_DECIDE_APPROVAL: &str = "workflow.decide_approval";
pub const WORKFLOW_INTERJECT: &str = "workflow.interject";
/// Pauses a running workflow with the caller's current lease epoch. Used by the
/// scheduler to stop a run it dispatched when the local run was cancelled.
pub const WORKFLOW_PAUSE: &str = "workflow.pause";
pub const WORKFLOW_RESUME: &str = "workflow.resume";
pub const INBOX_SNAPSHOT: &str = "inbox.snapshot";
pub const INBOX_CHANGED: &str = "inbox/changed";
pub const BOT_COMMS_LIST: &str = "bot_comms.list";
pub const BOT_COMMS_APPENDED: &str = "bot_comms/appended";
pub const RUNTIME_STATUS: &str = "runtime.status";
pub const RUNTIME_CHANGED: &str = "runtime/changed";
pub const RUNTIME_REPORT_RATE_LIMIT: &str = "runtime.report_rate_limit";
pub const RUNTIME_CLEAR_RATE_LIMIT: &str = "runtime.clear_rate_limit";
/// Local desktop-only main-task capacity read and revision-checked update.
/// These methods intentionally stay outside the remote/mobile allowlists.
pub const MAIN_TASK_CAPACITY: &str = "mainTask.capacity";
pub const MAIN_TASK_SET_CAPACITY: &str = "mainTask.setCapacity";
pub const THREAD_HANDOFF: &str = "thread.handoff";
pub const THREAD_HANDOFF_LIST: &str = "thread.handoff_list";
pub const ORCHESTRATOR_PLAN: &str = "orchestrator.plan";
pub const BACKGROUND_PTY_START: &str = "pty/start";
pub const BACKGROUND_PTY_LIST: &str = "pty/list";
pub const BACKGROUND_PTY_SNAPSHOT: &str = "pty/snapshot";
pub const BACKGROUND_PTY_ATTACH: &str = "pty/attach";
pub const BACKGROUND_PTY_INPUT: &str = "pty/input";
pub const BACKGROUND_PTY_RESIZE: &str = "pty/resize";
pub const BACKGROUND_PTY_STOP: &str = "pty/stop";
pub const BACKGROUND_PTY_BLOCK_INPUT: &str = "pty/blockInput";
pub const BACKGROUND_PTY_FORGET: &str = "pty/forget";
pub const BACKGROUND_PTY_SUBSCRIBE: &str = "pty/subscribe";
pub const BACKGROUND_PTY_UNSUBSCRIBE: &str = "pty/unsubscribe";
pub const BACKGROUND_PTY_OUTPUT: &str = "pty/output";
pub const BACKGROUND_PTY_EXIT: &str = "pty/exit";

/// Feature names that are not RPC method names. A client checks these in the
/// `capabilities` features list (or the `/healthz` features) before relying
/// on behaviour an older daemon does not implement, instead of silently
/// degrading:
/// * `bot_comms.list.runFilters`: `runStatus` and `runLimit` on the query.
/// * `bot_comms.list.worktreeScope`: `worktreeId` on the query.
/// * `workflow.retainedLeases`: `leases` on the snapshot and the
///   retained-lease `workflow.pause` retry.
pub const FEATURE_BOT_COMMS_RUN_FILTERS: &str = "bot_comms.list.runFilters";
pub const FEATURE_BOT_COMMS_WORKTREE_SCOPE: &str = "bot_comms.list.worktreeScope";
pub const FEATURE_WORKFLOW_RETAINED_LEASES: &str = "workflow.retainedLeases";
/// Daemon-managed direct PTY sessions are opt-in and default off. The feature
/// only appears in capabilities when the daemon has the in-memory service.
pub const FEATURE_BACKGROUND_PTY: &str = "pty/direct";
/// `pty/start` accepts the optional `scheduleToken` field and injects it into
/// the child through the fixed scheduler environment variable.
pub const FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN: &str = "pty/scheduleToken";
/// The daemon exposes the local main-task capacity read / CAS update methods.
pub const FEATURE_MAIN_TASK_CAPACITY: &str = "mainTask.capacity";

/// Error code for `RepositoryError::StaleLease` (missing, mismatched or expired
/// worktree lease). `workflow.pause` matches on this exact code before taking
/// the expired-lease retry path, so the RPC mapping and that caller share it.
pub const ERR_STALE_LEASE: &str = "ERR_STALE_LEASE";
/// Error code for a Worker that could not be reliably terminated. The lease
/// is kept, so the caller must pause with the retained lease instead of
/// releasing the worktree to a second writer.
pub const ERR_WORKER_TERMINATION_FAILED: &str = "WORKER_TERMINATION_FAILED";
/// Error code for a concurrency / size limit rejection that is not retryable
/// without changing the request (for example the global active-worker limit).
pub const ERR_LIMIT_EXCEEDED: &str = "LIMIT_EXCEEDED";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcEvent {
    pub jsonrpc: String,
    pub method: String,
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value")]
pub enum RpcResult {
    Hello(Capabilities),
    Capabilities(Capabilities),
    Sessions(Vec<SessionSnapshot>),
    Hosts(Vec<Host>),
    MobilePairing(String),
    RemotePairing(String),
    RemotePreview {
        task: RemoteTask,
        dispatch: Box<crate::automation::WorkflowDispatch>,
    },
    RemoteTask(Option<RemoteTask>),
    MobileEndpoint(Option<String>),
    MobileStatus(MobileStatus),
    Approval(ApprovalResponse),
    Approvals(Vec<ApprovalRequest>),
    ApprovalResponses(Vec<ApprovalResponse>),
    Board(BoardSnapshot),
    BoardExport(String),
    Workflow(WorkflowSnapshot),
    WorkflowDispatch(WorkflowDispatchResult),
    WorkflowParallelDispatch(ParallelWorkflowResult),
    WorkflowQueue(Vec<QueuedWorkflow>),
    WorkflowInterject(WorkflowInterjectResult),
    WorkflowPaused(WorkflowTransitionResult),
    ApprovalAction(ApprovalAction),
    ApprovalRequest(ApprovalRequestResult),
    ApprovalDecision(ApprovalDecisionResult),
    Inbox(InboxSnapshot),
    BotComms(BotCommsSnapshot),
    BotComm(BotComm),
    BotCommPolicy(BotCommPolicy),
    RuntimeStatus(RuntimeStatus),
    ProviderRateLimit(ProviderRateLimit),
    RateLimitCleared(bool),
    MainTaskCapacity(MainTaskCapacity),
    ThreadHandoff(ThreadHandoff),
    ThreadHandoffList(ThreadHandoffList),
    OrchestratorPlan(OrchestratorPlan),
    BackgroundPtySessions(Vec<BackgroundPtySession>),
    BackgroundPtySession(BackgroundPtySession),
    BackgroundPtySnapshot(BackgroundPtySnapshot),
    BackgroundPtyAttachment(BackgroundPtyAttachment),
    BackgroundPtySubscription(BackgroundPtySubscription),
    BackgroundPtyInput(BackgroundPtyInputResult),
    Empty,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundPtyState {
    Running,
    Exited,
    StopFailed,
}

/// Daemon-owned direct PTY session metadata. Sessions live only in daemon
/// memory; a restarted daemon never treats persisted `Running` metadata as a
/// live process.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPtySession {
    pub session_id: String,
    pub state: BackgroundPtyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub rows: u16,
    pub cols: u16,
    pub offset: u64,
    pub replay_start_offset: u64,
    pub replay_bytes: usize,
    pub input_blocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_error: Option<String>,
    pub created_at_ms: u64,
}

/// Bounded replay bytes encoded as base64 so arbitrary PTY bytes survive the
/// JSON transport. `offset` counts every byte ever emitted, even after the
/// replay window trims its oldest bytes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPtySnapshot {
    pub session: BackgroundPtySession,
    pub output_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPtyAttachment {
    pub session: BackgroundPtySession,
    pub output_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_offset: Option<u64>,
    pub reset_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPtySubscription {
    pub subscription_id: String,
    pub session: BackgroundPtySession,
    pub output_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_offset: Option<u64>,
    pub output_start_offset: u64,
    pub output_end_offset: u64,
    pub reset_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPtyInputResult {
    pub session: BackgroundPtySession,
    pub bytes_written: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteTask {
    pub task_id: String,
    pub worktree_id: String,
    pub base_sha: String,
    pub run_id: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MobileStatus {
    pub paired: bool,
    pub pending_approvals: usize,
    pub revision: u64,
}

/// Durable main-task admission view exposed by the local daemon.
///
/// `capacity` is the single global bound shared by workbench tasks and every
/// managed workflow path. `revision` is the ledger CAS token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MainTaskCapacity {
    pub revision: u64,
    pub capacity: u8,
    pub active_count: usize,
    pub queue_count: usize,
}

impl RpcResult {
    pub fn into_value(self) -> serde_json::Value {
        serde_json::to_value(self).expect("control-plane result is serializable")
    }
}

pub fn ok_response(id: String, result: RpcResult) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: Some(result.into_value()),
        error: None,
    }
}

pub fn error_response(id: String, error: RpcError) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: None,
        error: Some(error),
    }
}

pub fn error(code: &str, message: impl Into<String>, retryable: bool) -> RpcError {
    RpcError {
        code: code.to_string(),
        message: message.into(),
        retryable,
    }
}

pub fn board_changed_seq(revision: u64, seq: u64) -> RpcEvent {
    RpcEvent {
        jsonrpc: "2.0".to_string(),
        method: BOARD_CHANGED.to_string(),
        params: serde_json::json!({ "revision": revision, "seq": seq }),
    }
}

pub fn workflow_changed_seq(revision: u64, seq: u64) -> RpcEvent {
    RpcEvent {
        jsonrpc: "2.0".to_string(),
        method: WORKFLOW_CHANGED.to_string(),
        params: serde_json::json!({ "revision": revision, "seq": seq }),
    }
}

pub fn inbox_changed_seq(revision: u64, seq: u64) -> RpcEvent {
    RpcEvent {
        jsonrpc: "2.0".to_string(),
        method: INBOX_CHANGED.to_string(),
        params: serde_json::json!({ "revision": revision, "seq": seq }),
    }
}

pub fn runtime_changed_seq(revision: u64, seq: u64) -> RpcEvent {
    RpcEvent {
        jsonrpc: "2.0".to_string(),
        method: RUNTIME_CHANGED.to_string(),
        params: serde_json::json!({ "revision": revision, "seq": seq }),
    }
}

pub fn bot_comm_appended(comm: BotComm, revision: u64, seq: u64) -> RpcEvent {
    RpcEvent {
        jsonrpc: "2.0".to_string(),
        method: BOT_COMMS_APPENDED.to_string(),
        params: serde_json::json!({
            "revision": revision,
            "seq": seq,
            "comm": comm
        }),
    }
}

pub fn parse_approval(
    params: &serde_json::Value,
) -> Result<(String, String, ApprovalResponse), RpcError> {
    let session_id = params
        .get("sessionId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("INVALID_PARAMS", "sessionId is required", false))?;
    let request_id = params
        .get("requestId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("INVALID_PARAMS", "requestId is required", false))?;
    let option_id = params
        .get("optionId")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Ok((
        session_id.to_owned(),
        request_id.to_owned(),
        ApprovalResponse {
            request_id: request_id.to_owned(),
            option_id,
            revision: params
                .get("expectedRevision")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            session_id: None,
        },
    ))
}
