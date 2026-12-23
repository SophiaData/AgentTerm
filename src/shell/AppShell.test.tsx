// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import AppShell, { type ShellCommand } from "./AppShell";

afterEach(cleanup);

function renderShell(overrides: Partial<Parameters<typeof AppShell>[0]> = {}) {
  const commands: ShellCommand[] = [
    {
      id: "board",
      label: "Board · 多 Worktree 看板",
      detail: "切换一级空间",
      run: vi.fn(),
    },
  ];
  const props: Parameters<typeof AppShell>[0] = {
    activeSpace: "threads",
    onSpaceChange: vi.fn(),
    sidebar: <div>Runtime 列表</div>,
    sidebarCollapsed: false,
    sidebarOpen: false,
    narrowSidebar: false,
    onToggleSidebar: vi.fn(),
    onCloseSidebar: vi.fn(),
    breadcrumb: ["Threads", "当前会话"],
    branchLabel: "agent/ui",
    children: <div>会话内容</div>,
    rightDrawer: <div>Worktree Diff</div>,
    secondaryPanel: <div>Bot 通信</div>,
    rightDrawerOpen: false,
    onToggleRightDrawer: vi.fn(),
    onCloseRightDrawer: vi.fn(),
    activeSessions: 2,
    daemonOnline: true,
    onReconnect: vi.fn(),
    themeId: "dark",
    onThemeChange: vi.fn(),
    onOpenRemote: vi.fn(),
    onCheckUpdate: vi.fn(),
    onManageProjects: vi.fn(),
    commands,
    ...overrides,
  };
  return { view: render(<AppShell {...props} />), props };
}

describe("AppShell v2", () => {
  it("exposes five primary spaces and keeps the global topbar to four groups", () => {
    const { view } = renderShell();
    for (const label of ["收件箱", "会话", "看板", "流转", "自动化"]) {
      expect(
        screen.getByRole("button", { name: new RegExp(`^${label}：`) }),
      ).toBeTruthy();
    }
    const topbar = view.container.querySelector(".at-topbar")!;
    expect(topbar.children).toHaveLength(2);
    expect(topbar.querySelector(".at-breadcrumb")).toBeTruthy();
    expect(topbar.querySelector(".at-command-trigger")).toBeTruthy();
    expect(topbar.querySelector(".at-branch-chip")).toBeTruthy();
    expect(topbar.querySelector(".at-sidebar-toggle")).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: "收起上下文侧栏" })
        .getAttribute("title"),
    ).toBe("Ctrl+B · 切换上下文侧栏");
    expect(
      screen
        .getByRole("button", { name: "打开右侧抽屉" })
        .getAttribute("title"),
    ).toBe("Ctrl+Shift+D · 切换右侧抽屉");
    expect(screen.getByText("2 个活跃会话")).toBeTruthy();
    expect(screen.getByText("Runtime 在线")).toBeTruthy();
  });

  it("opens the command palette with Ctrl+K and runs the first matching command", async () => {
    const user = userEvent.setup();
    const onSpaceChange = vi.fn();
    const { props } = renderShell({
      commands: [
        {
          id: "inbox",
          label: "Inbox · 待你决策",
          detail: "切换一级空间",
          run: () => onSpaceChange("inbox"),
        },
      ],
    });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = await screen.findByLabelText("筛选命令");
    await user.type(input, "inbox{Enter}");
    expect(onSpaceChange).toHaveBeenCalledWith("inbox");
    expect(props.commands[0].detail).toBe("切换一级空间");
  });

  it("toggles the sidebar and drawer only with command-modified shortcuts, never bare letters", () => {
    const onToggleSidebar = vi.fn();
    const onToggleRightDrawer = vi.fn();
    renderShell({
      onToggleSidebar,
      onToggleRightDrawer,
      children: <input aria-label="测试输入" />,
    });

    fireEvent.keyDown(window, { key: "b", ctrlKey: true, isComposing: true });
    fireEvent.keyDown(window, {
      key: "d",
      ctrlKey: true,
      shiftKey: true,
      keyCode: 229,
    });
    fireEvent.keyDown(screen.getByLabelText("测试输入"), { key: "c" });
    fireEvent.keyDown(screen.getByLabelText("测试输入"), { key: "d" });
    fireEvent.keyDown(window, { key: "c" });
    fireEvent.keyDown(window, { key: "d" });
    expect(onToggleSidebar).not.toHaveBeenCalled();
    expect(onToggleRightDrawer).not.toHaveBeenCalled();

    fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    fireEvent.keyDown(window, { key: "d", ctrlKey: true, shiftKey: true });
    expect(onToggleSidebar).toHaveBeenCalledTimes(1);
    expect(onToggleRightDrawer).toHaveBeenCalledTimes(1);
  });

  it("opens the Ask Orchestrator palette with Ctrl+J and changes themes", async () => {
    const user = userEvent.setup();
    const onThemeChange = vi.fn();
    renderShell({ onThemeChange });
    fireEvent.keyDown(window, { key: "j", ctrlKey: true });
    expect(
      await screen.findByRole("dialog", { name: "编排助手" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "关闭命令面板" }));
    await user.click(
      screen.getByRole("button", { name: /切换皮肤，当前：Obsidian/ }),
    );
    await user.click(screen.getByRole("menuitemradio", { name: /Forest/ }));
    expect(onThemeChange).toHaveBeenCalledWith("forest");
  });

  it("shows the reconnect banner and drawer tabs without changing the topbar", () => {
    const { view } = renderShell({
      daemonOnline: false,
      rightDrawerOpen: true,
    });
    expect(screen.getByRole("alert").textContent).toContain("Runtime 连接中断");
    expect(
      screen.getByRole("tab", { name: "差异" }).getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByRole("tab", { name: "协作" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "分栏" })).toBeTruthy();
    expect(
      view.container.querySelectorAll(".at-topbar-actions > *"),
    ).toHaveLength(3);
  });

  it("closes the palette, then menus, then the drawer with one action per Escape", async () => {
    const onCloseRightDrawer = vi.fn();
    renderShell({
      rightDrawerOpen: true,
      onCloseRightDrawer,
    });

    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(
      await screen.findByRole("dialog", { name: "命令面板" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    expect(screen.getByRole("menu", { name: "设置" })).toBeTruthy();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("menu", { name: "设置" })).toBeTruthy();
    expect(onCloseRightDrawer).not.toHaveBeenCalled();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "设置" })).toBeNull();
    expect(onCloseRightDrawer).not.toHaveBeenCalled();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseRightDrawer).toHaveBeenCalledTimes(1);
  });

  it("closes the command palette from its backdrop without closing the drawer", async () => {
    const onCloseRightDrawer = vi.fn();
    const { view } = renderShell({
      rightDrawerOpen: true,
      onCloseRightDrawer,
    });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(await screen.findByRole("dialog")).toBeTruthy();

    const backdrop = view.container.querySelector(".at-palette-backdrop");
    expect(backdrop).toBeTruthy();
    fireEvent.click(backdrop!);

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onCloseRightDrawer).not.toHaveBeenCalled();
  });

  it("defaults to Bot Comms when only the secondary drawer is available", () => {
    renderShell({
      activeSpace: "workflow",
      rightDrawer: undefined,
      rightDrawerOpen: true,
    });

    expect(
      screen.getByRole("complementary", { name: "右侧审阅抽屉" }),
    ).toBeTruthy();
    expect(screen.getByText("Bot 通信")).toBeTruthy();
    expect(
      screen.getByRole("tab", { name: "协作" }).getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.queryByRole("tab", { name: "差异" })).toBeNull();
  });

  it("keeps protocol compatibility issues visible without hiding the offline banner", () => {
    renderShell({
      daemonCompatibilityIssues: [
        "agenttermd 协议版本 2 与客户端要求 1 不一致；请升级或回退到相互匹配的版本。",
      ],
    });
    const banner = screen.getByRole("status", { name: "daemon 协议兼容性" });
    expect(banner.textContent).toContain("daemon 协议不兼容");
    expect(banner.textContent).toContain("协议版本 2");
    expect(screen.queryByText("Runtime 连接中断")).toBeNull();
  });

  it("does not show a compatibility banner when the daemon matches", () => {
    renderShell({ daemonCompatibilityIssues: [] });
    expect(
      screen.queryByRole("status", { name: "daemon 协议兼容性" }),
    ).toBeNull();
  });

  it("moves the palette highlight with the arrow keys and runs the highlighted command", async () => {
    const first = vi.fn();
    const second = vi.fn();
    renderShell({
      commands: [
        { id: "first", label: "第一项", detail: "动作一", run: first },
        { id: "second", label: "第二项", detail: "动作二", run: second },
      ],
    });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = await screen.findByLabelText("筛选命令");
    const options = screen.getAllByRole("option");
    expect(options[0].getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(screen.getAllByRole("option")[1].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input, { key: "ArrowUp" });
    fireEvent.keyDown(input, { key: "ArrowDown" });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(second).toHaveBeenCalledTimes(1);
    expect(first).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog", { name: "命令面板" })).toBeNull();
  });

  it("closes the theme popover on a pointer down outside of it", async () => {
    renderShell();
    fireEvent.click(
      screen.getByRole("button", { name: /切换皮肤，当前：Obsidian/ }),
    );
    expect(screen.getByRole("menu", { name: "选择界面皮肤" })).toBeTruthy();
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu", { name: "选择界面皮肤" })).toBeNull();
  });

  it("closes the narrow sidebar overlay on Escape", () => {
    const onCloseSidebar = vi.fn();
    renderShell({ narrowSidebar: true, sidebarOpen: true, onCloseSidebar });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseSidebar).toHaveBeenCalledTimes(1);
  });

  it("resizes the sidebar width from the separator keyboard handle", () => {
    const onSidebarWidthChange = vi.fn();
    renderShell({ sidebarWidth: 228, onSidebarWidthChange });
    const handle = screen.getByRole("separator", {
      name: "调整上下文侧栏宽度",
    });
    expect(handle.getAttribute("aria-valuenow")).toBe("228");
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(onSidebarWidthChange).toHaveBeenCalledWith(236);
  });

  it("ignores Ctrl/Cmd+Shift+B and keeps the sidebar toggle for Ctrl/Cmd+B only", () => {
    const onToggleSidebar = vi.fn();
    renderShell({ onToggleSidebar });
    fireEvent.keyDown(window, { key: "B", ctrlKey: true, shiftKey: true });
    fireEvent.keyDown(window, { key: "b", metaKey: true, shiftKey: true });
    expect(onToggleSidebar).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: "b", metaKey: true });
    expect(onToggleSidebar).toHaveBeenCalledTimes(1);
  });

  it("scrolls the palette highlight into view with the arrow keys", async () => {
    const original = Element.prototype.scrollIntoView;
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    try {
      renderShell({
        commands: [
          { id: "one", label: "第一项", detail: "动作一", run: vi.fn() },
          { id: "two", label: "第二项", detail: "动作二", run: vi.fn() },
        ],
      });
      fireEvent.keyDown(window, { key: "k", ctrlKey: true });
      const input = await screen.findByLabelText("筛选命令");
      scrollIntoView.mockClear();
      fireEvent.keyDown(input, { key: "ArrowDown" });
      expect(scrollIntoView).toHaveBeenCalledWith({ block: "nearest" });
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  it("keeps the runtime inspector drawer resizable and drops the duplicate worker count", () => {
    const onSideWidthChange = vi.fn();
    renderShell({
      runtimeInspectorOpen: true,
      inspector: <div>运行态明细内容</div>,
      sideWidth: 420,
      onSideWidthChange,
      runtimeStatus: {
        revision: 1,
        generatedAt: 1,
        maxWorkers: 3,
        activeWorkers: 1,
        workers: [],
        rateLimits: [],
        runningRuns: 0,
        pausedRuns: 0,
        waitingApprovalRuns: 0,
        queuedRuns: 0,
      },
    });
    const inspector = screen.getByRole("complementary", {
      name: "运行态 Inspector",
    });
    expect(inspector.textContent).toContain("运行态明细内容");
    expect(screen.queryByText(/工作槽/)).toBeNull();
    const handle = screen.getByRole("separator", { name: "调整右侧抽屉宽度" });
    expect(handle.getAttribute("aria-valuenow")).toBe("420");
    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(onSideWidthChange).toHaveBeenCalledWith(428);
  });

  it("reserves terminal space in docked mode and still resizes an overlay", () => {
    const original = window.innerWidth;
    const onSideWidthChange = vi.fn();
    try {
      window.innerWidth = 1360;
      const { view } = renderShell({
        runtimeInspectorOpen: true,
        inspector: <div>明细</div>,
        sidebarWidth: 600,
        sideWidth: 900,
        onSideWidthChange,
      });
      const shell = view.container.querySelector<HTMLElement>(".at-shell")!;
      const handle = screen.getByRole("separator", {
        name: "调整右侧抽屉宽度",
      });
      expect(shell.style.getPropertyValue("--at-sidebar-width")).toBe("584px");
      expect(handle.getAttribute("aria-valuenow")).toBe("240");

      window.innerWidth = 720;
      fireEvent(window, new Event("resize"));
      expect(shell.style.getPropertyValue("--at-sidebar-width")).toBe("600px");
      expect(handle.getAttribute("aria-valuenow")).toBe("664");
      expect(handle.getAttribute("aria-valuemax")).toBe("664");
      fireEvent.keyDown(handle, { key: "ArrowRight" });
      expect(onSideWidthChange).toHaveBeenCalledWith(656);
    } finally {
      window.innerWidth = original;
    }
  });
});
