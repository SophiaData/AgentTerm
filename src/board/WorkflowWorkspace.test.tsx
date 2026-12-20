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
  revision: 2,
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
  seq: 1,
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

let listeners: Record<
  string,
  Array<(event: { payload: unknown }) => void>
> = {};

beforeEach(() => {
  vi.clearAllMocks();
  listeners = {};
  mocks.listen.mockImplementation(
    async (name: string, handler: (event: { payload: unknown }) => void) => {
      listeners[name] = [...(listeners[name] ?? []), handler];
      return () => undefined;
    },
  );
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

  it("debounces board reloads without handling bot comms events", async () => {
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();
    await waitFor(() =>
      expect(
        mocks.invoke.mock.calls.filter(
          ([command]) => command === "board_snapshot",
        ),
      ).toHaveLength(1),
    );

    const emit = (name: string, payload: unknown) => {
      for (const handler of listeners[name] ?? []) handler({ payload });
    };
    emit("bot_comms:appended", {
      revision: 3,
      seq: 1,
      resync: false,
      comm: null,
    });
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(
      mocks.invoke.mock.calls.filter(
        ([command]) => command === "board_snapshot",
      ),
    ).toHaveLength(1);
    expect(
      mocks.invoke.mock.calls.filter(
        ([command]) => command === "bot_comms_list",
      ),
    ).toHaveLength(1);

    emit("board:changed", { revision: 3, resync: false });
    emit("workflow:changed", { revision: 3, resync: false });
    emit("board:changed", { revision: 4, resync: false });

    await waitFor(() =>
      expect(
        mocks.invoke.mock.calls.filter(
          ([command]) => command === "board_snapshot",
        ),
      ).toHaveLength(2),
    );
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(
      mocks.invoke.mock.calls.filter(
        ([command]) => command === "board_snapshot",
      ),
    ).toHaveLength(2);
    expect(
      mocks.invoke.mock.calls.filter(
        ([command]) => command === "bot_comms_list",
      ),
    ).toHaveLength(2);
  });

  it("rolls back a failed policy update and accepts two-digit max_loops", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_set_comm_policy") {
          return Promise.reject(new Error("policy update failed"));
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();

    const checkbox = screen.getByRole("checkbox", {
      name: /REVIEWER_SNAPSHOT → CODER/,
    }) as HTMLInputElement;
    expect(checkbox.checked).toBe(true);
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(false);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "policy update failed",
    );
    await waitFor(() => expect(checkbox.checked).toBe(true));

    const input = screen.getByLabelText("max_loops") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "12" } });
    expect(input.value).toBe("12");
    fireEvent.click(screen.getByRole("button", { name: "派发有界运行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_dispatch", {
        dispatch: {
          issueId: "task-1",
          taskId: "task-1",
          worktreeId: "worktree-1",
          budgets: { maxLoops: 12 },
        },
      }),
    );
  });

  it("reports a deep-linked run that is missing from the loaded automation list", async () => {
    render(
      <WorkflowWorkspace
        onOpenWorktreeReview={vi.fn()}
        focusRun={{ runId: "run-missing", seq: 1 }}
      />,
    );
    expect(
      await screen.findByText(
        "未在当前最近 200 条自动化运行中找到 run-missing，可能已超出列表范围。",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
