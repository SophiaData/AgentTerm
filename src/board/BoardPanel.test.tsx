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
    fireEvent.click(screen.getByRole("button", { name: "人工终审放行" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("board_human_finalize", {
        taskId: "task-1",
      }),
    );
  });
});
