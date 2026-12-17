import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import type { Project } from "./projects/types";
import { displayPath } from "./projects/displayPath";
import { scheduleLabel } from "./schedule/parseSchedule";
import type { ScheduledTask } from "./schedule/types";
import type { SessionInfo } from "./terminal/types";
import {
  acceptSnapshot,
  actionsBlocked,
  attemptLabels,
  recordedTiming,
  emptyPlan,
  latestAttempts,
  recordedReportOrder,
  isReservation,
  phaseLabels,
  phaseMessages,
  planProblem,
  queueStateLabel,
  requestOrder,
  recoveryObservationLabels,
  selectedProject,
  type PlanInput,
  type Preview,
  type ProcessIdentity,
  type QueueItem,
  type AttemptEvent,
  type StopEvidence,
  type WorkbenchView,
} from "./workbenchState";

export function SavedDiscussion({
  notes,
  busy = false,
  onReply,
}: {
  notes: {
    id: string;
    author: string;
    body: string;
    replies?: { id: string; author: string; body: string }[];
  }[];
  busy?: boolean;
  onReply?: (noteId: string, body: string) => void;
}) {
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  if (notes.length === 0) return null;
  return (
    <section className="bot-discussion" aria-label="任务留言">
      <h2>本地留言</h2>
      <ol>
        {notes.map((note) => (
          <li key={note.id}>
            <strong>{note.author}</strong>
            <p>{note.body}</p>
            {note.replies?.map((reply) => (
              <p key={reply.id}>
                {reply.author}：{reply.body}
              </p>
            ))}
            {onReply ? (
              <form
                onSubmit={(event) => {
                  event.preventDefault();
                  const field = event.currentTarget.querySelector("textarea");
                  const body = (
                    field instanceof HTMLTextAreaElement
                      ? field.value
                      : (drafts[note.id] ?? "")
                  ).trim();
                  if (!body || busy) return;
                  onReply(note.id, body);
                  setDrafts((current) => ({ ...current, [note.id]: "" }));
                }}
              >
                <label>
                  回复{note.id}
                  <textarea
                    name={`board-reply-${note.id}`}
                    maxLength={2000}
                    value={drafts[note.id] ?? ""}
                    onChange={(event) =>
                      setDrafts((current) => ({
                        ...current,
                        [note.id]: event.target.value,
                      }))
                    }
                  />
                </label>
                <button type="submit" disabled={busy}>
                  记上这条回复
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={(event) => {
                    const field =
                      event.currentTarget.form?.querySelector("textarea");
                    if (field instanceof HTMLTextAreaElement) field.focus();
                  }}
                >
                  在画布回复{note.id}
                </button>
              </form>
            ) : null}
          </li>
        ))}
      </ol>
    </section>
  );
}

export function BoardRecord({
  nodes,
  events,
  onFileResult,
}: {
  nodes: { id: string; name: string; role?: string }[];
  events: AttemptEvent[];
  onFileResult?: (body: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [openId, setOpenId] = useState<string | null>(null);
  const ordered = recordedReportOrder(nodes, events);
  if (ordered.length === 0) return null;
  const attempts = latestAttempts(events);
  const needle = query.trim().toLowerCase();
  const shown = ordered.filter((node) => {
    if (!needle) return true;
    const attempt = attempts.filter((event) => event.stepId === node.id).at(-1);
    const started = events.find(
      (event) => event.stepId === node.id && event.state === "running",
    );
    return [
      node.name,
      started?.summary ?? "",
      started?.processIdentity?.executable ?? "",
      attempt?.summary ?? "",
      attempt ? attemptLabels[attempt.state] : "",
      attempt?.stop?.reason ?? "",
    ]
      .join(" ")
      .toLowerCase()
      .includes(needle);
  });
  return (
    <section aria-label="画布上的执行记录">
      <h2>已保存的执行顺序</h2>
      <p>
        已保存的顺序：{ordered.map((node) => node.name).join(" → ")}
        ，一次只执行一个
      </p>
      <label>
        搜索已保存的执行记录
        <input
          name="board-record-query"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </label>
      {shown.length === 0 ? (
        <p>没有匹配的执行记录</p>
      ) : (
        <ol aria-label="筛选后的执行记录">
          {shown.map((node) => {
            const attempt = attempts
              .filter((event) => event.stepId === node.id)
              .at(-1);
            const started = events.find(
              (event) => event.stepId === node.id && event.state === "running",
            );
            const opened = openId === node.id && attempt;
            return (
              <li key={node.id}>
                <strong>{node.name}</strong>
                <p>{attempt ? attemptLabels[attempt.state] : "尚未开始"}</p>
                {started ? <p>记录的开始：{started.summary}</p> : null}
                {attempt && attempt.state !== "running" ? (
                  <p>记录的结果：{attempt.summary}</p>
                ) : null}
                {attempt?.state === "failed" &&
                node.role?.toLowerCase() === "reviewer" ? (
                  <p>验收未通过，已退回</p>
                ) : null}
                {attempt && attempt.state !== "running" ? (
                  <button
                    type="button"
                    onClick={() =>
                      setOpenId((current) =>
                        current === node.id ? null : node.id,
                      )
                    }
                  >
                    {opened
                      ? `收起${node.name}的已保存记录`
                      : `查看${node.name}的已保存记录`}
                  </button>
                ) : null}
                {opened ? (
                  <section aria-label="画布上的本次记录">
                    <p>记录的结果：{attempt.summary}</p>
                    <LaunchIdentity
                      events={events}
                      attemptId={attempt.attemptId}
                    />
                    <StopRecord stop={attempt.stop} />
                    <p>{recordedTiming(attempt, started)}</p>
                    {onFileResult && attempt.summary.trim() ? (
                      <button
                        type="button"
                        onClick={() =>
                          onFileResult(
                            `已保存结果 ${node.name}：${attempt.summary}`,
                          )
                        }
                      >
                        把{node.name}的结果记进留言
                      </button>
                    ) : null}
                  </section>
                ) : null}
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

function recordedStart(
  events: AttemptEvent[],
  attemptId: string,
  currentId: string,
): AttemptEvent | undefined {
  return events.find(
    (event) =>
      event.attemptId === attemptId &&
      event.state === "running" &&
      event.id !== currentId,
  );
}

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}
function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function isTauriBridgeUnavailable(error: string): boolean {
  return /reading ['"]invoke['"]/.test(error);
}

function isWorkbenchSnapshot(value: unknown): value is WorkbenchView {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<WorkbenchView>;
  return (
    !!candidate.ledger &&
    typeof candidate.ledger.revision === "number" &&
    typeof candidate.ledger.generation === "number" &&
    Object.prototype.hasOwnProperty.call(candidate.ledger, "active") &&
    (candidate.queue === undefined ||
      candidate.queue === null ||
      Array.isArray(candidate.queue))
  );
}

function LaunchIdentity({
  events,
  attemptId,
}: {
  events: {
    attemptId: string;
    state: string;
    processIdentity?: ProcessIdentity | null;
  }[];
  attemptId: string;
}) {
  const launch = events.find(
    (event) =>
      event.attemptId === attemptId &&
      event.state === "running" &&
      event.processIdentity &&
      event.processIdentity.pid > 0 &&
      event.processIdentity.executable.trim().length > 0,
  );
  if (!launch?.processIdentity) {
    return <p>这次记录没有记下启动进程。</p>;
  }
  const token = launch.processIdentity.startToken?.trim();
  const fixture = launch.processIdentity.executable.includes("ci-fixture-cli");
  return (
    <>
      <p>
        启动进程：{launch.processIdentity.executable}。进程号{" "}
        {launch.processIdentity.pid}。{token ? `启动标记：${token}。` : ""}
      </p>
      {fixture ? <p>这次启动的是检查夹具，不是模型成功。</p> : null}
    </>
  );
}

function StopRecord({ stop }: { stop?: StopEvidence | null }) {
  if (!stop || typeof stop.reason !== "string") {
    return <p>这次记录没有停下进程的记录。</p>;
  }
  return (
    <p>
      停止记录：{stop.requested ? "已请求停止" : "没有请求停止"}。
      {stop.confirmed ? "已确认退出" : "尚未确认退出"}。原因：{stop.reason}。
    </p>
  );
}

function storedToolLabel(id: string): string {
  if (id === "claude") return "Claude Code";
  if (id === "codex") return "Codex";
  return id;
}

function storedPausedRun(schedule: ScheduledTask | null | undefined): string {
  if (schedule === undefined) return "正在读取这条自动化的调度记录。";
  if (schedule === null) return "调度记录里没有这条自动化。";
  if (schedule.enabled) return "调度记录是启用的，和任务上的暂停不一致。";
  const latest = schedule.runs[0];
  if (!latest) return "还没有运行记录。";
  const output = latest.output.trim().slice(0, 160);
  return `已有运行记录。共 ${schedule.runs.length} 次。状态：${latest.status}。退出码：${latest.exitCode ?? "没有"}。${output ? `输出：${output}。` : ""}定时仍是关闭的。`;
}

function PausedScheduleFacts({
  schedule,
  busy,
  onRun,
}: {
  schedule?: ScheduledTask | null;
  busy: boolean;
  onRun?: () => void;
}) {
  if (schedule === undefined) {
    return <p>正在读取这条自动化的调度记录。</p>;
  }
  if (schedule === null) {
    return <p>调度记录里没有这条自动化。</p>;
  }
  if (schedule.enabled) {
    return <p>调度记录是启用的，和任务上的暂停不一致。</p>;
  }
  const trigger = scheduleLabel(
    schedule.schedule ??
      (schedule.intervalMinutes
        ? { kind: "interval", minutes: schedule.intervalMinutes }
        : null),
  );
  const latest = schedule.runs[0];
  const output = latest?.output.trim() ?? "";
  return (
    <>
      <p>
        触发：{trigger}。执行者：{storedToolLabel(schedule.toolId)}。项目：
        {displayPath(schedule.projectPath)}。
      </p>
      {latest ? (
        <p>
          已有运行记录。状态：{latest.status}。退出码：
          {latest.exitCode ?? "没有"}。
          {output ? `输出：${output.slice(0, 160)}。` : ""}
          定时仍是关闭的。
        </p>
      ) : (
        <p>还没有运行记录。</p>
      )}
      {!latest && onRun ? (
        <button
          type="button"
          className="ghost-button"
          disabled={busy}
          onClick={onRun}
        >
          运行这一次
        </button>
      ) : null}
    </>
  );
}

export function TaskCard({
  view,
  busy,
  preview,
  projectName,
  onReference,
  onPreview,
  onCancel,
  onRecover,
  onResumeAfterRecovery,
  onReleaseCompleted,
  onRefresh,
  currentSession,
  onAssociateSession,
  onReassociateSession,
  onDispatch,
  onStop,
  onAddNote,
  onReply,
  onWatch,
  onSaveAutomation,
  onRunAutomation,
  onRevisePlan,
  boundSchedule,
}: {
  view: WorkbenchView;
  busy: boolean;
  preview: Preview | null;
  projectName?: string;
  onReference: (relativePath: string, label: string) => void;
  onPreview: (id: string) => void;
  onCancel: () => void;
  onRecover: (release: boolean) => void;
  onResumeAfterRecovery: () => void;
  onReleaseCompleted?: () => void;
  onRefresh: () => void;
  currentSession: SessionInfo | null;
  onAssociateSession: () => void;
  onReassociateSession: () => void;
  onDispatch: () => void;
  onStop: () => void;
  onAddNote?: (body: string) => void;
  onReply?: (noteId: string, body: string) => void;
  onWatch?: (enabled: boolean) => void;
  onSaveAutomation?: (name: string) => void;
  onRunAutomation?: () => void;
  onRevisePlan?: (goal: string, scope: string) => void;
  boundSchedule?: ScheduledTask | null;
}) {
  const [confirmation, setConfirmation] = useState<
    "cancel" | "release" | "complete" | null
  >(null);
  const [openRunId, setOpenRunId] = useState<string | null>(null);
  const [runQuery, setRunQuery] = useState("");
  const [noteDraft, setNoteDraft] = useState("");
  const [automationName, setAutomationName] = useState("");
  const [pendingGoal, setPendingGoal] = useState<string | null>(null);
  const [pendingScope, setPendingScope] = useState<string | null>(null);
  const [replyTo, setReplyTo] = useState<string | null>(null);
  const [replyDraft, setReplyDraft] = useState("");
  const confirmationRef = useRef<HTMLElement>(null);
  useEffect(() => {
    if (confirmation) confirmationRef.current?.focus();
  }, [confirmation]);
  const active = view.ledger.active;
  const document = view.document;
  if (!active) return null;
  const editable = !active.recoveryRequired;
  const reserved = isReservation(active.phase);
  const canRecover =
    active.recoveryRequired &&
    reserved &&
    (!document || document.events.length === 0);
  const recovery = view.recovery;
  const canManuallyCompleteRecovery =
    active.recoveryRequired &&
    !!recovery?.attempts.length &&
    recovery.attempts.every((attempt) =>
      ["exited", "launchUncertain"].includes(attempt.observation),
    );
  const sessionLink = document?.sessionLink ?? null;
  const canAssociateSession =
    !!document &&
    !!currentSession &&
    currentSession.projectPath === active.projectId &&
    !sessionLink &&
    !active.recoveryRequired;
  const canDispatch =
    !!document &&
    isReservation(active.phase) &&
    !active.recoveryRequired &&
    !!sessionLink &&
    !!currentSession &&
    currentSession.id === sessionLink.id &&
    currentSession.projectPath === active.projectId &&
    currentSession.toolId === sessionLink.toolId &&
    currentSession.toolId === "claude";
  const canReassociate =
    !active.recoveryRequired &&
    active.phase === "recoveredReserved" &&
    !!sessionLink &&
    !!currentSession &&
    currentSession.id !== sessionLink.id &&
    currentSession.projectPath === active.projectId &&
    currentSession.toolId === sessionLink.toolId;
  const canStop =
    !active.recoveryRequired &&
    (active.phase === "running" ||
      active.phase === "verifying" ||
      active.phase === "pausing");
  const attempts = latestAttempts(document?.events ?? []);
  const reviewerReturned =
    !attempts.some((event) => event.state === "unknown") &&
    (document?.workflow?.nodes ?? []).some((node) => {
      if (node.role.toLowerCase() !== "reviewer") return false;
      return attempts.some(
        (event) => event.stepId === node.id && event.state === "failed",
      );
    });
  return (
    <article className="task-card">
      <div className="task-heading">
        <div>
          <p className="eyebrow">当前任务</p>
          <h2>{pendingGoal ?? document?.plan.goal ?? "待补全的任务计划"}</h2>
        </div>
        <span
          className={`badge ${active.recoveryRequired ? "badge-attention" : "badge-installed"}`}
        >
          {active.recoveryRequired
            ? "需要核实"
            : (phaseLabels[active.phase] ?? "未知状态 · 待核实")}
        </span>
      </div>
      <div className="task-meta">
        <span>{projectName ?? displayPath(active.projectId)}</span>
        {document && <span>负责人 · {document.plan.owner}</span>}
      </div>
      {document ? (
        <section className="session-link-card" aria-label="关联 CLI 会话">
          <div>
            <strong>
              {sessionLink ? "已关联 CLI 会话" : "尚未关联 CLI 会话"}
            </strong>
            <p>
              {sessionLink
                ? `${sessionLink.toolName} · ${sessionLink.id}`
                : currentSession &&
                    currentSession.projectPath === active.projectId
                  ? `当前会话：${currentSession.toolName}`
                  : "打开同一项目下的 CLI 会话后，可在这里明确关联。"}
            </p>
          </div>
          {canReassociate ? (
            <div>
              <p>
                原会话结束后可关联当前会话，原关联记录保留。此操作不会自动执行任务。
              </p>
              <button
                type="button"
                className="ghost-button"
                disabled={busy}
                onClick={onReassociateSession}
              >
                将已接回任务关联到当前会话
              </button>
            </div>
          ) : null}
          {document.sessionLinkHistory?.length ? (
            <details>
              <summary>历史会话关联</summary>
              <ul>
                {document.sessionLinkHistory.map((link) => (
                  <li key={link.id}>
                    {link.toolName} · {link.id}
                  </li>
                ))}
              </ul>
            </details>
          ) : null}
        </section>
      ) : null}
      {document ? (
        <section className="task-notice" aria-label="创建与派发">
          <h3>创建与派发</h3>
          <ol>
            <li>
              <strong>创建</strong>
              <p>计划已保存。保存计划不会派发。</p>
            </li>
            <li>
              <strong>关联</strong>
              {canAssociateSession ? (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={onAssociateSession}
                >
                  关联当前会话
                </button>
              ) : sessionLink ? (
                <p>已关联 {sessionLink.toolName}。关联不会派发。</p>
              ) : (
                <p>先打开同一项目的 CLI 会话，再关联。关联不会派发。</p>
              )}
            </li>
            <li>
              <strong>派发</strong>
              {canDispatch ? (
                <>
                  <button
                    type="button"
                    className="primary-button"
                    disabled={busy}
                    onClick={onDispatch}
                  >
                    {busy ? "正在执行受控接力…" : "开始受控执行"}
                  </button>
                  <p>登记到队列不是派发。</p>
                </>
              ) : isReservation(active.phase) ? (
                <p>尚未派发。登记到队列不是派发。</p>
              ) : (
                <p>已经离开未开始状态。登记到队列不是派发。</p>
              )}
            </li>
          </ol>
        </section>
      ) : null}
      {active.recoveryRequired ? (
        <section
          className="task-notice notice-attention"
          aria-label="核实任务状态"
        >
          <h3>
            {reviewerReturned ? "验收未通过，已退回" : "先确认这项任务的状态"}
          </h3>
          <p>
            {reviewerReturned
              ? "审查节点给出了不通过结论。任务仍占用执行位置，证据闸门不会通过。"
              : "任务来自另一个窗口或上次运行。核实前会保留当前任务，避免重复执行。"}
          </p>
          {canRecover ? (
            <>
              <p>
                这项任务尚未开始执行。检查原进程已退出后，可以接回计划，或结束本次安排。
              </p>
              <div className="action-row">
                <button
                  className="primary-button"
                  disabled={busy}
                  onClick={() => onRecover(false)}
                >
                  核实并接回任务
                </button>
                <button
                  className="ghost-button"
                  disabled={busy}
                  onClick={() => setConfirmation("release")}
                >
                  结束本次安排
                </button>
              </div>
            </>
          ) : (
            <>
              <p>
                {reviewerReturned
                  ? "这不是结果不明。确认相关进程已经退出后，才能结束本次安排。"
                  : "这是一次受管执行的待核实状态。系统会读取已记录的进程身份；只在全部旧尝试确认退出后，才允许接回任务。"}
              </p>
              {recovery?.attempts.length ? (
                <ul className="recovery-attempts">
                  {recovery.attempts.map((attempt) => (
                    <li key={attempt.attemptId}>
                      <span>{attempt.stepId}</span>
                      <strong>
                        {recoveryObservationLabels[attempt.observation]}
                      </strong>
                      <small>{attempt.attemptId}</small>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="recovery-empty">
                  尚未读取到可核实的执行尝试，继续保持占用。
                </p>
              )}
              <div className="action-row">
                <button
                  className="ghost-button"
                  disabled={busy}
                  onClick={onRefresh}
                >
                  重新核对
                </button>
                {recovery?.allExited ? (
                  <button
                    className="primary-button"
                    disabled={busy}
                    onClick={onResumeAfterRecovery}
                  >
                    核实并接回任务
                  </button>
                ) : null}
                {canManuallyCompleteRecovery ? (
                  <button
                    className="danger-button"
                    disabled={busy}
                    onClick={() => setConfirmation("complete")}
                  >
                    人工核实并结束任务
                  </button>
                ) : null}
              </div>
            </>
          )}
        </section>
      ) : !reserved ? (
        <section
          className="task-notice notice-attention"
          aria-label="受控执行状态"
          aria-live="polite"
        >
          <h3>{phaseLabels[active.phase] ?? "任务状态待核实"}</h3>
          <p>
            {phaseMessages[active.phase] ??
              "当前状态无法识别，系统保留任务占用，请重新读取后再决定下一步。"}
          </p>
          {active.phase === "waitingInput" ? (
            <div className="action-row">
              <button
                type="button"
                className="primary-button"
                disabled={busy}
                onClick={() => setConfirmation("complete")}
              >
                确认完成并释放任务
              </button>
              <span>
                系统会再次核验执行进程；进程全部退出后才能开始下一项任务。
              </span>
            </div>
          ) : null}
        </section>
      ) : (
        <section className="task-notice" aria-label="下一步">
          <h3>
            {document
              ? canDispatch
                ? "计划已保存，可以开始受控执行"
                : "计划已保存，可以整理交付文件"
              : "补全计划后继续"}
          </h3>
          <p>
            {document
              ? "受控执行会按执行 Agent → 验收 Agent 顺序运行，只使用受限的本地只读 relay；当前终端不会被接管。"
              : "你可以在这里查看计划、添加已有文件并核对版本。"}
          </p>
          {document &&
          sessionLink &&
          isReservation(active.phase) &&
          !canDispatch ? (
            <p className="tool-detail">
              选择已关联且仍运行中的 Claude Code 会话后，才会显示受控执行入口。
            </p>
          ) : null}
        </section>
      )}
      {document ? (
        <>
          {active.phase === "recoveredReserved" && onRevisePlan ? (
            <form
              className="task-section"
              aria-label="修订计划"
              onSubmit={(event) => {
                event.preventDefault();
                const form = new FormData(event.currentTarget);
                const goal = String(form.get("revised-goal") ?? "").trim();
                const scope = String(form.get("revised-scope") ?? "").trim();
                if (!goal || !scope) return;
                setPendingGoal(goal);
                setPendingScope(scope);
                onRevisePlan(goal, scope);
              }}
            >
              <h3>修订接回后的计划</h3>
              <p>保存修订不会派发，也不会生成证据闸门。</p>
              <label>
                修订后的目标
                <input
                  name="revised-goal"
                  defaultValue={document.plan.goal}
                  maxLength={2000}
                />
              </label>
              <label>
                修订后的范围
                <input
                  name="revised-scope"
                  defaultValue={document.plan.scope}
                  maxLength={2000}
                />
              </label>
              <button type="submit" className="ghost-button" disabled={busy}>
                保存修订，不派发
              </button>
            </form>
          ) : null}
          <section className="task-section" aria-labelledby="scope-title">
            <h3 id="scope-title">工作范围</h3>
            <p className="task-summary">
              {pendingScope ?? document.plan.scope}
            </p>
            <details className="task-details">
              <summary>项目路径与任务详情</summary>
              <dl className="task-facts">
                <dt>项目路径</dt>
                <dd className="task-path">{displayPath(active.projectId)}</dd>
                <dt>交付目录</dt>
                <dd className="task-path">{document.plan.outputDir}</dd>
                <dt>任务编号</dt>
                <dd className="task-id">{active.taskId}</dd>
              </dl>
            </details>
          </section>
          <section className="task-section" aria-labelledby="progress-title">
            <div className="section-heading">
              <h3 id="progress-title">执行进度</h3>
              <span className="section-caption">执行与验收按顺序进行</span>
            </div>
            <ol className="task-steps">
              <li className="step-saved">
                <span className="step-number" aria-hidden="true">
                  01
                </span>
                <div>
                  <strong>任务计划</strong>
                  <p className="tool-detail">已保存</p>
                </div>
              </li>
              {document.plan.steps.map((step, index) => {
                const stepAttempts = attempts.filter(
                  (event) => event.stepId === step.id,
                );
                return (
                  <li key={step.id}>
                    <span className="step-number" aria-hidden="true">
                      {String(index + 2).padStart(2, "0")}
                    </span>
                    <div className="step-body">
                      <strong>{step.title}</strong>
                      <p className="task-assignee">{step.assignee}</p>
                      {stepAttempts.length === 0 ? (
                        <p className="tool-detail">尚未开始</p>
                      ) : (
                        stepAttempts.map((attempt) => (
                          <div className="task-attempt" key={attempt.attemptId}>
                            <span className="badge">
                              {attemptLabels[attempt.state]}
                            </span>
                            <p className="task-summary">{attempt.summary}</p>
                            <details className="task-details">
                              <summary>执行记录详情</summary>
                              <small>尝试 {attempt.attemptId}</small>
                            </details>
                          </div>
                        ))
                      )}
                    </div>
                  </li>
                );
              })}
            </ol>
            {document.workflow?.nodes?.length ? (
              <section aria-label="工作流节点记录">
                <h4>工作流节点</h4>
                {(() => {
                  const openAttempt = attempts.find(
                    (event) => event.attemptId === openRunId,
                  );
                  const openNode = openAttempt
                    ? document.workflow?.nodes.find(
                        (node) => node.id === openAttempt.stepId,
                      )
                    : undefined;
                  if (openAttempt && openNode) {
                    const started = recordedStart(
                      document.events,
                      openAttempt.attemptId,
                      openAttempt.id,
                    );
                    return (
                      <section aria-label="本次执行记录">
                        <h5>{openNode.name}</h5>
                        <p>{attemptLabels[openAttempt.state]}</p>
                        {started ? <p>记录的开始：{started.summary}</p> : null}
                        <p className="task-summary">
                          记录的结果：{openAttempt.summary}
                        </p>
                        <small>尝试 {openAttempt.attemptId}</small>
                        <LaunchIdentity
                          events={document.events}
                          attemptId={openAttempt.attemptId}
                        />
                        <StopRecord stop={openAttempt.stop} />
                        <p>{recordedTiming(openAttempt, started)}</p>
                        <button
                          type="button"
                          className="ghost-button"
                          onClick={() => setOpenRunId(null)}
                        >
                          返回任务
                        </button>
                      </section>
                    );
                  }
                  const query = runQuery.trim().toLowerCase();
                  const visible = document.workflow!.nodes.filter((node) => {
                    const attempt = attempts
                      .filter((event) => event.stepId === node.id)
                      .at(-1);
                    const started = attempt
                      ? recordedStart(
                          document.events,
                          attempt.attemptId,
                          attempt.id,
                        )
                      : undefined;
                    if (!query) return true;
                    return [
                      node.name,
                      node.role,
                      attempt ? attemptLabels[attempt.state] : "尚未开始",
                      started?.summary ?? "",
                      attempt?.summary ?? "",
                    ]
                      .join(" ")
                      .toLowerCase()
                      .includes(query);
                  });
                  const recorded = recordedReportOrder(
                    document.workflow!.nodes,
                    document.events,
                  );
                  return (
                    <>
                      {recorded.length > 0 ? (
                        <section aria-label="已保存的上游报告">
                          <h4>已保存的上游报告</h4>
                          <ol>
                            {recorded.map((node) => {
                              const attempt = attempts
                                .filter((event) => event.stepId === node.id)
                                .at(-1);
                              const started = document.events.find(
                                (event) =>
                                  event.stepId === node.id &&
                                  event.state === "running",
                              );
                              return (
                                <li key={node.id}>
                                  <strong>{node.name}</strong>
                                  {started ? (
                                    <p>记录的开始：{started.summary}</p>
                                  ) : null}
                                  {attempt && attempt.state !== "running" ? (
                                    <p>记录的结果：{attempt.summary}</p>
                                  ) : null}
                                </li>
                              );
                            })}
                          </ol>
                        </section>
                      ) : null}
                      <label>
                        搜索执行记录
                        <input
                          value={runQuery}
                          onChange={(event) => setRunQuery(event.target.value)}
                        />
                      </label>
                      {visible.length === 0 ? (
                        <p>没有匹配的执行记录</p>
                      ) : (
                        <ol>
                          {visible.map((node) => {
                            const attempt = attempts
                              .filter((event) => event.stepId === node.id)
                              .at(-1);
                            const started = attempt
                              ? recordedStart(
                                  document.events,
                                  attempt.attemptId,
                                  attempt.id,
                                )
                              : undefined;
                            return (
                              <li key={node.id}>
                                <strong>{node.name}</strong>
                                <span>{node.role}</span>
                                <p>
                                  {attempt
                                    ? attemptLabels[attempt.state]
                                    : "尚未开始"}
                                </p>
                                {attempt?.state === "failed" &&
                                node.role.toLowerCase() === "reviewer" ? (
                                  <p>验收未通过，已退回</p>
                                ) : null}
                                {started ? (
                                  <p>记录的开始：{started.summary}</p>
                                ) : null}
                                {attempt ? (
                                  <p className="task-summary">
                                    记录的结果：{attempt.summary}
                                  </p>
                                ) : null}
                                {attempt ? (
                                  <small>尝试 {attempt.attemptId}</small>
                                ) : null}
                                {attempt ? (
                                  <button
                                    type="button"
                                    className="ghost-button"
                                    onClick={() =>
                                      setOpenRunId(attempt.attemptId)
                                    }
                                  >
                                    查看{node.name}的本次记录
                                  </button>
                                ) : null}
                              </li>
                            );
                          })}
                        </ol>
                      )}
                    </>
                  );
                })()}
              </section>
            ) : null}
            <p className="tool-detail">
              结果已提交不代表主任务完成，仍需核对验收结果。
            </p>
            <section className="task-notice" aria-label="证据闸门">
              <strong>
                {document.evidence ? "证据已绑定" : "尚未生成证据闸门"}
              </strong>
              <p>
                {document.evidence
                  ? `检查器 ${document.evidence.checkerVersion} · 执行与验收均已通过；产物变化后会自动失效。`
                  : reviewerReturned
                    ? "审查退回不会生成通过的证据闸门。"
                    : "只有执行、验收、计划和交付文件版本一致时，系统才允许释放任务。"}
              </p>
            </section>
          </section>
          <section className="task-section" aria-label="本地留言">
            <div className="section-heading">
              <h3>本地留言</h3>
              <span className="section-caption">只属于这项任务</span>
            </div>
            <p className="tool-detail">
              这不是执行记录，也不会让证据闸门通过。
            </p>
            {document.notes?.length ? (
              <ol>
                {document.notes.map((note) => (
                  <li key={note.id}>
                    <strong>{note.author}</strong>
                    <p>{note.body}</p>
                    <small>{note.id}</small>
                    {note.replies?.length ? (
                      <ul>
                        {note.replies.map((reply) => (
                          <li key={reply.id}>
                            <strong>{reply.author}</strong>
                            <p>{reply.body}</p>
                            <small>{reply.id}</small>
                          </li>
                        ))}
                      </ul>
                    ) : null}
                    {onReply ? (
                      replyTo === note.id ? (
                        <form
                          onSubmit={(event) => {
                            event.preventDefault();
                            const body = replyDraft.trim();
                            if (!body) return;
                            onReply(note.id, body);
                            setReplyDraft("");
                            setReplyTo(null);
                          }}
                        >
                          <label>
                            回复这条留言
                            <textarea
                              name="reply"
                              maxLength={1000}
                              value={replyDraft}
                              onChange={(event) =>
                                setReplyDraft(event.target.value)
                              }
                            />
                          </label>
                          <button
                            type="submit"
                            className="ghost-button"
                            disabled={busy || replyDraft.trim().length === 0}
                          >
                            保存回复
                          </button>
                        </form>
                      ) : (
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={busy}
                          onClick={() => {
                            setReplyTo(note.id);
                            setReplyDraft("");
                          }}
                        >
                          回复{note.id}
                        </button>
                      )
                    ) : null}
                  </li>
                ))}
              </ol>
            ) : (
              <p>还没有留给这项任务的话</p>
            )}
            {onAddNote ? (
              <form
                onSubmit={(event) => {
                  event.preventDefault();
                  const body = noteDraft.trim();
                  if (!body) return;
                  onAddNote(body);
                  setNoteDraft("");
                }}
              >
                <label>
                  留给这项任务的话
                  <textarea
                    name="note"
                    maxLength={1000}
                    value={noteDraft}
                    onChange={(event) => setNoteDraft(event.target.value)}
                  />
                </label>
                <button
                  type="submit"
                  className="ghost-button"
                  disabled={busy || noteDraft.trim().length === 0}
                >
                  保存留言
                </button>
              </form>
            ) : null}
          </section>
          <section className="task-section" aria-label="任务自动化">
            <div className="section-heading">
              <h3>暂停的自动化</h3>
            </div>
            {document.automation && !document.automation.enabled ? (
              <>
                <p>
                  已保存暂停自动化 {document.automation.name}
                  。不会自动执行，也没有因此派发。
                </p>
                <PausedScheduleFacts
                  schedule={boundSchedule}
                  busy={busy}
                  onRun={onRunAutomation}
                />
              </>
            ) : onSaveAutomation ? (
              <form
                onSubmit={(event) => {
                  event.preventDefault();
                  const name = automationName.trim();
                  if (!name) return;
                  onSaveAutomation(name);
                  setAutomationName("");
                }}
              >
                <label>
                  自动化名称
                  <input
                    name="automation-name"
                    value={automationName}
                    maxLength={80}
                    onChange={(event) => setAutomationName(event.target.value)}
                  />
                </label>
                <button
                  type="submit"
                  className="ghost-button"
                  disabled={busy || automationName.trim().length === 0}
                >
                  保存暂停的自动化
                </button>
              </form>
            ) : (
              <p>还没有绑定暂停的自动化。</p>
            )}
          </section>
          <section className="task-section" aria-label="任务留意">
            <div className="section-heading">
              <h3>任务留意</h3>
            </div>
            <p>
              {document.watch?.watching
                ? "正在留意这项任务。留意不会启动执行，也不会生成证据闸门。"
                : "还没有留意这项任务。"}
            </p>
            {onWatch ? (
              <button
                type="button"
                className="ghost-button"
                disabled={busy}
                onClick={() => onWatch(!document.watch?.watching)}
              >
                {document.watch?.watching ? "停止留意" : "留意这项任务"}
              </button>
            ) : null}
          </section>
          <section className="task-section" aria-labelledby="artifacts-title">
            <div className="section-heading">
              <h3 id="artifacts-title">交付文件</h3>
              <span className="section-caption">
                {document.artifacts.length} 个版本
              </span>
            </div>
            {document.artifacts.length === 0 ? (
              <div className="artifact-empty">
                <strong>还没有交付文件</strong>
                <p>
                  将已有 SQL、设计文档或报告关联到任务，之后可以查看内容和版本。
                </p>
              </div>
            ) : (
              <ul className="task-artifacts">
                {document.artifacts.map((artifact) => (
                  <li key={artifact.id}>
                    <div className="artifact-topline">
                      <div>
                        <strong>{artifact.label}</strong>
                        <span className="badge">v{artifact.version}</span>
                      </div>
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy}
                        onClick={() => onPreview(artifact.id)}
                      >
                        查看内容
                      </button>
                    </div>
                    <p className="task-path">{artifact.relativePath}</p>
                    <details className="task-details">
                      <summary>版本校验信息</summary>
                      <small>
                        SHA-256 {artifact.sha256} · {artifact.bytes} 字节
                      </small>
                    </details>
                  </li>
                ))}
              </ul>
            )}
            {editable && (
              <details
                className="artifact-add"
                open={document.artifacts.length === 0 ? true : undefined}
              >
                <summary>添加交付文件</summary>
                <form
                  className="artifact-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const form = new FormData(event.currentTarget);
                    onReference(
                      String(form.get("path") ?? "").trim(),
                      String(form.get("label") ?? "").trim(),
                    );
                  }}
                >
                  <label>
                    文件路径
                    <input
                      name="path"
                      placeholder="例如 reports/check.md"
                      required
                      disabled={busy}
                      aria-describedby="artifact-path-hint"
                    />
                  </label>
                  <label>
                    显示名称
                    <input
                      name="label"
                      placeholder="例如 数据核对报告"
                      maxLength={120}
                      required
                      disabled={busy}
                    />
                  </label>
                  <small id="artifact-path-hint">
                    相对于交付目录；支持已有 SQL、Markdown、TXT、JSON，最大 1
                    MiB。
                  </small>
                  <button className="primary-button" disabled={busy}>
                    保存文件版本
                  </button>
                </form>
              </details>
            )}
            {preview &&
              document.artifacts.some(
                (item) =>
                  item.id === preview.id && item.sha256 === preview.sha256,
              ) && (
                <section className="artifact-preview" aria-label="文件内容">
                  <h3>已核对版本的内容</h3>
                  <pre>{preview.content}</pre>
                </section>
              )}
          </section>
        </>
      ) : (
        <p className="tool-detail">
          这项任务尚无计划文档。接回当前未执行的任务后，可以补全计划。
        </p>
      )}
      {editable && reserved && (
        <div className="task-end">
          <button
            className="ghost-button"
            disabled={busy}
            onClick={() => setConfirmation("cancel")}
          >
            取消这项任务
          </button>
          <span>仅适用于尚未执行的任务</span>
        </div>
      )}
      {canStop && active.phase !== "pausing" && (
        <div className="task-end">
          <button className="danger-button" disabled={busy} onClick={onStop}>
            请求停止受控执行
          </button>
          <span>停止请求会先写入任务记录；确认前任务仍保持占用。</span>
        </div>
      )}
      {confirmation && (
        <section
          ref={confirmationRef}
          tabIndex={-1}
          className="confirmation-panel"
          role="group"
          aria-label="确认结束任务"
        >
          <h3>
            {confirmation === "cancel"
              ? "取消这项尚未执行的任务？"
              : confirmation === "release"
                ? "核实后结束本次安排？"
                : "确认任务已完成并释放占用？"}
          </h3>
          <p>
            {confirmation === "complete"
              ? "请先人工核对交付结果和进程状态。释放后计划和文件记录保留，可以安排下一项任务。"
              : "计划和文件记录会保留。确认后才能安排下一项任务。"}
          </p>
          <div className="action-row">
            <button
              className="ghost-button"
              disabled={busy}
              onClick={() => setConfirmation(null)}
            >
              返回任务
            </button>
            <button
              className="danger-button"
              disabled={busy}
              onClick={() => {
                const action = confirmation;
                setConfirmation(null);
                if (action === "cancel") onCancel();
                else if (action === "release") onRecover(true);
                else onReleaseCompleted?.();
              }}
            >
              {confirmation === "cancel"
                ? "确认取消任务"
                : confirmation === "release"
                  ? "核实并结束安排"
                  : "确认完成并释放"}
            </button>
          </div>
        </section>
      )}
    </article>
  );
}

export function QueueList({
  queue,
  busy = false,
  onCancel,
  onPromote,
}: {
  queue?: QueueItem[] | null;
  busy?: boolean;
  onCancel?: (
    item: QueueItem,
  ) => Promise<boolean | undefined> | boolean | undefined;
  onPromote?: (
    item: QueueItem,
  ) => Promise<boolean | undefined> | boolean | undefined;
}) {
  const items = queue ?? [];
  const [confirmation, setConfirmation] = useState<QueueItem | null>(null);
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [promotingKey, setPromotingKey] = useState<string | null>(null);
  const queueKey = (item: QueueItem) => `${item.taskId}\u0000${item.requestId}`;

  useEffect(() => {
    if (
      pendingKey &&
      !items.some(
        (item) => `${item.taskId}\u0000${item.requestId}` === pendingKey,
      )
    ) {
      setPendingKey(null);
    }
    if (
      promotingKey &&
      !items.some(
        (item) => `${item.taskId}\u0000${item.requestId}` === promotingKey,
      )
    ) {
      setPromotingKey(null);
    }
  }, [items, pendingKey, promotingKey]);

  function requestPromote(item: QueueItem) {
    if (busy || item.position !== 1 || item.state !== "queued" || !onPromote)
      return;
    const key = queueKey(item);
    setPromotingKey(key);
    void Promise.resolve(onPromote(item)).then(
      (success) => {
        if (success === false) {
          setPromotingKey((current) => (current === key ? null : current));
        }
      },
      () => setPromotingKey((current) => (current === key ? null : current)),
    );
  }

  function requestCancel(item: QueueItem) {
    if (busy || item.state !== "queued" || !onCancel) return;
    setConfirmation(item);
  }

  function confirmCancel(item: QueueItem) {
    setConfirmation(null);
    const key = queueKey(item);
    setPendingKey(key);
    const result = onCancel?.(item);
    void Promise.resolve(result).then(
      (success) => {
        if (success === false) {
          setPendingKey((current) => (current === key ? null : current));
        }
      },
      () => {
        setPendingKey((current) => (current === key ? null : current));
      },
    );
  }

  return (
    <section className="task-section" aria-labelledby="queue-title">
      <div className="section-heading">
        <h2 id="queue-title">排队任务</h2>
        <span className="section-caption">FIFO · 当前任务之后</span>
      </div>
      {items.length === 0 ? (
        <p className="tool-detail">当前没有排队任务。</p>
      ) : (
        <ol className="task-steps queue-list">
          {items.map((item) => {
            const pending = pendingKey === queueKey(item);
            const promoting = promotingKey === queueKey(item);
            const cancellable = item.state === "queued" && !!onCancel;
            const promotable =
              item.position === 1 && item.state === "queued" && !!onPromote;
            const displayedState = pending ? "cancelling" : item.state;
            return (
              <li key={`${item.position}-${item.taskId}-${item.requestId}`}>
                <span
                  className="step-number"
                  aria-label={`队列位置 ${item.position}`}
                >
                  {String(item.position).padStart(2, "0")}
                </span>
                <div className="step-body">
                  <div className="artifact-topline">
                    <div>
                      <strong>
                        {item.summary?.trim() || "未命名排队任务"}
                      </strong>
                      <span className="badge">
                        {queueStateLabel(displayedState)}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={busy || pending || promoting || !cancellable}
                      title={
                        cancellable
                          ? "取消排队后仍保留任务历史"
                          : "状态未核实，暂不能操作"
                      }
                      onClick={() => requestCancel(item)}
                    >
                      {pending ? "正在取消排队…" : "取消排队"}
                    </button>
                    {promotable ? (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy || pending || promoting}
                        onClick={() => requestPromote(item)}
                        title="只补全计划并预留队首，不启动 CLI"
                      >
                        {promoting ? "正在预留…" : "补全计划并预留"}
                      </button>
                    ) : null}
                  </div>
                  <p className="task-id">任务 {item.taskId}</p>
                  {item.owner?.trim() ? (
                    <p className="task-assignee">负责人 · {item.owner}</p>
                  ) : null}
                  {confirmation && queueKey(confirmation) === queueKey(item) ? (
                    <div
                      className="task-notice notice-attention"
                      role="alert"
                      aria-label="取消排队确认"
                    >
                      <p>
                        只取消这项排队请求，不删除任务文档、产物或历史记录。
                      </p>
                      <div className="action-row">
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={busy}
                          onClick={() => setConfirmation(null)}
                        >
                          保留排队
                        </button>
                        <button
                          type="button"
                          className="danger-button"
                          disabled={busy}
                          onClick={() => confirmCancel(item)}
                        >
                          确认取消排队
                        </button>
                      </div>
                    </div>
                  ) : null}
                </div>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

export function QueueRegistration({
  busy,
  onRegister,
}: {
  busy: boolean;
  onRegister: (summary: string) => void;
}) {
  const [summary, setSummary] = useState("");
  return (
    <form
      className="task-form"
      aria-label="登记下一项"
      onSubmit={(event) => {
        event.preventDefault();
        const text = summary.trim();
        if (!text) return;
        onRegister(text);
        setSummary("");
      }}
    >
      <h3>登记下一项</h3>
      <p>只进入队列，不占用当前执行位置，也不开始执行。</p>
      <label>
        下一项要做什么
        <textarea
          name="next-goal"
          value={summary}
          maxLength={2000}
          onChange={(event) => setSummary(event.target.value)}
        />
      </label>
      <button
        type="submit"
        className="ghost-button"
        disabled={busy || summary.trim().length === 0}
      >
        登记到队列，不开始执行
      </button>
    </form>
  );
}

export function PlanForm({
  projects,
  busy,
  projectBusy,
  activeProject,
  draft,
  onDraftChange,
  onAddProject,
  onSubmit,
}: {
  projects: Project[];
  busy: boolean;
  projectBusy: boolean;
  activeProject?: string;
  draft: PlanInput;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onSubmit: (input: PlanInput) => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const projectId = selectedProject(draft, projects, activeProject);
  function change(field: keyof PlanInput, value: string) {
    setProblem(null);
    onDraftChange({ ...draft, [field]: value });
  }
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const input = {
      ...draft,
      projectId,
      goal: draft.goal.trim(),
      owner: draft.owner.trim(),
      scope: draft.scope.trim(),
      outputDir: draft.outputDir.trim(),
    };
    const issue = planProblem(input);
    if (issue) {
      setProblem(issue);
      return;
    }
    onSubmit(input);
  }
  return (
    <div className="plan-layout">
      <form className="task-form" onSubmit={submit}>
        <div>
          <p className="eyebrow">{activeProject ? "继续整理" : "新任务"}</p>
          <h2>{activeProject ? "补全任务计划" : "安排下一项工作"}</h2>
          <p className="tool-detail">写清目标和范围，让计划与交付放在一起。</p>
        </div>
        <div className="project-picker">
          <label>
            所属项目
            <select
              name="project"
              value={projectId}
              onChange={(event) => change("projectId", event.target.value)}
              disabled={busy || projectBusy || !!activeProject}
              required
            >
              <option value="">
                {projects.length === 0 ? "先添加一个本地项目" : "请选择项目"}
              </option>
              {activeProject &&
                !projects.some((project) => project.id === activeProject) && (
                  <option value={activeProject}>{activeProject}</option>
                )}
              {projects.map((project) => (
                <option value={project.id} key={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            className="ghost-button"
            disabled={busy || projectBusy}
            onClick={onAddProject}
          >
            {projectBusy ? "正在读取…" : "添加项目"}
          </button>
        </div>
        <label>
          任务目标
          <textarea
            name="goal"
            value={draft.goal}
            onChange={(event) => change("goal", event.target.value)}
            placeholder="例如：定位昨天订单数据减少的原因，输出核对报告"
            required
            maxLength={4000}
            disabled={busy}
            rows={3}
          />
        </label>
        <label>
          工作范围
          <textarea
            name="scope"
            value={draft.scope}
            onChange={(event) => change("scope", event.target.value)}
            placeholder="说明需要处理的文件、对象和边界，例如：只分析本地 SQL 与日志"
            required
            maxLength={2000}
            disabled={busy}
            rows={2}
          />
        </label>
        <details className="plan-options">
          <summary>负责人和交付目录</summary>
          <div className="form-options-grid">
            <label>
              负责人
              <input
                name="owner"
                value={draft.owner}
                onChange={(event) => change("owner", event.target.value)}
                maxLength={60}
                disabled={busy}
              />
            </label>
            <label>
              交付目录
              <input
                name="output"
                value={draft.outputDir}
                onChange={(event) => change("outputDir", event.target.value)}
                disabled={busy}
                aria-describedby="output-hint"
              />
            </label>
          </div>
          <small id="output-hint">
            默认使用项目目录（.）。也可填写项目内已有的相对目录。
          </small>
        </details>
        {problem && (
          <p className="form-error" role="alert">
            {problem}
          </p>
        )}
        <div className="form-submit">
          <button
            className="primary-button"
            disabled={busy || projectBusy || projects.length === 0}
          >
            {busy ? "正在处理…" : "保存任务计划"}
          </button>
          <span>暂存内容在切换页面后保留，关闭应用后不保留。</span>
        </div>
      </form>
      <aside className="plan-guide" aria-label="任务流程说明">
        <p className="eyebrow">从计划到交付</p>
        <ol>
          <li>
            <strong>明确要做什么</strong>
            <p>选择项目，写下目标和允许处理的范围。</p>
          </li>
          <li>
            <strong>围绕同一任务推进</strong>
            <p>记录执行与验收过程，始终保留当前任务。</p>
          </li>
          <li>
            <strong>核对交付内容</strong>
            <p>查看文件和版本，确认结果是否符合预期。</p>
          </li>
        </ol>
        <div className="availability-note">
          <strong>当前可用</strong>
          <p>计划保存、文件版本和未执行任务的恢复。自动执行入口尚未开放。</p>
        </div>
      </aside>
    </div>
  );
}

export default function TaskWorkbench({
  projects,
  projectBusy,
  projectError,
  draft,
  onDraftChange,
  onAddProject,
  onRefreshProjects,
  currentSession,
  onOpenBoardCard,
  onBoardView,
  boardPaused = false,
}: {
  boardPaused?: boolean;
  onBoardView?: (snapshot: WorkbenchView | null) => void;
  onOpenBoardCard?: () => void;
  projects: Project[];
  projectBusy: boolean;
  projectError: string | null;
  draft: PlanInput;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onRefreshProjects: () => void;
  currentSession: SessionInfo | null;
}) {
  const [view, setView] = useState<WorkbenchView | null>(null);
  const [boundSchedule, setBoundSchedule] = useState<
    ScheduledTask | null | undefined
  >(undefined);
  const scheduleId =
    view?.document?.automation && !view.document.automation.enabled
      ? view.document.automation.scheduleId
      : null;
  useEffect(() => {
    if (!scheduleId) {
      setBoundSchedule(undefined);
      return;
    }
    let cancelled = false;
    setBoundSchedule(undefined);
    void (async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const [tasks] = await invoke<[ScheduledTask[], string | null]>(
          "scheduled_tasks_snapshot",
        );
        if (cancelled) return;
        setBoundSchedule(tasks.find((task) => task.id === scheduleId) ?? null);
      } catch {
        if (!cancelled) setBoundSchedule(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [scheduleId]);
  const [readError, setReadError] = useState<string | null>(null);
  useEffect(() => {
    onBoardView?.(readError ? null : view);
  }, [view, readError, onBoardView]);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [boardNote, setBoardNote] = useState("");
  const [boardRunLine, setBoardRunLine] = useState("");
  const [cancelRequestId, setCancelRequestId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [updated, setUpdated] = useState<string | null>(null);
  const canvasRef = useRef<HTMLDivElement>(null);
  const [botNodes, setBotNodes] = useState<
    {
      id: string;
      name: string;
      role: string;
      cli?: string;
      x?: number;
      y?: number;
    }[]
  >(() => [
    { id: "worker", name: "执行 Bot", role: "Worker" },
    { id: "reviewer", name: "审查 Bot", role: "Reviewer" },
  ]);
  const [botEdges, setBotEdges] = useState(() => [
    { from: "worker", to: "reviewer" },
  ]);
  const [squadName, setSquadName] = useState("");
  const [squadMembers, setSquadMembers] = useState<string[] | null>(null);
  const [selectedBot, setSelectedBot] = useState<string | null>(null);
  const [botDraft, setBotDraft] = useState({
    name: "",
    role: "自定义",
    cli: "claude",
  });
  useEffect(() => {
    const node = botNodes.find((item) => item.id === selectedBot);
    if (node) {
      setBotDraft({
        name: node.name,
        role: node.role,
        cli: node.cli?.trim() || "claude",
      });
    }
  }, [selectedBot, botNodes]);
  useEffect(() => {
    if (!view?.document?.workflow) return;
    setBotNodes(
      view.document.workflow.nodes.map((node) => ({
        id: node.id,
        name: node.name,
        role: node.role,
        cli: node.cli || "claude",
        x: node.x,
        y: node.y,
      })),
    );
    setBotEdges(view.document.workflow.edges);
    setSquadName(view.document.workflow.squad?.name ?? "");
    setSquadMembers(view.document.workflow.squad?.members ?? null);
  }, [view?.document?.revision]);
  const addBot = () => {
    const id = `bot-${Date.now()}`;
    setBotNodes((nodes) => [...nodes, { id, name: "新 Bot", role: "自定义" }]);
    setSelectedBot(id);
  };
  const connectSelected = () => {
    if (!selectedBot) return;
    const target = botNodes.find((node) => node.id !== selectedBot);
    if (
      !target ||
      botEdges.some(
        (edge) => edge.from === selectedBot && edge.to === target.id,
      )
    )
      return;
    setBotEdges((edges) => [...edges, { from: selectedBot, to: target.id }]);
  };
  const removeBot = () => {
    if (!selectedBot || selectedBot === "worker" || selectedBot === "reviewer")
      return;
    setBotNodes((nodes) => nodes.filter((node) => node.id !== selectedBot));
    setBotEdges((edges) =>
      edges.filter(
        (edge) => edge.from !== selectedBot && edge.to !== selectedBot,
      ),
    );
    setSelectedBot(null);
  };
  const updateBotDraft = (field: "name" | "role" | "cli", value: string) => {
    if (!selectedBot) return;
    setBotDraft((draft) => ({ ...draft, [field]: value }));
    setBotNodes((nodes) =>
      nodes.map((node) =>
        node.id === selectedBot ? { ...node, [field]: value } : node,
      ),
    );
  };
  const saveWorkflow = async () => {
    if (!view?.ledger.active) return;
    setBusy(true);
    try {
      const next = await invoke<WorkbenchView>("set_workbench_workflow", {
        taskId: view.ledger.active.taskId,
        generation: view.ledger.generation,
        expectedRevision: view.ledger.revision,
        workflow: {
          nodes: botNodes,
          edges: botEdges,
          mode: "serial",
          squad:
            squadMembers && squadName.trim()
              ? { name: squadName.trim(), members: squadMembers }
              : null,
        },
      });
      setView(next);
      setNotice("Bot 工作流已保存");
    } catch (cause) {
      setActionError(message(cause));
    } finally {
      setBusy(false);
    }
  };
  const order = useRef(requestOrder());
  const mutation = useRef(false);
  const reading = useRef(false);
  const mounted = useRef(true);
  const statusPoll = useRef<ReturnType<typeof setInterval> | null>(null);
  const statusPollInFlight = useRef(false);
  const load = useCallback(async (): Promise<boolean> => {
    if (boardPaused) return false;
    const request = order.current.next();
    reading.current = true;
    setLoading(true);
    setPreview(null);
    try {
      let next: unknown;
      try {
        next = await invoke<WorkbenchView>("workbench_snapshot");
      } catch (cause) {
        if (!message(cause).includes("账本正在被另一操作占用")) throw cause;
        await new Promise((resolve) => setTimeout(resolve, 250));
        if (!mounted.current || !order.current.current(request)) return false;
        next = await invoke<WorkbenchView>("workbench_snapshot");
      }
      if (!mounted.current || !order.current.current(request)) return false;
      if (!isWorkbenchSnapshot(next)) {
        throw new Error("任务状态返回格式无效，请重新读取");
      }
      setView((previous) => acceptSnapshot(previous, next));
      setReadError(null);
      setUpdated(
        new Date().toLocaleTimeString([], {
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        }),
      );
      return true;
    } catch (cause) {
      if (mounted.current && order.current.current(request))
        setReadError(message(cause));
      return false;
    } finally {
      if (mounted.current && order.current.current(request)) {
        reading.current = false;
        setLoading(false);
      }
    }
  }, [boardPaused]);
  const stopStatusPolling = useCallback(() => {
    if (statusPoll.current !== null) {
      clearInterval(statusPoll.current);
      statusPoll.current = null;
    }
  }, []);
  const pollStatus = useCallback(async () => {
    if (
      !mounted.current ||
      statusPollInFlight.current ||
      reading.current ||
      mutation.current
    )
      return;
    const request = order.current.next();
    statusPollInFlight.current = true;
    try {
      const next: unknown = await invoke<WorkbenchView>("workbench_snapshot");
      if (mounted.current && order.current.current(request)) {
        if (!isWorkbenchSnapshot(next)) {
          throw new Error("任务状态返回格式无效，请重新读取");
        }
        setView((previous) => acceptSnapshot(previous, next));
        setReadError(null);
      }
    } catch (cause) {
      if (mounted.current && order.current.current(request))
        setReadError(message(cause));
    } finally {
      statusPollInFlight.current = false;
    }
  }, []);
  const pollingTask =
    !boardPaused && view?.dispatchActive
      ? view.ledger.active?.taskId
      : undefined;
  const watchedTask =
    !boardPaused && view?.document?.watch?.watching
      ? view.ledger.active?.taskId
      : undefined;
  useEffect(() => {
    if (!pollingTask && !watchedTask) return;
    statusPoll.current = setInterval(
      () => void pollStatus(),
      pollingTask ? 350 : 2000,
    );
    return stopStatusPolling;
  }, [pollingTask, watchedTask, pollStatus, stopStatusPolling]);
  useEffect(() => {
    mounted.current = true;
    void load();
    const requests = order.current;
    const refreshOnFocus = () => {
      if (!mutation.current && !reading.current) void load();
    };
    window.addEventListener("focus", refreshOnFocus);
    return () => {
      mounted.current = false;
      stopStatusPolling();
      requests.next();
      window.removeEventListener("focus", refreshOnFocus);
    };
  }, [load, stopStatusPolling]);
  async function act(
    command: string,
    args?: Record<string, unknown>,
    success = "操作已保存。",
  ) {
    if (mutation.current || reading.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    setPreview(null);
    order.current.next();
    try {
      const result: unknown = await invoke(command, args);
      if (!mounted.current) return;
      if (isWorkbenchSnapshot(result)) {
        setView((previous) => acceptSnapshot(previous, result));
      }
      if (await load()) {
        setNotice(success);
        return true;
      }
    } catch (cause) {
      if (!mounted.current) return;
      await load();
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
    return false;
  }
  function ticket() {
    if (!view?.ledger.active) return {};
    return {
      taskId: view.ledger.active.taskId,
      generation: view.ledger.generation,
      expectedRevision: view.ledger.revision,
    };
  }
  async function saveBoardWatch(enabled: boolean) {
    if (mutation.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh) || !fresh.ledger.active) {
        setActionError("没有当前主任务");
        return;
      }
      const result: unknown = await invoke("set_task_watch", {
        taskId: fresh.ledger.active.taskId,
        generation: fresh.ledger.generation,
        expectedRevision: fresh.ledger.revision,
        enabled,
      });
      if (!mounted.current) return;
      if (isWorkbenchSnapshot(result)) {
        setView((previous) => acceptSnapshot(previous, result));
      }
      setNotice(
        enabled
          ? "已开始留意这项任务。留意不会启动执行。"
          : "已停止留意。没有启动执行，也没有生成证据闸门。",
      );
      await load();
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function runBoardAutomation() {
    if (mutation.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh) || !fresh.ledger.active) {
        setActionError("没有当前主任务");
        return;
      }
      const automation = fresh.document?.automation;
      if (!automation || automation.enabled) {
        setActionError("当前任务没有暂停的自动化");
        return;
      }
      const [beforeTasks] = await invoke<[ScheduledTask[], string | null]>(
        "scheduled_tasks_snapshot",
      );
      const before = beforeTasks.find(
        (task) => task.id === automation.scheduleId,
      );
      const beforeCount = before?.runs.length ?? 0;
      const beforeStarted = before?.runs[0]?.startedAtMs ?? 0;
      await invoke("run_bound_task_automation", {
        taskId: fresh.ledger.active.taskId,
        generation: fresh.ledger.generation,
        expectedRevision: fresh.ledger.revision,
      });
      const deadline = Date.now() + 60000;
      let line = "";
      while (Date.now() < deadline && mounted.current) {
        const [tasks] = await invoke<[ScheduledTask[], string | null]>(
          "scheduled_tasks_snapshot",
        );
        const match = tasks.find((task) => task.id === automation.scheduleId);
        const latest = match?.runs[0];
        const newer =
          match !== undefined &&
          match.runs.length > beforeCount &&
          (latest?.startedAtMs ?? 0) > beforeStarted;
        if (match && !match.enabled && latest && newer) {
          const output = latest.output.trim().slice(0, 160);
          line = `定时仍是关闭的。状态：${latest.status}。输出：${output}`;
          setBoundSchedule(match);
          break;
        }
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
      if (!mounted.current) return;
      if (!line) {
        setActionError("这一次没有留下关闭定时的运行记录");
        return;
      }
      setBoardRunLine(line);
      setNotice("已手动跑一次。定时仍是关闭的。");
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function saveBoardNote(body: string) {
    if (mutation.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh) || !fresh.ledger.active) {
        setActionError("没有当前主任务");
        return;
      }
      const result: unknown = await invoke("add_task_note", {
        taskId: fresh.ledger.active.taskId,
        generation: fresh.ledger.generation,
        expectedRevision: fresh.ledger.revision,
        body,
      });
      if (!mounted.current) return;
      if (isWorkbenchSnapshot(result)) {
        setView((previous) => acceptSnapshot(previous, result));
      }
      setBoardNote("");
      setNotice("留言已记在这项任务上。");
      await load();
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function saveBoardReply(noteId: string, body: string) {
    if (mutation.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh) || !fresh.ledger.active) {
        setActionError("没有当前主任务");
        return;
      }
      const result: unknown = await invoke("add_task_note_reply", {
        taskId: fresh.ledger.active.taskId,
        generation: fresh.ledger.generation,
        expectedRevision: fresh.ledger.revision,
        noteId,
        body,
      });
      if (!mounted.current) return;
      if (isWorkbenchSnapshot(result)) {
        setView((previous) => acceptSnapshot(previous, result));
      }
      setNotice("回复已记在这条留言下。");
      await load();
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function saveBoardCancel(item: QueueItem) {
    if (mutation.current || item.state !== "queued") return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh)) {
        setActionError("没有当前任务状态");
        return;
      }
      const still = (fresh.queue ?? []).find(
        (queued) =>
          queued.taskId === item.taskId &&
          queued.requestId === item.requestId &&
          queued.state === "queued",
      );
      if (!still) {
        setActionError("这项排队已经不在");
        return;
      }
      const result: unknown = await invoke("cancel_queued_workbench_task", {
        taskId: still.taskId,
        requestId: still.requestId,
        expectedRevision: fresh.ledger.revision,
      });
      if (!mounted.current) return;
      if (isWorkbenchSnapshot(result)) {
        setView((previous) => acceptSnapshot(previous, result));
      }
      setCancelRequestId(null);
      setNotice("已取消排队，任务文档和历史记录仍然保留。");
      await load();
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function showPreview(id: string) {
    if (mutation.current || reading.current) return;
    mutation.current = true;
    const request = order.current.next();
    setPreview(null);
    setActionError(null);
    setNotice(null);
    setBusy(true);
    try {
      const value = await invoke<Preview>("preview_task_artifact", {
        ...ticket(),
        artifactId: id,
      });
      if (mounted.current && order.current.current(request)) setPreview(value);
    } catch (cause) {
      if (mounted.current && order.current.current(request)) {
        await load();
        if (mounted.current) setActionError(message(cause));
      }
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  async function openBoardArtifact(artifactId: string) {
    if (mutation.current) return;
    mutation.current = true;
    setBusy(true);
    setActionError(null);
    setNotice(null);
    setPreview(null);
    order.current.next();
    try {
      const fresh: unknown = await invoke("workbench_snapshot");
      if (!mounted.current) return;
      if (!isWorkbenchSnapshot(fresh) || !fresh.ledger.active) {
        setActionError("没有当前主任务");
        return;
      }
      const value = await invoke<Preview>("preview_task_artifact", {
        taskId: fresh.ledger.active.taskId,
        generation: fresh.ledger.generation,
        expectedRevision: fresh.ledger.revision,
        artifactId,
      });
      if (!mounted.current) return;
      setPreview(value);
    } catch (cause) {
      if (mounted.current) setActionError(message(cause));
    } finally {
      mutation.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  const active = view?.ledger.active;
  const canPlan =
    !!view &&
    (!active ||
      (!view.document &&
        isReservation(active.phase) &&
        !active.recoveryRequired));
  const blocked = actionsBlocked(busy, loading, readError);
  const needsSetup = readError?.includes("尚未初始化");
  const bridgeUnavailable =
    readError !== null && isTauriBridgeUnavailable(readError);
  if (onOpenBoardCard) {
    const document = view?.document;
    const attempts = latestAttempts(document?.events ?? []);
    const latest = (stepId: string) =>
      attempts.filter((event) => event.stepId === stepId).at(-1);
    const stateLabel = (stepId: string, fallback: string) => {
      const event = latest(stepId);
      return event ? attemptLabels[event.state] : fallback;
    };
    const stateSummary = (stepId: string) => latest(stepId)?.summary;
    const reviewerFallback =
      latest("worker")?.state === "blocked"
        ? "执行 Bot 受阻 · 审查未启动"
        : active?.phase === "verifying"
          ? "等待执行结果"
          : "等待执行 Bot";
    const queue = view?.queue ?? [];
    return (
      <section
        className="bot-workflow"
        aria-label="Bot 工作流"
        aria-busy={loading}
      >
        <header className="bot-workflow-head">
          <div>
            <p className="eyebrow">Bot 工作流</p>
            <h1>
              {document?.plan.goal ||
                (active ? active.taskId : "把任务交给两个 Bot 顺序完成")}
            </h1>
            <p aria-label="画布上的任务范围">
              {document?.plan.scope
                ? `范围：${document.plan.scope}。${
                    document.workflow?.nodes?.length ? "一次只执行一个。" : ""
                  }`
                : "同一 Claude Code 引擎分两次独立只读调用：Worker → Reviewer；结果回写同一任务记录。"}
            </p>
          </div>
          <div className="bot-workflow-actions">
            <button className="ghost-button" onClick={addBot}>
              ＋ 添加 Bot
            </button>
            <button
              className="ghost-button"
              disabled={!selectedBot}
              onClick={connectSelected}
            >
              连接到选中节点
            </button>
            <button
              className="ghost-button"
              disabled={
                !selectedBot ||
                selectedBot === "worker" ||
                selectedBot === "reviewer"
              }
              onClick={removeBot}
            >
              删除自定义 Bot
            </button>
            <button
              className="ghost-button"
              disabled={!active || busy}
              onClick={() => void saveWorkflow()}
            >
              保存工作流
            </button>
            <button className="primary-button" onClick={onOpenBoardCard}>
              打开任务控制台
            </button>
          </div>
        </header>
        {readError ? (
          <div className="board-error" role="status" title={readError}>
            {needsSetup ? "任务记录尚未初始化" : "工作流读取失败"}
            <button onClick={() => void load()}>重试</button>
          </div>
        ) : null}
        {active ? (
          <p aria-label="画布上的任务状态">
            {phaseLabels[active.phase] ?? "未知状态 · 待核实"}
          </p>
        ) : null}
        {!active && queue.length === 0 ? (
          <div className="bot-workflow-empty">
            <strong>还没有运行中的 Bot 工作流</strong>
            <span>
              打开任务控制台，保存目标后即可关联当前 CLI 会话并开始执行。
            </span>
          </div>
        ) : null}
        {queue.length > 0 ? (
          <section className="bot-queue" aria-label="排队中的 Bot 任务">
            <strong>排队中</strong>
            {queue.map((item) => (
              <div key={item.requestId}>
                <button type="button" onClick={onOpenBoardCard}>
                  <span>{item.summary || item.taskId}</span>
                  <small>{queueStateLabel(item.state)}</small>
                </button>
                {item.state === "queued" ? (
                  cancelRequestId === item.requestId ? (
                    <div aria-label="取消这项排队确认">
                      <p>只取消这项排队，不删除任务文档，也不启动执行。</p>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setCancelRequestId(null)}
                      >
                        仍保留排队
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void saveBoardCancel(item)}
                      >
                        确认取消这项排队
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => setCancelRequestId(item.requestId)}
                    >
                      取消这项排队
                    </button>
                  )
                ) : null}
              </div>
            ))}
          </section>
        ) : null}
        {document ? (
          <p aria-label="画布上的证据">
            {document.evidence ? "证据已绑定" : "尚未生成证据闸门"}
          </p>
        ) : null}
        <SavedDiscussion
          notes={document?.notes ?? []}
          busy={busy}
          onReply={
            document && active
              ? (noteId, body) => void saveBoardReply(noteId, body)
              : undefined
          }
        />
        {document ? (
          <section aria-label="画布上的留意">
            <p>
              {document.watch?.watching
                ? "正在留意这项任务。留意不会启动执行，也不会生成证据闸门。"
                : "还没有留意这项任务。"}
            </p>
            <button
              type="button"
              disabled={busy}
              onClick={() => void saveBoardWatch(!document.watch?.watching)}
            >
              {document.watch?.watching
                ? "在画布停止留意"
                : "在画布留意这项任务"}
            </button>
          </section>
        ) : null}
        {document?.automation && !document.automation.enabled ? (
          <section aria-label="画布上的暂停自动化">
            <p>
              已保存暂停自动化 {document.automation.name}
              。不会自动执行，也没有因此派发。
            </p>
            <p>{storedPausedRun(boundSchedule)}</p>
            <button
              type="button"
              disabled={busy}
              onClick={() => void runBoardAutomation()}
            >
              在画布手动跑一次
            </button>
            {boardRunLine ? <p>{boardRunLine}</p> : null}
          </section>
        ) : null}
        {document && active ? (
          <form
            aria-label="在画布写留言"
            onSubmit={(event) => {
              event.preventDefault();
              const field = event.currentTarget.querySelector(
                'textarea[name="board-note"]',
              );
              const body = (
                field instanceof HTMLTextAreaElement ? field.value : boardNote
              ).trim();
              if (!body) return;
              void saveBoardNote(body);
            }}
          >
            <label>
              补充留言
              <textarea
                name="board-note"
                maxLength={2000}
                value={boardNote}
                onChange={(event) => setBoardNote(event.target.value)}
              />
            </label>
            <button
              type="submit"
              disabled={busy || boardNote.trim().length === 0}
            >
              记到这项任务
            </button>
          </form>
        ) : null}
        {(document?.artifacts.length ?? 0) > 0 ? (
          <section aria-label="画布上的交付文件">
            <h2>已保存的交付文件</h2>
            <ul>
              {document?.artifacts.map((artifact) => (
                <li key={artifact.id}>
                  <strong>{artifact.label}</strong>
                  <p>
                    {artifact.relativePath} · v{artifact.version}
                  </p>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void openBoardArtifact(artifact.id)}
                  >
                    在画布查看{artifact.label}
                  </button>
                </li>
              ))}
            </ul>
            {preview ? (
              <pre aria-label="画布上的文件内容">{preview.content}</pre>
            ) : null}
          </section>
        ) : null}
        <BoardRecord
          nodes={document?.workflow?.nodes ?? []}
          events={document?.events ?? []}
          onFileResult={(body) => void saveBoardNote(body)}
        />
        <section className="bot-canvas" aria-label="可编辑 Bot 画布">
          <div className="bot-canvas-toolbar">
            <label>
              小队名称
              <input
                name="squad-name"
                value={squadName}
                maxLength={80}
                onChange={(event) => setSquadName(event.target.value)}
              />
            </label>
            <button
              type="button"
              className="ghost-button"
              disabled={botNodes.length < 2 || squadName.trim().length === 0}
              onClick={() => setSquadMembers(botNodes.map((node) => node.id))}
            >
              收成小队
            </button>
            {squadMembers ? (
              <span>
                本机小队 {squadName.trim()}：{squadMembers.length}{" "}
                个节点，一次只执行一个
              </span>
            ) : null}
            <span>
              {document?.workflow?.nodes?.length
                ? "已保存的工作流一次只执行一个"
                : "拖拽式工作流 · 当前运行器固定执行 Worker → Reviewer"}
            </span>
            <small>
              {botNodes.length} 个 Bot · {botEdges.length} 条连线
            </small>
          </div>
          <div className="bot-canvas-nodes" ref={canvasRef}>
            {botNodes.map((node) => {
              const isCore = node.id === "worker" || node.id === "reviewer";
              const summary = stateSummary(node.id);
              const placed =
                typeof node.x === "number" && typeof node.y === "number";
              return (
                <button
                  key={node.id}
                  className={`bot-node bot-node-canvas ${placed ? "bot-node-placed" : ""} ${node.id === "worker" ? "bot-node-source" : node.id === "reviewer" ? "bot-node-review" : "bot-node-custom"} ${selectedBot === node.id ? "bot-node-selected" : ""}`}
                  style={placed ? { left: node.x, top: node.y } : undefined}
                  onClick={() => setSelectedBot(node.id)}
                  aria-pressed={selectedBot === node.id}
                  onPointerDown={(event) => {
                    if (event.button !== 0) return;
                    if (!canvasRef.current) return;
                    const startX = event.clientX;
                    const startY = event.clientY;
                    const originX = node.x ?? event.currentTarget.offsetLeft;
                    const originY = node.y ?? event.currentTarget.offsetTop;
                    const target = event.currentTarget;
                    const move = (next: PointerEvent) => {
                      const dx = next.clientX - startX;
                      const dy = next.clientY - startY;
                      if (Math.abs(dx) + Math.abs(dy) < 4) return;
                      const x = Math.max(
                        0,
                        Math.min(2000, Math.round(originX + dx)),
                      );
                      const y = Math.max(
                        0,
                        Math.min(2000, Math.round(originY + dy)),
                      );
                      setBotNodes((nodes) =>
                        nodes.map((item) =>
                          item.id === node.id ? { ...item, x, y } : item,
                        ),
                      );
                    };
                    const stop = () => {
                      target.removeEventListener("pointermove", move);
                      target.removeEventListener("pointerup", stop);
                      target.removeEventListener("pointercancel", stop);
                    };
                    target.addEventListener("pointermove", move);
                    target.addEventListener("pointerup", stop);
                    target.addEventListener("pointercancel", stop);
                  }}
                >
                  <span className="bot-avatar">{node.role.slice(0, 1)}</span>
                  <div>
                    <small>
                      {node.role}
                      {isCore ? " · 真实接力" : " · 可编辑"}
                    </small>
                    <strong>{node.name}</strong>
                    <span>
                      {summary ||
                        (isCore
                          ? stateLabel(node.id, "等待运行")
                          : "未绑定运行器")}
                    </span>
                  </div>
                </button>
              );
            })}
          </div>
          {selectedBot ? (
            <div className="bot-node-editor" aria-label="Bot 节点属性">
              <label>
                名称
                <input
                  value={botDraft.name}
                  onChange={(event) =>
                    updateBotDraft("name", event.target.value)
                  }
                />
              </label>
              <label>
                角色
                <input
                  value={botDraft.role}
                  onChange={(event) =>
                    updateBotDraft("role", event.target.value)
                  }
                />
              </label>
              <label>
                CLI
                <select
                  value={botDraft.cli}
                  onChange={(event) =>
                    updateBotDraft("cli", event.target.value)
                  }
                >
                  <option value="claude">Claude</option>
                  <option value="cursor">Cursor</option>
                </select>
              </label>
            </div>
          ) : null}
          <div className="bot-canvas-edges" aria-label="Bot 连线">
            {botEdges.map((edge) => (
              <span key={`${edge.from}-${edge.to}`} className="bot-canvas-edge">
                {botNodes.find((node) => node.id === edge.from)?.name ||
                  edge.from}{" "}
                <b>→</b>{" "}
                {botNodes.find((node) => node.id === edge.to)?.name || edge.to}
              </span>
            ))}
          </div>
        </section>
        {active ? (
          <div className="bot-flow" aria-label="Bot 执行链路">
            <button
              className="bot-node bot-node-source"
              onClick={onOpenBoardCard}
            >
              <span className="bot-avatar">主</span>
              <div>
                <small>
                  Bot 01 · Worker ·{" "}
                  {document?.sessionLink?.toolName || "本机 CLI"}
                </small>
                <strong>执行 Bot</strong>
                <span>
                  {stateLabel(
                    "worker",
                    isReservation(active.phase) ? "等待开始" : "执行任务",
                  )}
                </span>
                {stateSummary("worker") ? (
                  <span className="bot-node-summary">
                    {stateSummary("worker")}
                  </span>
                ) : null}
              </div>
            </button>
            <span className="bot-edge" aria-hidden="true">
              →
            </span>
            <button
              className="bot-node bot-node-review"
              onClick={onOpenBoardCard}
            >
              <span className="bot-avatar">审</span>
              <div>
                <small>Bot 02 · Reviewer · 新进程</small>
                <strong>审查 Bot</strong>
                <span>{stateLabel("reviewer", reviewerFallback)}</span>
                {stateSummary("reviewer") ? (
                  <span className="bot-node-summary">
                    {stateSummary("reviewer")}
                  </span>
                ) : null}
              </div>
            </button>
            <span className="bot-edge" aria-hidden="true">
              →
            </span>
            <button
              className="bot-node bot-node-result"
              onClick={onOpenBoardCard}
            >
              <span className="bot-avatar">✓</span>
              <div>
                <small>任务结果</small>
                <strong>{phaseLabels[active.phase] || active.phase}</strong>
                <span>
                  {active.recoveryRequired
                    ? "需要人工核实"
                    : document
                      ? "结果写入任务记录"
                      : "等待计划"}
                </span>
                {stateSummary("reviewer") || stateSummary("worker") ? (
                  <span className="bot-node-summary">
                    {stateSummary("reviewer") || stateSummary("worker")}
                  </span>
                ) : null}
              </div>
            </button>
          </div>
        ) : null}
        {actionError && (
          <section className="feedback feedback-error" role="alert">
            <strong>这次操作未能确认成功</strong>
            <p>{actionError}</p>
          </section>
        )}
        {notice && !readError && (
          <p className="feedback feedback-success" role="status">
            {notice}
          </p>
        )}
      </section>
    );
  }
  return (
    <section
      className="workbench"
      aria-labelledby="workbench-title"
      aria-busy={loading || busy}
    >
      <div className="workbench-header">
        <div className="workbench-header-copy">
          <div className="workbench-header-title-row">
            <h1 id="workbench-title">任务</h1>
            <span className="occupancy">
              <span className={`status-dot ${active ? "occupied" : ""}`} />
              {readError || !view
                ? "状态待确认"
                : active
                  ? "1 项当前任务"
                  : "可以安排新任务"}
            </span>
          </div>
          <p className="tool-detail">计划、执行和交付都在这里。</p>
        </div>
        <div className="workbench-toolbar">
          <button
            className="ghost-button"
            disabled={busy || loading}
            onClick={() => {
              setActionError(null);
              setNotice(null);
              void load();
              onRefreshProjects();
            }}
          >
            {loading ? "更新中…" : "刷新状态"}
          </button>
        </div>
      </div>
      <p className="sync-status" role="status">
        {loading
          ? "正在读取任务…"
          : updated
            ? `最近核对 ${updated} · 返回窗口时自动核对`
            : "等待读取任务"}
      </p>
      {needsSetup ? (
        <section className="setup-card">
          <span className="setup-mark" aria-hidden="true">
            01
          </span>
          <h2>开始管理你的第一个任务</h2>
          <p>
            启用本地任务记录后，可以保存计划、关联文件，并在下次打开时继续查看。
          </p>
          <button
            className="primary-button"
            disabled={busy || loading}
            onClick={() =>
              void act(
                "task_ledger_initialize",
                undefined,
                "本地任务记录已启用，可以安排任务。",
              )
            }
          >
            启用任务记录
          </button>
        </section>
      ) : (
        readError && (
          <section
            className={`feedback feedback-error${
              bridgeUnavailable ? " feedback-bridge-unavailable" : ""
            }`}
            data-bridge-unavailable={bridgeUnavailable ? "true" : undefined}
            role="alert"
          >
            <strong>暂时无法确认任务状态</strong>
            <p>已暂停任务操作，请重新读取后继续。</p>
            <details>
              <summary>错误详情</summary>
              <p>{readError}</p>
            </details>
            <button
              className="ghost-button"
              disabled={busy || loading}
              onClick={() => void load()}
            >
              重新读取状态
            </button>
          </section>
        )
      )}
      {actionError && (
        <section className="feedback feedback-error" role="alert">
          <strong>这次操作未能确认成功</strong>
          <p>{actionError}</p>
          <p>
            {readError
              ? "请先重新读取任务状态。"
              : "当前任务状态已重新核对，可以修改输入或再次操作。"}
          </p>
          <button
            className="ghost-button"
            disabled={busy}
            onClick={() => setActionError(null)}
          >
            收起提示
          </button>
        </section>
      )}
      {notice && !readError && (
        <p className="feedback feedback-success" role="status">
          {notice}
        </p>
      )}
      {projectError && (
        <section className="feedback feedback-error" role="alert">
          <strong>项目列表需要重新核对</strong>
          <p>{projectError}</p>
          <button
            className="ghost-button"
            disabled={projectBusy}
            onClick={onRefreshProjects}
          >
            重试读取项目
          </button>
        </section>
      )}
      {view && !readError && (
        <QueueList
          queue={view.queue}
          busy={blocked}
          onCancel={(item) =>
            act(
              "cancel_queued_workbench_task",
              {
                taskId: item.taskId,
                requestId: item.requestId,
                expectedRevision: view.ledger.revision,
              },
              "已取消排队，任务文档和历史记录仍然保留。",
            )
          }
          onPromote={() =>
            act(
              "prepare_and_promote_next_queued_workbench_task",
              {
                expectedRevision: view.ledger.revision,
                input: draft,
              },
              "队首计划已核对并预留，尚未启动 CLI。",
            )
          }
        />
      )}
      {view && active && view.document && (
        <QueueRegistration
          busy={blocked}
          onRegister={(summary) => {
            void act(
              "enqueue_workbench_task",
              {
                taskId: `queued-${Date.now()}`,
                projectId: active.projectId,
                requestId: `request-${Date.now()}`,
                summary,
                sourceSessionId: null,
              },
              "已登记到队列。当前任务仍占用执行位置，没有开始执行。",
            );
          }}
        />
      )}
      {view && (
        <TaskCard
          key={active?.taskId ?? "idle"}
          view={view}
          busy={blocked}
          preview={preview}
          projectName={
            projects.find((project) => project.id === active?.projectId)?.name
          }
          currentSession={currentSession}
          onReference={(relativePath, label) =>
            void act(
              "reference_task_artifact",
              { ...ticket(), relativePath, label },
              "文件版本已保存，可以查看内容。",
            )
          }
          onPreview={(id) => void showPreview(id)}
          onCancel={() =>
            void act(
              "cancel_main_task_reservation",
              ticket(),
              "任务已取消，计划和文件记录已保留。",
            )
          }
          onRecover={(release) =>
            void act(
              "recover_main_task_reservation",
              { ...ticket(), release },
              release
                ? "已结束本次安排，可以登记下一项任务。"
                : "任务已接回，可以继续整理计划和文件。",
            )
          }
          onResumeAfterRecovery={() =>
            void act(
              "resume_main_task_after_recovery",
              ticket(),
              "旧执行尝试已确认退出，任务已接回，可以继续派发。",
            )
          }
          onReleaseCompleted={() =>
            void act(
              "release_completed_task",
              ticket(),
              "任务已完成并释放，可以安排下一项任务。",
            )
          }
          onRefresh={() => {
            setActionError(null);
            setNotice(null);
            void load();
          }}
          onAssociateSession={() =>
            void act(
              "associate_task_session",
              { ...ticket(), sessionId: currentSession?.id },
              "当前 CLI 会话已关联到任务记录。",
            )
          }
          onReassociateSession={() =>
            void act(
              "reassociate_task_session_after_recovery",
              {
                ...ticket(),
                previousSessionId: view.document?.sessionLink?.id,
                sessionId: currentSession?.id,
              },
              "已关联当前会话，原关联记录保留；可明确启动新的执行尝试。",
            )
          }
          onAddNote={(body) =>
            void act(
              "add_task_note",
              { ...ticket(), body },
              "留言已保存在这项任务上。",
            )
          }
          onReply={(noteId, body) =>
            void act(
              "add_task_note_reply",
              { ...ticket(), noteId, body },
              "回复已保存在这条留言下。",
            )
          }
          onWatch={(enabled) =>
            void act(
              "set_task_watch",
              { ...ticket(), enabled },
              enabled ? "已开始留意这项任务。" : "已停止留意这项任务。",
            )
          }
          boundSchedule={scheduleId ? boundSchedule : undefined}
          onSaveAutomation={(name) =>
            void act(
              "save_paused_task_automation",
              { ...ticket(), name },
              "已保存暂停的自动化。不会自动执行。",
            )
          }
          onRunAutomation={() => {
            const schedule = scheduleId;
            void (async () => {
              const started = await act(
                "run_bound_task_automation",
                ticket(),
                "已开始运行这一次。定时仍是关闭的。",
              );
              if (!started || !schedule) return;
              const deadline = Date.now() + 45_000;
              while (Date.now() < deadline) {
                try {
                  const { invoke } = await import("@tauri-apps/api/core");
                  const [tasks] = await invoke<
                    [ScheduledTask[], string | null]
                  >("scheduled_tasks_snapshot");
                  const match =
                    tasks.find((task) => task.id === schedule) ?? null;
                  if (match && !match.enabled && match.runs.length > 0) {
                    setBoundSchedule(match);
                    return;
                  }
                } catch {
                  // A missed read is not a recorded run.
                }
                await new Promise((resolve) => setTimeout(resolve, 500));
              }
            })();
          }}
          onRevisePlan={(goal, scope) =>
            void act(
              "revise_recovered_task_plan",
              { ...ticket(), goal, scope },
              "计划已修订。没有派发。",
            )
          }
          onDispatch={() =>
            void act(
              "dispatch_controlled_task",
              { ...ticket(), sessionId: currentSession?.id },
              "受控执行已提交，正在跟踪执行与停止状态。",
            )
          }
          onStop={() =>
            void act(
              "request_stop_controlled_task",
              ticket(),
              "停止请求已记录，系统正在核实受控进程是否已结束。",
            )
          }
        />
      )}
      {active?.recoveryRequired &&
        isReservation(active.phase) &&
        !projects.some((project) => project.id === active.projectId) && (
          <div className="project-reconnect">
            <p>接回任务前，请重新添加对应的已有项目。</p>
            <button
              className="ghost-button"
              disabled={busy || projectBusy}
              onClick={onAddProject}
            >
              添加对应项目
            </button>
          </div>
        )}
      {canPlan && (
        <PlanForm
          projects={projects}
          busy={blocked}
          projectBusy={projectBusy}
          activeProject={active?.projectId}
          draft={draft}
          onDraftChange={onDraftChange}
          onAddProject={onAddProject}
          onSubmit={(input) => {
            if (mutation.current || reading.current) return;
            onDraftChange({ ...input });
            void act(
              active ? "attach_task_plan" : "create_workbench_task",
              { ...ticket(), input },
              "任务计划已保存。自动执行尚未开放，可先添加交付文件。",
            ).then((saved) => {
              if (saved && mounted.current) onDraftChange(emptyPlan());
            });
          }}
        />
      )}
    </section>
  );
}
