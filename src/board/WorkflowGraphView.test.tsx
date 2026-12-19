// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WorkflowGraphView from "./WorkflowGraphView";
import type { AttemptRecord, BoardTask, WorktreeRecord } from "./types";
import type { WorkflowGraph, WorkflowSnapshot } from "./workflowTypes";

type ChangedPayload = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};
type ChangedHandler = (event: { payload: ChangedPayload }) => void;

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  unlisten: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const task: BoardTask = {
  id: "task-1",
  projectId: "project-1",
  title: "工作流任务",
  status: "InProgress",
  maxReviewRounds: 4,
  reviewRound: 1,
  humanApproved: false,
  activeAttemptId: "attempt-1",
  writerLeaseId: "lease-1",
  createdAt: 1,
  updatedAt: 2,
};

const worktrees: WorktreeRecord[] = [
  {
    id: "wt-code",
    taskId: task.id,
    path: "E:\\Demo\\.worktrees\\code",
    branch: "feature/code",
    writerLeaseId: "lease-1",
    archived: false,
  },
  {
    id: "wt-review",
    taskId: task.id,
    path: "E:\\Demo\\.worktrees\\review",
    branch: "feature/review",
    writerLeaseId: null,
    archived: false,
  },
];

const attempts: AttemptRecord[] = [
  {
    id: "attempt-1",
    taskId: task.id,
    worktreeId: "wt-code",
    role: "Coder",
    status: "Running",
    sessionId: "session-owner",
    summary: "Coder 执行中",
    startedAt: 1,
    endedAt: null,
  },
];

function graph(): WorkflowGraph {
  return {
    id: "graph-1",
    projectId: task.projectId,
    taskId: task.id,
    worktreeId: "wt-code",
    ownerSessionId: "session-owner",
    currentNodeId: "reviewer",
    nodes: [
      {
        id: "planner",
        kind: "bot",
        role: "Planner",
        projectId: task.projectId,
        taskId: task.id,
        worktreeId: "wt-code",
        sessionId: "workflow-task-1-planner",
      },
      {
        id: "coder",
        kind: "bot",
        role: "Coder",
        projectId: task.projectId,
        taskId: task.id,
        worktreeId: "wt-code",
        sessionId: "session-coder",
      },
      {
        id: "reviewer",
        kind: "bot",
        role: "Reviewer",
        projectId: task.projectId,
        taskId: task.id,
        worktreeId: "wt-review",
        sessionId: "session-reviewer",
      },
    ],
    edges: [
      {
        id: "handoff",
        fromNodeId: "planner",
        toNodeId: "coder",
        edgeType: "handoff",
        directionPermission: "coordinate",
        requiresHumanApproval: false,
        authorized: true,
      },
      {
        id: "parallel",
        fromNodeId: "planner",
        toNodeId: "reviewer",
        edgeType: "parallel",
        directionPermission: "coordinate",
        requiresHumanApproval: false,
        authorized: true,
      },
      {
        id: "review-forward",
        fromNodeId: "coder",
        toNodeId: "reviewer",
        edgeType: "review_loop",
        directionPermission: "read_only",
        requiresHumanApproval: false,
        authorized: true,
      },
      {
        id: "merge",
        fromNodeId: "reviewer",
        toNodeId: "coder",
        edgeType: "merge",
        directionPermission: "human_gate",
        requiresHumanApproval: true,
        authorized: true,
      },
      {
        id: "blocked-handoff",
        fromNodeId: "reviewer",
        toNodeId: "planner",
        edgeType: "handoff",
        directionPermission: "coordinate",
        requiresHumanApproval: false,
        authorized: false,
      },
    ],
  };
}

function snapshot(
  revision: number,
  events: WorkflowSnapshot["graphs"][number]["events"],
): WorkflowSnapshot {
  return {
    revision,
    graphs: [{ graph: graph(), events }],
  };
}

const upsertedEvent = {
  id: 1,
  graphId: "graph-1",
  kind: "graph_upserted",
  edgeId: null,
  fromNodeId: null,
  toNodeId: "planner",
  sessionId: "session-owner",
  createdAt: 10,
};
const advancedEvent = {
  id: 2,
  graphId: "graph-1",
  kind: "edge_advanced",
  edgeId: "repair",
  fromNodeId: "reviewer",
  toNodeId: "coder",
  sessionId: "session-reviewer",
  createdAt: 20,
};

let changedHandlers: Record<string, ChangedHandler[]> = {};

beforeEach(() => {
  vi.clearAllMocks();
  changedHandlers = {};
  mocks.invoke.mockImplementation((command: string) => {
    if (command === "workflow_snapshot") {
      return Promise.resolve({ revision: 0, graphs: [] });
    }
    if (command === "workflow_upsert") {
      return Promise.resolve({ revision: 1, graphs: [] });
    }
    throw new Error(`unexpected command: ${command}`);
  });
  mocks.listen.mockImplementation(
    async (eventName: string, handler: ChangedHandler) => {
      changedHandlers[eventName] = [
        ...(changedHandlers[eventName] ?? []),
        handler,
      ];
      return () => {
        changedHandlers[eventName] = (changedHandlers[eventName] ?? []).filter(
          (candidate) => candidate !== handler,
        );
        mocks.unlisten(eventName);
      };
    },
  );
});

afterEach(() => cleanup());

function emitChanged(eventName: string, payload: ChangedPayload) {
  for (const handler of [...(changedHandlers[eventName] ?? [])]) {
    handler({ payload });
  }
}

describe("WorkflowGraphView", () => {
  it("collapses the empty graph into one line and initializes the controlled three-role template", async () => {
    render(
      <WorkflowGraphView
        task={task}
        worktrees={worktrees}
        attempts={attempts}
        onOpenWorktree={vi.fn()}
      />,
    );

    const initialize = await screen.findByRole("button", {
      name: /暂无工作流图.*初始化 Planner → Coder → Reviewer/,
    });
    expect(screen.getAllByText("暂无工作流图")).toHaveLength(1);
    fireEvent.click(initialize);

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "workflow_upsert",
        expect.any(Object),
      ),
    );
    const call = mocks.invoke.mock.calls.find(
      ([command]) => command === "workflow_upsert",
    );
    const forwarded = call?.[1] as {
      binding: {
        projectId: string;
        taskId: string;
        worktreeId: string;
        sessionId: string;
        expectedRevision: number;
      };
      graph: WorkflowGraph;
    };
    expect(forwarded.binding).toEqual({
      projectId: "project-1",
      taskId: "task-1",
      worktreeId: "wt-code",
      sessionId: "workflow-task-1-planner",
      expectedRevision: 0,
    });
    expect(forwarded.graph.nodes.map((node) => node.role)).toEqual([
      "Planner",
      "Coder",
      "Reviewer",
    ]);
    expect(
      [...new Set(forwarded.graph.edges.map((edge) => edge.edgeType))].sort(),
    ).toEqual(["handoff", "merge", "review_loop"]);
    expect(
      forwarded.graph.edges.find((edge) => edge.edgeType === "handoff"),
    ).toMatchObject({ directionPermission: "coordinate" });
    expect(
      forwarded.graph.edges.find((edge) => edge.edgeType === "merge"),
    ).toMatchObject({
      directionPermission: "human_gate",
      requiresHumanApproval: true,
    });
  });

  it("renders three roles and four edge types, while only enabling the legal current-node action", async () => {
    const value = snapshot(5, [upsertedEvent]);
    mocks.invoke.mockImplementation((command: string) =>
      Promise.resolve(command === "workflow_snapshot" ? value : value),
    );
    const openWorktree = vi.fn();
    const view = render(
      <WorkflowGraphView
        task={task}
        worktrees={worktrees}
        attempts={attempts}
        onOpenWorktree={openWorktree}
      />,
    );

    const stage = await screen.findByLabelText(
      "Planner、Coder、Reviewer 工作流图",
    );
    expect(within(stage).getByText("Planner")).toBeTruthy();
    expect(within(stage).getByText("Coder")).toBeTruthy();
    expect(within(stage).getByText("Reviewer")).toBeTruthy();
    const edges = screen.getByLabelText("受控工作流边");
    expect(within(edges).getAllByText("handoff · 交接")).toHaveLength(2);
    expect(within(edges).getByText("parallel · 并行")).toBeTruthy();
    expect(within(edges).getByText("merge · 人工放行")).toBeTruthy();
    expect(within(edges).getAllByText("review_loop · 审阅返工")).toHaveLength(
      1,
    );
    expect(within(edges).getAllByText("需人工终审").length).toBeGreaterThan(0);
    expect(within(edges).getAllByText("未授权").length).toBeGreaterThan(0);
    expect(
      within(edges).queryByRole("button", { name: "推进 merge" }),
    ).toBeNull();
    expect(
      within(edges).queryByRole("button", { name: "推进 handoff" }),
    ).toBeNull();

    fireEvent.click(
      within(stage).getByRole("button", { name: /Reviewer.*活跃/ }),
    );
    expect(openWorktree).toHaveBeenCalledWith(worktrees[1]);
    expect(view.container.querySelectorAll(".primary-button")).toHaveLength(0);
  });

  it("advances a legal current-node review edge with the latest authoritative revision", async () => {
    const value = snapshot(5, [upsertedEvent]);
    value.graphs[0].graph.currentNodeId = "coder";
    mocks.invoke.mockResolvedValue(value);
    render(
      <WorkflowGraphView
        task={task}
        worktrees={worktrees}
        attempts={attempts}
        onOpenWorktree={vi.fn()}
      />,
    );
    const edges = await screen.findByLabelText("受控工作流边");
    const advance = within(edges).getByRole("button", {
      name: "推进 review_loop",
    });
    fireEvent.click(advance);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("workflow_advance", {
        binding: {
          projectId: "project-1",
          taskId: "task-1",
          worktreeId: "wt-code",
          sessionId: "session-coder",
          expectedRevision: 5,
        },
        graphId: "graph-1",
        edgeId: "review-forward",
      }),
    );
  });

  it("silently refreshes on monotonic workflow and board events and cleans up both listeners", async () => {
    const initial = snapshot(3, [upsertedEvent]);
    const refreshed = snapshot(4, [upsertedEvent, advancedEvent]);
    const resynced = snapshot(5, [
      upsertedEvent,
      advancedEvent,
      { ...advancedEvent, id: 3, edgeId: "merge", createdAt: 30 },
    ]);
    mocks.invoke
      .mockResolvedValueOnce(initial)
      .mockResolvedValueOnce(refreshed)
      .mockResolvedValueOnce(resynced);
    const view = render(
      <WorkflowGraphView
        task={task}
        worktrees={worktrees}
        attempts={attempts}
        onOpenWorktree={vi.fn()}
      />,
    );
    await screen.findByText("graph_upserted");
    mocks.invoke.mockClear();

    emitChanged("workflow:changed", { revision: 4, resync: false });
    expect(await screen.findByText("edge_advanced")).toBeTruthy();
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
    expect(screen.queryByText("读取工作流图…")).toBeNull();

    emitChanged("workflow:changed", { revision: 4, resync: false });
    await Promise.resolve();
    expect(mocks.invoke).toHaveBeenCalledTimes(1);

    emitChanged("board:changed", { resync: true });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenLastCalledWith("workflow_snapshot", {
        binding: {
          projectId: "project-1",
          taskId: "task-1",
          worktreeId: "wt-review",
          sessionId: "session-reviewer",
        },
      }),
    );

    view.unmount();
    expect(mocks.unlisten).toHaveBeenCalledWith("workflow:changed");
    expect(mocks.unlisten).toHaveBeenCalledWith("board:changed");
    expect(changedHandlers["workflow:changed"]).toHaveLength(0);
    expect(changedHandlers["board:changed"]).toHaveLength(0);
  });
});
