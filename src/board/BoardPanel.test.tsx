// @vitest-environment jsdom
import {
  cleanup,
  createEvent,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import BoardPanel from "./BoardPanel";
import type { BoardTask } from "./types";

type BoardChangedPayload = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};
type BoardChangedHandler = (event: { payload: BoardChangedPayload }) => void;

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  unlisten: vi.fn(),
  openWorktreeReview: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const project = { id: "project-1", name: "Demo", path: "E:\\Demo" };
const draft = {
  projectId: project.id,
  goal: "实现看板",
  owner: "主 Agent",
  scope: "",
  outputDir: ".",
};
const snapshot = {
  revision: 1,
  schemaVersion: 1,
  tasks: [
    {
      id: "task-1",
      projectId: project.id,
      title: "实现看板",
      status: "InReview",
      maxReviewRounds: 2,
      reviewRound: 0,
      humanApproved: false,
      activeAttemptId: "attempt-1",
      writerLeaseId: "lease-1",
      createdAt: 1,
      updatedAt: 1,
    },
  ],
  worktrees: [
    {
      id: "wt-1",
      taskId: "task-1",
      path: "E:\\Demo\\.worktree",
      branch: "agent/board",
      writerLeaseId: "lease-1",
      archived: false,
    },
  ],
  attempts: [
    {
      id: "attempt-1",
      taskId: "task-1",
      worktreeId: "wt-1",
      role: "Reviewer",
      status: "Reported",
      sessionId: null,
      summary: "评审",
      startedAt: 1,
      endedAt: 2,
    },
  ],
  taskEvents: [
    {
      id: 1,
      taskId: "task-1",
      worktreeId: "wt-1",
      attemptId: "attempt-1",
      kind: "ReviewerDecision",
      payload: "待人工终审",
      createdAt: 2,
    },
  ],
  reviewComments: [
    {
      id: 1,
      taskId: "task-1",
      worktreeId: "wt-1",
      attemptId: "attempt-1",
      filePath: "src/lib.rs",
      line: 4,
      side: "new",
      body: "检查",
      authorRole: "Reviewer",
      createdAt: 3,
    },
  ],
};
const inProgressSnapshot = {
  ...snapshot,
  tasks: [{ ...snapshot.tasks[0], status: "InProgress" }],
  attempts: [
    {
      ...snapshot.attempts[0],
      role: "Coder",
      status: "Running",
      summary: "Coder 正在执行",
    },
  ],
};
const emptySnapshot = {
  revision: 1,
  schemaVersion: 1,
  tasks: [{ ...snapshot.tasks[0], status: "Todo", activeAttemptId: null }],
  worktrees: [],
  attempts: [],
  taskEvents: [],
  reviewComments: [],
};
const emptyWorkflowSnapshot = { revision: 0, graphs: [] };
const overviewSnapshot = {
  ...snapshot,
  tasks: [
    snapshot.tasks[0],
    {
      ...snapshot.tasks[0],
      id: "task-2",
      title: "阻塞项",
      status: "Blocked",
      activeAttemptId: "attempt-2",
    },
  ],
  worktrees: [
    snapshot.worktrees[0],
    {
      id: "wt-2",
      taskId: "task-2",
      path: "E:\\Demo\\.worktrees\\blocked",
      branch: "feature/blocked",
      writerLeaseId: null,
      archived: false,
    },
  ],
  attempts: [
    snapshot.attempts[0],
    {
      id: "attempt-2",
      taskId: "task-2",
      worktreeId: "wt-2",
      role: "Coder",
      status: "Running",
      sessionId: "session-2",
      summary: "等待人工处理",
      startedAt: 3,
      endedAt: null,
    },
  ],
};
let boardChangedHandlers: BoardChangedHandler[] = [];

beforeEach(() => {
  vi.clearAllMocks();
  boardChangedHandlers = [];
  mocks.invoke.mockImplementation((command: string) =>
    Promise.resolve(
      command === "workflow_snapshot" ? emptyWorkflowSnapshot : snapshot,
    ),
  );
  mocks.listen.mockImplementation(
    async (eventName: string, handler: BoardChangedHandler) => {
      boardChangedHandlers.push(handler);
      return () => {
        boardChangedHandlers = boardChangedHandlers.filter(
          (candidate) => candidate !== handler,
        );
        mocks.unlisten(eventName);
      };
    },
  );
});
afterEach(() => cleanup());

function emitBoardChanged(payload: BoardChangedPayload) {
  for (const handler of [...boardChangedHandlers]) {
    handler({ payload });
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

async function openBoard() {
  const view = render(
    <BoardPanel
      projects={[project]}
      draft={draft}
      onOpenWorktreeReview={mocks.openWorktreeReview}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
  await screen.findByText("实现看板");
  await waitFor(() =>
    expect(mocks.listen).toHaveBeenCalledWith(
      "board:changed",
      expect.any(Function),
    ),
  );
  return view;
}

async function openTask() {
  await openBoard();
  fireEvent.click(
    screen.getByRole("button", { name: /实现看板.*1 个 Worktree/ }),
  );
  return screen.findByRole("dialog", { name: "实现看板 任务详情" });
}

const teambitionTask = {
  ...snapshot.tasks[0],
  id: "tb-1",
  title: "排查昨日订单下降",
  sourceSystem: "teambition",
  sourceTaskId: "org1/project1/task1",
  sourceDescription: "来源原文，只读",
  status: "Todo",
  activeAttemptId: null,
  writerLeaseId: null,
};

async function openTeambitionTask(options: {
  tasks: unknown[];
  snapshot?: Record<string, unknown>;
  onStartTeambitionPlan?: (task: BoardTask, revision: number) => void;
  boundTeambitionTaskId?: string | null;
}) {
  mocks.invoke.mockImplementation((command: string) =>
    Promise.resolve(
      command === "workflow_snapshot"
        ? emptyWorkflowSnapshot
        : {
            ...snapshot,
            revision: 7,
            tasks: options.tasks,
            worktrees: [],
            attempts: [],
            taskEvents: [],
            reviewComments: [],
            workflowAdmission: {
              managedOccupied: false,
              parallelOccupied: false,
              queuePending: false,
            },
            ...(options.snapshot ?? {}),
          },
    ),
  );
  render(
    <BoardPanel
      projects={[project]}
      draft={draft}
      defaultExpanded
      onStartTeambitionPlan={options.onStartTeambitionPlan}
      boundTeambitionTaskId={options.boundTeambitionTaskId}
      onOpenWorktreeReview={mocks.openWorktreeReview}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /排查昨日订单下降/ }),
  );
  return screen.findByRole("dialog", {
    name: "排查昨日订单下降 任务详情",
  });
}

describe("BoardPanel", () => {
  it("edits prerequisites for a pending task and sends the same project and revision", async () => {
    const task = {
      ...snapshot.tasks[0],
      status: "Todo",
      activeAttemptId: null,
    };
    const prerequisite = { ...task, id: "prior", title: "前置测试" };
    const otherProject = {
      ...task,
      id: "other",
      projectId: "outside",
      title: "外项目",
    };
    const next = { ...snapshot, tasks: [task, prerequisite, otherProject] };
    mocks.invoke.mockImplementation(async (command: string) =>
      command === "workflow_snapshot" ? emptyWorkflowSnapshot : next,
    );
    const drawer = within(await openTask());
    fireEvent.click(drawer.getByRole("button", { name: "编辑分配" }));
    expect(drawer.queryByRole("checkbox", { name: "外项目" })).toBeNull();
    fireEvent.click(drawer.getByRole("checkbox", { name: "前置测试" }));
    fireEvent.click(drawer.getByRole("button", { name: "保存分配" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "board_update_task_assignment",
        {
          taskId: "task-1",
          projectId: project.id,
          expectedRevision: 1,
          priority: "normal",
          assignee: null,
          prerequisiteIds: ["prior"],
        },
      ),
    );
  });

  it("saves task priority and agent ownership against the displayed revision", async () => {
    const updated = {
      ...snapshot,
      revision: 2,
      tasks: [
        {
          ...snapshot.tasks[0],
          priority: "high",
          assignee: { kind: "agent", name: "Codex" },
        },
      ],
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "workflow_snapshot") return emptyWorkflowSnapshot;
      return command === "board_update_task_assignment" ? updated : snapshot;
    });
    const task = within(await openTask());
    expect(task.getByText("普通 · 未分配")).toBeTruthy();
    fireEvent.click(task.getByRole("button", { name: "编辑分配" }));
    fireEvent.change(task.getByLabelText("优先级"), {
      target: { value: "high" },
    });
    fireEvent.change(task.getByLabelText("负责人类型"), {
      target: { value: "agent" },
    });
    fireEvent.change(task.getByLabelText("负责人名称"), {
      target: { value: "Codex" },
    });
    fireEvent.click(task.getByRole("button", { name: "保存分配" }));
    await task.findByText("高 · Agent Codex");
    expect(mocks.invoke).toHaveBeenCalledWith("board_update_task_assignment", {
      taskId: "task-1",
      projectId: project.id,
      expectedRevision: 1,
      priority: "high",
      assignee: { kind: "agent", name: "Codex" },
    });
  });

  it("offers the saved-plan handoff even when the draft is empty", async () => {
    const handoff = vi.fn().mockResolvedValue(true);
    mocks.invoke.mockResolvedValue({ ...emptySnapshot, tasks: [] });
    render(
      <BoardPanel
        projects={[project]}
        draft={{ ...draft, goal: "", projectId: "" }}
        defaultExpanded
        onHandoffPlan={handoff}
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );
    fireEvent.click(
      await screen.findByRole("button", {
        name: "将已保存计划交接受管工作流",
      }),
    );
    expect(handoff).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "board_create_task",
      expect.anything(),
    );
  });

  it("uses the sole registered project for an unreserved draft", async () => {
    mocks.invoke.mockResolvedValue({ ...emptySnapshot, tasks: [] });
    render(
      <BoardPanel
        projects={[project]}
        draft={{ ...draft, projectId: "" }}
        defaultExpanded
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );
    const create = await screen.findByRole("button", {
      name: "将当前计划写入看板",
    });
    expect((create as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(create);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_import_task", {
        task: expect.objectContaining({
          projectId: project.id,
          title: draft.goal,
          sourceSystem: "agentterm-local",
        }),
      }),
    );
  });

  it("queries Teambition and opens the persisted task on import", async () => {
    const remoteTask = {
      sourceTaskId: "organization/project/task",
      title: "来源任务标题",
      description: "保留原始描述",
    };
    const importedTask = {
      ...snapshot.tasks[0],
      id: "persisted-task-id",
      title: remoteTask.title,
      sourceSystem: "teambition",
      sourceTaskId: remoteTask.sourceTaskId,
      sourceDescription: remoteTask.description,
      status: "Todo",
    };
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "query_teambition_tasks") {
        return Promise.resolve({
          projectId: "project",
          projectName: "测试项目",
          tasks: [remoteTask],
          nextPageToken: null,
        });
      }
      if (command === "board_import_task") {
        return Promise.resolve({ ...snapshot, tasks: [importedTask] });
      }
      if (command === "workflow_snapshot")
        return Promise.resolve(emptyWorkflowSnapshot);
      return Promise.resolve(snapshot);
    });
    await openBoard();
    fireEvent.click(screen.getByRole("button", { name: "导入外部任务" }));
    fireEvent.change(screen.getByLabelText("Teambition 项目 ID"), {
      target: { value: "project" },
    });
    fireEvent.click(screen.getByRole("button", { name: "查询未完成任务" }));
    const selector = await screen.findByLabelText("测试项目 · 来源任务");
    fireEvent.change(selector, { target: { value: remoteTask.sourceTaskId } });
    expect(screen.getByText(remoteTask.description)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "导入所选任务" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_import_task", {
        task: expect.objectContaining({
          projectId: project.id,
          sourceSystem: "teambition",
          sourceTaskId: remoteTask.sourceTaskId,
          sourceDescription: remoteTask.description,
        }),
      }),
    );
    const drawer = await screen.findByRole("dialog", {
      name: "来源任务标题 任务详情",
    });
    expect(within(drawer).getByText(remoteTask.description)).toBeTruthy();
  });

  it("binds managed delivery to the reviewed run and commit", async () => {
    const commitSha = "a".repeat(40);
    const runId = "run-reviewed";
    const event = snapshot.taskEvents[0];
    const approval = {
      ...event,
      id: 3,
      kind: "ManagedReviewerApproved",
      createdAt: 5,
      payload: JSON.stringify({
        runId,
        commitSha,
        checkerVersion: "git-checkpoint-v1",
        summary: "复核结果与任务一致",
      }),
    };
    const check = {
      ...event,
      id: 2,
      kind: "ProjectVerification",
      createdAt: 4,
      payload: JSON.stringify({ runId, commitSha, exitCode: 0, passed: true }),
    };
    mocks.invoke.mockImplementation((command: string) =>
      Promise.resolve(
        command === "workflow_snapshot"
          ? emptyWorkflowSnapshot
          : { ...snapshot, taskEvents: [check, approval] },
      ),
    );
    const drawer = await openTask();
    expect(within(drawer).getByText(commitSha)).toBeTruthy();
    expect(within(drawer).getByText("项目脚本退出码 0")).toBeTruthy();
    expect(within(drawer).getByText("复核结果与任务一致")).toBeTruthy();
    const submit = within(drawer).getByRole("button", {
      name: "人工终审放行",
    });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "board_human_finalize",
      expect.anything(),
    );
    fireEvent.click(submit);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_human_finalize", {
        taskId: "task-1",
        reviewedRunId: runId,
        reviewedCommitSha: commitSha,
      }),
    );
  });

  it.each([
    { scriptRequired: true, blocked: true },
    { scriptRequired: undefined, blocked: true },
    { scriptRequired: false, blocked: false },
  ])(
    "checks missing script evidence when scriptRequired is $scriptRequired",
    async ({ scriptRequired, blocked }) => {
      const approval = {
        ...snapshot.taskEvents[0],
        kind: "ManagedReviewerApproved",
        payload: JSON.stringify({
          runId: "run-reviewed",
          commitSha: "a".repeat(40),
          checkerVersion: "git-checkpoint-v1",
          scriptRequired,
        }),
      };
      mocks.invoke.mockImplementation((command: string) =>
        Promise.resolve(
          command === "workflow_snapshot"
            ? emptyWorkflowSnapshot
            : { ...snapshot, taskEvents: [approval] },
        ),
      );
      const drawer = await openTask();
      const submit = within(drawer).getByRole("button", {
        name: "人工终审放行",
      });
      expect(submit.hasAttribute("disabled")).toBe(blocked);
    },
  );

  it("blocks malformed managed approvals instead of falling back", async () => {
    const bad = {
      ...snapshot.taskEvents[0],
      kind: "ManagedReviewerApproved",
      payload: "invalid",
    };
    mocks.invoke.mockImplementation((command: string) =>
      Promise.resolve(
        command === "workflow_snapshot"
          ? emptyWorkflowSnapshot
          : { ...snapshot, taskEvents: [bad] },
      ),
    );
    const drawer = await openTask();
    const submit = within(drawer).getByRole("button", {
      name: "人工终审放行",
    });
    expect(submit.hasAttribute("disabled")).toBe(true);
    expect(within(drawer).getByRole("alert").textContent).toMatch(/证据不完整/);
  });

  it("renders compact cards and moves operations into the right detail drawer", async () => {
    const drawer = await openTask();

    expect(document.querySelectorAll(".board-card button")).toHaveLength(0);
    expect(within(drawer).getByText("src/lib.rs:4")).toBeTruthy();
    expect(
      within(drawer).getByText("Reviewer", {
        selector: ".board-timeline-role",
      }),
    ).toBeTruthy();
    expect(within(drawer).getByText("ReviewerDecision")).toBeTruthy();
    expect(within(drawer).getByText("检查")).toBeTruthy();
    expect(document.querySelectorAll(".primary-button")).toHaveLength(1);
    const finalize = within(drawer).getByRole("button", {
      name: "人工终审放行",
    });
    expect(
      within(drawer).getByRole("button", { name: "Reviewer 通过" }),
    ).toBeTruthy();
    expect(
      within(drawer).getByRole("button", { name: "Reviewer 打回" }),
    ).toBeTruthy();
    fireEvent.click(finalize);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_human_finalize", {
        taskId: "task-1",
      }),
    );
    expect(
      await screen.findByText("人工终审已放行，任务进入 Done。"),
    ).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    for (const label of [
      "Todo",
      "In Progress",
      "In Review",
      "Blocked",
      "Done",
    ]) {
      expect(screen.getByText(label, { selector: "h3" })).toBeTruthy();
    }
  });

  it("keeps errors in the alert channel when a drawer mutation fails", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "workflow_snapshot") {
        return Promise.resolve(emptyWorkflowSnapshot);
      }
      return command === "board_human_finalize"
        ? Promise.reject(new Error("终审失败"))
        : Promise.resolve(snapshot);
    });
    const drawer = await openTask();
    fireEvent.click(
      within(drawer).getByRole("button", { name: "人工终审放行" }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain(
      "终审失败",
    );
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("drives lease, Attempt, comment and explicit export commands from the drawer", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "workflow_snapshot") {
        return Promise.resolve(emptyWorkflowSnapshot);
      }
      return command === "board_export_json"
        ? Promise.resolve("E:/AgentTerm/export.json")
        : Promise.resolve(inProgressSnapshot);
    });
    const drawer = await openTask();

    fireEvent.click(
      within(drawer).getByRole("button", { name: "释放写者租约" }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_release_writer_lease", {
        worktreeId: "wt-1",
        leaseId: "lease-1",
      }),
    );
    fireEvent.click(within(drawer).getByRole("button", { name: "启动 Coder" }));
    await waitFor(() => {
      const call = mocks.invoke.mock.calls.find(
        ([command]) => command === "board_start_attempt",
      );
      expect(call?.[1]).toMatchObject({
        leaseId: "lease-1",
        attempt: {
          taskId: "task-1",
          worktreeId: "wt-1",
          role: "Coder",
          status: "Running",
        },
      });
    });

    fireEvent.click(
      within(drawer).getAllByRole("button", { name: "添加批注" })[0],
    );
    fireEvent.change(within(drawer).getByLabelText("文件路径"), {
      target: { value: "src/board.rs" },
    });
    fireEvent.change(within(drawer).getByLabelText("行号"), {
      target: { value: "18" },
    });
    fireEvent.change(within(drawer).getByLabelText("批注内容"), {
      target: { value: "请补边界测试" },
    });
    fireEvent.click(within(drawer).getByRole("button", { name: "保存批注" }));
    await waitFor(() => {
      const call = mocks.invoke.mock.calls.find(
        ([command]) => command === "board_add_review_comment",
      );
      expect(call?.[1]).toMatchObject({
        comment: {
          taskId: "task-1",
          worktreeId: "wt-1",
          filePath: "src/board.rs",
          line: 18,
          body: "请补边界测试",
          authorRole: "Reviewer",
        },
      });
    });

    expect(
      within(drawer).queryByRole("button", { name: "导出 JSON" }),
    ).toBeNull();
    const exportButton = screen.getByRole("button", { name: "导出 JSON" });
    expect(exportButton.closest(".board-panel-heading")).toBeTruthy();
    fireEvent.click(exportButton);
    expect(
      await screen.findByText("看板 JSON 已导出：E:/AgentTerm/export.json"),
    ).toBeTruthy();
  });

  it("connects the drawer workflow section to the selected task and active Worktree", async () => {
    const drawer = await openTask();
    const initialize = await within(drawer).findByRole("button", {
      name: /暂无工作流图.*初始化 Planner → Coder → Reviewer/,
    });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "workflow_snapshot") {
        return Promise.resolve(emptyWorkflowSnapshot);
      }
      if (command === "workflow_upsert") {
        return Promise.resolve({ revision: 1, graphs: [] });
      }
      return Promise.resolve(snapshot);
    });
    fireEvent.click(initialize);

    await waitFor(() => {
      const call = mocks.invoke.mock.calls.find(
        ([command]) => command === "workflow_upsert",
      );
      expect(call?.[1]).toMatchObject({
        binding: {
          projectId: "project-1",
          taskId: "task-1",
          worktreeId: "wt-1",
          sessionId: "workflow-task-1-planner",
          expectedRevision: 0,
        },
        graph: {
          projectId: "project-1",
          taskId: "task-1",
          ownerSessionId: "workflow-task-1-planner",
          currentNodeId: "planner",
        },
      });
    });
  });

  it("collapses empty worktree, comment and event sections into one-line add entries", async () => {
    mocks.invoke.mockResolvedValue(emptySnapshot);
    render(
      <BoardPanel
        projects={[project]}
        draft={draft}
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("暂无活跃 Worktree");
    fireEvent.click(
      screen.getByRole("button", { name: /实现看板.*0 个 Worktree/ }),
    );
    const drawer = await screen.findByRole("dialog", {
      name: "实现看板 任务详情",
    });

    expect(within(drawer).getByText("无 Worktree")).toBeTruthy();
    expect(within(drawer).getByText("无批注")).toBeTruthy();
    expect(within(drawer).getByText("无事件")).toBeTruthy();
    expect(
      within(drawer).getByRole("button", {
        name: /无 Worktree.*挂载 Worktree/,
      }),
    ).toBeTruthy();
    expect(
      within(drawer).getByRole("button", { name: /无事件.*添加事件/ }),
    ).toBeTruthy();
    expect(drawer.querySelector("details")).toBeNull();
  });

  it("requires a worktree before opening the comment form", async () => {
    mocks.invoke.mockResolvedValue(emptySnapshot);
    render(
      <BoardPanel
        projects={[project]}
        draft={draft}
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("暂无活跃 Worktree");
    fireEvent.click(
      screen.getByRole("button", { name: /实现看板.*0 个 Worktree/ }),
    );
    const drawer = await screen.findByRole("dialog", {
      name: "实现看板 任务详情",
    });

    expect(within(drawer).getByText("无批注")).toBeTruthy();
    expect(within(drawer).getAllByText("请先挂载 Worktree")).toHaveLength(2);
    expect(
      within(drawer).queryByRole("button", { name: "添加批注" }),
    ).toBeNull();
    expect(within(drawer).queryByLabelText("批注内容")).toBeNull();
  });

  it("opens an active Worktree review with its project, branch and path", async () => {
    const drawer = await openTask();
    fireEvent.click(
      within(drawer).getByRole("button", { name: "打开 Diff / 交付" }),
    );

    expect(mocks.openWorktreeReview).toHaveBeenCalledWith({
      projectId: "project-1",
      worktreeId: "wt-1",
      path: "E:\\Demo\\.worktree",
      branch: "agent/board",
      location: undefined,
    });
  });

  it("opens the matching diff line from an active Worktree comment", async () => {
    const drawer = await openTask();
    fireEvent.click(
      within(drawer).getByRole("button", {
        name: "打开 src/lib.rs:4 的 Diff",
      }),
    );

    expect(mocks.openWorktreeReview).toHaveBeenCalledWith({
      projectId: "project-1",
      worktreeId: "wt-1",
      path: "E:\\Demo\\.worktree",
      branch: "agent/board",
      location: {
        filePath: "src/lib.rs",
        line: 4,
        side: "new",
      },
    });
  });

  it("does not offer a review link for an archived Worktree", async () => {
    mocks.invoke.mockResolvedValue({
      ...snapshot,
      worktrees: [
        {
          ...snapshot.worktrees[0],
          archived: true,
        },
      ],
    });
    await openBoard();
    fireEvent.click(
      screen.getByRole("button", { name: /实现看板.*0 个 Worktree/ }),
    );
    const drawer = await screen.findByRole("dialog", {
      name: "实现看板 任务详情",
    });

    expect(within(drawer).getByText("已归档 · 只读")).toBeTruthy();
    expect(
      within(drawer).queryByRole("button", {
        name: "打开 src/lib.rs:4 的 Diff",
      }),
    ).toBeNull();
    expect(
      within(drawer).queryByRole("button", { name: "打开 Diff / 交付" }),
    ).toBeNull();
    expect(within(drawer).getByText("src/lib.rs:4")).toBeTruthy();
  });

  it("restores the selected task drawer from the board context", async () => {
    render(
      <BoardPanel
        projects={[project]}
        draft={draft}
        initialSelectedTaskId="task-1"
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );

    expect(
      await screen.findByRole("dialog", { name: "实现看板 任务详情" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "刷新看板" })).toBeTruthy();
  });

  it("shows active worktree ownership and opens the matching task with focus", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      Promise.resolve(
        command === "workflow_snapshot"
          ? emptyWorkflowSnapshot
          : overviewSnapshot,
      ),
    );
    render(
      <BoardPanel
        projects={[project]}
        draft={draft}
        onOpenWorktreeReview={mocks.openWorktreeReview}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("阻塞项");
    const overview = screen.getByLabelText("Worktree 并行总览");
    const blocked = within(overview)
      .getAllByRole("button")
      .find((button) => button.textContent?.includes("feature/blocked"));
    expect(blocked?.textContent).toContain("写者空闲");
    expect(blocked?.textContent).toContain("Coder");
    expect(blocked?.textContent).toContain("待人工 1");

    fireEvent.click(blocked!);
    expect(
      await screen.findByRole("dialog", { name: "阻塞项 任务详情" }),
    ).toBeTruthy();
    expect(document.activeElement).toBe(
      document.getElementById("board-task-task-2"),
    );
  });

  it("silently refreshes the authoritative snapshot when board revision changes", async () => {
    await openBoard();
    mocks.invoke.mockClear();
    const refresh = deferred<typeof snapshot>();
    mocks.invoke.mockReturnValue(refresh.promise);

    emitBoardChanged({ revision: 1, resync: false });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
    expect(mocks.invoke).toHaveBeenCalledWith("board_snapshot", undefined);
    expect(screen.getByRole("button", { name: "刷新看板" })).toBeTruthy();

    refresh.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "服务端新状态" }],
    });
    expect(await screen.findByText("服务端新状态")).toBeTruthy();
  });

  it("ignores stale and duplicate revisions after the latest snapshot is applied", async () => {
    await openBoard();
    mocks.invoke.mockClear();
    mocks.invoke.mockResolvedValue({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "版本 2" }],
    });

    emitBoardChanged({ revision: 2, resync: false });
    expect(await screen.findByText("版本 2")).toBeTruthy();
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
    mocks.invoke.mockClear();

    emitBoardChanged({ revision: 1, resync: false });
    emitBoardChanged({ revision: 2, resync: false });
    await Promise.resolve();
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it("queues one follow-up snapshot when a newer revision arrives during a pull", async () => {
    await openBoard();
    mocks.invoke.mockClear();
    const first = deferred<typeof snapshot>();
    const second = deferred<typeof snapshot>();
    mocks.invoke
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    emitBoardChanged({ revision: 3, resync: false });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
    emitBoardChanged({ revision: 4, resync: false });
    emitBoardChanged({ revision: 5, resync: false });
    expect(mocks.invoke).toHaveBeenCalledTimes(1);

    first.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "版本 3" }],
    });
    expect(await screen.findByText("版本 3")).toBeTruthy();
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));

    second.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "版本 5" }],
    });
    expect(await screen.findByText("版本 5")).toBeTruthy();
  });

  it("does not let an older silent response overwrite a newer manual refresh", async () => {
    await openBoard();
    mocks.invoke.mockClear();
    const silent = deferred<typeof snapshot>();
    const manual = deferred<typeof snapshot>();
    const followUp = deferred<typeof snapshot>();
    mocks.invoke
      .mockReturnValueOnce(silent.promise)
      .mockReturnValueOnce(manual.promise)
      .mockReturnValueOnce(followUp.promise);

    emitBoardChanged({ revision: 1, resync: false });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "刷新看板" }));
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
    manual.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "手动刷新结果" }],
    });
    expect(await screen.findByText("手动刷新结果")).toBeTruthy();

    silent.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "过期静默结果" }],
    });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(3));
    expect(screen.getByText("手动刷新结果")).toBeTruthy();
    expect(screen.queryByText("过期静默结果")).toBeNull();

    followUp.resolve({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "补拉后的权威结果" }],
    });
    expect(await screen.findByText("补拉后的权威结果")).toBeTruthy();
  });

  it("refreshes on a reconnection resync signal without a revision", async () => {
    await openBoard();
    mocks.invoke.mockClear();
    mocks.invoke.mockResolvedValue({
      ...snapshot,
      tasks: [{ ...snapshot.tasks[0], title: "重连后快照" }],
    });

    emitBoardChanged({ resync: true });
    expect(await screen.findByText("重连后快照")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("board_snapshot", undefined);
  });

  it("unsubscribes the board event listener when unmounted", async () => {
    const view = await openBoard();
    view.unmount();

    expect(mocks.unlisten).toHaveBeenCalledWith("board:changed");
    expect(boardChangedHandlers).toHaveLength(0);
  });

  it("does not submit or close while an input is in IME composition", async () => {
    const drawer = await openTask();
    fireEvent.click(
      within(drawer).getAllByRole("button", { name: "添加批注" })[0],
    );
    fireEvent.change(within(drawer).getByLabelText("文件路径"), {
      target: { value: "src/ime.rs" },
    });
    fireEvent.change(within(drawer).getByLabelText("批注内容"), {
      target: { value: "组合态内容" },
    });
    const input = within(drawer).getByLabelText("批注内容");

    const composingEnter = createEvent.keyDown(input, {
      key: "Enter",
      code: "Enter",
      isComposing: true,
    });
    fireEvent(input, composingEnter);
    expect(composingEnter.defaultPrevented).toBe(true);
    expect(
      mocks.invoke.mock.calls.some(
        ([command]) => command === "board_add_review_comment",
      ),
    ).toBe(false);

    fireEvent.keyDown(input, { key: "Escape", code: "Escape", keyCode: 229 });
    expect(
      screen.getByRole("dialog", { name: "实现看板 任务详情" }),
    ).toBeTruthy();

    fireEvent.keyDown(input, { key: "Escape", code: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "实现看板 任务详情" }),
      ).toBeNull(),
    );
  });

  it("starts a Teambition source plan from the drawer with the displayed revision", async () => {
    const startPlan = vi.fn();
    const drawer = await openTeambitionTask({
      tasks: [teambitionTask],
      onStartTeambitionPlan: startPlan,
    });
    const start = within(drawer).getByRole("button", {
      name: "进入工作台排障计划",
    });
    expect((start as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(start);
    expect(startPlan).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "tb-1",
        sourceTaskId: "org1/project1/task1",
      }),
      7,
    );
  });

  it("shows a bound Teambition plan without allowing another entry", async () => {
    const drawer = await openTeambitionTask({
      tasks: [teambitionTask],
      onStartTeambitionPlan: () => {},
      boundTeambitionTaskId: "tb-1",
    });
    const bound = within(drawer).getByRole("button", {
      name: "已在工作台排障计划中",
    });
    expect((bound as HTMLButtonElement).disabled).toBe(true);
    expect(
      within(drawer).getByText("当前来源任务已绑定工作台计划。"),
    ).toBeTruthy();
  });

  it.each([
    {
      label: "非 Todo 状态",
      task: { ...teambitionTask, status: "InProgress" },
      tasks: null,
      snapshot: undefined,
      expected: "仅 Todo 来源任务可进入排障计划。",
    },
    {
      label: "已有执行占用",
      task: { ...teambitionTask, activeAttemptId: "attempt-9" },
      tasks: null,
      snapshot: undefined,
      expected: "来源任务已有执行占用或写者租约。",
    },
    {
      label: "Worktree 写者租约",
      task: teambitionTask,
      tasks: null,
      snapshot: {
        worktrees: [
          {
            id: "wt-lease",
            taskId: "tb-1",
            path: "E:\\Demo\\.worktree",
            branch: "agentterm/lease",
            writerLeaseId: "lease-1",
            archived: false,
          },
        ],
      },
      expected: "来源任务已有执行占用或写者租约。",
    },
    {
      label: "前置任务未终审",
      task: teambitionTask,
      tasks: [
        teambitionTask,
        { ...teambitionTask, id: "tb-prereq", title: "前置来源任务" },
      ],
      snapshot: { taskDependencies: { "tb-1": ["tb-prereq"] } },
      expected: "前置任务尚未完成人工终审。",
    },
    {
      label: "工作流状态未知",
      task: teambitionTask,
      tasks: null,
      snapshot: { workflowAdmission: null },
      expected: "尚未核实工作流占用状态，请刷新看板后再试。",
    },
    {
      label: "当前任务已有并行工作流",
      task: teambitionTask,
      tasks: null,
      snapshot: {
        parallelGroups: [{ taskId: "tb-1", released: false }],
      },
      expected: "已有并行工作流占用当前主任务槽。",
    },
  ])("disables the Teambition plan entry for $label", async (item) => {
    const drawer = await openTeambitionTask({
      tasks: item.tasks ?? [item.task],
      snapshot: item.snapshot,
      onStartTeambitionPlan: () => {},
    });
    const start = within(drawer).getByRole("button", {
      name: "进入工作台排障计划",
    });
    expect((start as HTMLButtonElement).disabled).toBe(true);
    expect(within(drawer).getByText(item.expected)).toBeTruthy();
  });

  it.each([
    ["受管工作流", { managedOccupied: true, parallelOccupied: false, queuePending: false }],
    ["并行工作流", { managedOccupied: false, parallelOccupied: true, queuePending: false }],
    ["排队工作流", { managedOccupied: false, parallelOccupied: false, queuePending: true }],
  ])("does not globally block Teambition entry for unrelated %s occupancy", async (_label, workflowAdmission) => {
    const drawer = await openTeambitionTask({
      tasks: [teambitionTask],
      snapshot: { workflowAdmission },
      onStartTeambitionPlan: () => {},
    });
    const start = within(drawer).getByRole("button", {
      name: "进入工作台排障计划",
    }) as HTMLButtonElement;
    expect(start.disabled).toBe(false);
  });

  it("recovers the Teambition entry after refreshing an unknown workflow admission", async () => {
    const drawer = await openTeambitionTask({
      tasks: [teambitionTask],
      snapshot: { workflowAdmission: null },
      onStartTeambitionPlan: () => {},
    });
    const start = () =>
      within(
        screen.getByRole("dialog", { name: "排查昨日订单下降 任务详情" }),
      ).getByRole("button", {
        name: "进入工作台排障计划",
      }) as HTMLButtonElement;
    expect(start().disabled).toBe(true);
    expect(
      within(drawer).getByText("尚未核实工作流占用状态，请刷新看板后再试。"),
    ).toBeTruthy();

    mocks.invoke.mockImplementation((command: string) =>
      Promise.resolve(
        command === "workflow_snapshot"
          ? emptyWorkflowSnapshot
          : {
              ...snapshot,
              revision: 8,
              tasks: [teambitionTask],
              worktrees: [],
              attempts: [],
              taskEvents: [],
              reviewComments: [],
              workflowAdmission: {
                managedOccupied: false,
                parallelOccupied: false,
                queuePending: false,
              },
            },
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "刷新看板" }));
    await waitFor(() => expect(start().disabled).toBe(false));
  });
});
