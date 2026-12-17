// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WorktreeReviewPanel from "./WorktreeReviewPanel";
import type { WorktreeReview } from "./types";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

const annotation = {
  filePath: "src/main.rs",
  line: 12,
  side: "new" as const,
  text: "检查这个分支条件",
};

const review: WorktreeReview = {
  worktree: {
    id: "wt-review",
    projectId: "project-1",
    projectPath: "E:\\Data",
    path: "E:\\AgentTerm\\worktrees\\review",
    branch: "agent/review",
    baseSha: "abc123",
    status: "modified",
  },
  files: [],
  untrackedFiles: ["src/new-file.rs"],
  annotations: [annotation],
};

const props = {
  project: { id: "project-1", name: "Data", path: "E:\\Data" },
  currentSession: {
    info: {
      id: "source-session",
      toolId: "claude",
      toolName: "Claude Code",
      projectPath: "E:\\Data",
    },
    label: "Claude Code",
    titleSource: "default" as const,
    running: true,
    statusUnknown: false,
    exitReason: null,
    closeError: null,
  },
  onClose: vi.fn(),
  onNotice: vi.fn(),
  tools: [],
  onStartHandoff: vi.fn(async () => true),
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.invoke.mockResolvedValue(review);
});

afterEach(() => cleanup());

describe("WorktreeReviewPanel", () => {
  it("only opens or creates a Worktree after an explicit button click", async () => {
    mocks.invoke.mockResolvedValueOnce({
      ...review,
      worktree: { ...review.worktree, branch: "agent/feature-one" },
    });
    render(<WorktreeReviewPanel {...props} />);

    expect(mocks.invoke).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText("任务标识"), {
      target: { value: "feature-one" },
    });
    expect(mocks.invoke).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "打开/创建 Worktree" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("worktree_open_or_create", {
        projectId: "project-1",
        taskId: "feature-one",
        sessionId: "source-session",
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "刷新 Diff" }));
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
  });

  it("shows untracked files and saved annotations and deletes a selected annotation", async () => {
    mocks.invoke
      .mockResolvedValueOnce(review)
      .mockResolvedValueOnce({ ...review, annotations: [] });
    render(<WorktreeReviewPanel {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "打开/创建 Worktree" }));

    expect(await screen.findByText("src/new-file.rs")).toBeTruthy();
    expect(screen.getByText(annotation.text)).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "删除批注 src/main.rs:12" }),
    );

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenLastCalledWith(
        "worktree_remove_annotation",
        {
          worktreeId: "wt-review",
          sessionId: "source-session",
          ...annotation,
        },
      ),
    );
    await waitFor(() => expect(screen.queryByText(annotation.text)).toBeNull());
  });
});
