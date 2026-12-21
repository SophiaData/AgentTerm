import type { SessionInfo } from "./terminal/types";
import {
  hasTeamEvents,
  isReservation,
  isTeamEvent,
  latestAttempts,
  latestTeamAttempt,
  teamAssignments,
  teamContinueBlocker,
  teamDispatchBlocker,
  teamExchanges,
  teamManualEndRequired,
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
    canRecover,
    recovery,
    canManuallyCompleteRecovery,
    sessionLink,
    canAssociateSession,
    canDispatch,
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
    manualEndRequired,
    canManuallyEndRecoveredTeam,
    canTeamDispatch,
    canContinueTeam,
    teamSteps,
  };
}

export type TaskCardModel = NonNullable<ReturnType<typeof taskCardModel>>;
