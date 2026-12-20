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

  it("reloads on workflow:changed without clearing operation feedback", async () => {
    const handlers: Array<() => void> = [];
    mocks.listen.mockImplementation((_event: string, handler: () => void) => {
      handlers.push(handler);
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
    expect(handlers).toHaveLength(1);
    const before = countCalls("autopilot_list");
    await act(async () => {
      handlers[0]();
    });
    await waitFor(() =>
      expect(countCalls("autopilot_list")).toBeGreaterThan(before),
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

  it("unregisters a workflow listener that only resolves after unmount", async () => {
    let resolveListener: ((stop: () => void) => void) | undefined;
    mocks.listen.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveListener = resolve;
        }),
    );
    const view = render(<AutoWorkspace projects={projects} />);
    expect(await screen.findByText("还没有受控规则")).toBeTruthy();
    expect(resolveListener).toBeDefined();
    view.unmount();
    const stop = vi.fn();
    await act(async () => {
      resolveListener?.(stop);
      await Promise.resolve();
    });
    expect(stop).toHaveBeenCalledTimes(1);
  });
});
