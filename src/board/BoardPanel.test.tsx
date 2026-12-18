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

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

const project = { id: "project-1", name: "Demo", path: "E:\\Demo" };
const draft = {
  projectId: project.id,
  goal: "实现看板",
  owner: "主 Agent",
  scope: "",
  outputDir: ".",
};
const snapshot = {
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
  schemaVersion: 1,
  tasks: [{ ...snapshot.tasks[0], status: "Todo", activeAttemptId: null }],
  worktrees: [],
  attempts: [],
  taskEvents: [],
  reviewComments: [],
};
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

beforeEach(() => {
  vi.clearAllMocks();
  mocks.invoke.mockResolvedValue(snapshot);
});
afterEach(() => cleanup());

async function openTask() {
  render(<BoardPanel projects={[project]} draft={draft} />);
  fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
  await screen.findByText("实现看板");
  fireEvent.click(
    screen.getByRole("button", { name: /实现看板.*1 个 Worktree/ }),
  );
  return screen.findByRole("dialog", { name: "实现看板 任务详情" });
}

describe("BoardPanel", () => {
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
    mocks.invoke.mockImplementation((command: string) =>
      command === "board_human_finalize"
        ? Promise.reject(new Error("终审失败"))
        : Promise.resolve(snapshot),
    );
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
    mocks.invoke.mockImplementation((command: string) =>
      command === "board_export_json"
        ? Promise.resolve("E:/AgentTerm/export.json")
        : Promise.resolve(inProgressSnapshot),
    );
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

  it("collapses empty worktree, comment and event sections into one-line add entries", async () => {
    mocks.invoke.mockResolvedValue(emptySnapshot);
    render(<BoardPanel projects={[project]} draft={draft} />);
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
    render(<BoardPanel projects={[project]} draft={draft} />);
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("暂无活跃 Worktree");
    fireEvent.click(
      screen.getByRole("button", { name: /实现看板.*0 个 Worktree/ }),
    );
    const drawer = await screen.findByRole("dialog", {
      name: "实现看板 任务详情",
    });

    expect(within(drawer).getByText("无批注")).toBeTruthy();
    expect(within(drawer).getByText("请先挂载 Worktree")).toBeTruthy();
    expect(
      within(drawer).queryByRole("button", { name: "添加批注" }),
    ).toBeNull();
    expect(within(drawer).queryByLabelText("批注内容")).toBeNull();
  });

  it("shows active worktree ownership and opens the matching task with focus", async () => {
    mocks.invoke.mockResolvedValue(overviewSnapshot);
    render(<BoardPanel projects={[project]} draft={draft} />);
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
});
