use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_LOOPS: u32 = 3;
pub const DEFAULT_MAX_TURNS: u32 = 8;
pub const DEFAULT_MAX_WALL_SECS: u64 = 1800;
/// Hard upper bounds accepted by the workflow dispatcher, independent of the
/// initiating surface (IPC, Autopilot or future adapters).
pub const MAX_TURNS_HARD_LIMIT: u32 = 64;
pub const MAX_WALL_SECS_HARD_LIMIT: u64 = 43_200;
pub const MAX_INITIAL_INSTRUCTION_CHARS: usize = 16_000;
pub const LEASE_HEARTBEAT_SECS: u64 = 10;
pub const LEASE_TTL_SECS: u64 = 30;
pub const MAX_ACTIVE_WORKERS_DEFAULT: usize = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LeaseOwnerRole {
    Coder,
    ReviewerSnapshot,
    Human,
}

impl LeaseOwnerRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Coder => "CODER",
            Self::ReviewerSnapshot => "REVIEWER_SNAPSHOT",
            Self::Human => "HUMAN",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "CODER" => Some(Self::Coder),
            "REVIEWER_SNAPSHOT" => Some(Self::ReviewerSnapshot),
            "HUMAN" => Some(Self::Human),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeLease {
    pub worktree_id: String,
    pub issue_id: String,
    pub run_id: String,
    pub lease_epoch: u64,
    pub owner_role: LeaseOwnerRole,
    pub daemon_instance_id: String,
    pub child_pid: Option<u32>,
    pub child_start_ts: Option<u64>,
    pub acquired_at: u64,
    pub heartbeat_at: u64,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeLeaseRequest {
    pub worktree_id: String,
    pub issue_id: String,
    pub run_id: String,
    pub owner_role: LeaseOwnerRole,
    pub daemon_instance_id: String,
    pub child_pid: Option<u32>,
    pub child_start_ts: Option<u64>,
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LeaseHeartbeat {
    pub worktree_id: String,
    pub run_id: String,
    pub lease_epoch: u64,
    pub heartbeat_at: u64,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkflowRunStatus {
    Queued,
    Running,
    WaitingApproval,
    Paused,
    Interrupted,
    Done,
    Failed,
}

impl WorkflowRunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Running => "RUNNING",
            Self::WaitingApproval => "WAITING_APPROVAL",
            Self::Paused => "PAUSED",
            Self::Interrupted => "INTERRUPTED",
            Self::Done => "DONE",
            Self::Failed => "FAILED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "QUEUED" => Some(Self::Queued),
            "RUNNING" => Some(Self::Running),
            "WAITING_APPROVAL" => Some(Self::WaitingApproval),
            "PAUSED" => Some(Self::Paused),
            "INTERRUPTED" => Some(Self::Interrupted),
            "DONE" => Some(Self::Done),
            "FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub id: String,
    pub issue_id: String,
    pub task_id: String,
    pub worktree_id: Option<String>,
    pub status: WorkflowRunStatus,
    pub current_loop: u32,
    pub max_loops: u32,
    pub current_turns: u32,
    pub max_turns: u32,
    pub max_wall_secs: u64,
    pub started_at: u64,
    pub updated_at: u64,
    pub last_diff_sha: Option<String>,
    pub pause_reason: Option<String>,
    pub consecutive_nonzero_exits: u32,
    pub noop_diff_count: u32,
    pub decision_repair_attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowBudgets {
    #[serde(default = "default_max_loops")]
    pub max_loops: u32,
    #[serde(default = "default_max_turns")]
    pub max_turns: u32,
    #[serde(default = "default_max_wall_secs")]
    pub max_wall_secs: u64,
}

impl Default for WorkflowBudgets {
    fn default() -> Self {
        Self {
            max_loops: DEFAULT_MAX_LOOPS,
            max_turns: DEFAULT_MAX_TURNS,
            max_wall_secs: DEFAULT_MAX_WALL_SECS,
        }
    }
}

fn default_max_loops() -> u32 {
    DEFAULT_MAX_LOOPS
}

fn default_max_turns() -> u32 {
    DEFAULT_MAX_TURNS
}

fn default_max_wall_secs() -> u64 {
    DEFAULT_MAX_WALL_SECS
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ManagedCli {
    Codex,
    Claude,
}

impl ManagedCli {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDispatch {
    #[serde(default)]
    pub run_id: String,
    pub issue_id: String,
    pub task_id: String,
    pub worktree_id: String,
    #[serde(default)]
    pub daemon_instance_id: String,
    #[serde(default)]
    pub budgets: WorkflowBudgets,
    /// Optional goal the dispatcher hands to the first Coder turn. Autopilot
    /// uses it instead of impersonating a human interjection after dispatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_instruction: Option<String>,
    /// Exact argv authorized by the dispatcher for this run.
    #[serde(default)]
    pub verification_argv: Vec<String>,
    #[serde(default)]
    pub coder_cli: Option<ManagedCli>,
    #[serde(default)]
    pub reviewer_cli: Option<ManagedCli>,
    #[serde(default)]
    pub child_pid: Option<u32>,
    #[serde(default)]
    pub child_start_ts: Option<u64>,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QueuedWorkflow {
    pub sequence: i64,
    pub position: u32,
    pub dispatch: WorkflowDispatch,
}

/// A workflow-queue projection row: sequence, cancellation flag, request id,
/// and decoded payload.
pub type WorkflowQueueProjection = (i64, bool, Option<String>, QueuedWorkflow);

/// Stable idempotency key shared by the authoritative main-ledger FIFO entry
/// and the SQLite workflow payload projection.
pub fn workflow_queue_request_id(request: &WorkflowDispatch) -> Result<String, serde_json::Error> {
    let mut stable = request.clone();
    stable.run_id.clear();
    stable.daemon_instance_id.clear();
    stable.now = 0;
    stable.child_pid = None;
    stable.child_start_ts = None;
    let encoded = serde_json::to_string(&stable)?;
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in encoded.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Ok(format!("workflow:{hash:016x}"))
}

pub fn workflow_default_run_id(issue_id: &str, now: u64) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in issue_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("run-{hash:016x}-{now:x}")
}

/// Durable binding between an active workflow task and its main-task ledger
/// slot. `generation` prevents a late transition from releasing a newer slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowMainSlot {
    pub task_id: String,
    pub project_id: String,
    pub owner_id: String,
    pub generation: u64,
}

pub const WORKFLOW_MAIN_INTENT_CLAIM: &str = "claim";
pub const WORKFLOW_MAIN_INTENT_PROMOTE: &str = "promote";

/// Durable intent written before the daemon mutates the main-task ledger or
/// its SQLite projection. Recovery must match the exact task/project/owner and
/// use the generation stored here, or the first ledger generation created at
/// or after `min_generation`; it must never guess a generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowMainIntent {
    pub task_id: String,
    pub kind: String,
    pub project_id: String,
    pub owner_id: String,
    pub min_generation: u64,
    pub generation: Option<u64>,
    pub request_id: Option<String>,
    pub sequence: Option<i64>,
    pub dispatch_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDispatchResult {
    pub run: WorkflowRun,
    pub lease: WorktreeLease,
    pub created: bool,
    pub comms: Vec<BotComm>,
}

/// Two explicitly assigned partitions of one supervised task. Each partition
/// owns its Worktree and uses the ordinary Coder/Reviewer state machine.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParallelWorkflowDispatch {
    pub group_id: String,
    pub task_id: String,
    pub assignments: [ParallelWorkflowAssignment; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParallelWorkflowAssignment {
    pub worktree_id: String,
    pub instruction: String,
    pub verification_argv: Vec<String>,
    pub coder_cli: ManagedCli,
    pub reviewer_cli: ManagedCli,
    #[serde(default)]
    pub budgets: WorkflowBudgets,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParallelWorkflowResult {
    pub group_id: String,
    pub runs: [WorkflowRun; 2],
    pub leases: [Option<WorktreeLease>; 2],
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCheckpoint {
    pub checkpoint_id: String,
    pub thread_id: String,
    pub run_id: String,
    pub turn_index: u32,
    pub loop_index: u32,
    pub git_ref: String,
    pub commit_sha: String,
    pub base_sha: String,
    pub diff_sha: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoderResult {
    pub run_id: String,
    pub lease_epoch: u64,
    pub thread_id: String,
    pub commit_sha: String,
    pub base_sha: String,
    pub diff_sha: String,
    pub exit_code: i32,
    #[serde(default)]
    pub stderr_tail: String,
    pub now: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewDecision {
    Approve,
    RequestChanges,
    BlockedNeedsHuman,
}

impl ReviewDecision {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "APPROVE" => Some(Self::Approve),
            "REQUEST_CHANGES" => Some(Self::RequestChanges),
            "BLOCKED_NEEDS_HUMAN" => Some(Self::BlockedNeedsHuman),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
            Self::BlockedNeedsHuman => "BLOCKED_NEEDS_HUMAN",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewerResult {
    pub run_id: String,
    pub lease_epoch: u64,
    pub decision: ReviewDecision,
    pub summary: String,
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTransitionResult {
    pub run: WorkflowRun,
    pub lease: WorktreeLease,
    pub checkpoint: Option<ThreadCheckpoint>,
    pub comms: Vec<BotComm>,
    pub circuit_breaker: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BotCommEdgeType {
    Handoff,
    Parallel,
    Merge,
    ReviewLoop,
    Interjection,
    System,
}

impl BotCommEdgeType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Handoff => "handoff",
            Self::Parallel => "parallel",
            Self::Merge => "merge",
            Self::ReviewLoop => "review_loop",
            Self::Interjection => "interjection",
            Self::System => "system",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "handoff" => Some(Self::Handoff),
            "parallel" => Some(Self::Parallel),
            "merge" => Some(Self::Merge),
            "review_loop" => Some(Self::ReviewLoop),
            "interjection" => Some(Self::Interjection),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BotCommDeliveryStatus {
    Queued,
    Delivered,
    BlockedPolicy,
    Failed,
    Superseded,
}

impl BotCommDeliveryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Delivered => "DELIVERED",
            Self::BlockedPolicy => "BLOCKED_POLICY",
            Self::Failed => "FAILED",
            Self::Superseded => "SUPERSEDED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "QUEUED" => Some(Self::Queued),
            "DELIVERED" => Some(Self::Delivered),
            "BLOCKED_POLICY" => Some(Self::BlockedPolicy),
            "FAILED" => Some(Self::Failed),
            "SUPERSEDED" => Some(Self::Superseded),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BotComm {
    pub comm_id: String,
    pub run_id: String,
    pub issue_id: String,
    pub from_actor: String,
    pub to_actor: String,
    pub edge_type: BotCommEdgeType,
    pub loop_index: u32,
    pub delivery_status: BotCommDeliveryStatus,
    pub idempotency_key: String,
    pub payload_json: String,
    pub created_at: u64,
    pub delivered_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BotCommPolicy {
    pub from_role: String,
    pub to_role: String,
    pub edge_type: BotCommEdgeType,
    pub allowed: bool,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BotCommPolicyUpdate {
    pub from_role: String,
    pub to_role: String,
    pub edge_type: BotCommEdgeType,
    pub allowed: bool,
    #[serde(default)]
    pub now: u64,
}

/// Query for `bot_comms.list`.
///
/// `limit` caps the `comms` page and, unless `run_limit` is set, the `runs`
/// window as well. `run_status`, `run_limit` and `worktree_id` let a caller
/// scope the `runs` (and, for `worktree_id`, `leases`) part of the snapshot
/// without widening the comms page.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BotCommsQuery {
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub issue_id: Option<String>,
    /// Caps the `comms` page and, by default, the `runs` window too.
    #[serde(default)]
    pub limit: Option<u32>,
    /// Restricts the `runs` window to one status, e.g. `RUNNING`.
    #[serde(default)]
    pub run_status: Option<WorkflowRunStatus>,
    /// Caps the `runs` window independently of `limit`; defaults to `limit`.
    #[serde(default)]
    pub run_limit: Option<u32>,
    /// Restricts `runs` and `leases` to one worktree. `comms` has no worktree
    /// column and stays scoped only by `run_id` / `issue_id`.
    #[serde(default)]
    pub worktree_id: Option<String>,
}

/// Numeric counters directly reported by a selected CLI, normalized so input
/// includes cache reads and writes. Cached input is a subset of total input.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CliTokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: Option<u64>,
}

/// An execution identity is allocated for the bound managed process.
/// The row only contains numeric counts and workflow identity, no CLI text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunUsageAttempt {
    pub attempt_id: String,
    pub run_id: String,
    pub loop_index: u32,
    pub lease_epoch: u64,
    pub role: LeaseOwnerRole,
    pub cli: Option<ManagedCli>,
    pub pid: u32,
    pub process_started_at: Option<u64>,
    pub recorded_at: u64,
    pub usage: Option<CliTokenUsage>,
    pub finished: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunUsageSummary {
    pub run_id: String,
    pub attempts: u64,
    pub reported_attempts: u64,
    pub missing_attempts: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub coder_input_tokens: u64,
    pub coder_output_tokens: u64,
    pub reviewer_input_tokens: u64,
    pub reviewer_output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BotCommsSnapshot {
    pub revision: u64,
    #[serde(default)]
    pub seq: u64,
    pub comms: Vec<BotComm>,
    pub policies: Vec<BotCommPolicy>,
    pub runs: Vec<WorkflowRun>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_usage: Vec<RunUsageSummary>,
    #[serde(default)]
    pub runs_truncated: bool,
    /// Worktree leases currently held. A run paused with
    /// `WORKER_TERMINATION_FAILED` keeps its lease, so clients need this to
    /// offer the same-epoch `workflow.pause` retry instead of guessing.
    #[serde(default)]
    pub leases: Vec<WorktreeLease>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
}

impl ApprovalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Approved => "APPROVED",
            Self::Rejected => "REJECTED",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalAction {
    pub approval_id: String,
    pub run_id: String,
    pub issue_id: String,
    pub worktree_id: String,
    pub action_type: String,
    pub command: String,
    pub status: ApprovalStatus,
    pub lease_epoch: u64,
    pub idempotency_key: String,
    pub decision_idempotency_key: Option<String>,
    pub requested_at: u64,
    pub decided_at: Option<u64>,
    pub decided_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalActionRequest {
    pub run_id: String,
    pub action_type: String,
    pub command: String,
    pub lease_epoch: u64,
    pub idempotency_key: String,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequestResult {
    pub approval: ApprovalAction,
    pub run: WorkflowRun,
    pub comm: BotComm,
    pub lease_epoch: u64,
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDecisionRequest {
    pub approval_id: String,
    pub approve: bool,
    pub lease_epoch: u64,
    pub idempotency_key: String,
    #[serde(default)]
    pub decided_by: String,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDecisionResult {
    pub approval: ApprovalAction,
    pub run: WorkflowRun,
    pub lease_epoch: u64,
    pub duplicate: bool,
    pub comm: BotComm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InterjectionMode {
    #[default]
    QueueNextTurn,
    InterruptAndSteer,
}

impl InterjectionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QueueNextTurn => "QUEUE_NEXT_TURN",
            Self::InterruptAndSteer => "INTERRUPT_AND_STEER",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "QUEUE_NEXT_TURN" => Some(Self::QueueNextTurn),
            "INTERRUPT_AND_STEER" => Some(Self::InterruptAndSteer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowInterjection {
    pub interjection_id: String,
    pub run_id: String,
    pub instruction: String,
    pub mode: InterjectionMode,
    pub status: String,
    pub idempotency_key: String,
    #[serde(default)]
    pub lease_epoch: u64,
    pub loop_index: u32,
    pub created_at: u64,
    pub applied_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowInterjectRequest {
    pub run_id: String,
    pub instruction: String,
    #[serde(default)]
    pub mode: InterjectionMode,
    pub idempotency_key: String,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowInterjectResult {
    pub interjection: WorkflowInterjection,
    pub run: WorkflowRun,
    pub lease_epoch: u64,
    pub comm: BotComm,
    pub created: bool,
    pub worker_pid: Option<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InboxItemKind {
    WaitingApproval,
    Interrupted,
    CircuitPaused,
    PendingHighRiskAction,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: String,
    pub kind: InboxItemKind,
    pub title: String,
    pub detail: String,
    pub run_id: Option<String>,
    pub task_id: Option<String>,
    pub worktree_id: Option<String>,
    pub approval_id: Option<String>,
    pub reason: Option<String>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct InboxSnapshot {
    pub revision: u64,
    pub items: Vec<InboxItem>,
    pub approvals: Vec<ApprovalAction>,
    pub runs: Vec<WorkflowRun>,
}

pub fn high_risk_action_type(command: &str) -> Option<&'static str> {
    for segment in command.split([';', '|', '&', '\n', '\r']) {
        let tokens = segment
            .split_whitespace()
            .map(|token| token.trim_matches(|ch| matches!(ch, '"' | '\'' | '(' | ')' | '`')))
            .filter(|token| !token.is_empty())
            .collect::<Vec<_>>();
        let mut start = 0;
        while tokens.get(start).is_some_and(|token| {
            token.contains('=')
                || matches!(
                    token.to_ascii_lowercase().as_str(),
                    "env" | "sudo" | "cmd" | "/d" | "/s" | "/c" | "call" | "command"
                )
        }) {
            start += 1;
        }
        let command_tokens = &tokens[start..];
        let Some(program) = command_tokens.first().copied() else {
            continue;
        };
        let lower = program.to_ascii_lowercase();
        let args = &command_tokens[1..];
        let has_pair = |left: &str, right: &str| {
            args.windows(2)
                .any(|pair| pair[0] == left && pair[1] == right)
        };
        match lower.as_str() {
            "git" if git_subcommand(args) == Some("push") => return Some("git_push"),
            "gh" if has_pair("pr", "create") => return Some("gh_pr_create"),
            "gh" if has_pair("release", "create") => return Some("gh_release_create"),
            "npm" | "pnpm" | "cargo" if args.contains(&"publish") => {
                return Some("package_publish");
            }
            "docker" if args.contains(&"push") => return Some("image_publish"),
            _ => {}
        }
    }
    None
}

fn git_subcommand<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        if matches!(
            arg,
            "-C" | "-c"
                | "--git-dir"
                | "--work-tree"
                | "--namespace"
                | "--config-env"
                | "--exec-path"
        ) {
            index += 2;
            continue;
        }
        if arg.starts_with('-') {
            index += 1;
            continue;
        }
        return Some(arg);
    }
    None
}

pub const RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS: u64 = 30_000;
pub const RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS: u64 = 15 * 60 * 1_000;
pub const RUNTIME_RATE_LIMIT_RETRY_ATTEMPTS: u32 = 3;

/// One active worker slot as observed by the daemon's in-memory registry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeWorkerSlot {
    pub run_id: String,
    pub role: String,
    pub loop_index: u32,
    pub lease_epoch: u64,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_started_at: Option<u64>,
}

/// Persisted provider rate-limit / quota state. `retry_at` is an absolute
/// unix-millisecond instant so clients can render a stable countdown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRateLimit {
    pub provider: String,
    pub state: String,
    pub http_status: Option<u16>,
    pub reason: String,
    pub attempts: u32,
    pub backoff_ms: u64,
    pub retry_at: u64,
    pub recorded_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub revision: u64,
    pub generated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_started_at: Option<u64>,
    pub max_workers: u32,
    pub active_workers: u32,
    pub workers: Vec<RuntimeWorkerSlot>,
    pub rate_limits: Vec<ProviderRateLimit>,
    pub running_runs: u32,
    pub paused_runs: u32,
    pub waiting_approval_runs: u32,
    pub queued_runs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRateLimitReport {
    pub provider: String,
    #[serde(default)]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub retry_after_ms: Option<u64>,
    #[serde(default)]
    pub now: u64,
}

/// Detects a provider-side 429 / quota message in captured worker stderr.
/// Returns `(http_status, quota_exhausted)` when the text looks rate limited.
pub fn detect_rate_limit(stderr: &str) -> Option<(Option<u16>, bool)> {
    let lower = stderr.to_ascii_lowercase();
    let quota = lower.contains("insufficient_quota")
        || lower.contains("quota exceeded")
        || lower.contains("usage limit")
        || lower.contains("quota exhausted")
        || lower.contains("exceeded your current quota");
    let rate = lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("too many requests")
        || lower.contains("overloaded");
    if !rate && !quota {
        return None;
    }
    let status = if lower.contains("429") || lower.contains("too many requests") {
        Some(429)
    } else if lower.contains("529") || lower.contains("overloaded") {
        Some(529)
    } else {
        None
    };
    Some((status, quota))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHandoffRequest {
    pub run_id: String,
    #[serde(default)]
    pub from_actor: String,
    #[serde(default)]
    pub to_actor: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub constraints: Vec<String>,
    pub idempotency_key: String,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHandoff {
    pub comm: BotComm,
    pub handoff_id: String,
    pub run_id: String,
    pub issue_id: String,
    pub task_title: String,
    pub worktree_id: String,
    pub worktree_path: String,
    pub branch: String,
    pub checkpoint_ref: Option<String>,
    pub checkpoint_commit: Option<String>,
    pub reviewer_decision: Option<String>,
    pub reviewer_summary: Option<String>,
    pub goal: String,
    pub constraints: Vec<String>,
    pub from_actor: String,
    pub to_actor: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHandoffQuery {
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    /// Restricts handoffs to runs whose task belongs to one of these project
    /// ids. Applied in SQL before LIMIT. None means unfiltered; an empty list
    /// intentionally returns no rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHandoffList {
    pub revision: u64,
    pub items: Vec<ThreadHandoff>,
}

fn contains_credential_prefix(lower: &str, prefix: &str) -> bool {
    let mut rest = lower;
    while let Some(index) = rest.find(prefix) {
        let boundary = rest[..index].chars().next_back();
        if boundary.is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')) {
            return true;
        }
        rest = &rest[index + prefix.len()..];
    }
    false
}

/// Masks credential-shaped substrings before handoff text is persisted. The
/// audit stream must stay reviewable without leaking provider tokens.
pub fn redact_sensitive_text(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut redact_next = 0usize;
    let mut in_private_key = false;
    let mut private_key_ending = false;
    for token in value.split_whitespace() {
        if !output.is_empty() {
            output.push(' ');
        }
        let trimmed = token.trim_matches(|ch: char| {
            matches!(
                ch,
                '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';'
            )
        });
        let lower = trimmed.to_ascii_lowercase();
        if in_private_key {
            output.push_str("[REDACTED]");
            if lower.starts_with("-----end") {
                private_key_ending = true;
            }
            if private_key_ending && lower.ends_with("-----") {
                in_private_key = false;
                private_key_ending = false;
            }
            continue;
        }
        if redact_next > 0 {
            redact_next -= 1;
            output.push_str("[REDACTED]");
            continue;
        }
        if lower.starts_with("-----begin") {
            // PEM headers are split on spaces too ("-----BEGIN RSA PRIVATE
            // KEY-----"), so redact from the BEGIN token through the END line.
            in_private_key = !lower.ends_with("-----") || !lower.contains("-----end");
            private_key_ending = lower.contains("-----end");
            output.push_str("[REDACTED]");
            continue;
        }
        let prefixes = [
            "sk-",
            "ghp_",
            "gho_",
            "ghs_",
            "ghu_",
            "github_pat_",
            "xoxb-",
            "xoxp-",
            "aiza",
            "akia",
            "eyj",
        ];
        let is_bearer = lower.starts_with("bearer");
        let is_authorization = lower.contains("authorization:");
        let looks_secret = is_bearer
            || is_authorization
            || prefixes
                .iter()
                .any(|prefix| contains_credential_prefix(&lower, prefix))
            || lower.contains("api_key=")
            || lower.contains("apikey=")
            || lower.contains("password=")
            || lower.contains("secret=")
            || lower.contains("token=");
        if is_authorization {
            redact_next = 2;
        } else if is_bearer {
            redact_next = 1;
        }
        if looks_secret {
            output.push_str("[REDACTED]");
        } else {
            output.push_str(token);
        }
    }
    output.chars().take(2_000).collect()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrchestratorIntent {
    DispatchTask,
    InterjectRun,
    NeedsDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorRun {
    pub run_id: String,
    pub status: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorProject {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorPlanRequest {
    pub input: String,
    #[serde(default)]
    pub runs: Vec<OrchestratorRun>,
    #[serde(default)]
    pub projects: Vec<OrchestratorProject>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorCandidate {
    pub id: String,
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorDispatch {
    pub project_id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorInterject {
    pub run_id: String,
    pub instruction: String,
    pub mode: InterjectionMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestratorPlan {
    pub intent: OrchestratorIntent,
    pub summary: String,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub dispatch: Option<OrchestratorDispatch>,
    #[serde(default)]
    pub interject: Option<OrchestratorInterject>,
    pub requires_confirmation: bool,
    #[serde(default)]
    pub candidates: Vec<OrchestratorCandidate>,
}

fn orchestrator_after_colon(input: &str) -> Option<String> {
    for separator in ['：', ':'] {
        if let Some((_, rest)) = input.split_once(separator) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Deterministically maps a natural-language request onto a structured
/// orchestrator plan. It never mutates state; the caller executes the plan.
pub fn plan_orchestrator(request: &OrchestratorPlanRequest) -> OrchestratorPlan {
    let input = request.input.trim();
    let lower = input.to_ascii_lowercase();
    let candidates: Vec<OrchestratorCandidate> = request
        .runs
        .iter()
        .map(|run| OrchestratorCandidate {
            id: run.run_id.clone(),
            label: format!("Run {} · {}", run.run_id, run.status),
            kind: "run".into(),
        })
        .chain(
            request
                .projects
                .iter()
                .map(|project| OrchestratorCandidate {
                    id: project.id.clone(),
                    label: format!("项目 {}", project.name),
                    kind: "project".into(),
                }),
        )
        .collect();
    let needs = |question: &str, summary: &str| OrchestratorPlan {
        intent: OrchestratorIntent::NeedsDetails,
        summary: summary.into(),
        question: Some(question.into()),
        dispatch: None,
        interject: None,
        requires_confirmation: false,
        candidates: candidates.clone(),
    };
    if input.is_empty() {
        return needs("描述你要派发的任务，或要插话的 Run。", "需要更多信息");
    }
    let interject_words = [
        "插话",
        "转向",
        "改为",
        "改成",
        "调整方向",
        "steer",
        "redirect",
        "interject",
        "change of plan",
        "停止当前",
        "立刻",
        "立即",
    ];
    let dispatch_words = [
        "派发",
        "新建任务",
        "创建任务",
        "新任务",
        "dispatch",
        "new task",
        "assign",
    ];
    let is_interject = interject_words.iter().any(|word| lower.contains(word));
    let is_dispatch = dispatch_words.iter().any(|word| lower.contains(word));
    if is_interject {
        let running: Vec<&OrchestratorRun> = request
            .runs
            .iter()
            .filter(|run| run.status == "RUNNING")
            .collect();
        if running.is_empty() {
            return needs(
                "当前没有运行中的 Run 可以插话；请等待 Run 运行或先派发新任务。",
                "没有运行中的 Run",
            );
        }
        // An explicitly named run that is not RUNNING must not silently fall
        // back to another active run: answer with the real reason instead.
        let mentioned = request
            .runs
            .iter()
            .filter(|run| {
                !run.run_id.is_empty() && lower.contains(&run.run_id.to_ascii_lowercase())
            })
            .max_by_key(|run| run.run_id.len());
        let target = match mentioned {
            Some(run) if run.status == "RUNNING" => Some(run),
            Some(run) => {
                return needs(
                    &format!(
                        "Run {} 当前状态是 {}，只有 RUNNING 的 Run 可以插话。",
                        run.run_id, run.status
                    ),
                    "目标 Run 未在运行",
                );
            }
            None if running.len() == 1 => Some(running[0]),
            None => None,
        };
        let Some(target) = target else {
            return needs(
                "有多个活跃 Run，请指明要对哪个 Run 插话（例如 run:<id>）。",
                "需要指定 Run",
            );
        };
        let instruction = orchestrator_after_colon(input)
            .unwrap_or_else(|| input.to_owned())
            .trim()
            .to_owned();
        if instruction.is_empty() {
            return needs("请写明要传达给 Worker 的具体指令。", "缺少插话内容");
        }
        let high_risk_words = [
            "立刻",
            "立即",
            "马上",
            "强制",
            "停止当前",
            "interrupt",
            "stop now",
            "abort",
            "force",
        ];
        let high_risk = high_risk_words.iter().any(|word| lower.contains(word));
        let mode = if high_risk {
            InterjectionMode::InterruptAndSteer
        } else {
            InterjectionMode::QueueNextTurn
        };
        return OrchestratorPlan {
            intent: OrchestratorIntent::InterjectRun,
            summary: if high_risk {
                format!(
                    "立即中断 Run {} 当前回合并在下一回合改用新指令",
                    target.run_id
                )
            } else {
                format!(
                    "在 Run {} 的下一回合排队插入指令（不打断当前 Worker）",
                    target.run_id
                )
            },
            question: None,
            dispatch: None,
            interject: Some(OrchestratorInterject {
                run_id: target.run_id.clone(),
                instruction,
                mode,
            }),
            requires_confirmation: high_risk,
            candidates: candidates.clone(),
        };
    }
    if is_dispatch {
        let title = orchestrator_after_colon(input)
            .unwrap_or_else(|| input.to_owned())
            .trim()
            .trim_end_matches(['。', '.', '!', '！'])
            .to_owned();
        if title.is_empty() {
            return needs("请写明要派发的新任务标题。", "缺少任务标题");
        }
        let explicit_project = request
            .projects
            .iter()
            .find(|project| lower.contains(&project.id.to_ascii_lowercase()));
        let named_project = request
            .projects
            .iter()
            .find(|project| !project.name.trim().is_empty() && input.contains(project.name.trim()));
        let project = explicit_project.or(named_project).or_else(|| {
            if request.projects.len() == 1 {
                Some(&request.projects[0])
            } else {
                None
            }
        });
        let Some(project) = project else {
            return needs(
                "请在指令中写明项目名称或 project:<id>，以便把任务派发到对应仓库。",
                "需要选择项目",
            );
        };
        return OrchestratorPlan {
            intent: OrchestratorIntent::DispatchTask,
            summary: format!("在项目「{}」创建任务并派发 Coder", project.name),
            question: None,
            dispatch: Some(OrchestratorDispatch {
                project_id: project.id.clone(),
                title,
            }),
            interject: None,
            requires_confirmation: false,
            candidates,
        };
    }
    needs(
        "明确说“派发 <任务>”或“对 Run <id> 插话：<指令>”，也可以直接用 run:<id> / project:<id>。",
        "无法判断意图",
    )
}

#[cfg(test)]
mod orchestration_tests {
    use super::*;

    #[test]
    fn detects_rate_limits_and_redacts_credentials() {
        assert_eq!(
            detect_rate_limit("HTTP 429 Too Many Requests"),
            Some((Some(429), false))
        );
        assert_eq!(
            detect_rate_limit("insufficient_quota: quota exceeded"),
            Some((None, true))
        );
        assert!(detect_rate_limit("normal failure").is_none());
        let redacted = redact_sensitive_text("use sk-live-secret and keep this plan");
        assert!(!redacted.contains("sk-live-secret"));
        assert!(redacted.contains("[REDACTED]"));
        assert!(redacted.contains("keep this plan"));
    }

    #[test]
    fn redaction_covers_authorization_headers_quoted_and_named_provider_tokens() {
        let header = redact_sensitive_text("Authorization: Bearer opaque-session-token-value");
        assert!(!header.contains("opaque-session-token-value"));
        assert!(!header.contains("Bearer"));
        assert!(!header.contains("Authorization"));
        assert!(header.contains("[REDACTED]"));
        let bare = redact_sensitive_text("header bearer bare-opaque-token next");
        assert!(!bare.contains("bare-opaque-token"));
        assert!(bare.ends_with(" next"));
        let quoted = redact_sensitive_text(
            "key \"sk-quoted-secret-value\" and 'AIzaSyA-secret' and (AKIAEXAMPLE123)",
        );
        assert!(!quoted.contains("sk-quoted-secret-value"));
        assert!(!quoted.contains("AIzaSyA-secret"));
        assert!(!quoted.contains("AKIAEXAMPLE123"));
        assert!(quoted.contains("[REDACTED]"));
        for token in [
            "ghs_abcdef012345",
            "ghu_abcdef012345",
            "xoxp-123-456",
            "sk-live-secret",
            "ghp_abcdef012345",
            "xoxb-123-456",
        ] {
            let redacted = redact_sensitive_text(&format!("value {token} end"));
            assert!(!redacted.contains(token), "{redacted}");
            assert!(redacted.contains("value"));
            assert!(redacted.contains("end"));
        }
        let json = redact_sensitive_text("{\"apiKey\":\"sk-json-secret-value\",\"ok\":true}");
        assert!(!json.contains("sk-json-secret-value"), "{json}");
        let pem = redact_sensitive_text(
            "before -----BEGIN RSA PRIVATE KEY----- MIIEowIBAAKCAQEA secretbody -----END RSA PRIVATE KEY----- after",
        );
        assert!(!pem.contains("MIIEowIBAAKCAQEA"), "{pem}");
        assert!(!pem.contains("secretbody"));
        assert!(pem.contains("before"));
        assert!(pem.contains("after"));
        // Ordinary words that merely contain a prefix stay readable.
        assert_eq!(
            redact_sensitive_text("keep this disk-usage plan"),
            "keep this disk-usage plan"
        );
    }

    fn project(id: &str, name: &str) -> OrchestratorProject {
        OrchestratorProject {
            id: id.into(),
            name: name.into(),
        }
    }

    fn run(id: &str, status: &str) -> OrchestratorRun {
        OrchestratorRun {
            run_id: id.into(),
            status: status.into(),
            title: String::new(),
        }
    }

    #[test]
    fn dispatches_new_tasks_with_project_resolution() {
        let plan = plan_orchestrator(&OrchestratorPlanRequest {
            input: "派发：修复登录页面的布局回归".into(),
            runs: Vec::new(),
            projects: vec![project("p1", "AgentTerm")],
        });
        assert_eq!(plan.intent, OrchestratorIntent::DispatchTask);
        let dispatch = plan.dispatch.unwrap();
        assert_eq!(dispatch.project_id, "p1");
        assert_eq!(dispatch.title, "修复登录页面的布局回归");
        assert!(!plan.requires_confirmation);
    }

    #[test]
    fn queues_interjections_by_default_and_requires_confirmation_for_interrupts() {
        let queued = plan_orchestrator(&OrchestratorPlanRequest {
            input: "对 run-1 插话：先补测试再改实现".into(),
            runs: vec![run("run-1", "RUNNING")],
            projects: Vec::new(),
        });
        assert_eq!(queued.intent, OrchestratorIntent::InterjectRun);
        assert!(!queued.requires_confirmation);
        let queued_action = queued.interject.unwrap();
        assert_eq!(queued_action.run_id, "run-1");
        assert_eq!(queued_action.mode, InterjectionMode::QueueNextTurn);
        assert_eq!(queued_action.instruction, "先补测试再改实现");

        let interrupt = plan_orchestrator(&OrchestratorPlanRequest {
            input: "立刻停止当前并转向 run-1：只修热修分支".into(),
            runs: vec![run("run-1", "RUNNING")],
            projects: Vec::new(),
        });
        assert!(interrupt.requires_confirmation);
        assert_eq!(
            interrupt.interject.unwrap().mode,
            InterjectionMode::InterruptAndSteer
        );
    }

    #[test]
    fn asks_for_details_when_intent_or_target_is_ambiguous() {
        let vague = plan_orchestrator(&OrchestratorPlanRequest {
            input: "帮我看看这个".into(),
            runs: vec![run("run-1", "RUNNING")],
            projects: Vec::new(),
        });
        assert_eq!(vague.intent, OrchestratorIntent::NeedsDetails);
        assert!(vague.question.is_some());
        let many_runs = plan_orchestrator(&OrchestratorPlanRequest {
            input: "转向：先修测试".into(),
            runs: vec![run("run-1", "RUNNING"), run("run-2", "RUNNING")],
            projects: Vec::new(),
        });
        assert_eq!(many_runs.intent, OrchestratorIntent::NeedsDetails);
        assert_eq!(many_runs.candidates.len(), 2);
    }

    #[test]
    fn interjections_only_target_running_runs() {
        let paused_only = plan_orchestrator(&OrchestratorPlanRequest {
            input: "对 run-1 插话：先补测试再改实现".into(),
            runs: vec![run("run-1", "PAUSED")],
            projects: Vec::new(),
        });
        assert_eq!(paused_only.intent, OrchestratorIntent::NeedsDetails);
        assert!(paused_only.interject.is_none());
        assert!(!paused_only.requires_confirmation);

        let completed_only = plan_orchestrator(&OrchestratorPlanRequest {
            input: "转向 run-2：只修热修分支".into(),
            runs: vec![run("run-1", "RUNNING"), run("run-2", "COMPLETED")],
            projects: Vec::new(),
        });
        assert_eq!(completed_only.intent, OrchestratorIntent::NeedsDetails);
        assert!(completed_only.interject.is_none());

        let paused_and_running = plan_orchestrator(&OrchestratorPlanRequest {
            input: "转向 run-1：只修热修分支".into(),
            runs: vec![run("run-1", "RUNNING"), run("run-2", "PAUSED")],
            projects: Vec::new(),
        });
        assert_eq!(paused_and_running.intent, OrchestratorIntent::InterjectRun);
        assert_eq!(
            paused_and_running.interject.unwrap().run_id,
            "run-1".to_string()
        );
    }
}
