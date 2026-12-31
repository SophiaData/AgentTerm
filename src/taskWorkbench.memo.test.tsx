// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { useState, type ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

const counts = vi.hoisted(() => ({ cardRenders: 0, queueRenders: 0 }));
const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(async () => () => {}),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./board/BoardPanel", () => ({ default: () => null }));

vi.mock("./TaskCard", async () => {
  const React = await import("react");
  const actual =
    await vi.importActual<typeof import("./TaskCard")>("./TaskCard");
  type Props = ComponentProps<typeof actual.TaskCardView>;
  function CountedTaskCard(props: Props) {
    counts.cardRenders += 1;
    return React.createElement(actual.TaskCardView, props);
  }
  return { ...actual, TaskCard: React.memo(CountedTaskCard) };
});

vi.mock("./QueueList", async () => {
  const React = await import("react");
  const actual =
    await vi.importActual<typeof import("./QueueList")>("./QueueList");
  type Props = ComponentProps<typeof actual.QueueList>;
  function CountedQueueList(props: Props) {
    counts.queueRenders += 1;
    return React.createElement(actual.QueueList, props);
  }
  return { ...actual, QueueList: React.memo(CountedQueueList) };
});

import TaskWorkbench from "./TaskWorkbench";
import { emptyPlan, type WorkbenchView } from "./workbenchState";

type WorkbenchProps = ComponentProps<typeof TaskWorkbench>;
const projects: WorkbenchProps["projects"] = [
  { id: "/project", name: "project", path: "/project" },
];

function queuedView(revision = 7): WorkbenchView {
  return {
    ledger: {
      revision,
      generation: 0,
      capacity: 1,
      activeCount: 0,
      queueCount: 1,
      active: null,
      activeTasks: [],
    },
    selectedTaskId: null,
    document: null,
    queue: [
      {
        position: 1,
        state: "queued",
        taskId: "queued-ipc",
        projectId: "/project",
        requestId: "request-ipc",
        summary: "等待补全计划",
      },
    ],
  };
}

function activeQueuedView(revision = 7): WorkbenchView {
  const queued = queuedView(revision);
  const active = {
    taskId: "task-1",
    projectId: "/project",
    generation: 1,
    phase: "waitingInput",
    recoveryRequired: false,
    dispatchActive: false,
  };
  return {
    ...queued,
    ledger: {
      ...queued.ledger,
      generation: 1,
      activeCount: 1,
      active,
      activeTasks: [active],
    },
    selectedTaskId: "task-1",
  };
}

function Harness() {
  const [draft, setDraft] = useState(emptyPlan);
  return (
    <TaskWorkbench
      projects={projects}
      projectBusy={false}
      projectError={null}
      draft={draft}
      onDraftChange={setDraft}
      onAddProject={() => {}}
      onRefreshProjects={() => {}}
      currentSession={null}
      onOpenWorktreeReview={() => {}}
    />
  );
}

afterEach(() => {
  cleanup();
  invoke.mockReset();
  counts.cardRenders = 0;
  counts.queueRenders = 0;
});

describe("TaskWorkbench mounted render boundaries", () => {
  it("checks the actual TaskCard and QueueList exports for memoization", async () => {
    const { TaskCard } =
      await vi.importActual<typeof import("./TaskCard")>("./TaskCard");
    const { QueueList } =
      await vi.importActual<typeof import("./QueueList")>("./QueueList");
    for (const component of [TaskCard, QueueList]) {
      expect((component as { $$typeof?: symbol }).$$typeof).toBe(
        Symbol.for("react.memo"),
      );
      expect((component as { compare?: unknown }).compare).toBeNull();
    }
  });

  it("cancels the confirmed queue item with its identifiers and ledger revision", async () => {
    invoke.mockResolvedValue(queuedView(11));
    await act(async () => {
      render(<Harness />);
    });
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "取消排队" })).toBeTruthy(),
    );
    invoke.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "取消排队" }));
    expect(invoke).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "确认取消排队" }));
    });
    expect(invoke).toHaveBeenNthCalledWith(1, "cancel_queued_workbench_task", {
      taskId: "queued-ipc",
      requestId: "request-ipc",
      expectedRevision: 11,
    });
  });

  it("promotes with the refreshed revision without remounting the workbench", async () => {
    invoke
      .mockResolvedValueOnce(queuedView(7))
      .mockResolvedValue(queuedView(8));
    await act(async () => {
      render(<Harness />);
    });
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "刷新状态" })).toBeTruthy(),
    );
    expect(invoke).toHaveBeenNthCalledWith(1, "workbench_snapshot", undefined);
    expect(invoke).toHaveBeenCalledTimes(1);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "刷新状态" }));
    });
    expect(invoke).toHaveBeenNthCalledWith(2, "workbench_snapshot", undefined);
    expect(invoke).toHaveBeenCalledTimes(2);
    fireEvent.change(screen.getByLabelText("工作范围"), {
      target: { value: "只读核对队首" },
    });
    invoke.mockClear();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "补全计划并预留" }));
    });
    expect(screen.getByRole("button", { name: "补全并预留队首" })).toBeTruthy();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "补全并预留队首" }));
    });
    expect(invoke).toHaveBeenNthCalledWith(
      1,
      "prepare_and_promote_next_queued_workbench_task",
      {
        expectedRevision: 8,
        input: {
          projectId: "/project",
          goal: "等待补全计划",
          owner: "主 Agent",
          scope: "只读核对队首",
          outputDir: ".",
        },
      },
    );
  });

  it("keeps TaskCard and QueueList renders out while PlanForm edits the draft", async () => {
    invoke.mockImplementation(async () => activeQueuedView());
    await act(async () => {
      render(<Harness />);
    });
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "加入排队" })).toBeTruthy(),
    );
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "加入排队" }));
    });
    await waitFor(() => expect(screen.getByLabelText("任务目标")).toBeTruthy());
    expect(counts.cardRenders).toBeGreaterThan(0);
    expect(counts.queueRenders).toBeGreaterThan(0);
    const afterMount = { ...counts };
    const goal = screen.getByLabelText("任务目标") as HTMLTextAreaElement;
    fireEvent.change(goal, { target: { value: "核对订单差异" } });
    expect(goal.value).toBe("核对订单差异");
    expect(counts.cardRenders).toBe(afterMount.cardRenders);
    expect(counts.queueRenders).toBe(afterMount.queueRenders);
  });

  it("promotes the queue item with the newest draft when the ledger revision is unchanged", async () => {
    invoke.mockImplementation(async () => queuedView());
    await act(async () => {
      render(<Harness />);
    });
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "补全计划并预留" }),
      ).toBeTruthy(),
    );
    const goal = screen.getByLabelText("任务目标") as HTMLTextAreaElement;
    const scope = screen.getByLabelText("工作范围") as HTMLTextAreaElement;
    fireEvent.change(goal, { target: { value: "核对订单差异" } });
    fireEvent.change(scope, { target: { value: "只读分析" } });
    invoke.mockClear();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "补全计划并预留" }));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "补全并预留队首" }));
    });
    expect(invoke).toHaveBeenNthCalledWith(
      1,
      "prepare_and_promote_next_queued_workbench_task",
      {
        expectedRevision: 7,
        input: {
          projectId: "/project",
          goal: "核对订单差异",
          owner: "主 Agent",
          scope: "只读分析",
          outputDir: ".",
        },
      },
    );
  });
});
