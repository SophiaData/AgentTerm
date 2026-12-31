// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

const counts = vi.hoisted(() => ({ cardRenders: 0 }));

// Count committed TaskCardView renders behind the same shallow memo contract as
// the real `export const TaskCard = memo(TaskCardView)`: the wrapper runs only
// when TaskCard props changed, and then renders the real view.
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

import { TaskCard } from "./TaskCard";
import { TeamReplyForm } from "./TeamReplyForm";
import { QueueList } from "./QueueList";
import type { AttemptEvent, WorkbenchView } from "./workbenchState";

const linkedSession = {
  id: "session-1",
  toolId: "claude",
  toolName: "Claude Code",
  projectPath: "/project",
};

const plannerStart: AttemptEvent = {
  id: "1:3:2:start",
  sequence: 10,
  attemptId: "1:3:2",
  stepId: "planner",
  state: "running",
  summary: "规划中",
  team: {},
};
const plannerReported: AttemptEvent = {
  ...plannerStart,
  id: "1:3:2:result",
  sequence: 11,
  state: "reported",
  summary: "规划已回报",
  team: {
    assignments: [
      {
        title: "核对模型差异",
        assignee: "数据工程师",
        acceptance: "交付差异清单",
      },
      { title: "补充回归", assignee: "测试工程师", acceptance: "新增测试通过" },
    ],
    sessionHash: "a".repeat(64),
  },
};
const agentBlocked: AttemptEvent = {
  id: "1:5:3:result",
  sequence: 13,
  attemptId: "1:5:3",
  stepId: "agent-1",
  state: "blocked",
  summary: "请确认要核对的范围",
  team: { sessionHash: "b".repeat(64) },
};

function blockedTeamView(): WorkbenchView {
  return {
    ledger: {
      revision: 5,
      generation: 1,
      capacity: 1,
      activeCount: 1,
      queueCount: 0,
      active: {
        taskId: "task-1",
        projectId: "/project",
        generation: 1,
        phase: "waitingInput",
        recoveryRequired: false,
        dispatchActive: false,
      },
      activeTasks: [
        {
          taskId: "task-1",
          projectId: "/project",
          generation: 1,
          phase: "waitingInput",
          recoveryRequired: false,
          dispatchActive: false,
        },
      ],
    },
    selectedTaskId: "task-1",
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
        steps: [{ id: "worker", title: "执行", assignee: "执行 Agent" }],
      },
      events: [plannerStart, plannerReported, agentBlocked],
      artifacts: [],
      sessionLink: { ...linkedSession },
    },
  };
}

const stableView = blockedTeamView();
const callbacks = {
  onReference: () => {},
  onPreview: () => {},
  onCancel: () => {},
  onRecover: () => {},
  onResumeAfterRecovery: () => {},
  onRefresh: () => {},
  onAssociateSession: () => {},
  onReassociateSession: () => {},
  onDispatch: () => {},
  onStop: () => {},
};

afterEach(() => {
  cleanup();
  counts.cardRenders = 0;
});

describe("TaskCard render boundaries", () => {
  it("keeps committed TaskCard renders out while the user drafts and submits a reply", async () => {
    const onReplyTeam = vi.fn().mockResolvedValue(true);
    await act(async () => {
      render(
        <TaskCard
          view={blockedTeamView()}
          busy={false}
          preview={null}
          projectName="Demo"
          currentSession={{ ...linkedSession }}
          onReplyTeam={onReplyTeam}
          {...callbacks}
        />,
      );
    });
    const afterMount = counts.cardRenders;
    expect(afterMount).toBeGreaterThan(0);
    const textarea = screen.getByLabelText("你的回复") as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "只核对给定材料" } });
    expect(textarea.value).toBe("只核对给定材料");
    expect(counts.cardRenders).toBe(afterMount);
    await act(async () => {
      fireEvent.click(
        screen.getByRole("button", { name: "提交回复并重试当前步骤" }),
      );
    });
    expect(onReplyTeam).toHaveBeenCalledWith("只核对给定材料");
    expect(counts.cardRenders).toBe(afterMount);
  });

  it("skips TaskCardView for parent renders whose props did not change and runs on busy change", () => {
    function Harness({ busy }: { busy: boolean }) {
      return (
        <TaskCard
          view={stableView}
          busy={busy}
          preview={null}
          projectName="Demo"
          currentSession={linkedSession}
          {...callbacks}
        />
      );
    }
    const { rerender } = render(<Harness busy={false} />);
    const afterMount = counts.cardRenders;
    rerender(<Harness busy={false} />);
    expect(counts.cardRenders).toBe(afterMount);
    rerender(<Harness busy={true} />);
    expect(counts.cardRenders).toBe(afterMount + 1);
  });

  it("exports the hot subviews as React.memo boundaries", async () => {
    const actual =
      await vi.importActual<typeof import("./TaskCard")>("./TaskCard");
    const memoTag = Symbol.for("react.memo");
    for (const component of [actual.TaskCard, TeamReplyForm, QueueList]) {
      expect((component as unknown as { $$typeof: symbol }).$$typeof).toBe(
        memoTag,
      );
    }
  });
});
