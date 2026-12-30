// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AutoWorkspace from "./AutoWorkspace";
import { formatRunDuration } from "./useAutopilotRules";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const projects = [{ id: "/project", name: "项目", path: "/project" }];

function makeRule(overrides: Record<string, unknown> = {}) {
  return {
    id: "rule-1",
    name: "每日检查",
    projectId: "/project",
    schedule: { kind: "interval", minutes: 30 },
    prompt: "检查",
    maxLoops: 3,
    maxWallSecs: 1800,
    concurrencyLimit: 1,
    enabled: false,
    nextRunAtMs: Date.now() + 60_000,
    ...overrides,
  };
}

function countCalls(command: string): number {
  return mocks.invoke.mock.calls.filter((call) => call[0] === command).length;
}

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.listen.mockReset();
  mocks.listen.mockResolvedValue(() => {});
  mocks.invoke.mockResolvedValue([]);
});
afterEach(() => cleanup());

describe("AutoWorkspace", () => {
  it("opens the Playbook workspace on demand and loads it from backend commands", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([]);
      if (command === "playbook_list") return Promise.resolve([]);
      if (command === "scheduled_tasks_snapshot") {
        return Promise.resolve([[], null]);
      }
      return Promise.resolve([]);
    });
    const user = userEvent.setup();
    render(<AutoWorkspace projects={projects} />);
    await user.click(
      screen.getByRole("button", { name: "Playbook 与定时任务" }),
    );

    expect(
      await screen.findByText(
        "还没有本地 Playbook，先新建一个可复用指令模板。",
      ),
    ).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("playbook_list");
    expect(mocks.invoke).toHaveBeenCalledWith(
      "scheduled_tasks_snapshot",
    );
  });

  it("loads rules and exposes the dry-run safety path as feedback, not an error", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([makeRule()]);
      if (command === "autopilot_dry_run")
        return Promise.resolve({
          accepted: true,
          summary: "只读预检通过：max_turns=8",
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(await screen.findByText("每日检查")).toBeTruthy();
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "Dry-Run 规则：每日检查" }),
    );
    const feedback = await screen.findByText("只读预检通过：max_turns=8");
    expect(feedback.className).toContain("at-inline-feedback");
    expect(feedback.getAttribute("role")).toBe("status");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(mocks.invoke).toHaveBeenCalledWith("autopilot_dry_run", {
      id: "rule-1",
    });
    expect(mocks.listen).toHaveBeenCalledWith(
      "workflow:changed",
      expect.any(Function),
    );
    expect(mocks.listen).toHaveBeenCalledWith(
      "scheduled-tasks-changed",
      expect.any(Function),
    );
  });

  it("shows a rejected dry-run and invoke failures as alerts", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([makeRule()]);
      if (command === "autopilot_dry_run")
        return Promise.resolve({
          accepted: false,
          summary: "只读预检未通过：没有可用任务",
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Dry-Run 规则：每日检查" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("只读预检未通过：没有可用任务");
    expect(alert.className).toContain("at-inline-error");
    expect(screen.queryByRole("status")).toBeNull();

    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([makeRule()]);
      if (command === "autopilot_dry_run")
        return Promise.reject(new Error("daemon 离线"));
      return Promise.resolve([]);
    });
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Dry-Run 规则：每日检查" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain("daemon 离线"),
    );
  });

  it("keeps create disabled until a target prompt is supplied", () => {
    render(<AutoWorkspace projects={projects} />);
    expect(
      (screen.getByRole("button", { name: "创建规则" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("submits a new rule disabled and blocks a repeated create click", async () => {
    let resolveCreate: ((value: unknown) => void) | undefined;
    const createCalls: unknown[] = [];
    mocks.invoke.mockImplementation((command: string, args?: unknown) => {
      if (command === "autopilot_list") return Promise.resolve([]);
      if (command === "autopilot_create") {
        createCalls.push(args);
        return new Promise((resolve) => {
          resolveCreate = resolve;
        });
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("名称"), "每日巡检");
    await user.type(screen.getByLabelText("目标提示词"), "检查测试");
    const create = screen.getByRole("button", {
      name: "创建规则",
    }) as HTMLButtonElement;
    expect(create.disabled).toBe(false);
    await user.click(create);
    expect(createCalls).toHaveLength(1);
    const saving = screen.getByRole("button", {
      name: "保存中…",
    }) as HTMLButtonElement;
    expect(saving.disabled).toBe(true);
    await user.click(saving);
    expect(createCalls).toHaveLength(1);
    await act(async () => {
      resolveCreate?.({});
    });
    expect(await screen.findByText("规则已创建，默认停用")).toBeTruthy();
    expect(createCalls[0]).toEqual({
      draft: {
        name: "每日巡检",
        projectId: "/project",
        schedule: { kind: "interval", minutes: 30 },
        prompt: "检查测试",
        maxLoops: 3,
        maxWallSecs: 1800,
        concurrencyLimit: 1,
        enabled: false,
      },
    });
  });

  it("keeps an enabled rule enabled when its fields are edited and saved", async () => {
    const existing = makeRule({ enabled: true });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([existing]);
      if (command === "autopilot_update") return Promise.resolve(existing);
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "编辑规则：每日检查" }),
    );
    const name = screen.getByLabelText("名称") as HTMLInputElement;
    expect(name.value).toBe("每日检查");
    await user.clear(name);
    await user.type(name, "每日检查改");
    await user.click(screen.getByRole("button", { name: "保存规则" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("autopilot_update", {
        id: "rule-1",
        draft: {
          name: "每日检查改",
          projectId: "/project",
          schedule: { kind: "interval", minutes: 30 },
          prompt: "检查",
          maxLoops: 3,
          maxWallSecs: 1800,
          concurrencyLimit: 1,
          enabled: true,
        },
      }),
    );
  });

  it("keeps the task binding and disables a Git event rule on edit", async () => {
    const existing = makeRule({
      schedule: { kind: "gitEvent", event: "head-changed" },
      enabled: true,
      taskId: "task-1",
      gitHead: "a".repeat(40),
      nextRunAtMs: Number.MAX_VALUE,
    });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([existing]);
      if (command === "board_snapshot")
        return Promise.resolve({
          tasks: [
            {
              id: "task-1",
              projectId: "/project",
              title: "巡检",
              status: "Todo",
            },
          ],
          worktrees: [
            { taskId: "task-1", archived: false, writerLeaseId: null },
          ],
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText(/等待 HEAD 变化/);
    expect(screen.getByText("已观察 HEAD aaaaaaaaaaaa")).toBeTruthy();
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "编辑规则：每日检查" }),
    );
    expect((screen.getByLabelText("触发方式") as HTMLSelectElement).value).toBe(
      "gitEvent",
    );
    await user.selectOptions(screen.getByLabelText("目标任务"), "");
    await user.click(screen.getByRole("button", { name: "保存规则" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "绑定具体看板任务",
    );
    expect(countCalls("autopilot_update")).toBe(0);
    await user.selectOptions(screen.getByLabelText("目标任务"), "task-1");
    await user.click(screen.getByRole("button", { name: "保存规则" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("autopilot_update", {
        id: "rule-1",
        draft: expect.objectContaining({
          schedule: { kind: "gitEvent", event: "head-changed" },
          taskId: "task-1",
          enabled: false,
        }),
      }),
    );
    expect(
      await screen.findByText("规则已保存，请核验后重新启用"),
    ).toBeTruthy();
  });

  it("disables the row while enabling and sends only one request", async () => {
    let current = makeRule();
    let release: ((value: unknown) => void) | undefined;
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([current]);
      if (command === "autopilot_set_enabled") {
        current = { ...current, enabled: true };
        return new Promise((resolve) => {
          release = resolve;
        });
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "启用规则：每日检查" }),
    );
    await waitFor(() =>
      expect(
        (
          screen.getByRole("button", {
            name: "启用规则：每日检查",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(true),
    );
    expect(
      (
        screen.getByRole("button", {
          name: "Dry-Run 规则：每日检查",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(countCalls("autopilot_set_enabled")).toBe(1);
    await user.click(
      screen.getByRole("button", { name: "启用规则：每日检查" }),
    );
    expect(countCalls("autopilot_set_enabled")).toBe(1);
    await act(async () => {
      release?.({});
    });
    expect(await screen.findByText("已启用规则「每日检查」")).toBeTruthy();
    expect(countCalls("autopilot_list")).toBeGreaterThanOrEqual(2);
    expect(
      (
        screen.getByRole("button", {
          name: "停用规则：每日检查",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
    expect(mocks.invoke).toHaveBeenCalledWith("autopilot_set_enabled", {
      id: "rule-1",
      enabled: true,
    });
  });

  it("reloads on workflow:changed and scheduled-tasks-changed without clearing operation feedback", async () => {
    const handlers: Record<string, () => void> = {};
    mocks.listen.mockImplementation((event: string, handler: () => void) => {
      handlers[event] = handler;
      return Promise.resolve(() => {});
    });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([makeRule()]);
      if (command === "autopilot_dry_run")
        return Promise.resolve({ accepted: true, summary: "只读预检通过" });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Dry-Run 规则：每日检查" }));
    expect(await screen.findByText("只读预检通过")).toBeTruthy();
    expect(Object.keys(handlers)).toEqual([
      "workflow:changed",
      "scheduled-tasks-changed",
    ]);
    const before = countCalls("autopilot_list");
    await act(async () => {
      handlers["workflow:changed"]();
    });
    await waitFor(() =>
      expect(countCalls("autopilot_list")).toBeGreaterThan(before),
    );
    const beforeScheduled = countCalls("autopilot_list");
    await act(async () => {
      handlers["scheduled-tasks-changed"]();
    });
    await waitFor(() =>
      expect(countCalls("autopilot_list")).toBeGreaterThan(beforeScheduled),
    );
    expect(screen.getByText("只读预检通过").getAttribute("role")).toBe(
      "status",
    );
  });

  it("stops listening on unmount and ignores a late list response", async () => {
    let resolveLate: ((value: unknown) => void) | undefined;
    let listCalls = 0;
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") {
        listCalls += 1;
        if (listCalls === 1) return Promise.resolve([makeRule()]);
        return new Promise((resolve) => {
          resolveLate = resolve;
        });
      }
      return Promise.resolve([]);
    });
    const stop = vi.fn();
    mocks.listen.mockResolvedValue(stop);
    const view = render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    await userEvent.setup().click(screen.getByRole("button", { name: "刷新" }));
    expect(listCalls).toBe(2);
    view.unmount();
    await act(async () => {
      resolveLate?.([makeRule({ name: "迟到的规则" })]);
    });
    expect(stop).toHaveBeenCalled();
    expect(screen.queryByText("迟到的规则")).toBeNull();
  });

  it("swallows an unavailable event listener instead of rejecting unhandled", async () => {
    mocks.listen.mockRejectedValueOnce(new Error("not a tauri window"));
    mocks.invoke.mockImplementation((command: string) =>
      command === "autopilot_list"
        ? Promise.resolve([makeRule()])
        : Promise.resolve([]),
    );
    render(<AutoWorkspace projects={projects} />);
    expect(await screen.findByText("每日检查")).toBeTruthy();
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps cleared numeric input empty and rejects non-integers or out-of-range values", async () => {
    render(<AutoWorkspace projects={projects} />);
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("名称"), "巡检");
    await user.type(screen.getByLabelText("目标提示词"), "检查");
    const minutes = screen.getByLabelText("间隔（分钟）") as HTMLInputElement;
    fireEvent.change(minutes, { target: { value: "" } });
    expect(minutes.value).toBe("");
    fireEvent.change(minutes, { target: { value: "1.5" } });
    await user.click(screen.getByRole("button", { name: "创建规则" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "间隔（分钟）必须是整数",
    );
    fireEvent.change(minutes, { target: { value: "0" } });
    await user.click(screen.getByRole("button", { name: "创建规则" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "间隔（分钟）需在 1 到 10080 之间",
      ),
    );
    fireEvent.change(minutes, { target: { value: "30" } });
    const loops = screen.getByLabelText(
      "最大循环轮数（1–8）",
    ) as HTMLInputElement;
    fireEvent.change(loops, { target: { value: "9" } });
    await user.click(screen.getByRole("button", { name: "创建规则" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "最大循环轮数需在 1 到 8 之间",
      ),
    );
    fireEvent.change(loops, { target: { value: "3" } });
    const wall = screen.getByLabelText(
      "最长运行时间（秒，60–10800）",
    ) as HTMLInputElement;
    fireEvent.change(wall, { target: { value: "59" } });
    await user.click(screen.getByRole("button", { name: "创建规则" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain(
        "最长运行时间（秒）需在 60 到 10800 之间",
      ),
    );
    expect(countCalls("autopilot_create")).toBe(0);
  });

  it("resets the project selection when the chosen project disappears", async () => {
    const view = render(
      <AutoWorkspace
        projects={[
          { id: "/a", name: "A", path: "/a" },
          { id: "/b", name: "B", path: "/b" },
        ]}
      />,
    );
    const select = screen.getByLabelText("项目") as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe("/a"));
    fireEvent.change(select, { target: { value: "/b" } });
    expect(select.value).toBe("/b");
    view.rerender(
      <AutoWorkspace projects={[{ id: "/a", name: "A", path: "/a" }]} />,
    );
    await waitFor(() =>
      expect((screen.getByLabelText("项目") as HTMLSelectElement).value).toBe(
        "/a",
      ),
    );
  });

  it("surfaces a list failure as an alert without crashing the space", async () => {
    mocks.invoke.mockRejectedValueOnce(new Error("daemon 不可用"));
    render(<AutoWorkspace projects={projects} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("daemon 不可用");
    expect(screen.getByText("还没有受控规则")).toBeTruthy();
  });

  it("saves a repaired corrupt rule as disabled and tells the operator to enable it manually", async () => {
    const corrupt = makeRule({
      enabled: true,
      error: "Autopilot 规则无效：expected value at line 1",
      prompt: "",
    });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([corrupt]);
      if (command === "autopilot_update") return Promise.resolve(corrupt);
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    expect(screen.getByText(/规则内容无法读取/)).toBeTruthy();
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "编辑规则：每日检查" }),
    );
    await user.type(screen.getByLabelText("目标提示词"), "修复后的提示词");
    await user.click(screen.getByRole("button", { name: "保存规则" }));
    expect(
      await screen.findByText("损坏规则已修复保存，默认停用，请核验后手动启用"),
    ).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("autopilot_update", {
      id: "rule-1",
      draft: {
        name: "每日检查",
        projectId: "/project",
        schedule: { kind: "interval", minutes: 30 },
        prompt: "修复后的提示词",
        maxLoops: 3,
        maxWallSecs: 1800,
        concurrencyLimit: 1,
        enabled: false,
      },
    });
  });

  it("unregisters event listeners that only resolve after unmount", async () => {
    const resolvers: Array<(stop: () => void) => void> = [];
    mocks.listen.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvers.push(resolve);
        }),
    );
    const view = render(<AutoWorkspace projects={projects} />);
    expect(await screen.findByText("还没有受控规则")).toBeTruthy();
    expect(resolvers).toHaveLength(2);
    view.unmount();
    const stop = vi.fn();
    await act(async () => {
      resolvers.forEach((resolve) => resolve(stop));
      await Promise.resolve();
    });
    expect(stop).toHaveBeenCalledTimes(2);
  });

  it("lists idle board tasks for the project and submits the selected taskId", async () => {
    const task = (
      id: string,
      projectId: string,
      title: string,
      status: string,
    ) => ({
      id,
      projectId,
      title,
      status,
      maxReviewRounds: 3,
      reviewRound: 0,
      humanApproved: false,
      activeAttemptId: null,
      writerLeaseId: null,
      createdAt: 1,
      updatedAt: 1,
    });
    const worktree = (
      id: string,
      taskId: string,
      archived = false,
      writerLeaseId: string | null = null,
    ) => ({
      id,
      taskId,
      path: "/worktree",
      branch: "b",
      writerLeaseId,
      archived,
    });
    const createCalls: unknown[] = [];
    mocks.invoke.mockImplementation((command: string, args?: unknown) => {
      if (command === "autopilot_list") return Promise.resolve([]);
      if (command === "board_snapshot")
        return Promise.resolve({
          revision: 1,
          schemaVersion: 1,
          tasks: [
            task("task-1", "/project", "空闲任务", "Todo"),
            task("task-2", "/project", "进行中任务", "InProgress"),
            task("task-3", "/project", "已完成任务", "Done"),
            task("task-4", "/project", "有租约任务", "Todo"),
            task("task-5", "/other", "别的项目任务", "Todo"),
          ],
          worktrees: [
            worktree("wt-1", "task-1"),
            worktree("wt-2", "task-2"),
            worktree("wt-3", "task-3"),
            worktree("wt-4", "task-4", false, "lease-1"),
            worktree("wt-5", "task-5"),
          ],
          attempts: [],
          taskEvents: [],
          reviewComments: [],
        });
      if (command === "autopilot_create") {
        createCalls.push(args);
        return Promise.resolve({});
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    const select = screen.getByLabelText("目标任务") as HTMLSelectElement;
    await waitFor(() =>
      expect(Array.from(select.options).map((option) => option.value)).toEqual([
        "",
        "task-1",
        "task-2",
      ]),
    );
    expect(select.value).toBe("");
    expect(select.options[1].textContent).toContain("空闲任务");
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("名称"), "巡检");
    await user.type(screen.getByLabelText("目标提示词"), "检查任务");
    fireEvent.change(select, { target: { value: "task-2" } });
    expect(select.value).toBe("task-2");
    await user.click(screen.getByRole("button", { name: "创建规则" }));
    await waitFor(() => expect(createCalls).toHaveLength(1));
    expect(createCalls[0]).toMatchObject({
      draft: { taskId: "task-2" },
    });
  });

  it("keeps an existing task binding when editing a rule", async () => {
    const existing = makeRule({ taskId: "task-7" });
    const updateCalls: unknown[] = [];
    mocks.invoke.mockImplementation((command: string, args?: unknown) => {
      if (command === "autopilot_list") return Promise.resolve([existing]);
      if (command === "autopilot_update") {
        updateCalls.push(args);
        return Promise.resolve(existing);
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    await screen.findByText("每日检查");
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "编辑规则：每日检查" }),
    );
    const select = screen.getByLabelText("目标任务") as HTMLSelectElement;
    expect(select.value).toBe("task-7");
    await user.click(screen.getByRole("button", { name: "保存规则" }));
    await waitFor(() => expect(updateCalls).toHaveLength(1));
    expect(updateCalls[0]).toMatchObject({
      id: "rule-1",
      draft: { taskId: "task-7" },
    });
  });

  it("shows the last idempotency key and run link and lets the operator jump to them", async () => {
    const onOpenRun = vi.fn();
    const onOpenTask = vi.fn();
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({
            taskId: "task-9",
            lastIdempotencyKey: "autopilot:rule-1:1700000000000",
            lastRunId: "run-7",
          }),
        ]);
      return Promise.resolve([]);
    });
    render(
      <AutoWorkspace
        projects={projects}
        onOpenRun={onOpenRun}
        onOpenTask={onOpenTask}
      />,
    );
    await screen.findByText("每日检查");
    expect(screen.getByText("autopilot:rule-1:1700000000000")).toBeTruthy();
    expect(screen.getByText("run-7")).toBeTruthy();
    expect(screen.getByText("绑定 Board 任务：task-9")).toBeTruthy();
    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "打开运行上下文：每日检查" }),
    );
    expect(onOpenRun).toHaveBeenCalledWith("run-7");
    await user.click(
      screen.getByRole("button", { name: "在 Board 查看任务：每日检查" }),
    );
    expect(onOpenTask).toHaveBeenCalledWith("task-9");
  });

  it("ignores an out-of-order board_snapshot response from an older reload", async () => {
    const handlers: Record<string, () => void> = {};
    mocks.listen.mockImplementation((event: string, handler: () => void) => {
      handlers[event] = handler;
      return Promise.resolve(() => {});
    });
    const boardFor = (id: string, title: string) => ({
      revision: 1,
      schemaVersion: 1,
      tasks: [
        {
          id,
          projectId: "/project",
          title,
          status: "Todo",
          maxReviewRounds: 3,
          reviewRound: 0,
          humanApproved: false,
          activeAttemptId: null,
          writerLeaseId: null,
          createdAt: 1,
          updatedAt: 1,
        },
      ],
      worktrees: [
        {
          id: `wt-${id}`,
          taskId: id,
          path: "/worktree",
          branch: "b",
          writerLeaseId: null,
          archived: false,
        },
      ],
      attempts: [],
      taskEvents: [],
      reviewComments: [],
    });
    let snapshotCalls = 0;
    const pending: Array<(value: unknown) => void> = [];
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([]);
      if (command === "board_snapshot") {
        snapshotCalls += 1;
        if (snapshotCalls === 1)
          return Promise.resolve(boardFor("task-old", "旧任务"));
        return new Promise((resolve) => {
          pending.push(resolve);
        });
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    const optionValues = () =>
      Array.from(
        (screen.getByLabelText("目标任务") as HTMLSelectElement).options,
      ).map((option) => option.value);
    await waitFor(() => expect(optionValues()).toEqual(["", "task-old"]));
    await act(async () => {
      handlers["workflow:changed"]();
    });
    await waitFor(() => expect(snapshotCalls).toBe(2));
    await act(async () => {
      handlers["scheduled-tasks-changed"]();
    });
    await waitFor(() => expect(snapshotCalls).toBe(3));
    // The newest request answers first; the older one answers afterwards and
    // must not overwrite its options.
    await act(async () => {
      pending[1](boardFor("task-new", "新任务"));
    });
    await waitFor(() => expect(optionValues()).toEqual(["", "task-new"]));
    await act(async () => {
      pending[0](boardFor("task-stale", "过期任务"));
    });
    expect(optionValues()).toEqual(["", "task-new"]);
  });

  it("keeps the loaded task options when a board_snapshot reload fails", async () => {
    const handlers: Record<string, () => void> = {};
    mocks.listen.mockImplementation((event: string, handler: () => void) => {
      handlers[event] = handler;
      return Promise.resolve(() => {});
    });
    let snapshotCalls = 0;
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") return Promise.resolve([]);
      if (command === "board_snapshot") {
        snapshotCalls += 1;
        if (snapshotCalls === 1) {
          return Promise.resolve({
            revision: 1,
            schemaVersion: 1,
            tasks: [
              {
                id: "task-1",
                projectId: "/project",
                title: "空闲任务",
                status: "Todo",
                maxReviewRounds: 3,
                reviewRound: 0,
                humanApproved: false,
                activeAttemptId: null,
                writerLeaseId: null,
                createdAt: 1,
                updatedAt: 1,
              },
            ],
            worktrees: [
              {
                id: "wt-1",
                taskId: "task-1",
                path: "/worktree",
                branch: "b",
                writerLeaseId: null,
                archived: false,
              },
            ],
            attempts: [],
            taskEvents: [],
            reviewComments: [],
          });
        }
        return Promise.reject(new Error("daemon 离线"));
      }
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    const select = screen.getByLabelText("目标任务") as HTMLSelectElement;
    await waitFor(() =>
      expect(Array.from(select.options).map((option) => option.value)).toEqual([
        "",
        "task-1",
      ]),
    );
    await act(async () => {
      handlers["workflow:changed"]();
    });
    await waitFor(() => expect(snapshotCalls).toBe(2));
    await act(async () => {
      await Promise.resolve();
    });
    expect(Array.from(select.options).map((option) => option.value)).toEqual([
      "",
      "task-1",
    ]);
    expect(select.options[1].textContent).toContain("空闲任务");
  });

  it("summarizes the last run from the workflow run linked by lastRunId", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({
            lastRunId: "run-7",
            lastRun: {
              startedAtMs: 1_000,
              finishedAtMs: 4_000,
              status: "旧调度状态",
              output: "",
            },
          }),
        ]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [
            {
              id: "run-7",
              status: "DONE",
              startedAt: 1_000,
              updatedAt: 11_000,
            },
          ],
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：已完成 · 耗时 10 秒"),
    ).toBeTruthy();
  });

  it("marks an in-flight linked run without inventing a duration", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([makeRule({ lastRunId: "run-live" })]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [
            {
              id: "run-live",
              status: "RUNNING",
              startedAt: 1_000,
              updatedAt: 2_000,
            },
          ],
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：运行中 · 进行中"),
    ).toBeTruthy();
  });

  it("degrades the last-run summary to the scheduled record beyond 200 workflow runs", async () => {
    const runs = Array.from({ length: 201 }, (_, index) => ({
      id: index === 200 ? "run-old" : `run-${index}`,
      status: "DONE",
      startedAt: 1_000,
      updatedAt: 11_000,
    }));
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({
            lastRunId: "run-old",
            lastRun: {
              startedAtMs: 10_000,
              finishedAtMs: 13_500,
              status: "成功",
              output: "",
            },
          }),
        ]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs,
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：成功 · 耗时 4 秒"),
    ).toBeTruthy();
    expect(
      screen.getByText("（Workflow 运行超过 200 条，已降级为调度记录）"),
    ).toBeTruthy();
    const notice = document.querySelector(".autopilot-rule-degraded");
    expect(notice?.textContent).toContain("仅最近 200 条用于最近一次运行摘要");
    expect(notice?.textContent).toContain("其余规则降级为调度记录");
  });

  it("shows a never-run rule and filters the rule list by project", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({ id: "rule-a", name: "规则甲", projectId: "/a" }),
          makeRule({ id: "rule-b", name: "规则乙", projectId: "/b" }),
        ]);
      return Promise.resolve([]);
    });
    render(
      <AutoWorkspace
        projects={[
          { id: "/a", name: "A", path: "/a" },
          { id: "/b", name: "B", path: "/b" },
        ]}
      />,
    );
    await screen.findByText("规则甲");
    expect(screen.getAllByText("最近一次运行：尚未运行")).toHaveLength(2);
    expect(screen.getByText("2/50")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("按项目筛选"), {
      target: { value: "/b" },
    });
    expect(screen.queryByText("规则甲")).toBeNull();
    expect(screen.getByText("规则乙")).toBeTruthy();
    expect(screen.getByText("1/2 条")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("按项目筛选"), {
      target: { value: "" },
    });
    expect(screen.getByText("规则甲")).toBeTruthy();
    expect(screen.getByText("2/50")).toBeTruthy();
  });

  it("degrades the last-run summary when the daemon reports runsTruncated", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({
            lastRunId: "run-beyond-window",
            lastRun: {
              startedAtMs: 1_000,
              finishedAtMs: 6_000,
              status: "成功",
              output: "",
            },
          }),
        ]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [],
          runsTruncated: true,
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：成功 · 耗时 5 秒"),
    ).toBeTruthy();
    expect(
      screen.getByText("（Workflow 运行超过 200 条，已降级为调度记录）"),
    ).toBeTruthy();
    expect(
      document.querySelector(".autopilot-rule-degraded")?.textContent,
    ).toContain("其余规则降级为调度记录");
  });

  it("reports an unknown duration for a linked run whose startedAt is zero", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([makeRule({ lastRunId: "run-zero" })]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [
            {
              id: "run-zero",
              status: "DONE",
              startedAt: 0,
              updatedAt: 5_000,
            },
          ],
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：已完成 · 耗时未知"),
    ).toBeTruthy();
  });

  it("shows an out-of-window unknown summary instead of never-run for a lastRunId without lastRun", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          makeRule({ lastRunId: "run-older-than-window" }),
        ]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [],
          runsTruncated: true,
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：记录超出窗口 · 耗时未知"),
    ).toBeTruthy();
    expect(screen.queryByText("最近一次运行：尚未运行")).toBeNull();
    expect(
      screen.getByText("（Workflow 运行超过 200 条，超出查找窗口）"),
    ).toBeTruthy();
    expect(screen.queryByText(/已降级为调度记录/)).toBeNull();
  });

  it("reports an unknown duration when a linked run ends before it starts", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([makeRule({ lastRunId: "run-backwards" })]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [
            {
              id: "run-backwards",
              status: "DONE",
              startedAt: 5_000,
              updatedAt: 4_000,
            },
          ],
          runsTruncated: false,
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：已完成 · 耗时未知"),
    ).toBeTruthy();
  });

  it("shows an unknown status for a missing lastRunId without truncation", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([makeRule({ lastRunId: "run-missing" })]);
      if (command === "bot_comms_list")
        return Promise.resolve({
          revision: 1,
          seq: 0,
          comms: [],
          policies: [],
          leases: [],
          runs: [],
          runsTruncated: false,
        });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={projects} />);
    expect(
      await screen.findByText("最近一次运行：状态未知 · 耗时未知"),
    ).toBeTruthy();
    expect(document.querySelector(".autopilot-rule-degraded-note")).toBeNull();
    expect(document.querySelector(".autopilot-rule-degraded")).toBeNull();
    expect(screen.queryByText(/超出查找窗口/)).toBeNull();
  });

  it("formats last-run durations across boundary values", () => {
    expect(formatRunDuration(Number.NaN)).toBe("耗时未知");
    expect(formatRunDuration(-1)).toBe("耗时未知");
    expect(formatRunDuration(0)).toBe("不足 1 秒");
    expect(formatRunDuration(499)).toBe("不足 1 秒");
    expect(formatRunDuration(500)).toBe("1 秒");
    expect(formatRunDuration(59_499)).toBe("59 秒");
    expect(formatRunDuration(59_500)).toBe("1 分");
    expect(formatRunDuration(60_000)).toBe("1 分");
    expect(formatRunDuration(61_000)).toBe("1 分 1 秒");
  });

  it("debounces workflow and scheduled events into one three-way refresh", async () => {
    vi.useFakeTimers();
    try {
      const handlers: Record<string, () => void> = {};
      mocks.listen.mockImplementation((event: string, handler: () => void) => {
        handlers[event] = handler;
        return Promise.resolve(() => {});
      });
      mocks.invoke.mockImplementation((command: string) => {
        if (command === "bot_comms_list")
          return Promise.resolve({ runs: [], runsTruncated: false });
        return Promise.resolve([]);
      });
      render(<AutoWorkspace projects={projects} />);
      await act(async () => {});
      expect(screen.getByText("还没有受控规则")).toBeTruthy();
      expect(countCalls("autopilot_list")).toBe(1);
      expect(countCalls("board_snapshot")).toBe(1);
      expect(countCalls("bot_comms_list")).toBe(1);

      await act(async () => {
        handlers["workflow:changed"]();
        handlers["scheduled-tasks-changed"]();
        handlers["workflow:changed"]();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(119);
      });
      expect(countCalls("autopilot_list")).toBe(1);
      expect(countCalls("board_snapshot")).toBe(1);
      expect(countCalls("bot_comms_list")).toBe(1);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1);
      });
      expect(countCalls("autopilot_list")).toBe(2);
      expect(countCalls("board_snapshot")).toBe(2);
      expect(countCalls("bot_comms_list")).toBe(2);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(countCalls("autopilot_list")).toBe(2);
      expect(countCalls("board_snapshot")).toBe(2);
      expect(countCalls("bot_comms_list")).toBe(2);
    } finally {
      cleanup();
      vi.useRealTimers();
    }
  });

  it("clears a pending debounced reload on unmount", async () => {
    vi.useFakeTimers();
    try {
      const handlers: Record<string, () => void> = {};
      const stop = vi.fn();
      mocks.listen.mockImplementation((event: string, handler: () => void) => {
        handlers[event] = handler;
        return Promise.resolve(stop);
      });
      const view = render(<AutoWorkspace projects={projects} />);
      await act(async () => {});
      expect(screen.getByText("还没有受控规则")).toBeTruthy();
      expect(countCalls("autopilot_list")).toBe(1);
      expect(countCalls("board_snapshot")).toBe(1);
      expect(countCalls("bot_comms_list")).toBe(1);

      await act(async () => {
        handlers["workflow:changed"]();
      });
      view.unmount();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(countCalls("autopilot_list")).toBe(1);
      expect(countCalls("board_snapshot")).toBe(1);
      expect(countCalls("bot_comms_list")).toBe(1);
      expect(stop).toHaveBeenCalledTimes(2);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      cleanup();
      vi.useRealTimers();
    }
  });

  it("clears the project filter when the chosen project disappears after a reload", async () => {
    const handlers: Record<string, () => void> = {};
    mocks.listen.mockImplementation((event: string, handler: () => void) => {
      handlers[event] = handler;
      return Promise.resolve(() => {});
    });
    let phase = 0;
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list") {
        if (phase === 1)
          return Promise.resolve([
            makeRule({ id: "rule-a", name: "规则甲", projectId: "/a" }),
          ]);
        return Promise.resolve([
          makeRule({ id: "rule-a", name: "规则甲", projectId: "/a" }),
          makeRule({ id: "rule-b", name: "规则乙", projectId: "/b" }),
        ]);
      }
      if (command === "bot_comms_list")
        return Promise.resolve({ runs: [], runsTruncated: false });
      return Promise.resolve([]);
    });
    render(<AutoWorkspace projects={[{ id: "/a", name: "A", path: "/a" }]} />);
    await screen.findByText("规则乙");
    const select = () =>
      screen.getByLabelText("按项目筛选") as HTMLSelectElement;
    fireEvent.change(select(), { target: { value: "/b" } });
    expect(screen.queryByText("规则甲")).toBeNull();
    expect(screen.getByText("规则乙")).toBeTruthy();

    phase = 1;
    await act(async () => {
      handlers["workflow:changed"]();
    });
    await waitFor(() => expect(screen.queryByText("规则乙")).toBeNull());
    expect(select().value).toBe("");
    expect(screen.getByText("规则甲")).toBeTruthy();

    phase = 2;
    await act(async () => {
      handlers["workflow:changed"]();
    });
    await waitFor(() => expect(screen.getByText("规则乙")).toBeTruthy());
    expect(select().value).toBe("");
    expect(screen.getByText("2/50")).toBeTruthy();
  });
});
