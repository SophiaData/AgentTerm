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
import App from "./App";
import * as launcherModule from "./terminal/useLauncher";
import type { ActiveSession } from "./terminal/useLauncher";
import * as historyModule from "./terminal/useSessionHistory";
import * as toolsModule from "./tools/useTools";
import * as projectsModule from "./projects/useProjects";
import * as updateRecoveryModule from "./updates/useUpdateRecovery";
import { EXTERNAL_HISTORY_PREFLIGHT_COMMAND } from "./ExternalSessionsDialog";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
type LauncherStart = ReturnType<
  typeof launcherModule.createSessionStore
>["start"];
const emptyWorkbenchSnapshot = {
  ledger: {
    revision: 0,
    generation: 0,
    capacity: 1,
    activeCount: 0,
    queueCount: 0,
    active: null,
    activeTasks: [],
  },
  selectedTaskId: null,
  document: null,
  dispatchActive: false,
  queue: [],
};
const emptyBoardSnapshot = {
  revision: 0,
  schemaVersion: 1,
  tasks: [],
  worktrees: [],
  attempts: [],
  taskEvents: [],
  reviewComments: [],
};
const swProps = vi.hoisted(() => ({
  latest: null as null | {
    activities?: Record<string, string>;
    themeId?: string;
    onOutputActivity?: (id: string, text?: string) => void;
    onUserInput?: (id: string) => void;
    onOpenHandoff?: (sessionId: string) => void;
    handoffDraft?: {
      targetSessionId: string;
      targetProjectPath: string;
      text: string;
      validate?: () => boolean;
      complete: (inserted: boolean) => void;
    };
  },
}));
vi.mock("./terminal/SessionWorkspace", () => ({
  default: (props: {
    activities?: Record<string, string>;
    themeId?: string;
    onOutputActivity?: (id: string, text?: string) => void;
    onUserInput?: (id: string) => void;
    onToggleWorktree?: () => void;
    onOpenHandoff?: (sessionId: string) => void;
    handoffDraft?: {
      targetSessionId: string;
      targetProjectPath: string;
      text: string;
      validate?: () => boolean;
      complete: (inserted: boolean) => void;
    };
  }) => {
    swProps.latest = props;
    return (
      <button type="button" onClick={() => props.onToggleWorktree?.()}>
        差异
      </button>
    );
  },
}));
vi.mock("./files/ProjectFiles", () => ({ default: () => null }));

function queueInvokeResponses(responses: Record<string, unknown[]>) {
  const fallback = invoke.getMockImplementation();
  invoke.mockImplementation(async (command: string, args?: unknown) => {
    const queue = responses[command];
    if (queue?.length) {
      return queue.length > 1 ? queue.shift() : queue[0];
    }
    return fallback ? fallback(command, args) : emptyWorkbenchSnapshot;
  });
}

const session: ActiveSession = {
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
  connectionPhase: "ready",
  exitReason: null,
  closeError: null,
};

beforeEach(() => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "board_snapshot") return emptyBoardSnapshot;
    if (command === "bot_comms_list") {
      return { revision: 0, seq: 0, comms: [], policies: [], runs: [] };
    }
    if (command === "inbox_snapshot") {
      return { revision: 0, items: [], approvals: [], runs: [] };
    }
    if (command === "workbench_snapshot") return emptyWorkbenchSnapshot;
    if (command === "autopilot_list") return [];
    return emptyWorkbenchSnapshot;
  });
  listen.mockResolvedValue(() => undefined);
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
  sessions: ActiveSession[] = [session],
  start = vi.fn<LauncherStart>(async () => "session-new"),
) {
  const active = sessions[0] ?? null;
  const select = vi.fn();
  const startHandoff = vi.fn(async () => true);
  const launcherValue = {
    sessions,
    activeId: active?.info.id ?? null,
    paneIds: active ? [active.info.id] : [],
    focusRequest: 0,
    starting: false,
    closingId: null,
    startError: null,
    busy: false,
    session: active,
    select,
    focus: vi.fn(),
    split: vi.fn(),
    single: vi.fn(),
    showLauncher: vi.fn(),
    start,
    startHandoff,
    close,
    handleExit: vi.fn(),
    handleConnection: vi.fn(),
    reconcile: vi.fn(async () => true),
    rename: vi.fn(),
    autoName: vi.fn(),
  };
  const launcherSpy = vi
    .spyOn(launcherModule, "useLauncher")
    .mockReturnValue(launcherValue);
  return { close, start, select, startHandoff, launcherSpy, launcherValue };
}

async function openUpdateFromSettings(
  user: ReturnType<typeof userEvent.setup>,
) {
  await user.click(screen.getByRole("button", { name: "设置" }));
  await user.click(screen.getByRole("menuitem", { name: "检查更新" }));
}

describe("App interactions", () => {
  it("wires external history confirmation through the existing launcher payload", async () => {
    const { start } = mockLauncher();
    queueInvokeResponses({
      list_external_sessions: [
        {
          capturedAtMs: 1,
          platform: "windows",
          available: true,
          unavailableReason: null,
          sessions: [],
          excludedManaged: [],
        },
      ],
      list_external_session_history: [
        {
          snapshots: [
            {
              provider: "claude",
              available: true,
              unavailableReason: null,
              revision: "revision-app-1",
              historyState: "historicalMetadata",
              records: [
                {
                  provider: "claude",
                  canonicalProjectPath: "E:\\AgentTerm",
                  sessionId: "11111111-1111-4111-8111-111111111111",
                  startedAtMs: null,
                  updatedAtMs: null,
                  historyState: "historicalMetadata",
                },
              ],
            },
          ],
        },
      ],
      [EXTERNAL_HISTORY_PREFLIGHT_COMMAND]: [
        {
          canResume: true,
          unavailableReason: null,
          provider: "claude",
          canonicalProjectPath: "E:\\AgentTerm",
          sessionId: "11111111-1111-4111-8111-111111111111",
          historyRevision: "revision-app-1",
        },
      ],
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /外部会话/ }));
    fireEvent.click(
      await screen.findByRole("button", { name: "选择此历史" }),
    );
    const checkbox = (await screen.findByRole("checkbox")) as HTMLInputElement;
    await waitFor(() => expect(checkbox.disabled).toBe(false));
    fireEvent.click(checkbox);
    fireEvent.click(
      screen.getByRole("button", { name: "确认并启动受管会话" }),
    );
    await waitFor(() =>
      expect(start).toHaveBeenCalledWith(
        expect.objectContaining({ path: "E:\\AgentTerm" }),
        expect.objectContaining({ id: "claude" }),
        {
          resume: true,
          cliSessionId: "11111111-1111-4111-8111-111111111111",
          externalHistoryRevision: "revision-app-1",
        },
      ),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: /外部 Claude Code/ }),
      ).toBeNull(),
    );
  });

  it("marks a missing Tauri bridge without claiming task status succeeded", async () => {
    mockLauncher();
    const user = userEvent.setup();
    invoke.mockImplementation(async (command: string) => {
      if (command === "workbench_snapshot") {
        throw new Error(
          "Cannot read properties of undefined (reading 'invoke')",
        );
      }
      return command === "board_snapshot"
        ? emptyBoardSnapshot
        : emptyWorkbenchSnapshot;
    });
    render(<App />);
    await user.click(screen.getByRole("button", { name: /看板：/ }));

    const alert = await screen.findByRole("alert");
    expect(alert.getAttribute("data-bridge-unavailable")).toBe("true");
    expect(alert.textContent).toContain("暂时无法确认任务状态");
    expect(document.body.textContent).not.toContain("可以安排新任务");
    expect(screen.getByRole("button", { name: "重新读取状态" })).toBeTruthy();
  });

  it("keeps a real task backend error prominent and retryable", async () => {
    mockLauncher();
    const user = userEvent.setup();
    invoke.mockImplementation(async (command: string) => {
      if (command === "workbench_snapshot") {
        throw new Error("后端任务服务不可用");
      }
      return command === "board_snapshot"
        ? emptyBoardSnapshot
        : emptyWorkbenchSnapshot;
    });
    render(<App />);
    await user.click(screen.getByRole("button", { name: /看板：/ }));

    const alert = await screen.findByRole("alert");
    expect(alert.getAttribute("data-bridge-unavailable")).toBeNull();
    expect(alert.textContent).toContain("暂时无法确认任务状态");
    expect(screen.getByText("后端任务服务不可用")).toBeTruthy();
    expect(screen.getByRole("button", { name: "重新读取状态" })).toBeTruthy();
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

  it("hands text to a same-workspace ACP session draft without starting or sending a task", async () => {
    const source: ActiveSession = {
      ...session,
      label: "排查来源",
    };
    const target: ActiveSession = {
      ...session,
      info: {
        ...session.info,
        id: "session-target",
        toolId: "dsh",
        toolName: "DeepSeek Harness",
      },
      label: "接手目标",
    };
    const crossProject: ActiveSession = {
      ...session,
      info: {
        ...session.info,
        id: "session-other",
        projectPath: "E:\\Other",
      },
      label: "跨项目目标",
    };
    const { select, startHandoff } = mockLauncher(vi.fn(), [
      source,
      target,
      crossProject,
    ]);
    const user = userEvent.setup();
    render(<App />);

    act(() => swProps.latest?.onOpenHandoff?.(source.info.id));
    expect(
      screen.getByRole("dialog", { name: "把任务交给已有会话" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("radio", { name: "交接目标：跨项目目标" }),
    ).toBeNull();

    await user.click(screen.getByRole("radio", { name: "交接目标：接手目标" }));
    await user.type(screen.getByLabelText("交接说明"), "继续核对发布清单");
    await user.click(screen.getByRole("button", { name: "放入目标草稿" }));

    expect(select).toHaveBeenCalledWith(target.info.id);
    await waitFor(() => expect(swProps.latest?.handoffDraft).toBeTruthy());
    const pending = swProps.latest!.handoffDraft!;
    expect(pending.targetSessionId).toBe(target.info.id);
    expect(pending.targetProjectPath).toBe(target.info.projectPath);
    expect(pending.text).toContain("排查来源");
    expect(pending.text).toContain("接手目标");
    expect(pending.text).toContain("继续核对发布清单");
    expect(pending.text).not.toContain("E:\\AgentTerm");
    expect(pending.validate?.()).toBe(true);
    expect(startHandoff).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith(
      "acp_send_prompt",
      expect.anything(),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "worktree_handoff",
      expect.anything(),
    );

    act(() => pending.complete(true));
    await waitFor(() => expect(swProps.latest?.handoffDraft).toBeUndefined());
    expect(screen.getByText(/已把交接说明放入“接手目标”草稿/)).toBeTruthy();
  });

  it("cancels a pending draft handoff when the user leaves the session space", async () => {
    const source: ActiveSession = { ...session, label: "排查来源" };
    const target: ActiveSession = {
      ...session,
      info: {
        ...session.info,
        id: "session-target",
        toolId: "dsh",
        toolName: "DeepSeek Harness",
      },
      label: "接手目标",
    };
    mockLauncher(vi.fn(), [source, target]);
    const user = userEvent.setup();
    render(<App />);

    act(() => swProps.latest?.onOpenHandoff?.(source.info.id));
    await user.click(screen.getByRole("radio", { name: "交接目标：接手目标" }));
    await user.type(screen.getByLabelText("交接说明"), "继续处理");
    await user.click(screen.getByRole("button", { name: "放入目标草稿" }));
    await waitFor(() => expect(swProps.latest?.handoffDraft).toBeTruthy());

    await user.click(screen.getByRole("button", { name: /看板：/ }));
    expect(await screen.findByText(/交接说明未放入目标草稿/)).toBeTruthy();
  });

  it("disables a selected handoff target as soon as that session exits", async () => {
    const source: ActiveSession = { ...session, label: "排查来源" };
    const target: ActiveSession = {
      ...session,
      info: {
        ...session.info,
        id: "session-target",
        toolId: "dsh",
        toolName: "DeepSeek Harness",
      },
      label: "接手目标",
    };
    const { launcherSpy, launcherValue } = mockLauncher(vi.fn(), [
      source,
      target,
    ]);
    const user = userEvent.setup();
    const view = render(<App />);

    act(() => swProps.latest?.onOpenHandoff?.(source.info.id));
    await user.click(screen.getByRole("radio", { name: "交接目标：接手目标" }));
    await user.type(screen.getByLabelText("交接说明"), "继续处理");
    launcherSpy.mockReturnValue({
      ...launcherValue,
      sessions: [
        source,
        { ...target, running: false, connectionPhase: "exited" },
      ],
    });
    view.rerender(<App />);

    expect(
      (
        screen.getByRole("radio", {
          name: "交接目标：接手目标",
        }) as HTMLInputElement
      ).disabled,
    ).toBe(true);
    expect(
      (
        screen.getByRole("button", {
          name: "放入目标草稿",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("mounts the five primary spaces with honest Board, Workflow, Inbox and Auto content", async () => {
    mockLauncher();
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: /看板：/ }));
    expect(screen.getByRole("heading", { name: "看板" })).toBeTruthy();
    expect(
      await screen.findByRole("heading", { name: "多 Worktree 看板" }),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /流转：/ }));
    expect(
      await screen.findByRole("heading", {
        name: "流转拓扑与 Bot 通信审计",
      }),
    ).toBeTruthy();
    expect(await screen.findByText("还没有可展示的工作流")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "打开右侧抽屉" }));
    expect(
      screen.getByRole("complementary", { name: "右侧审阅抽屉" }),
    ).toBeTruthy();
    expect(await screen.findByText("最近通信审计")).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(
      screen.queryByRole("complementary", { name: "右侧审阅抽屉" }),
    ).toBeNull();
    await user.keyboard("{Control>}{Shift>}d{/Shift}{/Control}");
    expect(
      screen.getByRole("complementary", { name: "右侧审阅抽屉" }),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /收件箱：/ }));
    expect(await screen.findByText("当前没有需要你决策的事项")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /自动化：/ }));
    expect(screen.getByRole("heading", { name: "自动化" })).toBeTruthy();
    expect(await screen.findByText("还没有受控规则")).toBeTruthy();
    const createButton = screen.getByRole("button", {
      name: "创建规则",
    }) as HTMLButtonElement;
    expect(createButton.disabled).toBe(true);
    expect(screen.getByText("规则台")).toBeTruthy();
  });

  it("opens Worktree review in the responsive right drawer and closes it with Escape", async () => {
    mockLauncher();
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "差异" }));
    expect(
      screen.getByRole("complementary", { name: "Worktree 审阅" }),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /看板：/ }));
    expect(screen.getByText("看板", { selector: "h1" })).toBeTruthy();
    expect(
      screen.queryByRole("complementary", { name: "任务上下文与交付" }),
    ).toBeNull();
    await user.keyboard("{Escape}");
    expect(
      screen.queryByRole("complementary", { name: "Worktree 审阅" }),
    ).toBeNull();
  });

  it("shows the authoritative update result", async () => {
    mockLauncher();
    queueInvokeResponses({
      check_for_update: [
        {
          currentVersion: "0.2.0-rc.14",
          latestVersion: "0.2.0-rc.14",
          updateAvailable: false,
          downloadUrl: null,
          notes: null,
          channel: "prerelease",
          message: "当前已是 0.2.0-rc.14",
        },
      ],
    });
    const user = userEvent.setup();
    render(<App />);
    await openUpdateFromSettings(user);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("check_for_update"),
    );
    expect(await screen.findByText("当前已是 0.2.0-rc.14")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "关闭" }));
    expect(screen.queryByText("当前已是 0.2.0-rc.14")).toBeNull();
  });

  it("renders an inline update card when a new version is available", async () => {
    mockLauncher(vi.fn(), []);
    queueInvokeResponses({
      check_for_update: [
        {
          currentVersion: "0.2.0-rc.14",
          latestVersion: "0.2.0-rc.15",
          updateAvailable: true,
          downloadUrl: "https://example.com/setup.exe",
          notes: "修复剪贴板与体验优化",
          channel: "prerelease",
          message: "发现新版本 0.2.0-rc.15",
        },
      ],
      get_update_activity: [
        {
          liveSessions: [],
          dispatchActive: false,
          scheduledTaskId: null,
          hasActiveWork: false,
        },
      ],
      install_update: [{ status: "installing", version: "0.2.0-rc.15" }],
    });
    const user = userEvent.setup();
    render(<App />);
    await openUpdateFromSettings(user);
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
    queueInvokeResponses({
      check_for_update: [
        {
          currentVersion: "0.2.0-rc.14",
          latestVersion: "0.2.0-rc.15",
          updateAvailable: true,
          downloadUrl:
            "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
          notes: "修复恢复问题",
          channel: "pre-release",
          message: "发现测试更新 0.2.0-rc.15",
        },
      ],
      get_update_activity: [
        {
          liveSessions: [session.info],
          dispatchActive: false,
          scheduledTaskId: null,
          hasActiveWork: true,
        },
      ],
      download_update: [
        {
          downloadUrl:
            "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
          latestVersion: "0.2.0-rc.15",
          ready: true,
        },
      ],
    });

    const user = userEvent.setup();
    render(<App />);
    await openUpdateFromSettings(user);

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
    await user.click(screen.getByRole("button", { name: "设置" }));
    expect(
      await screen.findByRole("menuitem", { name: "安装 0.2.0-rc.15" }),
    ).toBeTruthy();
  });

  it("blocks exit when active work appears during download", async () => {
    mockLauncher(vi.fn(), []);
    queueInvokeResponses({
      check_for_update: [
        {
          currentVersion: "0.2.0-rc.14",
          latestVersion: "0.2.0-rc.15",
          updateAvailable: true,
          downloadUrl:
            "https://github.com/SophiaData/AgentTerm/releases/download/v0.2.0-rc.15/AgentTerm-0.2.0-rc.15-windows-x64-setup.exe",
          notes: "修复恢复问题",
          channel: "pre-release",
          message: "发现测试更新 0.2.0-rc.15",
        },
      ],
      get_update_activity: [
        {
          liveSessions: [],
          dispatchActive: false,
          scheduledTaskId: null,
          hasActiveWork: false,
        },
      ],
      install_update: [
        {
          status: "blocked",
          installerReady: true,
          activity: {
            liveSessions: [],
            dispatchActive: true,
            scheduledTaskId: "nightly-job",
            hasActiveWork: true,
          },
        },
      ],
    });

    const user = userEvent.setup();
    render(<App />);
    await openUpdateFromSettings(user);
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
    const start = vi.fn<LauncherStart>(async () => null);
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

    start.mockResolvedValueOnce("session-new");
    await user.click(screen.getByRole("button", { name: "恢复可接续会话" }));
    await waitFor(() => expect(consumeSession).toHaveBeenCalledWith("old-s1"));
  });

  it("switches interface skins, forwards themeId to sessions, and persists choice", async () => {
    mockLauncher();
    const user = userEvent.setup();
    const firstRender = render(<App />);

    expect(document.documentElement.dataset.theme).toBe("dark");
    await user.click(screen.getByRole("button", { name: /切换皮肤/ }));
    await user.click(
      screen.getByRole("menuitemradio", { name: /Paper Light/ }),
    );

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

  it("binds abnormal confirmation to the exact source history record", async () => {
    const { start } = mockLauncher(vi.fn(), []);
    const cliSessionId = "01234567-89ab-4cde-8123-456789abcdef";
    vi.spyOn(historyModule, "useSessionHistory").mockReturnValue({
      records: [
        {
          id: "history-crashed",
          toolId: "claude",
          toolName: "Claude Code",
          projectPath: "E:\\AgentTerm",
          title: "长时任务待核实",
          cliSessionId,
          startedAtMs: 1000,
          endedAtMs: null,
          exitReason: null,
          outputBytes: null,
          recoveryAllowed: true,
        },
      ],
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("button", { name: "确认接续" }));

    expect(start).toHaveBeenCalledWith(
      { id: "project-1", name: "AgentTerm", path: "E:\\AgentTerm" },
      expect.objectContaining({ id: "claude" }),
      {
        resume: true,
        cliSessionId,
        title: "长时任务待核实",
        recoverySourceId: "history-crashed",
      },
    );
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
});
