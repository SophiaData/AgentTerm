import { describe, expect, it } from "vitest";
import { deriveBoardDetailView, pickCommentWorktree } from "./boardDetailModel";
import type { AttemptRecord, BoardTask, WorktreeRecord } from "./types";

function task(overrides: Partial<BoardTask> = {}): BoardTask {
  return {
    id: "task-1",
    projectId: "project-1",
    title: "Refactor",
    sourceSystem: null,
    sourceTaskId: null,
    sourceDescription: null,
    sourceUrl: null,
    status: "InProgress",
    maxReviewRounds: 3,
    reviewRound: 0,
    humanApproved: false,
    activeAttemptId: "attempt-1",
    writerLeaseId: null,
    createdAt: 1,
    updatedAt: 1,
    ...overrides,
  };
}

function worktree(overrides: Partial<WorktreeRecord> = {}): WorktreeRecord {
  return {
    id: "worktree-1",
    taskId: "task-1",
    path: "E:/repo",
    branch: "agent/refactor",
    writerLeaseId: null,
    archived: false,
    ...overrides,
  };
}

function attempt(overrides: Partial<AttemptRecord> = {}): AttemptRecord {
  return {
    id: "attempt-1",
    taskId: "task-1",
    worktreeId: "worktree-1",
    role: "Coder",
    status: "Running",
    sessionId: null,
    summary: "working",
    startedAt: 1,
    endedAt: null,
    ...overrides,
  };
}

describe("deriveBoardDetailView", () => {
  it("selects the active running Coder and its worktree", () => {
    const view = deriveBoardDetailView(
      task(),
      [worktree(), worktree({ id: "worktree-2", archived: true })],
      [attempt()],
    );
    expect(view.activeAttempt?.id).toBe("attempt-1");
    expect(view.coderAttempt?.id).toBe("attempt-1");
    expect(view.coderWorktree?.id).toBe("worktree-1");
    expect(view.showReviewerActions).toBe(false);
    expect(view.needsHumanAction).toBe(false);
    expect([...view.activeWorktreeIds]).toEqual(["worktree-1"]);
  });

  it("keeps the coder steer path closed unless the active Coder is running", () => {
    const view = deriveBoardDetailView(
      task(),
      [worktree()],
      [attempt({ status: "Reported" })],
    );
    expect(view.activeAttempt?.id).toBe("attempt-1");
    expect(view.coderAttempt).toBeNull();
    expect(view.coderWorktree).toBeUndefined();
  });

  it("shows reviewer actions for an active Reviewer or an InReview task", () => {
    const reviewer = deriveBoardDetailView(
      task(),
      [worktree()],
      [attempt({ role: "Reviewer", status: "Running" })],
    );
    expect(reviewer.coderAttempt).toBeNull();
    expect(reviewer.showReviewerActions).toBe(true);

    const inReview = deriveBoardDetailView(
      task({ status: "InReview", activeAttemptId: null }),
      [],
      [],
    );
    expect(inReview.activeAttempt).toBeNull();
    expect(inReview.showReviewerActions).toBe(true);
    expect(inReview.needsHumanAction).toBe(true);
    expect(inReview.activeWorktreeIds.size).toBe(0);
  });

  it("falls back to the latest attempt and ignores archived worktrees", () => {
    const view = deriveBoardDetailView(
      task({ activeAttemptId: null, humanApproved: true, status: "InReview" }),
      [
        worktree({ id: "worktree-1", archived: true }),
        worktree({ id: "worktree-2" }),
      ],
      [
        attempt({ id: "attempt-0", role: "Coder", status: "Reported" }),
        attempt({ id: "attempt-1", role: "Coder", status: "Running" }),
      ],
    );
    expect(view.activeAttempt?.id).toBe("attempt-1");
    expect(view.coderAttempt?.id).toBe("attempt-1");
    expect(view.coderWorktree?.id).toBe("worktree-1");
    expect(view.needsHumanAction).toBe(false);
    expect([...view.activeWorktreeIds]).toEqual(["worktree-2"]);
  });
});

describe("pickCommentWorktree", () => {
  const live = worktree({ id: "worktree-live" });
  const archived = worktree({ id: "worktree-archived", archived: true });

  it("prefers the requested worktree", () => {
    expect(
      pickCommentWorktree(
        [live, worktree({ id: "worktree-requested" })],
        "worktree-requested",
        attempt(),
      )?.id,
    ).toBe("worktree-requested");
  });

  it("falls back to the active attempt worktree, then the first live one, then any", () => {
    expect(
      pickCommentWorktree(
        [live, worktree({ id: "worktree-attempt" })],
        undefined,
        attempt({ worktreeId: "worktree-attempt" }),
      )?.id,
    ).toBe("worktree-attempt");
    expect(
      pickCommentWorktree(
        [archived, live],
        "missing",
        attempt({ worktreeId: "missing" }),
      )?.id,
    ).toBe("worktree-live");
    expect(pickCommentWorktree([archived], undefined, null)?.id).toBe(
      "worktree-archived",
    );
    expect(pickCommentWorktree([], undefined, null)).toBeUndefined();
  });
});
