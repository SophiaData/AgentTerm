// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WorkflowWorkspace from "./WorkflowWorkspace";
import type { BotCommsSnapshot, BotCommPolicy } from "./botCommsTypes";
import type { BoardSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const board: BoardSnapshot = {
  schemaVersion: 2,
  tasks: [
    {
      id: "task-1",
      projectId: "project-1",
      title: "自动流转",
      status: "Todo",
      maxReviewRounds: 3,
      reviewRound: 0,
      humanApproved: false,
      activeAttemptId: null,
      writerLeaseId: null,
      createdAt: 1,
      updatedAt: 1,
    },
  ],
  worktrees: [
    {
      id: "worktree-1",
      taskId: "task-1",
      path: "E:\\Demo\\.agentterm\\wt\\one",
      branch: "agentterm/task-1",
      writerLeaseId: null,
      archived: false,
    },
  ],
  attempts: [],
  taskEvents: [],
  reviewComments: [],
};

const policy: BotCommPolicy = {
  fromRole: "REVIEWER_SNAPSHOT",
  toRole: "CODER",
  edgeType: "review_loop",
  allowed: true,
  updatedAt: 1,
};

const automation: BotCommsSnapshot = {
  revision: 2,
  comms: [],
  policies: [policy],
  runs: [
    {
      id: "run-1",
      issueId: "task-1",
      taskId: "task-1",
      worktreeId: "worktree-1",
      status: "PAUSED",
      currentLoop: 3,
      maxLoops: 3,
      currentTurns: 3,
      maxTurns: 8,
      maxWallSecs: 1_800,
      startedAt: 1,
      updatedAt: 2,
      lastDiffSha: "abc",
      pauseReason: "MAX_LOOPS",
      consecutiveNonzeroExits: 0,
      noopDiffCount: 1,
      decisionRepairAttempts: 0,
    },
  ],
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listen.mockResolvedValue(() => undefined);
  mocks.invoke.mockImplementation(
    (command: string, args?: Record<string, unknown>) => {
      if (command === "board_snapshot") return Promise.resolve(board);
      if (command === "bot_comms_list") return Promise.resolve(automation);
      if (command === "workflow_set_comm_policy") {
        const update = args?.update as BotCommPolicy;
        return Promise.resolve({ ...update, updatedAt: 3 });
      }
      if (command === "workflow_dispatch") {
        return Promise.resolve({ created: true });
      }
      if (command === "workflow_snapshot") {
        return Promise.resolve({ revision: 0, graphs: [] });
      }
      return Promise.resolve(null);
    },
  );
});

afterEach(() => cleanup());

describe("WorkflowWorkspace", () => {
  it("edits real communication policy and dispatches with max_loops", async () => {
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);

    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();
    expect(screen.getByText("3/3")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("checkbox", {
        name: /REVIEWER_SNAPSHOT → CODER/,
      }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_set_comm_policy", {
        update: {
          fromRole: "REVIEWER_SNAPSHOT",
          toRole: "CODER",
          edgeType: "review_loop",
          allowed: false,
        },
      }),
    );

    fireEvent.change(screen.getByLabelText("max_loops"), {
      target: { value: "5" },
    });
    fireEvent.click(screen.getByRole("button", { name: "派发有界运行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_dispatch", {
        dispatch: {
          issueId: "task-1",
          taskId: "task-1",
          worktreeId: "worktree-1",
          budgets: { maxLoops: 5 },
        },
      }),
    );
  });
});
