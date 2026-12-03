import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from "react";
import AcpRichText from "./acp/AcpRichText";
import DeliveryIcon from "./DeliveryIcon";
import WorkPaneResize, { useWorkPaneResize } from "./WorkPaneResize";
import WorkInbox from "./WorkInbox";
import DeliveryPullRequests from "./DeliveryPullRequests";
import SavedWorkViews from "./SavedWorkViews";
import type { SearchResult } from "./SearchWorkspace";
import { useLocalTaskHistory, type LocalHistoryItem } from "./LocalTaskHistory";
import {
  TaskCreateDialog,
  SubmissionDetail,
  registeredIntake,
  submissionStatus,
  type Submission,
  type SubmissionParent,
  type SubmissionView,
} from "./TaskSubmission";
import {
  DiscussionComposer,
  useDeliveryDiscussion,
} from "./DeliveryDiscussion";
import "./DeliveryActivity.css";
import {
  DeliveryActivity,
  DeliveryRunDialog,
  attemptKey,
  attemptTitle,
  type DeliveryAttempt,
} from "./DeliveryActivity";
import DeliverySetup, { type DeliverySettings } from "./DeliverySetup";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import { badgeLabel, type ToolStatus } from "./tools/types";
import { phaseLabels } from "./workbenchState";

const narrowTaskQuery = "(max-width: 767px)";
function subscribeTaskWidth(changed: () => void) {
  const media = window.matchMedia?.(narrowTaskQuery);
  media?.addEventListener("change", changed);
  return () => media?.removeEventListener("change", changed);
}
const narrowTaskWidth = () =>
  window.matchMedia?.(narrowTaskQuery).matches ?? false;

function TaskProperties({
  narrow,
  open,
  onClose,
  children,
}: {
  narrow: boolean;
  open: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const sheet = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    if (!narrow || !open || !sheet.current) return;
    const dialog = sheet.current;
    const trigger = document.activeElement;
    dialog.showModal();
    dialog.querySelector<HTMLButtonElement>("button")?.focus();
    return () => {
      dialog.close();
      if (
        trigger instanceof HTMLElement &&
        trigger.isConnected &&
        !trigger.closest("[hidden]")
      ) {
        trigger.focus({ preventScroll: true });
      }
    };
  }, [narrow, open]);
  const props = {
    id: "delivery-task-properties",
    "aria-label": "任务属性和执行日志",
  };
  if (!narrow)
    return (
      <aside {...props} className="delivery-detail-properties" hidden={!open}>
        {children}
      </aside>
    );
  return (
    <dialog
      {...props}
      ref={sheet}
      className="delivery-properties-sheet"
      onKeyDown={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
      onClick={(event) => {
        if (event.target !== event.currentTarget) return;
        const bounds = event.currentTarget.getBoundingClientRect();
        if (
          event.clientX < bounds.left ||
          event.clientX >= bounds.right ||
          event.clientY < bounds.top ||
          event.clientY >= bounds.bottom
        )
          onClose();
      }}
    >
      <button
        type="button"
        className="delivery-icon-button delivery-properties-close"
        aria-label="关闭任务属性"
        onClick={onClose}
      >
        <DeliveryIcon name="close" />
      </button>
      {children}
    </dialog>
  );
}

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}

type Action =
  | "confirmPlan"
  | "approveRelease"
  | "recordPublication"
  | "recheck"
  | "retryExited"
  | "republishPlan"
  | "abandon";
type Inspector = "lookup" | "settings";
type TaskGroup = "attention" | "active" | "queued" | "ended";
type TaskFilter = TaskGroup | "all";
const displayModes = [
  { id: "list", name: "任务列表", icon: "list" },
  { id: "board", name: "状态看板", icon: "board" },
  { id: "table", name: "任务表格", icon: "table" },
  { id: "swimlane", name: "任务泳道", icon: "swimlane" },
] as const;
type DisplayMode = (typeof displayModes)[number]["id"];
function storedDisplay(): DisplayMode {
  try {
    const value = localStorage.getItem("agentterm-work-display");
    return displayModes.find((mode) => mode.id === value)?.id ?? "list";
  } catch {
    return "list";
  }
}

const groups: { id: TaskGroup; label: string }[] = [
  { id: "attention", label: "待处理" },
  { id: "active", label: "进行中" },
  { id: "queued", label: "待接单" },
  { id: "ended", label: "已结束" },
];

const groupTone: Record<TaskGroup, string> = {
  attention: "waiting",
  active: "active",
  queued: "neutral",
  ended: "done",
};

const stages = {
  plan: "正在制定方案",
  planApproval: "等待确认开工方案",
  build: "开发与自验",
  unit: "自动化测试",
  review: "独立对接复核",
  integration: "集成测试",
  report: "正在回写 Issue",
  releaseApproval: "等待人工上线审批",
  approved: "已批准，等待手动发布",
  released: "已记录手动发布",
  abandoned: "已结束",
};

const flowPhases: { label: string; stages: (keyof typeof stages)[] }[] = [
  { label: "方案", stages: ["plan", "planApproval"] },
  { label: "开发", stages: ["build", "unit"] },
  { label: "复核", stages: ["review", "integration", "report"] },
  { label: "上线", stages: ["releaseApproval", "approved", "released"] },
];

const outcomes: Record<string, string> = {
  running: "运行中",
  processing: "正在核实产物",
  passed: "通过",
  failed: "失败",
  interrupted: "已停止",
  uncertain: "待核实",
};

const agents = { claude: "Claude Code", codex: "Codex", dsh: "DSH" };
interface Flow {
  stage: keyof typeof stages;
  revision: number;
  head: string;
  projectId: string;
  item: string | null;
  hold: string | null;
  disposition: string | null;
  projectContext?: {
    version: string;
    description: string;
    executionContext: string;
    resources: import("./ProjectWorkspace").ProjectResource[];
    members: { name: string; role: "lead" | "contributor" | "reviewer" }[];
  };
  plan: {
    interfaceContract: string;
    items: {
      id: string;
      role: string;
      instruction: string;
      paths: string[];
      acceptance: string[];
    }[];
    acceptance: string[];
  } | null;
  attempts: DeliveryAttempt[];
}

interface Entry {
  id: string;
  submission?: Submission;
  local?: {
    taskId: string;
    generation: number;
    projectId: string;
    owner: string | null;
    history?: boolean;
    title?: string;
  };
  planVersion: string | null;
  observedOnly: boolean;
  task: {
    source: { title: string; note: string };
    eligible: boolean;
    registrationError?: string;
    registration: {
      state:
        "pending" | "posting" | "ambiguous" | "linked" | "local" | "submission";
      issue?: { number: number; closed: boolean };
    };
    flow: Flow | null;
  };
}

interface View {
  supported: boolean;
  enabled: boolean;
  workspaceScope: string | null;
  configPath: string;
  settings: DeliverySettings | null;
  configError: string | null;
  scanError: string | null;
  scanning: boolean;
  paused: boolean;
  lastScanSlot: number | null;
  lastScanAt: string | null;
  error: string | null;
  ledgerError: string | null;
  occupancy: {
    taskId?: string;
    generation?: number;
    projectId?: string;
    owner?: string | null;
    managed: boolean;
    planTask?: boolean;
    phase: string;
    title: string | null;
    recoveryRequired: boolean;
  } | null;
  active: Entry | null;
  entries: Entry[];
  parentIds?: Record<string, string>;
  submissions?: SubmissionView | null;
  submissionError?: string | null;
}

type Lookup = { id: string; title: string | null; reason: string };

const beijingTime = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Shanghai",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
});

function isEnded(entry: Entry) {
  const stage = entry.task.flow?.stage;
  return stage === "released" || stage === "abandoned";
}

function taskGroup(entry: Entry, view: View): TaskGroup {
  if (entry.submission) {
    const intake = registeredIntake(
      entry.submission,
      view.settings,
      view.paused,
      view.enabled,
    );
    if (intake) return intake.needsSettings ? "attention" : "queued";
    return entry.submission.attempts >= 3 ||
      entry.submission.status === "uncertain"
      ? "attention"
      : "queued";
  }
  if (entry.local)
    return entry.local.history
      ? "ended"
      : view.occupancy?.recoveryRequired ||
          ["waitingInput", "waitingApproval", "recoveryRequired"].includes(
            view.occupancy?.phase ?? "",
          )
        ? "attention"
        : "active";
  const { task } = entry;
  if (isEnded(entry)) return "ended";
  const current = view.active?.id === entry.id;
  if (
    !task.eligible ||
    task.registrationError ||
    task.registration.state === "ambiguous" ||
    task.flow?.hold ||
    (current &&
      (view.occupancy?.recoveryRequired ||
        (task.flow && stageGuidance[task.flow.stage])))
  )
    return "attention";
  return current ? "active" : "queued";
}

function matchesTask(entry: Entry, words: string[]) {
  const issue = entry.task.registration.issue?.number;
  const title = entry.task.source.title.toLowerCase();
  return words.every((word) =>
    /^#\d+$/.test(word)
      ? word === `#${issue}`
      : title.includes(word) ||
        entry.id.toLowerCase().includes(word) ||
        String(issue ?? "") === word,
  );
}

function taskStatus(entry: Entry, view: View) {
  if (entry.submission)
    return submissionStatus(
      entry.submission,
      view.settings,
      view.paused,
      view.enabled,
    );
  if (entry.local)
    return entry.local.history
      ? "已结束占用"
      : view.occupancy?.recoveryRequired
        ? "待核实"
        : (phaseLabels[view.occupancy?.phase ?? ""] ?? "状态待核实");
  const { task, observedOnly } = entry;
  if (isEnded(entry) && task.flow) return stages[task.flow.stage];
  if (!task.eligible) return "来源已变更";
  if (task.registration.state === "ambiguous") return "Issue 待核实";
  if (task.flow?.hold) return "已挂起";
  if (task.registrationError) return "登记失败";
  if (task.flow && view.active?.id === entry.id) return stages[task.flow.stage];
  if (view.settings?.previewOnly) return "已发现";
  if (observedOnly || task.registration.state === "posting")
    return "待核对 Issue";
  return task.registration.state === "linked" ? "排队" : "待登记 Issue";
}

function taskTone(entry: Entry, view: View) {
  if (entry.local?.history) return "neutral";
  const group = taskGroup(entry, view);
  if (group === "ended") return "done";
  if (
    entry.task.registrationError ||
    entry.task.registration.state === "ambiguous"
  )
    return "error";
  if (group === "attention") return "waiting";
  return group === "active" ? "active" : "neutral";
}

interface TaskStep {
  title: string;
  detail?: string | null;
  blocker?: string;
  action?: "manual" | "current" | "settings";
  tone?: "waiting" | "error";
}

const stageGuidance: Partial<Record<Flow["stage"], string>> = {
  planApproval: "请核对接口约定与验收清单。确认后进入开发阶段。",
  releaseApproval: "请核对测试与复核记录。批准只对当前提交生效。",
  approved: "手动发布后填写回执，释放本机执行位。",
};

function nextTaskStep(
  entry: Entry,
  view: View,
  occupantTitle: string,
): TaskStep {
  if (entry.submission)
    return { title: taskStatus(entry, view), detail: entry.submission.error };
  const { task } = entry;
  const flow = task.flow;
  const title = taskStatus(entry, view);
  const current = view.active?.id === entry.id;
  if (isEnded(entry)) return { title, detail: flow?.disposition };
  if (!task.eligible)
    return {
      title,
      detail: "Teambition 原单已改派、完成或移出接单范围。",
      tone: "waiting",
    };
  if (task.registrationError)
    return { title, detail: task.registrationError, tone: "error" };
  if (task.registration.state === "ambiguous")
    return {
      title,
      detail: "请先核对关联的 GitHub Issue，再重新扫描。",
      tone: "error",
    };
  if (flow?.hold) return { title, detail: flow.hold, tone: "waiting" };
  if (view.ledgerError) return { title: "本机执行状态待核实", tone: "error" };
  if (view.configError)
    return { title: "接单配置需修复", action: "settings", tone: "error" };
  if (view.settings?.previewOnly || !view.enabled)
    return {
      title: view.settings?.previewOnly ? "只读预览" : "接单已暂停",
      detail: "启用自动接单后，AgentTerm 才会派发任务。",
      action: "settings",
    };
  if (current) {
    if (view.occupancy?.recoveryRequired)
      return {
        title: "当前执行待核实",
        detail: "本机重启后需要核实旧执行。",
        tone: "waiting",
      };
    if (flow && stageGuidance[flow.stage])
      return { title, detail: stageGuidance[flow.stage], tone: "waiting" };
    return view.paused
      ? { title: "夜间暂停", detail: "北京时间 08:00 恢复自动接单。" }
      : { title };
  }
  if (task.registration.state === "linked" && (view.occupancy || view.active)) {
    const manual = view.occupancy?.managed === false;
    const needsRecovery = view.occupancy?.recoveryRequired;
    const blocker = needsRecovery
      ? `「${occupantTitle}」重启后待核实，仍占用本机执行位。`
      : `「${occupantTitle}」正在占用本机执行位。`;
    return {
      title: "等待本机执行位",
      blocker: needsRecovery
        ? `${occupantTitle} · 重启后待核实`
        : occupantTitle,
      detail:
        blocker +
        (view.paused
          ? "北京时间 08:00 起恢复派发，任务仍需等执行位空闲。"
          : "释放后，AgentTerm 将继续处理队列。"),
      action: manual ? "manual" : view.active ? "current" : undefined,
      tone: needsRecovery ? "waiting" : undefined,
    };
  }
  if (view.paused)
    return { title: "夜间暂停", detail: "北京时间 08:00 恢复自动接单。" };
  if (entry.observedOnly || task.registration.state !== "linked")
    return { title: "等待登记", detail: "正在等待核对原单与 GitHub Issue。" };
  if (view.error || view.scanError)
    return { title: "接单需核实", detail: "任务已保留。", tone: "error" };
  return { title: "等待自动接单", detail: "GitHub Issue 已关联。" };
}

function assignedAgent(flow: Flow | null, settings: DeliverySettings | null) {
  if (!flow || !settings) return undefined;
  switch (flow.stage) {
    case "plan":
    case "planApproval":
      return settings.agents.planner;
    case "build": {
      const role = flow.plan?.items.find((item) => item.id === flow.item)?.role;
      return role === "frontend" || role === "backend"
        ? settings.agents[role]
        : undefined;
    }
    case "review":
      return settings.agents.reviewer;
  }
}

function TaskRow({
  entry,
  selected,
  view,
  projectLabel,
  occupantTitle,
  onSelect,
}: {
  entry: Entry;
  selected: boolean;
  view: View;
  projectLabel?: string;
  occupantTitle: string;
  onSelect: () => void;
}) {
  const issue = entry.task.registration.issue;
  const status = taskStatus(entry, view);
  const agent =
    entry.id === view.active?.id &&
    assignedAgent(entry.task.flow, view.settings);
  const blocker = entry.local
    ? undefined
    : nextTaskStep(entry, view, occupantTitle).blocker;
  return (
    <li>
      <button
        type="button"
        className="delivery-task-row"
        aria-label={[
          entry.task.source.title,
          issue && `#${issue.number}`,
          status,
        ]
          .filter(Boolean)
          .join(" · ")}
        aria-current={selected ? "true" : undefined}
        aria-describedby={blocker ? `delivery-blocker-${entry.id}` : undefined}
        data-waiting={blocker ? true : undefined}
        data-task-id={entry.id}
        onClick={onSelect}
      >
        <StatusMark tone={taskTone(entry, view)} />
        <span className="delivery-row-identifier">
          {entry.submission
            ? "登记"
            : entry.local
              ? "本地"
              : issue
                ? `#${issue.number}`
                : "TB"}
        </span>
        <span className="delivery-row-copy">
          <span className="delivery-row-title" title={entry.task.source.title}>
            {entry.task.source.title}
          </span>
          {blocker && (
            <span
              id={`delivery-blocker-${entry.id}`}
              className="delivery-row-blocker"
              title={blocker}
            >
              本机占用 · {blocker}
            </span>
          )}
        </span>
        <span className="delivery-row-properties">
          {agent && (
            <span className="delivery-row-project" title="本阶段负责人">
              {agents[agent]}
            </span>
          )}
          {projectLabel && (
            <span className="delivery-row-project" title={projectLabel}>
              {projectLabel}
            </span>
          )}
          <span
            className="delivery-row-status"
            title={blocker ? "未接单，等待执行位" : status}
          >
            {blocker ? "未接单" : status}
          </span>
          <span className="delivery-row-chevron" aria-hidden="true">
            <DeliveryIcon name="right" />
          </span>
        </span>
      </button>
    </li>
  );
}

function StatusMark({ tone }: { tone: string }) {
  return (
    <span className="delivery-status-mark" aria-hidden="true" data-tone={tone}>
      {tone === "done" && <DeliveryIcon name="check" />}
      {(tone === "waiting" || tone === "error") && (
        <DeliveryIcon name="alert" />
      )}
    </span>
  );
}

function TaskLinks({
  entry,
  project,
  onChooseProject,
  onError,
}: {
  entry: Entry;
  project?: Project;
  onChooseProject: (project: Project) => void;
  onError: (message: string) => void;
}) {
  const {
    flow,
    registration: { issue },
  } = entry.task;
  return (
    <div className="delivery-links">
      <button
        type="button"
        className="ghost-button"
        onClick={() =>
          void invoke("open_delivery_link", {
            id: entry.id,
            issue: false,
          }).catch((error: unknown) => onError(String(error)))
        }
      >
        钉钉原单 ↗
      </button>
      {issue && (
        <button
          type="button"
          className="ghost-button"
          onClick={() =>
            void invoke("open_delivery_link", {
              id: entry.id,
              issue: true,
            }).catch((error: unknown) => onError(String(error)))
          }
        >
          Issue #{issue.number}
          {issue.closed ? "（已关闭）" : ""} ↗
        </button>
      )}
      {flow &&
        ["releaseApproval", "approved", "released"].includes(flow.stage) && (
          <button
            className="ghost-button"
            type="button"
            onClick={() =>
              void invoke("reveal_delivery_worktree", {
                id: entry.id,
                commit: flow.head,
              }).catch((error: unknown) => onError(String(error)))
            }
          >
            打开交付目录
          </button>
        )}
      {project && (
        <button
          className="ghost-button"
          type="button"
          onClick={() => onChooseProject(project)}
        >
          打开所属项目会话
        </button>
      )}
    </div>
  );
}

function TaskActions({
  entry,
  flow,
  disabled,
  onAction,
}: {
  entry: Entry;
  flow: Flow;
  disabled: boolean;
  onAction: (action: Action, detail?: string) => void;
}) {
  const [detail, setDetail] = useState("");
  const { eligible, registration } = entry.task;
  const lastRun = flow.attempts.at(-1);
  const healthy =
    eligible &&
    registration.state === "linked" &&
    !!registration.issue &&
    !flow.hold &&
    (!lastRun ||
      !["running", "processing", "uncertain"].includes(lastRun.outcome));
  const canReviewPlan =
    healthy && flow.stage === "planApproval" && entry.planVersion;
  const canApproveRelease = healthy && flow.stage === "releaseApproval";
  const canRelease = flow.stage === "approved" && !flow.hold;
  const canEnd = !!flow.hold || !eligible;
  if (!canReviewPlan && !canApproveRelease && !canRelease && !canEnd)
    return null;
  return (
    <div className="delivery-actions">
      {canReviewPlan && !flow.projectContext && (
        <p>
          这版方案缺少项目资料快照。退回后，规划 Agent
          会按当前项目资料重新制定。
        </p>
      )}
      {canReviewPlan && (
        <div className="delivery-links">
          {flow.projectContext && (
            <button
              type="button"
              className="primary-button"
              disabled={disabled}
              onClick={() => onAction("confirmPlan")}
            >
              确认这版方案
            </button>
          )}
          <button
            type="button"
            className={flow.projectContext ? "ghost-button" : "primary-button"}
            disabled={disabled}
            onClick={() => onAction("republishPlan")}
          >
            退回方案
          </button>
        </div>
      )}
      {canApproveRelease && (
        <div className="delivery-links">
          <button
            type="button"
            className="primary-button"
            disabled={disabled}
            onClick={() => onAction("approveRelease")}
          >
            批准这个提交上线
          </button>
        </div>
      )}
      {flow.hold && (
        <div className="delivery-links">
          <button
            type="button"
            className="primary-button"
            disabled={disabled}
            onClick={() => onAction("recheck")}
          >
            重新核实旧执行
          </button>
          {lastRun?.outcome === "uncertain" && (
            <button
              type="button"
              className="ghost-button"
              disabled={disabled}
              onClick={() => onAction("retryExited")}
            >
              核实退出后重试原步骤
            </button>
          )}
        </div>
      )}
      {(canRelease || canEnd) && (
        <div className="delivery-receipt">
          <label>
            {canRelease && canEnd
              ? "发布记录或结束原因"
              : canRelease
                ? "手动发布记录"
                : "结束原因"}
            <input
              value={detail}
              maxLength={170}
              onChange={(event) => setDetail(event.target.value)}
            />
          </label>
          <div className="delivery-links">
            {canRelease && (
              <button
                type="button"
                className="primary-button"
                disabled={disabled || !detail.trim()}
                onClick={() => onAction("recordPublication", detail)}
              >
                记录已手动发布并释放
              </button>
            )}
            {canEnd && (
              <button
                type="button"
                className="ghost-button"
                disabled={disabled || !detail.trim()}
                onClick={() => onAction("abandon", detail)}
              >
                结束任务并释放
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function TaskPlan({ entry }: { entry: Entry }) {
  const plan = entry.task.flow?.plan;
  const context = entry.task.flow?.projectContext;
  if (!plan)
    return <p className="delivery-empty">任务领取后会生成开工方案。</p>;
  return (
    <div className="delivery-evidence">
      {entry.planVersion && (
        <small>
          方案版本{" "}
          <code title={entry.planVersion}>
            {entry.planVersion.slice(0, 12)}
          </code>
        </small>
      )}
      {context && (
        <details className="delivery-plan-context">
          <summary>方案使用的项目资料 · {context.version.slice(0, 12)}</summary>
          {context.description && <p>{context.description}</p>}
          {context.executionContext && <p>{context.executionContext}</p>}
          {!!context.resources.length && (
            <ul>
              {context.resources.map((r, i) => (
                <li key={i}>
                  {r.name} ·{" "}
                  {r.kind === "localDirectory"
                    ? r.path
                    : [r.repo, r.ref].filter(Boolean).join(" @ ")}
                </li>
              ))}
            </ul>
          )}
          {!!context.members.length && (
            <ul>
              {context.members.map((m) => (
                <li key={m.name}>
                  {m.name} ·{" "}
                  {
                    {
                      lead: "负责人",
                      contributor: "协作成员",
                      reviewer: "审阅人",
                    }[m.role]
                  }
                </li>
              ))}
            </ul>
          )}
          {!context.description &&
            !context.executionContext &&
            !context.resources.length &&
            !context.members.length && <p>制定方案时未填写项目资料。</p>}
        </details>
      )}
      <h3>接口约定</h3>
      <AcpRichText text={plan.interfaceContract} />
      {plan.items.length > 0 && (
        <>
          <h3>工作项</h3>
          <ol>
            {plan.items.map((item) => (
              <li key={item.id}>
                <strong>
                  {item.id} · {item.role === "frontend" ? "前端" : "后端"}
                </strong>
                <p>{item.instruction}</p>
                {item.paths.length > 0 && <p>{item.paths.join("、")}</p>}
                <ul>
                  {item.acceptance.map((check, index) => (
                    <li key={index}>{check}</li>
                  ))}
                </ul>
              </li>
            ))}
          </ol>
        </>
      )}
      <h3>验收清单</h3>
      <ul>
        {plan.acceptance.map((check, index) => (
          <li key={index}>{check}</li>
        ))}
      </ul>
    </div>
  );
}

function workEntries(view: View | undefined, localHistory: LocalHistoryItem[]) {
  if (!view?.supported) return { localTask: null, tasks: [] as Entry[] };
  const { active, occupancy, entries } = view;
  const localTask: Entry | null =
    occupancy &&
    !occupancy.managed &&
    occupancy.taskId &&
    occupancy.projectId &&
    Number.isSafeInteger(occupancy.generation)
      ? {
          id: `local:${occupancy.generation}:${occupancy.taskId}`,
          local: {
            taskId: occupancy.taskId,
            generation: occupancy.generation!,
            projectId: occupancy.projectId,
            owner: occupancy.owner ?? null,
          },
          planVersion: null,
          observedOnly: true,
          task: {
            source: { title: occupancy.title ?? "待补全的任务计划", note: "" },
            eligible: true,
            registration: { state: "local" },
            flow: null,
          },
        }
      : null;
  const tasks = [
    ...(localTask ? [localTask] : []),
    ...(active ? [active] : []),
    ...entries,
    ...(view.submissions?.entries ?? [])
      .filter(
        (item) =>
          !item.taskId ||
          (active?.id !== item.taskId &&
            !entries.some((entry) => entry.id === item.taskId)),
      )
      .map((item): Entry => ({
        id: `submission:${item.input.id}`,
        submission: item,
        planVersion: null,
        observedOnly: true,
        task: {
          source: { title: item.input.title, note: item.input.note },
          eligible: true,
          registration: { state: "submission" },
          flow: null,
        },
      })),
    ...localHistory
      .filter((item) => item.generation !== occupancy?.generation)
      .map((item): Entry => ({
        id: `local:${item.generation}:${item.taskId}`,
        local: { ...item, history: true },
        observedOnly: true,
        planVersion: null,
        task: {
          source: { title: item.title, note: "" },
          eligible: true,
          registration: { state: "local" },
          flow: null,
        },
      })),
  ];
  return { localTask, tasks };
}

export type WorkIntent =
  | { kind: "create" }
  | { kind: "toggleNavigation" }
  | { kind: "project"; id: string }
  | { kind: "task"; id: string };
export interface WorkSearchIndex {
  results: SearchResult[];
  loading: boolean;
  error: string | null;
  more: boolean;
}

export default function TeambitionDelivery({
  projects,
  tools = [],
  visible = true,
  compactNavigation = false,
  appNavigation = false,
  appWorkButton,
  onNavigationChange,
  searching = false,
  requestedAction,
  onActionHandled,
  onSearchIndex,
  searchRefresh = 0,
  moreSearchHistory = 0,
  onChooseProject,
  onOpenProjectDirectory,
  projectPage = false,
  projectWorkspace,
  onShowWork,
  onOpenManagedPlans,
  onOpenManual,
  renderLocalTask,
  onReturnToSessions,
  onOpenSchedule,
  appearance,
}: {
  projects: Project[];
  tools?: ToolStatus[];
  visible?: boolean;
  compactNavigation?: boolean;
  appNavigation?: boolean;
  appWorkButton?: RefObject<HTMLButtonElement | null>;
  onNavigationChange?: (expanded: boolean | undefined) => void;
  searching?: boolean;
  requestedAction?: WorkIntent | null;
  onActionHandled?: () => void;
  onSearchIndex?: (index: WorkSearchIndex) => void;
  searchRefresh?: number;
  moreSearchHistory?: number;
  onChooseProject: (project: Project) => void;
  onOpenProjectDirectory?: (id: string | null) => void;
  projectPage?: boolean;
  projectWorkspace?: ReactNode;
  onShowWork?: () => void;
  onOpenManagedPlans?: () => void;
  onOpenManual?: () => void;
  renderLocalTask?: (
    identity: NonNullable<Entry["local"]> | null,
    onChanged: () => void,
    onCreated: (snapshot: import("./workbenchState").WorkbenchView) => void,
  ) => ReactNode;
  onReturnToSessions?: () => void;
  onOpenSchedule?: () => void;
  appearance?: ReactNode;
}) {
  const [view, setView] = useState<View>();
  const [historyRevision, setHistoryRevision] = useState(0);
  const history = useLocalTaskHistory(
    (visible || searching) && !!renderLocalTask,
    historyRevision,
  );
  const [readError, setReadError] = useState("");
  const [readingView, setReadingView] = useState(false);
  const [actionError, setActionError] = useState("");
  const [scanActionError, setScanActionError] = useState<{
    message: string;
    lastScanAt: string | null;
  }>();
  const [busy, setBusy] = useState(false);
  const [toolPanel, setToolPanel] = useState<Inspector | null>(null);
  const [lookupInput, setLookupInput] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [localPage, setLocalPage] = useState<Entry | "new" | null>(null);
  const [creating, setCreating] = useState<boolean | SubmissionParent>(false);
  const discussionEntry =
    view?.active?.id === selectedId
      ? view.active
      : view?.entries.find((entry) => entry.id === selectedId);
  const discussionEnabled =
    !!view?.supported && !!discussionEntry && !discussionEntry.observedOnly;
  const discussion = useDeliveryDiscussion(
    selectedId,
    JSON.stringify([
      view?.settings?.sourceProject,
      view?.settings?.sourceExecutor,
      view?.settings?.githubRepo,
    ]),
    discussionEnabled,
    discussionEntry?.task.flow?.revision,
  );
  const [filter, setFilter] = useState<TaskFilter>("all");
  const [projectFilter, setProjectFilter] = useState<string | null>(null);
  const [catalogScope, setCatalogScope] = useState<string | null>(null);
  const [catalogHost, setCatalogHost] = useState<HTMLDivElement | null>(null);
  const [savedViewName, setSavedViewName] = useState("");
  const workScope = useRef<string | null | undefined>(undefined);
  const [display, setDisplay] = useState<DisplayMode>(storedDisplay);
  const chooseDisplay = (mode: DisplayMode) => {
    setDisplay(mode);
    try {
      localStorage.setItem("agentterm-work-display", mode);
    } catch {
      /* Window preferences are optional. */
    }
  };
  const [collapsed, setCollapsed] = useState<TaskGroup[]>([]);
  const [navigation, setNavigation] = useState<{
    compact: boolean;
    open: boolean;
  }>();
  const navigationOpen =
    navigation?.compact === compactNavigation
      ? navigation.open
      : !compactNavigation;
  const setNavigationOpen = (open: boolean) =>
    setNavigation({ compact: compactNavigation, open });
  const localNavigationToggle = useRef<HTMLButtonElement>(null);
  const navigationToggle = appWorkButton ?? localNavigationToggle;
  const detailNavigationToggle = useRef<HTMLButtonElement>(null);
  const restoreNavigationFocus = useRef(false);
  const workSidebar = useRef<HTMLElement>(null);
  const panes = useWorkPaneResize();
  useLayoutEffect(() => {
    if (!navigationOpen && restoreNavigationFocus.current) {
      restoreNavigationFocus.current = false;
      (detailNavigationToggle.current ?? navigationToggle.current)?.focus({
        preventScroll: true,
      });
    }
  }, [navigationOpen, navigationToggle]);
  useEffect(() => {
    onNavigationChange?.(
      visible && view?.supported ? navigationOpen : undefined,
    );
    if (visible && compactNavigation && navigationOpen)
      workSidebar.current
        ?.querySelector<HTMLElement>("button:not(:disabled)")
        ?.focus();
  }, [
    visible,
    view?.supported,
    navigationOpen,
    compactNavigation,
    onNavigationChange,
  ]);
  const toolTrigger = useRef<HTMLElement | null>(null);
  const [query, setQuery] = useState("");
  const [runSelection, setRunSelection] = useState<{
    id: string;
    key: string | null;
  }>();
  const [propertiesHidden, setPropertiesHidden] = useState(false);
  const narrowTask = useSyncExternalStore(subscribeTaskWidth, narrowTaskWidth);
  const [sheetTask, setSheetTask] = useState<string | null>(null);
  useEffect(() => {
    if (
      sheetTask &&
      (!visible ||
        projectPage ||
        !narrowTask ||
        !compactNavigation ||
        toolPanel ||
        catalogScope ||
        selectedId !== sheetTask)
    ) {
      setSheetTask(null);
    }
  }, [
    sheetTask,
    visible,
    projectPage,
    narrowTask,
    compactNavigation,
    toolPanel,
    catalogScope,
    selectedId,
  ]);
  const taskMenu = useRef<HTMLDetailsElement>(null);
  const [lookup, setLookup] = useState<Lookup>();
  const requestId = useRef(0);
  const inFlight = useRef(false);
  const mounted = useRef(false);
  const inspectorScroll = useRef<HTMLDivElement>(null);
  const detailPage = useRef<HTMLDivElement>(null);
  const detailHeading = useRef<HTMLHeadingElement>(null);
  const localHeading = useRef<HTMLDivElement>(null);
  const queue = useRef<HTMLElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const focusTarget = useRef<{
    area: "list" | "detail" | "toolbar" | "catalog";
    id?: string;
  } | null>(null);

  const refresh = async () => {
    const id = ++requestId.current;
    setReadingView(true);
    try {
      const next = await invoke<View>("delivery_view");
      if (!mounted.current || id !== requestId.current) return;
      if (
        workScope.current !== undefined &&
        workScope.current !== next.workspaceScope
      ) {
        setCatalogScope(null);
        setSelectedId(null);
        setLocalPage(null);
        setCreating(false);
        setRunSelection(undefined);
        setSavedViewName("");
        setQuery("");
        setFilter("all");
        setProjectFilter(null);
        setLookupInput("");
        setLookup(undefined);
        setActionError("");
      }
      workScope.current = next.workspaceScope;
      setView(next);
      setHistoryRevision((prior) => prior + 1);
      setReadError("");
    } catch (error) {
      if (mounted.current && id === requestId.current)
        setReadError(String(error));
    } finally {
      if (mounted.current && id === requestId.current) setReadingView(false);
    }
  };
  useEffect(() => {
    mounted.current = true;
    const unsub = import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("teambition-delivery-changed", () => void refresh()),
      )
      .catch(() => undefined);
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      mounted.current = false;
      void unsub.then((stop) => stop?.());
      requestId.current += 1;
    };
  }, []);

  useLayoutEffect(() => {
    const target = focusTarget.current;
    if (
      target?.area === "catalog" &&
      !catalogHost?.contains(document.activeElement)
    ) {
      catalogHost
        ?.querySelector<HTMLElement>("h2")
        ?.focus({ preventScroll: true });
    }
    const row =
      target?.id &&
      Array.from(
        queue.current?.querySelectorAll<HTMLButtonElement>("[data-task-id]") ??
          [],
      ).find((button) => button.dataset.taskId === target.id);
    if (target?.area === "detail") {
      if (inspectorScroll.current) inspectorScroll.current.scrollTop = 0;
      if (detailPage.current) detailPage.current.scrollTop = 0;
      (localPage ? localHeading.current : detailHeading.current)?.focus({
        preventScroll: true,
      });
      if (row && row.getClientRects().length > 0) {
        row.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
    }
    if (target?.area === "list") {
      (row || search.current)?.focus();
    }
    if (target?.area === "toolbar") {
      const trigger = toolTrigger.current;
      if (trigger?.isConnected && !trigger.closest("[hidden]")) trigger.focus();
      else navigationToggle.current?.focus();
      toolTrigger.current = null;
    }
    focusTarget.current = null;
  }, [
    toolPanel,
    selectedId,
    localPage,
    navigationOpen,
    navigationToggle,
    catalogScope,
    catalogHost,
    projectPage,
    projectFilter,
  ]);

  const needsView = visible || searching;
  useEffect(() => {
    if (needsView) void refresh();
  }, [needsView, searchRefresh]);

  const previousMoreRequest = useRef(moreSearchHistory);
  useEffect(() => {
    if (previousMoreRequest.current === moreSearchHistory) return;
    previousMoreRequest.current = moreSearchHistory;
    if (searching) void history.more();
  }, [moreSearchHistory, searching, history.more]);

  useEffect(() => {
    const registered = view?.submissions?.entries.find(
      (entry) => `submission:${entry.input.id}` === selectedId,
    )?.taskId;
    if (
      registered &&
      (view?.active?.id === registered ||
        view?.entries.some((entry) => entry.id === registered))
    ) {
      setSelectedId((current) =>
        current === selectedId ? registered : current,
      );
    }
  }, [view, selectedId]);

  useEffect(() => {
    const dismissMenu = (event: Event) => {
      const menu = taskMenu.current;
      if (
        menu?.open &&
        event.target instanceof Node &&
        !menu.contains(event.target)
      )
        menu.open = false;
    };
    document.addEventListener("pointerdown", dismissMenu);
    document.addEventListener("focusin", dismissMenu);
    return () => {
      document.removeEventListener("pointerdown", dismissMenu);
      document.removeEventListener("focusin", dismissMenu);
    };
  }, []);

  const run = async (work: () => Promise<void>, scan = false) => {
    if (inFlight.current || readError) return;
    inFlight.current = true;
    setBusy(true);
    setActionError("");
    if (scan) setScanActionError(undefined);
    try {
      await work();
    } catch (error) {
      if (scan)
        setScanActionError({
          message: String(error),
          lastScanAt: view?.lastScanAt ?? null,
        });
      else setActionError(String(error));
    } finally {
      await refresh();
      inFlight.current = false;
      setBusy(false);
    }
  };

  const { localTask, tasks } = useMemo(
    () => workEntries(view, history.items),
    [view, history.items],
  );
  const searchItems = useMemo(
    () =>
      view && !readError && !readingView
        ? tasks
            .filter((entry) => {
              if (entry.local?.history) return !history.error;
              if (entry.local) return !view.ledgerError;
              if (entry.submission) return !view.submissionError;
              return !view.error && !view.configError && !view.scanError;
            })
            .map((entry): SearchResult => {
              const issue = entry.task.registration.issue;
              const status = taskStatus(entry, view);
              return {
                id: "task:" + entry.id,
                kind: "task",
                title: entry.task.source.title,
                subtitle: [issue && "#" + issue.number, status]
                  .filter(Boolean)
                  .join(" · "),
                detail: entry.task.source.note || null,
                ended: taskGroup(entry, view) === "ended",
              };
            })
        : [],
    [view, tasks, readError, readingView, history.error],
  );
  const searchError =
    readError ||
    view?.ledgerError ||
    view?.submissionError ||
    view?.error ||
    view?.configError ||
    view?.scanError ||
    history.error ||
    (history.unreadable ? "部分历史任务无法读取" : null);
  useEffect(() => {
    if (searching)
      onSearchIndex?.({
        results: searchItems,
        loading: (!view && !readError) || readingView || history.busy,
        error: searchError,
        more: history.before !== null,
      });
  }, [
    searching,
    onSearchIndex,
    searchItems,
    view,
    readError,
    history.busy,
    history.before,
    readingView,
    searchError,
  ]);

  useEffect(() => {
    if (!visible || !requestedAction || !view?.supported) return;
    if (requestedAction.kind === "toggleNavigation") {
      if (navigationOpen && detailNavigationToggle.current)
        restoreNavigationFocus.current = true;
      setNavigationOpen(!navigationOpen);
    } else if (requestedAction.kind === "create") {
      setCatalogScope(null);
      if (readError) setActionError("请先重新读取接单状态。");
      else if (view.submissions && view.settings) setCreating(true);
      else {
        focusTarget.current = { area: "detail" };
        setSelectedId(null);
        setLocalPage("new");
        setToolPanel(null);
      }
    } else if (requestedAction.kind === "project") {
      setCatalogScope(null);
      setSavedViewName("");
      setQuery("");
      setFilter("all");
      setProjectFilter(requestedAction.id);
      setSelectedId(null);
      setLocalPage(null);
      setToolPanel(null);
      setRunSelection(undefined);
      setCollapsed([]);
      if (compactNavigation) setNavigationOpen(false);
      focusTarget.current = { area: "list" };
    } else {
      const task = tasks.find((entry) => entry.id === requestedAction.id);
      if (task) {
        setCatalogScope(null);
        focusTarget.current = { area: "detail", id: task.id };
        setToolPanel(null);
        setRunSelection(undefined);
        setSelectedId(task.id);
        setLocalPage(task.local ? task : null);
        if (compactNavigation) setNavigationOpen(false);
      } else setActionError("该任务已从当前工作列表移出，请重新搜索。");
    }
    onActionHandled?.();
  }, [
    visible,
    requestedAction,
    view,
    tasks,
    readError,
    compactNavigation,
    navigationOpen,
    onActionHandled,
  ]);

  const projectPanel = projectWorkspace && (
    <div key="project" className="delivery-main" hidden={!projectPage}>
      {projectWorkspace}
    </div>
  );
  if (!view || !view.supported)
    return (
      <section
        className="delivery-workspace"
        aria-label="Teambition 接单工作台"
        data-navigation="closed"
        data-app-navigation
      >
        {projectPanel}
        {!projectPage && (
          <div className="delivery-loading">
            <p role={readError ? "alert" : "status"}>
              {readError
                ? `读取接单状态失败。${readError}`
                : view
                  ? "Teambition 接单在 Windows 可用。"
                  : "正在读取接单状态…"}
            </p>
            {readError && (
              <button
                type="button"
                className="ghost-button"
                onClick={() => void refresh()}
              >
                重新读取接单状态
              </button>
            )}
            {!appNavigation && onReturnToSessions && (
              <button
                type="button"
                className="ghost-button"
                onClick={onReturnToSessions}
              >
                返回会话
              </button>
            )}
          </div>
        )}
      </section>
    );

  const { settings, occupancy, active, entries } = view;
  const controlsBusy = busy || !!readError;
  const configuredProject = projects.find(
    (project) =>
      settings?.projectDir &&
      displayPath(project.path) === displayPath(settings.projectDir),
  );
  const sourceProjectId = configuredProject?.id ?? settings?.githubRepo;
  const taskProjectId = (entry: Entry) =>
    entry.local?.projectId ?? entry.task.flow?.projectId ?? sourceProjectId;
  const projectCounts = new Map<string, number>();
  if (onOpenProjectDirectory) {
    for (const project of projects) projectCounts.set(project.id, 0);
  }
  if (sourceProjectId) projectCounts.set(sourceProjectId, 0);
  for (const entry of tasks) {
    const id = taskProjectId(entry);
    if (id) projectCounts.set(id, (projectCounts.get(id) ?? 0) + 1);
  }
  const projectName = (id: string) =>
    projects.find((project) => project.id === id)?.name ?? id;
  // An empty or removed project still scopes a saved view to zero tasks.
  const scopedProject = projectFilter;
  const catalogOpen =
    catalogScope !== null &&
    catalogScope === view.workspaceScope &&
    !readError &&
    !view.configError;
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const grouped = groups.map((group) => {
    const items = tasks.filter((item) => taskGroup(item, view) === group.id);
    const scoped = scopedProject
      ? items.filter((item) => taskProjectId(item) === scopedProject)
      : items;
    return {
      ...group,
      count: items.length,
      scopedCount: scoped.length,
      matching: scoped.filter((item) => matchesTask(item, words)),
    };
  });
  const availableGroups = grouped.filter(
    (group) => filter === "all" || group.id === filter,
  );
  const shownGroups =
    display === "board" || display === "swimlane"
      ? availableGroups
      : availableGroups.filter((group) => group.matching.length > 0);
  const matchingTasks = shownGroups.flatMap((group) => group.matching);
  const lanes = new Map<string | null, Map<TaskGroup, Entry[]>>();
  if (display === "swimlane") {
    for (const group of shownGroups)
      for (const item of group.matching) {
        const key = taskProjectId(item) ?? null;
        const lane = lanes.get(key) ?? new Map<TaskGroup, Entry[]>();
        const cell = lane.get(group.id) ?? [];
        cell.push(item);
        lane.set(group.id, cell);
        lanes.set(key, lane);
      }
  }
  const shownTasks =
    display === "swimlane"
      ? [...lanes.values()].flatMap((lane) => [...lane.values()].flat())
      : shownGroups.flatMap((group) =>
          display === "list" && collapsed.includes(group.id)
            ? []
            : group.matching,
        );
  const selected =
    tasks.find((item) => item.id === selectedId) ??
    tasks.find((item) =>
      view.submissions?.entries.some(
        (submission) =>
          `submission:${submission.input.id}` === selectedId &&
          submission.taskId === item.id,
      ),
    ) ??
    (localPage && localPage !== "new" ? localPage : undefined);
  const selectedIndex = shownTasks.findIndex(
    (item) => item.id === selected?.id,
  );
  const originalParents = new Map(
    view.submissions?.entries
      .filter((entry) => entry.taskId)
      .map((entry) => [entry.taskId, entry.input.parentId]),
  );
  const parentFor = (entry: Entry) =>
    entry.submission?.input.parentId ??
    view.parentIds?.[entry.id] ??
    originalParents.get(entry.id);
  const children = selected
    ? tasks.filter(
        (entry) => entry.id !== selected.id && parentFor(entry) === selected.id,
      )
    : [];
  const parentTask = selected
    ? tasks.find((entry) => entry.id === parentFor(selected))
    : undefined;
  const canAddChild =
    selected &&
    !selected.local &&
    !selected.submission &&
    selected.task.eligible &&
    /^[a-f0-9]{24}$/.test(selected.id) &&
    view.submissions &&
    settings &&
    !readError &&
    !view.submissionError;
  const previousTask =
    selectedIndex > 0 ? shownTasks[selectedIndex - 1] : undefined;
  const nextTask =
    selectedIndex >= 0 ? shownTasks[selectedIndex + 1] : undefined;
  const selectedFlow = selected?.task.flow;
  const discussionReply = discussion.thread?.draft.replyTo;
  const inlineReply =
    discussionReply?.kind === "run"
      ? selectedFlow?.attempts.some(
          (run) =>
            run.step === discussionReply.step &&
            run.number === discussionReply.number,
        )
      : discussionReply?.kind === "message" &&
        discussion.thread?.view?.messages.some(
          (message) => message.id === discussionReply.id && !message.replyTo,
        );
  const selectedIsActive = !!active && selected?.id === active.id;
  const found =
    lookup &&
    (active?.id === lookup.id
      ? active
      : entries.find((item) => item.id === lookup.id));
  const inspectorOpen = !!(toolPanel || selected || localPage);
  const detailOpen = !!(selected || localPage) && !toolPanel;
  const localOpen = !!localPage && !toolPanel;
  const managedInspector =
    inspectorOpen && !localOpen && (!selected?.submission || toolPanel);
  const narrowDetail =
    narrowTask &&
    compactNavigation &&
    !!managedInspector &&
    detailOpen &&
    visible &&
    !catalogOpen &&
    !projectPage;
  const propertiesOpen = narrowDetail
    ? sheetTask === selected?.id
    : !propertiesHidden;
  const closeNavigation = () => {
    restoreNavigationFocus.current = true;
    setNavigationOpen(false);
  };
  const issue = selected?.task.registration.issue;
  const lastRun = selectedFlow?.attempts.at(-1);
  const configuredAgent = assignedAgent(selectedFlow ?? null, settings);
  const detectedTool = tools.find((tool) => tool.id === configuredAgent);
  const currentRunner =
    selectedIsActive &&
    !occupancy?.recoveryRequired &&
    !selectedFlow?.hold &&
    lastRun &&
    ["running", "processing"].includes(lastRun.outcome);
  const selectedProjectId = selected && taskProjectId(selected);
  const project = projects.find((item) => item.id === selectedProjectId);
  const recordedScan = view.lastScanAt
    ? Date.parse(view.lastScanAt)
    : Number.NaN;
  const hourlyScan =
    typeof view.lastScanSlot === "number"
      ? new Date(view.lastScanSlot * 3_600_000).getTime()
      : Number.NaN;
  const scanTime = Number.isFinite(recordedScan)
    ? recordedScan
    : Number.isFinite(hourlyScan)
      ? hourlyScan
      : null;
  const scanFailure =
    view.scanError ||
    (scanActionError?.lastScanAt === (view.lastScanAt ?? null)
      ? scanActionError?.message
      : "");
  const errors = [
    ...new Set(
      [
        readError,
        actionError,
        scanFailure,
        view.configError,
        view.error,
        view.ledgerError,
        view.submissionError,
      ].filter(Boolean),
    ),
  ];

  const status = readError
    ? "状态读取失败"
    : view.configError
      ? "接单配置需修复"
      : !settings
        ? "尚未设置接单来源"
        : !view.enabled
          ? "接单已暂停"
          : view.paused
            ? "夜间暂停 · 08:00 恢复"
            : view.scanning
              ? "正在扫描"
              : scanFailure
                ? "扫描失败"
                : view.error || view.ledgerError
                  ? "接单需核实"
                  : settings.previewOnly
                    ? "只读预览"
                    : "自动接单已启用";
  const statusTone =
    readError ||
    view.configError ||
    scanFailure ||
    view.error ||
    view.ledgerError
      ? "error"
      : !view.enabled || view.paused || settings?.previewOnly
        ? "neutral"
        : "active";

  const manual = occupancy && !occupancy.managed;
  const legacyRecovery =
    manual && occupancy.recoveryRequired && !localTask && !!onOpenManual;
  const waitingCount =
    grouped.find((group) => group.id === "queued")?.count ?? 0;
  const occupantTitle =
    active?.task.source.title ??
    occupancy?.title ??
    (occupancy?.planTask
      ? "已领取的任务方案"
      : manual
        ? "本地任务"
        : "Teambition 任务");
  const occupantStatus = occupancy?.recoveryRequired
    ? "重启后待核实"
    : active
      ? taskStatus(active, view)
      : occupancy?.managed && !occupancy.planTask
        ? "状态待核实"
        : occupancy
          ? (phaseLabels[occupancy.phase] ?? occupancy.phase)
          : "";
  const selectedStatus = selected && taskStatus(selected, view);
  const nextStep =
    selected && !selected.local && nextTaskStep(selected, view, occupantTitle);

  const selectTask = (id: string) => {
    setSheetTask(null);
    if (projectPage) onShowWork?.();
    setCatalogScope(null);
    if (compactNavigation && navigationOpen) setNavigationOpen(false);
    const local = tasks.find((task) => task.id === id && task.local);
    if (local && !renderLocalTask) {
      onOpenManual?.();
      return;
    }
    if (taskMenu.current) taskMenu.current.open = false;
    if (id === selectedId && !toolPanel && !projectPage) {
      if (compactNavigation && navigationOpen) {
        focusTarget.current = { area: "detail", id };
        return;
      }
      if (inspectorScroll.current) inspectorScroll.current.scrollTop = 0;
      if (detailPage.current) detailPage.current.scrollTop = 0;
      (localPage ? localHeading.current : detailHeading.current)?.focus({
        preventScroll: true,
      });
      return;
    }
    focusTarget.current = {
      area: "detail",
      id,
    };
    setToolPanel(null);
    setSelectedId(id);
    setLocalPage(local ?? null);
  };
  const openLocalTask = () => {
    if (projectPage) onShowWork?.();
    setCatalogScope(null);
    if (!renderLocalTask) {
      onOpenManual?.();
      return;
    }
    if (localTask) selectTask(localTask.id);
    else {
      focusTarget.current = { area: "detail" };
      setLocalPage("new");
      setSelectedId(null);
      setToolPanel(null);
    }
  };
  const closeInspector = () => {
    setSheetTask(null);
    focusTarget.current = {
      area: toolPanel ? (selected ? "detail" : "toolbar") : "list",
      id: selected?.id,
    };
    setToolPanel(null);
    if (!toolPanel) {
      setSelectedId(null);
      setLocalPage(null);
      setRunSelection(undefined);
    }
  };
  const showTool = (panel: Inspector, trigger?: HTMLElement) => {
    if (projectPage) onShowWork?.();
    setCatalogScope(null);
    if (toolPanel === panel) {
      closeInspector();
      return;
    }
    if (compactNavigation && navigationOpen) setNavigationOpen(false);
    toolTrigger.current = trigger ?? (document.activeElement as HTMLElement);
    focusTarget.current = { area: "detail" };
    setToolPanel(panel);
  };
  const act = (action: Action, detail = "") => {
    if (!selectedIsActive || !active?.task.flow) return;
    const flow = active.task.flow;
    const target =
      action === "confirmPlan" || action === "republishPlan"
        ? active.planVersion
        : flow.head;
    if (!target) return;
    void run(async () => {
      await invoke("delivery_action", {
        request: {
          id: active.id,
          revision: flow.revision,
          target,
          action,
          detail,
        },
      });
    });
  };

  const list = (items: Entry[]) => (
    <ul className="delivery-task-list">
      {items.map((item) => {
        const id = taskProjectId(item);
        return (
          <TaskRow
            key={item.id}
            entry={item}
            selected={selected?.id === item.id}
            view={view}
            projectLabel={
              id && id !== scopedProject ? projectName(id) : undefined
            }
            occupantTitle={occupantTitle}
            onSelect={() => selectTask(item.id)}
          />
        );
      })}
    </ul>
  );
  const openRun = (key: string | null) => {
    if (selected) setRunSelection({ id: selected.id, key });
  };
  const clearFilters = () => {
    setSavedViewName("");
    setQuery("");
    setFilter("all");
    setProjectFilter(null);
    search.current?.focus();
  };

  const currentViewLabel =
    savedViewName ||
    (scopedProject && projectName(scopedProject)) ||
    groups.find((group) => group.id === filter)?.label ||
    "全部任务";
  const closeCatalog = () => {
    setCatalogScope(null);
    const opener = navigationOpen
      ? workSidebar.current?.querySelector<HTMLElement>(
          '[aria-label="全部视图"]',
        )
      : navigationToggle.current;
    opener?.focus();
  };
  const chooseView = (next: TaskFilter, project: string | null = null) => {
    if (projectPage) onShowWork?.();
    setCatalogScope(null);
    setSavedViewName("");
    setSelectedId(null);
    setLocalPage(null);
    setRunSelection(undefined);
    setToolPanel(null);
    setFilter(next);
    setProjectFilter(project);
    if (compactNavigation && navigationOpen) {
      setNavigationOpen(false);
      navigationToggle.current?.focus();
    }
  };
  const focusSearch = () => {
    setCatalogScope(null);
    if (catalogOpen) {
      focusTarget.current = { area: "list" };
      return;
    }
    if (!inspectorOpen) {
      search.current?.focus();
      return;
    }
    focusTarget.current = { area: "list" };
    setSelectedId(null);
    setLocalPage(null);
    setRunSelection(undefined);
    setToolPanel(null);
  };

  const queueReadError =
    readError || view.ledgerError || view.submissionError || view.error;
  const queueUncertain = queueReadError || view.configError || scanFailure;
  const scanDisabled = controlsBusy || view.paused || view.scanning;
  const scanNow = () => void run(() => invoke<void>("scan_delivery_now"), true);
  const intakeTools = (
    <>
      {settings && (
        <button
          type="button"
          className="delivery-toolbar-button"
          aria-expanded={toolPanel === "lookup"}
          onClick={(event) => showTool("lookup", event.currentTarget)}
        >
          查单
        </button>
      )}
      {settings && view.enabled && (
        <button
          type="button"
          className="delivery-toolbar-button delivery-scan-button"
          disabled={scanDisabled}
          title={view.paused ? "北京时间 08:00 恢复扫描" : "立即扫描"}
          aria-label={view.scanning ? "扫描中…" : "立即扫描"}
          onClick={scanNow}
        >
          <DeliveryIcon name="sync" />
          <span>{view.scanning ? "扫描中…" : "立即扫描"}</span>
        </button>
      )}
      {appearance}
    </>
  );

  return (
    <section
      className="delivery-workspace"
      {...panes.rootProps}
      data-narrow-detail={narrowDetail || undefined}
      aria-label="Teambition 接单工作台"
      data-navigation={navigationOpen ? "open" : "closed"}
      data-compact={compactNavigation || undefined}
      data-app-navigation={appNavigation || undefined}
      onKeyDown={(event) => {
        if (event.defaultPrevented || event.nativeEvent.isComposing) return;
        if (event.key !== "Escape") return;
        if (compactNavigation && navigationOpen) {
          closeNavigation();
        } else if (projectPage) return;
        else if (catalogOpen) closeCatalog();
        else if (inspectorOpen) closeInspector();
      }}
    >
      {!appNavigation && (
        <aside className="delivery-rail" aria-label="应用导航">
          <div className="delivery-rail-workspace" title="AgentTerm">
            <DeliveryIcon name="terminal" />
          </div>
          <div className="delivery-rail-actions">
            {(view.submissions || renderLocalTask) && (
              <button
                type="button"
                aria-label="新建任务"
                title="新建任务"
                onClick={() => {
                  if (view.submissions && settings) {
                    setCreating(true);
                    return;
                  }
                  focusTarget.current = { area: "detail" };
                  setLocalPage("new");
                  setSelectedId(null);
                  setToolPanel(null);
                }}
              >
                <DeliveryIcon name="local" />
              </button>
            )}
            <button
              type="button"
              aria-label="搜索任务"
              title="搜索任务"
              onClick={focusSearch}
            >
              <DeliveryIcon name="search" />
            </button>
          </div>
          <nav className="delivery-rail-nav" aria-label="工作区导航">
            <button
              ref={navigationToggle}
              type="button"
              aria-current="page"
              aria-expanded={navigationOpen}
              aria-controls="delivery-work-navigation"
              title="展开或收起工作导航"
              onClick={() => setNavigationOpen(!navigationOpen)}
            >
              <DeliveryIcon name="list" />
              <small>工作</small>
            </button>
            {onOpenManual && !renderLocalTask && (
              <button
                type="button"
                onClick={onOpenManual}
                aria-label="本地任务"
                title="本地任务"
              >
                <DeliveryIcon name="local" />
                <small>本地</small>
              </button>
            )}
            {onReturnToSessions && (
              <button
                type="button"
                onClick={onReturnToSessions}
                aria-label="返回会话"
                title="返回会话"
              >
                <DeliveryIcon name="terminal" />
                <small>会话</small>
              </button>
            )}
            {onOpenSchedule && (
              <button
                type="button"
                onClick={onOpenSchedule}
                aria-label="定时任务"
                title="定时任务"
              >
                <DeliveryIcon name="schedule" />
                <small>定时</small>
              </button>
            )}
          </nav>
          <div className="delivery-rail-bottom">
            <button
              type="button"
              aria-label="接单设置"
              title="接单设置"
              aria-expanded={toolPanel === "settings"}
              onClick={(event) => showTool("settings", event.currentTarget)}
            >
              <DeliveryIcon name="sliders" />
            </button>
          </div>
        </aside>
      )}

      {compactNavigation && navigationOpen && (
        <button
          type="button"
          className="delivery-navigation-backdrop"
          aria-label="收起工作导航"
          onClick={closeNavigation}
        />
      )}
      <aside
        ref={workSidebar}
        className="delivery-sidebar"
        id="delivery-work-navigation"
        aria-label="工作导航"
        hidden={!navigationOpen}
      >
        <div className="delivery-sidebar-title">
          <h2>工作</h2>
          {narrowDetail && navigationOpen && (
            <button
              type="button"
              className="delivery-icon-button"
              aria-label="关闭工作导航"
              onClick={closeNavigation}
            >
              <DeliveryIcon name="close" />
            </button>
          )}
        </div>
        <WorkInbox
          scope={view.workspaceScope}
          visible={visible && navigationOpen}
          sourceError={readError || view.configError}
          onOpenTask={(id) => {
            if (tasks.some((task) => task.id === id)) selectTask(id);
            else setActionError("这条通知对应的任务已离开当前工作列表。");
          }}
        />
        {legacyRecovery && (
          <button
            type="button"
            onClick={onOpenManual}
            aria-label="核实本地任务"
          >
            <StatusMark tone="waiting" />
            <span title={occupantTitle}>{occupantTitle}</span>
            <small>待核实</small>
          </button>
        )}
        <details className="delivery-sidebar-section" open>
          <summary>
            视图 <DeliveryIcon name="next" />
          </summary>
          <nav className="delivery-view-list" aria-label="任务视图">
            <button
              type="button"
              aria-current={
                !projectPage &&
                filter === "all" &&
                !scopedProject &&
                !catalogOpen &&
                !savedViewName
                  ? "page"
                  : undefined
              }
              onClick={() => chooseView("all")}
            >
              <DeliveryIcon name="inbox" />
              <span>全部任务</span>
              <span className="delivery-count">{tasks.length}</span>
            </button>
            {onOpenManagedPlans && (
              <button type="button" onClick={onOpenManagedPlans}>
                <DeliveryIcon name="local" />
                <span>任务方案</span>
              </button>
            )}
            {grouped.map((group) => (
              <button
                key={group.id}
                type="button"
                aria-current={
                  !projectPage &&
                  filter === group.id &&
                  !scopedProject &&
                  !catalogOpen &&
                  !savedViewName
                    ? "page"
                    : undefined
                }
                onClick={() => chooseView(group.id)}
              >
                <StatusMark tone={groupTone[group.id]} />
                <span>{group.label}</span>
                <span className="delivery-count">{group.count}</span>
              </button>
            ))}
          </nav>
        </details>

        {view.workspaceScope && !readError && !view.configError && (
          <SavedWorkViews
            scope={settings}
            current={{ filter, projectFilter, query, display }}
            catalogHost={catalogHost}
            catalogOpen={catalogOpen}
            onCloseCatalog={closeCatalog}
            onOpenCatalog={() => {
              if (projectPage) onShowWork?.();
              focusTarget.current = { area: "catalog" };
              setCatalogScope(view.workspaceScope);
              setToolPanel(null);
              setSelectedId(null);
              setLocalPage(null);
              if (compactNavigation) setNavigationOpen(false);
            }}
            onApply={(snapshot, name) => {
              chooseView(snapshot.filter, snapshot.projectFilter);
              if (catalogOpen) focusTarget.current = { area: "list" };
              setSavedViewName(name);
              setQuery(snapshot.query);
              chooseDisplay(snapshot.display);
              setCollapsed([]);
            }}
          />
        )}

        <details className="delivery-sidebar-section" open>
          <summary>
            项目 <DeliveryIcon name="next" />
          </summary>
          {projectCounts.size ? (
            <nav className="delivery-view-list" aria-label="项目视图">
              {[...projectCounts].map(([id, count]) => (
                <button
                  key={id}
                  type="button"
                  aria-current={
                    !projectPage &&
                    scopedProject === id &&
                    !catalogOpen &&
                    !savedViewName
                      ? "page"
                      : undefined
                  }
                  onClick={() => {
                    if (
                      onOpenProjectDirectory &&
                      projects.some((p) => p.id === id)
                    ) {
                      if (compactNavigation) setNavigationOpen(false);
                      onOpenProjectDirectory(id);
                    } else chooseView("all", id);
                  }}
                  title={projectName(id)}
                >
                  <DeliveryIcon name="folder" />
                  <span>{projectName(id)}</span>
                  <span className="delivery-count">{count}</span>
                </button>
              ))}
            </nav>
          ) : (
            <button
              type="button"
              className="delivery-text-button"
              onClick={(event) => showTool("settings", event.currentTarget)}
            >
              设置接单项目
            </button>
          )}
          {onOpenProjectDirectory && (
            <div className="delivery-view-list">
              <button
                type="button"
                aria-current={projectPage ? "page" : undefined}
                onClick={() => {
                  if (compactNavigation) setNavigationOpen(false);
                  onOpenProjectDirectory(null);
                }}
              >
                <DeliveryIcon name="folder" />
                <span>全部项目</span>
              </button>
            </div>
          )}
        </details>

        <footer className="delivery-source-status">
          <strong>Teambition 接单</strong>
          <span
            className="delivery-scan-status"
            data-tone={statusTone}
            role="status"
          >
            {status}
          </span>
          {scanTime !== null && (
            <span className="delivery-scan-time" title="北京时间">
              上次扫描 {beijingTime.format(new Date(scanTime))}
            </span>
          )}
        </footer>
      </aside>

      {navigationOpen && !compactNavigation && (
        <WorkPaneResize
          {...panes.navigation}
          controls="delivery-work-navigation"
        />
      )}
      {projectPanel}
      <div
        className="delivery-main"
        hidden={projectPage}
        inert={(narrowDetail && navigationOpen) || undefined}
      >
        <div
          className="work-view-catalog-host"
          ref={setCatalogHost}
          hidden={!catalogOpen}
        />
        <header className="delivery-header" hidden={detailOpen || catalogOpen}>
          <div className="delivery-heading">
            <div className="delivery-heading-copy">
              <DeliveryIcon name={scopedProject ? "folder" : "list"} />
              <h1 title={currentViewLabel}>{currentViewLabel}</h1>
            </div>
            <span className="delivery-count">{matchingTasks.length}</span>
          </div>
          {!navigationOpen && (
            <span
              className="delivery-compact-status delivery-scan-status"
              data-tone={statusTone}
              role="status"
            >
              {status}
            </span>
          )}
          <div
            className="delivery-toolbar"
            role="group"
            aria-label="任务工具栏"
          >
            <form
              onSubmit={(event) => event.preventDefault()}
              role="search"
              className="delivery-search"
            >
              <DeliveryIcon name="search" />
              <input
                ref={search}
                type="search"
                aria-label="搜索已同步任务"
                placeholder="搜索任务或 Issue"
                value={query}
                maxLength={140}
                onChange={(event) => setQuery(event.target.value)}
              />
            </form>
            <div className="delivery-filter-control">
              <DeliveryIcon name="filter" />
              <select
                aria-label="筛选任务状态"
                className="delivery-filter"
                value={filter}
                onChange={(event) =>
                  setFilter(event.target.value as TaskFilter)
                }
              >
                <option value="all">全部状态</option>
                {grouped.map((group) => (
                  <option key={group.id} value={group.id}>
                    {group.label} ({group.scopedCount})
                  </option>
                ))}
              </select>
            </div>
            <div
              className="delivery-display"
              role="group"
              aria-label="任务显示方式"
            >
              {displayModes.map((mode) => (
                <button
                  type="button"
                  key={mode.id}
                  className="delivery-icon-button"
                  aria-label={mode.name}
                  title={mode.name}
                  aria-pressed={display === mode.id}
                  onClick={() => chooseDisplay(mode.id)}
                >
                  <DeliveryIcon name={mode.icon} />
                </button>
              ))}
            </div>
            {!settings && !view.configError && (
              <button
                type="button"
                className="delivery-toolbar-button"
                onClick={(event) => showTool("settings", event.currentTarget)}
              >
                配置接单
              </button>
            )}
            {intakeTools}
          </div>
        </header>

        {errors.length > 0 && (
          <div className="delivery-errors">
            <div>
              {errors.map((reason) => (
                <p key={reason} role="alert">
                  {reason}
                </p>
              ))}
            </div>
            {view.configError && toolPanel !== "settings" && (
              <button
                type="button"
                className="delivery-text-button"
                onClick={(event) => showTool("settings", event.currentTarget)}
              >
                检查接单配置
              </button>
            )}
            {scanFailure &&
              settings &&
              view.enabled &&
              !view.configError &&
              !readError && (
                <button
                  type="button"
                  className="delivery-text-button"
                  disabled={scanDisabled}
                  onClick={scanNow}
                  title={view.paused ? "北京时间 08:00 恢复扫描" : undefined}
                >
                  重试扫描
                </button>
              )}
            {queueReadError && (
              <button
                type="button"
                className="ghost-button"
                onClick={() => void refresh()}
              >
                重新读取
              </button>
            )}
          </div>
        )}

        <div
          className="delivery-board"
          hidden={catalogOpen}
          data-panel={detailOpen ? "task" : toolPanel ? "tool" : undefined}
          data-display={display}
        >
          <section
            className="delivery-queue"
            aria-label="接单队列"
            hidden={inspectorOpen}
            ref={queue}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.defaultPrevented)
                return;
              const current = (
                event.target as HTMLElement
              ).closest<HTMLButtonElement>("[data-task-id]");
              if (!current) return;
              if (event.key === "Escape" && selected) {
                event.stopPropagation();
                closeInspector();
                return;
              }
              if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
              const rows = Array.from(
                queue.current?.querySelectorAll<HTMLButtonElement>(
                  "[data-task-id]",
                ) ?? [],
              );
              const offset = event.key === "ArrowUp" ? -1 : 1;
              const target = rows[rows.indexOf(current) + offset];
              if (target) {
                event.preventDefault();
                target.focus();
              }
            }}
          >
            {(occupancy || active) && (
              <section
                className="delivery-occupancy"
                aria-label="本机执行"
                data-tone={occupancy?.recoveryRequired ? "waiting" : undefined}
              >
                <span className="delivery-occupancy-icon">
                  <DeliveryIcon name="local" />
                </span>
                <div className="delivery-occupancy-copy">
                  <div className="delivery-occupancy-heading">
                    <strong title={occupantTitle}>{occupantTitle}</strong>
                    <span
                      className="delivery-pill"
                      data-tone={
                        occupancy?.recoveryRequired
                          ? "waiting"
                          : active
                            ? taskTone(active, view)
                            : "neutral"
                      }
                    >
                      {occupantStatus}
                    </span>
                  </div>
                  <span className="delivery-occupancy-label">
                    占用本机执行位
                    {waitingCount > 0 && ` · ${waitingCount} 项任务等待`}
                  </span>
                </div>
                {manual && (renderLocalTask || onOpenManual) && (
                  <button
                    type="button"
                    className="delivery-toolbar-button"
                    onClick={openLocalTask}
                  >
                    查看本地任务
                    <DeliveryIcon name="right" />
                  </button>
                )}
                {occupancy?.planTask && onOpenManagedPlans && (
                  <button
                    type="button"
                    className="delivery-toolbar-button"
                    onClick={onOpenManagedPlans}
                  >
                    查看任务方案
                  </button>
                )}
                {active && (
                  <button
                    type="button"
                    className="delivery-text-button"
                    onClick={() => selectTask(active.id)}
                  >
                    查看当前任务
                  </button>
                )}
              </section>
            )}
            <div className="delivery-list-scroll">
              {(history.error || history.unreadable > 0) && (
                <div className="delivery-history-feedback" role="status">
                  <span>
                    {history.error
                      ? `本地历史暂不可读：${history.error}`
                      : `${history.unreadable} 份历史记录未能读取，原件保留`}
                  </span>
                  <button
                    type="button"
                    className="delivery-text-button"
                    disabled={history.busy}
                    onClick={() => void history.refresh()}
                  >
                    重读本地历史
                  </button>
                </div>
              )}
              {matchingTasks.length ||
              (display === "board" &&
                tasks.length &&
                !query.trim() &&
                filter === "all" &&
                !scopedProject) ? (
                display === "table" ? (
                  <table className="delivery-table" aria-label="任务表格">
                    <thead>
                      <tr>
                        {["任务", "状态", "负责人", "项目"].map((name) => (
                          <th key={name} scope="col">
                            {name}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {matchingTasks.map((item) => {
                        const id = taskProjectId(item);
                        const runner =
                          item.id === view.active?.id &&
                          assignedAgent(item.task.flow, view.settings);
                        const issue = item.task.registration.issue;
                        return (
                          <tr key={item.id}>
                            <th scope="row">
                              <button
                                type="button"
                                data-task-id={item.id}
                                onClick={() => selectTask(item.id)}
                              >
                                {issue && <small>#{issue.number} </small>}
                                {item.task.source.title}
                              </button>
                            </th>
                            <td>{taskStatus(item, view)}</td>
                            <td>
                              {item.local?.owner ||
                                (runner ? agents[runner] : "—")}
                            </td>
                            <td>{id ? projectName(id) : "—"}</td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                ) : display === "swimlane" ? (
                  <table
                    className="delivery-swimlane"
                    aria-label="项目任务泳道"
                  >
                    <thead>
                      <tr>
                        <th scope="col">项目</th>
                        {shownGroups.map((group) => (
                          <th scope="col" key={group.id}>
                            {group.label}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {[...lanes].map(([id, lane]) => (
                        <tr key={id === null ? "none" : "project:" + id}>
                          <th scope="row">{id ? projectName(id) : "无项目"}</th>
                          {shownGroups.map((group) => (
                            <td key={group.id}>
                              {lane.has(group.id)
                                ? list(lane.get(group.id)!)
                                : "—"}
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                ) : (
                  <div className="delivery-groups">
                    {shownGroups.map((group) => {
                      const expanded =
                        display === "board" || !collapsed.includes(group.id);
                      const headingId = `delivery-group-${group.id}`;
                      const itemsId = `${headingId}-items`;
                      return (
                        <section
                          key={group.id}
                          aria-labelledby={headingId}
                          className="delivery-group"
                          data-group={group.id}
                        >
                          <div className="delivery-group-heading">
                            {display === "list" && (
                              <button
                                type="button"
                                className="delivery-icon-button delivery-group-toggle"
                                aria-label={`${expanded ? "收起" : "展开"}${group.label}`}
                                aria-expanded={expanded}
                                aria-controls={itemsId}
                                onClick={() =>
                                  setCollapsed((prior) =>
                                    expanded
                                      ? [...prior, group.id]
                                      : prior.filter((id) => id !== group.id),
                                  )
                                }
                              >
                                <DeliveryIcon
                                  name={expanded ? "next" : "right"}
                                />
                              </button>
                            )}
                            <StatusMark tone={groupTone[group.id]} />
                            <h2 id={headingId}>{group.label}</h2>
                            <span className="delivery-count">
                              {group.matching.length}
                            </span>
                          </div>
                          <div id={itemsId} hidden={!expanded}>
                            {expanded &&
                              (group.matching.length ? (
                                list(group.matching)
                              ) : (
                                <p className="delivery-group-empty">暂无任务</p>
                              ))}
                          </div>
                        </section>
                      );
                    })}
                  </div>
                )
              ) : filter !== "all" || query.trim() || scopedProject ? (
                <div className="delivery-list-empty">
                  <p>没有符合当前条件的任务。</p>
                  <button
                    className="delivery-text-button"
                    onClick={clearFilters}
                  >
                    清除筛选
                  </button>
                </div>
              ) : (
                <div className="delivery-list-empty">
                  <p>
                    {queueUncertain
                      ? "暂时无法确认队列状态。"
                      : settings
                        ? scanTime === null
                          ? "首次扫描后显示符合条件的子任务。"
                          : "当前没有待接手的子任务。"
                        : "配置 Teambition 来源后即可查看队列。"}
                  </p>
                  {settings && view.enabled && !queueUncertain ? (
                    <button
                      type="button"
                      className="delivery-text-button"
                      disabled={controlsBusy || view.scanning || view.paused}
                      title={
                        view.paused ? "北京时间 08:00 恢复查单" : undefined
                      }
                      onClick={(event) =>
                        showTool("lookup", event.currentTarget)
                      }
                    >
                      按原单查找
                    </button>
                  ) : (
                    !queueUncertain && (
                      <button
                        type="button"
                        className="delivery-text-button"
                        onClick={(event) =>
                          showTool("settings", event.currentTarget)
                        }
                      >
                        设置接单来源
                      </button>
                    )
                  )}
                </div>
              )}
              {history.before !== null && (
                <button
                  type="button"
                  className="delivery-history-more delivery-text-button"
                  disabled={history.busy}
                  onClick={() => void history.more()}
                >
                  {history.busy ? "正在读取…" : "加载更早的本地任务"}
                </button>
              )}
            </div>
          </section>

          {localOpen && renderLocalTask && (
            <section
              className="delivery-inspector delivery-local-page"
              data-page
              data-properties={propertiesHidden ? "hidden" : undefined}
              aria-label="本地任务详情"
            >
              {!propertiesHidden && <WorkPaneResize {...panes.properties} />}
              <div
                className="delivery-inspector-bar"
                ref={localHeading}
                tabIndex={-1}
              >
                <button
                  type="button"
                  className="delivery-toolbar-button delivery-back"
                  aria-label="返回队列"
                  onClick={closeInspector}
                >
                  <DeliveryIcon name="right" />
                  <span>{currentViewLabel}</span>
                </button>
                <div className="delivery-inspector-reference">
                  <span>本地</span>
                  {localPage === "new"
                    ? "新建任务计划"
                    : selected?.task.source.title}
                </div>
                <button
                  type="button"
                  className="delivery-icon-button"
                  aria-label={
                    propertiesHidden ? "显示任务属性" : "隐藏任务属性"
                  }
                  onClick={() => setPropertiesHidden(!propertiesHidden)}
                >
                  <DeliveryIcon name="panel" />
                </button>
              </div>
              {renderLocalTask(
                localPage === "new" ? null : (localPage?.local ?? null),
                () => void refresh(),
                (snapshot) => {
                  const task = snapshot.ledger.active;
                  if (!task || !snapshot.document) return;
                  const item: Entry = {
                    id: `local:${snapshot.ledger.generation}:${task.taskId}`,
                    local: {
                      taskId: task.taskId,
                      generation: snapshot.ledger.generation,
                      projectId: task.projectId,
                      owner: snapshot.document.plan.owner,
                    },
                    planVersion: null,
                    observedOnly: true,
                    task: {
                      source: { title: snapshot.document.plan.goal, note: "" },
                      eligible: true,
                      registration: { state: "local" },
                      flow: null,
                    },
                  };
                  setSelectedId(item.id);
                  setLocalPage(item);
                },
              )}
            </section>
          )}
          {selected?.submission && !toolPanel && view.submissions && (
            <SubmissionDetail
              key={selected.id}
              propertyDivider={
                <WorkPaneResize
                  {...panes.properties}
                  controls="submission-properties"
                />
              }
              entry={selected.submission}
              context={view.submissions.context}
              settings={settings}
              paused={view.paused}
              enabled={view.enabled}
              onBack={closeInspector}
              onChanged={() => void refresh()}
              onOpenSettings={() => showTool("settings")}
            />
          )}
          {managedInspector && (
            <section
              className="delivery-inspector"
              data-page={detailOpen || undefined}
              data-properties={propertiesHidden ? "hidden" : undefined}
              aria-labelledby="delivery-detail-heading"
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.defaultPrevented)
                  return;
                if (event.key === "Escape") {
                  event.stopPropagation();
                  if (taskMenu.current?.open) {
                    taskMenu.current.open = false;
                    taskMenu.current.querySelector("summary")?.focus();
                    return;
                  }
                  closeInspector();
                  return;
                }
                if (
                  toolPanel ||
                  event.altKey ||
                  event.ctrlKey ||
                  event.metaKey ||
                  event.shiftKey ||
                  (event.target as HTMLElement).closest(
                    "input, textarea, select, [contenteditable]",
                  )
                )
                  return;
                const task =
                  event.key.toLowerCase() === "k"
                    ? previousTask
                    : event.key.toLowerCase() === "j"
                      ? nextTask
                      : undefined;
                if (task) {
                  event.preventDefault();
                  selectTask(task.id);
                }
              }}
            >
              <div className="delivery-inspector-bar">
                <button
                  type="button"
                  ref={narrowDetail ? detailNavigationToggle : undefined}
                  className={
                    narrowDetail
                      ? "delivery-icon-button"
                      : "delivery-toolbar-button delivery-back"
                  }
                  aria-label={
                    narrowDetail
                      ? "展开工作导航"
                      : toolPanel
                        ? "返回"
                        : "返回队列"
                  }
                  title={
                    narrowDetail
                      ? "展开工作导航"
                      : toolPanel
                        ? "返回"
                        : "返回队列（Esc）"
                  }
                  aria-expanded={narrowDetail ? navigationOpen : undefined}
                  aria-controls={
                    narrowDetail ? "delivery-work-navigation" : undefined
                  }
                  onClick={
                    narrowDetail
                      ? () => setNavigationOpen(true)
                      : closeInspector
                  }
                >
                  <DeliveryIcon name={narrowDetail ? "panel" : "right"} />
                  {!narrowDetail && (
                    <span>{toolPanel ? "返回" : currentViewLabel}</span>
                  )}
                </button>
                {!toolPanel && selected && (
                  <>
                    <div
                      className="delivery-inspector-reference"
                      title={selected.task.source.title}
                    >
                      <span>{issue ? `#${issue.number}` : "Teambition"}</span>
                      {selected.task.source.title}
                    </div>
                    <div className="delivery-detail-tools">
                      <details className="delivery-task-menu" ref={taskMenu}>
                        <summary aria-label="更多任务操作" title="更多任务操作">
                          <DeliveryIcon name="more" />
                        </summary>
                        <div
                          className="delivery-task-menu-content"
                          role="group"
                          aria-label="任务操作"
                          onClick={(event) => {
                            if (
                              (event.target as HTMLElement).closest("button") &&
                              taskMenu.current
                            )
                              taskMenu.current.open = false;
                          }}
                        >
                          {narrowDetail && (
                            <button
                              type="button"
                              className="delivery-text-button"
                              onClick={closeInspector}
                            >
                              返回队列
                            </button>
                          )}
                          <div
                            className="delivery-neighbours"
                            aria-label="切换任务"
                          >
                            <button
                              type="button"
                              className="delivery-icon-button"
                              aria-label="上一项任务"
                              title="上一项任务（K）"
                              disabled={!previousTask}
                              onClick={() =>
                                previousTask && selectTask(previousTask.id)
                              }
                            >
                              <DeliveryIcon name="previous" />
                            </button>
                            <button
                              type="button"
                              className="delivery-icon-button"
                              aria-label="下一项任务"
                              title="下一项任务（J）"
                              disabled={!nextTask}
                              onClick={() =>
                                nextTask && selectTask(nextTask.id)
                              }
                            >
                              <DeliveryIcon name="next" />
                            </button>
                            {selectedIndex >= 0 && (
                              <span className="delivery-position">
                                {selectedIndex + 1} / {shownTasks.length}
                              </span>
                            )}
                          </div>
                          {intakeTools}
                        </div>
                      </details>
                      <button
                        type="button"
                        className="delivery-icon-button"
                        aria-label="切换任务属性"
                        title="切换任务属性"
                        aria-expanded={propertiesOpen}
                        aria-controls="delivery-task-properties"
                        onClick={() => {
                          if (narrowDetail)
                            setSheetTask(propertiesOpen ? null : selected.id);
                          else setPropertiesHidden(!propertiesHidden);
                        }}
                      >
                        <DeliveryIcon name="panel" />
                      </button>
                    </div>
                  </>
                )}
              </div>

              {toolPanel === "settings" ? (
                <div
                  className="delivery-inspector-scroll"
                  ref={inspectorScroll}
                >
                  <h2
                    id="delivery-detail-heading"
                    className="delivery-detail-title"
                    ref={detailHeading}
                    tabIndex={-1}
                  >
                    接单设置
                  </h2>
                  {settings && (
                    <>
                      <div className="delivery-settings-meta">
                        <strong>{settings.githubRepo}</strong>
                        <span>
                          {settings.sourceExecutor} ·{" "}
                          {settings.onlyTaskIds.length
                            ? `指定 ${settings.onlyTaskIds.length} 张子任务`
                            : "本人未完成子任务"}{" "}
                          · 北京时间 08:00–22:00 整点扫描
                        </span>
                      </div>
                      <div className="delivery-links">
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={controlsBusy || view.scanning}
                          onClick={() =>
                            void run(() =>
                              invoke<void>("set_delivery_enabled", {
                                version: settings.version,
                                enabled: !view.enabled,
                              }),
                            )
                          }
                        >
                          {view.enabled ? "暂停接单" : "恢复接单"}
                        </button>
                        <button
                          className="ghost-button"
                          type="button"
                          onClick={() => {
                            setActionError("");
                            void refresh();
                          }}
                        >
                          刷新接单状态
                        </button>
                      </div>
                    </>
                  )}
                  {view.configError ? (
                    <p className="delivery-settings-meta">
                      本机配置 <code>{view.configPath}</code>
                    </p>
                  ) : (
                    <DeliverySetup
                      key={settings?.version ?? "first-setup"}
                      projects={projects}
                      settings={settings}
                      busy={controlsBusy || view.scanning}
                      onSave={(request) =>
                        void run(async () => {
                          await invoke("setup_delivery", { request });
                          setLookup(undefined);
                          closeInspector();
                        })
                      }
                    />
                  )}
                </div>
              ) : toolPanel === "lookup" ? (
                <div
                  className="delivery-inspector-scroll"
                  ref={inspectorScroll}
                >
                  <h2
                    id="delivery-detail-heading"
                    className="delivery-detail-title"
                    ref={detailHeading}
                    tabIndex={-1}
                  >
                    查找任务
                  </h2>
                  <form
                    className="delivery-lookup"
                    onSubmit={(event) => {
                      event.preventDefault();
                      void run(async () => {
                        setLookup(undefined);
                        setLookup(
                          await invoke<Lookup>("lookup_delivery_task", {
                            input: lookupInput,
                          }),
                        );
                      });
                    }}
                  >
                    <label>
                      Teambition 链接或任务 ID
                      <input
                        value={lookupInput}
                        onChange={(event) => {
                          setLookupInput(event.target.value);
                          setLookup(undefined);
                        }}
                        maxLength={512}
                        disabled={busy}
                      />
                    </label>
                    <button
                      type="submit"
                      className="primary-button"
                      disabled={
                        controlsBusy ||
                        view.paused ||
                        view.scanning ||
                        !lookupInput.trim()
                      }
                    >
                      查找任务
                    </button>
                  </form>
                  {view.paused && (
                    <p className="delivery-detail-meta">
                      北京时间 08:00 恢复查单。
                    </p>
                  )}
                  {lookup && (
                    <div className="delivery-lookup-result">
                      <p role="status">
                        {lookup.title && <strong>{lookup.title} · </strong>}
                        {found ? taskStatus(found, view) : lookup.reason}
                      </p>
                      {found && (
                        <button
                          type="button"
                          className="ghost-button"
                          onClick={() => selectTask(found.id)}
                        >
                          查看任务
                        </button>
                      )}
                    </div>
                  )}
                </div>
              ) : (
                selected && (
                  <div className="delivery-detail-page" ref={detailPage}>
                    {!narrowDetail && !propertiesHidden && (
                      <WorkPaneResize
                        {...panes.properties}
                        controls="delivery-task-properties"
                      />
                    )}
                    <div
                      className="delivery-detail-content"
                      ref={inspectorScroll}
                    >
                      <div className="delivery-inspector-scroll">
                        <h2
                          id="delivery-detail-heading"
                          className="delivery-detail-title"
                          ref={detailHeading}
                          tabIndex={-1}
                        >
                          {selected.task.source.title}
                        </h2>
                        <section
                          className="delivery-source-note"
                          aria-label="原任务说明"
                        >
                          {selected.task.source.note ? (
                            <AcpRichText text={selected.task.source.note} />
                          ) : (
                            <p className="delivery-property-empty">
                              原任务没有补充说明。
                            </p>
                          )}
                        </section>
                        {(children.length > 0 || canAddChild) && (
                          <section
                            className="delivery-children"
                            aria-label="子任务"
                          >
                            {children.length > 0 && (
                              <>
                                <h3>
                                  子任务 <span>{children.length}</span>
                                </h3>
                                <ul>
                                  {children.map((child) => (
                                    <li key={child.id}>
                                      <button
                                        type="button"
                                        onClick={() => selectTask(child.id)}
                                      >
                                        <StatusMark
                                          tone={taskTone(child, view)}
                                        />
                                        <span>{child.task.source.title}</span>
                                        <small>{taskStatus(child, view)}</small>
                                      </button>
                                    </li>
                                  ))}
                                </ul>
                              </>
                            )}
                            {canAddChild && (
                              <button
                                className="delivery-text-button"
                                type="button"
                                onClick={() =>
                                  setCreating({
                                    id: selected.id,
                                    title: selected.task.source.title,
                                  })
                                }
                              >
                                <DeliveryIcon name="plus" />
                                添加子任务
                              </button>
                            )}
                          </section>
                        )}
                        {selectedFlow?.plan ? (
                          <details
                            className="delivery-plan"
                            key={selected.id}
                            open={selectedFlow.stage === "planApproval"}
                          >
                            <summary>
                              方案与工作项{" "}
                              <span>{selectedFlow.plan.items.length}</span>
                              <DeliveryIcon name="next" />
                            </summary>
                            <TaskPlan entry={selected} />
                          </details>
                        ) : (
                          <p className="delivery-plan-empty">
                            <DeliveryIcon name="local" />
                            领取后生成方案与工作项
                          </p>
                        )}
                        {nextStep && (
                          <section
                            aria-label="当前进度"
                            className="delivery-next-step"
                            data-tone={nextStep.tone}
                          >
                            <div className="delivery-next-copy">
                              <h3>{nextStep.title}</h3>
                              {nextStep.detail && (
                                <p
                                  role={
                                    selectedFlow?.hold ? "alert" : undefined
                                  }
                                >
                                  {nextStep.detail}
                                </p>
                              )}
                            </div>
                            {nextStep.action === "manual" &&
                              (renderLocalTask || onOpenManual) && (
                                <button
                                  type="button"
                                  className="primary-button"
                                  onClick={openLocalTask}
                                >
                                  {occupancy?.recoveryRequired
                                    ? "去核实本地任务"
                                    : "打开本地任务"}
                                </button>
                              )}
                            {nextStep.action === "current" && active && (
                              <button
                                type="button"
                                className="ghost-button"
                                onClick={() => selectTask(active.id)}
                              >
                                打开占用任务
                              </button>
                            )}
                            {nextStep.action === "settings" && (
                              <button
                                type="button"
                                className="ghost-button"
                                onClick={() => showTool("settings")}
                              >
                                打开接单设置
                              </button>
                            )}
                            {selectedIsActive && selectedFlow && (
                              <TaskActions
                                key={`${selected.id}:${selectedFlow.stage}:${selectedFlow.revision}`}
                                entry={selected}
                                flow={selectedFlow}
                                disabled={
                                  controlsBusy ||
                                  !view.enabled ||
                                  !!settings?.previewOnly ||
                                  !!view.ledgerError ||
                                  !!view.configError
                                }
                                onAction={act}
                              />
                            )}
                          </section>
                        )}
                        <section
                          className="delivery-activity"
                          aria-label="任务动态"
                        >
                          <header className="delivery-activity-heading">
                            <h3>动态</h3>
                            <button
                              type="button"
                              className="delivery-text-button"
                              onClick={() =>
                                openRun(lastRun ? attemptKey(lastRun) : null)
                              }
                            >
                              查看执行记录
                            </button>
                          </header>
                          <DeliveryActivity
                            attempts={selectedFlow?.attempts ?? []}
                            onOpen={openRun}
                            messages={discussion.thread?.view?.messages}
                            replyTo={inlineReply ? discussionReply : null}
                            composer={
                              <DiscussionComposer
                                discussion={discussion}
                                enabled={discussionEnabled}
                              />
                            }
                            onReply={
                              discussionEnabled &&
                              discussion.thread?.view &&
                              !discussion.thread.pending
                                ? discussion.reply
                                : undefined
                            }
                          />
                          {!inlineReply && (
                            <DiscussionComposer
                              discussion={discussion}
                              enabled={discussionEnabled}
                            />
                          )}
                        </section>
                      </div>
                    </div>
                    <TaskProperties
                      narrow={narrowDetail}
                      open={propertiesOpen}
                      onClose={() => setSheetTask(null)}
                    >
                      <section className="delivery-property-section">
                        <h3>属性</h3>
                        <dl className="delivery-property-list">
                          <div>
                            <dt>状态</dt>
                            <dd>
                              <span className="delivery-property-status">
                                <StatusMark tone={taskTone(selected, view)} />
                                {selectedStatus}
                              </span>
                            </dd>
                          </div>
                          <div>
                            <dt>
                              {!configuredAgent && lastRun
                                ? "最近执行者"
                                : "负责人"}
                            </dt>
                            <dd>
                              <span className="delivery-property-status">
                                <span
                                  className="delivery-avatar"
                                  aria-hidden="true"
                                >
                                  <DeliveryIcon name="agent" />
                                </span>
                                {configuredAgent
                                  ? agents[configuredAgent]
                                  : (lastRun?.runner ??
                                    (selectedFlow ? "AgentTerm" : "等待分配"))}
                              </span>
                            </dd>
                          </div>
                          {configuredAgent && (
                            <div>
                              <dt>本机 CLI</dt>
                              <dd>
                                {currentRunner && lastRun
                                  ? outcomes[lastRun.outcome]
                                  : detectedTool
                                    ? badgeLabel(detectedTool.state)
                                    : "未检测"}
                              </dd>
                            </div>
                          )}
                          <div>
                            <dt>项目</dt>
                            <dd>
                              {selectedProjectId ? (
                                <button
                                  type="button"
                                  className="delivery-text-button"
                                  title={
                                    project && onOpenProjectDirectory
                                      ? "查看项目资料"
                                      : "查看项目任务"
                                  }
                                  onClick={() => {
                                    if (project && onOpenProjectDirectory) {
                                      onOpenProjectDirectory(project.id);
                                      return;
                                    }
                                    setQuery("");
                                    chooseView("all", selectedProjectId);
                                  }}
                                >
                                  {projectName(selectedProjectId)}
                                </button>
                              ) : (
                                "—"
                              )}
                            </dd>
                          </div>
                          {selectedFlow?.item && (
                            <div>
                              <dt>工作项</dt>
                              <dd>{selectedFlow.item}</dd>
                            </div>
                          )}
                        </dl>
                        {selectedIsActive &&
                          selectedFlow &&
                          !isEnded(selected) && (
                            <ol
                              className="delivery-phases"
                              aria-label="交付阶段"
                            >
                              {flowPhases.map((phase) => (
                                <li
                                  key={phase.label}
                                  aria-current={
                                    phase.stages.includes(selectedFlow.stage)
                                      ? "step"
                                      : undefined
                                  }
                                >
                                  {phase.label}
                                </li>
                              ))}
                            </ol>
                          )}
                      </section>
                      <section className="delivery-property-section">
                        <div className="delivery-property-heading">
                          <h3>执行日志</h3>
                          <button
                            type="button"
                            className="delivery-icon-button"
                            aria-label="查看全部执行记录"
                            title="查看全部执行记录"
                            onClick={() =>
                              openRun(lastRun ? attemptKey(lastRun) : null)
                            }
                          >
                            <DeliveryIcon name="expand" />
                          </button>
                        </div>
                        {selectedFlow?.attempts.length ? (
                          <ol className="delivery-property-runs">
                            {[...selectedFlow.attempts]
                              .reverse()
                              .map((attempt) => (
                                <li key={attemptKey(attempt)}>
                                  <button
                                    type="button"
                                    title={`${attempt.runner} · ${attemptTitle(attempt)} · 第 ${attempt.number} 轮`}
                                    onClick={() => openRun(attemptKey(attempt))}
                                  >
                                    <span
                                      className="delivery-avatar"
                                      aria-hidden="true"
                                    >
                                      <DeliveryIcon name="agent" />
                                    </span>
                                    <span>
                                      {attemptTitle(attempt)}
                                      <small>
                                        {attempt.runner} · 第 {attempt.number}{" "}
                                        轮
                                      </small>
                                    </span>
                                    <span
                                      className="delivery-run-result"
                                      data-outcome={attempt.outcome}
                                    >
                                      {outcomes[attempt.outcome] ??
                                        attempt.outcome}
                                    </span>
                                  </button>
                                </li>
                              ))}
                          </ol>
                        ) : (
                          <p className="delivery-property-empty">
                            暂无执行记录
                          </p>
                        )}
                      </section>
                      <section className="delivery-property-section">
                        <h3>关联</h3>
                        {parentTask && (
                          <button
                            type="button"
                            className="delivery-text-button"
                            onClick={() => selectTask(parentTask.id)}
                          >
                            父任务 · {parentTask.task.source.title}
                          </button>
                        )}
                        <TaskLinks
                          entry={selected}
                          project={project}
                          onChooseProject={onChooseProject}
                          onError={setActionError}
                        />
                        {selectedFlow?.head && (
                          <details className="delivery-commit">
                            <summary>
                              提交 {selectedFlow.head.slice(0, 10)}
                            </summary>
                            <code>{selectedFlow.head}</code>
                          </details>
                        )}
                      </section>
                      {view.workspaceScope &&
                        !view.configError &&
                        !readError &&
                        selected.task.registration.issue && (
                          <DeliveryPullRequests
                            scope={view.workspaceScope}
                            taskId={selected.id}
                            issue={selected.task.registration.issue.number}
                          />
                        )}
                    </TaskProperties>
                  </div>
                )
              )}
            </section>
          )}
          {visible &&
            !projectPage &&
            detailOpen &&
            selected &&
            runSelection?.id === selected.id && (
              <DeliveryRunDialog
                key={selected.id}
                title={selected.task.source.title}
                attempts={selectedFlow?.attempts ?? []}
                selectedKey={runSelection.key}
                onSelect={openRun}
                onClose={() => setRunSelection(undefined)}
                discussion={discussion.thread?.view}
                traceContext={
                  view.workspaceScope && !view.configError && !readError
                    ? { scope: view.workspaceScope, taskId: selected.id }
                    : undefined
                }
              />
            )}
          {visible &&
            !projectPage &&
            creating &&
            view.submissions &&
            settings && (
              <TaskCreateDialog
                key={
                  view.submissions.context +
                  (typeof creating === "object" ? creating.id : "")
                }
                parent={typeof creating === "object" ? creating : undefined}
                context={view.submissions.context}
                existing={view.submissions.entries}
                settings={settings}
                paused={view.paused}
                onClose={() => setCreating(false)}
                onLocalPlan={() => {
                  setCreating(false);
                  openLocalTask();
                }}
                onCreated={(entry) => {
                  setSelectedId(`submission:${entry.input.id}`);
                  setLocalPage(null);
                  setToolPanel(null);
                  void refresh();
                }}
              />
            )}
        </div>
      </div>
    </section>
  );
}
