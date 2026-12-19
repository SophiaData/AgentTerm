import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import type { Project } from "./projects/types";
import { displayPath } from "./projects/displayPath";
import BoardPanel from "./board/BoardPanel";
import type { WorktreeReviewRequest } from "./worktree/types";
import type { SessionInfo } from "./terminal/types";
import {
  acceptSnapshot,
  actionsBlocked,
  attemptLabels,
  emptyPlan,
  hasTeamEvents,
  isTeamEvent,
  latestAttempts,
  latestTeamAttempt,
  isReservation,
  phaseLabels,
  phaseMessages,
  planProblem,
  queueStateLabel,
  replyProblem,
  requestOrder,
  recoveryObservationLabels,
  selectedProject,
  STATUS_POLL_INTERVAL_MS,
  STATUS_POLL_LIMIT_MS,
  TEAM_MAX_REPLY_ROUNDS,
  TEAM_REPLY_MAX_BYTES,
  teamAssignments,
  teamContinueBlocker,
  teamDispatchBlocker,
  teamExchanges,
  teamManualEndRequired,
  teamOutcomeMessage,
  teamReplyBlocker,
  teamReplyRounds,
  teamRoleLabel,
  type PlanInput,
  type Preview,
  type QueueItem,
  type WorkbenchView,
} from "./workbenchState";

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
  onDispatchTeam,
  onReplyTeam,
  onStop,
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
  onDispatchTeam?: () => void | boolean | Promise<boolean | undefined>;
  onReplyTeam?:
    | ((reply: string) => void | boolean | Promise<boolean | undefined>)
    | undefined;
  onStop: () => void;
}) {
  const [confirmation, setConfirmation] = useState<
    "cancel" | "release" | "complete" | null
  >(null);
  const confirmationRef = useRef<HTMLElement>(null);
  const identity = view.ledger.active
    ? `${view.ledger.active.taskId}:${view.ledger.generation}`
    : "idle";
  const identityRef = useRef(identity);
  identityRef.current = identity;
  const [replyDraft, setReplyDraft] = useState({ identity, text: "" });
  const [replyError, setReplyError] = useState<{
    identity: string;
    message: string;
  } | null>(null);
  const [replyBusy, setReplyBusy] = useState(false);
  const replyInFlight = useRef(false);
  const replySubmission = useRef(0);
  useEffect(() => {
    if (confirmation) confirmationRef.current?.focus();
  }, [confirmation]);
  useEffect(() => {
    setReplyDraft((current) =>
      current.identity === identity && current.text === ""
        ? current
        : { identity, text: "" },
    );
    setReplyError(null);
    setReplyBusy(false);
    replySubmission.current += 1;
    replyInFlight.current = false;
  }, [identity]);
  const active = view.ledger.active;
  const document = view.document;
  if (!active) return null;
  const editable = !active.recoveryRequired;
  const reserved = isReservation(active.phase);
  const canCancelReservation =
    reserved && (!document || document.events.length === 0);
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
    !view.dispatchActive &&
    !hasTeamEvents(document.events) &&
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
  const allEvents = document?.events ?? [];
  const teamMode = hasTeamEvents(allEvents);
  const teamLatest = latestTeamAttempt(allEvents);
  const assignments = teamAssignments(allEvents);
  const exchanges = teamExchanges(allEvents);
  const replyRounds = teamReplyRounds(allEvents);
  const latestAttempt = attempts[attempts.length - 1] ?? null;
  const latestIsBlockedTeam =
    !!latestAttempt &&
    latestAttempt.team !== undefined &&
    latestAttempt.team !== null &&
    latestAttempt.state === "blocked";
  const replyBlocker = teamMode ? teamReplyBlocker(view, currentSession) : null;
  const canReplyTeam = latestIsBlockedTeam && replyBlocker === null;
  const teamNotice = teamMode
    ? teamOutcomeMessage(teamLatest, !!view.dispatchActive)
    : null;
  const teamLive = !!view.dispatchActive;
  const teamAttention =
    !!teamLatest &&
    !(
      (teamLatest.state === "running" && teamLive) ||
      (teamLatest.state === "reported" &&
        teamLatest.stepId !== "team-reviewer" &&
        teamLive)
    );
  const manualEndRequired =
    teamMode &&
    (active.phase === "recoveredReserved" || teamManualEndRequired(allEvents));
  const canManuallyEndRecoveredTeam =
    teamMode &&
    active.phase === "recoveredReserved" &&
    !active.recoveryRequired &&
    !view.dispatchActive &&
    allEvents.length > 0 &&
    allEvents.every(isTeamEvent);
  const canTeamDispatch = teamDispatchBlocker(view, currentSession) === null;
  const canContinueTeam = teamMode
    ? teamContinueBlocker(view, currentSession) === null
    : false;
  const replyText = replyDraft.identity === identity ? replyDraft.text : "";
  const replyErrorText =
    replyError?.identity === identity ? replyError.message : null;
  const teamSteps = [
    {
      id: "planner",
      title: "规划与拆解",
      assignee: "规划角色",
      acceptance: "仅依据给定材料，给出 1–4 个有序分工及其验收条件。",
    },
    ...assignments.map((assignment, index) => ({
      id: `agent-${index + 1}`,
      title: assignment.title,
      assignee: assignment.assignee,
      acceptance: assignment.acceptance,
    })),
    {
      id: "team-reviewer",
      title: "最终审查",
      assignee: "审查角色",
      acceptance: "核对前序回报是否满足任务目标和验收条件。",
    },
  ];
  async function submitTeamReply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || replyInFlight.current || !canReplyTeam) return;
    const text = identityRef.current === identity ? replyDraft.text : "";
    const problem = replyProblem(text);
    if (problem) {
      setReplyError({ identity, message: problem });
      return;
    }
    setReplyError(null);
    const submission = ++replySubmission.current;
    replyInFlight.current = true;
    setReplyBusy(true);
    try {
      const result = onReplyTeam?.(text);
      const accepted = result === undefined ? true : await result;
      if (
        accepted &&
        identityRef.current === identity &&
        replySubmission.current === submission
      ) {
        setReplyDraft({ identity, text: "" });
      }
    } finally {
      if (replySubmission.current === submission) {
        replyInFlight.current = false;
        if (identityRef.current === identity) setReplyBusy(false);
      }
    }
  }
  return (
    <article className="task-card">
      <div className="task-heading">
        <div>
          <p className="eyebrow">当前任务</p>
          <h2>{document?.plan.goal ?? "待补全的任务计划"}</h2>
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
          {canAssociateSession ? (
            <button
              type="button"
              className="ghost-button"
              disabled={busy}
              onClick={onAssociateSession}
            >
              关联当前会话
            </button>
          ) : null}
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
      {active.recoveryRequired ? (
        <section
          className="task-notice notice-attention"
          aria-label="核实任务状态"
        >
          <h3>先确认这项任务的状态</h3>
          <p>
            任务来自另一个窗口或上次运行。核实前会保留当前任务，避免重复执行。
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
                这是一次受管执行的待核实状态。系统会读取已记录的进程身份；只在全部旧尝试确认退出后，才允许接回任务。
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
          <h3>
            {teamMode && active.phase === "waitingInput"
              ? teamLatest?.state === "blocked"
                ? "团队步骤等待你的补充"
                : teamLatest?.state === "failed"
                  ? "团队步骤未通过，等待人工核对"
                  : teamLatest?.state === "unknown"
                    ? "团队步骤结果待核实"
                    : teamLatest?.state === "reported" &&
                        teamLatest.stepId === "team-reviewer"
                      ? "最终审查已回报，等待人工核对"
                      : (phaseLabels[active.phase] ?? "任务状态待核实")
              : (phaseLabels[active.phase] ?? "任务状态待核实")}
          </h3>
          <p>
            {teamMode && active.phase === "waitingInput"
              ? "团队流程已停止自动推进，请核对下方回报与问答历史，再决定回复或人工结束；系统不会自动重放，也不会把失败或未核实当成成功。"
              : (phaseMessages[active.phase] ??
                "当前状态无法识别，系统保留任务占用，请重新读取后再决定下一步。")}
          </p>
          {active.phase === "waitingInput" ? (
            <div className="action-row">
              <button
                type="button"
                className="primary-button"
                disabled={busy}
                onClick={() => setConfirmation("complete")}
              >
                {manualEndRequired
                  ? "人工结束并释放任务"
                  : "确认完成并释放任务"}
              </button>
              <span>
                {manualEndRequired
                  ? "系统会再次核验执行进程；人工结束只释放占用，不代表本步骤或任务通过。进程全部退出后才能开始下一项任务。"
                  : "系统会再次核验执行进程；进程全部退出后才能开始下一项任务。"}
              </span>
            </div>
          ) : null}
        </section>
      ) : teamMode ? (
        <section className="task-notice notice-attention" aria-label="下一步">
          <h3>
            {teamLatest?.state === "blocked"
              ? "团队步骤等待你的补充"
              : "团队协作任务已接回"}
          </h3>
          <p>
            这条任务已有自动协作记录，旧受控入口不会再次派发，也不会自动重放已停止、失败或待核实的步骤。请核对下方协作进度
            {latestIsBlockedTeam
              ? "，并按条件回复所问步骤"
              : canContinueTeam
                ? "；确认后才会从下一步骤继续"
                : ""}
            。
          </p>
          {canContinueTeam ? (
            <div className="action-row">
              <button
                type="button"
                className="refresh-button"
                disabled={busy}
                onClick={() => void onDispatchTeam?.()}
              >
                {busy ? "正在提交…" : "继续自动协作"}
              </button>
              <span>
                从下一步骤继续，已回报的步骤不会重跑；继续运行会消耗 Claude
                会话费用，回报不代表审批通过。
              </span>
            </div>
          ) : null}
          {canManuallyEndRecoveredTeam ? (
            <div className="action-row">
              <button
                type="button"
                className="danger-button"
                disabled={busy}
                onClick={() => setConfirmation("complete")}
              >
                人工结束并释放任务
              </button>
              <span>
                系统会重新核验团队尝试是否全部退出；人工结束只释放占用，不代表团队回报通过。
              </span>
            </div>
          ) : null}
        </section>
      ) : (
        <section className="task-notice" aria-label="下一步">
          <h3>
            {document
              ? canDispatch || canTeamDispatch
                ? "计划已保存，可以开始受控执行"
                : "计划已保存，可以整理交付文件"
              : "补全计划后继续"}
          </h3>
          <p>
            {document
              ? "受控执行会按执行 Agent → 验收 Agent 顺序运行，只使用受限的本地只读 relay；当前终端不会被接管。"
              : "你可以在这里查看计划、添加已有文件并核对版本。"}
          </p>
          {canDispatch || canTeamDispatch ? (
            <div className="action-row">
              {canDispatch ? (
                <button
                  type="button"
                  className="primary-button"
                  disabled={busy}
                  onClick={onDispatch}
                >
                  {busy ? "正在执行受控接力…" : "开始受控执行"}
                </button>
              ) : null}
              {canTeamDispatch ? (
                <button
                  type="button"
                  className="refresh-button"
                  disabled={busy}
                  onClick={() => void onDispatchTeam?.()}
                >
                  {busy ? "正在提交…" : "自动拆解并派发"}
                </button>
              ) : null}
              <span>执行结果会回写任务记录，仍需人工核对验收意见。</span>
            </div>
          ) : document && sessionLink && isReservation(active.phase) ? (
            <p className="tool-detail">
              选择已关联且仍运行中的 Claude Code 会话后，才会显示受控执行入口。
            </p>
          ) : null}
          {canTeamDispatch ? (
            <>
              <p className="tool-detail">
                自动拆解会先规划 1–4
                个有序分工，再逐步执行并做最终审查；仅依据给定材料，会消耗
                Claude 会话费用，回报不代表审批通过。
              </p>
              <p className="tool-detail">
                每个角色使用全新会话；任一角色等待补充时流程会暂停，回答后只重试所问步骤。
              </p>
            </>
          ) : null}
        </section>
      )}
      {document ? (
        <>
          <section className="task-section" aria-labelledby="scope-title">
            <h3 id="scope-title">工作范围</h3>
            <p className="task-summary">{document.plan.scope}</p>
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
          {teamMode ? (
            <section className="task-section" aria-labelledby="team-title">
              <div className="section-heading">
                <h3 id="team-title">自动协作进度</h3>
                <span className="section-caption">
                  规划 → 有序分工 → 最终审查
                </span>
              </div>
              <p className="tool-detail">
                每个角色使用全新会话。仅依据给定材料，继续运行会消耗 Claude
                会话费用；回报不代表审批通过或任务完成。
              </p>
              <p className="tool-detail">
                这条任务已有自动协作记录，旧受控入口不会再次派发，也不会自动重放已停止、失败或待核实的步骤。
              </p>
              {teamNotice ? (
                <div
                  className={`task-notice${teamAttention ? " notice-attention" : ""}`}
                  role="status"
                  aria-live="polite"
                >
                  <p>{teamNotice}</p>
                </div>
              ) : null}
              {latestIsBlockedTeam ? (
                canReplyTeam ? (
                  <form
                    className="task-form"
                    aria-label="回复所问步骤"
                    onSubmit={(event) => void submitTeamReply(event)}
                    style={{ marginTop: 16 }}
                  >
                    <div>
                      <h3>回复当前步骤</h3>
                      <p className="tool-detail">
                        回答 {teamRoleLabel(latestAttempt?.stepId ?? "")}{" "}
                        的问题。只会重试当前所问步骤，并带入前序回报和历次问答。
                      </p>
                    </div>
                    <label>
                      你的回复
                      <textarea
                        name="team-reply"
                        value={replyText}
                        onChange={(event) => {
                          setReplyDraft({ identity, text: event.target.value });
                          if (replyError) setReplyError(null);
                        }}
                        rows={3}
                        disabled={busy || replyBusy}
                        placeholder="只填写当前步骤需要的补充信息"
                        aria-describedby="team-reply-hint"
                      />
                    </label>
                    <small id="team-reply-hint">
                      仅依据给定材料回答；继续运行会消耗 Claude
                      会话费用；回报不代表审批通过或任务完成。回答后只重试当前所问步骤。最多
                      {TEAM_REPLY_MAX_BYTES} 字节（UTF-8）。
                    </small>
                    {replyErrorText ? (
                      <p className="form-error" role="alert">
                        {replyErrorText}
                      </p>
                    ) : null}
                    <div className="form-submit">
                      <button
                        type="submit"
                        className="primary-button"
                        disabled={busy || replyBusy || !replyText.trim()}
                      >
                        {busy || replyBusy
                          ? "正在提交回复…"
                          : "提交回复并重试当前步骤"}
                      </button>
                      <span>
                        全任务所有步骤共享最多 {TEAM_MAX_REPLY_ROUNDS}{" "}
                        次回复，已使用 {replyRounds} 次。
                      </span>
                    </div>
                  </form>
                ) : (
                  <div className="task-notice notice-attention" role="note">
                    <p>{replyBlocker}</p>
                  </div>
                )
              ) : null}
              <ol className="task-steps">
                {teamSteps.map((step, index) => {
                  const stepAttempts = attempts.filter(
                    (event) => event.stepId === step.id,
                  );
                  return (
                    <li key={step.id}>
                      <span className="step-number" aria-hidden="true">
                        {String(index + 1).padStart(2, "0")}
                      </span>
                      <div className="step-body">
                        <strong>{step.title}</strong>
                        <p className="task-assignee">{step.assignee}</p>
                        <p className="task-summary">
                          验收条件：{step.acceptance}
                        </p>
                        {stepAttempts.length === 0 ? (
                          <p className="tool-detail">尚未开始</p>
                        ) : (
                          stepAttempts.map((attempt) => (
                            <div
                              className="task-attempt"
                              key={attempt.attemptId}
                            >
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
              {assignments.length === 0 ? (
                <p className="tool-detail">
                  规划回报后会显示 1–4 个有序分工及验收条件。
                </p>
              ) : null}
              <p className="tool-detail">
                结果已提交不代表主任务完成；最终审查回报仍需人工核对，任务不会自动释放。
              </p>
              <section className="task-section" aria-labelledby="team-qa-title">
                <div className="section-heading">
                  <h3 id="team-qa-title">问答历史</h3>
                  <span className="section-caption">
                    {exchanges.length > 0
                      ? `${exchanges.length} 轮问答`
                      : "暂无补充"}
                  </span>
                </div>
                {exchanges.length === 0 ? (
                  <p className="tool-detail">尚未出现需要你补充的问题。</p>
                ) : (
                  exchanges.map((exchange) => (
                    <div className="task-attempt" key={exchange.id}>
                      <span className="badge">
                        第 {exchange.round} 轮 ·{" "}
                        {teamRoleLabel(exchange.stepId)}
                      </span>
                      {exchange.question !== undefined ? (
                        <>
                          <p className="task-assignee">步骤提问</p>
                          <p className="task-summary">{exchange.question}</p>
                        </>
                      ) : null}
                      {exchange.answer !== undefined ? (
                        <>
                          <p className="task-assignee">你的回复</p>
                          <p className="task-summary">{exchange.answer}</p>
                        </>
                      ) : (
                        <p className="tool-detail">尚未回复</p>
                      )}
                    </div>
                  ))
                )}
              </section>
            </section>
          ) : (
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
                            <div
                              className="task-attempt"
                              key={attempt.attemptId}
                            >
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
              <p className="tool-detail">
                结果已提交不代表主任务完成，仍需核对验收结果。
              </p>
            </section>
          )}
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
      {editable && canCancelReservation && (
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
                : manualEndRequired
                  ? "人工结束并释放这项任务？"
                  : "确认任务已完成并释放占用？"}
          </h3>
          <p>
            {confirmation === "complete"
              ? manualEndRequired
                ? "请先核对步骤回报与进程状态。人工结束只释放任务占用，不代表步骤通过或任务验收成功；释放后计划和文件记录保留，可以安排下一项任务。"
                : "请先人工核对交付结果和进程状态。释放后计划和文件记录保留，可以安排下一项任务。"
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
                  : manualEndRequired
                    ? "确认人工结束并释放"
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
  initialBoardTaskId,
  boardExpanded = false,
  onBoardTaskSelected,
  onOpenWorktreeReview,
}: {
  projects: Project[];
  projectBusy: boolean;
  projectError: string | null;
  draft: PlanInput;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onRefreshProjects: () => void;
  currentSession: SessionInfo | null;
  initialBoardTaskId?: string | null;
  boardExpanded?: boolean;
  onBoardTaskSelected?: (taskId: string | null) => void;
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
}) {
  const [view, setView] = useState<WorkbenchView | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [updated, setUpdated] = useState<string | null>(null);
  const [pollExpired, setPollExpired] = useState(false);
  const order = useRef(requestOrder());
  const mutation = useRef(false);
  const reading = useRef(false);
  const mounted = useRef(true);
  const statusPoll = useRef<ReturnType<typeof setInterval> | null>(null);
  const statusPollInFlight = useRef(false);
  const load = useCallback(async (): Promise<boolean> => {
    const request = order.current.next();
    reading.current = true;
    setLoading(true);
    setPreview(null);
    try {
      const next = await invoke<WorkbenchView>("workbench_snapshot");
      if (!mounted.current || !order.current.current(request)) return false;
      setView((previous) => acceptSnapshot(previous, next));
      setReadError(null);
      if (next.dispatchActive) setPollExpired(false);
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
  }, []);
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
      const next = await invoke<WorkbenchView>("workbench_snapshot");
      if (mounted.current && order.current.current(request)) {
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
    view?.dispatchActive && view.ledger.active
      ? `${view.ledger.active.taskId}:${view.ledger.generation}`
      : undefined;
  useEffect(() => {
    setPollExpired(false);
  }, [pollingTask]);
  useEffect(() => {
    if (!pollingTask || pollExpired) return;
    const startedAt = Date.now();
    statusPoll.current = setInterval(() => {
      if (Date.now() - startedAt >= STATUS_POLL_LIMIT_MS) {
        stopStatusPolling();
        if (mounted.current) setPollExpired(true);
        return;
      }
      void pollStatus();
    }, STATUS_POLL_INTERVAL_MS);
    return stopStatusPolling;
  }, [pollingTask, pollExpired, pollStatus, stopStatusPolling]);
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
      await invoke(command, args);
      if (!mounted.current) return;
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
  const active = view?.ledger.active;
  const canPlan =
    !!view &&
    (!active ||
      (!view.document &&
        isReservation(active.phase) &&
        !active.recoveryRequired));
  const blocked = actionsBlocked(busy, loading, readError);
  const needsSetup = readError?.includes("尚未初始化");
  return (
    <section
      className="workbench"
      aria-labelledby="workbench-title"
      aria-busy={loading || busy}
    >
      <div className="workbench-header">
        <div>
          <h1 id="workbench-title">任务工作台</h1>
          <p className="tool-detail">整理计划，跟进执行，核对每一次交付。</p>
        </div>
        <div className="workbench-toolbar">
          <span className="occupancy">
            <span className={`status-dot ${active ? "occupied" : ""}`} />
            {readError || !view
              ? "状态待确认"
              : active
                ? "1 项当前任务"
                : "可以安排新任务"}
          </span>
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
      <BoardPanel
        projects={projects}
        draft={draft}
        initialSelectedTaskId={initialBoardTaskId}
        defaultExpanded={boardExpanded}
        onSelectedTaskChange={onBoardTaskSelected}
        onOpenWorktreeReview={onOpenWorktreeReview}
      />
      {pollExpired && (
        <p className="feedback feedback-error" role="status">
          自动轮询已达到 1900 秒上限并停止，请手动点击“刷新状态”重新核对。
        </p>
      )}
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
            className="feedback feedback-error"
            role="alert"
            data-bridge-unavailable={
              readError && isTauriBridgeUnavailable(readError)
                ? "true"
                : undefined
            }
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
      {view && !readError ? (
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
      ) : null}
      {view && (
        <TaskCard
          key={active ? `${active.taskId}:${view.ledger.generation}` : "idle"}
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
              hasTeamEvents(view.document?.events ?? [])
                ? "旧执行尝试已确认退出，任务已安全接回；不会自动重放，请按条件回复所问步骤、明确继续后续步骤或人工核对。"
                : "旧执行尝试已确认退出，任务已接回，可以继续派发。",
            )
          }
          onReleaseCompleted={() =>
            void act(
              "release_completed_task",
              ticket(),
              teamManualEndRequired(view.document?.events ?? []) ||
                view.ledger.active?.phase === "recoveredReserved"
                ? "已人工结束并释放任务，可以安排下一项任务。"
                : "任务已完成并释放，可以安排下一项任务。",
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
          onDispatch={() =>
            void act(
              "dispatch_controlled_task",
              { ...ticket(), sessionId: currentSession?.id },
              "受控执行已提交，正在跟踪执行与停止状态。",
            )
          }
          onDispatchTeam={() =>
            act(
              "dispatch_team_task",
              { ...ticket(), sessionId: currentSession?.id, reply: null },
              "自动拆解请求已提交，仅表示已受理；正在回读团队进度。",
            )
          }
          onReplyTeam={(reply) =>
            act(
              "dispatch_team_task",
              { ...ticket(), sessionId: currentSession?.id, reply },
              "回复已提交，仅表示已受理；系统只重试当前所问步骤。",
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
