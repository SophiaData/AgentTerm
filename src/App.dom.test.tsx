// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import * as launcherModule from "./terminal/useLauncher";
import * as historyModule from "./terminal/useSessionHistory";
import * as toolsModule from "./tools/useTools";
import * as projectsModule from "./projects/useProjects";
import * as updateRecoveryModule from "./updates/useUpdateRecovery";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
};
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const swProps = vi.hoisted(() => ({
  latest: null as null | {
    activities?: Record<string, string>;
    themeId?: string;
    onOutputActivity?: (id: string, text?: string) => void;
    onUserInput?: (id: string) => void;
  },
}));
vi.mock("./terminal/SessionWorkspace", () => ({
  default: (props: {
    activities?: Record<string, string>;
    themeId?: string;
    onOutputActivity?: (id: string, text?: string) => void;
    onUserInput?: (id: string) => void;
  }) => {
    swProps.latest = props;
    return null;
  },
}));
vi.mock("./files/ProjectFiles", () => ({ default: () => null }));

const session = {
  info: {
    id: "session-1",
    toolId: "claude",
    toolName: "Claude Code",
    projectPath: "E:\\AgentTerm",
  },
  label: "Claude Code · AgentTerm",
  titleSource: "default" as const,
  running: true,
  statusUnknown: false,
  exitReason: null,
  closeError: null,
};

beforeEach(() => {
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    value: () => ({
      matches: false,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }),
  });
  vi.spyOn(projectsModule, "useProjects").mockReturnValue({
    projects: [{ id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" }],
    busy: false,
    loading: false,
    error: null,
    pendingRemoval: null,
    add: vi.fn(),
    requestRemove: vi.fn(),
    cancelRemove: vi.fn(),
    confirmRemove: vi.fn(),
    refresh: vi.fn(),
  });
  vi.spyOn(toolsModule, "useTools").mockReturnValue({
    tools: [
      {
        id: "claude",
        name: "Claude Code",
        state: { kind: "installed", path: "claude.exe", version: "2.1.336" },
      },
    ],
    loading: false,
    error: null,
    refresh: vi.fn(),
  });
  vi.spyOn(historyModule, "useSessionHistory").mockReturnValue({
    records: [],
    loading: false,
    error: null,
    reload: vi.fn(),
  });
  vi.spyOn(updateRecoveryModule, "useUpdateRecovery").mockReturnValue({
    recovery: null,
    loading: false,
    error: null,
    reload: vi.fn(),
    consumeSession: vi.fn(),
    dismiss: vi.fn(),
  });
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  delete document.documentElement.dataset.theme;
  vi.restoreAllMocks();
  invoke.mockReset();
});

function mockLauncher(
  close = vi.fn(),
  sessions = [session],
  start = vi.fn(async () => true),
) {
  const active = sessions[0] ?? null;
  vi.spyOn(launcherModule, "useLauncher").mockReturnValue({
    sessions,
    activeId: active?.info.id ?? null,
    paneIds: active ? [active.info.id] : [],
    focusRequest: 0,
    starting: false,
    closingId: null,
    startError: null,
    busy: false,
    session: active,
    select: vi.fn(),
    focus: vi.fn(),
    split: vi.fn(),
    single: vi.fn(),
    showLauncher: vi.fn(),
    start,
    close,
    handleExit: vi.fn(),
    handleConnection: vi.fn(),
    reconcile: vi.fn(async () => true),
    rename: vi.fn(),
    autoName: vi.fn(),
  });
  return { close, start };
}

describe("App interactions", () => {
  it("opens local task plans from Windows work and returns to the work list", async () => {
    vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
      "Windows NT 10.0",
    );
    mockLauncher();
    invoke.mockImplementation(async (command) => {
      if (command === "delivery_view")
        return {
          supported: true,
          enabled: false,
          entries: [],
          active: null,
          settings: null,
          occupancy: null,
        };
      if (command === "local_task_history")
        return { items: [], before: null, unreadable: 0 };
      if (command === "list_managed_task_specs")
        return { entries: [], unavailable: 0 };
      throw Error("unexpected " + command);
    });
    const user = userEvent.setup();
    render(<App />);
    const rail = within(screen.getByRole("navigation", { name: "应用导航" }));
    await user.click(rail.getByRole("button", { name: "工作" }));
    await user.click(await screen.findByRole("button", { name: "任务方案" }));
    await screen.findByText("此项目还没有任务方案。");
    expect(invoke).toHaveBeenCalledWith("list_managed_task_specs", {
      projectId: "project-1",
    });
    await user.click(screen.getByRole("button", { name: "返回工作" }));
    await screen.findByRole("complementary", { name: "工作导航" });
  });

  it("keeps a project draft across the first work receipt and returns to filtered work through the sidebar", async () => {
    vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
      "Windows NT 10.0",
    );
    const { start, close } = mockLauncher();
    let finishRead!: () => void;
    const firstWorkRead = new Promise<void>((resolve) => {
      finishRead = resolve;
    });
    const project = {
      id: "project-1",
      name: "AgentTerm",
      path: "E:\\AgentTerm",
    };
    invoke.mockImplementation(async (command) => {
      if (command === "get_project_context")
        return {
          project,
          registrationId: "a".repeat(64),
          version: "b".repeat(64),
          description: "项目资料核对",
          executionContext: "",
          resources: [],
          members: [],
        };
      if (command === "delivery_view") {
        await firstWorkRead;
        return {
          supported: true,
          enabled: false,
          entries: [],
          active: null,
          settings: null,
          occupancy: null,
        };
      }
      if (command === "local_task_history")
        return { items: [], before: null, unreadable: 0 };
      throw Error("unexpected " + command);
    });
    const user = userEvent.setup();
    render(<App />);
    const rail = within(screen.getByRole("navigation", { name: "应用导航" }));
    await user.click(rail.getByRole("button", { name: "全局搜索" }));
    const dialog = within(
      await screen.findByRole("dialog", { name: "全局搜索" }),
    );
    await user.type(dialog.getByRole("combobox"), "AgentTerm");
    await user.click(
      within(dialog.getByRole("group", { name: "项目" })).getByRole("option", {
        name: /AgentTerm/,
      }),
    );
    await screen.findByText("项目资料核对");
    await user.click(screen.getByRole("button", { name: "编辑资料" }));
    const description = screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "项目说明",
    });
    await user.type(description, "，继续编辑");
    finishRead();
    await screen.findByRole("complementary", { name: "工作导航" });
    expect(screen.getByRole("textbox", { name: "项目说明" })).toBe(description);
    expect(description.value).toBe("项目资料核对，继续编辑");
    await user.click(screen.getByRole("button", { name: "取消编辑" }));
    await user.click(screen.getByRole("button", { name: "查看项目工作" }));
    await screen.findByRole("heading", { level: 1, name: "AgentTerm" });
    await user.click(screen.getByRole("button", { name: "全部项目" }));
    const directory = within(
      await screen.findByRole("region", { name: "项目工作区" }),
    );
    await user.click(directory.getByRole("button", { name: "AgentTerm" }));
    await screen.findByText("项目资料核对");
    const sidebar = within(
      screen.getByRole("complementary", { name: "工作导航" }),
    );
    await user.click(sidebar.getByRole("button", { name: /^全部任务/ }));
    await screen.findByRole("heading", { level: 1, name: "全部任务" });
    expect(start).not.toHaveBeenCalled();
    expect(close).not.toHaveBeenCalled();
  });
  it("opens the original task from global search and keeps it when switching modules", async () => {
    vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
      "Windows NT 10.0",
    );
    const { start, close } = mockLauncher();
    const item = {
      id: "source-unique",
      planVersion: null,
      observedOnly: true,
      task: {
        source: { title: "搜索核对订单", note: "核对差额" },
        eligible: true,
        registration: { state: "linked", issue: { number: 72, closed: false } },
        flow: null,
      },
    };
    invoke.mockImplementation(async (command) => {
      if (command === "delivery_view")
        return {
          supported: true,
          enabled: false,
          entries: [item],
          active: null,
          settings: null,
          occupancy: null,
        };
      if (command === "local_task_history")
        return { items: [], before: null, unreadable: 0 };
      throw new Error("unexpected request " + command);
    });
    const user = userEvent.setup();
    render(<App />);
    const rail = within(screen.getByRole("navigation", { name: "应用导航" }));
    await user.click(rail.getByRole("button", { name: "团队" }));
    fireEvent.keyDown(document, { key: "k", ctrlKey: true });
    const popup = within(
      await screen.findByRole("dialog", { name: "全局搜索" }),
    );
    const input = popup.getByRole("combobox");
    await user.type(input, "#72");
    await popup.findByRole("option", { name: /搜索核对订单/ });
    await user.keyboard("{Enter}");
    expect(
      await screen.findByRole("heading", { name: "搜索核对订单" }),
    ).toBeTruthy();
    await user.click(rail.getByRole("button", { name: "设置" }));
    await user.click(rail.getByRole("button", { name: "工作" }));
    expect(
      await screen.findByRole("heading", { name: "搜索核对订单" }),
    ).toBeTruthy();
    expect(screen.queryByRole("tablist", { name: "已打开的会话" })).toBeNull();
    await user.click(rail.getByRole("button", { name: "返回会话" }));
    expect(screen.getByRole("tab", { name: /Claude Code/ })).toBeTruthy();
    expect(start).not.toHaveBeenCalled();
    expect(close).not.toHaveBeenCalled();
    expect(
      invoke.mock.calls.every(([cmd]) =>
        ["local_task_history", "delivery_view"].includes(cmd),
      ),
    ).toBe(true);
  });

  it("opens ended local work with its original history inside the same work navigation", async () => {
    vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
      "Windows NT 10.0",
    );
    mockLauncher();
    const task = {
      taskId: "archived-local",
      generation: 7,
      projectId: "project-1",
      title: "已结束的核对",
      owner: "本人",
    };
    invoke.mockImplementation(async (command) => {
      if (command === "delivery_view")
        return {
          supported: true,
          enabled: false,
          entries: [],
          active: null,
          settings: null,
          occupancy: null,
          lastScanAt: null,
          lastScanSlot: null,
        };
      if (command === "local_task_history")
        return { items: [task], before: null, unreadable: 0 };
      if (command === "local_task_history_document")
        return {
          revision: 1,
          plan: {
            ...task,
            goal: task.title,
            scope: "保留的原始范围",
            outputDir: "E:/fixture",
            steps: [],
          },
          events: [],
          artifacts: [],
        };
      return null;
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(
      within(
        screen.getByRole("complementary", { name: "项目与会话" }),
      ).getByRole("button", { name: /任务与接单/ }),
    );
    const ended = within(await screen.findByRole("region", { name: "已结束" }));
    await user.click(
      ended.getByRole("button", { name: "已结束的核对 · 已结束占用" }),
    );
    expect(await screen.findByText("保留的原始范围")).toBeTruthy();
    expect(
      screen.getByRole("complementary", { name: "工作导航" }),
    ).toBeTruthy();
    expect(
      within(
        screen.getByRole("complementary", { name: "本地历史任务属性" }),
      ).getByText("AgentTerm"),
    ).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("local_task_history_document", {
      taskId: "archived-local",
      generation: 7,
    });
    expect(
      invoke.mock.calls.some(([command]) => command === "workbench_snapshot"),
    ).toBe(false);
    await user.click(screen.getByRole("button", { name: "返回队列" }));
    expect(document.activeElement?.getAttribute("data-task-id")).toBe(
      "local:7:archived-local",
    );
    expect(
      invoke.mock.calls.every(([command]) =>
        [
          "delivery_view",
          "local_task_history",
          "local_task_history_document",
        ].includes(command),
      ),
    ).toBe(true);
  });

  it("opens the Windows intake workspace and returns through the existing session shell", async () => {
    vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue(
      "Windows NT 10.0",
    );
    const { close } = mockLauncher();
    invoke.mockImplementation(async (command) => {
      if (command === "local_task_history")
        return { items: [], before: null, unreadable: 0 };
      if (command === "delivery_view") {
        return {
          supported: true,
          enabled: false,
          entries: [],
          active: null,
          settings: null,
          lastScanSlot: null,
          lastScanAt: null,
        };
      }
      if (command === "workbench_snapshot") {
        throw new Error("此处只检查工作区导航");
      }
      return null;
    });
    const user = userEvent.setup();
    render(<App />);

    const sidebar = within(
      screen.getByRole("complementary", { name: "项目与会话" }),
    );
    await user.click(sidebar.getByRole("button", { name: /任务与接单/ }));
    expect(
      await screen.findByRole("heading", { name: "全部任务" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("complementary", { name: "项目与会话" }),
    ).toBeNull();
    await user.click(screen.getByRole("button", { name: "新建任务" }));
    expect(
      await screen.findByRole("heading", { name: "任务工作台" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("complementary", { name: "工作导航" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "返回队列" }));
    expect(
      await screen.findByRole("heading", { name: "全部任务" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "返回会话" }));
    expect(screen.getByRole("tab", { name: /Claude Code/ })).toBeTruthy();
    expect(close).not.toHaveBeenCalled();
  });

  it("requires confirmation before closing a running tab and supports Escape", async () => {
    const { close } = mockLauncher();
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: /关闭 Claude Code/ }));
    expect(screen.getByRole("alertdialog").textContent).toContain("仍在运行");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(close).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: /关闭 Claude Code/ }));
    await user.click(screen.getByRole("button", { name: "确认结束" }));
    expect(close).toHaveBeenCalledWith(session.info.id);
  });

  it("shows the authoritative update result", async () => {
    mockLauncher();
    invoke.mockResolvedValueOnce({
      currentVersion: "0.2.0-rc.14",
      latestVersion: "0.2.0-rc.14",
      updateAvailable: false,
      downloadUrl: null,
      notes: null,
      channel: "prerelease",
      message: "当前已是 0.2.0-rc.14",
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("button", { name: "检查更新" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("check_for_update"),
    );
    expect(await screen.findByText("当前已是 0.2.0-rc.14")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "关闭" }));
    expect(screen.queryByText("当前已是 0.2.0-rc.14")).toBeNull();
  });

  it("renders an inline update card when a new version is available", async () => {
    mockLauncher(vi.fn(), []);
    invoke
      .mockResolvedValueOnce({
        currentVersion: "0.2.0-rc.14",
        latestVersion: "0.2.0-rc.15",
        updateAvailable: true,
        downloadUrl: "https://example.com/setup.exe",
        notes: "修复剪贴板与体验优化",
        channel: "prerelease",
        message: "发现新版本 0.2.0-rc.15",
      })
      .mockResolvedValueOnce({
        liveSessions: [],
        dispatchActive: false,
        scheduledTaskId: null,
        hasActiveWork: false,
      })
      .mockResolvedValueOnce({
        status: "installing",
        version: "0.2.0-rc.15",
      });
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("button", { name: "检查更新" }));
    expect(await screen.findByText("发现新版本 0.2.0-rc.15")).toBeTruthy();
    expect(screen.getByText("修复剪贴板与体验优化")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "立即更新" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("install_update", {
        downloadUrl: "https://example.com/setup.exe",
        latestVersion: "0.2.0-rc.15",
        allowStopActive: false,
      }),
    );
  });

  it("lists all added projects in the bottom-left project management drawer", async () => {
    const requestRemove = vi.fn();
    vi.spyOn(projectsModule, "useProjects").mockReturnValue({
      projects: [
        { id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" },
        { id: "project-2", name: "DataWarehouse", path: "E:\\dw" },
      ],
      busy: false,
      loading: false,
      error: null,
      pendingRemoval: null,
      add: vi.fn(),
      requestRemove,
      cancelRemove: vi.fn(),
      confirmRemove: vi.fn(),
      refresh: vi.fn(),
    });
    mockLauncher();
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByText("项目管理（2）"));
    expect(screen.getByText("E:\\AgentTerm")).toBeTruthy();
    expect(screen.getByText("E:\\dw")).toBeTruthy();
    const removeButtons = screen.getAllByRole("button", {
      name: "移除项目记录",
    }) as HTMLButtonElement[];
    expect(removeButtons).toHaveLength(2);
    expect(removeButtons[0].disabled).toBe(true);
    expect(removeButtons[1].disabled).toBe(false);
    await user.click(removeButtons[1]);
    expect(requestRemove).toHaveBeenCalledWith("project-2");
  });

  it("shows streaming output badge on session tabs and settles to running without claiming completed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      mockLauncher();
      render(<App />);
      expect(swProps.latest?.onOutputActivity).toBeTruthy();
      swProps.latest?.onOutputActivity?.(session.info.id, "正在输出…");
      expect(await screen.findAllByText("输出中")).toHaveLength(2);
      await waitFor(() => {}, { timeout: 10 });
      vi.advanceTimersByTime(4000);
      await waitFor(() => expect(screen.queryByText("输出中")).toBeNull());
      expect(screen.queryByText("已完成")).toBeNull();
      expect(screen.getByText("运行中")).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it("detects running sessions before updating and allows download-only without exiting", async () => {
    mockLauncher();
    invoke
      .mockResolvedValueOnce({
        currentVersion: "0.2.0-rc.14",
        latestVersion: "0.2.0-rc.15",
        updateAvailable: true,
        downloadUrl:
          "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
        notes: "修复恢复问题",
        channel: "pre-release",
        message: "发现测试更新 0.2.0-rc.15",
      })
      .mockResolvedValueOnce({
        liveSessions: [session.info],
        dispatchActive: false,
        scheduledTaskId: null,
        hasActiveWork: true,
      })
      .mockResolvedValueOnce({
        downloadUrl:
          "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
        latestVersion: "0.2.0-rc.15",
        ready: true,
      });

    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("button", { name: "检查更新" }));

    const card = await screen.findByRole("status", { name: "版本更新" });
    expect(card.textContent).toContain("运行中的终端会话（1 个）");

    await user.click(
      screen.getByRole("button", { name: "仅下载安装包（稍后安装）" }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("download_update", {
        downloadUrl:
          "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
        latestVersion: "0.2.0-rc.15",
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "install_update",
      expect.anything(),
    );
    expect(
      await screen.findByRole("button", { name: "安装 0.2.0-rc.15" }),
    ).toBeTruthy();
  });

  it("blocks exit when active work appears during download", async () => {
    mockLauncher(vi.fn(), []);
    invoke
      .mockResolvedValueOnce({
        currentVersion: "0.2.0-rc.14",
        latestVersion: "0.2.0-rc.15",
        updateAvailable: true,
        downloadUrl:
          "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
        notes: "修复恢复问题",
        channel: "pre-release",
        message: "发现测试更新 0.2.0-rc.15",
      })
      .mockResolvedValueOnce({
        liveSessions: [],
        dispatchActive: false,
        scheduledTaskId: null,
        hasActiveWork: false,
      })
      .mockResolvedValueOnce({
        status: "blocked",
        installerReady: true,
        activity: {
          liveSessions: [],
          dispatchActive: true,
          scheduledTaskId: "nightly-job",
          hasActiveWork: true,
        },
      });

    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("button", { name: "检查更新" }));
    await user.click(await screen.findByRole("button", { name: "立即更新" }));

    const card = await screen.findByRole("status", { name: "版本更新" });
    expect(card.textContent).toContain("已就绪，当前仍有任务运行");
    expect(card.textContent).toContain("任务工作台中有正在执行的受控任务");
    expect(card.textContent).toContain("定时任务（nightly-job）正在执行");
    expect(
      screen.getByRole("button", { name: "保存会话并立即更新" }),
    ).toBeTruthy();
  });

  it("auto-recovers interrupted sessions on startup and surfaces task notices", async () => {
    const { start } = mockLauncher(vi.fn(), []);
    const consumeSession = vi.fn(async () => {});
    const dismiss = vi.fn(async () => {});
    vi.spyOn(updateRecoveryModule, "useUpdateRecovery").mockReturnValue({
      recovery: {
        createdAtMs: 1_763_650_000_000,
        targetVersion: "0.2.0-rc.15",
        sessions: [
          {
            id: "old-s1",
            toolId: "claude",
            toolName: "Claude Code",
            projectPath: "E:\\AgentTerm",
            title: "修复更新恢复",
            cliSessionId: "01234567-89ab-4cde-8123-456789abcdef",
          },
        ],
        hadActiveDispatch: true,
        interruptedScheduledTaskId: "daily-check",
      },
      loading: false,
      error: null,
      reload: vi.fn(),
      consumeSession,
      dismiss,
    });

    const user = userEvent.setup();
    render(<App />);

    const banner = screen.getByRole("region", { name: "更新后恢复" });
    expect(banner.textContent).toContain("应用已更新至 0.2.0-rc.15");
    expect(banner.textContent).toContain("修复更新恢复");
    expect(banner.textContent).toContain("受控任务正在执行");
    expect(banner.textContent).toContain("daily-check");

    await waitFor(() =>
      expect(start).toHaveBeenCalledWith(
        { id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" },
        expect.objectContaining({ id: "claude" }),
        {
          resume: true,
          cliSessionId: "01234567-89ab-4cde-8123-456789abcdef",
          title: "修复更新恢复",
        },
      ),
    );
    await waitFor(() => expect(consumeSession).toHaveBeenCalledWith("old-s1"));

    await user.click(screen.getByRole("button", { name: "暂不恢复" }));
    expect(dismiss).toHaveBeenCalledOnce();
  });

  it("allows manual retry or fresh launch when auto-recovery cannot resume a session", async () => {
    const start = vi.fn(async () => false);
    mockLauncher(vi.fn(), [], start);
    const consumeSession = vi.fn(async () => {});
    vi.spyOn(updateRecoveryModule, "useUpdateRecovery").mockReturnValue({
      recovery: {
        createdAtMs: 1_763_650_000_000,
        targetVersion: null,
        sessions: [
          {
            id: "old-s1",
            toolId: "claude",
            toolName: "Claude Code",
            projectPath: "E:\\AgentTerm",
            title: "失败重试会话",
            cliSessionId: "01234567-89ab-4cde-8123-456789abcdef",
          },
          {
            id: "old-s2",
            toolId: "claude",
            toolName: "Claude Code",
            projectPath: "E:\\AgentTerm",
            title: "未确认对话会话",
            cliSessionId: null,
          },
        ],
        hadActiveDispatch: false,
        interruptedScheduledTaskId: null,
      },
      loading: false,
      error: null,
      reload: vi.fn(),
      consumeSession,
      dismiss: vi.fn(async () => {}),
    });

    const user = userEvent.setup();
    render(<App />);

    const banner = screen.getByRole("region", { name: "更新后恢复" });
    expect(banner.textContent).toContain("发现上次退出前未结束的工作");
    expect(banner.textContent).toContain("无法确认原对话，请选择「新开终端」");

    await waitFor(() => expect(start).toHaveBeenCalledTimes(1));
    expect(consumeSession).not.toHaveBeenCalled();

    start.mockResolvedValueOnce(true);
    await user.click(screen.getByRole("button", { name: "恢复可接续会话" }));
    await waitFor(() => expect(consumeSession).toHaveBeenCalledWith("old-s1"));
  });

  it("switches interface skins, forwards themeId to sessions, and persists choice", async () => {
    mockLauncher();
    const user = userEvent.setup();
    const firstRender = render(<App />);

    expect(document.documentElement.dataset.theme).toBe("dark");
    await user.click(screen.getByRole("button", { name: /切换皮肤/ }));
    await user.click(screen.getByRole("menuitemradio", { name: /清爽浅白/ }));

    expect(document.documentElement.dataset.theme).toBe("light");
    expect(localStorage.getItem("agentterm-theme")).toBe("light");
    expect(swProps.latest?.themeId).toBe("light");

    firstRender.unmount();
    render(<App />);
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe("light"),
    );
    expect(swProps.latest?.themeId).toBe("light");
  });

  it("shows DeepSeek Harness ACP action and gates resume on cliSessionId", async () => {
    const { start } = mockLauncher(vi.fn(), []);
    vi.spyOn(toolsModule, "useTools").mockReturnValue({
      tools: [
        {
          id: "dsh",
          name: "DeepSeek Harness",
          state: { kind: "installed", path: "dsh.cmd", version: "0.2.2-rc.5" },
        },
      ],
      loading: false,
      error: null,
      refresh: vi.fn(),
    });
    vi.spyOn(historyModule, "useSessionHistory").mockReturnValue({
      records: [
        {
          id: "h-dsh-ok",
          toolId: "dsh",
          toolName: "DeepSeek Harness",
          projectPath: "E:\\AgentTerm",
          title: "ACP 历史会话",
          cliSessionId: "sess_abc123",
          startedAtMs: 1000,
          endedAtMs: 2000,
          exitReason: "已停止",
          outputBytes: 120,
        },
        {
          id: "h-dsh-no-id",
          toolId: "dsh",
          toolName: "DeepSeek Harness",
          projectPath: "E:\\AgentTerm",
          title: "未绑定会话",
          cliSessionId: null,
          startedAtMs: 900,
          endedAtMs: 950,
          exitReason: "异常退出",
          outputBytes: 0,
        },
      ],
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    const user = userEvent.setup();
    render(<App />);

    expect(
      screen.getByRole("button", { name: /DeepSeek Harness.*打开 ACP 对话/ }),
    ).toBeTruthy();

    const resumeButtons = screen.getAllByRole("button", { name: "接续对话" });
    expect((resumeButtons[0] as HTMLButtonElement).disabled).toBe(false);
    expect((resumeButtons[1] as HTMLButtonElement).disabled).toBe(true);

    await user.click(resumeButtons[0]);
    expect(start).toHaveBeenCalledWith(
      { id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" },
      expect.objectContaining({ id: "dsh" }),
      {
        resume: true,
        cliSessionId: "sess_abc123",
        title: "ACP 历史会话",
      },
    );
  });

  it("shows up to 20 history items by default, allows expanding, and gates resume on cliSessionId for all tools", async () => {
    const { start } = mockLauncher(vi.fn(), []);
    vi.spyOn(toolsModule, "useTools").mockReturnValue({
      tools: [
        {
          id: "claude",
          name: "Claude Code",
          state: { kind: "installed", path: "claude.exe", version: "2.1.336" },
        },
        {
          id: "codex",
          name: "Codex",
          state: { kind: "installed", path: "codex.cmd", version: "0.172.0" },
        },
      ],
      loading: false,
      error: null,
      refresh: vi.fn(),
    });
    const records = Array.from({ length: 22 }, (_, index) => ({
      id: `h-${index}`,
      toolId: index === 1 ? "codex" : "claude",
      toolName: index === 1 ? "Codex" : "Claude Code",
      projectPath: "E:\\AgentTerm",
      title: `历史会话 ${index}`,
      cliSessionId:
        index === 2
          ? null
          : `01234567-89ab-4cde-8123-${String(index).padStart(12, "0")}`,
      startedAtMs: 10_000 - index * 100,
      endedAtMs: 10_050 - index * 100,
      exitReason: "已停止",
      outputBytes: 100,
    }));
    vi.spyOn(historyModule, "useSessionHistory").mockReturnValue({
      records,
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    const user = userEvent.setup();
    render(<App />);

    expect(screen.getAllByRole("button", { name: "接续对话" })).toHaveLength(
      20,
    );
    const resumeButtons = screen.getAllByRole("button", {
      name: "接续对话",
    }) as HTMLButtonElement[];
    expect(resumeButtons[0].disabled).toBe(false);
    expect(resumeButtons[1].disabled).toBe(false);
    expect(resumeButtons[2].disabled).toBe(true);

    await user.click(resumeButtons[1]);
    expect(start).toHaveBeenCalledWith(
      { id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" },
      expect.objectContaining({ id: "codex" }),
      {
        resume: true,
        cliSessionId: "01234567-89ab-4cde-8123-000000000001",
        title: "历史会话 1",
      },
    );

    await user.click(screen.getByRole("button", { name: "展开全部（22）" }));
    expect(screen.getAllByRole("button", { name: "接续对话" })).toHaveLength(
      22,
    );
    const historyList = document.querySelector(".workspace-history-list");
    expect(historyList).toBeTruthy();
    const historyTags = Array.from(
      historyList!.querySelectorAll(".session-agent-tag"),
    ).map((el) => el.textContent);
    expect(historyTags).toContain("Codex");
    expect(historyTags).toContain("Claude");

    await user.click(screen.getByRole("button", { name: "收起" }));
    expect(screen.getAllByRole("button", { name: "接续对话" })).toHaveLength(
      20,
    );
    expect(screen.getByRole("button", { name: "展开全部（22）" })).toBeTruthy();
  });

  it("renders agent tags on active sidebar links and workspace tabs", () => {
    mockLauncher(vi.fn(), [
      {
        ...session,
        info: {
          ...session.info,
          id: "s-dsh",
          toolId: "dsh",
          toolName: "DeepSeek Harness",
        },
        label: "自定义标题",
      },
    ]);
    render(<App />);
    const sidebarTag = document.querySelector(
      ".workspace-session-link .session-agent-tag",
    );
    const tabTag = document.querySelector(".workspace-tab .session-agent-tag");
    expect(sidebarTag?.textContent).toBe("DSH");
    expect(tabTag?.textContent).toBe("DSH");
    expect(screen.getAllByText("自定义标题").length).toBeGreaterThanOrEqual(2);
  });

  it("queries and displays Agy 5-hour and weekly quota when an Agy session is active", async () => {
    vi.spyOn(toolsModule, "useTools").mockReturnValue({
      tools: [
        {
          id: "agy",
          name: "Agy",
          state: { kind: "installed", path: "agy.exe", version: "1.5.20" },
        },
      ],
      loading: false,
      error: null,
      refresh: vi.fn(),
    });
    mockLauncher(vi.fn(), [
      {
        ...session,
        info: {
          ...session.info,
          id: "s-agy",
          toolId: "agy",
          toolName: "Agy",
        },
        label: "Agy · 1",
      },
    ]);
    invoke.mockResolvedValueOnce({
      fetchedAtMs: 1_764_580_000_000,
      groups: [
        {
          name: "Gemini Models",
          description: "Models within this group: Gemini 4 Hydrogen",
          fiveHour: {
            window: "5h",
            name: "Five Hour Limit Remaining",
            remainingPercent: 49,
            resetTime: "2026-12-01T13:25:34Z",
          },
          weekly: {
            window: "weekly",
            name: "Weekly Limit Remaining",
            remainingPercent: 87,
            resetTime: "2026-12-08T08:25:34Z",
          },
        },
      ],
    });

    const user = userEvent.setup();
    render(<App />);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("get_agy_quota", {}),
    );
    const chip = await screen.findByRole("button", {
      name: "刷新 Agy 模型限额",
    });
    expect(chip.textContent).toBe("Agy 限额 · 5h 49% · 周 87%");
    expect(chip.getAttribute("title")).toContain("5 小时剩余：49%");
    expect(chip.getAttribute("title")).toContain("周限额剩余：87%");

    invoke.mockResolvedValueOnce({
      fetchedAtMs: 1_764_580_100_000,
      groups: [
        {
          name: "Gemini Models",
          fiveHour: {
            window: "5h",
            name: "Five Hour Limit Remaining",
            remainingPercent: 10,
          },
          weekly: {
            window: "weekly",
            name: "Weekly Limit Remaining",
            remainingPercent: 85,
          },
        },
      ],
    });
    await user.click(chip);
    await waitFor(() =>
      expect(chip.textContent).toBe("Agy 限额 · 5h 10% · 周 85%"),
    );
    expect(chip.getAttribute("data-tone")).toBe("warning");
  });
});
