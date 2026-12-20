// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import BoardPanel from "./BoardPanel";
import type { BoardSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  drawerRenders: 0,
  drawerProps: [] as Array<{
    mutate: unknown;
    worktrees: unknown;
    attempts: unknown;
    comments: unknown;
    events: unknown;
  }>,
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

// Count committed drawer renders through the same shallow memo contract as the
// real `export default memo(BoardDetailDrawer)`: this wrapper is only invoked
// when BoardPanel passes a prop whose reference changed, and it renders the
// real drawer with those props.
vi.mock("./BoardDetailDrawer", async () => {
  const React = await import("react");
  const actual = await vi.importActual<typeof import("./BoardDetailDrawer")>(
    "./BoardDetailDrawer",
  );
  const Drawer = actual.default;
  type Props = ComponentProps<typeof Drawer>;
  function CountedDrawer(props: Props) {
    mocks.drawerRenders += 1;
    mocks.drawerProps.push({
      mutate: props.mutate,
      worktrees: props.worktrees,
      attempts: props.attempts,
      comments: props.comments,
      events: props.events,
    });
    return React.createElement(Drawer, props);
  }
  return { default: React.memo(CountedDrawer) };
});

const project = { id: "project-1", name: "Demo", path: "E:\\Demo" };
const draft = {
  projectId: project.id,
  goal: "实现看板",
  owner: "主 Agent",
  scope: "",
  outputDir: ".",
};

const snapshot: BoardSnapshot = {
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

const emptySnapshot: BoardSnapshot = {
  revision: 1,
  schemaVersion: 1,
  tasks: [
    {
      ...snapshot.tasks[0],
      status: "Todo",
      activeAttemptId: null,
    },
  ],
  worktrees: [],
  attempts: [],
  taskEvents: [],
  reviewComments: [],
};

const emptyWorkflowSnapshot = { revision: 0, graphs: [] };

type Snapshot = BoardSnapshot;

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

/** Mock a board where the first read returns `initial`, later reads wait for `refresh`. */
function mockBoardReads(initial: Snapshot, refresh: Promise<Snapshot>) {
  let boardReads = 0;
  mocks.invoke.mockImplementation((command: string) => {
    if (command === "workflow_snapshot") {
      return Promise.resolve(emptyWorkflowSnapshot);
    }
    if (command === "board_snapshot") {
      boardReads += 1;
      return boardReads === 1 ? Promise.resolve(initial) : refresh;
    }
    return Promise.resolve(initial);
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.drawerRenders = 0;
  mocks.drawerProps = [];
  mocks.listen.mockImplementation(async () => () => undefined);
});
afterEach(() => cleanup());

async function openTask(cardName: RegExp) {
  render(
    <BoardPanel
      projects={[project]}
      draft={draft}
      onOpenWorktreeReview={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "打开看板" }));
  await screen.findByText("实现看板");
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "刷新看板" })).toBeTruthy(),
  );
  fireEvent.click(screen.getByRole("button", { name: cardName }));
  await screen.findByRole("dialog", { name: "实现看板 任务详情" });
  await waitFor(() => expect(mocks.drawerRenders).toBeGreaterThan(0));
}

describe("BoardPanel drawer memoization", () => {
  it("does not re-render the drawer while a manual refresh only toggles loading", async () => {
    const refresh = deferred<Snapshot>();
    mockBoardReads(snapshot, refresh.promise);
    await openTask(/实现看板.*1 个 Worktree/);
    const rendersAfterOpen = mocks.drawerRenders;
    const propsAfterOpen = mocks.drawerProps[mocks.drawerProps.length - 1];

    fireEvent.click(screen.getByRole("button", { name: "刷新看板" }));
    expect(screen.getByRole("button", { name: "读取中…" })).toBeTruthy();
    expect(mocks.drawerRenders).toBe(rendersAfterOpen);

    refresh.resolve(snapshot);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "刷新看板" })).toBeTruthy(),
    );
    expect(mocks.drawerRenders).toBe(rendersAfterOpen);
    expect(mocks.drawerProps[mocks.drawerProps.length - 1].mutate).toBe(
      propsAfterOpen.mutate,
    );
  });

  it("keeps the empty-list and mutate props by reference for a task without rows", async () => {
    const refresh = deferred<Snapshot>();
    mockBoardReads(emptySnapshot, refresh.promise);
    await openTask(/实现看板.*0 个 Worktree/);
    const rendersAfterOpen = mocks.drawerRenders;
    const propsAfterOpen = mocks.drawerProps[mocks.drawerProps.length - 1];
    expect(propsAfterOpen.worktrees).toEqual([]);
    expect(propsAfterOpen.attempts).toEqual([]);
    expect(propsAfterOpen.comments).toEqual([]);
    expect(propsAfterOpen.events).toEqual([]);

    fireEvent.click(screen.getByRole("button", { name: "刷新看板" }));
    expect(screen.getByRole("button", { name: "读取中…" })).toBeTruthy();
    expect(mocks.drawerRenders).toBe(rendersAfterOpen);

    refresh.resolve(emptySnapshot);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "刷新看板" })).toBeTruthy(),
    );
    expect(mocks.drawerRenders).toBe(rendersAfterOpen);
    const propsAfterRefresh = mocks.drawerProps[mocks.drawerProps.length - 1];
    for (const key of [
      "mutate",
      "worktrees",
      "attempts",
      "comments",
      "events",
    ] as const) {
      expect(propsAfterRefresh[key]).toBe(propsAfterOpen[key]);
    }
  });
});
