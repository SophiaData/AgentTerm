import type { AttemptRecord, BoardTask, WorktreeRecord } from "./types";
import { activeAttemptFor, isAwaitingHumanReview } from "./types";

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
