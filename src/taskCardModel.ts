import type { SessionInfo } from "./terminal/types";
import {
  documentInvolvesDiagnostics,
  hasTeamEvents,
  hasUnresolvedExternalReceipt,
  isReservation,
  latestAttempts,
  latestTeamAttempt,
  teamAssignments,
  teamContinueBlocker,
  teamDispatchBlocker,
  teamExchanges,
  teamOutcomeMessage,
  teamReplyBlocker,
  teamReplyRounds,
  type WorkbenchView,
} from "./workbenchState";

/**
 * Pure derived display model for the active task card. Reads the snapshot only:
 * it never advances a task, grants approval or triggers a side effect.
 */
export function taskCardModel(
  view: WorkbenchView,
  currentSession: SessionInfo | null,
) {
  const active = view.ledger.active;
  const document = view.document;
  if (!active) return null;
  const allEvents = document?.events ?? [];
  const editable = !active.recoveryRequired;
  const reserved = isReservation(active.phase);
  const recovery = view.recovery;
  const pendingExternalReceipt = hasUnresolvedExternalReceipt(document);
  const diagnosticWorkflowRequired = documentInvolvesDiagnostics(document);
  const dispatchActive = active.dispatchActive || view.dispatchActive === true;
  const hasExecutionEvents = allEvents.length > 0;
  const cancelReservationBlocker =
    reserved && !active.recoveryRequired
      ? dispatchActive
        ? "受控执行正在运行，不能取消预留。"
        : hasExecutionEvents
          ? "任务已有派发或执行记录，占用继续保留，不能取消预留。"
          : pendingExternalReceipt
            ? "存在未决外部回执，需先核实外部结果，不能取消预留。"
            : null
      : null;
  const canCancelReservation =
    reserved && !active.recoveryRequired && cancelReservationBlocker === null;
  const reservationRecoveryBlocker =
    active.recoveryRequired && reserved
      ? dispatchActive
        ? "受控执行正在运行，不能恢复或释放预留。"
        : hasExecutionEvents
          ? "任务已有派发或执行记录，占用继续保留，不能按未派发恢复或释放。"
          : pendingExternalReceipt
            ? "存在未决外部回执，需先核实外部结果，不能接回或释放预留。"
            : null
      : null;
  const canRecover =
    active.recoveryRequired && reserved && reservationRecoveryBlocker === null;
  const recoveryResumePath =
    active.recoveryRequired &&
    (active.phase === "recoveredReserved" || !reserved);
  const recoveryAllExited =
    !!recovery?.attempts.length &&
    recovery.attempts.every((attempt) => attempt.observation === "exited");
  const recoveryResumeBlocker = recoveryResumePath
    ? pendingExternalReceipt
      ? reserved
        ? "存在未决外部回执，需先核实外部结果，不能接回或释放预留。"
        : "存在未决外部回执，需先核实外部结果，暂时不能接回任务。"
      : dispatchActive
        ? "受控执行仍在运行或收尾，暂时不能接回任务。"
        : null
    : null;
  const canResumeAfterRecovery =
    recoveryResumePath &&
    recoveryAllExited &&
    !pendingExternalReceipt &&
    !dispatchActive;
  const allProcessesExited = recovery
    ? recoveryAllExited
    : view.allProcessesExited === true;
  const releasablePhase = [
    "waitingInput",
    "recoveredReserved",
    "recoveryRequired",
  ].includes(active.phase);
  const canManuallyEndTask =
    releasablePhase &&
    !dispatchActive &&
    allProcessesExited &&
    !pendingExternalReceipt &&
    allEvents.length > 0;
  const canManuallyCompleteRecovery =
    active.recoveryRequired && canManuallyEndTask;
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
    !dispatchActive &&
    !hasTeamEvents(document.events) &&
    !diagnosticWorkflowRequired &&
    !pendingExternalReceipt &&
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
  const teamView =
    view.dispatchActive === dispatchActive
      ? view
      : { ...view, dispatchActive };
  const replyBlocker = teamMode
    ? teamReplyBlocker(teamView, currentSession)
    : null;
  const canReplyTeam = latestIsBlockedTeam && replyBlocker === null;
  const teamNotice = teamMode
    ? teamOutcomeMessage(teamLatest, dispatchActive)
    : null;
  const teamLive = dispatchActive;
  const teamAttention =
    !!teamLatest &&
    !(
      (teamLatest.state === "running" && teamLive) ||
      (teamLatest.state === "reported" &&
        teamLatest.stepId !== "team-reviewer" &&
        teamLive)
    );
  const evidenceValid = view.evidenceValid === true;
  const canCompleteTask =
    active.phase === "waitingInput" &&
    allEvents.length > 0 &&
    evidenceValid &&
    allProcessesExited &&
    !pendingExternalReceipt &&
    !dispatchActive;
  const canTeamDispatch =
    teamDispatchBlocker(teamView, currentSession) === null;
  const canContinueTeam = teamMode
    ? teamContinueBlocker(teamView, currentSession) === null
    : false;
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
  return {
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
    teamLive,
    teamAttention,
    evidenceValid,
    allProcessesExited,
    pendingExternalReceipt,
    externalReceiptReconciliation: view.externalReceiptReconciliation ?? [],
    canCompleteTask,
    canManuallyEndTask,
    canTeamDispatch,
    canContinueTeam,
    teamSteps,
  };
}

export type TaskCardModel = NonNullable<ReturnType<typeof taskCardModel>>;
