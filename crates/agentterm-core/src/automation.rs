use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_LOOPS: u32 = 3;
pub const DEFAULT_MAX_TURNS: u32 = 8;
pub const DEFAULT_MAX_WALL_SECS: u64 = 1800;
pub const LEASE_HEARTBEAT_SECS: u64 = 10;
pub const LEASE_TTL_SECS: u64 = 30;
pub const MAX_ACTIVE_WORKERS_DEFAULT: usize = 2;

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
    #[serde(default)]
    pub child_pid: Option<u32>,
    #[serde(default)]
    pub child_start_ts: Option<u64>,
    #[serde(default)]
    pub now: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDispatchResult {
    pub run: WorkflowRun,
    pub lease: WorktreeLease,
    pub created: bool,
    pub comms: Vec<BotComm>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct BotCommsQuery {
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub issue_id: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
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
