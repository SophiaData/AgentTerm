// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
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
      createdAt: 2,
    },
  ],
};
const inProgressSnapshot = {
  ...snapshot,
  tasks: [{ ...snapshot.tasks[0], status: "InProgress" }],
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.invoke.mockResolvedValue(snapshot);
});
afterEach(() => cleanup());

describe("BoardPanel", () => {
  it("renders all states, lease and review actions from the SQLite snapshot", async () => {
    render(<BoardPanel projects={[project]} draft={draft} />);
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    expect(await screen.findByText("实现看板")).toBeTruthy();
    for (const label of [
      "Todo",
      "In Progress",
      "In Review",
      "Blocked",
      "Done",
    ]) {
      expect(screen.getByText(label)).toBeTruthy();
    }
    expect(screen.getByText(/写者 lease-1/)).toBeTruthy();
    expect(screen.getByText(/ReviewerDecision/)).toBeTruthy();
    expect(screen.getByText(/src\/lib.rs:4/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "人工终审放行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_human_finalize", {
        taskId: "task-1",
      }),
    );
    expect(
      await screen.findByText("人工终审已放行，任务进入 Done。"),
    ).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps errors in the alert channel when a mutation fails", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "board_human_finalize"
        ? Promise.reject(new Error("终审失败"))
        : Promise.resolve(snapshot),
    );
    render(<BoardPanel projects={[project]} draft={draft} />);
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("实现看板");
    fireEvent.click(screen.getByRole("button", { name: "人工终审放行" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "终审失败",
    );
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("drives lease, Attempt, comment and explicit export commands", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "board_export_json"
        ? Promise.resolve("E:/AgentTerm/export.json")
        : Promise.resolve(inProgressSnapshot),
    );
    render(<BoardPanel projects={[project]} draft={draft} />);
    fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
    await screen.findByText("实现看板");

    fireEvent.click(screen.getByRole("button", { name: "释放写者租约" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_release_writer_lease", {
        worktreeId: "wt-1",
        leaseId: "lease-1",
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "启动 Coder" }));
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

    fireEvent.click(screen.getByRole("button", { name: "添加批注" }));
    fireEvent.change(screen.getByLabelText("批注文件路径"), {
      target: { value: "src/board.rs" },
    });
    fireEvent.change(screen.getByLabelText("批注行号"), {
      target: { value: "18" },
    });
    fireEvent.change(screen.getByLabelText("批注内容"), {
      target: { value: "请补边界测试" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存批注" }));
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

    fireEvent.click(screen.getByRole("button", { name: "导出 JSON" }));
    expect(
      await screen.findByText("看板 JSON 已导出：E:/AgentTerm/export.json"),
    ).toBeTruthy();
    expect(
      mocks.invoke.mock.calls.some(
        ([command]) => command === "board_export_json",
      ),
    ).toBe(true);
  });
});
