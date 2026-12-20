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
import WorktreeReviewPanel from "./WorktreeReviewPanel";
import type { WorktreeReview, WorktreeReviewTarget } from "./types";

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

const reviewWithDiff: WorktreeReview = {
  ...review,
  worktree: {
    ...review.worktree,
    branch: "feature/linked",
    path: "E:\\Data\\.worktrees\\linked",
  },
  files: [
    {
      path: "src/main.rs",
      hunks: [
        {
          header: "@@ -10,2 +10,2 @@",
          lines: [
            {
              kind: "context",
              oldLine: 10,
              newLine: 11,
              text: "fn main() {",
            },
            {
              kind: "add",
              oldLine: null,
              newLine: 12,
              text: "检查目标行",
            },
          ],
        },
      ],
    },
  ],
};

function reviewWithAddText(
  text: string,
  worktreeId = review.worktree.id,
): WorktreeReview {
  return {
    ...reviewWithDiff,
    worktree: { ...reviewWithDiff.worktree, id: worktreeId },
    files: reviewWithDiff.files.map((file) => ({
      ...file,
      hunks: file.hunks.map((hunk) => ({
        ...hunk,
        lines: hunk.lines.map((line) =>
          line.kind === "add" ? { ...line, text } : line,
        ),
      })),
    })),
  };
}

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
        attachedWorktree: null,
        scope: "unstaged",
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

  it("opens an externally linked Worktree and highlights the requested diff line", async () => {
    mocks.invoke.mockResolvedValueOnce(reviewWithDiff);
    const target: WorktreeReviewTarget = {
      requestId: 1,
      projectId: "project-1",
      worktreeId: "wt-linked",
      path: "E:\\Data\\.worktrees\\linked",
      branch: "feature/linked",
      location: {
        filePath: "src/main.rs",
        line: 12,
        side: "new",
      },
    };
    render(<WorktreeReviewPanel {...props} target={target} />);

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("worktree_open_or_create", {
        projectId: "project-1",
        taskId: "wt-linked",
        sessionId: "source-session",
        attachedWorktree: {
          id: "wt-linked",
          path: "E:\\Data\\.worktrees\\linked",
          branch: "feature/linked",
        },
        scope: "unstaged",
      }),
    );
    expect(await screen.findByText("已定位 src/main.rs:12")).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: /检查目标行/ })
        .getAttribute("aria-current"),
    ).toBe("location");
  });

  it("matches an old-side annotation by oldLine when context lines have shifted", async () => {
    mocks.invoke.mockResolvedValueOnce(reviewWithDiff);
    render(
      <WorktreeReviewPanel
        {...props}
        target={{
          requestId: 2,
          projectId: "project-1",
          worktreeId: "wt-linked",
          path: "E:\\Data\\.worktrees\\linked",
          branch: "feature/linked",
          location: {
            filePath: "src/main.rs",
            line: 10,
            side: "old",
          },
        }}
      />,
    );

    expect(await screen.findByText("已定位 src/main.rs:10")).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: /fn main/ })
        .getAttribute("aria-current"),
    ).toBe("location");
  });

  it("guards Worktree form keys during IME composition and keeps one primary action", async () => {
    mocks.invoke.mockResolvedValueOnce(reviewWithDiff);
    const view = render(<WorktreeReviewPanel {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "打开/创建 Worktree" }));
    const line = await screen.findByRole("button", { name: /检查目标行/ });
    fireEvent.click(line);
    const textarea =
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见");

    const composingEnter = createEvent.keyDown(textarea, {
      key: "Enter",
      code: "Enter",
      isComposing: true,
    });
    fireEvent(textarea, composingEnter);
    expect(composingEnter.defaultPrevented).toBe(true);
    const composingEscape = createEvent.keyDown(textarea, {
      key: "Escape",
      code: "Escape",
      keyCode: 229,
    });
    fireEvent(textarea, composingEscape);
    expect(composingEscape.defaultPrevented).toBe(true);
    expect(props.onClose).not.toHaveBeenCalled();
    expect(view.container.querySelectorAll(".primary-button")).toHaveLength(1);
    expect(screen.getByRole("button", { name: "保存批注" }).className).toBe(
      "ghost-button",
    );
  });

  it("switches between all three real diff scopes", async () => {
    mocks.invoke.mockResolvedValueOnce(reviewWithDiff);
    render(<WorktreeReviewPanel {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "打开/创建 Worktree" }));
    await screen.findByRole("button", { name: /检查目标行/ });

    fireEvent.click(screen.getByRole("tab", { name: "Loop Checkpoint" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("worktree_snapshot", {
        worktreeId: "wt-review",
        scope: "loopCheckpoint",
      }),
    );
    fireEvent.click(screen.getByRole("tab", { name: "Branch vs Base" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("worktree_snapshot", {
        worktreeId: "wt-review",
        scope: "branchBase",
      }),
    );
  });

  it("sends a line anchor as QUEUE_NEXT_TURN by default and allows interrupt mode", async () => {
    const target: WorktreeReviewTarget = {
      requestId: 9,
      projectId: "project-1",
      worktreeId: "wt-review",
      path: "E:\\AgentTerm\\worktrees\\review",
      branch: "feature/linked",
      runId: "run-linked",
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "worktree_open_or_create") return reviewWithDiff;
      if (command === "worktree_add_annotation") return reviewWithDiff;
      if (command === "workflow_interject") return {};
      return review;
    });
    render(<WorktreeReviewPanel {...props} target={target} />);

    const line = await screen.findByRole("button", { name: /检查目标行/ });
    fireEvent.click(line);
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "补一个边界测试" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "发送插话" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_interject", {
        request: expect.objectContaining({
          runId: "run-linked",
          mode: "QUEUE_NEXT_TURN",
          instruction: expect.stringContaining(
            "src/main.rs:12 (new)：补一个边界测试",
          ),
        }),
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: /检查目标行/ }));
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "立即停止并处理这个分支" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "中断并转向" }));
    fireEvent.click(screen.getByRole("button", { name: "发送插话" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "workflow_interject",
        expect.objectContaining({
          request: expect.objectContaining({
            runId: "run-linked",
            mode: "INTERRUPT_AND_STEER",
          }),
        }),
      ),
    );
  });

  it("scopes the run lookup to the worktree and reports a truncated run window", async () => {
    const target: WorktreeReviewTarget = {
      requestId: 11,
      projectId: "project-1",
      worktreeId: "wt-review",
      path: "E:\\AgentTerm\\worktrees\\review",
      branch: "feature/linked",
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "bot_comms_list") {
        return {
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          runs: [
            {
              id: "run-window-edge",
              worktreeId: "wt-review",
              taskId: "task-review",
              status: "PAUSED",
            },
          ],
          runsTruncated: true,
          leases: [],
        };
      }
      if (command === "worktree_open_or_create") return reviewWithDiff;
      return review;
    });
    render(<WorktreeReviewPanel {...props} target={target} />);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("bot_comms_list", {
        query: { limit: 200, worktreeId: "wt-review" },
      }),
    );
    expect(
      await screen.findByText(
        "该 Worktree 的自动化运行超过 200 条，仅从最近 200 条中匹配可插话的 Run。",
      ),
    ).toBeTruthy();
  });

  it("selects this worktree's RUNNING run from the scoped lookup for interjection", async () => {
    const target: WorktreeReviewTarget = {
      requestId: 12,
      projectId: "project-1",
      worktreeId: "wt-review",
      path: "E:\\AgentTerm\\worktrees\\review",
      branch: "feature/linked",
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "bot_comms_list") {
        return {
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          runs: [
            {
              id: "run-other-newest",
              worktreeId: "wt-other",
              taskId: "task-other",
              status: "RUNNING",
            },
            {
              id: "run-review-paused",
              worktreeId: "wt-review",
              taskId: "task-review",
              status: "PAUSED",
            },
            {
              id: "run-review-live",
              worktreeId: "wt-review",
              taskId: "task-review",
              status: "RUNNING",
            },
          ],
          runsTruncated: false,
          leases: [],
        };
      }
      if (command === "worktree_open_or_create") return reviewWithDiff;
      if (command === "worktree_add_annotation") return reviewWithDiff;
      if (command === "workflow_interject") return {};
      return review;
    });
    render(<WorktreeReviewPanel {...props} target={target} />);
    const line = await screen.findByRole("button", { name: /检查目标行/ });
    fireEvent.click(line);
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "补一个边界测试" } },
    );
    const send = screen.getByRole("button", {
      name: "发送插话",
    }) as HTMLButtonElement;
    await waitFor(() => expect(send.title).toBe(""));
    expect(
      screen.queryByText(/该 Worktree 的自动化运行超过 200 条/),
    ).toBeNull();
    fireEvent.click(send);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_interject", {
        request: expect.objectContaining({
          runId: "run-review-live",
          mode: "QUEUE_NEXT_TURN",
        }),
      }),
    );
  });

  it("clears the previous run id as soon as the target switches to another worktree", async () => {
    const target: WorktreeReviewTarget = {
      requestId: 21,
      projectId: "project-1",
      worktreeId: "wt-review",
      path: "E:\\AgentTerm\\worktrees\\review",
      branch: "feature/linked",
      runId: "run-previous",
    };
    let releaseNext!: () => void;
    mocks.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { worktreeId?: string };
          if (query.worktreeId === "wt-next") {
            await new Promise<void>((resolve) => {
              releaseNext = resolve;
            });
            return {
              revision: 1,
              seq: 0,
              comms: [],
              policies: [],
              runs: [
                {
                  id: "run-next",
                  worktreeId: "wt-next",
                  taskId: "task-review",
                  status: "RUNNING",
                },
              ],
              leases: [],
            };
          }
        }
        if (command === "worktree_add_annotation") return reviewWithDiff;
        if (command === "workflow_interject") return {};
        return reviewWithDiff;
      },
    );
    const { rerender } = render(
      <WorktreeReviewPanel {...props} target={target} />,
    );
    const line = await screen.findByRole("button", { name: /检查目标行/ });
    fireEvent.click(line);
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "改用新运行" } },
    );
    const send = () =>
      screen.getByRole("button", { name: "发送插话" }) as HTMLButtonElement;
    await waitFor(() => expect(send().title).toBe(""));

    const next: WorktreeReviewTarget = {
      requestId: target.requestId,
      projectId: "project-1",
      worktreeId: "wt-next",
      path: target.path,
      branch: "feature/next",
    };
    rerender(<WorktreeReviewPanel {...props} target={next} />);
    await waitFor(() => expect(send().disabled).toBe(true));
    expect(send().title).toBe("当前 Worktree 没有可插话的工作流 Run");
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "workflow_interject",
      expect.anything(),
    );

    releaseNext();
    await waitFor(() => expect(send().title).toBe(""));
    expect(send().disabled).toBe(false);
    fireEvent.click(send());
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_interject", {
        request: expect.objectContaining({
          runId: "run-next",
          mode: "QUEUE_NEXT_TURN",
        }),
      }),
    );
  });

  it("keeps the runId of a target that brings its own run when the previous worktree lookup resolves late", async () => {
    let resolvePrevious!: (value: unknown) => void;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { worktreeId?: string };
          if (query.worktreeId === "wt-slow") {
            return new Promise((resolve) => {
              resolvePrevious = resolve;
            });
          }
        }
        if (command === "workflow_interject") return Promise.resolve({});
        return Promise.resolve(reviewWithDiff);
      },
    );
    const slow: WorktreeReviewTarget = {
      requestId: 41,
      projectId: "project-1",
      worktreeId: "wt-slow",
      path: "E:\\AgentTerm\\worktrees\\slow",
      branch: "feature/slow",
    };
    const { rerender } = render(
      <WorktreeReviewPanel {...props} target={slow} />,
    );
    await waitFor(() => expect(resolvePrevious).toBeTypeOf("function"));
    fireEvent.click(await screen.findByRole("button", { name: /检查目标行/ }));
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "别发错 Worktree" } },
    );
    const send = () =>
      screen.getByRole("button", { name: "发送插话" }) as HTMLButtonElement;
    expect(send().disabled).toBe(true);

    const withOwnRun: WorktreeReviewTarget = {
      requestId: slow.requestId,
      projectId: "project-1",
      worktreeId: "wt-own-run",
      path: slow.path,
      branch: "feature/own-run",
      runId: "run-B",
    };
    rerender(<WorktreeReviewPanel {...props} target={withOwnRun} />);
    await waitFor(() => expect(send().disabled).toBe(false));
    expect(send().title).toBe("");

    await act(async () => {
      resolvePrevious({
        revision: 1,
        seq: 0,
        comms: [],
        policies: [],
        runs: [
          {
            id: "run-A",
            worktreeId: "wt-slow",
            taskId: "task-review",
            status: "RUNNING",
          },
        ],
        leases: [],
      });
      await Promise.resolve();
    });

    expect(send().disabled).toBe(false);
    expect(send().title).toBe("");
    fireEvent.click(send());
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_interject", {
        request: expect.objectContaining({
          runId: "run-B",
          mode: "QUEUE_NEXT_TURN",
        }),
      }),
    );
    expect(mocks.invoke).not.toHaveBeenCalledWith("workflow_interject", {
      request: expect.objectContaining({ runId: "run-A" }),
    });
  });

  it("does not revive a runId when a cleared target's previous lookup resolves late", async () => {
    let resolvePrevious!: (value: unknown) => void;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "bot_comms_list") {
          const query = (args?.query ?? {}) as { worktreeId?: string };
          if (query.worktreeId === "wt-slow") {
            return new Promise((resolve) => {
              resolvePrevious = resolve;
            });
          }
        }
        if (command === "workflow_interject") return Promise.resolve({});
        return Promise.resolve(reviewWithDiff);
      },
    );
    const slow: WorktreeReviewTarget = {
      requestId: 42,
      projectId: "project-1",
      worktreeId: "wt-slow",
      path: "E:\\AgentTerm\\worktrees\\slow",
      branch: "feature/slow",
    };
    const { rerender } = render(
      <WorktreeReviewPanel {...props} target={slow} />,
    );
    await waitFor(() => expect(resolvePrevious).toBeTypeOf("function"));
    fireEvent.click(await screen.findByRole("button", { name: /检查目标行/ }));
    fireEvent.change(
      screen.getByPlaceholderText("写给当前 Agent 的定向修复意见"),
      { target: { value: "清空目标后不该可发送" } },
    );
    const send = () =>
      screen.getByRole("button", { name: "发送插话" }) as HTMLButtonElement;
    expect(send().disabled).toBe(true);

    rerender(<WorktreeReviewPanel {...props} target={null} />);
    expect(send().disabled).toBe(true);

    await act(async () => {
      resolvePrevious({
        revision: 1,
        seq: 0,
        comms: [],
        policies: [],
        runs: [
          {
            id: "run-A",
            worktreeId: "wt-slow",
            taskId: "task-review",
            status: "RUNNING",
          },
        ],
        leases: [],
      });
      await Promise.resolve();
    });

    expect(send().disabled).toBe(true);
    expect(send().title).toBe("当前 Worktree 没有可插话的工作流 Run");
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "workflow_interject",
      expect.anything(),
    );
  });

  it("keeps the newest Diff Scope snapshot when an older scope response resolves late", async () => {
    const loopReview = reviewWithAddText("Loop Checkpoint 的旧 diff");
    const branchReview = reviewWithAddText("Branch vs Base 的最新 diff");
    let resolveLoop!: (value: WorktreeReview) => void;
    let resolveBranch!: (value: WorktreeReview) => void;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "worktree_snapshot") {
          const scope = (args?.scope ?? "") as string;
          if (scope === "loopCheckpoint") {
            return new Promise<WorktreeReview>((resolve) => {
              resolveLoop = resolve;
            });
          }
          if (scope === "branchBase") {
            return new Promise<WorktreeReview>((resolve) => {
              resolveBranch = resolve;
            });
          }
        }
        return Promise.resolve(reviewWithDiff);
      },
    );
    render(<WorktreeReviewPanel {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "打开/创建 Worktree" }));
    await screen.findByRole("button", { name: /检查目标行/ });

    // Both clicks land before the loading state disables the tabs, so the two
    // worktree_snapshot requests are genuinely in flight together.
    await act(async () => {
      fireEvent.click(screen.getByRole("tab", { name: "Loop Checkpoint" }));
      fireEvent.click(screen.getByRole("tab", { name: "Branch vs Base" }));
    });
    await waitFor(() => expect(resolveLoop).toBeTypeOf("function"));
    expect(resolveBranch).toBeTypeOf("function");

    await act(async () => {
      resolveBranch(branchReview);
      await Promise.resolve();
    });
    expect(
      await screen.findByRole("button", { name: /Branch vs Base 的最新 diff/ }),
    ).toBeTruthy();

    await act(async () => {
      resolveLoop(loopReview);
      await Promise.resolve();
    });
    expect(
      screen.getByRole("button", { name: /Branch vs Base 的最新 diff/ }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /Loop Checkpoint 的旧 diff/ }),
    ).toBeNull();
  });

  async function openReviewRacingScope() {
    const initialReview = reviewWithAddText("初始 diff");
    const staleRefreshReview = reviewWithAddText("刷新后的旧 diff");
    const scopeReview = reviewWithAddText("Loop Checkpoint 的最新 diff");
    let openCalls = 0;
    let resolveRefresh!: (value: WorktreeReview | null) => void;
    let resolveScope!: (value: WorktreeReview) => void;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "worktree_open_or_create") {
          openCalls += 1;
          if (openCalls === 1) return Promise.resolve(initialReview);
          return new Promise<WorktreeReview | null>((resolve) => {
            resolveRefresh = resolve;
          });
        }
        if (command === "worktree_snapshot") {
          expect(args?.scope).toBe("loopCheckpoint");
          return new Promise<WorktreeReview>((resolve) => {
            resolveScope = resolve;
          });
        }
        if (command === "bot_comms_list") {
          return Promise.resolve({
            revision: 1,
            seq: 0,
            comms: [],
            policies: [],
            runs: [],
            leases: [],
          });
        }
        return Promise.resolve(reviewWithDiff);
      },
    );
    const target: WorktreeReviewTarget = {
      requestId: 71,
      projectId: "project-1",
      worktreeId: "wt-race",
      path: "E:\\AgentTerm\\worktrees\\race",
      branch: "feature/race",
    };
    render(<WorktreeReviewPanel {...props} target={target} />);
    expect(
      await screen.findByRole("button", { name: /初始 diff/ }),
    ).toBeTruthy();
    // Both clicks land before the loading state disables the tabs, so the
    // refresh's openReview and the new scope snapshot are genuinely in flight
    // together and resolve out of order.
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "刷新 Diff" }));
      fireEvent.click(screen.getByRole("tab", { name: "Loop Checkpoint" }));
    });
    await waitFor(() => expect(resolveRefresh).toBeTypeOf("function"));
    await waitFor(() => expect(resolveScope).toBeTypeOf("function"));
    return { staleRefreshReview, scopeReview, resolveRefresh, resolveScope };
  }

  it("keeps the newest Diff Scope snapshot when an in-flight openReview resolves after it", async () => {
    const { staleRefreshReview, scopeReview, resolveRefresh, resolveScope } =
      await openReviewRacingScope();

    await act(async () => {
      resolveScope(scopeReview);
      await Promise.resolve();
    });
    expect(
      await screen.findByRole("button", {
        name: /Loop Checkpoint 的最新 diff/,
      }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "准备中…" })).toBeNull();

    await act(async () => {
      resolveRefresh(staleRefreshReview);
      await Promise.resolve();
    });
    expect(
      screen.getByRole("button", { name: /Loop Checkpoint 的最新 diff/ }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /刷新后的旧 diff/ }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "准备中…" })).toBeNull();
  });

  it("keeps loading until the newest Diff Scope snapshot lands when a superseded openReview resolves early", async () => {
    const { staleRefreshReview, scopeReview, resolveRefresh, resolveScope } =
      await openReviewRacingScope();

    await act(async () => {
      resolveRefresh(staleRefreshReview);
      await Promise.resolve();
    });
    // The superseded openReview must neither replace the displayed review nor
    // clear the loading guard owned by the in-flight scope snapshot.
    expect(screen.getByRole("button", { name: "准备中…" })).toBeTruthy();
    expect(
      (
        screen.getByRole("tab", {
          name: "Loop Checkpoint",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      screen.queryByRole("button", { name: /刷新后的旧 diff/ }),
    ).toBeNull();
    expect(screen.getByRole("button", { name: /初始 diff/ })).toBeTruthy();

    await act(async () => {
      resolveScope(scopeReview);
      await Promise.resolve();
    });
    expect(
      await screen.findByRole("button", {
        name: /Loop Checkpoint 的最新 diff/,
      }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "准备中…" })).toBeNull();
    expect(
      (
        screen.getByRole("tab", {
          name: "Loop Checkpoint",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
    expect(
      screen.queryByRole("button", { name: /刷新后的旧 diff/ }),
    ).toBeNull();
  });

  it("keeps the newest target when a previous openReview resolves after the target switched", async () => {
    const oldReview = reviewWithAddText("旧 target 的 diff", "wt-old");
    const newReview = reviewWithAddText("新 target 的 diff", "wt-new");
    let resolveOld!: (value: WorktreeReview | null) => void;
    let openOldCalled = false;
    mocks.invoke.mockImplementation(
      (command: string, args?: Record<string, unknown>) => {
        if (command === "worktree_open_or_create") {
          const taskId = (args?.taskId ?? "") as string;
          if (taskId === "wt-old") {
            openOldCalled = true;
            return new Promise<WorktreeReview | null>((resolve) => {
              resolveOld = resolve;
            });
          }
          return Promise.resolve(newReview);
        }
        if (command === "bot_comms_list") {
          return Promise.resolve({
            revision: 1,
            seq: 0,
            comms: [],
            policies: [],
            runs: [],
            leases: [],
          });
        }
        return Promise.resolve(review);
      },
    );
    const oldTarget: WorktreeReviewTarget = {
      requestId: 61,
      projectId: "project-1",
      worktreeId: "wt-old",
      path: "E:\\AgentTerm\\worktrees\\old",
      branch: "feature/old",
    };
    const newTarget: WorktreeReviewTarget = {
      requestId: 62,
      projectId: "project-1",
      worktreeId: "wt-new",
      path: "E:\\AgentTerm\\worktrees\\new",
      branch: "feature/new",
    };
    const { rerender } = render(
      <WorktreeReviewPanel {...props} target={oldTarget} />,
    );
    await waitFor(() => expect(openOldCalled).toBe(true));

    rerender(<WorktreeReviewPanel {...props} target={newTarget} />);
    expect(
      await screen.findByRole("button", { name: /新 target 的 diff/ }),
    ).toBeTruthy();

    await act(async () => {
      resolveOld(oldReview);
      await Promise.resolve();
    });
    expect(
      screen.getByRole("button", { name: /新 target 的 diff/ }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /旧 target 的 diff/ }),
    ).toBeNull();
  });
});
