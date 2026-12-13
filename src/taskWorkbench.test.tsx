// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import TaskWorkbench, {
  BoardRecord,
  PlanForm,
  QueueList,
  QueueRegistration,
  SavedDiscussion,
  TaskCard,
} from "./TaskWorkbench";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import {
  acceptSnapshot,
  actionsBlocked,
  emptyPlan,
  latestAttempts,
  phaseMessages,
  requestOrder,
  planProblem,
  selectedProject,
  type AttemptEvent,
  type WorkbenchView,
} from "./workbenchState";

function view(): WorkbenchView {
  return {
    ledger: {
      revision: 5,
      generation: 1,
      active: {
        taskId: "task-1",
        projectId: "/project",
        phase: "waitingInput",
        recoveryRequired: false,
      },
    },
    document: {
      revision: 4,
      plan: {
        taskId: "task-1",
        generation: 1,
        projectId: "/project",
        goal: "核对 SQL 草稿",
        owner: "数据工程师",
        scope: "仅本地分析",
        outputDir: "/project/reports",
        steps: [
          { id: "worker", title: "执行", assignee: "执行 Agent" },
          { id: "reviewer", title: "独立验收", assignee: "验收 Agent" },
        ],
      },
      events: [],
      artifacts: [
        {
          id: "artifact-1",
          relativePath: "model.sql",
          sha256: "abc123",
          bytes: 18,
          version: 1,
          label: "SQL 草稿",
        },
      ],
    },
  };
}
const start: AttemptEvent = {
  id: "1:2:0:start",
  sequence: 4,
  attemptId: "1:2:0",
  stepId: "worker",
  state: "running",
  summary: "开始",
};
const end: AttemptEvent = {
  ...start,
  id: "1:2:0:result",
  sequence: 5,
  state: "reported",
  summary: "结果已提交",
};
afterEach(() => {
  cleanup();
  invoke.mockReset();
});

const callbacks = {
  onReference: () => {},
  onPreview: () => {},
  onCancel: () => {},
  onRecover: () => {},
  onResumeAfterRecovery: () => {},
  onRefresh: () => {},
  currentSession: null,
  onAssociateSession: () => {},
  onReassociateSession: () => {},
  onDispatch: () => {},
  onStop: () => {},
};

describe("task workbench", () => {
  it("lists each saved graph node's latest record", () => {
    const current = view();
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "" },
        { id: "bot-1", name: "汇总 Bot", role: "自定义", cli: "" },
        { id: "reviewer", name: "审查 Bot", role: "Reviewer", cli: "" },
      ],
      edges: [
        { from: "bot-1", to: "worker" },
        { from: "worker", to: "reviewer" },
      ],
      mode: "serial",
    };
    current.document!.events = [
      {
        id: "1:1:0:result",
        sequence: 2,
        attemptId: "1:1:0",
        stepId: "bot-1",
        state: "unknown",
        summary: "结果待核实：Process(NonZero)",
      },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("工作流节点");
    expect(html).toContain("汇总 Bot");
    expect(html).toContain("结果待核实");
    expect(html).toContain("尚未开始");
  });

  it("shows the saved squad on the reopened board", async () => {
    const current = view();
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "claude" },
        { id: "reviewer", name: "审查 Bot", role: "Reviewer", cli: "claude" },
      ],
      edges: [{ from: "worker", to: "reviewer" }],
      mode: "serial",
      squad: { name: "本机核对小队", members: ["worker", "reviewer"] },
    };
    invoke.mockImplementation(async () => current);
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    expect(await screen.findByText(/本机小队 本机核对小队/)).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "小队名称" })).toHaveProperty(
      "value",
      "本机核对小队",
    );
    expect(screen.queryByText("证据已绑定")).toBeNull();
  });

  it("shows the saved scope on the reopened board", async () => {
    const current = view();
    current.document!.plan.scope = "修订范围不派发";
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "claude" },
      ],
      edges: [],
      mode: "serial",
    };
    invoke.mockImplementation(async () => current);
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    const scope = await screen.findByLabelText("画布上的任务范围");
    expect(scope.textContent).toContain("修订范围不派发");
    expect(scope.textContent).toContain("一次只执行一个");
    expect(scope.textContent).not.toContain("固定执行 Worker");
  });

  it("shows the stored phase on the reopened board", async () => {
    const current = view();
    current.ledger.active!.phase = "recoveredReserved";
    invoke.mockImplementation(async (command: string) => {
      if (command === "workbench_snapshot") return current;
      return current;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    expect((await screen.findByLabelText("画布上的任务状态")).textContent).toBe(
      "已接回任务 · 未开始执行",
    );
    expect(screen.queryByText("证据已绑定")).toBeNull();
  });

  it("shows a stored paused run on the reopened board", async () => {
    const current = view();
    current.document!.automation = {
      scheduleId: "sched-1",
      name: "暂停核对",
      enabled: false,
    };
    invoke.mockImplementation(async (command: string) => {
      if (command === "scheduled_tasks_snapshot") {
        return [
          [
            {
              id: "sched-1",
              name: "暂停核对",
              projectPath: "/project",
              toolId: "claude",
              model: null,
              prompt: "",
              timeoutMinutes: 5,
              enabled: false,
              nextRunAtMs: 0,
              runs: [
                {
                  startedAtMs: 1,
                  finishedAtMs: 2,
                  status: "成功",
                  exitCode: 0,
                  output: "fixture-cli: session holder, not Claude Code",
                },
              ],
            },
          ],
          null,
        ];
      }
      if (command === "workbench_snapshot") return current;
      return current;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    expect(await screen.findByText(/已有运行记录。共 1 次。/)).toBeTruthy();
    expect(screen.getByText(/状态：成功。退出码：0。/)).toBeTruthy();
    expect(
      screen.getByText(/fixture-cli: session holder, not Claude Code/),
    ).toBeTruthy();
    expect(screen.getByText(/定时仍是关闭的。/)).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "在画布手动跑一次" }),
    ).toBeTruthy();
    expect(screen.queryByText("证据已绑定")).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith(
      "run_bound_task_automation",
      expect.anything(),
    );
  });

  it("shows a failed stored run without binding an evidence gate", async () => {
    const current = view();
    current.document!.automation = {
      scheduleId: "sched-1",
      name: "暂停核对",
      enabled: false,
    };
    invoke.mockImplementation(async (command: string) => {
      if (command === "scheduled_tasks_snapshot") {
        return [
          [
            {
              id: "sched-1",
              name: "暂停核对",
              projectPath: "/project",
              toolId: "claude",
              model: null,
              prompt: "",
              timeoutMinutes: 5,
              enabled: false,
              nextRunAtMs: 0,
              runs: [
                {
                  startedAtMs: 1,
                  finishedAtMs: 2,
                  status: "失败",
                  exitCode: null,
                  output: "未安装",
                },
              ],
            },
          ],
          null,
        ];
      }
      if (command === "workbench_snapshot") return current;
      return current;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    expect(
      await screen.findByText(/状态：失败。退出码：没有。输出：未安装。/),
    ).toBeTruthy();
    expect(screen.getByText(/定时仍是关闭的。/)).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "在画布手动跑一次" }),
    ).toBeTruthy();
    expect(screen.queryByText("证据已绑定")).toBeNull();
  });

  it("runs the paused automation once from the board without enabling it", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    stale.document!.automation = {
      scheduleId: "sched-1",
      name: "暂停核对",
      enabled: false,
    };
    const fresh = view();
    fresh.ledger.revision = 8;
    fresh.document!.automation = stale.document!.automation;
    let ran = false;
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "run_bound_task_automation") {
        ran = true;
        return fresh;
      }
      if (command === "scheduled_tasks_snapshot") {
        return [
          [
            {
              id: "sched-1",
              name: "暂停核对",
              projectPath: "/project",
              toolId: "claude",
              model: null,
              prompt: "",
              timeoutMinutes: 5,
              enabled: false,
              nextRunAtMs: 0,
              runs: ran
                ? [
                    {
                      startedAtMs: 1,
                      finishedAtMs: 2,
                      status: "成功",
                      exitCode: 0,
                      output: "fixture-cli: session holder, not Claude Code",
                    },
                  ]
                : [],
            },
          ],
          null,
        ];
      }
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    const runOnce = await screen.findByRole("button", {
      name: "在画布手动跑一次",
    });
    await act(async () => {
      fireEvent.click(runOnce);
    });
    expect(invoke).toHaveBeenCalledWith(
      "run_bound_task_automation",
      expect.objectContaining({
        taskId: "task-1",
        generation: 1,
        expectedRevision: 8,
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "run_bound_task_automation",
      expect.objectContaining({ expectedRevision: 5 }),
    );
    expect(
      await screen.findByText(/定时仍是关闭的。状态：成功。/),
    ).toBeTruthy();
    expect(
      screen.getAllByText(/fixture-cli: session holder, not Claude Code/)
        .length,
    ).toBeGreaterThan(0);
    expect(screen.queryByText("证据已绑定")).toBeNull();
  });

  it("stops watching from the board with the revision read at that moment", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    stale.document!.watch = { watching: true };
    const fresh = view();
    fresh.ledger.revision = 8;
    fresh.document!.watch = { watching: true };
    const stopped = view();
    stopped.ledger.revision = 9;
    stopped.document!.watch = null;
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "set_task_watch") return stopped;
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    const stopWatch = await screen.findByRole("button", {
      name: "在画布停止留意",
    });
    await act(async () => {
      fireEvent.click(stopWatch);
    });
    expect(invoke).toHaveBeenCalledWith(
      "set_task_watch",
      expect.objectContaining({
        taskId: "task-1",
        generation: 1,
        expectedRevision: 8,
        enabled: false,
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "set_task_watch",
      expect.objectContaining({ expectedRevision: 5 }),
    );
    expect(
      screen.getByText("已停止留意。没有启动执行，也没有生成证据闸门。"),
    ).toBeTruthy();
  });

  it("starts watching again from the board after it was stopped", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    stale.document!.watch = { watching: true };
    const fresh = view();
    fresh.ledger.revision = 8;
    fresh.document!.watch = { watching: true };
    const stopped = view();
    stopped.ledger.revision = 9;
    stopped.document!.watch = null;
    const watchedAgain = view();
    watchedAgain.ledger.revision = 10;
    watchedAgain.document!.watch = { watching: true };
    let snapshots = 0;
    let latest = fresh;
    invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === "set_task_watch") {
        const enabled = (args as { enabled?: boolean } | undefined)?.enabled;
        latest = enabled ? watchedAgain : stopped;
        return latest;
      }
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : latest;
      }
      return latest;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    const stopWatch = await screen.findByRole("button", {
      name: "在画布停止留意",
    });
    await act(async () => {
      fireEvent.click(stopWatch);
    });
    const watchAgain = await screen.findByRole("button", {
      name: "在画布留意这项任务",
    });
    await act(async () => {
      fireEvent.click(watchAgain);
    });
    expect(invoke).toHaveBeenCalledWith(
      "set_task_watch",
      expect.objectContaining({
        expectedRevision: 9,
        enabled: true,
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "set_task_watch",
      expect.objectContaining({ expectedRevision: 5, enabled: true }),
    );
    expect(
      screen.getByText("已开始留意这项任务。留意不会启动执行。"),
    ).toBeTruthy();
    expect(screen.getByText(/正在留意这项任务/)).toBeTruthy();
    expect(screen.queryByText("证据已绑定")).toBeNull();
  });

  it("writes a board note with the revision read at save time", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    stale.document!.watch = { watching: true };
    const fresh = view();
    fresh.ledger.revision = 9;
    fresh.document!.notes = [
      {
        id: "note-3",
        author: "数据工程师",
        body: "画布上补的一句",
        replies: [],
      },
    ];
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "add_task_note") return fresh;
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    expect(
      await screen.findByText(
        "正在留意这项任务。留意不会启动执行，也不会生成证据闸门。",
      ),
    ).toBeTruthy();
    expect(await screen.findByLabelText("画布上的证据")).toHaveProperty(
      "textContent",
      "尚未生成证据闸门",
    );
    fireEvent.change(await screen.findByRole("textbox", { name: "补充留言" }), {
      target: { value: "画布上补的一句" },
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "记到这项任务" }));
    });
    expect(invoke).toHaveBeenCalledWith(
      "add_task_note",
      expect.objectContaining({
        taskId: "task-1",
        generation: 1,
        expectedRevision: 9,
        body: "画布上补的一句",
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "add_task_note",
      expect.objectContaining({ expectedRevision: 5 }),
    );
  });

  it("saves a board note while a focus refresh is still reading", async () => {
    const base = view();
    base.ledger.revision = 4;
    const saved = view();
    saved.ledger.revision = 5;
    saved.document!.notes = [
      {
        id: "note-1",
        author: "数据工程师",
        body: "这条留言写在重新打开前的画布上",
        replies: [],
      },
    ];
    let snapshots = 0;
    const pending = {
      release: () => {},
    };
    invoke.mockImplementation(async (command: string) => {
      if (command === "add_task_note") return saved;
      if (command === "workbench_snapshot") {
        snapshots += 1;
        if (snapshots === 1) return base;
        if (snapshots === 2) {
          return new Promise((resolve) => {
            pending.release = () => resolve(base);
          });
        }
        return saved;
      }
      return saved;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    fireEvent.change(await screen.findByRole("textbox", { name: "补充留言" }), {
      target: { value: "这条留言写在重新打开前的画布上" },
    });
    window.dispatchEvent(new Event("focus"));
    await act(async () => {
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "记到这项任务" }));
    });
    expect(invoke).toHaveBeenCalledWith(
      "add_task_note",
      expect.objectContaining({
        expectedRevision: 5,
        body: "这条留言写在重新打开前的画布上",
      }),
    );
    pending.release();
  });

  it("replies on the board with the revision read at save time", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    stale.document!.notes = [
      {
        id: "note-1",
        author: "数据工程师",
        body: "这条留言只属于当前任务",
        replies: [],
      },
    ];
    const fresh = view();
    fresh.ledger.revision = 12;
    fresh.document!.notes = [
      {
        id: "note-1",
        author: "数据工程师",
        body: "这条留言只属于当前任务",
        replies: [
          {
            id: "note-1-reply-2",
            author: "数据工程师",
            body: "这条回复写在重新打开后的画布上",
          },
        ],
      },
    ];
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "add_task_note_reply") return fresh;
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "在画布回复note-1" }),
    );
    fireEvent.change(screen.getByRole("textbox", { name: "回复note-1" }), {
      target: { value: "这条回复写在重新打开后的画布上" },
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "记上这条回复" }));
    });
    expect(invoke).toHaveBeenCalledWith(
      "add_task_note_reply",
      expect.objectContaining({
        taskId: "task-1",
        generation: 1,
        expectedRevision: 12,
        noteId: "note-1",
        body: "这条回复写在重新打开后的画布上",
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "add_task_note_reply",
      expect.objectContaining({ expectedRevision: 5 }),
    );
  });

  it("shows the saved discussion on the task board", () => {
    const html = renderToStaticMarkup(
      <SavedDiscussion
        notes={[
          {
            id: "note-1",
            author: "主 Agent",
            body: "这条留言只属于当前任务",
            replies: [
              {
                id: "note-1-reply-1",
                author: "主 Agent",
                body: "这条回复挂在同一条留言下",
              },
            ],
          },
        ]}
      />,
    );
    expect(html).toContain("这条留言只属于当前任务");
    expect(html).toContain("这条回复挂在同一条留言下");
    expect(html).not.toContain("耗时");
    expect(html).not.toContain("费用");
  });

  it("opens a saved file from the board with the revision read at that moment", async () => {
    const stale = view();
    stale.ledger.revision = 5;
    const fresh = view();
    fresh.ledger.revision = 14;
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "preview_task_artifact") {
        return {
          id: "artifact-1",
          sha256: "abc123",
          content: "这条交付只属于当前任务\n",
        };
      }
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    const openFile = await screen.findByRole("button", {
      name: "在画布查看SQL 草稿",
    });
    await act(async () => {
      fireEvent.click(openFile);
    });
    expect(invoke).toHaveBeenCalledWith(
      "preview_task_artifact",
      expect.objectContaining({
        taskId: "task-1",
        generation: 1,
        expectedRevision: 14,
        artifactId: "artifact-1",
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "preview_task_artifact",
      expect.objectContaining({ expectedRevision: 5 }),
    );
    expect(
      (await screen.findByLabelText("画布上的文件内容")).textContent,
    ).toContain("这条交付只属于当前任务");
  });

  it("cancels a queued item from the board with the revision read at save time", async () => {
    const queued = {
      position: 1,
      state: "queued",
      taskId: "task-2",
      requestId: "request-2",
      summary: "下一项只登记不执行",
    };
    const stale = view();
    stale.ledger.revision = 5;
    stale.queue = [queued];
    const fresh = view();
    fresh.ledger.revision = 11;
    fresh.queue = [queued];
    const cleared = view();
    cleared.ledger.revision = 12;
    cleared.queue = [];
    let snapshots = 0;
    invoke.mockImplementation(async (command: string) => {
      if (command === "cancel_queued_workbench_task") return cleared;
      if (command === "workbench_snapshot") {
        snapshots += 1;
        return snapshots === 1 ? stale : fresh;
      }
      return fresh;
    });
    render(
      <TaskWorkbench
        onOpenBoardCard={() => {}}
        projects={[]}
        projectBusy={false}
        projectError={null}
        draft={emptyPlan()}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onRefreshProjects={() => {}}
        currentSession={null}
      />,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "取消这项排队" }),
    );
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "确认取消这项排队" }));
    });
    expect(invoke).toHaveBeenCalledWith(
      "cancel_queued_workbench_task",
      expect.objectContaining({
        taskId: "task-2",
        requestId: "request-2",
        expectedRevision: 11,
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "cancel_queued_workbench_task",
      expect.objectContaining({ expectedRevision: 5 }),
    );
    expect(
      screen.getByText("已取消排队，任务文档和历史记录仍然保留。"),
    ).toBeTruthy();
  });

  it("opens a saved board record without inventing tool steps", () => {
    const filed: string[] = [];
    render(
      <BoardRecord
        nodes={[{ id: "bot-1", name: "汇总 Bot" }]}
        events={[
          {
            id: "1:1:1:start",
            sequence: 1,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "running",
            summary: "已记录工作流节点执行意图",
            processIdentity: {
              pid: 42,
              executable: "claude.exe",
              startToken: "token-1",
            },
          },
          {
            id: "1:1:1:result",
            sequence: 2,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "reported",
            summary: "汇总已提交",
            stop: {
              requested: false,
              confirmed: true,
              reason: "进程正常退出，工作流节点完成。",
            },
          },
        ]}
        onFileResult={(body) => filed.push(body)}
      />,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "查看汇总 Bot的已保存记录" }),
    );
    const opened = screen.getByLabelText("画布上的本次记录").textContent ?? "";
    expect(opened).toContain("记录的结果：汇总已提交");
    expect(opened).toContain("启动进程：claude.exe");
    expect(opened).not.toContain("这次启动的是检查夹具，不是模型成功。");
    expect(opened).toContain("停止记录：没有请求停止");
    expect(opened).toContain("这次记录没有工具级步骤、耗时或费用。");
    expect(opened).not.toContain("耗时：");
    fireEvent.click(
      screen.getByRole("button", { name: "把汇总 Bot的结果记进留言" }),
    );
    expect(filed).toEqual(["已保存结果 汇总 Bot：汇总已提交"]);
  });

  it("shows a duration only when both recorded times are stored", () => {
    render(
      <BoardRecord
        nodes={[{ id: "bot-1", name: "汇总 Bot" }]}
        events={[
          {
            id: "1:1:1:start",
            sequence: 1,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "running",
            summary: "已记录工作流节点执行意图",
            startedAtMs: 1_000,
          },
          {
            id: "1:1:1:result",
            sequence: 2,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "reported",
            summary: "汇总已提交",
            startedAtMs: 1_000,
            finishedAtMs: 3_500,
          },
        ]}
      />,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "查看汇总 Bot的已保存记录" }),
    );
    const opened = screen.getByLabelText("画布上的本次记录").textContent ?? "";
    expect(opened).toContain("没有工具级步骤或费用");
    expect(opened).toContain("已记录耗时 2500 毫秒");
    expect(opened).not.toContain("费用：");
    expect(opened).not.toContain("工具步骤：");
  });

  it("labels a stored fixture executable as not a model success", () => {
    render(
      <BoardRecord
        nodes={[{ id: "bot-1", name: "汇总 Bot" }]}
        events={[
          {
            id: "1:1:1:start",
            sequence: 1,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "running",
            summary: "已记录工作流节点执行意图",
            processIdentity: {
              pid: 42,
              executable:
                "D:\\a\\AgentTerm\\AgentTerm\\scripts\\ci-fixture-cli\\claude.exe",
              startToken: "token-1",
            },
          },
          {
            id: "1:1:1:result",
            sequence: 2,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "reported",
            summary: "汇总已提交",
          },
        ]}
      />,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "查看汇总 Bot的已保存记录" }),
    );
    const opened = screen.getByLabelText("画布上的本次记录").textContent ?? "";
    expect(opened).toContain("这次启动的是检查夹具，不是模型成功。");
    expect(opened).not.toContain("模型已成功");
  });

  it("filters the saved board order by stored text", () => {
    const events = [
      {
        id: "1:1:1:start",
        sequence: 3,
        attemptId: "1:1:1",
        stepId: "bot-1",
        state: "running" as const,
        summary: "已记录工作流节点执行意图",
      },
      {
        id: "1:1:1:result",
        sequence: 4,
        attemptId: "1:1:1",
        stepId: "bot-1",
        state: "reported" as const,
        summary: "汇总已提交",
      },
      {
        id: "1:1:0:start",
        sequence: 1,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "running" as const,
        summary: "已记录工作流节点执行意图，上游已报告：bot-1",
      },
      {
        id: "1:1:0:result",
        sequence: 2,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "reported" as const,
        summary: "执行已提交",
      },
    ];
    render(
      <BoardRecord
        nodes={[
          { id: "worker", name: "执行 Bot" },
          { id: "bot-1", name: "汇总 Bot" },
        ]}
        events={events}
      />,
    );
    fireEvent.change(
      screen.getByRole("textbox", { name: "搜索已保存的执行记录" }),
      { target: { value: "汇总 Bot" } },
    );
    const filtered =
      screen.getByLabelText("筛选后的执行记录").textContent ?? "";
    expect(filtered).toContain("汇总 Bot");
    expect(filtered).not.toContain("执行 Bot");
    fireEvent.change(
      screen.getByRole("textbox", { name: "搜索已保存的执行记录" }),
      { target: { value: "上游已报告：bot-1" } },
    );
    const byStop = screen.getByLabelText("筛选后的执行记录").textContent ?? "";
    expect(byStop).toContain("执行 Bot");
    expect(byStop).not.toContain("汇总已提交");
    expect(filtered).toContain("记录的开始：已记录工作流节点执行意图");
    expect(filtered).not.toContain("耗时");
  });

  it("shows the saved execution order on the board", () => {
    const html = renderToStaticMarkup(
      <BoardRecord
        nodes={[
          { id: "worker", name: "执行 Bot" },
          { id: "bot-1", name: "汇总 Bot" },
          { id: "reviewer", name: "审查 Bot" },
        ]}
        events={[
          {
            id: "1:1:1:start",
            sequence: 3,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "running",
            summary: "已记录工作流节点执行意图",
          },
          {
            id: "1:1:1:result",
            sequence: 4,
            attemptId: "1:1:1",
            stepId: "bot-1",
            state: "reported",
            summary: "汇总已提交",
          },
          {
            id: "1:1:0:start",
            sequence: 1,
            attemptId: "1:1:0",
            stepId: "worker",
            state: "running",
            summary: "已记录工作流节点执行意图，上游已报告：bot-1",
          },
          {
            id: "1:1:0:result",
            sequence: 2,
            attemptId: "1:1:0",
            stepId: "worker",
            state: "reported",
            summary: "执行已提交",
          },
        ]}
      />,
    );
    const summary = html.indexOf("汇总 Bot");
    const worker = html.indexOf("执行 Bot");
    expect(summary).toBeGreaterThan(-1);
    expect(worker).toBeGreaterThan(summary);
    expect(html).toContain("记录的开始：已记录工作流节点执行意图");
    expect(html).toContain("记录的结果：汇总已提交");
    expect(html).toContain("一次只执行一个");
    const returned = renderToStaticMarkup(
      <BoardRecord
        nodes={[{ id: "reviewer", name: "审查 Bot", role: "Reviewer" }]}
        events={[
          {
            id: "1:2:0:result",
            sequence: 2,
            attemptId: "1:2:0",
            stepId: "reviewer",
            state: "failed",
            summary: "验收不通过",
          },
        ]}
      />,
    );
    expect(returned).toContain("此步骤未通过");
    expect(returned).toContain("验收未通过，已退回");
    expect(returned).not.toContain("证据已绑定");
    expect(html).not.toContain("耗时");
    expect(html).not.toContain("费用");
  });

  it("lists saved reports by the stored upstream ids", () => {
    const current = view();
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "" },
        { id: "bot-1", name: "汇总 Bot", role: "自定义", cli: "" },
        { id: "reviewer", name: "审查 Bot", role: "Reviewer", cli: "" },
      ],
      edges: [
        { from: "bot-1", to: "worker" },
        { from: "worker", to: "reviewer" },
      ],
      mode: "serial",
    };
    current.document!.events = [
      {
        id: "1:1:1:start",
        sequence: 3,
        attemptId: "1:1:1",
        stepId: "bot-1",
        state: "running",
        summary: "已记录工作流节点执行意图",
      },
      {
        id: "1:1:1:result",
        sequence: 4,
        attemptId: "1:1:1",
        stepId: "bot-1",
        state: "reported",
        summary: "汇总已提交",
      },
      {
        id: "1:1:0:start",
        sequence: 1,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "running",
        summary: "已记录工作流节点执行意图，上游已报告：bot-1",
      },
      {
        id: "1:1:0:result",
        sequence: 2,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "reported",
        summary: "执行已提交",
      },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    const section = html.slice(html.indexOf("已保存的上游报告"));
    const summaryAt = section.indexOf("汇总 Bot");
    const workerAt = section.indexOf("执行 Bot");
    expect(summaryAt).toBeGreaterThanOrEqual(0);
    expect(workerAt).toBeGreaterThan(summaryAt);
    expect(section).toContain("上游已报告：bot-1");
    expect(section).toContain("记录的结果：执行已提交");
    expect(section).not.toContain("耗时");
    expect(section).not.toContain("费用");
  });

  it("shows a reviewer rejection as send-back without an evidence gate", () => {
    const current = view();
    current.ledger.active!.phase = "recoveryRequired";
    current.ledger.active!.recoveryRequired = true;
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "" },
        { id: "reviewer", name: "审查 Bot", role: "Reviewer", cli: "" },
      ],
      edges: [{ from: "worker", to: "reviewer" }],
      mode: "serial",
    };
    current.document!.events = [
      {
        id: "1:1:0:result",
        sequence: 2,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "reported",
        summary: "执行已提交",
      },
      {
        id: "1:1:1:result",
        sequence: 4,
        attemptId: "1:1:1",
        stepId: "reviewer",
        state: "failed",
        summary: "验收不通过：依据不足，退回执行",
      },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("验收未通过，已退回");
    expect(html).toContain("证据闸门不会通过");
    expect(html).toContain("尚未生成证据闸门");
    expect(html).toContain("尝试 1:1:1");
    expect(html).not.toContain("证据已绑定");
    expect(html).not.toContain("结果待核实");
  });

  it("opens one saved run and returns to the same task", () => {
    const current = view();
    current.document!.workflow = {
      nodes: [
        { id: "worker", name: "执行 Bot", role: "Worker", cli: "" },
        { id: "bot-1", name: "汇总 Bot", role: "自定义", cli: "" },
        { id: "reviewer", name: "审查 Bot", role: "Reviewer", cli: "" },
      ],
      edges: [
        { from: "bot-1", to: "worker" },
        { from: "worker", to: "reviewer" },
      ],
      mode: "serial",
    };
    current.document!.events = [
      {
        id: "1:1:2:start",
        sequence: 5,
        attemptId: "1:1:2",
        stepId: "reviewer",
        state: "running",
        summary: "已记录工作流节点执行意图",
        processIdentity: {
          pid: 4242,
          executable: "C:\\fixture\\claude.exe",
          startToken: null,
        },
      },
      {
        id: "1:1:0:result",
        sequence: 2,
        attemptId: "1:1:0",
        stepId: "worker",
        state: "reported",
        summary: "执行已提交",
      },
      {
        id: "1:1:1:result",
        sequence: 4,
        attemptId: "1:1:1",
        stepId: "bot-1",
        state: "reported",
        summary: "汇总已提交",
      },
      {
        id: "1:1:2:result",
        sequence: 6,
        attemptId: "1:1:2",
        stepId: "reviewer",
        state: "failed",
        summary: "验收不通过：依据不足，退回执行",
        stop: {
          requested: false,
          confirmed: true,
          reason: "验收未通过，已退回",
        },
      },
    ];
    render(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(screen.getByRole("heading", { level: 2 }).textContent).toContain(
      "核对 SQL 草稿",
    );
    act(() => {
      screen.getByRole("button", { name: "查看审查 Bot的本次记录" }).click();
    });
    const record = screen.getByRole("region", { name: "本次执行记录" });
    expect(record.textContent).toContain("审查 Bot");
    expect(record.textContent).toContain(
      "记录的开始：已记录工作流节点执行意图",
    );
    expect(record.textContent).toContain(
      "记录的结果：验收不通过：依据不足，退回执行",
    );
    expect(record.textContent).toContain("验收不通过：依据不足，退回执行");
    expect(record.textContent).toContain("尝试 1:1:2");
    expect(record.textContent).toContain(
      "启动进程：C:\\fixture\\claude.exe。进程号 4242。",
    );
    expect(record.textContent).not.toContain("启动标记");
    expect(record.textContent).toContain(
      "停止记录：没有请求停止。已确认退出。原因：验收未通过，已退回。",
    );
    expect(record.textContent).toContain(
      "这次记录没有工具级步骤、耗时或费用。",
    );
    expect(
      screen.queryByRole("button", { name: "查看执行 Bot的本次记录" }),
    ).toBeNull();
    act(() => {
      screen.getByRole("button", { name: "返回任务" }).click();
    });
    expect(screen.getByRole("heading", { level: 2 }).textContent).toContain(
      "核对 SQL 草稿",
    );
    expect(
      screen.getByRole("button", { name: "查看执行 Bot的本次记录" }),
    ).toBeTruthy();
    act(() => {
      fireEvent.change(screen.getByLabelText("搜索执行记录"), {
        target: { value: "依据不足" },
      });
    });
    expect(
      screen.queryByRole("button", { name: "查看执行 Bot的本次记录" }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "查看审查 Bot的本次记录" }),
    ).toBeTruthy();
    act(() => {
      fireEvent.change(screen.getByLabelText("搜索执行记录"), {
        target: { value: "不存在的记录" },
      });
    });
    expect(screen.getByText("没有匹配的执行记录")).toBeTruthy();
  });

  it("shows a note bound to this task and does not treat it as evidence", () => {
    const current = view();
    const saved = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(saved).toContain("还没有留给这项任务的话");
    expect(saved).toContain("这不是执行记录，也不会让证据闸门通过");
    expect(saved).toContain("尚未生成证据闸门");
    current.document!.notes = [
      {
        id: "note-1",
        author: "数据工程师",
        body: "先核对依据，再决定是否重做。",
      },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("先核对依据，再决定是否重做。");
    expect(html).toContain("note-1");
    expect(html).toContain("尚未生成证据闸门");
    expect(html).not.toContain("证据已绑定");
    const onAddNote = vi.fn();
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onAddNote={onAddNote}
      />,
    );
    act(() => {
      fireEvent.change(screen.getByLabelText("留给这项任务的话"), {
        target: { value: "第二条只属于这项任务" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "保存留言" }).click();
    });
    expect(onAddNote).toHaveBeenCalledWith("第二条只属于这项任务");
  });

  it("saves a reply under one note without writing an evidence gate", () => {
    const current = view();
    current.document!.notes = [
      {
        id: "note-1",
        author: "数据工程师",
        body: "先核对依据",
        replies: [
          {
            id: "note-1-reply-1",
            author: "数据工程师",
            body: "同意先核对依据。",
          },
        ],
      },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("同意先核对依据。");
    expect(html).toContain("note-1-reply-1");
    expect(html).toContain("尚未生成证据闸门");
    expect(html).not.toContain("证据已绑定");
    const onReply = vi.fn();
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onReply={onReply}
      />,
    );
    act(() => {
      screen.getByRole("button", { name: "回复note-1" }).click();
    });
    act(() => {
      fireEvent.change(screen.getByLabelText("回复这条留言"), {
        target: { value: "再补一条依据。" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "保存回复" }).click();
    });
    expect(onReply).toHaveBeenCalledWith("note-1", "再补一条依据。");
  });

  it("keeps local attention on the task without an evidence gate", () => {
    const current = view();
    const empty = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(empty).toContain("还没有留意这项任务");
    expect(empty).toContain("尚未生成证据闸门");
    current.document!.watch = { watching: true };
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("正在留意这项任务");
    expect(html).toContain("不会生成证据闸门");
    expect(html).not.toContain("证据已绑定");
    const onWatch = vi.fn();
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onWatch={onWatch}
      />,
    );
    act(() => {
      screen.getByRole("button", { name: "停止留意" }).click();
    });
    expect(onWatch).toHaveBeenCalledWith(false);
  });

  it("registers the next item without starting execution", () => {
    const onRegister = vi.fn();
    render(<QueueRegistration busy={false} onRegister={onRegister} />);
    expect(
      screen.getByText("只进入队列，不占用当前执行位置，也不开始执行。"),
    ).toBeTruthy();
    act(() => {
      fireEvent.change(screen.getByLabelText("下一项要做什么"), {
        target: { value: "下一项只登记不执行" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "登记到队列，不开始执行" }).click();
    });
    expect(onRegister).toHaveBeenCalledWith("下一项只登记不执行");
    expect(screen.queryByRole("button", { name: "开始受控执行" })).toBeNull();
  });

  it("saves a paused automation without treating it as a run", () => {
    const current = view();
    current.document!.automation = {
      scheduleId: "sched-1",
      name: "暂停核对",
      enabled: false,
    };
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("已保存暂停自动化 暂停核对");
    expect(html).toContain("不会自动执行");
    expect(html).toContain("正在读取这条自动化的调度记录");
    expect(html).not.toContain("每 1 小时");
    expect(html).not.toContain("证据已绑定");
    const stored = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        boundSchedule={{
          id: "sched-1",
          name: "暂停核对",
          projectPath: "D:\\project",
          toolId: "claude",
          model: null,
          prompt: "核对界面是否能保存任务",
          intervalMinutes: 60,
          schedule: { kind: "interval", minutes: 60 },
          timeoutMinutes: 10,
          enabled: false,
          nextRunAtMs: 1,
          runs: [],
        }}
      />,
    );
    expect(stored).toContain("触发：每 1 小时");
    expect(stored).toContain("执行者：Claude Code");
    expect(stored).toContain("项目：D:\\project");
    expect(stored).toContain("还没有运行记录");
    expect(stored).not.toContain("运行这一次");
    expect(stored).not.toContain("证据已绑定");
    const ran = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        boundSchedule={{
          id: "sched-1",
          name: "暂停核对",
          projectPath: "D:\\project",
          toolId: "claude",
          model: null,
          prompt: "核对界面是否能保存任务",
          intervalMinutes: 60,
          schedule: { kind: "interval", minutes: 60 },
          timeoutMinutes: 10,
          enabled: false,
          nextRunAtMs: 1,
          runs: [
            {
              startedAtMs: 10,
              finishedAtMs: 20,
              status: "失败",
              exitCode: null,
              output: "未安装所选工具",
            },
          ],
        }}
      />,
    );
    expect(ran).toContain("已有运行记录。状态：失败。退出码：没有。");
    expect(ran).toContain("输出：未安装所选工具。");
    expect(ran).toContain("定时仍是关闭的。");
    expect(ran).not.toContain("运行这一次");
    const onRunAutomation = vi.fn();
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onRunAutomation={onRunAutomation}
        boundSchedule={{
          id: "sched-1",
          name: "暂停核对",
          projectPath: "D:\\project",
          toolId: "claude",
          model: null,
          prompt: "核对界面是否能保存任务",
          intervalMinutes: 60,
          schedule: { kind: "interval", minutes: 60 },
          timeoutMinutes: 10,
          enabled: false,
          nextRunAtMs: 1,
          runs: [],
        }}
      />,
    );
    act(() => {
      screen.getByRole("button", { name: "运行这一次" }).click();
    });
    expect(onRunAutomation).toHaveBeenCalledOnce();
    const onSaveAutomation = vi.fn();
    render(
      <TaskCard
        view={view()}
        busy={false}
        preview={null}
        {...callbacks}
        onSaveAutomation={onSaveAutomation}
      />,
    );
    act(() => {
      fireEvent.change(screen.getByLabelText("自动化名称"), {
        target: { value: "暂停核对" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "保存暂停的自动化" }).click();
    });
    expect(onSaveAutomation).toHaveBeenCalledWith("暂停核对");
  });

  it("renders a separate FIFO queue slice without bypass actions", () => {
    const html = renderToStaticMarkup(
      <QueueList
        queue={[
          {
            position: 1,
            state: "queued",
            taskId: "queued-1",
            requestId: "request-1",
            owner: "数据工程师",
            summary: "等待核对广告数据",
          },
          {
            position: 2,
            state: "future-state",
            taskId: "queued-2",
            requestId: "request-2",
            summary: "",
          },
        ]}
      />,
    );
    expect(html).toContain("排队任务");
    expect(html).toContain("等待核对广告数据");
    expect(html).toContain("队列位置 1");
    expect(html).toContain("负责人 · 数据工程师");
    expect(html).toContain("未知状态 · 待核实");
    expect(html).toContain("取消排队");
    expect(html).not.toContain("立即执行");
    expect(html).not.toContain("请求停止");
  });

  it("renders an empty queue safely", () => {
    expect(renderToStaticMarkup(<QueueList />)).toContain("当前没有排队任务。");
    expect(renderToStaticMarkup(<QueueList queue={null} />)).toContain(
      "当前没有排队任务。",
    );
  });

  it("requires confirmation before cancelling and preserves queue identity", async () => {
    const onCancel = vi.fn().mockResolvedValue(true);
    render(
      <QueueList
        queue={[
          {
            position: 1,
            state: "queued",
            taskId: "queued-1",
            requestId: "request-1",
            summary: "等待核对广告数据",
          },
        ]}
        onCancel={onCancel}
      />,
    );

    await act(async () => {
      screen.getByRole("button", { name: "取消排队" }).click();
    });
    expect(onCancel).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain(
      "不删除任务文档、产物或历史记录",
    );

    await act(async () => {
      screen.getByRole("button", { name: "确认取消排队" }).click();
    });
    expect(onCancel).toHaveBeenCalledWith(
      expect.objectContaining({
        taskId: "queued-1",
        requestId: "request-1",
      }),
    );
    const pendingButton = screen.getByRole("button", {
      name: "正在取消排队…",
    }) as HTMLButtonElement;
    expect(pendingButton.disabled).toBe(true);
  });

  it("scopes cancellation progress to task and request identity", async () => {
    let resolveFirst!: (value: boolean) => void;
    const onCancel = vi.fn().mockReturnValue(
      new Promise<boolean>((resolve) => {
        resolveFirst = resolve;
      }),
    );
    render(
      <QueueList
        queue={[
          {
            position: 1,
            state: "queued",
            taskId: "task-a",
            requestId: "request-a",
            summary: "旧请求",
          },
          {
            position: 2,
            state: "queued",
            taskId: "task-b",
            requestId: "request-b",
            summary: "新请求",
          },
        ]}
        onCancel={onCancel}
      />,
    );

    await act(async () => {
      screen.getAllByRole("button", { name: "取消排队" })[0].click();
    });
    await act(async () => {
      screen.getByRole("button", { name: "确认取消排队" }).click();
    });
    expect(
      screen.getByText("旧请求").closest("li")?.textContent ?? "",
    ).toContain("正在取消排队…");
    expect(
      screen.getByText("新请求").closest("li")?.textContent ?? "",
    ).not.toContain("正在取消排队…");

    await act(async () => resolveFirst(false));
    expect(screen.getAllByRole("button", { name: "取消排队" })).toHaveLength(2);
  });

  it("disables cancellation for unknown queue states", () => {
    const onCancel = vi.fn();
    render(
      <QueueList
        queue={[
          {
            position: 1,
            state: "future-state",
            taskId: "unknown-task",
            requestId: "request-unknown",
            summary: "待核实",
          },
        ]}
        onCancel={onCancel}
      />,
    );
    const button = screen.getByRole("button", {
      name: "取消排队",
    }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    button.click();
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("clears promotion progress after the queue item is consumed", async () => {
    const onPromote = vi.fn().mockResolvedValue(true);
    const { rerender } = render(
      <QueueList
        queue={[
          {
            position: 1,
            state: "queued",
            taskId: "queued-promote",
            requestId: "request-promote",
            summary: "准备预留",
          },
        ]}
        onPromote={onPromote}
      />,
    );
    await act(async () => {
      screen.getByRole("button", { name: "补全计划并预留" }).click();
    });
    const promotingButton = screen.getByRole("button", {
      name: "正在预留…",
    }) as HTMLButtonElement;
    expect(promotingButton.disabled).toBe(true);
    await act(async () => {
      rerender(<QueueList queue={[]} onPromote={onPromote} />);
    });
    expect(screen.getByText("当前没有排队任务。")).toBeTruthy();
  });

  it("sends the explicit queue promotion IPC with the current revision and plan", async () => {
    const queued = view();
    queued.ledger.revision = 7;
    queued.ledger.generation = 0;
    queued.ledger.active = null;
    queued.document = null;
    queued.queue = [
      {
        position: 1,
        state: "queued",
        taskId: "queued-ipc",
        requestId: "request-ipc",
        summary: "等待补全计划",
      },
    ];
    const plan = emptyPlan();
    invoke
      .mockResolvedValueOnce(queued)
      .mockResolvedValueOnce(queued)
      .mockResolvedValueOnce(queued);
    await act(async () => {
      render(
        <TaskWorkbench
          projects={[]}
          projectBusy={false}
          projectError={null}
          draft={plan}
          onDraftChange={() => {}}
          onAddProject={() => {}}
          onRefreshProjects={() => {}}
          currentSession={null}
        />,
      );
    });
    await act(async () => {
      screen.getByRole("button", { name: "补全计划并预留" }).click();
    });
    expect(invoke).toHaveBeenCalledWith(
      "prepare_and_promote_next_queued_workbench_task",
      { expectedRevision: 7, input: plan },
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "dispatch_controlled_task",
      expect.anything(),
    );
  });

  it("clears a transient read error after polling succeeds", async () => {
    vi.useFakeTimers();
    try {
      const active = {
        ...view(),
        dispatchActive: true,
        queue: [
          {
            position: 1,
            state: "queued",
            taskId: "stale-queue",
            requestId: "stale-request",
            summary: "旧队列不应继续展示",
          },
        ],
      };
      invoke
        .mockResolvedValueOnce(active)
        .mockRejectedValueOnce(new Error("fixture read failure"))
        .mockResolvedValueOnce({ ...active, dispatchActive: false });
      await act(async () => {
        render(
          <TaskWorkbench
            projects={[]}
            projectBusy={false}
            projectError={null}
            draft={emptyPlan()}
            onDraftChange={() => {}}
            onAddProject={() => {}}
            onRefreshProjects={() => {}}
            currentSession={null}
          />,
        );
      });
      await act(async () => vi.advanceTimersByTimeAsync(350));
      expect(screen.getByText("fixture read failure")).toBeTruthy();
      expect(screen.queryByText("旧队列不应继续展示")).toBeNull();
      await act(async () => vi.advanceTimersByTimeAsync(350));
      expect(screen.queryByText("fixture read failure")).toBeNull();
      expect(invoke).toHaveBeenCalledTimes(3);
    } finally {
      cleanup();
      invoke.mockReset();
      vi.useRealTimers();
    }
  });
  it("a late poll response cannot overwrite a newer load", async () => {
    vi.useFakeTimers();
    try {
      const active = { ...view(), dispatchActive: true };
      const newer = view();
      newer.document!.plan.goal = "更新后的目标";
      let resolveLate!: (value: unknown) => void;
      const late = new Promise((resolve) => {
        resolveLate = resolve;
      });
      // initial load -> poll (deferred) -> refresh load
      invoke
        .mockResolvedValueOnce(active)
        .mockReturnValueOnce(late as never)
        .mockResolvedValueOnce(newer);
      await act(async () => {
        render(
          <TaskWorkbench
            projects={[]}
            projectBusy={false}
            projectError={null}
            draft={emptyPlan()}
            onDraftChange={() => {}}
            onAddProject={() => {}}
            onRefreshProjects={() => {}}
            currentSession={null}
          />,
        );
      });
      await act(async () => vi.advanceTimersByTimeAsync(350));
      // Trigger a newer full load while the poll is still in flight.
      await act(async () => {
        screen.getByRole("button", { name: "刷新状态" }).click();
      });
      await act(async () => resolveLate(active));
      // The late poll carried the old goal; the newer load must still win.
      expect(screen.getByText("更新后的目标")).toBeTruthy();
      expect(screen.queryByText("核对 SQL 草稿")).toBeNull();
    } finally {
      cleanup();
      invoke.mockReset();
      vi.useRealTimers();
    }
  });

  it("offers explicit reassociation only for a recovered matching project and tool", () => {
    const current = view();
    current.ledger.active!.phase = "recoveredReserved";
    current.document!.sessionLink = {
      id: "old",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    const session = { ...current.document!.sessionLink, id: "new" };
    const render = () =>
      renderToStaticMarkup(
        <TaskCard
          view={current}
          busy={false}
          preview={null}
          {...callbacks}
          currentSession={session}
        />,
      );
    expect(render()).toContain("将已接回任务关联到当前会话");
    expect(render()).not.toContain("开始受控执行");
    current.ledger.active!.phase = "running";
    expect(render()).not.toContain("将已接回任务关联到当前会话");
    current.ledger.active!.phase = "recoveredReserved";
    current.ledger.active!.recoveryRequired = true;
    expect(render()).not.toContain("将已接回任务关联到当前会话");
  });
  it("reduces duplicate/out-of-order events without regressing a completed attempt", () => {
    expect(latestAttempts([end, start, end, start])).toEqual([end]);
    const second = {
      ...start,
      id: "1:3:1:start",
      sequence: 6,
      attemptId: "1:3:1",
      stepId: "reviewer",
    };
    expect(latestAttempts([second, end, start])).toEqual([end, second]);
  });
  it("rejects older ledger and document snapshots", () => {
    const current = view();
    const olderLedger = view();
    olderLedger.ledger.revision = 4;
    expect(acceptSnapshot(current, olderLedger)).toBe(current);
    const olderDocument = view();
    olderDocument.document!.revision = 2;
    expect(acceptSnapshot(current, olderDocument)).toBe(current);
    const newer = view();
    newer.document!.revision = 5;
    expect(acceptSnapshot(current, newer)).toBe(newer);
  });
  it("rejects a same-version snapshot with a different queue identity", () => {
    const current = view();
    current.queue = [
      {
        position: 1,
        state: "queued",
        taskId: "queue-current",
        requestId: "request-current",
        summary: "当前队列",
      },
    ];
    const late = view();
    late.queue = [
      {
        position: 1,
        state: "queued",
        taskId: "queue-old",
        requestId: "request-old",
        summary: "迟到队列",
      },
    ];
    expect(acceptSnapshot(current, late)).toBe(current);
  });

  it("accepts a newer task and discards old request completions", () => {
    const order = requestOrder();
    const first = order.next();
    const second = order.next();
    expect(order.current(first)).toBe(false);
    expect(order.current(second)).toBe(true);
    const incoming = view();
    incoming.ledger.revision = 8;
    incoming.ledger.generation = 2;
    expect(acceptSnapshot(view(), incoming)).toBe(incoming);
  });
  it("renders goal, owner, scope, version and distinct main/attempt states", () => {
    const current = view();
    current.document!.events = [end, start, end];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    for (const text of [
      "核对 SQL 草稿",
      "数据工程师",
      "仅本地分析",
      "等待确认",
      "结果已提交",
      "SHA-256",
      "v1",
      "model.sql",
    ]) {
      expect(html).toContain(text);
    }
    expect(html.match(/尝试 /g)).toHaveLength(1);
    expect(html).not.toContain("取消这项任务");
    expect(html).toContain("不代表主任务完成");
  });
  it("shows the durable relay phase while a controlled attempt is running", () => {
    const current = view();
    current.ledger.active!.phase = "verifying";
    current.document!.events = [end];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={true} preview={null} {...callbacks} />,
    );
    expect(html).toContain("独立验收中");
    expect(html).toContain(phaseMessages.verifying);
    expect(html).toContain("结果已提交");
    expect(html).not.toContain("开始受控执行");
  });
  it("offers a stop request only while controlled execution is active", () => {
    const current = view();
    current.ledger.active!.phase = "running";
    const running = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(running).toContain("请求停止受控执行");
    expect(running).toContain("停止请求会先写入任务记录");

    current.ledger.active!.phase = "pausing";
    const pausing = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(pausing).not.toContain("请求停止受控执行");
    expect(pausing).toContain("正在暂停");
  });
  it("offers association only for the current session in the task project", () => {
    const current = view();
    const sameProject = {
      id: "session-1",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    const sameProjectHtml = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={sameProject}
      />,
    );
    expect(sameProjectHtml).toContain("尚未关联 CLI 会话");
    expect(sameProjectHtml).toContain("关联当前会话");

    current.document!.sessionLink = {
      id: "session-1",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    const linkedHtml = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={sameProject}
      />,
    );
    expect(linkedHtml).toContain("已关联 CLI 会话");
    expect(linkedHtml).not.toContain("关联当前会话");

    const otherProjectHtml = renderToStaticMarkup(
      <TaskCard
        view={view()}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={{
          ...sameProject,
          id: "session-2",
          projectPath: "/other",
        }}
      />,
    );
    expect(otherProjectHtml).not.toContain("关联当前会话");
  });
  it("offers controlled dispatch only after the linked Claude session and reservation match", () => {
    const current = view();
    current.ledger.active!.phase = "reserved";
    current.document!.sessionLink = {
      id: "session-1",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    const linked = {
      id: "session-1",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    const html = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={linked}
      />,
    );
    expect(html).toContain("开始受控执行");
    expect(html).toContain("保存计划不会派发");
    expect(html).toContain("登记到队列不是派发");
    expect(html).toContain("当前终端不会被接管");

    const codexHtml = renderToStaticMarkup(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={{ ...linked, toolId: "codex", toolName: "Codex" }}
      />,
    );
    expect(codexHtml).not.toContain("开始受控执行");
  });
  it("starts controlled execution from the create-and-dispatch steps", () => {
    const onDispatch = vi.fn();
    const current = view();
    current.ledger.active!.phase = "reserved";
    current.document!.sessionLink = {
      id: "session-1",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "/project",
    };
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        currentSession={{
          id: "session-1",
          toolId: "claude",
          toolName: "Claude Code",
          projectPath: "/project",
        }}
        onDispatch={onDispatch}
      />,
    );
    const panel = screen.getByRole("region", { name: "创建与派发" });
    expect(panel.textContent).toContain("保存计划不会派发");
    expect(panel.textContent).toContain("登记到队列不是派发");
    act(() => {
      screen.getByRole("button", { name: "开始受控执行" }).click();
    });
    expect(onDispatch).toHaveBeenCalledTimes(1);
  });
  it("saves a delivery file version from the reserved task", () => {
    const onReference = vi.fn();
    const current = view();
    current.ledger.active!.phase = "reserved";
    current.ledger.active!.recoveryRequired = false;
    current.document!.artifacts = [];
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onReference={onReference}
      />,
    );
    expect(screen.getByText("还没有交付文件")).toBeTruthy();
    act(() => {
      fireEvent.change(screen.getByLabelText("文件路径"), {
        target: { value: "check.md" },
      });
      fireEvent.change(screen.getByLabelText("显示名称"), {
        target: { value: "界面核对记录" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "保存文件版本" }).click();
    });
    expect(onReference).toHaveBeenCalledWith("check.md", "界面核对记录");
  });
  it("recovery keeps read access but hides reference and cancellation actions", () => {
    const current = view();
    current.ledger.active!.recoveryRequired = true;
    current.ledger.active!.phase = "reserved";
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("需要核实");
    expect(html).toContain("查看内容");
    expect(html).not.toContain("保存文件版本");
    expect(html).not.toContain("取消这项任务");
    expect(html).toContain("核实并接回任务");
    expect(html).toContain("结束本次安排");
    expect(html).not.toContain("核实并结束安排");
  });
  it("never offers reservation recovery for dispatched or unknown work", () => {
    for (const phase of [
      "running",
      "pausing",
      "recoveryRequired",
      "unexpected",
    ]) {
      const current = view();
      current.ledger.active!.recoveryRequired = true;
      current.ledger.active!.phase = phase;
      const html = renderToStaticMarkup(
        <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
      );
      expect(html).not.toContain("核实并接回任务");
      expect(html).not.toContain("结束本次安排");
    }
    const current = view();
    current.ledger.active!.phase = "reserved";
    current.ledger.active!.recoveryRequired = true;
    current.document!.events = [start];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).not.toContain("核实并接回任务");
  });
  it("shows process evidence before offering a dispatched-task recovery", () => {
    const current = view();
    current.ledger.active!.recoveryRequired = true;
    current.ledger.active!.phase = "recoveryRequired";
    current.document!.events = [start];
    current.recovery = {
      attempts: [
        {
          attemptId: start.attemptId,
          stepId: start.stepId,
          observation: "alive",
          safeToResume: false,
        },
      ],
      allExited: false,
    };
    const blocked = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(blocked).toContain("仍在运行");
    expect(blocked).toContain("重新核对");
    expect(blocked).not.toContain("核实并接回任务");

    current.recovery = {
      attempts: [
        {
          ...current.recovery.attempts[0],
          observation: "exited",
          safeToResume: true,
        },
      ],
      allExited: true,
    };
    const ready = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(ready).toContain("已确认退出");
    expect(ready).toContain("核实并接回任务");
    const onResumeAfterRecovery = vi.fn();
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onResumeAfterRecovery={onResumeAfterRecovery}
      />,
    );
    act(() => {
      screen.getByRole("button", { name: "核实并接回任务" }).click();
    });
    expect(onResumeAfterRecovery).toHaveBeenCalledOnce();
  });
  it("revises the plan after take-back without offering dispatch", () => {
    const onRevisePlan = vi.fn();
    const current = view();
    current.ledger.active!.phase = "recoveredReserved";
    current.ledger.active!.recoveryRequired = false;
    render(
      <TaskCard
        view={current}
        busy={false}
        preview={null}
        {...callbacks}
        onRevisePlan={onRevisePlan}
      />,
    );
    expect(
      screen.getByRole("form", { name: "修订计划" }).textContent,
    ).toContain("保存修订不会派发");
    act(() => {
      fireEvent.change(screen.getByLabelText("修订后的目标"), {
        target: { value: "修订后的目标只留在这项任务" },
      });
      fireEvent.change(screen.getByLabelText("修订后的范围"), {
        target: { value: "修订范围不派发" },
      });
    });
    act(() => {
      screen.getByRole("button", { name: "保存修订，不派发" }).click();
    });
    expect(onRevisePlan).toHaveBeenCalledWith(
      "修订后的目标只留在这项任务",
      "修订范围不派发",
    );
  });
  it("offers an explicit completed-task release and launch-uncertain manual exit", () => {
    const completed = view();
    completed.ledger.active!.phase = "waitingInput";
    const completedHtml = renderToStaticMarkup(
      <TaskCard view={completed} busy={false} preview={null} {...callbacks} />,
    );
    expect(completedHtml).toContain("确认完成并释放任务");

    const uncertain = view();
    uncertain.ledger.active!.phase = "recoveryRequired";
    uncertain.ledger.active!.recoveryRequired = true;
    uncertain.document!.events = [start];
    uncertain.recovery = {
      attempts: [
        {
          attemptId: start.attemptId,
          stepId: start.stepId,
          observation: "launchUncertain",
          safeToResume: false,
        },
      ],
      allExited: false,
    };
    const uncertainHtml = renderToStaticMarkup(
      <TaskCard view={uncertain} busy={false} preview={null} {...callbacks} />,
    );
    expect(uncertainHtml).toContain("人工核实并结束任务");
  });
  it("recovered reservations remain undispatched and can be cancelled by their owner", () => {
    const current = view();
    current.ledger.active!.phase = "recoveredReserved";
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("已接回任务");
    expect(html).toContain("取消这项任务");
    expect(html).not.toContain("核实并接回任务");
    expect(html).not.toContain("确认取消任务");
    expect(html).toContain("受控执行会按执行 Agent");
  });
  it("shows missing metadata and permits cancelling only an untouched reservation", () => {
    const current = view();
    current.document = null;
    current.ledger.active!.phase = "reserved";
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("尚无计划文档");
    expect(html).toContain("取消这项任务");
  });
  it("escapes report/file content and never renders a preview for another task", () => {
    const current = view();
    current.document!.events = [
      { ...end, summary: "<script>alert(1)</script>" },
    ];
    const props = { view: current, busy: false, ...callbacks };
    const html = renderToStaticMarkup(
      <TaskCard
        {...props}
        preview={{
          id: "artifact-1",
          sha256: "abc123",
          content: "<img src=x onerror=alert(1)>",
        }}
      />,
    );
    expect(html).toContain("&lt;script&gt;");
    expect(html).toContain("&lt;img");
    expect(html).not.toContain("<script>");
    const stale = renderToStaticMarkup(
      <TaskCard
        {...props}
        preview={{
          id: "old-task",
          sha256: "abc123",
          content: "old-private-content",
        }}
      />,
    );
    expect(stale).not.toContain("old-private-content");
    const changedVersion = renderToStaticMarkup(
      <TaskCard
        {...props}
        preview={{
          id: "artifact-1",
          sha256: "old",
          content: "changed-version-content",
        }}
      />,
    );
    expect(changedVersion).not.toContain("changed-version-content");
  });
  it("auto-selects only an unambiguous project and never silently replaces a removed selection", () => {
    const projects = [{ id: "/one" }, { id: "/two" }];
    expect(selectedProject(emptyPlan(), projects)).toBe("");
    expect(selectedProject(emptyPlan(), projects.slice(0, 1))).toBe("/one");
    expect(
      selectedProject(
        { ...emptyPlan(), projectId: "/removed" },
        projects.slice(0, 1),
      ),
    ).toBe("");
    expect(selectedProject(emptyPlan(), [], "/active")).toBe("/active");
  });
  it("rejects whitespace-only plans without discarding the input", () => {
    const input = {
      ...emptyPlan(),
      projectId: "/one",
      goal: "核对数据",
      scope: "本地 SQL",
    };
    expect(planProblem(input)).toBeNull();
    expect(planProblem({ ...input, goal: "  \n" })).toContain("任务");
    expect(planProblem({ ...input, scope: "  " })).toContain("范围");
    expect(planProblem({ ...input, owner: "" })).toContain("负责人");
    expect(planProblem({ ...input, outputDir: "" })).toContain("目录");
    expect(planProblem({ ...input, projectId: "" })).toContain("项目");
    expect(input.goal).toBe("核对数据");
  });
  it("allows correction after a rejected action only when the latest state can be read", () => {
    expect(actionsBlocked(false, false, null)).toBe(false);
    expect(actionsBlocked(false, false, "读取失败")).toBe(true);
    expect(actionsBlocked(true, false, null)).toBe(true);
    expect(actionsBlocked(false, true, null)).toBe(true);
  });
  it("keeps creation understandable and project addition inside the form", () => {
    const html = renderToStaticMarkup(
      <PlanForm
        projects={[{ id: "/one", name: "数据项目", path: "/one" }]}
        busy={false}
        projectBusy={false}
        draft={{ ...emptyPlan(), goal: "尚未保存的目标" }}
        onDraftChange={() => {}}
        onAddProject={() => {}}
        onSubmit={() => {}}
      />,
    );
    expect(html).toContain('value="/one" selected=""');
    expect(html).toContain("尚未保存的目标");
    expect(html).toContain("添加项目");
    expect(html).toContain("保存任务计划");
    expect(html).toContain("自动执行入口尚未开放");
    expect(html).not.toContain("初始化本机任务账本");
    expect(html).not.toContain("预留一个主任务");
  });
  it("labels failed worker attempts without misreporting a review failure", () => {
    const current = view();
    current.document!.events = [
      { ...start, state: "failed", summary: "启动失败" },
    ];
    const html = renderToStaticMarkup(
      <TaskCard view={current} busy={false} preview={null} {...callbacks} />,
    );
    expect(html).toContain("此步骤未通过");
    expect(html).not.toContain("验收未通过");
  });
});
