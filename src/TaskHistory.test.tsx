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
  Preview,
  TaskHistoryDetail,
  TaskHistoryItem,
  TaskHistoryManualDecision,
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
    manualDecisionState: "notRecorded",
    manualDecisions: [],
  };
}

function manualDecision(
  overrides: Partial<TaskHistoryManualDecision>,
): TaskHistoryManualDecision {
  return {
    decisionId: "decision-1",
    kind: "manualCompletion",
    taskId: "task-a",
    generation: 2,
    projectId: "/project",
    documentRevision: 5,
    ledgerRevision: 4,
    decidedAtMs: 1_700_000_002_000,
    evidence: null,
    artifacts: [],
    state: "manualCompletionVerified",
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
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
    expect(screen.getByText(/累计跳过 1 个不可读项/)).toBeTruthy();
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
    expect(screen.getByText(/累计跳过 3 个不可读项/)).toBeTruthy();
  });

  it("shows the empty directory message only when there are no candidates", async () => {
    invoke.mockResolvedValueOnce({ items: [], total: 0, unreadableCount: 0 });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(screen.getByText("当前没有可回看的任务文档日志。")).toBeTruthy(),
    );
    expect(screen.queryByText(/累计跳过/)).toBeNull();
    expect(screen.queryByRole("button", { name: "加载更多" })).toBeNull();
  });

  it("shows unreadable-only pages separately and loads later records", async () => {
    const first: TaskHistoryPage = {
      items: [],
      nextCursor: {
        modifiedAtMs: 1_699_999_999_000,
        fileName: "agentterm-task-cursor-bad.log",
      },
      total: 3,
      unreadableCount: 1,
    };
    const second: TaskHistoryPage = {
      items: [item("task-a", 1, { goal: "后续任务" })],
      total: 3,
      unreadableCount: 1,
    };
    invoke.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(
        screen.getByText("当前页只有不可读记录，可继续加载后续历史。"),
      ).toBeTruthy(),
    );
    expect(screen.queryByText("当前没有可回看的任务文档日志。")).toBeNull();
    expect(
      screen.getByText(/目录候选 3 条 · 累计跳过 1 个不可读项/),
    ).toBeTruthy();
    const loadMore = screen.getByRole("button", { name: "加载更多" });
    expect(loadMore.hasAttribute("disabled")).toBe(false);

    fireEvent.click(loadMore);
    await waitFor(() => expect(screen.getByText("后续任务")).toBeTruthy());
    expect(invoke).toHaveBeenNthCalledWith(2, "task_history_list", {
      cursor: first.nextCursor,
      limit: 20,
    });
    expect(
      screen.getByText(/目录候选 3 条 · 累计跳过 2 个不可读项/),
    ).toBeTruthy();
    expect(
      screen.queryByText("当前页只有不可读记录，可继续加载后续历史。"),
    ).toBeNull();
  });

  it("explains when all records are unreadable and there is no next page", async () => {
    invoke.mockResolvedValueOnce({
      items: [],
      total: 1,
      unreadableCount: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(
        screen.getByText("全部记录均不可读，没有可回看的历史任务。"),
      ).toBeTruthy(),
    );
    expect(
      screen.queryByText("当前页只有不可读记录，可继续加载后续历史。"),
    ).toBeNull();
    expect(screen.queryByText("当前没有可回看的任务文档日志。")).toBeNull();
    expect(
      screen.getByText(/目录候选 1 条 · 累计跳过 1 个不可读项/),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "加载更多" })).toBeNull();
  });

  it("renders verifiable detail and readonly preview while ignoring a late old detail", async () => {
    const first: TaskHistoryPage = {
      items: [item("task-a", 1), item("task-a", 2, { goal: "历史任务 B" })],
      total: 2,
    };
    invoke.mockResolvedValueOnce(first);
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("历史任务 B")).toBeTruthy());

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
    await waitFor(() => expect(screen.getByText("证据已核验")).toBeTruthy());
    expect(screen.getByText("结果已提交")).toBeTruthy();
    expect(screen.getByText("核对历史计划、事件与产物")).toBeTruthy();
    expect(screen.getByText("当前文件内容与登记摘要一致")).toBeTruthy();
    expect(screen.getByText("当前文件内容不可核验")).toBeTruthy();
    expect(screen.queryByText("已完成")).toBeNull();
    expect(screen.queryByText("已取消")).toBeNull();

    const artifactItems = screen
      .getAllByRole("listitem")
      .filter((node) => node.textContent?.includes("历史报告"));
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
    expect(screen.getByRole("heading", { name: "历史任务 B" })).toBeTruthy();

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

    const unreadableItems = screen
      .getAllByRole("listitem")
      .filter((node) => node.textContent?.includes("不可核验文件"));
    expect(unreadableItems).toHaveLength(1);
    expect(
      within(unreadableItems[0])
        .getByRole("button", { name: "只读预览" })
        .hasAttribute("disabled"),
    ).toBe(true);
  });

  it("marks artifact and evidence unverified when preview fails", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "待核验任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("待核验任务")).toBeTruthy());
    invoke.mockResolvedValueOnce(detail(["变化报告"]));
    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 2 代历史",
      }),
    );
    await waitFor(() => expect(screen.getByText("证据已核验")).toBeTruthy());
    const report = screen
      .getAllByRole("listitem")
      .find((node) => node.textContent?.includes("变化报告"));
    if (!report) throw new Error("missing preview target");
    const previewButton = within(report).getByRole("button", {
      name: "只读预览",
    });
    expect(previewButton.hasAttribute("disabled")).toBe(false);

    invoke.mockRejectedValueOnce(new Error("文件内容已变化"));
    fireEvent.click(previewButton);
    await waitFor(() =>
      expect(screen.getByText("文件内容已变化")).toBeTruthy(),
    );
    expect(screen.queryByText("证据已核验")).toBeNull();
    expect(screen.getByText("证据核验未通过")).toBeTruthy();
    expect(screen.getByText("当前文件内容不可核验")).toBeTruthy();
    expect(previewButton.hasAttribute("disabled")).toBe(true);
  });

  it("clears old list, detail and preview error when refreshing history", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "待刷新任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("待刷新任务")).toBeTruthy());
    invoke.mockResolvedValueOnce(detail(["旧报告"]));
    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 2 代历史",
      }),
    );
    await waitFor(() => expect(screen.getByText("证据已核验")).toBeTruthy());
    const report = screen
      .getAllByRole("listitem")
      .find((node) => node.textContent?.includes("旧报告"));
    if (!report) throw new Error("missing refresh target");
    invoke.mockRejectedValueOnce(new Error("旧预览失败"));
    fireEvent.click(within(report).getByRole("button", { name: "只读预览" }));
    await waitFor(() => expect(screen.getByText("旧预览失败")).toBeTruthy());

    const refresh = deferred<TaskHistoryPage>();
    invoke.mockImplementationOnce(() => refresh.promise);
    fireEvent.click(screen.getByRole("button", { name: "刷新历史" }));
    await waitFor(() => expect(screen.queryByText("旧预览失败")).toBeNull());
    expect(screen.queryByText("待刷新任务")).toBeNull();
    expect(
      screen.queryByRole("button", {
        name: "查看任务 task-a 第 2 代历史",
      }),
    ).toBeNull();
    expect(screen.queryByText("只读详情")).toBeNull();
    expect(screen.queryByText("旧报告")).toBeNull();
    refresh.resolve({
      items: [item("task-a", 2, { goal: "刷新后任务", revision: 5 })],
      total: 1,
    });
    await waitFor(() => expect(screen.getByText("刷新后任务")).toBeTruthy());
    expect(screen.queryByText("旧报告")).toBeNull();
  });

  it("drops a late list response after reopening the history panel", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "初始任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("初始任务")).toBeTruthy());

    const stale = deferred<TaskHistoryPage>();
    invoke.mockImplementationOnce(() => stale.promise);
    fireEvent.click(screen.getByRole("button", { name: "收起历史" }));
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    fireEvent.click(screen.getByRole("button", { name: "收起历史" }));
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "新任务" })],
      total: 1,
    });
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("新任务")).toBeTruthy());
    await act(async () => {
      stale.resolve({
        items: [item("task-a", 2, { goal: "过期任务" })],
        total: 1,
      });
      await stale.promise;
    });
    expect(screen.getByText("新任务")).toBeTruthy();
    expect(screen.queryByText("过期任务")).toBeNull();
  });

  it("drops a late preview response after selecting another task", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 1), item("task-a", 2, { goal: "任务 B" })],
      total: 2,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("任务 B")).toBeTruthy());

    const firstDetail = detail(["A 报告"]);
    firstDetail.document.plan.goal = "任务 A 详情";
    firstDetail.document.plan.generation = 1;
    invoke.mockResolvedValueOnce(firstDetail);
    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 1 代历史",
      }),
    );
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "任务 A 详情" })).toBeTruthy(),
    );
    const latePreview = deferred<Preview>();
    invoke.mockImplementationOnce(() => latePreview.promise);
    const reportA = screen
      .getAllByRole("listitem")
      .find((node) => node.textContent?.includes("A 报告"));
    if (!reportA) throw new Error("missing A preview target");
    fireEvent.click(within(reportA).getByRole("button", { name: "只读预览" }));

    const secondDetail = detail(["B 报告"]);
    secondDetail.document.plan.goal = "任务 B 详情";
    invoke.mockResolvedValueOnce(secondDetail);
    fireEvent.click(
      screen.getByRole("button", {
        name: "查看任务 task-a 第 2 代历史",
      }),
    );
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "任务 B 详情" })).toBeTruthy(),
    );
    await act(async () => {
      latePreview.resolve({
        id: "artifact-1",
        sha256: "sha-1",
        content: "过期预览",
      });
      await latePreview.promise;
    });
    expect(screen.getByRole("heading", { name: "任务 B 详情" })).toBeTruthy();
    expect(screen.queryByText("过期预览")).toBeNull();
  });

  it("shows read-only Teambition source identity in history details", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "来源历史任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("来源历史任务")).toBeTruthy());
    const sourced = detail(["来源报告"]);
    sourced.document.source = {
      boardTaskId: "board-task-1",
      sourceSystem: "teambition",
      sourceOrganizationId: "org1",
      sourceProjectId: "project1",
      sourceTaskId: "task1",
      title: "排查昨日订单下降",
      description: "来源原文，只读",
    };
    invoke.mockResolvedValueOnce(sourced);
    fireEvent.click(
      screen.getByRole("button", { name: "查看任务 task-a 第 2 代历史" }),
    );
    await waitFor(() => expect(screen.getByText("来源任务")).toBeTruthy());
    expect(screen.getByText("org1/project1/task1")).toBeTruthy();
    expect(screen.getByText("排查昨日订单下降")).toBeTruthy();
    expect(screen.getByText("来源原文，只读")).toBeTruthy();
    expect(screen.getByText("只读资料")).toBeTruthy();
  });

  it("shows read-only GitHub Issue source identity in history details", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "GitHub 来源历史任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() =>
      expect(screen.getByText("GitHub 来源历史任务")).toBeTruthy(),
    );
    const sourced = detail(["来源报告"]);
    sourced.document.source = {
      sourceSystem: "github",
      host: "github.com",
      repository: "octocat/hello-world",
      issueNumber: 42,
      issueId: 1234567890,
      nodeId: "I_kwDOExample_42",
      state: "open",
      title: "GitHub 历史来源",
      body: "历史只读正文",
      labels: ["bug"],
      assignees: ["octocat"],
      htmlUrl: "https://github.com/octocat/hello-world/issues/42",
      createdAt: "2027-01-01T00:00:00Z",
      updatedAt: "2027-01-02T00:00:00Z",
      contentSha256: "b".repeat(64),
    };
    invoke.mockResolvedValueOnce(sourced);
    fireEvent.click(
      screen.getByRole("button", { name: "查看任务 task-a 第 2 代历史" }),
    );
    await waitFor(() =>
      expect(screen.getByText("octocat/hello-world#42")).toBeTruthy(),
    );
    expect(screen.getByText("GitHub 历史来源")).toBeTruthy();
    expect(screen.getByText("历史只读正文")).toBeTruthy();
    expect(screen.getByText("只读资料")).toBeTruthy();
    expect(
      screen.getAllByText(/不会作为执行指令、外部授权或写回 GitHub/).length,
    ).toBeGreaterThan(0);
  });

  it("keeps legacy history details without source readable and silent about source", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "旧历史任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("旧历史任务")).toBeTruthy());
    invoke.mockResolvedValueOnce(detail(["旧报告"]));
    fireEvent.click(
      screen.getByRole("button", { name: "查看任务 task-a 第 2 代历史" }),
    );
    await waitFor(() => expect(screen.getByText("证据已核验")).toBeTruthy());
    expect(screen.queryByText("只读资料")).toBeNull();
    expect(screen.queryByText("来源任务")).toBeNull();
    expect(screen.getByText("无人工记录")).toBeTruthy();
    expect(
      screen.getByText(/不根据证据、事件或产物推断完成或取消/),
    ).toBeTruthy();
    expect(screen.getByText("核对历史计划、事件与产物")).toBeTruthy();
  });

  it("renders a verified manual completion with its bound evidence and artifacts", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "人工确认任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("人工确认任务")).toBeTruthy());
    const completed = detail(["交付报告"]);
    completed.manualDecisionState = "manualCompletionVerified";
    completed.manualDecisions = [
      manualDecision({
        evidence: completed.document.evidence,
        artifacts: completed.document.artifacts.map((artifact) => ({
          artifactId: artifact.id,
          relativePath: artifact.relativePath,
          sha256: artifact.sha256,
          bytes: artifact.bytes,
          version: artifact.version,
          label: artifact.label,
        })),
      }),
    ];
    invoke.mockResolvedValueOnce(completed);
    fireEvent.click(
      screen.getByRole("button", { name: "查看任务 task-a 第 2 代历史" }),
    );
    await waitFor(() => expect(screen.getByText("人工确认完成")).toBeTruthy());
    expect(screen.getAllByText("人工已确认本地验收").length).toBeGreaterThan(0);
    expect(screen.getByText("绑定检查器")).toBeTruthy();
    expect(screen.getAllByText("evidence-gate-v1").length).toBeGreaterThan(0);
    expect(screen.getAllByText("交付报告").length).toBeGreaterThan(0);
    expect(screen.getByText(/仅展示本地人工决定及其当时绑定/)).toBeTruthy();
    expect(screen.queryByText("已交付")).toBeNull();
    expect(screen.queryByText(/Teambition 已同步/)).toBeNull();
  });

  it("keeps manual end and invalidated current bindings distinct from acceptance", async () => {
    invoke.mockResolvedValueOnce({
      items: [item("task-a", 2, { goal: "失效绑定任务" })],
      total: 1,
    });
    render(<TaskHistory />);
    fireEvent.click(screen.getByRole("button", { name: "查看历史" }));
    await waitFor(() => expect(screen.getByText("失效绑定任务")).toBeTruthy());
    const invalidated = detail(["失效报告"]);
    invalidated.manualDecisionState = "manualEndOnly";
    invalidated.manualDecisions = [
      manualDecision({
        decisionId: "decision-artifacts",
        state: "artifactsInvalidated",
      }),
      manualDecision({
        decisionId: "decision-evidence",
        state: "evidenceInvalidated",
      }),
      manualDecision({
        decisionId: "decision-end",
        kind: "manualEnd",
        state: "manualEndOnly",
      }),
    ];
    invoke.mockResolvedValueOnce(invalidated);
    fireEvent.click(
      screen.getByRole("button", { name: "查看任务 task-a 第 2 代历史" }),
    );
    await waitFor(() => expect(screen.getByText("人工结束")).toBeTruthy());
    expect(screen.getByText("当前产物已失效")).toBeTruthy();
    expect(screen.getByText("当前独立证据已失效")).toBeTruthy();
    expect(
      screen.getAllByText("仅人工结束 · 不代表通过").length,
    ).toBeGreaterThan(0);
    expect(screen.getByText(/仅记录本地人工结束，不代表验收通过/)).toBeTruthy();
    expect(screen.queryByText("人工已确认本地验收")).toBeNull();
  });
});
