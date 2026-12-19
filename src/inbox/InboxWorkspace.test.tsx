// @vitest-environment jsdom
import {
  act,
  cleanup,
  createEvent,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import InboxWorkspace from "./InboxWorkspace";
import type {
  ApprovalAction,
  ApprovalDecisionResult,
  InboxSnapshot,
} from "./types";
import type { WorkflowRun } from "../board/botCommsTypes";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  unlisten: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const run: WorkflowRun = {
  id: "run-1",
  issueId: "task-1",
  taskId: "task-1",
  worktreeId: "worktree-1",
  status: "WAITING_APPROVAL",
  currentLoop: 1,
  maxLoops: 3,
  currentTurns: 1,
  maxTurns: 8,
  maxWallSecs: 1800,
  startedAt: 1_000,
  updatedAt: 2_000,
  lastDiffSha: "abc",
  pauseReason: "PENDING_APPROVAL",
  consecutiveNonzeroExits: 0,
  noopDiffCount: 1,
  decisionRepairAttempts: 0,
};

const approval: ApprovalAction = {
  approvalId: "approval-1",
  runId: run.id,
  issueId: run.issueId,
  worktreeId: "worktree-1",
  actionType: "git_push",
  command: "git push origin feat/ui",
  status: "PENDING",
  leaseEpoch: 4,
  idempotencyKey: "push-request-1",
  decisionIdempotencyKey: null,
  requestedAt: 2_000,
  decidedAt: null,
  decidedBy: null,
};

const snapshot: InboxSnapshot = {
  revision: 7,
  items: [
    {
      id: `approval:${approval.approvalId}`,
      kind: "PENDING_HIGH_RISK_ACTION",
      title: "审批高危动作 · git_push",
      detail: approval.command,
      runId: run.id,
      taskId: run.taskId,
      worktreeId: approval.worktreeId,
      approvalId: approval.approvalId,
      reason: "HIGH_RISK_ACTION",
      createdAt: approval.requestedAt,
    },
  ],
  approvals: [approval],
  runs: [run],
};

const decision: ApprovalDecisionResult = {
  approval: { ...approval, status: "APPROVED" },
  run: { ...run, status: "RUNNING", pauseReason: null },
  leaseEpoch: 5,
  duplicate: false,
  comm: { commId: "comm-1" },
};

const handlers = new Map<string, (event: { payload: unknown }) => void>();

beforeEach(() => {
  vi.clearAllMocks();
  handlers.clear();
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === "inbox_snapshot") return snapshot;
    if (command === "workflow_decide_approval") return decision;
    throw new Error(`unexpected command: ${command}`);
  });
  mocks.listen.mockImplementation(
    async (name: string, handler: (event: { payload: unknown }) => void) => {
      handlers.set(name, handler);
      return mocks.unlisten;
    },
  );
});

afterEach(() => cleanup());

describe("InboxWorkspace", () => {
  it("loads real inbox items and refreshes when daemon events arrive", async () => {
    mocks.invoke
      .mockResolvedValueOnce({
        revision: 1,
        items: [],
        approvals: [],
        runs: [],
      })
      .mockResolvedValueOnce(snapshot);
    render(<InboxWorkspace onOpenWorkflow={vi.fn()} />);

    expect(await screen.findByText("当前没有需要你决策的事项")).toBeTruthy();
    act(() => {
      handlers.get("inbox:changed")?.({ payload: {} });
    });

    expect(await screen.findByText("审批高危动作 · git_push")).toBeTruthy();
    expect(screen.getByText("git push origin feat/ui")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
  });

  it("opens the approval drawer with one solid CTA and submits approval", async () => {
    const view = render(<InboxWorkspace onOpenWorkflow={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看审批" }));

    expect(screen.getByRole("dialog", { name: "人工审批" })).toBeTruthy();
    expect(
      view.container.querySelectorAll(".at-approval-primary-cta"),
    ).toHaveLength(1);
    expect(view.container.querySelectorAll(".primary-button")).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "Approve & Push" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_decide_approval", {
        request: {
          approvalId: "approval-1",
          approve: true,
          leaseEpoch: 4,
          idempotencyKey: "approval:approval-1:approve",
          decidedBy: "HUMAN",
        },
      }),
    );
  });

  it("submits rejection separately and ignores Escape during IME composition", async () => {
    render(<InboxWorkspace onOpenWorkflow={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看审批" }));
    const composingEscape = createEvent.keyDown(window, {
      key: "Escape",
      code: "Escape",
      isComposing: true,
    });
    fireEvent(window, composingEscape);
    expect(screen.getByRole("dialog", { name: "人工审批" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_decide_approval", {
        request: {
          approvalId: "approval-1",
          approve: false,
          leaseEpoch: 4,
          idempotencyKey: "approval:approval-1:reject",
          decidedBy: "HUMAN",
        },
      }),
    );
  });
});
