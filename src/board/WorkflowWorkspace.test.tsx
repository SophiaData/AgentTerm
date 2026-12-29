// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WorkflowWorkspace from "./WorkflowWorkspace";
import { useWorkflowWorkspace } from "./useWorkflowWorkspace";
import type {
  BotCommsSnapshot,
  BotCommPolicy,
  WorktreeLease,
  WorkflowRun,
} from "./botCommsTypes";
import type { BoardSnapshot, ParallelWorkflowGroup } from "./types";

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

function windowLease(runId: string, worktreeId = "worktree-1"): WorktreeLease {
  return {
    worktreeId,
    issueId: `issue-${runId}`,
    runId,
    leaseEpoch: 3,
    ownerRole: "CODER",
    daemonInstanceId: "daemon-test",
    childPid: 4321,
    childStartTs: 1,
    acquiredAt: 1,
    heartbeatAt: 2,
    expiresAt: 9_999_999_999_999,
  };
}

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

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("WorkflowWorkspace", () => {
  const secondWorktree = {
    ...board.worktrees[0],
    id: "worktree-2",
    path: "E:\\Demo\\.agentterm\\wt\\two",
    branch: "agentterm/task-1-two",
  };

  it("requires two distinct worktrees and forwards each assignment", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation((command, args) =>
      command === "board_snapshot"
        ? Promise.resolve({
            ...board,
            worktrees: [...board.worktrees, secondWorktree],
          })
        : original?.(command, args),
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const first = within(await screen.findByRole("group", { name: "分工 1" }));
    const second = within(screen.getByRole("group", { name: "分工 2" }));
    for (const [index, fields] of [first, second].entries()) {
      fireEvent.change(fields.getByLabelText("Worktree"), {
        target: { value: "worktree-1" },
      });
      fireEvent.change(fields.getByLabelText("任务指令"), {
        target: { value: "scope " + index },
      });
      fireEvent.change(fields.getByLabelText(/验收命令/), {
        target: { value: JSON.stringify(["check", String(index)]) },
      });
    }
    const dispatch = screen.getByRole("button", {
      name: "派发两项并行分工",
    }) as HTMLButtonElement;
    expect(dispatch.disabled).toBe(true);
    fireEvent.change(second.getByLabelText("Worktree"), {
      target: { value: "worktree-2" },
    });
    expect(dispatch.disabled).toBe(false);
    fireEvent.click(dispatch);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_parallel_dispatch", {
        dispatch: {
          taskId: "task-1",
          groupId: expect.any(String),
          assignments: [0, 1].map((index) => ({
            worktreeId: "worktree-" + (index + 1),
            instruction: "scope " + index,
            verificationArgv: ["check", String(index)],
            coderCli: "claude",
            reviewerCli: "codex",
            budgets: { maxLoops: 3 },
          })),
        },
      }),
    );
  });

  it("restores both runs outside the recent window and requires both reviewed commits", async () => {
    const original = mocks.invoke.getMockImplementation();
    const commitShas = ["a".repeat(40), "b".repeat(40)];
    const waiting: WorkflowRun = {
      ...automation.runs[0],
      status: "WAITING_APPROVAL",
      pauseReason: "REVIEW_APPROVED_AWAITING_HUMAN",
    };
    const runs: ParallelWorkflowGroup["runs"] = [
      waiting,
      { ...waiting, id: "run-2", worktreeId: secondWorktree.id },
    ];
    mocks.invoke.mockImplementation((command, args) => {
      if (command === "bot_comms_list" && !args?.query?.runId) {
        return Promise.resolve({
          ...automation,
          runs: [],
          leases: runs.map((run) => ({
            ...windowLease(run.id, run.worktreeId!),
            ownerRole: "HUMAN",
            childPid: null,
            childStartTs: null,
          })),
        });
      }
      if (command === "board_snapshot") {
        return Promise.resolve({
          ...board,
          worktrees: [...board.worktrees, secondWorktree],
          parallelGroups: [
            { groupId: "group-1", taskId: "task-1", released: false, runs },
          ],
          taskEvents: runs.flatMap((run, index) => {
            const event = {
              taskId: run.taskId,
              worktreeId: run.worktreeId,
              attemptId: null,
            };
            const evidence = { runId: run.id, commitSha: commitShas[index] };
            return [
              {
                ...event,
                id: 2 * index + 1,
                kind: "ProjectVerification",
                createdAt: 1,
                payload: JSON.stringify({
                  ...evidence,
                  exitCode: 0,
                  passed: true,
                }),
              },
              {
                ...event,
                id: 2 * index + 2,
                kind: "ManagedReviewerApproved",
                createdAt: 2,
                payload: JSON.stringify({
                  ...evidence,
                  checkerVersion: "git-checkpoint-v1",
                  scriptRequired: true,
                }),
              },
            ];
          }),
        });
      }
      return original?.(command, args);
    });
    const open = vi.fn();
    render(<WorkflowWorkspace onOpenWorktreeReview={open} />);
    expect(await screen.findByText(commitShas[0])).toBeTruthy();
    expect(screen.getByText(commitShas[1])).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "查看分工 2 复核分支" }),
    );
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({
        runId: "run-2",
        worktreeId: secondWorktree.id,
      }),
    );
    const finalize = screen.getByRole("button", {
      name: "双项人工终审放行",
    }) as HTMLButtonElement;
    fireEvent.click(
      screen.getByRole("checkbox", { name: "已核对分工 1 的提交与验收" }),
    );
    expect(finalize.disabled).toBe(true);
    fireEvent.click(
      screen.getByRole("checkbox", { name: "已核对分工 2 的提交与验收" }),
    );
    expect(finalize.disabled).toBe(false);
    fireEvent.click(finalize);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_human_finalize", {
        taskId: "task-1",
        reviewedDeliveries: runs.map((run, index) => ({
          runId: run.id,
          commitSha: commitShas[index],
        })),
      }),
    );
  });

  it("only shows the paused turn failure hint", async () => {
    const run = automation.runs[0];
    const comm = {
      commId: "failure",
      runId: run.id,
      issueId: run.issueId,
      fromActor: "SYSTEM",
      toActor: "HUMAN",
      edgeType: "system" as const,
      loopIndex: run.currentLoop,
      deliveryStatus: "DELIVERED" as const,
      idempotencyKey: "failure-1",
      createdAt: run.updatedAt,
      deliveredAt: run.updatedAt,
    };
    const pauseReason = "CODER_NONZERO_EXIT";
    const message = (stderrTail: string) =>
      JSON.stringify({
        kind: "circuit_breaker",
        reason: pauseReason,
        stderrTail,
      });
    const other = message("CLI_AUTH_REQUIRED");
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "board_snapshot") return board;
      if (command === "workflow_snapshot") return { revision: 0, graphs: [] };
      if (command !== "bot_comms_list") return null;
      return {
        ...automation,
        runs: [{ ...run, pauseReason }],
        comms: [
          { ...comm, runId: "different", payloadJson: other },
          { ...comm, loopIndex: 1, payloadJson: other },
          { ...comm, createdAt: 1, payloadJson: other },
          { ...comm, payloadJson: message("CLI_SANDBOX_UNAVAILABLE") },
        ],
      };
    });
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText(/沙箱服务/)).toBeTruthy();
    expect(screen.queryByText(/本机 CLI 完成登录/)).toBeNull();
    expect(screen.queryByText(/CLI_SANDBOX_UNAVAILABLE/)).toBeNull();
  });

  it("shows CLI-reported token counts and unreported execution attempts", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation((command, args) =>
      command === "bot_comms_list"
        ? Promise.resolve({
            ...automation,
            runUsage: [
              {
                runId: "run-1",
                attempts: 3,
                reportedAttempts: 2,
                missingAttempts: 1,
                inputTokens: 90,
                outputTokens: 15,
                cachedInputTokens: 20,
                coderInputTokens: 50,
                coderOutputTokens: 10,
                reviewerInputTokens: 40,
                reviewerOutputTokens: 5,
              },
            ],
          })
        : original?.(command, args),
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText("已报告 Token · 输入 90 · 输出 15"),
    ).toBeTruthy();
    expect(screen.getByText("Coder 50 / 10 · Reviewer 40 / 5")).toBeTruthy();
    expect(
      screen.getByText("已取得 2/3 次 CLI 回执 · 用量不完整"),
    ).toBeTruthy();
  });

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

  it("resumes only the interrupted run and reports a version rejection", async () => {
    const original = mocks.invoke.getMockImplementation();
    const interrupted: WorkflowRun = {
      ...automation.runs[0],
      status: "INTERRUPTED",
    };
    let resumed = false;
    mocks.invoke.mockImplementation(async (command, args) => {
      if (command === "workflow_resume") {
        if (!resumed) {
          resumed = true;
          throw new Error("Worktree HEAD 已变化");
        }
        return { created: true };
      }
      if (command === "bot_comms_list") {
        return {
          ...automation,
          runs: [
            interrupted,
            { ...interrupted, id: "running", status: "RUNNING" },
          ],
        };
      }
      return original?.(command, args);
    });
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const button = await screen.findByRole("button", {
      name: "核对版本并恢复运行",
    });
    fireEvent.click(button);
    const rejection = await screen.findByText("恢复失败：Worktree HEAD 已变化");
    expect(rejection).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("workflow_resume", {
      runId: "run-1",
    });
    expect((button as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(button);
    expect(await screen.findByText("已核对版本并恢复运行 run-1")).toBeTruthy();
  });

  it("disables recovery whenever a lease remains on the paused run", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation((command, args) =>
      command === "bot_comms_list"
        ? Promise.resolve({ ...automation, leases: [windowLease("run-1")] })
        : original?.(command, args),
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const button = await screen.findByRole<HTMLButtonElement>("button", {
      name: "核对版本并恢复运行",
    });
    expect(button.disabled).toBe(true);
    fireEvent.click(button);
    expect(mocks.invoke).not.toHaveBeenCalledWith("workflow_resume", {
      runId: "run-1",
    });
  });

  it("dispatches a task without an existing Worktree", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "board_snapshot")
          return Promise.resolve({ ...board, worktrees: [] });
        return original?.(command, args);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const dispatch = await screen.findByRole("button", {
      name: "派发有界运行",
    });
    fireEvent.click(dispatch);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_dispatch", {
        dispatch: expect.objectContaining({ taskId: "task-1", worktreeId: "" }),
      }),
    );
  });

  it("keeps the workspace usable when an older daemon lacks queue RPC", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_queue") {
          return Promise.reject(new Error("unknown method"));
        }
        return original?.(command, args);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();
    expect(screen.queryByText("持久任务队列")).toBeNull();
    expect(screen.queryByText("unknown method")).toBeNull();
  });

  it("passes the explicitly entered project verification arguments", async () => {
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const field =
      await screen.findByLabelText("验收命令（可选 JSON 参数数组）");
    fireEvent.change(field, {
      target: { value: '["python","scripts/check.py"]' },
    });
    fireEvent.click(screen.getByRole("button", { name: "派发有界运行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_dispatch", {
        dispatch: expect.objectContaining({
          verificationArgv: ["python", "scripts/check.py"],
        }),
      }),
    );
  });

  it("binds selected CLI roles to the dispatched workflow", async () => {
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    fireEvent.change(await screen.findByLabelText("Coder CLI"), {
      target: { value: "codex" },
    });
    fireEvent.change(screen.getByLabelText("Reviewer CLI"), {
      target: { value: "claude" },
    });
    fireEvent.click(screen.getByRole("button", { name: "派发有界运行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_dispatch", {
        dispatch: expect.objectContaining({
          coderCli: "codex",
          reviewerCli: "claude",
        }),
      }),
    );
  });

  it("enqueues and promotes the persisted queue head", async () => {
    const original = mocks.invoke.getMockImplementation();
    let queued = false;
    const entries = [
      {
        sequence: 7,
        position: 1,
        dispatch: { taskId: "task-1", issueId: "task-1" },
      },
    ];
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_queue")
          return Promise.resolve(queued ? entries : []);
        if (command === "workflow_enqueue") {
          queued = true;
          return Promise.resolve(entries);
        }
        if (command === "workflow_promote") {
          queued = false;
          return Promise.resolve({ created: true });
        }
        return original?.(command, args);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "加入队列" }));
    const promote = await screen.findByRole("button", { name: "派发队首" });
    await waitFor(() =>
      expect((promote as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(promote);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_promote", {
        taskId: "task-1",
        sequence: 7,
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

  it("keeps an in-flight optimistic policy flip when a refresh lands before the mutation resolves", async () => {
    const original = mocks.invoke.getMockImplementation();
    let finishPolicy!: (value: BotCommPolicy) => void;
    const policyUpdate = new Promise<BotCommPolicy>((resolve) => {
      finishPolicy = resolve;
    });
    let automationReads = 0;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_set_comm_policy") return policyUpdate;
        if (command === "bot_comms_list") {
          automationReads += 1;
          return Promise.resolve(automation);
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();
    await waitFor(() => expect(automationReads).toBe(1));

    const checkbox = screen.getByRole("checkbox", {
      name: /REVIEWER_SNAPSHOT → CODER/,
    }) as HTMLInputElement;
    expect(checkbox.checked).toBe(true);
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(false);

    // A manual refresh re-reads the still-unmutated automation snapshot (same
    // revision, allowed=true) while the policy RPC is still in flight. The
    // revision guard accepts that response, but it must not undo the pending
    // optimistic flip.
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(automationReads).toBe(2));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(screen.getByRole("button", { name: "刷新" })).toBeTruthy();
    expect(checkbox.checked).toBe(false);

    await act(async () => {
      finishPolicy({ ...policy, allowed: false, updatedAt: 5 });
      await policyUpdate;
    });
    await waitFor(() =>
      expect(
        mocks.invoke.mock.calls.filter(
          ([command]) => command === "workflow_set_comm_policy",
        ),
      ).toHaveLength(1),
    );
    expect(checkbox.checked).toBe(false);
  });

  it("keeps a policy update single-flight through rapid clicks and releases the lock after settlement", async () => {
    const secondPolicy: BotCommPolicy = {
      fromRole: "CODER",
      toRole: "REVIEWER_SNAPSHOT",
      edgeType: "handoff",
      allowed: true,
      updatedAt: 1,
    };
    const twoPolicies = { ...automation, policies: [policy, secondPolicy] };
    const policyCalls: unknown[] = [];
    const pending: Array<(value: BotCommPolicy) => void> = [];
    let automationReads = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_set_comm_policy") {
          policyCalls.push(args);
          return new Promise<BotCommPolicy>((resolve) => {
            pending.push(resolve);
          });
        }
        if (command === "bot_comms_list") {
          automationReads += 1;
          return Promise.resolve(twoPolicies);
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const firstBox = (await screen.findByRole("checkbox", {
      name: /REVIEWER_SNAPSHOT → CODER/,
    })) as HTMLInputElement;
    const secondBox = screen.getByRole("checkbox", {
      name: /CODER → REVIEWER_SNAPSHOT/,
    }) as HTMLInputElement;
    expect(firstBox.checked).toBe(true);
    expect(secondBox.checked).toBe(true);
    expect(automationReads).toBe(1);

    // Three clicks inside one act: the first policy, another policy, then the
    // first again. Exactly one server write may be in flight.
    act(() => {
      fireEvent.click(firstBox);
      fireEvent.click(secondBox);
      fireEvent.click(firstBox);
    });
    expect(policyCalls).toHaveLength(1);
    expect(policyCalls[0]).toMatchObject({
      update: {
        fromRole: "REVIEWER_SNAPSHOT",
        toRole: "CODER",
        edgeType: "review_loop",
        allowed: false,
      },
    });
    expect(firstBox.checked).toBe(false);
    expect(secondBox.checked).toBe(true);
    expect(firstBox.disabled).toBe(true);
    expect(secondBox.disabled).toBe(true);

    // A refresh while the first request is in flight returns the pre-mutation
    // snapshot; the first request's overlay must still win, and the blocked
    // clicks must not have replaced or cleared it.
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(automationReads).toBe(2));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(screen.getByRole("button", { name: "刷新" })).toBeTruthy();
    expect(firstBox.checked).toBe(false);
    expect(secondBox.checked).toBe(true);

    await act(async () => {
      pending[0]({ ...policy, allowed: false, updatedAt: 5 });
    });
    await waitFor(() => expect(firstBox.disabled).toBe(false));
    expect(policyCalls).toHaveLength(1);
    expect(firstBox.checked).toBe(false);
    expect(secondBox.checked).toBe(true);

    // The single-flight lock is released after settlement: the other policy
    // can toggle now.
    act(() => {
      fireEvent.click(secondBox);
    });
    await waitFor(() => expect(policyCalls).toHaveLength(2));
    expect(policyCalls[1]).toMatchObject({
      update: {
        fromRole: "CODER",
        toRole: "REVIEWER_SNAPSHOT",
        edgeType: "handoff",
        allowed: false,
      },
    });
    await act(async () => {
      pending[1]({ ...secondPolicy, allowed: false, updatedAt: 6 });
    });
    await waitFor(() => expect(secondBox.disabled).toBe(false));
    expect(firstBox.checked).toBe(false);
    expect(secondBox.checked).toBe(false);
  });

  it("blocks a same-tick second togglePolicy before React re-renders and keeps the first flight's overlay", async () => {
    const secondPolicy: BotCommPolicy = {
      fromRole: "CODER",
      toRole: "REVIEWER_SNAPSHOT",
      edgeType: "handoff",
      allowed: true,
      updatedAt: 1,
    };
    const twoPolicies = { ...automation, policies: [policy, secondPolicy] };
    const policyCalls: unknown[] = [];
    const pending: Array<(value: BotCommPolicy) => void> = [];
    let automationReads = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "workflow_set_comm_policy") {
          policyCalls.push(args);
          return new Promise<BotCommPolicy>((resolve) => {
            pending.push(resolve);
          });
        }
        if (command === "bot_comms_list") {
          automationReads += 1;
          return Promise.resolve(twoPolicies);
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    const { result } = renderHook(() =>
      useWorkflowWorkspace({ onOpenWorktreeReview: vi.fn() }),
    );
    await waitFor(() => expect(result.current.policies).toHaveLength(2));
    expect(result.current.policyBusy).toBeNull();
    const firstPolicy = result.current.policies[0];
    const otherPolicy = result.current.policies[1];
    expect(firstPolicy.allowed).toBe(true);
    expect(otherPolicy.allowed).toBe(true);

    // Three calls read the same render closure: `policyBusy` state is still
    // null because React has not re-rendered between them. Only the synchronous
    // ref mutex can reject the second (other policy) and third (same policy)
    // call before they overwrite or clear the first flight's overlay.
    let firstFlight!: Promise<void>;
    let blockedOther!: Promise<void>;
    let blockedDoubleClick!: Promise<void>;
    act(() => {
      firstFlight = result.current.togglePolicy(firstPolicy);
      blockedOther = result.current.togglePolicy(otherPolicy);
      blockedDoubleClick = result.current.togglePolicy(firstPolicy);
    });
    expect(policyCalls).toHaveLength(1);
    expect(policyCalls[0]).toMatchObject({
      update: {
        fromRole: "REVIEWER_SNAPSHOT",
        toRole: "CODER",
        edgeType: "review_loop",
        allowed: false,
      },
    });
    expect(result.current.policyBusy).toBe(
      "REVIEWER_SNAPSHOT:CODER:review_loop",
    );
    expect(result.current.policies[0].allowed).toBe(false);
    expect(result.current.policies[1].allowed).toBe(true);

    // A refresh while the first request is in flight returns the pre-mutation
    // snapshot; the first call's overlay must survive the blocked calls.
    await act(async () => {
      await result.current.load(true);
    });
    expect(automationReads).toBe(2);
    expect(result.current.policies[0].allowed).toBe(false);
    expect(result.current.policies[1].allowed).toBe(true);

    await act(async () => {
      pending[0]({ ...firstPolicy, allowed: false, updatedAt: 5 });
      await firstFlight;
      await blockedOther;
      await blockedDoubleClick;
    });
    await waitFor(() => expect(result.current.policyBusy).toBeNull());
    expect(result.current.policies[0].allowed).toBe(false);
    expect(result.current.policies[0].updatedAt).toBe(5);
    expect(result.current.policies[1].allowed).toBe(true);

    // The mutex is released after settlement: a later toggle of the other
    // policy goes through.
    let secondFlight!: Promise<void>;
    act(() => {
      secondFlight = result.current.togglePolicy(result.current.policies[1]);
    });
    expect(policyCalls).toHaveLength(2);
    expect(policyCalls[1]).toMatchObject({
      update: {
        fromRole: "CODER",
        toRole: "REVIEWER_SNAPSHOT",
        edgeType: "handoff",
        allowed: false,
      },
    });
    await act(async () => {
      pending[1]({ ...secondPolicy, allowed: false, updatedAt: 6 });
      await secondFlight;
    });
    await waitFor(() => expect(result.current.policyBusy).toBeNull());
    expect(result.current.policies[0].allowed).toBe(false);
    expect(result.current.policies[1].allowed).toBe(false);
  });

  it("only releases an idle human lease for an inconclusive review", async () => {
    const original = mocks.invoke.getMockImplementation();
    const run = automation.runs[0];
    const lease = {
      ...windowLease(run.id),
      ownerRole: "HUMAN" as const,
      childPid: null,
      childStartTs: null,
    };
    const blocked = {
      ...run,
      status: "WAITING_APPROVAL" as const,
      pauseReason: "BLOCKED_NEEDS_HUMAN",
    };
    const approved = {
      ...blocked,
      id: "approved",
      pauseReason: "REVIEW_APPROVED_AWAITING_HUMAN",
    };
    const busy = { ...blocked, id: "busy" };
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            ...automation,
            runs: [blocked, approved, busy],
            leases: [
              lease,
              { ...lease, runId: approved.id },
              { ...lease, runId: busy.id, childPid: 4321 },
            ],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    const button = await screen.findByRole("button", {
      name: "暂停复核并释放租约",
    });
    fireEvent.click(button);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_pause", {
        runId: run.id,
        leaseEpoch: 3,
        reason: "OPERATOR_PAUSED_BLOCKED_REVIEW",
      }),
    );
    expect(await screen.findByText(/已暂停本次复核/)).toBeTruthy();
  });

  it("shows the retained-lease warning and retries workflow.pause with the current epoch", async () => {
    let released = false;
    const pauseCalls: unknown[] = [];
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve(
            released
              ? {
                  ...automation,
                  revision: 3,
                  leases: [],
                  runs: [
                    {
                      ...automation.runs[0],
                      pauseReason: "OPERATOR_RETRY_RELEASE_LEASE",
                    },
                  ],
                }
              : {
                  ...automation,
                  leases: [
                    {
                      worktreeId: "worktree-1",
                      issueId: "task-1",
                      runId: "run-1",
                      leaseEpoch: 5,
                      ownerRole: "CODER",
                      daemonInstanceId: "daemon-test",
                      childPid: 4321,
                      childStartTs: 1,
                      acquiredAt: 1,
                      heartbeatAt: 2,
                      expiresAt: 9_999_999_999_999,
                    },
                  ],
                  runs: [
                    {
                      ...automation.runs[0],
                      status: "PAUSED",
                      pauseReason: "WORKER_TERMINATION_FAILED",
                    },
                  ],
                },
          );
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          released = true;
          return Promise.resolve({ run: automation.runs[0], lease: {} });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText("保留租约告警")).toBeTruthy();
    expect(screen.getByText(/epoch 5/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重试停止并释放租约" }));
    await waitFor(() =>
      expect(pauseCalls).toEqual([
        {
          runId: "run-1",
          leaseEpoch: 5,
          reason: "OPERATOR_RETRY_RELEASE_LEASE",
        },
      ]),
    );
    expect(
      await screen.findByText("已停止 Worker 并释放运行 run-1 的租约"),
    ).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("保留租约告警")).toBeNull());
  });

  it("keeps the retained-lease warning and reports a repeated WORKER_TERMINATION_FAILED", async () => {
    const pauseCalls: unknown[] = [];
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            ...automation,
            leases: [
              {
                worktreeId: "worktree-1",
                issueId: "task-1",
                runId: "run-1",
                leaseEpoch: 5,
                ownerRole: "CODER",
                daemonInstanceId: "daemon-test",
                childPid: 4321,
                childStartTs: 1,
                acquiredAt: 1,
                heartbeatAt: 2,
                expiresAt: 9_999_999_999_999,
              },
            ],
            runs: [
              {
                ...automation.runs[0],
                status: "PAUSED",
                pauseReason: "WORKER_TERMINATION_FAILED",
              },
            ],
          });
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          return Promise.reject(
            new Error("旧 Worker 未能可靠终止，运行已暂停但租约仍保留，请重试"),
          );
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText("保留租约告警")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重试停止并释放租约" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("重试仍未释放租约");
    expect(alert.textContent).toContain("旧 Worker 未能可靠终止");
    expect(screen.getByText("保留租约告警")).toBeTruthy();
    await waitFor(() =>
      expect(
        (
          screen.getByRole("button", {
            name: "重试停止并释放租约",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false),
    );
    expect(pauseCalls).toEqual([
      {
        runId: "run-1",
        leaseEpoch: 5,
        reason: "OPERATOR_RETRY_RELEASE_LEASE",
      },
    ]);
  });

  it("treats a snapshot without leases as an old daemon and renders the paused run safely", async () => {
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            revision: automation.revision,
            seq: automation.seq,
            comms: automation.comms,
            policies: automation.policies,
            runs: [
              {
                ...automation.runs[0],
                status: "PAUSED",
                pauseReason: "WORKER_TERMINATION_FAILED",
              },
            ],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText("暂停原因：WORKER_TERMINATION_FAILED"),
    ).toBeTruthy();
    expect(screen.queryByText("保留租约告警")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "重试停止并释放租约" }),
    ).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("disables the lease retry button while workflow.pause is pending", async () => {
    const pauseCalls: unknown[] = [];
    const pending: Array<(value: unknown) => void> = [];
    let released = false;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            ...automation,
            leases: released
              ? []
              : [
                  {
                    worktreeId: "worktree-1",
                    issueId: "task-1",
                    runId: "run-1",
                    leaseEpoch: 5,
                    ownerRole: "CODER",
                    daemonInstanceId: "daemon-test",
                    childPid: 4321,
                    childStartTs: 1,
                    acquiredAt: 1,
                    heartbeatAt: 2,
                    expiresAt: 9_999_999_999_999,
                  },
                ],
            runs: [
              {
                ...automation.runs[0],
                status: "PAUSED",
                pauseReason: released
                  ? "OPERATOR_RETRY_RELEASE_LEASE"
                  : "WORKER_TERMINATION_FAILED",
              },
            ],
          });
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          return new Promise((resolve) => {
            pending.push(resolve);
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText("保留租约告警")).toBeTruthy();
    const button = screen.getByRole("button", {
      name: "重试停止并释放租约",
    }) as HTMLButtonElement;
    expect(button.disabled).toBe(false);
    fireEvent.click(button);
    await waitFor(() => expect(button.disabled).toBe(true));
    expect(button.textContent).toBe("重试中…");
    fireEvent.click(button);
    expect(pauseCalls).toHaveLength(1);
    released = true;
    await act(async () => {
      pending[0]({ run: automation.runs[0], lease: {} });
    });
    expect(
      await screen.findByText("已停止 Worker 并释放运行 run-1 的租约"),
    ).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("保留租约告警")).toBeNull());
    expect(pauseCalls).toEqual([
      {
        runId: "run-1",
        leaseEpoch: 5,
        reason: "OPERATOR_RETRY_RELEASE_LEASE",
      },
    ]);
  });

  it("blocks a same-frame double click on lease retry before React disables the button", async () => {
    const pauseCalls: unknown[] = [];
    const pending: Array<(value: unknown) => void> = [];
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            ...automation,
            leases: [
              {
                worktreeId: "worktree-1",
                issueId: "task-1",
                runId: "run-1",
                leaseEpoch: 5,
                ownerRole: "CODER",
                daemonInstanceId: "daemon-test",
                childPid: 4321,
                childStartTs: 1,
                acquiredAt: 1,
                heartbeatAt: 2,
                expiresAt: 9_999_999_999_999,
              },
            ],
            runs: [
              {
                ...automation.runs[0],
                status: "PAUSED",
                pauseReason: "WORKER_TERMINATION_FAILED",
              },
            ],
          });
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          return new Promise((resolve) => {
            pending.push(resolve);
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(await screen.findByText("保留租约告警")).toBeTruthy();
    const button = screen.getByRole("button", {
      name: "重试停止并释放租约",
    }) as HTMLButtonElement;
    expect(button.disabled).toBe(false);

    act(() => {
      fireEvent.click(button);
      fireEvent.click(button);
    });

    expect(pauseCalls).toHaveLength(1);
    expect(button.disabled).toBe(true);
    expect(button.textContent).toBe("重试中…");
    await act(async () => {
      pending[0]({ run: automation.runs[0], lease: {} });
    });
    expect(
      await screen.findByText("已停止 Worker 并释放运行 run-1 的租约"),
    ).toBeTruthy();
    expect(pauseCalls).toHaveLength(1);
  });

  it("disables every retained-lease retry row but only marks the clicked row as retrying", async () => {
    const pauseCalls: unknown[] = [];
    const pending: Array<(value: unknown) => void> = [];
    const original = mocks.invoke.getMockImplementation();
    const retainedLease = (runId: string) => ({
      worktreeId: "worktree-1",
      issueId: "task-1",
      runId,
      leaseEpoch: 5,
      ownerRole: "CODER",
      daemonInstanceId: "daemon-test",
      childPid: 4321,
      childStartTs: 1,
      acquiredAt: 1,
      heartbeatAt: 2,
      expiresAt: 9_999_999_999_999,
    });
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          return Promise.resolve({
            ...automation,
            leases: [retainedLease("run-1"), retainedLease("run-2")],
            runs: [
              {
                ...automation.runs[0],
                status: "PAUSED",
                pauseReason: "WORKER_TERMINATION_FAILED",
              },
              {
                ...automation.runs[0],
                id: "run-2",
                status: "PAUSED",
                pauseReason: "WORKER_TERMINATION_FAILED",
              },
            ],
          });
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          return new Promise((resolve) => {
            pending.push(resolve);
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    await waitFor(() =>
      expect(
        screen.getAllByRole("button", { name: "重试停止并释放租约" }),
      ).toHaveLength(2),
    );
    const buttons = screen.getAllByRole("button", {
      name: "重试停止并释放租约",
    }) as HTMLButtonElement[];
    act(() => {
      fireEvent.click(buttons[0]);
    });
    expect(pauseCalls).toHaveLength(1);
    expect(buttons[0].disabled).toBe(true);
    expect(buttons[1].disabled).toBe(true);
    expect(buttons[0].textContent).toBe("重试中…");
    expect(buttons[1].textContent).toBe("重试停止并释放租约");
    await act(async () => {
      pending[0]({ run: automation.runs[0], lease: {} });
    });
    expect(
      await screen.findByText("已停止 Worker 并释放运行 run-1 的租约"),
    ).toBeTruthy();
    await waitFor(() =>
      expect(
        (
          screen.getAllByRole("button", {
            name: "重试停止并释放租约",
          })[0] as HTMLButtonElement
        ).disabled,
      ).toBe(false),
    );
    expect(pauseCalls).toHaveLength(1);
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

  it("recovers a retained lease whose paused run fell outside the newest-200 window", async () => {
    const pauseCalls: unknown[] = [];
    const lease = {
      worktreeId: "worktree-1",
      issueId: "issue-window-outside",
      runId: "run-window-outside",
      leaseEpoch: 7,
      ownerRole: "CODER",
      daemonInstanceId: "daemon-test",
      childPid: 4321,
      childStartTs: 1,
      acquiredAt: 1,
      heartbeatAt: 2,
      expiresAt: 9_999_999_999_999,
    };
    const outsideRun = {
      ...automation.runs[0],
      id: "run-window-outside",
      issueId: "issue-window-outside",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
      updatedAt: 100,
    };
    let released = false;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId === "run-window-outside") {
            return Promise.resolve({
              ...automation,
              runs: [
                released
                  ? {
                      ...outsideRun,
                      pauseReason: "OPERATOR_RETRY_RELEASE_LEASE",
                    }
                  : outsideRun,
              ],
              leases: released ? [] : [lease],
            });
          }
          return Promise.resolve({
            ...automation,
            // The newest window only holds a newer run; the paused run that
            // retains the lease is outside it.
            runs: [
              {
                ...automation.runs[0],
                id: "run-recent",
                pauseReason: "MAX_LOOPS",
              },
            ],
            runsTruncated: true,
            leases: released ? [] : [lease],
          });
        }
        if (command === "workflow_pause") {
          pauseCalls.push(args);
          released = true;
          return Promise.resolve({ run: outsideRun, lease: {} });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeTruthy();
    expect(screen.getByText(/已按 run id 补拉/)).toBeTruthy();
    expect(screen.getByText("保留租约告警")).toBeTruthy();
    expect(
      screen.getByText("run-window-outside", { selector: "strong" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重试停止并释放租约" }));
    await waitFor(() =>
      expect(pauseCalls).toEqual([
        {
          runId: "run-window-outside",
          leaseEpoch: 7,
          reason: "OPERATOR_RETRY_RELEASE_LEASE",
        },
      ]),
    );
    expect(
      await screen.findByText(
        "已停止 Worker 并释放运行 run-window-outside 的租约",
      ),
    ).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("保留租约告警")).toBeNull());
    expect(
      screen.queryByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeNull();
  });

  it("deduplicates window-lease lookups, reports failed run ids and does not block the main view", async () => {
    const duplicate = {
      ...automation.runs[0],
      id: "run-duplicate",
      issueId: "issue-run-duplicate",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    };
    const slowRun = { ...duplicate, id: "run-slow", issueId: "issue-run-slow" };
    let resolveSlow!: (value: BotCommsSnapshot) => void;
    const runLookups: string[] = [];
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId) {
            runLookups.push(query.runId);
            if (query.runId === "run-duplicate") {
              return Promise.resolve({
                ...automation,
                runs: [duplicate],
                leases: [windowLease("run-duplicate")],
              });
            }
            if (query.runId === "run-slow") {
              return new Promise<BotCommsSnapshot>((resolve) => {
                resolveSlow = resolve;
              });
            }
            if (query.runId === "run-failing") {
              return Promise.reject(new Error("daemon read failed"));
            }
          }
          return Promise.resolve({
            ...automation,
            runs: [{ ...automation.runs[0], id: "run-recent" }],
            runsTruncated: true,
            leases: [
              windowLease("run-duplicate"),
              windowLease("run-duplicate", "worktree-2"),
              windowLease("run-failing"),
              windowLease("run-slow"),
            ],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);

    // The main snapshot is on screen while the slow lookup is still pending.
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();
    expect(
      screen.queryByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeNull();
    await waitFor(() =>
      expect(runLookups.filter((id) => id === "run-duplicate")).toHaveLength(1),
    );
    expect(runLookups).toHaveLength(3);

    await act(async () => {
      resolveSlow({
        ...automation,
        runs: [slowRun],
        leases: [windowLease("run-slow")],
      });
    });

    expect(
      await screen.findByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeTruthy();
    expect(screen.getByText(/已按 run id 补拉/)).toBeTruthy();
    expect(
      screen.getByText(
        /以下窗口外保留租约的 Run 补拉失败，状态未确认，请稍后刷新重试：run-failing。/,
      ),
    ).toBeTruthy();
    expect(
      screen.getAllByText("run-duplicate", { selector: "strong" }),
    ).toHaveLength(1);
    expect(screen.getByText("run-slow", { selector: "strong" })).toBeTruthy();
    expect(
      screen.queryByText("run-failing", { selector: "strong" }),
    ).toBeNull();
    expect(screen.getAllByText("保留租约告警")).toHaveLength(2);
  });

  it("drops a window-lease lookup that resolves after a newer snapshot", async () => {
    const staleRun = {
      ...automation.runs[0],
      id: "run-stale",
      issueId: "issue-run-stale",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    };
    let resolveStale!: (value: BotCommsSnapshot) => void;
    let mainCalls = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId === "run-stale") {
            return new Promise<BotCommsSnapshot>((resolve) => {
              resolveStale = resolve;
            });
          }
          mainCalls += 1;
          return Promise.resolve({
            ...automation,
            runs: [{ ...automation.runs[0], id: "run-recent" }],
            leases: mainCalls === 1 ? [windowLease("run-stale")] : [],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    await waitFor(() => expect(mainCalls).toBe(1));
    expect(await screen.findByText(/MAX_LOOPS/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    await act(async () => {
      resolveStale({ ...automation, runs: [staleRun], leases: [] });
    });

    expect(
      screen.queryByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeNull();
    expect(screen.queryByText("run-stale", { selector: "strong" })).toBeNull();
    expect(screen.queryByText("保留租约告警")).toBeNull();
  });

  it("caps window-lease lookups per reload and reports omitted leases", async () => {
    const lookups: string[] = [];
    const leases = Array.from({ length: 23 }, (_, index) =>
      windowLease(`run-capped-${String(index).padStart(2, "0")}`),
    );
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId) {
            lookups.push(query.runId);
            return Promise.resolve({ ...automation, runs: [], leases: [] });
          }
          return Promise.resolve({
            ...automation,
            runs: [],
            runsTruncated: true,
            leases,
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(/超过单次补拉上限 20 条，未补拉/),
    ).toBeTruthy();
    expect(lookups).toHaveLength(20);
    expect(lookups[0]).toBe("run-capped-00");
    expect(lookups[19]).toBe("run-capped-19");
    expect(lookups).not.toContain("run-capped-20");
  });

  it("clears a stale window-lease hint when the next snapshot no longer reports its run as orphaned", async () => {
    const staleRun = {
      ...automation.runs[0],
      id: "run-stale-hint",
      issueId: "issue-run-stale-hint",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    };
    const nextRun = {
      ...staleRun,
      id: "run-next-orphan",
      issueId: "issue-run-next-orphan",
    };
    let mainCalls = 0;
    let resolveNextLookup!: (value: BotCommsSnapshot) => void;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId === "run-stale-hint") {
            return Promise.resolve({
              ...automation,
              runs: [staleRun],
              leases: [windowLease("run-stale-hint")],
            });
          }
          if (query.runId === "run-next-orphan") {
            return new Promise<BotCommsSnapshot>((resolve) => {
              resolveNextLookup = resolve;
            });
          }
          mainCalls += 1;
          if (mainCalls === 1) {
            return Promise.resolve({
              ...automation,
              runs: [{ ...automation.runs[0], id: "run-recent" }],
              runsTruncated: true,
              leases: [windowLease("run-stale-hint")],
            });
          }
          return Promise.resolve({
            ...automation,
            runs: [{ ...automation.runs[0], id: "run-recent" }],
            runsTruncated: true,
            leases: [windowLease("run-next-orphan")],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
    ).toBeTruthy();
    expect(
      screen.getByText("run-stale-hint", { selector: "strong" }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    // The new snapshot only reports run-next-orphan: the stale hint must go as
    // soon as it is applied, without waiting for the new lookup to resolve.
    await waitFor(() =>
      expect(
        screen.queryByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
      ).toBeNull(),
    );
    expect(
      screen.queryByText("run-stale-hint", { selector: "strong" }),
    ).toBeNull();
    expect(resolveNextLookup).toBeTypeOf("function");

    await act(async () => {
      resolveNextLookup({
        ...automation,
        runs: [nextRun],
        leases: [windowLease("run-next-orphan")],
      });
    });
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-next-orphan/,
      ),
    ).toBeTruthy();
    expect(
      screen.getByText("run-next-orphan", { selector: "strong" }),
    ).toBeTruthy();
  });

  it("clears the stale hint when the orphaned run set only partially overlaps the previous one", async () => {
    const orphanRun = (id: string) => ({
      ...automation.runs[0],
      id,
      issueId: `issue-${id}`,
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    });
    const runA = orphanRun("run-partial-a");
    const runB = orphanRun("run-partial-b");
    const runC = orphanRun("run-partial-c");
    let mainCalls = 0;
    let deferLookups = false;
    const pendingLookups = new Map<string, (value: BotCommsSnapshot) => void>();
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          const runId = query.runId;
          if (runId && deferLookups) {
            return new Promise<BotCommsSnapshot>((resolve) => {
              pendingLookups.set(runId, resolve);
            });
          }
          if (runId === "run-partial-a" || runId === "run-partial-b") {
            const run = runId === "run-partial-a" ? runA : runB;
            return Promise.resolve({
              ...automation,
              runs: [run],
              leases: [windowLease(run.id)],
            });
          }
          if (runId === "run-partial-c") {
            return Promise.resolve({
              ...automation,
              runs: [runC],
              leases: [windowLease("run-partial-c")],
            });
          }
          mainCalls += 1;
          const leases =
            mainCalls === 1
              ? [windowLease("run-partial-a"), windowLease("run-partial-b")]
              : [windowLease("run-partial-a"), windowLease("run-partial-c")];
          return Promise.resolve({
            ...automation,
            runs: [{ ...automation.runs[0], id: "run-recent" }],
            runsTruncated: true,
            leases,
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-partial-a、run-partial-b/,
      ),
    ).toBeTruthy();

    deferLookups = true;
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    // The next snapshot reports {run-partial-a, run-partial-c}: run-partial-b
    // is no longer orphaned, so the {a, b} hint is stale as soon as the
    // snapshot lands, even though run-partial-a is still orphaned.
    await waitFor(() =>
      expect(
        screen.queryByText(/最近 200 条运行之外仍有保留租约的暂停运行/),
      ).toBeNull(),
    );
    expect(
      screen.queryByText("run-partial-b", { selector: "strong" }),
    ).toBeNull();
    expect(pendingLookups.has("run-partial-a")).toBe(true);
    expect(pendingLookups.has("run-partial-c")).toBe(true);
    expect(pendingLookups.has("run-partial-b")).toBe(false);

    await act(async () => {
      pendingLookups.get("run-partial-a")!({
        ...automation,
        runs: [runA],
        leases: [windowLease("run-partial-a")],
      });
      pendingLookups.get("run-partial-c")!({
        ...automation,
        runs: [runC],
        leases: [windowLease("run-partial-c")],
      });
    });
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-partial-a、run-partial-c/,
      ),
    ).toBeTruthy();
  });

  it("clears the stale hint when the omitted orphan count changes", async () => {
    let mainCalls = 0;
    let orphanCount = 23;
    const pendingLookups: Array<() => void> = [];
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId) {
            if (mainCalls >= 2) {
              return new Promise<BotCommsSnapshot>((resolve) => {
                pendingLookups.push(() =>
                  resolve({ ...automation, runs: [], leases: [] }),
                );
              });
            }
            return Promise.resolve({ ...automation, runs: [], leases: [] });
          }
          mainCalls += 1;
          return Promise.resolve({
            ...automation,
            runs: [],
            runsTruncated: true,
            leases: Array.from({ length: orphanCount }, (_, index) =>
              windowLease(`run-omitted-${String(index).padStart(2, "0")}`),
            ),
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(/另有 3 条窗口外保留租约的 Run/),
    ).toBeTruthy();

    // One fewer orphan: the first 20 looked-up run ids are unchanged, but the
    // omitted count drops from 3 to 1, so the old "另有 3 条" hint is wrong.
    orphanCount = 21;
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    await waitFor(() =>
      expect(screen.queryByText(/另有 3 条窗口外保留租约的 Run/)).toBeNull(),
    );
    expect(pendingLookups.length).toBeGreaterThan(0);

    await act(async () => {
      for (const resolve of pendingLookups) resolve();
    });
    expect(
      await screen.findByText(/另有 1 条窗口外保留租约的 Run/),
    ).toBeTruthy();
  });

  it("keeps the window-lease hint when a late snapshot has an older revision", async () => {
    const staleRun = {
      ...automation.runs[0],
      id: "run-hinted",
      issueId: "issue-run-hinted",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    };
    const recentRun = {
      ...automation.runs[0],
      id: "run-recent",
      issueId: "issue-run-recent",
      pauseReason: "MAX_LOOPS" as const,
    };
    let mainCalls = 0;
    let boardCalls = 0;
    let lateLookupCalls = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "board_snapshot") {
          boardCalls += 1;
          // The second response is the older snapshot: a lower revision and
          // an outdated task title that must not replace the newer one.
          return Promise.resolve({
            ...board,
            revision: boardCalls === 2 ? 4 : boardCalls === 3 ? 6 : 5,
            tasks: [
              {
                ...board.tasks[0],
                title: boardCalls === 2 ? "过期快照" : "最新快照",
              },
            ],
          });
        }
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId === "run-hinted") {
            return Promise.resolve({
              ...automation,
              revision: 5,
              runs: [staleRun],
              leases: [windowLease("run-hinted")],
            });
          }
          if (query.runId === "run-late-orphan") {
            lateLookupCalls += 1;
            return Promise.resolve({
              ...automation,
              revision: 4,
              runs: [],
              leases: [],
            });
          }
          mainCalls += 1;
          if (mainCalls === 1) {
            return Promise.resolve({
              ...automation,
              revision: 5,
              runs: [recentRun],
              runsTruncated: true,
              leases: [windowLease("run-hinted")],
            });
          }
          if (mainCalls === 2) {
            // A late response from an older snapshot: lower board and
            // automation revisions and a different orphaned run. If its
            // window-lease cleanup ran anyway it would wipe the live hint.
            return Promise.resolve({
              ...automation,
              revision: 4,
              runs: [recentRun],
              runsTruncated: true,
              leases: [windowLease("run-late-orphan")],
            });
          }
          // A genuinely newer snapshot still owns the cleanup path.
          return Promise.resolve({
            ...automation,
            revision: 6,
            runs: [recentRun],
            runsTruncated: true,
            leases: [],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-hinted/,
      ),
    ).toBeTruthy();
    expect(screen.getByText("保留租约告警")).toBeTruthy();
    expect(screen.getByText("最新快照")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    await act(async () => {
      await Promise.resolve();
    });
    // The stale response is ignored as a whole: the newer snapshot and the
    // hint matching its orphan set stay on screen, while the stale orphan
    // list never starts a lookup or clears the hint refs.
    expect(screen.getByText("最新快照")).toBeTruthy();
    expect(screen.queryByText("过期快照")).toBeNull();
    expect(screen.getByText("保留租约告警")).toBeTruthy();
    expect(screen.getByText("run-hinted", { selector: "strong" })).toBeTruthy();
    expect(lateLookupCalls).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(3));
    // A fresh snapshot with no orphaned leases clears the hint again.
    await waitFor(() => expect(screen.queryByText("保留租约告警")).toBeNull());
  });

  it("clears and rebuilds the window-lease hint from fresh automation even when the board part is stale", async () => {
    const staleRun = {
      ...automation.runs[0],
      id: "run-hinted",
      issueId: "issue-run-hinted",
      status: "PAUSED" as const,
      pauseReason: "WORKER_TERMINATION_FAILED",
    };
    const otherRun = {
      ...staleRun,
      id: "run-other",
      issueId: "issue-run-other",
    };
    const recentRun = {
      ...automation.runs[0],
      id: "run-recent",
      issueId: "issue-run-recent",
      pauseReason: "MAX_LOOPS" as const,
    };
    let mainCalls = 0;
    let boardCalls = 0;
    let otherLookupCalls = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "board_snapshot") {
          boardCalls += 1;
          // Every board response after the first is older than the state on
          // screen; only the automation half of those snapshots is fresh.
          return Promise.resolve({
            ...board,
            revision: boardCalls === 1 ? 5 : 4,
            tasks: [
              {
                ...board.tasks[0],
                title: boardCalls === 1 ? "最新快照" : "过期快照",
              },
            ],
          });
        }
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (query.runId === "run-hinted") {
            return Promise.resolve({
              ...automation,
              revision: 5,
              runs: [staleRun],
              leases: [windowLease("run-hinted")],
            });
          }
          if (query.runId === "run-other") {
            otherLookupCalls += 1;
            return Promise.resolve({
              ...automation,
              revision: 7,
              runs: [otherRun],
              leases: [windowLease("run-other")],
            });
          }
          mainCalls += 1;
          if (mainCalls === 1) {
            return Promise.resolve({
              ...automation,
              revision: 5,
              runs: [recentRun],
              runsTruncated: true,
              leases: [windowLease("run-hinted")],
            });
          }
          if (mainCalls === 2) {
            // Fresh automation (revision 6) with no orphaned leases: the hint
            // belongs to the automation state, so it must be cleared even
            // though the board half of this response is stale.
            return Promise.resolve({
              ...automation,
              revision: 6,
              runs: [recentRun],
              runsTruncated: true,
              leases: [],
            });
          }
          // Fresh automation (revision 7) reporting a different orphaned run:
          // the lookup must start even though the board is stale again.
          return Promise.resolve({
            ...automation,
            revision: 7,
            runs: [recentRun],
            runsTruncated: true,
            leases: [windowLease("run-other")],
          });
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-hinted/,
      ),
    ).toBeTruthy();
    expect(screen.getByText("保留租约告警")).toBeTruthy();
    expect(screen.getByText("最新快照")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(2));
    await waitFor(() => expect(screen.queryByText("保留租约告警")).toBeNull());
    // The stale board half was ignored, but the fresh automation half still
    // owned the hint cleanup.
    expect(screen.getByText("最新快照")).toBeTruthy();
    expect(screen.queryByText("过期快照")).toBeNull();
    expect(screen.queryByText("run-hinted", { selector: "strong" })).toBeNull();
    expect(otherLookupCalls).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(mainCalls).toBe(3));
    // The fresh automation half also owns the reconcile lookup for its own
    // orphaned run.
    expect(
      await screen.findByText(
        /最近 200 条运行之外仍有保留租约的暂停运行：run-other/,
      ),
    ).toBeTruthy();
    expect(otherLookupCalls).toBe(1);
    expect(screen.getByText("最新快照")).toBeTruthy();
    expect(screen.queryByText("过期快照")).toBeNull();
  });

  it("keeps an in-flight load current and runs a queued refresh after it", async () => {
    const firstBoard: BoardSnapshot = {
      ...board,
      revision: 5,
      tasks: [{ ...board.tasks[0], title: "第一次快照" }],
    };
    const secondBoard: BoardSnapshot = {
      ...board,
      revision: 6,
      tasks: [{ ...board.tasks[0], title: "第二次快照" }],
    };
    const boardResolvers: Array<(value: BoardSnapshot) => void> = [];
    const commsResolvers: Array<(value: BotCommsSnapshot) => void> = [];
    let boardCalls = 0;
    let mainCommsCalls = 0;
    const original = mocks.invoke.getMockImplementation();
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "board_snapshot") {
          boardCalls += 1;
          return new Promise<BoardSnapshot>((resolve) => {
            boardResolvers.push(resolve);
          });
        }
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { runId?: string };
          if (!query.runId) {
            mainCommsCalls += 1;
            return new Promise<BotCommsSnapshot>((resolve) => {
              commsResolvers.push(resolve);
            });
          }
        }
        return original?.(command, args) ?? Promise.resolve(null);
      },
    );
    render(<WorkflowWorkspace onOpenWorktreeReview={vi.fn()} />);
    await waitFor(() => expect(boardCalls).toBe(1));
    expect(mainCommsCalls).toBe(1);
    await waitFor(() =>
      expect(listeners["board:changed"]?.length ?? 0).toBeGreaterThan(0),
    );

    // Refresh arrives while the first load is still waiting on its snapshot.
    // The debounce is driven by fake timers so no wall-clock wait is needed
    // to prove the refresh stays queued behind the in-flight request.
    vi.useFakeTimers();
    try {
      await act(async () => {
        for (const handler of listeners["board:changed"] ?? []) {
          handler({ payload: { revision: 6, resync: false } });
        }
        await vi.advanceTimersByTimeAsync(60);
      });
    } finally {
      vi.useRealTimers();
    }

    // The request that was already in flight was not superseded or duplicated;
    // the refresh is queued behind it.
    expect(boardCalls).toBe(1);
    expect(mainCommsCalls).toBe(1);

    await act(async () => {
      commsResolvers[0]({ ...automation, revision: 5 });
      boardResolvers[0](firstBoard);
    });

    expect(await screen.findByText("第一次快照")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();

    // The queued refresh now issues its own request and converges to it.
    await waitFor(() => expect(boardCalls).toBe(2));
    expect(mainCommsCalls).toBe(2);
    await act(async () => {
      commsResolvers[1]({ ...automation, revision: 6 });
      boardResolvers[1](secondBoard);
    });
    expect(await screen.findByText("第二次快照")).toBeTruthy();
    expect(boardCalls).toBe(2);
    expect(mainCommsCalls).toBe(2);
  });
});
