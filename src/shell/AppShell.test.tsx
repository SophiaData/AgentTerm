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
    for (const label of ["Inbox", "Threads", "Board", "Workflow", "Auto"]) {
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
    ).toBe("C · 切换上下文侧栏");
    expect(
      screen
        .getByRole("button", { name: "打开右侧抽屉" })
        .getAttribute("title"),
    ).toBe("D · 切换右侧抽屉");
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

  it("does not trigger single-key shortcuts during IME composition or text input", () => {
    const onToggleSidebar = vi.fn();
    const onToggleRightDrawer = vi.fn();
    renderShell({
      onToggleSidebar,
      onToggleRightDrawer,
      children: <input aria-label="测试输入" />,
    });

    fireEvent.keyDown(window, {
      key: "c",
      isComposing: true,
    });
    fireEvent.keyDown(window, {
      key: "d",
      keyCode: 229,
    });
    fireEvent.keyDown(screen.getByLabelText("测试输入"), { key: "c" });
    fireEvent.keyDown(screen.getByLabelText("测试输入"), { key: "d" });
    expect(onToggleSidebar).not.toHaveBeenCalled();
    expect(onToggleRightDrawer).not.toHaveBeenCalled();

    fireEvent.keyDown(window, { key: "c" });
    fireEvent.keyDown(window, { key: "d" });
    expect(onToggleSidebar).toHaveBeenCalledTimes(1);
    expect(onToggleRightDrawer).toHaveBeenCalledTimes(1);
  });

  it("opens the Ask Orchestrator palette with Ctrl+J and changes themes", async () => {
    const user = userEvent.setup();
    const onThemeChange = vi.fn();
    renderShell({ onThemeChange });
    fireEvent.keyDown(window, { key: "j", ctrlKey: true });
    expect(
      await screen.findByRole("dialog", { name: "Ask Orchestrator" }),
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
      screen.getByRole("tab", { name: "Diff" }).getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByRole("tab", { name: "Bot Comms" })).toBeTruthy();
    expect(screen.getByRole("tab", { name: "Split" })).toBeTruthy();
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
      await screen.findByRole("dialog", { name: "Command Palette" }),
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
      screen
        .getByRole("tab", { name: "Bot Comms" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.queryByRole("tab", { name: "Diff" })).toBeNull();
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
});
