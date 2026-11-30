import { useEffect, useRef, useState } from "react";
import AcpRichText from "./acp/AcpRichText";
import DeliverySetup, { type DeliverySettings } from "./DeliverySetup";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import { badgeLabel, type ToolStatus } from "./tools/types";
import { phaseLabels } from "./workbenchState";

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
type DetailTab = "overview" | "plan" | "runs";
type TaskGroup = "attention" | "active" | "queued" | "ended";

const groups: { id: TaskGroup; label: string }[] = [
  { id: "attention", label: "待处理" },
  { id: "active", label: "进行中" },
  { id: "queued", label: "待接单" },
  { id: "ended", label: "已结束" },
];

const detailTabs: { id: DetailTab; label: string }[] = [
  { id: "overview", label: "概览" },
  { id: "plan", label: "方案与验收" },
  { id: "runs", label: "执行记录" },
];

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
const stepLabels: Record<string, string> = {
  plan: "制定方案",
  unit: "自动化测试",
  review: "对接复核",
  integration: "集成测试",
};

interface Flow {
  stage: keyof typeof stages;
  revision: number;
  head: string;
  projectId: string;
  item: string | null;
  hold: string | null;
  disposition: string | null;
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
  attempts: {
    step: string;
    number: number;
    runner: string;
    outcome: string;
    timestamp: string;
    summary: string;
    acceptance: string[];
    exitCode: number | null;
    commit: string | null;
    outputDigest: string | null;
  }[];
}

interface Entry {
  id: string;
  planVersion: string | null;
  observedOnly: boolean;
  task: {
    source: { title: string; note: string };
    eligible: boolean;
    registrationError?: string;
    registration: {
      state: "pending" | "posting" | "ambiguous" | "linked";
      issue?: { number: number; closed: boolean };
    };
    flow: Flow | null;
  };
}

interface View {
  supported: boolean;
  enabled: boolean;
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
    managed: boolean;
    phase: string;
    title: string | null;
    recoveryRequired: boolean;
  } | null;
  active: Entry | null;
  entries: Entry[];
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
    if (!view.paused) return { title };
  }
  if (view.paused)
    return { title: "夜间暂停", detail: "北京时间 08:00 恢复自动接单。" };
  if (entry.observedOnly || task.registration.state !== "linked")
    return { title: "等待登记", detail: "正在等待核对原单与 GitHub Issue。" };
  if (view.occupancy || view.active) {
    const manual = view.occupancy?.managed === false;
    const needsRecovery = view.occupancy?.recoveryRequired;
    return {
      title: "等待本机执行位",
      detail: needsRecovery
        ? `「${occupantTitle}」重启后待核实，仍占用本机执行位。释放后，AgentTerm 将继续处理队列。`
        : `「${occupantTitle}」正在占用本机执行位。释放后，AgentTerm 将继续处理队列。`,
      action: manual ? "manual" : view.active ? "current" : undefined,
      tone: needsRecovery ? "waiting" : undefined,
    };
  }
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
  onSelect,
}: {
  entry: Entry;
  selected: boolean;
  view: View;
  projectLabel?: string;
  onSelect: () => void;
}) {
  const issue = entry.task.registration.issue;
  const status = taskStatus(entry, view);
  return (
    <li>
      <button
        type="button"
        className="delivery-task-row"
        aria-current={selected ? "true" : undefined}
        data-task-id={entry.id}
        onClick={onSelect}
      >
        <span
          className="delivery-row-mark"
          aria-hidden="true"
          data-tone={taskTone(entry, view)}
        />
        <span className="delivery-row-title" title={entry.task.source.title}>
          {entry.task.source.title}
        </span>
        <span className="delivery-row-identifier">
          {issue ? `#${issue.number}` : "TB"}
        </span>
        <span className="delivery-row-properties">
          {projectLabel && (
            <span className="delivery-row-project" title={projectLabel}>
              {projectLabel}
            </span>
          )}
          <span className="delivery-row-status" title={status}>
            {status}
          </span>
          <span className="delivery-row-chevron" aria-hidden="true">
            ›
          </span>
        </span>
      </button>
    </li>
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
  const canApprovePlan =
    healthy && flow.stage === "planApproval" && entry.planVersion;
  const canApproveRelease = healthy && flow.stage === "releaseApproval";
  const canRelease = flow.stage === "approved" && !flow.hold;
  const canEnd = !!flow.hold || !eligible;
  if (!canApprovePlan && !canApproveRelease && !canRelease && !canEnd)
    return null;
  return (
    <div className="delivery-actions">
      {canApprovePlan && (
        <div className="delivery-links">
          <button
            type="button"
            className="primary-button"
            disabled={disabled}
            onClick={() => onAction("confirmPlan")}
          >
            确认这版方案
          </button>
          <button
            type="button"
            className="ghost-button"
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
  if (!plan)
    return <p className="delivery-empty">任务领取后会生成开工方案。</p>;
  return (
    <div className="delivery-evidence">
      {entry.planVersion && (
        <small>
          方案版本 <code>{entry.planVersion}</code>
        </small>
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

function TaskRuns({ flow }: { flow: Flow | null }) {
  const attempts = flow?.attempts ?? [];
  if (!attempts.length) return <p className="delivery-empty">暂无执行记录。</p>;
  return (
    <ol className="delivery-timeline">
      {[...attempts].reverse().map((attempt) => (
        <li key={`${attempt.step}-${attempt.number}`}>
          <div className="delivery-attempt-heading">
            <strong>
              {stepLabels[attempt.step] ??
                (attempt.step.startsWith("build-")
                  ? `开发与自验 · ${attempt.step.slice(6)}`
                  : attempt.step)}
            </strong>
            <span data-outcome={attempt.outcome}>
              {outcomes[attempt.outcome] ?? attempt.outcome}
            </span>
          </div>
          <small>
            {attempt.runner} · 第 {attempt.number} 轮
            {attempt.timestamp && (
              <> · {beijingTime.format(new Date(attempt.timestamp))}</>
            )}
          </small>
          {attempt.summary && <p>{attempt.summary}</p>}
          {attempt.acceptance.length > 0 && (
            <ul>
              {attempt.acceptance.map((item, index) => (
                <li key={index}>{item}</li>
              ))}
            </ul>
          )}
          {attempt.exitCode !== null && (
            <small>退出码 {attempt.exitCode}</small>
          )}
          {attempt.commit && (
            <small>
              提交 <code>{attempt.commit}</code>
            </small>
          )}
          {attempt.outputDigest && (
            <small>
              输出摘要 <code>{attempt.outputDigest}</code>
            </small>
          )}
        </li>
      ))}
    </ol>
  );
}

export default function TeambitionDelivery({
  projects,
  tools = [],
  visible = true,
  onChooseProject,
  onOpenManual,
}: {
  projects: Project[];
  tools?: ToolStatus[];
  visible?: boolean;
  onChooseProject: (project: Project) => void;
  onOpenManual?: () => void;
}) {
  const [view, setView] = useState<View>();
  const [readError, setReadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [scanActionError, setScanActionError] = useState<{
    message: string;
    lastScanAt: string | null;
  }>();
  const [busy, setBusy] = useState(false);
  const [toolPanel, setToolPanel] = useState<Inspector | null>(null);
  const [lookupInput, setLookupInput] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>();
  const [filter, setFilter] = useState<TaskGroup | "all">("all");
  const [projectFilter, setProjectFilter] = useState<string | null>(null);
  const [viewMenuOpen, setViewMenuOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [detailTab, setDetailTab] = useState<{ id: string; tab: DetailTab }>();
  const [lookup, setLookup] = useState<Lookup>();
  const requestId = useRef(0);
  const inFlight = useRef(false);
  const mounted = useRef(false);
  const inspectorScroll = useRef<HTMLDivElement>(null);
  const detailHeading = useRef<HTMLHeadingElement>(null);
  const queue = useRef<HTMLElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const focusTarget = useRef<{ area: "list" | "detail"; id?: string } | null>(
    null,
  );

  const refresh = async () => {
    const id = ++requestId.current;
    try {
      const next = await invoke<View>("delivery_view");
      if (!mounted.current || id !== requestId.current) return;
      setView(next);
      setReadError("");
    } catch (error) {
      if (mounted.current && id === requestId.current)
        setReadError(String(error));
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

  useEffect(() => {
    const target = focusTarget.current;
    const row =
      target?.id &&
      Array.from(
        queue.current?.querySelectorAll<HTMLButtonElement>("[data-task-id]") ??
          [],
      ).find((button) => button.dataset.taskId === target.id);
    if (target?.area === "detail") {
      if (inspectorScroll.current) inspectorScroll.current.scrollTop = 0;
      detailHeading.current?.focus({ preventScroll: true });
      if (row && row.getClientRects().length > 0) {
        row.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
    }
    if (target?.area === "list") {
      (row || search.current)?.focus();
    }
    focusTarget.current = null;
  }, [toolPanel, selectedId]);

  useEffect(() => {
    if (visible) void refresh();
  }, [visible]);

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

  if (!view)
    return (
      <div className="delivery-loading">
        <p role={readError ? "alert" : "status"}>
          {readError ? `读取接单状态失败。${readError}` : "正在读取接单状态…"}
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
      </div>
    );
  if (!view.supported)
    return <p className="delivery-loading">Teambition 接单在 Windows 可用。</p>;

  const { settings, occupancy, active, entries } = view;
  const controlsBusy = busy || !!readError;
  const tasks = active ? [active, ...entries] : entries;
  const configuredProject = projects.find(
    (project) =>
      settings?.projectDir &&
      displayPath(project.path) === displayPath(settings.projectDir),
  );
  const taskProjectId = (entry: Entry) =>
    entry.task.flow?.projectId ?? configuredProject?.id;
  const projectName = (entry: Entry) => {
    const projectId = taskProjectId(entry);
    if (!projectId) return undefined;
    return (
      projects.find((project) => project.id === projectId)?.name ?? projectId
    );
  };
  const scopedTasks = projectFilter
    ? tasks.filter((entry) => taskProjectId(entry) === projectFilter)
    : tasks;
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const grouped = groups.map((group) => {
    const items = scopedTasks.filter(
      (item) => taskGroup(item, view) === group.id,
    );
    return {
      ...group,
      items,
      matching: items.filter((item) => matchesTask(item, words)),
    };
  });
  const shownGroups = grouped.filter(
    (group) => filter === "all" || group.id === filter,
  );
  const shownTasks = shownGroups.flatMap((group) => group.matching);
  const selected =
    selectedId === undefined
      ? (tasks.find((item) => item.id === detailTab?.id) ?? shownTasks[0])
      : tasks.find((item) => item.id === selectedId);
  const selectedIndex = shownTasks.findIndex(
    (item) => item.id === selected?.id,
  );
  const previousTask =
    selectedIndex > 0 ? shownTasks[selectedIndex - 1] : undefined;
  const nextTask =
    selectedIndex >= 0 ? shownTasks[selectedIndex + 1] : undefined;
  const selectedFlow = selected?.task.flow;
  const selectedIsActive = !!active && selected?.id === active.id;
  const found =
    lookup &&
    (active?.id === lookup.id
      ? active
      : entries.find((item) => item.id === lookup.id));
  const inspector =
    toolPanel || (selected && selectedId)
      ? "open"
      : selected
        ? "preview"
        : "closed";
  const tab =
    (detailTab && selected?.id === detailTab.id ? detailTab.tab : undefined) ??
    (selectedFlow?.stage === "planApproval"
      ? "plan"
      : selectedFlow?.stage === "releaseApproval" || selectedFlow?.hold
        ? "runs"
        : "overview");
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
  const project = projects.find((item) =>
    selectedFlow?.projectId
      ? item.id === selectedFlow.projectId
      : settings?.projectDir &&
        displayPath(item.path) === displayPath(settings.projectDir),
  );
  const scanTime =
    view.lastScanAt ??
    (view.lastScanSlot === null ? null : view.lastScanSlot * 3_600_000);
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
  const occupantTitle =
    active?.task.source.title ??
    occupancy?.title ??
    (manual ? "本地任务" : "Teambition 任务");
  const occupantStatus = occupancy?.recoveryRequired
    ? "重启后待核实"
    : active
      ? taskStatus(active, view)
      : occupancy?.managed
        ? "状态待核实"
        : occupancy
          ? (phaseLabels[occupancy.phase] ?? occupancy.phase)
          : "";
  const selectedStatus = selected && taskStatus(selected, view);
  const nextStep = selected && nextTaskStep(selected, view, occupantTitle);

  const selectTask = (id: string) => {
    if (id === selectedId && !toolPanel) {
      if (inspectorScroll.current) inspectorScroll.current.scrollTop = 0;
      detailHeading.current?.focus({ preventScroll: true });
      return;
    }
    focusTarget.current = { area: "detail", id };
    setToolPanel(null);
    setSelectedId(id);
  };
  const closeInspector = () => {
    focusTarget.current = {
      area: toolPanel && selectedId && selected ? "detail" : "list",
      id: selected?.id,
    };
    setToolPanel(null);
    if (!toolPanel) {
      setSelectedId(null);
      setDetailTab(undefined);
    }
  };
  const showTool = (panel: Inspector) => {
    if (toolPanel === panel) {
      closeInspector();
      return;
    }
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
      {items.map((item) => (
        <TaskRow
          key={item.id}
          entry={item}
          selected={!toolPanel && selected?.id === item.id}
          view={view}
          projectLabel={projectName(item)}
          onSelect={() => selectTask(item.id)}
        />
      ))}
    </ul>
  );
  const chooseTab = (next: DetailTab) => {
    if (selected) setDetailTab({ id: selected.id, tab: next });
  };
  const clearFilters = () => {
    setQuery("");
    setFilter("all");
    setProjectFilter(null);
    search.current?.focus();
  };

  const currentViewLabel =
    filter === "all"
      ? "全部任务"
      : (groups.find((group) => group.id === filter)?.label ?? "全部任务");
  const projectList = projects.filter((project) =>
    tasks.some((entry) => taskProjectId(entry) === project.id),
  );

  return (
    <section className="delivery-workspace" aria-label="Teambition 接单工作台">
      <aside className="delivery-rail" aria-label="应用导航">
        <button
          type="button"
          className="delivery-rail-workspace"
          aria-label="AgentTerm 工作区"
          title="AgentTerm 工作区"
        >
          A
        </button>
        <div className="delivery-rail-actions">
          <button type="button" aria-label="新建任务" title="新建任务">
            ＋
          </button>
          <button
            type="button"
            aria-label="搜索任务"
            title="搜索任务"
            onClick={() => search.current?.focus()}
          >
            ⌕
          </button>
        </div>
        <nav className="delivery-rail-nav" aria-label="工作区导航">
          <button type="button" className="is-active" aria-current="page">
            <span aria-hidden="true">▤</span>
            <small>工作</small>
          </button>
          <button type="button" disabled title="团队功能尚未接入">
            <span aria-hidden="true">♧</span>
            <small>团队</small>
          </button>
          <button type="button" disabled title="聊天功能尚未接入">
            <span aria-hidden="true">◌</span>
            <small>聊天</small>
          </button>
          <button type="button" disabled title="自动化功能尚未接入">
            <span aria-hidden="true">✦</span>
            <small>自动化</small>
          </button>
        </nav>
        <div className="delivery-rail-bottom">
          <button type="button" aria-label="帮助" title="帮助">
            ?
          </button>
          <button type="button" aria-label="账号" title="账号">
            A
          </button>
        </div>
      </aside>

      <aside className="delivery-sidebar" aria-label="工作导航">
        <div className="delivery-sidebar-title">
          <strong>工作</strong>
          <button
            type="button"
            className="delivery-sidebar-icon"
            aria-label="打开本地任务"
            title="打开本地任务"
            onClick={onOpenManual}
          >
            ＋
          </button>
        </div>
        <div className="delivery-sidebar-section">
          <div className="delivery-sidebar-section-heading">
            <span>视图</span>
            <span className="delivery-sidebar-count">{tasks.length}</span>
          </div>
          <nav className="delivery-view-list" aria-label="任务视图">
            <button
              type="button"
              aria-current={
                filter === "all" && !projectFilter ? "page" : undefined
              }
              onClick={() => {
                setFilter("all");
                setProjectFilter(null);
              }}
            >
              <span aria-hidden="true">☷</span>
              <span>全部任务</span>
              <span>{tasks.length}</span>
            </button>
            {groups.map((group) => (
              <button
                key={group.id}
                type="button"
                aria-current={
                  filter === group.id && !projectFilter ? "page" : undefined
                }
                onClick={() => {
                  setFilter(group.id);
                  setProjectFilter(null);
                }}
              >
                <span
                  aria-hidden="true"
                  className={`delivery-view-dot is-${group.id}`}
                />
                <span>{group.label}</span>
                <span>
                  {grouped.find((item) => item.id === group.id)?.items.length ??
                    0}
                </span>
              </button>
            ))}
          </nav>
        </div>

        <div className="delivery-sidebar-section delivery-project-section">
          <div className="delivery-sidebar-section-heading">
            <span>项目</span>
            <span className="delivery-sidebar-count">{projectList.length}</span>
          </div>
          {projectList.length ? (
            <nav className="delivery-project-list" aria-label="项目视图">
              {projectList.map((project) => (
                <button
                  key={project.id}
                  type="button"
                  aria-current={
                    projectFilter === project.id ? "page" : undefined
                  }
                  onClick={() => {
                    setProjectFilter(project.id);
                    setFilter("all");
                  }}
                  title={displayPath(project.path)}
                >
                  <span className="delivery-project-icon" aria-hidden="true">
                    □
                  </span>
                  <span>{project.name}</span>
                  <span>
                    {
                      tasks.filter(
                        (entry) => entry.task.flow?.projectId === project.id,
                      ).length
                    }
                  </span>
                </button>
              ))}
            </nav>
          ) : (
            <p className="delivery-sidebar-empty">
              {configuredProject ? configuredProject.name : "暂无项目任务"}
            </p>
          )}
        </div>

        <div className="delivery-sidebar-bottom">
          <button
            type="button"
            className="delivery-sidebar-settings"
            aria-expanded={toolPanel === "settings"}
            onClick={() => showTool("settings")}
          >
            <span aria-hidden="true">⚙</span>
            <span>接单设置</span>
          </button>
          <p>本机 Agent 工作区</p>
        </div>
      </aside>

      <div className="delivery-main">
        <header className="delivery-header">
          <div className="delivery-header-copy">
            <div className="delivery-breadcrumb">
              <span>工作</span>
              <span aria-hidden="true">/</span>
              <h1>Teambition 接单</h1>
            </div>
            <div className="delivery-meta">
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
            </div>
          </div>
          <div className="delivery-toolbar">
            <div className="delivery-view-switcher">
              <button
                type="button"
                className="delivery-view-trigger"
                aria-expanded={viewMenuOpen}
                onClick={() => setViewMenuOpen((open) => !open)}
              >
                ☷ {currentViewLabel} <span aria-hidden="true">⌄</span>
              </button>
              {viewMenuOpen && (
                <div
                  className="delivery-view-menu"
                  role="menu"
                  aria-label="选择任务视图"
                >
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setFilter("all");
                      setProjectFilter(null);
                      setViewMenuOpen(false);
                    }}
                  >
                    全部任务
                  </button>
                  {groups.map((group) => (
                    <button
                      key={group.id}
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setFilter(group.id);
                        setProjectFilter(null);
                        setViewMenuOpen(false);
                      }}
                    >
                      {group.label}{" "}
                      <span>
                        {grouped.find((item) => item.id === group.id)?.items
                          .length ?? 0}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
            {settings && (
              <button
                type="button"
                className="ghost-button"
                aria-expanded={toolPanel === "lookup"}
                onClick={() => showTool("lookup")}
              >
                查单
              </button>
            )}
            <button
              type="button"
              className="ghost-button"
              aria-expanded={toolPanel === "settings"}
              onClick={() => showTool("settings")}
            >
              {settings || view.configError ? "接单设置" : "配置接单"}
            </button>
            {settings && view.enabled && (
              <button
                type="button"
                className="ghost-button"
                disabled={controlsBusy || view.paused || view.scanning}
                onClick={() =>
                  void run(() => invoke<void>("scan_delivery_now"), true)
                }
              >
                {view.scanning ? "扫描中…" : "立即扫描"}
              </button>
            )}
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
            {readError && (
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

        <div className="delivery-board" data-inspector={inspector}>
          <section
            className="delivery-queue"
            aria-label="接单队列"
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
            <div className="delivery-list-tools">
              <div className="delivery-list-heading">
                <strong>任务</strong>
                <span>{shownTasks.length}</span>
              </div>
              <form
                onSubmit={(event) => event.preventDefault()}
                role="search"
                className="delivery-search"
              >
                <input
                  ref={search}
                  type="search"
                  aria-label="搜索已同步任务"
                  placeholder="搜索标题或 Issue 编号"
                  value={query}
                  maxLength={140}
                  onChange={(event) => setQuery(event.target.value)}
                />
              </form>
              <select
                aria-label="筛选任务状态"
                className="delivery-filter"
                value={filter}
                onChange={(event) =>
                  setFilter(event.target.value as TaskGroup | "all")
                }
              >
                <option value="all">全部状态 ({tasks.length})</option>
                {grouped.map((group) => (
                  <option key={group.id} value={group.id}>
                    {group.label} ({group.items.length})
                  </option>
                ))}
              </select>
            </div>
            <div className="delivery-list-scroll">
              {(occupancy || active) && (
                <section className="delivery-occupancy" aria-label="本机执行">
                  <div className="delivery-occupancy-copy">
                    <span className="delivery-occupancy-label">本机执行</span>
                    <strong title={occupantTitle}>{occupantTitle}</strong>
                  </div>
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
                  {manual && onOpenManual && (
                    <button
                      type="button"
                      className="delivery-text-button"
                      onClick={onOpenManual}
                    >
                      查看本地任务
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
              {shownTasks.length ? (
                shownGroups
                  .filter((group) => group.matching.length > 0)
                  .map((group) => (
                    <section
                      key={group.id}
                      aria-labelledby={`delivery-group-${group.id}`}
                      className="delivery-group"
                      data-group={group.id}
                    >
                      <div className="delivery-group-heading">
                        <h2 id={`delivery-group-${group.id}`}>{group.label}</h2>
                        <span className="delivery-count">
                          {group.matching.length}
                        </span>
                      </div>
                      {list(group.matching)}
                    </section>
                  ))
              ) : filter !== "all" || query.trim() ? (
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
                <p className="delivery-empty">
                  {settings
                    ? scanTime === null
                      ? "首次扫描后显示符合条件的子任务。"
                      : "当前没有待接手的子任务。"
                    : "配置 Teambition 来源后即可查看队列。"}
                </p>
              )}
            </div>
          </section>

          {inspector !== "closed" && (
            <section
              className="delivery-inspector"
              aria-labelledby="delivery-detail-heading"
              onKeyDown={(event) => {
                if (
                  event.key === "Escape" &&
                  !event.nativeEvent.isComposing &&
                  !event.defaultPrevented
                ) {
                  event.stopPropagation();
                  closeInspector();
                }
              }}
            >
              <div className="delivery-inspector-bar">
                {!toolPanel && selected && (
                  <>
                    <div className="delivery-inspector-reference">
                      {issue ? (
                        <span className="delivery-row-issue">
                          #{issue.number}
                        </span>
                      ) : (
                        <span>Teambition</span>
                      )}
                      <span
                        className="delivery-pill"
                        data-tone={taskTone(selected, view)}
                      >
                        {nextStep?.title === selectedStatus
                          ? groups.find(
                              (group) => group.id === taskGroup(selected, view),
                            )?.label
                          : selectedStatus}
                      </span>
                    </div>
                    {selectedIndex >= 0 && shownTasks.length > 1 && (
                      <div
                        className="delivery-neighbours"
                        aria-label="切换任务"
                      >
                        <button
                          type="button"
                          className="delivery-icon-button"
                          aria-label="上一项任务"
                          title="上一项任务"
                          disabled={!previousTask}
                          onClick={() =>
                            previousTask && selectTask(previousTask.id)
                          }
                        >
                          ↑
                        </button>
                        <button
                          type="button"
                          className="delivery-icon-button"
                          aria-label="下一项任务"
                          title="下一项任务"
                          disabled={!nextTask}
                          onClick={() => nextTask && selectTask(nextTask.id)}
                        >
                          ↓
                        </button>
                      </div>
                    )}
                  </>
                )}
                <button
                  type="button"
                  className="delivery-inspector-close"
                  onClick={closeInspector}
                >
                  {toolPanel ? "返回" : "返回队列"}
                </button>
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
                      {selected.task.source.title}
                    </h2>
                    <div className="delivery-context">
                      {(project || settings) && (
                        <span>{project?.name ?? settings?.githubRepo}</span>
                      )}
                      {currentRunner && lastRun ? (
                        <span>
                          {lastRun.runner} · {outcomes[lastRun.outcome]}
                        </span>
                      ) : (
                        configuredAgent && (
                          <span>
                            {agents[configuredAgent]}
                            {detectedTool &&
                              ` · ${badgeLabel(detectedTool.state)}`}
                          </span>
                        )
                      )}
                      {selectedFlow?.item && (
                        <span>工作项 {selectedFlow.item}</span>
                      )}
                      {selectedFlow && (
                        <details key={selected.id} className="delivery-commit">
                          <summary>
                            提交 {selectedFlow.head.slice(0, 10)}
                          </summary>
                          <code>{selectedFlow.head}</code>
                        </details>
                      )}
                    </div>
                    {selectedIsActive && selectedFlow && !isEnded(selected) && (
                      <ol className="delivery-phases" aria-label="交付阶段">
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
                    {nextStep && (
                      <div
                        className="delivery-next-step"
                        data-tone={nextStep.tone}
                      >
                        <div className="delivery-next-copy">
                          <h3>{nextStep.title}</h3>
                          {nextStep.detail && (
                            <p role={selectedFlow?.hold ? "alert" : undefined}>
                              {nextStep.detail}
                            </p>
                          )}
                        </div>
                        {nextStep.action === "manual" && onOpenManual && (
                          <button
                            type="button"
                            className="primary-button"
                            onClick={onOpenManual}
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
                      </div>
                    )}
                    <TaskLinks
                      entry={selected}
                      project={project}
                      onChooseProject={onChooseProject}
                      onError={setActionError}
                    />
                    <nav
                      className="delivery-detail-nav"
                      aria-label="任务详情视图"
                    >
                      {detailTabs.map((item) => (
                        <button
                          key={item.id}
                          type="button"
                          aria-pressed={item.id === tab}
                          aria-controls="delivery-tab-content"
                          onClick={() => chooseTab(item.id)}
                        >
                          {item.label}
                          {item.id === "runs" &&
                            !!selectedFlow?.attempts.length && (
                              <span
                                className="delivery-count"
                                aria-hidden="true"
                              >
                                {selectedFlow.attempts.length}
                              </span>
                            )}
                        </button>
                      ))}
                    </nav>
                    <div
                      id="delivery-tab-content"
                      className="delivery-tab-content"
                    >
                      {tab === "overview" && (
                        <section
                          className="delivery-source-note"
                          aria-label="原任务说明"
                        >
                          {selected.task.source.note ? (
                            <AcpRichText text={selected.task.source.note} />
                          ) : (
                            <p>原任务没有补充说明。</p>
                          )}
                        </section>
                      )}
                      {tab === "plan" && <TaskPlan entry={selected} />}
                      {tab === "runs" && (
                        <TaskRuns flow={selectedFlow ?? null} />
                      )}
                    </div>
                  </div>
                )
              )}
            </section>
          )}
        </div>
      </div>
    </section>
  );
}
