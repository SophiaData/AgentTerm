import type { BinaryPreview } from "./files/DocumentPreview";

export type MainTask = {
  taskId: string;
  projectId: string;
  generation: number;
  phase: string;
  recoveryRequired: boolean;
  dispatchActive: boolean;
};
export type Step = { id: string; title: string; assignee: string };
export type TeambitionTaskSource = {
  boardTaskId: string;
  sourceSystem: "teambition";
  sourceOrganizationId: string;
  sourceProjectId: string;
  sourceTaskId: string;
  title: string;
  description?: string | null;
};
export type GitHubIssueSource = {
  sourceSystem: "github";
  host: string;
  repository: string;
  issueNumber: number;
  issueId: number;
  nodeId: string;
  state: string;
  title: string;
  body?: string | null;
  labels: string[];
  assignees: string[];
  htmlUrl: string;
  createdAt: string;
  updatedAt: string;
  contentSha256: string;
};
export type TaskSourceIdentity = TeambitionTaskSource | GitHubIssueSource;
export type TeambitionPlanSource = TeambitionTaskSource & {
  kind: "teambition";
  projectId: string;
  boardRevision: number;
  ledgerRevision: number;
};
export type GitHubIssuePreview = {
  reference: string;
  taskId: string;
  contentSha256: string;
  source: GitHubIssueSource;
};
export type GitHubPlanSource = GitHubIssuePreview & {
  kind: "github";
  ledgerRevision: number;
};
export type SourcePlan = TeambitionPlanSource | GitHubPlanSource;
export type Assignment = {
  title: string;
  assignee: string;
  acceptance: string;
};
export type TeamRecord = {
  assignments?: Assignment[];
  reply?: string;
  sessionHash?: string;
  inputSha256?: string;
};
export type AttemptEvent = {
  id: string;
  sequence: number;
  attemptId: string;
  stepId: string;
  state: "running" | "reported" | "blocked" | "failed" | "unknown";
  summary: string;
  processIdentity?: {
    pid: number;
    executable: string;
    startToken?: string | null;
  } | null;
  stop?: {
    requested: boolean;
    confirmed: boolean;
    reason: string;
  } | null;
  /** Present only on automatic team-flow events; older records omit it. */
  team?: TeamRecord | null;
};
export type Artifact = {
  id: string;
  relativePath: string;
  sha256: string;
  bytes: number;
  version: number;
  label: string;
};
export type ReadonlyQueryEvidenceRegistration = {
  artifactId: string;
  origin: "query" | "refresh";
  parentArtifactId?: string | null;
  jobCode: string;
};
export type DiagnosticReportRecord = {
  artifactId: string;
  evidenceArtifactIds: string[];
  conclusion: string;
  limitations: string[];
  pendingItems: string[];
  pendingReview: true;
};
export type EvidenceGate = {
  checkerVersion: string;
  planSha256: string;
  attemptSha256: string;
  artifactSha256: string;
  generatedAtMs: number;
  workerPassed: boolean;
  reviewerPassed: boolean;
};
export type AuthorizationRecord = {
  authorizationId: string;
  idempotencyKey: string;
  user: string;
  object: string;
  action: string;
  scope: string;
  artifactBindingSha256: string;
  grantedAtMs: number;
  expiresAtMs?: number | null;
};
export type ManualReconciliationResult =
  "MANUAL_VERIFIED_SUCCEEDED" | "MANUAL_VERIFIED_FAILED";
export type ManualReconciliation = {
  result: ManualReconciliationResult;
  basis: string;
  recordedAtMs: number;
};
export type ExternalReceipt = {
  receiptId: string;
  operationKind: string;
  externalSystem: string;
  externalObject: string;
  action: string;
  authorizationId: string;
  idempotencyKey: string;
  status: "SUCCEEDED" | "FAILED" | "UNKNOWN";
  detail: string;
  artifactBindingSha256: string;
  recordedAtMs: number;
  awaitingResult?: boolean;
  verifiedExecution?: boolean;
  manualReconciliation?: ManualReconciliation | null;
};
export type ExternalReceiptReconciliation = {
  receiptId: string;
  eligible: boolean;
  blocker?: string | null;
};
export type TaskDocument = {
  revision: number;
  evidence?: EvidenceGate | null;
  source?: TaskSourceIdentity | null;
  plan: {
    taskId: string;
    generation: number;
    projectId: string;
    goal: string;
    owner: string;
    scope: string;
    outputDir: string;
    steps: Step[];
  };
  events: AttemptEvent[];
  artifacts: Artifact[];
  sessionLink?: SessionLink | null;
  sessionLinkHistory?: SessionLink[];
  authorizations?: AuthorizationRecord[];
  externalReceipts?: ExternalReceipt[];
  readonlyQueryEvidence?: ReadonlyQueryEvidenceRegistration[];
  diagnosticReports?: DiagnosticReportRecord[];
};
export type SessionLink = {
  id: string;
  toolId: string;
  toolName: string;
  projectPath: string;
};
export type QueueItem = {
  position: number;
  state: string;
  taskId: string;
  projectId?: string;
  requestId: string;
  requestSourceSessionId?: string | null;
  owner?: string | null;
  summary?: string | null;
};
export type WorkbenchView = {
  ledger: {
    revision: number;
    generation: number;
    capacity: number;
    activeCount: number;
    queueCount: number;
    active: MainTask | null;
    activeTasks: MainTask[];
  };
  selectedTaskId?: string | null;
  document: TaskDocument | null;
  recovery?: RecoveryView | null;
  dispatchActive?: boolean;
  /** Added by newer backends; old snapshots omit it. */
  queue?: QueueItem[] | null;
  /** Read-only backend-derived release gates; old snapshots omit them. */
  evidenceValid?: boolean;
  allProcessesExited?: boolean;
  /** Backend-derived eligibility per receipt; old snapshots omit it. */
  externalReceiptReconciliation?: ExternalReceiptReconciliation[] | null;
};
export type TaskHistoryCursor = {
  modifiedAtMs: number;
  fileName: string;
};
export type TaskHistoryEvidenceState =
  "notRecorded" | "recorded" | "unverified" | "verified";
export type TaskHistoryItem = {
  taskId: string;
  generation: number;
  revision: number;
  projectId: string;
  goal: string;
  owner: string;
  scope: string;
  modifiedAtMs: number;
  latestEventState: AttemptEvent["state"] | null;
  eventCount: number;
  artifactCount: number;
  evidenceState: TaskHistoryEvidenceState;
};
export type TaskHistoryPage = {
  items: TaskHistoryItem[];
  nextCursor?: TaskHistoryCursor | null;
  total: number;
  unreadableCount?: number;
};
export type TaskHistoryArtifact = {
  artifactId: string;
  state: "verified" | "unverified";
};
export type TaskHistoryManualDecisionState =
  | "notRecorded"
  | "manualCompletionVerified"
  | "manualEndOnly"
  | "artifactsInvalidated"
  | "evidenceInvalidated";
export type TaskHistoryManualDecisionKind = "manualCompletion" | "manualEnd";
export type TaskHistoryManualDecisionArtifact = {
  artifactId: string;
  relativePath: string;
  sha256: string;
  bytes: number;
  version: number;
  label: string;
};
export type TaskHistoryManualDecision = {
  decisionId: string;
  kind: TaskHistoryManualDecisionKind;
  taskId: string;
  generation: number;
  projectId: string;
  documentRevision: number;
  ledgerRevision: number;
  decidedAtMs: number;
  evidence?: EvidenceGate | null;
  artifacts: TaskHistoryManualDecisionArtifact[];
  state: TaskHistoryManualDecisionState;
};
export type TaskHistoryDetail = {
  document: TaskDocument;
  evidenceState: TaskHistoryEvidenceState;
  artifacts: TaskHistoryArtifact[];
  manualDecisionState: TaskHistoryManualDecisionState;
  manualDecisions: TaskHistoryManualDecision[];
};
export type CurrentHistoryIdentity = {
  taskId: string;
  generation: number;
  projectId: string;
};
export type RecoveryAttempt = {
  attemptId: string;
  stepId: string;
  observation: "launchUncertain" | "exited" | "alive" | "reused" | "unknown";
  safeToResume: boolean;
};
export type RecoveryView = {
  attempts: RecoveryAttempt[];
  allExited: boolean;
};
export type PlanInput = {
  projectId: string;
  goal: string;
  owner: string;
  scope: string;
  outputDir: string;
};
export type Preview = {
  id: string;
  sha256: string;
  content: string;
  binary?: BinaryPreview;
  canRefreshQuery?: boolean;
};

export function emptyPlan(): PlanInput {
  return {
    projectId: "",
    goal: "",
    owner: "主 Agent",
    scope: "",
    outputDir: ".",
  };
}

export const TEAMBITION_PLAN_TASK_PREFIX = "teambition-plan:";
export const GITHUB_ISSUE_PLAN_TASK_PREFIX = "github-issue-plan:";

export function parseTeambitionSourceId(value: string | null | undefined): {
  sourceOrganizationId: string;
  sourceProjectId: string;
  sourceTaskId: string;
} | null {
  if (!value) return null;
  const parts = value.split("/");
  if (
    parts.length !== 3 ||
    parts.some((part) => !/^[A-Za-z0-9]{1,80}$/.test(part))
  ) {
    return null;
  }
  return {
    sourceOrganizationId: parts[0],
    sourceProjectId: parts[1],
    sourceTaskId: parts[2],
  };
}

export function isTeambitionPlanTaskId(
  taskId: string | null | undefined,
): boolean {
  return Boolean(taskId && /^teambition-plan:[0-9a-f]{64}$/.test(taskId));
}

export function isGitHubIssuePlanTaskId(
  taskId: string | null | undefined,
): boolean {
  return Boolean(taskId && /^github-issue-plan:[0-9a-f]{64}$/.test(taskId));
}

export function isSourcedPlanTaskId(taskId: string | null | undefined): boolean {
  return (
    isTeambitionPlanTaskId(taskId) || isGitHubIssuePlanTaskId(taskId)
  );
}

export function isTeambitionSource(
  source: TaskSourceIdentity | null | undefined,
): source is TeambitionTaskSource {
  return source?.sourceSystem === "teambition";
}

export function isGitHubSource(
  source: TaskSourceIdentity | null | undefined,
): source is GitHubIssueSource {
  return source?.sourceSystem === "github";
}

/**
 * Accept either the backend's canonical reference or a plain GitHub Issue
 * URL. The IPC boundary still receives only owner/repo#number.
 */
export function normalizeGitHubIssueReference(value: string): string | null {
  const trimmed = value.trim();
  const reference = trimmed.match(
    /^([A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?)\/([A-Za-z0-9._-]{1,100})#([1-9][0-9]{0,9})$/,
  );
  const url = trimmed.match(
    /^https:\/\/github\.com\/([A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?)\/([A-Za-z0-9._-]{1,100})\/issues\/([1-9][0-9]{0,9})\/?$/,
  );
  const match = reference ?? url;
  if (!match) return null;
  const repository = match[2];
  if (repository === "." || repository === "..") return null;
  const number = Number(match[3]);
  if (!Number.isSafeInteger(number) || number > 2_147_483_647) return null;
  return `${match[1]}/${repository}#${number}`;
}

/** Only auto-select when there is exactly one choice and no prior selection. */
export function selectedProject(
  draft: PlanInput,
  projects: { id: string }[],
  activeProject?: string,
): string {
  if (activeProject) return activeProject;
  if (draft.projectId)
    return projects.some((project) => project.id === draft.projectId)
      ? draft.projectId
      : "";
  return projects.length === 1 ? projects[0].id : "";
}

export function planProblem(input: PlanInput): string | null {
  if (!input.projectId) return "请先选择或添加一个项目。";
  if (!input.goal.trim()) return "请填写这次希望完成的任务。";
  if (!input.scope.trim()) return "请说明本次允许处理的范围。";
  if (!input.owner.trim()) return "请填写负责人。";
  if (!input.outputDir.trim()) return "请选择一个已有的交付目录。";
  return null;
}

/** A rejected action is retryable after a successful state read, not before. */
export function actionsBlocked(
  busy: boolean,
  loading: boolean,
  readError: string | null,
): boolean {
  return busy || loading || readError !== null;
}

export const phaseLabels: Record<string, string> = {
  reserved: "计划已保存 · 未开始执行",
  recoveredReserved: "已接回任务 · 未开始执行",
  running: "执行中",
  verifying: "独立验收中",
  waitingInput: "等待确认",
  waitingApproval: "等待授权",
  pausing: "正在暂停",
  recoveryRequired: "待核实",
};

export const phaseMessages: Record<string, string> = {
  running: "执行 Agent 正在工作，任务仍占用执行位置。",
  verifying: "执行 Agent 已交回，验收 Agent 正在独立核对。",
  waitingInput: "本轮接力已结束，结果已写入记录，等待你核对结果或补充信息。",
  waitingApproval: "任务正在等待授权，当前占用不会自动释放。",
  pausing: "正在确认停止和外部残留，确认前不能切换任务。",
  recoveryRequired: "执行状态无法直接确认，系统保留占用，需先核实旧尝试。",
};

export const queueStateLabels: Record<string, string> = {
  queued: "排队中",
  cancelling: "正在取消排队",
  cancelled: "已取消排队",
};

export function queueStateLabel(state: string): string {
  return queueStateLabels[state] ?? "未知状态 · 待核实";
}

export function isReservation(phase: string): boolean {
  return phase === "reserved" || phase === "recoveredReserved";
}

export function isExternalReceiptUnresolved(receipt: ExternalReceipt): boolean {
  return (
    receipt.manualReconciliation == null &&
    (receipt.awaitingResult === true || receipt.status === "UNKNOWN")
  );
}

export function hasUnresolvedExternalReceipt(
  document: Pick<TaskDocument, "externalReceipts"> | null | undefined,
): boolean {
  return (document?.externalReceipts ?? []).some(isExternalReceiptUnresolved);
}

export function documentInvolvesDiagnostics(
  document:
    | Pick<
        TaskDocument,
        "artifacts" | "diagnosticReports" | "readonlyQueryEvidence"
      >
    | null
    | undefined,
): boolean {
  return (
    (document?.diagnosticReports?.length ?? 0) > 0 ||
    (document?.readonlyQueryEvidence?.length ?? 0) > 0 ||
    (document?.artifacts ?? []).some((artifact) =>
      /^agentterm-readonly-query-[0-9a-f]{64}\.json$/.test(
        artifact.relativePath,
      ),
    )
  );
}

export const attemptLabels: Record<AttemptEvent["state"], string> = {
  running: "执行意图已登记",
  reported: "结果已提交",
  blocked: "等待补充",
  failed: "此步骤未通过",
  unknown: "结果待核实",
};

export const historyEvidenceLabels: Record<TaskHistoryEvidenceState, string> = {
  notRecorded: "未记录证据",
  recorded: "已记录证据 · 详情可核验",
  unverified: "证据核验未通过",
  verified: "证据已核验",
};

export const historyManualDecisionLabels: Record<
  TaskHistoryManualDecisionState,
  string
> = {
  notRecorded: "无人工记录",
  manualCompletionVerified: "人工已确认本地验收",
  manualEndOnly: "仅人工结束 · 不代表通过",
  artifactsInvalidated: "当前产物已失效",
  evidenceInvalidated: "当前独立证据已失效",
};

export function historyItemKey(
  item: Pick<TaskHistoryItem, "taskId" | "generation">,
): string {
  return `${item.taskId}:${item.generation}`;
}

export function isCurrentHistoryItem(
  item: Pick<TaskHistoryItem, "taskId" | "generation" | "projectId">,
  current: CurrentHistoryIdentity | null | undefined,
): boolean {
  return (
    current != null &&
    item.taskId === current.taskId &&
    item.generation === current.generation &&
    item.projectId === current.projectId
  );
}

export function historyLatestStateLabel(
  state: AttemptEvent["state"] | null | undefined,
): string {
  return state ? (attemptLabels[state] ?? "未知状态 · 待核实") : "尚无事件记录";
}

export const recoveryObservationLabels: Record<
  RecoveryAttempt["observation"],
  string
> = {
  launchUncertain: "启动边界未确认",
  exited: "已确认退出",
  alive: "仍在运行",
  reused: "PID 已复用",
  unknown: "无法确认",
};

/** Derived display only; never advances the main task or grants approval. */
export function latestAttempts(events: AttemptEvent[]): AttemptEvent[] {
  const latest = new Map<string, AttemptEvent>();
  for (const event of events) {
    const before = latest.get(event.attemptId);
    if (!before || event.sequence > before.sequence) {
      latest.set(event.attemptId, event);
    }
  }
  return [...latest.values()].sort((a, b) => a.sequence - b.sequence);
}

export const TEAM_MAX_REPLY_ROUNDS = 4;
export const TEAM_REPLY_MAX_BYTES = 1024;
export const MANUAL_RECONCILIATION_BASIS_MAX_BYTES = 4096;
export const MAIN_TASK_CAPACITY_MIN = 1;
export const MAIN_TASK_CAPACITY_MAX = 64;
export const STATUS_POLL_INTERVAL_MS = 350;
export const STATUS_POLL_LIMIT_MS = 1_900_000;

export type MainTaskCapacity = {
  revision: number;
  capacity: number;
  activeCount: number;
  queueCount: number;
};

export function mainTaskCapacityProblem(value: number): string | null {
  if (
    !Number.isInteger(value) ||
    value < MAIN_TASK_CAPACITY_MIN ||
    value > MAIN_TASK_CAPACITY_MAX
  ) {
    return `容量须为 ${MAIN_TASK_CAPACITY_MIN} 至 ${MAIN_TASK_CAPACITY_MAX} 的整数。`;
  }
  return null;
}

export type BoundSessionLike =
  | {
      id: string;
      toolId: string;
      projectPath: string;
    }
  | null
  | undefined;

export function isTeamEvent(event: AttemptEvent): boolean {
  return event.team !== undefined && event.team !== null;
}

export function hasTeamEvents(events: AttemptEvent[]): boolean {
  return events.some(isTeamEvent);
}

export function latestTeamAttempt(events: AttemptEvent[]): AttemptEvent | null {
  const ordered = latestAttempts(events);
  for (let index = ordered.length - 1; index >= 0; index -= 1) {
    if (isTeamEvent(ordered[index])) return ordered[index];
  }
  return null;
}

/** Only a planner report yields the ordered assignments; older logs have none. */
export function teamAssignments(events: AttemptEvent[]): Assignment[] {
  const reported = latestAttempts(events)
    .filter(
      (event) =>
        event.stepId === "planner" &&
        event.state === "reported" &&
        isTeamEvent(event) &&
        Array.isArray(event.team?.assignments),
    )
    .at(-1);
  return reported?.team?.assignments?.slice(0, 4) ?? [];
}

/** All steps share at most four user replies for the whole task. */
export function teamReplyRounds(events: AttemptEvent[]): number {
  const replies = new Set<string>();
  for (const event of events) {
    const reply = event.team?.reply;
    if (typeof reply === "string" && reply.trim() !== "") {
      replies.add(event.id);
    }
  }
  return replies.size;
}

export type TeamExchange = {
  id: string;
  stepId: string;
  round: number;
  question?: string;
  answer?: string;
};

type WorkingExchange = {
  id: string;
  stepId: string;
  question?: string;
  answer?: string;
  questionSequence?: number;
};

/** Pair each blocked step's question with the later reply recorded on its retry start. */
export function teamExchanges(events: AttemptEvent[]): TeamExchange[] {
  const unique = new Map<string, AttemptEvent>();
  for (const event of events) {
    if (!isTeamEvent(event)) continue;
    const before = unique.get(event.id);
    if (!before || event.sequence >= before.sequence)
      unique.set(event.id, event);
  }
  const ordered = [...unique.values()].sort((a, b) => a.sequence - b.sequence);
  const exchanges: WorkingExchange[] = [];
  for (const event of ordered) {
    if (event.state === "blocked") {
      exchanges.push({
        id: event.id,
        stepId: event.stepId,
        question: event.summary,
        questionSequence: event.sequence,
      });
      continue;
    }
    const reply = event.team?.reply;
    if (typeof reply !== "string" || reply.trim() === "") continue;
    const pending = [...exchanges]
      .reverse()
      .find(
        (item) =>
          item.stepId === event.stepId &&
          item.answer === undefined &&
          item.questionSequence !== undefined &&
          item.questionSequence < event.sequence,
      );
    if (pending) pending.answer = reply;
    else exchanges.push({ id: event.id, stepId: event.stepId, answer: reply });
  }
  return exchanges.map((item, index) => ({
    id: item.id,
    stepId: item.stepId,
    round: index + 1,
    ...(item.question !== undefined ? { question: item.question } : {}),
    ...(item.answer !== undefined ? { answer: item.answer } : {}),
  }));
}

function hasForbiddenControl(text: string): boolean {
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0;
    if (code === 0x09 || code === 0x0a) continue;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
}

export function utf8ByteLength(text: string): number {
  let bytes = 0;
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
  }
  return bytes;
}

export function replyProblem(text: string): string | null {
  if (!text.trim()) return "请填写要补充给当前步骤的回复。";
  if (hasForbiddenControl(text)) {
    return "回复不能包含除换行和制表符以外的控制字符。";
  }
  if (utf8ByteLength(text) > TEAM_REPLY_MAX_BYTES) {
    return "回复不能超过 1024 字节。";
  }
  return null;
}

export function reconciliationBasisProblem(text: string): string | null {
  if (!text.trim()) return "请填写人工核实依据。";
  if (hasForbiddenControl(text)) {
    return "核实依据不能包含除换行和制表符以外的控制字符。";
  }
  if (utf8ByteLength(text) > MANUAL_RECONCILIATION_BASIS_MAX_BYTES) {
    return "核实依据不能超过 4096 字节。";
  }
  return null;
}

function supportedTeamCliName(
  toolId: string | null | undefined,
): string | null {
  switch (toolId) {
    case "claude":
      return "Claude Code";
    case "codex":
    case "codex-cli":
      return "Codex";
    default:
      return null;
  }
}

export function teamCliLabel(toolId: string | null | undefined): string {
  return supportedTeamCliName(toolId) ?? "所选 CLI";
}

/** The dispatch and reply entrances share one live, bound team CLI check. */
export function sameBoundTeamSession(
  view: Pick<WorkbenchView, "ledger" | "document">,
  currentSession: BoundSessionLike,
): boolean {
  const active = view.ledger.active;
  const link = view.document?.sessionLink;
  return (
    !!active &&
    !active.recoveryRequired &&
    !!link &&
    supportedTeamCliName(link.toolId) !== null &&
    link.projectPath === active.projectId &&
    !!currentSession &&
    currentSession.id === link.id &&
    currentSession.projectPath === active.projectId &&
    currentSession.toolId === link.toolId
  );
}

export function teamDispatchBlocker(
  view: WorkbenchView,
  currentSession: BoundSessionLike,
): string | null {
  const active = view.ledger.active;
  const document = view.document;
  if (!active || !document) return "当前没有可自动拆解的任务计划。";
  if (active.recoveryRequired || active.phase === "recoveryRequired") {
    return "任务需要先核实并接回，才能自动拆解并派发。";
  }
  if (!isReservation(active.phase)) {
    return "只有尚未派发的预留任务才能自动拆解并派发。";
  }
  if (active.dispatchActive || view.dispatchActive) {
    return "当前已有派发正在进行，请等待它结束。";
  }
  if (document.events.length > 0) {
    return "任务已有执行记录，不会再次自动拆解或用旧入口重发。";
  }
  if (
    document.plan.taskId !== active.taskId ||
    document.plan.generation !== active.generation ||
    document.plan.projectId !== active.projectId
  ) {
    return "任务计划与当前任务不匹配，请刷新后核对。";
  }
  if (hasUnresolvedExternalReceipt(document)) {
    return "任务仍有待核实外部回执；请先在原回执下登记人工核实。";
  }
  if (!sameBoundTeamSession(view, currentSession)) {
    const linked = supportedTeamCliName(document.sessionLink?.toolId);
    return linked
      ? `请先绑定当前同项目且运行中的 ${linked} 会话。`
      : "请先绑定当前同项目且运行中的 Claude Code 或 Codex 会话。";
  }
  return null;
}

export function teamReplyBlocker(
  view: WorkbenchView,
  currentSession: BoundSessionLike,
): string | null {
  const active = view.ledger.active;
  const document = view.document;
  if (!active || !document) return "当前没有可回复的任务。";
  const attempts = latestAttempts(document.events);
  const latest = attempts[attempts.length - 1] ?? null;
  if (!latest || !isTeamEvent(latest) || latest.state !== "blocked") {
    return "只有最新尝试等待补充时，才能回复当前步骤。";
  }
  if (document.events.some((event) => !isTeamEvent(event))) {
    return "任务记录混杂旧式执行记录，不能作为团队步骤回复。";
  }
  if (
    document.plan.taskId !== active.taskId ||
    document.plan.generation !== active.generation ||
    document.plan.projectId !== active.projectId
  ) {
    return "任务计划与当前任务不匹配，请刷新后核对。";
  }
  if (hasUnresolvedExternalReceipt(document)) {
    return "任务仍有待核实外部回执；请先在原回执下登记人工核实，再回复所问步骤。";
  }
  if (active.recoveryRequired || active.phase === "recoveryRequired") {
    return "任务正在恢复核实中；请先核实并安全接回，再回复所问步骤。";
  }
  if (active.dispatchActive || view.dispatchActive) {
    return "当前派发仍在进行，请等待这一步结束后再回复。";
  }
  if (active.phase !== "waitingInput" && active.phase !== "recoveredReserved") {
    return "当前任务阶段不能回复。";
  }
  if (!sameBoundTeamSession(view, currentSession)) {
    const linked = supportedTeamCliName(document.sessionLink?.toolId);
    return linked
      ? `请保持已绑定的同项目 ${linked} 会话运行后，再提交回复。`
      : "请保持已绑定的同项目 Claude Code 或 Codex 会话运行后，再提交回复。";
  }
  if (teamReplyRounds(document.events) >= TEAM_MAX_REPLY_ROUNDS) {
    return "全任务已用完 4 次补充机会，不能继续回复；请人工核对记录后处理。";
  }
  return null;
}

export function teamRoleLabel(stepId: string): string {
  if (stepId === "planner") return "规划";
  if (stepId === "team-reviewer") return "最终审查";
  const agent = /^agent-[1-4]$/.exec(stepId);
  return agent ? `分工 ${stepId.slice(-1)}` : stepId;
}

/**
 * A recovered team task whose latest recorded step was a planner or agent
 * report may continue with the next step. The backend accepts this explicit
 * resume (dispatch_team_task with reply: null) from recoveredReserved; without
 * this entrance an interruption between steps would leave the task stuck.
 */
export function teamContinueBlocker(
  view: WorkbenchView,
  currentSession: BoundSessionLike,
): string | null {
  const active = view.ledger.active;
  const document = view.document;
  if (!active || !document) return "当前没有可继续的团队任务。";
  if (
    !hasTeamEvents(document.events) ||
    document.events.some((event) => !isTeamEvent(event))
  ) {
    return "当前任务没有可接续的团队记录。";
  }
  const latest = latestTeamAttempt(document.events);
  const continues =
    latest?.state === "reported" &&
    (latest.stepId === "planner" || /^agent-[1-4]$/.test(latest.stepId));
  if (!continues) {
    return "只有已回报且还有后续步骤的团队任务才能继续。";
  }
  if (teamAssignments(document.events).length === 0) {
    return "规划回报没有可执行的分工，不能继续。";
  }
  if (
    document.plan.taskId !== active.taskId ||
    document.plan.generation !== active.generation ||
    document.plan.projectId !== active.projectId
  ) {
    return "任务计划与当前任务不匹配，请刷新后核对。";
  }
  if (active.recoveryRequired || active.phase === "recoveryRequired") {
    return "任务需要先核实并接回，才能继续自动协作。";
  }
  if (active.phase !== "recoveredReserved") {
    return "只有已核实接回的团队任务才能继续自动协作。";
  }
  if (hasUnresolvedExternalReceipt(document)) {
    return "任务仍有待核实外部回执；请先在原回执下登记人工核实，再继续自动协作。";
  }
  if (active.dispatchActive || view.dispatchActive) {
    return "当前已有派发正在进行，请等待它结束。";
  }
  if (!sameBoundTeamSession(view, currentSession)) {
    const linked = supportedTeamCliName(document.sessionLink?.toolId);
    return linked
      ? `请保持已绑定的同项目 ${linked} 会话运行后再继续。`
      : "请保持已绑定的同项目 Claude Code 或 Codex 会话运行后再继续。";
  }
  return null;
}

export function teamOutcomeMessage(
  event: AttemptEvent | null,
  dispatchActive = false,
): string | null {
  if (!event || !isTeamEvent(event)) return null;
  const review = event.stepId === "team-reviewer";
  switch (event.state) {
    case "running":
      if (!dispatchActive) {
        return "最近一次步骤只有运行意图记录，当前没有后台派发在运行：结果待核实，系统不会自动重放，请先核对记录和进程状态。";
      }
      return review
        ? "最终审查正在运行；页面会持续核对进度，请勿重复派发。"
        : "团队流程正在运行；页面会持续核对进度，请勿重复派发。";
    case "blocked":
      return "最新尝试等待你的补充；回答后只会重试当前所问步骤。";
    case "reported":
      return review
        ? "最终审查已回报，等待人工核对；回报不代表审批通过，也不会自动释放任务。"
        : dispatchActive
          ? "当前步骤已回报，后续步骤会按顺序继续，最终仍需人工核对。"
          : "当前步骤已回报，但流程当前没有在运行，后续步骤不会自动接续；请核对记录后再决定是否继续或人工处理。";
    case "failed":
      return review
        ? "最终审查未通过：系统不会自动重试，也不代表任务成功；请核对记录后人工处理。"
        : "当前步骤未通过：系统不会自动重试，也不代表任务成功；请核对记录后人工处理。";
    case "unknown":
      return "最近一次尝试结果待核实：系统不会自动重放，请先核对记录和进程状态。";
  }
}

/** Blocked, failed or otherwise unfinished team tasks may only be ended manually. */
export function teamManualEndRequired(events: AttemptEvent[]): boolean {
  const latest = latestTeamAttempt(events);
  if (!latest) return false;
  return !(latest.stepId === "team-reviewer" && latest.state === "reported");
}

/** A late poll or old mutation response cannot replace newer task state. */
export function acceptSnapshot(
  previous: WorkbenchView | null,
  incoming: WorkbenchView,
): WorkbenchView {
  if (!previous) return incoming;
  if (incoming.ledger.revision < previous.ledger.revision) return previous;
  const sameLedgerVersion =
    incoming.ledger.revision === previous.ledger.revision &&
    incoming.ledger.generation === previous.ledger.generation;
  if (
    sameLedgerVersion &&
    (incoming.document?.revision ?? 0) < (previous.document?.revision ?? 0)
  )
    return previous;
  if (
    sameLedgerVersion &&
    (incoming.document?.revision ?? 0) === (previous.document?.revision ?? 0) &&
    previous.queue != null &&
    incoming.queue == null
  ) {
    return previous;
  }
  if (
    sameLedgerVersion &&
    (incoming.document?.revision ?? 0) === (previous.document?.revision ?? 0) &&
    previous.queue != null &&
    incoming.queue != null &&
    (previous.queue.length !== incoming.queue.length ||
      previous.queue.some((item, index) => {
        const next = incoming.queue?.[index];
        return (
          !next ||
          item.position !== next.position ||
          item.state !== next.state ||
          item.taskId !== next.taskId ||
          item.requestId !== next.requestId
        );
      }))
  ) {
    return previous;
  }
  return incoming;
}

/** Shared request generation protects both success and failure completions. */
export function requestOrder() {
  let sequence = 0;
  return {
    next: () => ++sequence,
    current: (request: number) => request === sequence,
  };
}
