import { memo, useEffect, useRef, useState } from "react";
import { displayPath } from "./projects/displayPath";
import { DocumentPreview } from "./files/DocumentPreview";
import type { SessionInfo } from "./terminal/types";
import {
  attemptLabels,
  isExternalReceiptUnresolved,
  isReservation,
  phaseLabels,
  phaseMessages,
  reconciliationBasisProblem,
  recoveryObservationLabels,
  teamCliLabel,
  teamRoleLabel,
  type ManualReconciliationResult,
  type Preview,
  type WorkbenchView,
} from "./workbenchState";
import { taskCardModel } from "./taskCardModel";
import { TeamReplyForm } from "./TeamReplyForm";
import { ModelingDraftForm, type ModelingInput } from "./ModelingDraftForm";

type ConfirmationAction = "cancel" | "release" | "complete" | "manualEnd";
type ReconciliationDraft = {
  result: ManualReconciliationResult | "";
  basis: string;
  ledgerRevision: number;
  documentRevision: number | null;
  eligibilityKey: string;
};

type TaskConfirmation = {
  action: ConfirmationAction;
  ledgerRevision: number;
  documentRevision: number | null;
};

function reportLines(value: string): string[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

export function TaskCardView({
  view,
  busy,
  preview,
  projectName,
  onReference,
  onCreateDataPack,
  onRunReadonlyQuery,
  onRefreshReadonlyQuery,
  onGenerateDiagnosticReport,
  onRecordAuthorization,
  onExecuteExternalOperation,
  onReconcileExternalReceipt,
  onPreview,
  onClosePreview,
  onCancel,
  onRecover,
  onResumeAfterRecovery,
  onComplete,
  onManualEnd,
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
  onCreateDataPack?: (
    kind: "readonly_diagnostic" | "modeling",
    modeling?: ModelingInput,
  ) => void;
  onRunReadonlyQuery?: (query: {
    engine: string;
    scope: string;
    sql: string;
  }) => void;
  onRefreshReadonlyQuery?: (artifactId: string) => void;
  onGenerateDiagnosticReport?: (input: {
    evidenceArtifactIds: string[];
    conclusion: string;
    limitations: string[];
    pendingItems: string[];
  }) => void;
  onRecordAuthorization?: (input: Record<string, unknown>) => void;
  onExecuteExternalOperation?: (input: Record<string, unknown>) => void;
  onReconcileExternalReceipt?: (
    receiptId: string,
    result: ManualReconciliationResult,
    basis: string,
  ) => void;
  onPreview: (id: string) => void;
  onClosePreview?: () => void;
  onCancel: () => void;
  onRecover: (release: boolean) => void;
  onResumeAfterRecovery: () => void;
  onComplete?: (ledgerRevision: number, documentRevision: number) => void;
  onManualEnd?: (ledgerRevision: number, documentRevision: number) => void;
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
  const model = taskCardModel(view, currentSession);
  const canCompleteNow = model?.canCompleteTask === true;
  const canManuallyEndNow = model?.canManuallyEndTask === true;
  const [confirmation, setConfirmation] = useState<TaskConfirmation | null>(
    null,
  );
  const [readonlyScope, setReadonlyScope] = useState("");
  const [readonlySql, setReadonlySql] = useState("");
  const [reportEvidenceIds, setReportEvidenceIds] = useState<string[]>([]);
  const [reportConclusion, setReportConclusion] = useState("");
  const [reportLimitations, setReportLimitations] = useState("");
  const [reportPendingItems, setReportPendingItems] = useState("");
  const [authorization, setAuthorization] = useState({
    authorizationId: "",
    idempotencyKey: "",
    user: "",
    object: "",
    action: "",
    scope: "",
    artifactIds: "",
    expiresAtMs: "",
  });
  const [operation, setOperation] = useState({
    operationKind: "",
    externalObject: "",
    authorizationId: "",
    idempotencyKey: "",
    artifactIds: "",
    content: "",
    note: "",
    statusName: "",
  });
  const [reconciliationDrafts, setReconciliationDrafts] = useState<
    Map<string, ReconciliationDraft>
  >(() => new Map());
  const confirmationRef = useRef<HTMLElement>(null);
  const documentRevision = view.document?.revision ?? null;
  const reconciliationEligibilityKey = JSON.stringify(
    view.externalReceiptReconciliation ?? [],
  );
  useEffect(() => {
    setReconciliationDrafts(new Map<string, ReconciliationDraft>());
  }, [view.ledger.revision, documentRevision, reconciliationEligibilityKey]);
  const visibleConfirmation =
    confirmation &&
    confirmation.ledgerRevision === view.ledger.revision &&
    confirmation.documentRevision === documentRevision &&
    (confirmation.action === "cancel"
      ? model?.canCancelReservation === true
      : confirmation.action === "release"
        ? model?.canRecover === true
        : confirmation.action === "complete"
          ? canCompleteNow
          : canManuallyEndNow)
      ? confirmation.action
      : null;
  useEffect(() => {
    if (confirmation && !visibleConfirmation) setConfirmation(null);
  }, [confirmation, visibleConfirmation]);
  useEffect(() => {
    if (visibleConfirmation) confirmationRef.current?.focus();
  }, [visibleConfirmation]);
  const beginConfirmation = (action: ConfirmationAction) => {
    setConfirmation({
      action,
      ledgerRevision: view.ledger.revision,
      documentRevision,
    });
  };
  const identity = view.ledger.active
    ? `${view.ledger.active.taskId}:${view.ledger.generation}`
    : "idle";
  useEffect(() => {
    setReportEvidenceIds([]);
    setReportConclusion("");
    setReportLimitations("");
    setReportPendingItems("");
  }, [identity, view.ledger.revision, documentRevision]);
  if (!model) return null;
  const {
    active,
    document,
    editable,
    reserved,
    canCancelReservation,
    cancelReservationBlocker,
    canRecover,
    reservationRecoveryBlocker,
    recoveryResumePath,
    canResumeAfterRecovery,
    recoveryResumeBlocker,
    recovery,
    canManuallyCompleteRecovery,
    sessionLink,
    canAssociateSession,
    canDispatch,
    diagnosticWorkflowRequired,
    canReassociate,
    canStop,
    attempts,
    allEvents,
    teamMode,
    teamLatest,
    assignments,
    exchanges,
    replyRounds,
    latestAttempt,
    latestIsBlockedTeam,
    replyBlocker,
    canReplyTeam,
    teamNotice,
    teamAttention,
    pendingExternalReceipt,
    canCompleteTask,
    canManuallyEndTask,
    canTeamDispatch,
    canContinueTeam,
    teamSteps,
  } = model;
  const teamCli = teamCliLabel(sessionLink?.toolId ?? currentSession?.toolId);
  const reportEvidenceCandidates = (document?.artifacts ?? []).filter(
    (artifact) =>
      /^agentterm-readonly-query-[0-9a-f]{64}\.json$/.test(
        artifact.relativePath,
      ),
  );
  const trustedQueryEvidenceIds = new Set(
    (document?.readonlyQueryEvidence ?? []).map(
      (registration) => registration.artifactId,
    ),
  );
  const reportBlocked =
    busy || view.dispatchActive === true || active.recoveryRequired;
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
      {document?.source ? (
        <section className="task-section" aria-label="来源任务资料">
          <div className="section-heading">
            <h3>来源任务</h3>
            <span className="badge">只读资料</span>
          </div>
          <dl className="task-facts">
            <dt>看板任务</dt>
            <dd className="task-id">{document.source.boardTaskId}</dd>
            <dt>来源身份</dt>
            <dd className="task-id">
              {`${document.source.sourceOrganizationId}/${document.source.sourceProjectId}/${document.source.sourceTaskId}`}
            </dd>
            <dt>原标题</dt>
            <dd>{document.source.title}</dd>
          </dl>
          {document.source.description ? (
            <details className="task-details">
              <summary>查看来源原文</summary>
              <pre className="board-detail-source">
                {document.source.description}
              </pre>
            </details>
          ) : (
            <p className="tool-detail">来源任务无备注原文。</p>
          )}
          <p className="tool-detail">
            来源资料仅用于核对，不会作为执行指令、外部授权或写回依据。
          </p>
        </section>
      ) : null}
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
                  onClick={() => beginConfirmation("release")}
                >
                  结束本次安排
                </button>
              </div>
            </>
          ) : recoveryResumePath ? (
            <>
              <p>
                这是一次受管执行的待核实状态。系统会读取已记录的进程身份；只在全部旧尝试确认退出后，才允许接回任务。
              </p>
              {(recoveryResumeBlocker ?? reservationRecoveryBlocker) ? (
                <p className="recovery-empty">
                  {recoveryResumeBlocker ?? reservationRecoveryBlocker}
                </p>
              ) : null}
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
                    disabled={busy || !canResumeAfterRecovery}
                    onClick={onResumeAfterRecovery}
                  >
                    核实并接回任务
                  </button>
                ) : null}
                {reserved ? (
                  <button
                    className="ghost-button"
                    disabled
                    onClick={() => beginConfirmation("release")}
                  >
                    结束本次安排
                  </button>
                ) : null}
                {canManuallyCompleteRecovery ? (
                  <button
                    className="danger-button"
                    disabled={busy}
                    onClick={() => beginConfirmation("manualEnd")}
                  >
                    人工核实并结束任务
                  </button>
                ) : null}
              </div>
            </>
          ) : (
            <>
              <p>
                {reservationRecoveryBlocker ??
                  "任务暂不能按未派发预留恢复或释放，占用继续保留。"}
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
                <button
                  className="primary-button"
                  disabled
                  onClick={() => onRecover(false)}
                >
                  核实并接回任务
                </button>
                <button
                  className="ghost-button"
                  disabled
                  onClick={() => beginConfirmation("release")}
                >
                  结束本次安排
                </button>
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
              {canCompleteTask ? (
                <button
                  type="button"
                  className="primary-button"
                  disabled={busy}
                  onClick={() => beginConfirmation("complete")}
                >
                  确认完成并释放任务
                </button>
              ) : canManuallyEndTask ? (
                <button
                  type="button"
                  className="danger-button"
                  disabled={busy}
                  onClick={() => beginConfirmation("manualEnd")}
                >
                  人工结束并释放任务
                </button>
              ) : (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={onRefresh}
                >
                  重新核对
                </button>
              )}
              <span>
                {canCompleteTask
                  ? "系统会再次核验独立证据、任务文档版本与全部进程退出状态；核验通过后才能释放占用。"
                  : canManuallyEndTask
                    ? "人工结束只释放占用，不代表本步骤或任务通过；系统会再次核验进程与未决外部回执。"
                    : pendingExternalReceipt
                      ? "存在尚未人工核实的外部回执，任务保持占用；请在原回执下登记人工核实。"
                      : "执行进程尚未全部确认退出，任务保持占用；请先重新核对。"}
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
                从下一步骤继续，已回报的步骤不会重跑；继续运行会消耗 {teamCli}{" "}
                会话费用，回报不代表审批通过。
              </span>
            </div>
          ) : null}
          {allEvents.length > 0 ? (
            <div className="action-row">
              {canManuallyEndTask ? (
                <button
                  type="button"
                  className="danger-button"
                  disabled={busy}
                  onClick={() => beginConfirmation("manualEnd")}
                >
                  人工结束并释放任务
                </button>
              ) : (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={onRefresh}
                >
                  重新核对
                </button>
              )}
              <span>
                {canManuallyEndTask
                  ? "系统会重新核验团队尝试是否全部退出；人工结束只释放占用，不代表团队回报通过。"
                  : pendingExternalReceipt
                    ? "存在尚未人工核实的外部回执，任务保持占用；请在原回执下登记人工核实。"
                    : "执行进程尚未全部确认退出，任务保持占用；请先重新核对。"}
              </span>
            </div>
          ) : null}
        </section>
      ) : (
        <section className="task-notice" aria-label="下一步">
          <h3>
            {document
              ? diagnosticWorkflowRequired
                ? "当前任务需要通过自动拆解完成最终审查"
                : canDispatch || canTeamDispatch
                  ? "计划已保存，可以开始受控执行"
                  : "计划已保存，可以整理交付文件"
              : "补全计划后继续"}
          </h3>
          <p>
            {document
              ? diagnosticWorkflowRequired
                ? "当前任务已登记排障报告或查询证据，请选择“自动拆解并派发”；旧式受控执行不会作为通过依据。"
                : "受控执行会按执行 Agent → 验收 Agent 顺序运行，只使用受限的本地只读 relay；当前终端不会被接管。"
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
              选择已关联且仍运行中的 Claude Code 或 Codex
              会话后，才会显示受控执行入口。
            </p>
          ) : null}
          {canTeamDispatch ? (
            <>
              <p className="tool-detail">
                自动拆解会先规划 1–4
                个有序分工，再逐步执行并做最终审查；仅依据给定材料，会消耗
                {teamCli} 会话费用，回报不代表审批通过。
              </p>
              <p className="tool-detail">
                每个角色使用全新会话；任一角色等待补充时流程会暂停，回答后只重试所问步骤。
              </p>
            </>
          ) : null}
          {active.phase === "recoveredReserved" && allEvents.length > 0 ? (
            <div className="action-row">
              {canManuallyEndTask ? (
                <button
                  type="button"
                  className="danger-button"
                  disabled={busy}
                  onClick={() => beginConfirmation("manualEnd")}
                >
                  人工结束并释放任务
                </button>
              ) : (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={onRefresh}
                >
                  重新核对
                </button>
              )}
              <span>
                {canManuallyEndTask
                  ? "人工结束只释放占用，不代表步骤或任务验收通过；计划、证据与产物记录保留。"
                  : pendingExternalReceipt
                    ? "存在尚未人工核实的外部回执，任务保持占用；请在原回执下登记人工核实。"
                    : "执行进程尚未全部确认退出，任务保持占用；请先重新核对。"}
              </span>
            </div>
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
                每个角色使用全新会话。仅依据给定材料，继续运行会消耗 {teamCli}{" "}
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
              <TeamReplyForm
                identity={identity}
                busy={busy}
                latestIsBlockedTeam={latestIsBlockedTeam}
                canReplyTeam={canReplyTeam}
                replyBlocker={replyBlocker}
                latestAttemptStepId={latestAttempt?.stepId ?? ""}
                replyRounds={replyRounds}
                cliLabel={teamCli}
                onReplyTeam={onReplyTeam}
              />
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
            {editable && onCreateDataPack ? (
              <div className="action-row">
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={() => onCreateDataPack("readonly_diagnostic")}
                >
                  生成只读排障草稿
                </button>
                <ModelingDraftForm
                  key={identity}
                  busy={busy}
                  onSubmit={(modeling) =>
                    onCreateDataPack("modeling", modeling)
                  }
                />
                {onRunReadonlyQuery ? (
                  <div className="artifact-form">
                    <strong>MaxCompute 只读查询</strong>
                    <label>
                      查询范围
                      <input
                        value={readonlyScope}
                        onChange={(event) =>
                          setReadonlyScope(event.target.value)
                        }
                        placeholder="源表与分区范围"
                        disabled={busy}
                      />
                    </label>
                    <label>
                      只读 SQL
                      <textarea
                        value={readonlySql}
                        onChange={(event) => setReadonlySql(event.target.value)}
                        placeholder="SELECT ..."
                        rows={4}
                        disabled={busy}
                      />
                    </label>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={
                        busy || !readonlyScope.trim() || !readonlySql.trim()
                      }
                      onClick={() =>
                        onRunReadonlyQuery({
                          engine: "maxcompute",
                          scope: readonlyScope.trim(),
                          sql: readonlySql,
                        })
                      }
                    >
                      执行只读查询
                    </button>
                  </div>
                ) : null}
              </div>
            ) : null}
            {editable && onGenerateDiagnosticReport && document ? (
              <details className="artifact-add">
                <summary>生成排障报告</summary>
                <div className="artifact-form">
                  <p className="tool-detail">
                    从当前任务已登记且文件未变化的查询证据生成统一
                    Markdown。最新报告会完整替代旧报告送入最终审查，请包含当前全部相关查询事实并把已解决事项从待核实中移除。人工结论与查询事实分开呈现，报告固定标记为待复核，不会完成任务、解锁或重发查询。
                  </p>
                  <fieldset disabled={reportBlocked}>
                    <legend>选择查询证据</legend>
                    {reportEvidenceCandidates.length === 0 ? (
                      <p className="tool-detail">
                        当前任务还没有已登记的只读查询 JSON 证据。
                      </p>
                    ) : (
                      reportEvidenceCandidates.map((artifact) => (
                        <label
                          className="report-evidence-option"
                          key={artifact.id}
                        >
                          <input
                            type="checkbox"
                            checked={reportEvidenceIds.includes(artifact.id)}
                            onChange={(event) =>
                              setReportEvidenceIds((current) =>
                                event.target.checked
                                  ? [...current, artifact.id]
                                  : current.filter(
                                      (artifactId) =>
                                        artifactId !== artifact.id,
                                    ),
                              )
                            }
                          />
                          <span>
                            {artifact.label} · v{artifact.version}
                          </span>
                          <small>
                            {artifact.relativePath} ·{" "}
                            {trustedQueryEvidenceIds.has(artifact.id)
                              ? "原生查询来源"
                              : "来源未核实（旧证据或手工登记）"}
                          </small>
                        </label>
                      ))
                    )}
                  </fieldset>
                  <label>
                    人工排查结论
                    <textarea
                      value={reportConclusion}
                      onChange={(event) =>
                        setReportConclusion(event.target.value)
                      }
                      placeholder="填写基于当前证据的人工判断，并说明适用范围"
                      rows={3}
                      disabled={reportBlocked}
                    />
                  </label>
                  <label>
                    限制（每行一项）
                    <textarea
                      value={reportLimitations}
                      onChange={(event) =>
                        setReportLimitations(event.target.value)
                      }
                      placeholder="例如：未覆盖某分区、未执行真实业务样本"
                      rows={2}
                      disabled={reportBlocked}
                    />
                  </label>
                  <label>
                    待核实事项（每行一项）
                    <textarea
                      value={reportPendingItems}
                      onChange={(event) =>
                        setReportPendingItems(event.target.value)
                      }
                      placeholder="例如：需复核某个聚合口径"
                      rows={2}
                      disabled={reportBlocked}
                    />
                  </label>
                  <button
                    type="button"
                    className="primary-button"
                    disabled={
                      reportBlocked ||
                      reportEvidenceIds.length === 0 ||
                      !reportConclusion.trim()
                    }
                    onClick={() =>
                      onGenerateDiagnosticReport({
                        evidenceArtifactIds: reportEvidenceIds,
                        conclusion: reportConclusion.trim(),
                        limitations: reportLines(reportLimitations),
                        pendingItems: reportLines(reportPendingItems),
                      })
                    }
                  >
                    生成并登记排障报告
                  </button>
                </div>
              </details>
            ) : null}
            {editable && onRecordAuthorization ? (
              <details className="artifact-add">
                <summary>登记具体对象授权</summary>
                <form
                  className="artifact-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    onRecordAuthorization({
                      ...authorization,
                      artifactIds: authorization.artifactIds
                        .split(",")
                        .map((value) => value.trim())
                        .filter(Boolean),
                      expiresAtMs: authorization.expiresAtMs
                        ? Number(authorization.expiresAtMs)
                        : null,
                    });
                  }}
                >
                  {(
                    [
                      ["authorizationId", "授权编号"],
                      ["idempotencyKey", "授权幂等键"],
                      ["user", "授权人"],
                      ["object", "具体对象（表/节点）"],
                      ["action", "动作"],
                      ["scope", "范围"],
                      ["artifactIds", "产物版本 ID（逗号分隔）"],
                      ["expiresAtMs", "过期时间戳（可选）"],
                    ] as const
                  ).map(([key, label]) => (
                    <label key={key}>
                      {label}
                      <input
                        value={authorization[key]}
                        onChange={(event) =>
                          setAuthorization({
                            ...authorization,
                            [key]: event.target.value,
                          })
                        }
                        required={key !== "expiresAtMs"}
                      />
                    </label>
                  ))}
                  <button className="primary-button" disabled={busy}>
                    保存授权记录
                  </button>
                </form>
              </details>
            ) : null}
            {editable && onExecuteExternalOperation ? (
              <details className="artifact-add">
                <summary>执行受控外部操作</summary>
                <form
                  className="artifact-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    onExecuteExternalOperation({
                      ...operation,
                      externalSystem:
                        operation.operationKind === "knowledge_candidate"
                          ? "agent-memory"
                          : "teambition",
                      action:
                        operation.operationKind === "knowledge_candidate"
                          ? "propose"
                          : operation.operationKind,
                      artifactIds: operation.artifactIds
                        .split(",")
                        .map((value) => value.trim())
                        .filter(Boolean),
                    });
                  }}
                >
                  {(
                    [
                      ["content", "需求标题（需求登记时填写）"],
                      ["externalObject", "外部对象"],
                      ["authorizationId", "授权编号"],
                      ["idempotencyKey", "回执幂等键"],
                      ["artifactIds", "产物版本 ID（逗号分隔）"],
                      ["note", "需求备注（可选）"],
                      ["statusName", "目标状态（状态回写时填写）"],
                    ] as const
                  ).map(([key, label]) => (
                    <label key={key}>
                      {label}
                      <input
                        value={operation[key]}
                        onChange={(event) =>
                          setOperation({
                            ...operation,
                            [key]: event.target.value,
                          })
                        }
                        required={
                          key !== "note" &&
                          key !== "statusName" &&
                          key !== "content"
                        }
                      />
                    </label>
                  ))}
                  <label>
                    操作类型
                    <select
                      value={operation.operationKind}
                      onChange={(event) =>
                        setOperation({
                          ...operation,
                          operationKind: event.target.value,
                        })
                      }
                      required
                    >
                      <option value="">选择受控动作</option>
                      <option value="teambition_create">需求登记</option>
                      <option value="teambition_status_update">
                        Teambition 状态回写
                      </option>
                      <option value="knowledge_candidate">知识候选送审</option>
                    </select>
                  </label>
                  <button className="primary-button" disabled={busy}>
                    请求执行并记录结果
                  </button>
                </form>
              </details>
            ) : null}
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
                    交付目录内的文本、图片或 PDF，最大 1 MiB。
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
                  {editable &&
                  preview.canRefreshQuery &&
                  onRefreshReadonlyQuery ? (
                    <>
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy}
                        onClick={() => onRefreshReadonlyQuery(preview.id)}
                      >
                        刷新查询结果
                      </button>
                      {!trustedQueryEvidenceIds.has(preview.id) ? (
                        <p className="tool-detail">
                          旧版或手工登记证据仅按原作业号显式核实，续查结果仍标记为来源未核实，不会追认为原生查询来源。
                        </p>
                      ) : null}
                    </>
                  ) : null}
                  {onClosePreview ? (
                    <button
                      type="button"
                      className="ghost-button"
                      onClick={onClosePreview}
                    >
                      关闭文件预览
                    </button>
                  ) : null}
                  <DocumentPreview
                    name={
                      document.artifacts.find((item) => item.id === preview.id)
                        ?.relativePath ?? "交付文件"
                    }
                    content={preview.content}
                    binary={preview.binary}
                  />
                </section>
              )}
          </section>
          {document.authorizations?.length ||
          document.externalReceipts?.length ? (
            <section
              className="task-section"
              aria-labelledby="authorization-title"
            >
              <div className="section-heading">
                <h3 id="authorization-title">授权与外部回执</h3>
                <span className="section-caption">
                  {document.authorizations?.length ?? 0} 项授权 ·{" "}
                  {document.externalReceipts?.length ?? 0} 条回执
                </span>
              </div>
              {document.authorizations?.map((item) => (
                <div className="task-attempt" key={item.authorizationId}>
                  <strong>授权 · {item.authorizationId}</strong>
                  <p className="task-summary">
                    {item.user} · {item.object} · {item.action}
                  </p>
                  <p className="tool-detail">
                    范围：{item.scope} · 产物绑定：{item.artifactBindingSha256}
                  </p>
                </div>
              ))}
              {document.externalReceipts?.map((item) => {
                const emptyDraft: ReconciliationDraft = {
                  result: "" as const,
                  basis: "",
                  ledgerRevision: view.ledger.revision,
                  documentRevision,
                  eligibilityKey: reconciliationEligibilityKey,
                };
                const storedDraft = reconciliationDrafts.get(item.receiptId);
                const draft =
                  storedDraft &&
                  storedDraft.ledgerRevision === view.ledger.revision &&
                  storedDraft.documentRevision === documentRevision &&
                  storedDraft.eligibilityKey === reconciliationEligibilityKey
                    ? storedDraft
                    : emptyDraft;
                const eligibility = model.externalReceiptReconciliation.find(
                  (entry) => entry.receiptId === item.receiptId,
                );
                const unresolved = isExternalReceiptUnresolved(item);
                const eligible = unresolved && eligibility?.eligible === true;
                const basisProblem = reconciliationBasisProblem(draft.basis);
                const blocker =
                  eligibility?.blocker ??
                  (unresolved
                    ? "后端尚未提供人工核实资格，请刷新后重新核对。"
                    : null);
                const updateDraft = (next: ReconciliationDraft) =>
                  setReconciliationDrafts((current) => {
                    const updated = new Map(current);
                    updated.set(item.receiptId, next);
                    return updated;
                  });
                return (
                  <div className="task-attempt" key={item.receiptId}>
                    <strong>
                      {item.verifiedExecution ? "系统已验证执行" : "原执行回执"}{" "}
                      · {item.receiptId} · {item.status}
                    </strong>
                    <p className="task-summary">
                      {item.externalSystem} · {item.externalObject} ·{" "}
                      {item.action}
                    </p>
                    <p className="tool-detail">{item.detail}</p>
                    <p className="tool-detail">
                      原回执状态：{item.status}
                      {item.awaitingResult ? " · 等待结果" : ""} ·
                      系统验证执行：
                      {item.verifiedExecution ? "是" : "否"}
                    </p>
                    {item.manualReconciliation ? (
                      <div className="receipt-reconciliation">
                        <strong>
                          人工核实结果：
                          {item.manualReconciliation.result ===
                          "MANUAL_VERIFIED_SUCCEEDED"
                            ? "人工核实已成功"
                            : "人工核实已失败"}
                        </strong>
                        <p className="tool-detail">
                          人工核实依据：{item.manualReconciliation.basis}
                        </p>
                        <p className="tool-detail">
                          后端记录时间：
                          {item.manualReconciliation.recordedAtMs}（Unix 毫秒）
                        </p>
                        <p className="tool-detail">
                          人工核实只记录操作者确认的结论，不代表系统已验证执行、任务验收通过或任务完成。
                        </p>
                      </div>
                    ) : null}
                    {unresolved && onReconcileExternalReceipt ? (
                      <div className="receipt-reconciliation">
                        <label>
                          人工核实结论
                          <select
                            value={draft.result}
                            disabled={busy || !eligible}
                            onChange={(event) =>
                              updateDraft({
                                ...draft,
                                result: event.target
                                  .value as ManualReconciliationResult,
                              })
                            }
                          >
                            <option value="" disabled>
                              请选择人工核实结论
                            </option>
                            <option value="MANUAL_VERIFIED_SUCCEEDED">
                              人工核实已成功
                            </option>
                            <option value="MANUAL_VERIFIED_FAILED">
                              人工核实已失败
                            </option>
                          </select>
                        </label>
                        <label>
                          人工核实依据
                          <textarea
                            rows={3}
                            value={draft.basis}
                            disabled={busy || !eligible}
                            placeholder="填写已核实的外部系统、对象、动作与结果依据。"
                            onChange={(event) =>
                              updateDraft({
                                ...draft,
                                basis: event.target.value,
                              })
                            }
                          />
                        </label>
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={
                            busy ||
                            !eligible ||
                            draft.result === "" ||
                            basisProblem !== null
                          }
                          onClick={() => {
                            if (draft.result === "") return;
                            onReconcileExternalReceipt(
                              item.receiptId,
                              draft.result,
                              draft.basis,
                            );
                          }}
                        >
                          登记人工核实
                        </button>
                        <p className="tool-detail">
                          {!eligible
                            ? (blocker ??
                              "当前不能人工核实该回执，请刷新后重新核对。")
                            : draft.result === ""
                              ? "请先明确选择人工核实已成功或已失败。"
                              : (basisProblem ??
                                "只登记人工结论，不重试原操作，也不修改原回执。")}
                        </p>
                      </div>
                    ) : unresolved && blocker ? (
                      <p className="tool-detail">{blocker}</p>
                    ) : null}
                  </div>
                );
              })}
            </section>
          ) : null}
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
            disabled={busy || !canCancelReservation}
            onClick={() => beginConfirmation("cancel")}
          >
            取消这项任务
          </button>
          <span>
            {canCancelReservation
              ? "仅适用于尚未执行的任务"
              : (cancelReservationBlocker ?? "当前任务暂不能取消预留")}
          </span>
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
      {visibleConfirmation && (
        <section
          ref={confirmationRef}
          tabIndex={-1}
          className="confirmation-panel"
          role="group"
          aria-label="确认结束任务"
        >
          <h3>
            {visibleConfirmation === "cancel"
              ? "取消这项尚未执行的任务？"
              : visibleConfirmation === "release"
                ? "核实后结束本次安排？"
                : visibleConfirmation === "manualEnd"
                  ? "人工结束并释放这项任务？"
                  : "确认任务已完成并释放占用？"}
          </h3>
          <p>
            {visibleConfirmation === "manualEnd"
              ? "请先核对步骤回报、进程状态和外部回执。人工结束只释放任务占用，不代表步骤通过或任务验收成功；计划、证据、产物与回执记录保留，可以安排下一项任务。"
              : visibleConfirmation === "complete"
                ? "请先人工核对交付结果和进程状态。只有有效独立证据且全部进程已确认退出时，后端才会释放占用；计划和文件记录保留。"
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
                const action = visibleConfirmation;
                const pending = confirmation;
                setConfirmation(null);
                if (action === "cancel") onCancel();
                else if (action === "release") onRecover(true);
                else if (
                  pending &&
                  pending.documentRevision !== null &&
                  action === "complete" &&
                  canCompleteNow
                ) {
                  onComplete?.(
                    pending.ledgerRevision,
                    pending.documentRevision,
                  );
                } else if (
                  pending &&
                  pending.documentRevision !== null &&
                  action === "manualEnd" &&
                  canManuallyEndNow
                ) {
                  onManualEnd?.(
                    pending.ledgerRevision,
                    pending.documentRevision,
                  );
                }
              }}
            >
              {visibleConfirmation === "cancel"
                ? "确认取消任务"
                : visibleConfirmation === "release"
                  ? "核实并结束安排"
                  : visibleConfirmation === "manualEnd"
                    ? "确认人工结束并释放"
                    : "确认完成并释放"}
            </button>
          </div>
        </section>
      )}
    </article>
  );
}
export const TaskCard = memo(TaskCardView);
