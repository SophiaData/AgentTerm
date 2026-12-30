// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import TaskHistory from "./TaskHistory";
import type {
  TaskHistoryDetail,
  TaskHistoryItem,
  TaskHistoryPage,
} from "./workbenchState";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function item(
  taskId: string,
  generation: number,
  overrides: Partial<TaskHistoryItem> = {},
): TaskHistoryItem {
  return {
    taskId,
    generation,
    revision: 4,
    projectId: "/project",
    goal: `${taskId} 第 ${generation} 代`,
    owner: "数据工程师",
    scope: "只读核对交付",
    modifiedAtMs: 1_700_000_000_000,
    latestEventState: "reported",
    eventCount: 2,
    artifactCount: 1,
    evidenceState: "recorded",
    ...overrides,
  };
}

function detail(labels: string[]): TaskHistoryDetail {
  return {
    document: {
      revision: 6,
      plan: {
        taskId: "task-a",
        generation: 2,
        projectId: "/project",
        goal: "历史任务 B",
        owner: "数据工程师",
        scope: "核对历史计划、事件与产物",
        outputDir: "/project/out",
        steps: [
          { id: "worker", title: "执行", assignee: "执行 Agent" },
          { id: "reviewer", title: "独立验收", assignee: "验收 Agent" },
        ],
      },
      events: [
        {
          id: "2:2:0:start",
          sequence: 4,
          attemptId: "2:2:0",
          stepId: "worker",
          state: "running",
          summary: "已记录执行意图",
        },
        {
          id: "2:2:0:result",
          sequence: 5,
          attemptId: "2:2:0",
          stepId: "worker",
          state: "reported",
          summary: "结果已提交，等待人工核对",
        },
      ],
      artifacts: labels.map((label, index) => ({
        id: `artifact-${index + 1}`,
        relativePath: `report-${index + 1}.md`,
        sha256: `sha-${index + 1}`,
        bytes: 128,
        version: 1,
        label,
      })),
      evidence: {
        checkerVersion: "evidence-gate-v1",
        planSha256: "a".repeat(64),
        attemptSha256: "b".repeat(64),
        artifactSha256: "c".repeat(64),
        generatedAtMs: 1_700_000_001_000,
        workerPassed: true,
        reviewerPassed: true,
      },
    },
    evidenceState: "verified",
    artifacts: labels.map((_, index) => ({
      artifactId: `artifact-${index + 1}`,
      state: index === 0 ? "verified" : "unverified",
    })),
  };
}

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

describe("task history", () => {
  it("loads pages lazily, keeps same-id generations and marks the exact current item", async () => {
    const first: TaskHistoryPage = {
      items: [
        item("task-a", 2, { latestEventState: "running" }),
        item("task-a", 1, { evidenceState: "notRecorded" }),
      ],
      nextCursor: {
        modifiedAtMs: 1_699_999_999_000,
        fileName: "agentterm-task-cursor-2.log",
      },
      total: 3,
      unreadableCount: 1,
    };
    const second: TaskHistoryPage = {
      items: [item("task-b", 4)],
      total: 3,
      unreadableCount: 2,
    };
    invoke.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    render(
      <TaskHistory
        currentTask={{
          taskId: "task-a",
          generation: 2,
          projectId: "/project",
        }}
      />,
    );
    expect(invoke).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(screen.getByText("task-a 第 2 代")).toBeTruthy(),
    );
    expect(invoke).toHaveBeenNthCalledWith(1, "task_history_list", {
      cursor: null,
      limit: 20,
    });
    expect(screen.getAllByText("当前账本任务")).toHaveLength(1);
    expect(screen.getByText("末次状态 执行意图已登记")).toBeTruthy();
    expect(screen.getByText(/本次跳过 1 个不可读项/)).toBeTruthy();
    expect(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 1 代历史",
      }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "加载更多" }));
    await waitFor(() =>
      expect(screen.getByText("task-b 第 4 代")).toBeTruthy(),
    );
    expect(invoke).toHaveBeenNthCalledWith(2, "task_history_list", {
      cursor: first.nextCursor,
      limit: 20,
    });
    expect(screen.queryByRole("button", { name: "加载更多" })).toBeNull();
    expect(screen.getByText(/本次跳过 3 个不可读项/)).toBeTruthy();
  });

  it("renders verifiable detail and readonly preview while ignoring a late old detail", async () => {
    const first: TaskHistoryPage = {
      items: [item("task-a", 1), item("task-a", 2, { goal: "历史任务 B" })],
      total: 2,
    };
    invoke.mockResolvedValueOnce(first);
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(screen.getByText("历史任务 B")).toBeTruthy(),
    );

    let resolveOld!: (value: TaskHistoryDetail) => void;
    let resolveCurrent!: (value: TaskHistoryDetail) => void;
    const oldDetail = new Promise<TaskHistoryDetail>((resolve) => {
      resolveOld = resolve;
    });
    const currentDetail = new Promise<TaskHistoryDetail>((resolve) => {
      resolveCurrent = resolve;
    });
    invoke
      .mockImplementationOnce(() => oldDetail)
      .mockImplementationOnce(() => currentDetail);

    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 1 代历史",
      }),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 2 代历史",
      }),
    );
    const current = detail(["历史报告", "不可核验文件"]);
    await act(async () => {
      resolveCurrent(current);
      await currentDetail;
    });
    await waitFor(() =>
      expect(screen.getByText("证据已核验")).toBeTruthy(),
    );
    expect(screen.getByText("结果已提交")).toBeTruthy();
    expect(screen.getByText("核对历史计划、事件与产物")).toBeTruthy();
    expect(screen.getByText("当前文件内容与登记摘要一致")).toBeTruthy();
    expect(screen.getByText("当前文件内容不可核验")).toBeTruthy();
    expect(screen.queryByText("已完成")).toBeNull();
    expect(screen.queryByText("已取消")).toBeNull();

    const artifactItems = screen.getAllByRole("listitem").filter((node) =>
      node.textContent?.includes("历史报告"),
    );
    expect(artifactItems).toHaveLength(1);
    const previewButtons = within(artifactItems[0]).getAllByRole("button", {
      name: "只读预览",
    });
    expect(previewButtons[0].hasAttribute("disabled")).toBe(false);

    const old = detail(["旧报告"]);
    old.document.plan.goal = "过期旧详情";
    await act(async () => {
      resolveOld(old);
      await oldDetail;
    });
    expect(screen.queryByText("过期旧详情")).toBeNull();
    expect(screen.getByText("历史任务 B")).toBeTruthy();

    invoke.mockResolvedValueOnce({
      id: "artifact-1",
      sha256: "sha-1",
      content: "SELECT 1;",
      canRefreshQuery: true,
    });
    fireEvent.click(previewButtons[0]);
    await waitFor(() => expect(screen.getByText("SELECT 1;")).toBeTruthy());
    expect(invoke).toHaveBeenLastCalledWith("preview_task_history_artifact", {
      taskId: "task-a",
      generation: 2,
      artifactId: "artifact-1",
    });
    expect(screen.queryByRole("button", { name: "刷新查询结果" })).toBeNull();

    const unreadableItems = screen.getAllByRole("listitem").filter((node) =>
      node.textContent?.includes("不可核验文件"),
    );
    expect(unreadableItems).toHaveLength(1);
    expect(
      within(unreadableItems[0])
        .getByRole("button", { name: "只读预览" })
        .hasAttribute("disabled"),
    ).toBe(true);
  });
});
