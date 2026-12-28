export type WorkflowRunStatus =
  | "QUEUED"
  | "RUNNING"
  | "WAITING_APPROVAL"
  | "PAUSED"
  | "INTERRUPTED"
  | "DONE"
  | "FAILED";

export type BotCommEdgeType =
  "handoff" | "parallel" | "merge" | "review_loop" | "interjection" | "system";

export type BotCommDeliveryStatus =
  "QUEUED" | "DELIVERED" | "BLOCKED_POLICY" | "FAILED" | "SUPERSEDED";

export type WorkflowRun = {
  id: string;
  issueId: string;
  taskId: string;
  worktreeId: string | null;
  status: WorkflowRunStatus;
  currentLoop: number;
  maxLoops: number;
  currentTurns: number;
  maxTurns: number;
  maxWallSecs: number;
  startedAt: number;
  updatedAt: number;
  lastDiffSha: string | null;
  pauseReason: string | null;
  consecutiveNonzeroExits: number;
  noopDiffCount: number;
  decisionRepairAttempts: number;
};

export type BotComm = {
  commId: string;
  runId: string;
  issueId: string;
  fromActor: string;
  toActor: string;
  edgeType: BotCommEdgeType;
  loopIndex: number;
  deliveryStatus: BotCommDeliveryStatus;
  idempotencyKey: string;
  payloadJson: string;
  createdAt: number;
  deliveredAt: number | null;
};

export type BotCommPolicy = {
  fromRole: string;
  toRole: string;
  edgeType: BotCommEdgeType;
  allowed: boolean;
  updatedAt: number;
};

export type WorktreeLease = {
  worktreeId: string;
  issueId: string;
  runId: string;
  leaseEpoch: number;
  ownerRole: "CODER" | "REVIEWER_SNAPSHOT" | "HUMAN";
  daemonInstanceId: string;
  childPid: number | null;
  childStartTs: number | null;
  acquiredAt: number;
  heartbeatAt: number;
  expiresAt: number;
};

export type RunUsageSummary = {
  runId: string;
  attempts: number;
  reportedAttempts: number;
  missingAttempts: number;
  inputTokens: number;
  outputTokens: number;
  cachedInputTokens: number | null;
  coderInputTokens: number;
  coderOutputTokens: number;
  reviewerInputTokens: number;
  reviewerOutputTokens: number;
};

export type BotCommsSnapshot = {
  revision: number;
  seq: number;
  comms: BotComm[];
  policies: BotCommPolicy[];
  runs: WorkflowRun[];
  runUsage?: RunUsageSummary[];
  runsTruncated?: boolean;
  /** Worktree leases currently held; older daemons omit this array. */
  leases?: WorktreeLease[];
};

export type QueuedWorkflow = {
  sequence: number;
  position: number;
  dispatch: { taskId: string; issueId: string };
};

export type WorkflowDispatchResult = {
  run: WorkflowRun;
  lease: WorktreeLease;
  created: boolean;
  comms: BotComm[];
};

export type ParallelWorkflowResult = {
  groupId: string;
  runs: [WorkflowRun, WorkflowRun];
  leases: [WorktreeLease | null, WorktreeLease | null];
  created: boolean;
};

export type ParallelWorkflowAssignment = {
  worktreeId: string;
  instruction: string;
  verificationArgv: string[];
  coderCli: "codex" | "claude";
  reviewerCli: "codex" | "claude";
  budgets: { maxLoops: number };
};

export type ReviewedDelivery = { runId: string; commitSha: string };

export type BotCommsQuery = {
  runId?: string;
  issueId?: string;
  /** Caps `comms` and, unless `runLimit` is set, the `runs` window too. */
  limit?: number;
  /** Server-side status filter for `runs`, e.g. only "RUNNING". */
  runStatus?: WorkflowRunStatus;
  /** Caps the `runs` window independently of `limit`; defaults to `limit`. */
  runLimit?: number;
  /** Server-side worktree filter for `runs` and `leases`. */
  worktreeId?: string;
};

export type BotCommsAppendedEvent = {
  revision: number | null;
  seq: number | null;
  resync: boolean;
  comm: BotComm | null;
};

export const BOT_COMM_EDGE_LABELS: Record<BotCommEdgeType, string> = {
  handoff: "交接",
  parallel: "并行",
  merge: "合并",
  review_loop: "审查回环",
  interjection: "人工介入",
  system: "系统",
};

export const WORKFLOW_RUN_STATUS_LABELS: Record<WorkflowRunStatus, string> = {
  QUEUED: "排队",
  RUNNING: "运行中",
  WAITING_APPROVAL: "等待人工",
  PAUSED: "已暂停",
  INTERRUPTED: "已中断",
  DONE: "已完成",
  FAILED: "失败",
};
