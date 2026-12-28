import type {
  AttemptRecord,
  BoardTask,
  TaskEvent,
  WorktreeRecord,
} from "./types";
import { activeAttemptFor, isAwaitingHumanReview } from "./types";

function eventData(event: TaskEvent) {
  try {
    const data: unknown = JSON.parse(event.payload);
    if (data && typeof data === "object") {
      return data as Record<string, unknown>;
    }
  } catch {
    // Legacy event payloads can be plain text.
  }
  return null;
}

export function deliveryEvidence(approval: TaskEvent, events: TaskEvent[]) {
  const data = eventData(approval);
  if (
    typeof data?.runId !== "string" ||
    !data.runId.trim() ||
    typeof data.commitSha !== "string" ||
    !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i.test(data.commitSha) ||
    data.checkerVersion !== "git-checkpoint-v1"
  ) {
    return null;
  }
  const { runId, commitSha, scriptRequired } = data;
  if (scriptRequired !== undefined && typeof scriptRequired !== "boolean") {
    return null;
  }
  let check: number | null = null;
  for (const event of events) {
    if (
      event.kind !== "ProjectVerification" ||
      event.taskId !== approval.taskId ||
      event.worktreeId !== approval.worktreeId ||
      event.createdAt > approval.createdAt
    ) {
      continue;
    }
    const result = eventData(event);
    if (result?.runId === runId && result.commitSha === commitSha) {
      if (typeof result.exitCode !== "number") return null;
      if (!Number.isInteger(result.exitCode)) return null;
      if (result.passed !== (result.exitCode === 0) || check !== null) {
        return null;
      }
      check = result.exitCode;
    }
  }
  return {
    runId,
    commitSha,
    scriptRequired,
    summary: typeof data.summary === "string" ? data.summary : "",
    check,
  };
}

/** Derived, render-only view of the selected task for BoardDetailDrawer. */
export type BoardDetailView = {
  activeAttempt: AttemptRecord | null;
  coderAttempt: AttemptRecord | null;
  coderWorktree: WorktreeRecord | undefined;
  needsHumanAction: boolean;
  showReviewerActions: boolean;
  activeWorktreeIds: Set<string>;
};

/**
 * Pure derivation of the drawer state that depends on the selected task, its
 * worktrees and its attempts. Kept out of the component so it can be memoized
 * on those three inputs and covered by plain unit tests.
 */
export function deriveBoardDetailView(
  task: BoardTask,
  worktrees: WorktreeRecord[],
  attempts: AttemptRecord[],
): BoardDetailView {
  const activeAttempt = activeAttemptFor(task, attempts) ?? null;
  const coderAttempt =
    activeAttempt?.role === "Coder" && activeAttempt.status === "Running"
      ? activeAttempt
      : null;
  const coderWorktree = coderAttempt
    ? worktrees.find((worktree) => worktree.id === coderAttempt.worktreeId)
    : undefined;
  return {
    activeAttempt,
    coderAttempt,
    coderWorktree,
    needsHumanAction: isAwaitingHumanReview(task),
    showReviewerActions:
      activeAttempt?.role === "Reviewer" || task.status === "InReview",
    activeWorktreeIds: new Set(
      worktrees
        .filter((worktree) => !worktree.archived)
        .map((worktree) => worktree.id),
    ),
  };
}

/**
 * Worktree preselected when the comment form opens: the requested one, then
 * the active attempt's worktree, then the first live worktree, then any.
 */
export function pickCommentWorktree(
  worktrees: WorktreeRecord[],
  preferredWorktreeId: string | undefined,
  activeAttempt: AttemptRecord | null,
): WorktreeRecord | undefined {
  return (
    worktrees.find((worktree) => worktree.id === preferredWorktreeId) ??
    worktrees.find((worktree) => worktree.id === activeAttempt?.worktreeId) ??
    worktrees.find((worktree) => !worktree.archived) ??
    worktrees[0]
  );
}
