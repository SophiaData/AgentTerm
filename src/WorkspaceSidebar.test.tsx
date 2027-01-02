// @vitest-environment jsdom
import { createRef } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PRODUCT_NAME } from "./meta";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import type { ActiveSession } from "./terminal/useLauncher";
import type { ToolStatus } from "./tools/types";
import WorkspaceSidebar from "./WorkspaceSidebar";

afterEach(cleanup);

const projectA: Project = {
  id: "p-1",
  name: "AgentTerm",
  path: "E:\\AgentTerm",
};
const projectB: Project = {
  id: "p-2",
  name: "Other",
  path: "E:\\Other",
};
const installed: ToolStatus = {
  id: "codex",
  name: "Codex",
  state: { kind: "installed", path: "codex.exe", version: "1.0" },
};
const missing: ToolStatus = {
  id: "claude",
  name: "Claude Code",
  state: { kind: "missing" },
};

function makeSession(
  id: string,
  overrides: Partial<ActiveSession> = {},
): ActiveSession {
  return {
    info: {
      id,
      toolId: "codex",
      toolName: "Codex",
      projectPath: projectA.path,
    },
    label: `Codex · ${id}`,
    titleSource: "default",
    running: true,
    statusUnknown: false,
    exitReason: null,
    closeError: null,
    ...overrides,
  };
}

const active = makeSession("s-1");
const ended = makeSession("s-2", { running: false, exitReason: "已停止" });
const unknown = makeSession("s-3", {
  info: {
    id: "s-3",
    toolId: "codex",
    toolName: "Codex",
    projectPath: projectB.path,
  },
  statusUnknown: true,
});
const idle = makeSession("s-4", {
  info: {
    id: "s-4",
    toolId: "codex",
    toolName: "Codex",
    projectPath: projectB.path,
  },
});
const orphan = makeSession("s-5", {
  info: {
    id: "s-5",
    toolId: "dsh",
    toolName: "DeepSeek Harness",
    projectPath: "E:\\Elsewhere",
  },
  label: "DSH · 游离会话",
});

type Props = Parameters<typeof WorkspaceSidebar>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    projects: [projectA, projectB],
    projectsLoading: false,
    projectsError: null,
    pendingRemoval: null,
    selectedProject: projectA,
    projectBusy: false,
    sessions: [],
    activeSessionId: null,
    sessionActivities: {},
    launcherBusy: false,
    launcherStarting: false,
    daemonOnline: true,
    tools: [installed, missing],
    toolsLoading: false,
    toolsError: null,
    runningCount: 0,
    unknownCount: 0,
    detailsRef: createRef<HTMLDetailsElement | null>(),
    onAddProject: vi.fn(),
    onShowLauncher: vi.fn(),
    onSelectProject: vi.fn(),
    onSelectSession: vi.fn(),
    onRefreshRuntime: vi.fn(),
    onOpenExternalSessions: vi.fn(),
    onRequestRemove: vi.fn(),
    onCancelRemove: vi.fn(),
    onConfirmRemove: vi.fn(),
    ...overrides,
  };
}

describe("WorkspaceSidebar", () => {
  it("renders the brand and selects projects", () => {
    const onSelectProject = vi.fn();
    const view = render(
      <WorkspaceSidebar {...makeProps({ onSelectProject })} />,
    );
    expect(
      view.container.querySelector(".workspace-brand strong")?.textContent,
    ).toBe(PRODUCT_NAME);
    expect(screen.getByRole("heading", { name: "项目" })).toBeTruthy();
    const projects =
      view.container.querySelectorAll<HTMLButtonElement>(".workspace-project");
    expect(projects).toHaveLength(2);
    expect(projects[0].getAttribute("aria-current")).toBe("true");
    expect(projects[1].getAttribute("aria-current")).toBeNull();
    expect(projects[0].getAttribute("title")).toBe(displayPath(projectA.path));
    expect(projects[0].textContent).toContain("AgentTerm");
    expect(projects[1].textContent).toContain("Other");
    fireEvent.click(projects[1]);
    expect(onSelectProject).toHaveBeenCalledWith(projectB);
    fireEvent.click(projects[0]);
    expect(onSelectProject).toHaveBeenCalledWith(projectA);
  });

  it("renders sessions under their project with activity labels", () => {
    const onSelectSession = vi.fn();
    const view = render(
      <WorkspaceSidebar
        {...makeProps({
          sessions: [active, ended, unknown, idle, orphan],
          sessionActivities: { "s-1": "working" },
          activeSessionId: "s-1",
          runningCount: 2,
          unknownCount: 1,
          onSelectSession,
        })}
      />,
    );
    const links = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-session-link",
    );
    expect(links).toHaveLength(5);
    const first = links[0];
    expect(first.getAttribute("aria-current")).toBe("true");
    expect(first.className).toBe("workspace-session-link");
    expect(first.textContent).toContain("Codex");
    expect(first.textContent).toContain("Codex · s-1");
    expect(first.textContent).toContain("输出中");
    expect(first.querySelector(".session-dot.is-working")).toBeTruthy();
    expect(first.getAttribute("title")).toBe(displayPath(projectA.path));
    expect(links[1].textContent).toContain("已结束");
    expect(links[1].querySelector(".session-dot")?.className).toBe(
      "session-dot",
    );
    expect(links[2].getAttribute("aria-current")).toBeNull();
    expect(links[2].textContent).toContain("状态未知");
    expect(links[2].querySelector(".session-dot.is-unknown")).toBeTruthy();
    expect(links[3].textContent).toContain("运行中");
    expect(links[3].querySelector(".session-dot.is-running")).toBeTruthy();
    expect(links[4].textContent).toContain("DSH");
    expect(links[4].textContent).toContain("DSH · 游离会话");
    expect(
      links[4].querySelector(".session-agent-tag")?.getAttribute("data-agent"),
    ).toBe("dsh");
    fireEvent.click(links[1]);
    expect(onSelectSession).toHaveBeenCalledWith(ended);
    const projectItems = view.container.querySelectorAll(
      ".workspace-projects > li",
    );
    expect(
      projectItems[0].querySelectorAll(".workspace-session-link"),
    ).toHaveLength(2);
    expect(
      projectItems[1].querySelectorAll(".workspace-session-link"),
    ).toHaveLength(2);
  });

  it("lists sessions for closed or removed projects under other open sessions", () => {
    const view = render(
      <WorkspaceSidebar
        {...makeProps({ sessions: [active, orphan], activeSessionId: "s-5" })}
      />,
    );
    expect(
      screen.getByRole("heading", { name: "其他已打开会话" }),
    ).toBeTruthy();
    const other = view.container.querySelectorAll(
      ".sidebar-current-session .workspace-session-link",
    );
    expect(other).toHaveLength(1);
    expect(other[0].textContent).toContain("DSH · 游离会话");
    expect(other[0].getAttribute("aria-current")).toBe("true");
  });

  it("omits the other-sessions section when every session belongs to a project", () => {
    const view = render(
      <WorkspaceSidebar {...makeProps({ sessions: [active, ended] })} />,
    );
    expect(
      screen.queryByRole("heading", { name: "其他已打开会话" }),
    ).toBeNull();
    expect(view.container.querySelector(".sidebar-current-session")).toBeNull();
  });

  it("shows loading, error and empty states for projects", () => {
    const view = render(
      <WorkspaceSidebar
        {...makeProps({
          projects: [],
          projectsLoading: true,
          selectedProject: undefined,
        })}
      />,
    );
    expect(screen.getByText("正在读取项目…")).toBeTruthy();
    expect(view.container.querySelector(".sidebar-details")).toBeNull();
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          projects: [],
          projectsError: "无法读取项目",
          selectedProject: undefined,
        })}
      />,
    );
    expect(screen.getByRole("alert").textContent).toContain("无法读取项目");
    expect(
      screen.getByText("添加已有目录，在项目里打开 Agent 会话。"),
    ).toBeTruthy();
    expect(view.container.querySelector(".sidebar-details")).toBeNull();
  });

  it("wires adding projects and opening the launcher with busy states", () => {
    const onAddProject = vi.fn();
    const onShowLauncher = vi.fn();
    const view = render(
      <WorkspaceSidebar {...makeProps({ onAddProject, onShowLauncher })} />,
    );
    const add = screen.getByRole("button", {
      name: "添加项目",
    }) as HTMLButtonElement;
    expect(add.getAttribute("title")).toBe("添加已有项目目录");
    fireEvent.click(add);
    expect(onAddProject).toHaveBeenCalledTimes(1);
    const newSession = screen.getByRole("button", {
      name: /新建会话/,
    }) as HTMLButtonElement;
    fireEvent.click(newSession);
    expect(onShowLauncher).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          onAddProject,
          onShowLauncher,
          projectBusy: true,
          launcherStarting: true,
        })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "添加项目" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: /新建会话/ }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("summarizes runtime health, refreshes it and reports tool errors", () => {
    const onRefreshRuntime = vi.fn();
    const view = render(
      <WorkspaceSidebar {...makeProps({ onRefreshRuntime })} />,
    );
    expect(screen.getByRole("region", { name: "Runtime 健康" })).toBeTruthy();
    expect(screen.getByText("1/2 CLI 就绪")).toBeTruthy();
    expect(
      view.container
        .querySelector(".at-runtime-dot")
        ?.getAttribute("data-online"),
    ).toBe("true");
    const refresh = screen.getByRole("button", {
      name: "重新检测 Runtime 与 CLI 工具",
    }) as HTMLButtonElement;
    fireEvent.click(refresh);
    expect(onRefreshRuntime).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          onRefreshRuntime,
          daemonOnline: false,
          toolsLoading: true,
        })}
      />,
    );
    expect(screen.getByText("检测中")).toBeTruthy();
    expect(
      view.container
        .querySelector(".at-runtime-dot")
        ?.getAttribute("data-online"),
    ).toBe("false");
    expect(
      (
        screen.getByRole("button", {
          name: "重新检测 Runtime 与 CLI 工具",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          onRefreshRuntime,
          launcherBusy: true,
          toolsError: "检测失败",
        })}
      />,
    );
    expect(
      (
        screen.getByRole("button", {
          name: "重新检测 Runtime 与 CLI 工具",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(screen.getByRole("alert").textContent).toContain("检测失败");
  });

  it("opens external session discovery from every workspace state", () => {
    const onOpenExternalSessions = vi.fn();
    const view = render(
      <WorkspaceSidebar
        {...makeProps({
          sessions: [active],
          activeSessionId: active.info.id,
          onOpenExternalSessions,
        })}
      />,
    );
    const button = screen.getByRole("button", { name: /外部会话/ });
    expect(button.getAttribute("title")).toContain("外部 Claude Code / Codex");
    expect(button.getAttribute("title")).toContain("只有显式确认后");
    fireEvent.click(button);
    expect(onOpenExternalSessions).toHaveBeenCalledTimes(1);

    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          projects: [],
          selectedProject: undefined,
          sessions: [],
          onOpenExternalSessions,
        })}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /外部会话/ }));
    expect(onOpenExternalSessions).toHaveBeenCalledTimes(2);
  });

  it("renders project management and requests removal only for idle projects", () => {
    const onRequestRemove = vi.fn();
    const view = render(
      <WorkspaceSidebar
        {...makeProps({ sessions: [active], onRequestRemove })}
      />,
    );
    expect(screen.getByText("项目管理（2）")).toBeTruthy();
    expect(
      view.container.querySelectorAll(".sidebar-current-badge"),
    ).toHaveLength(1);
    expect(
      view.container.querySelector(
        ".sidebar-project-setting-item.is-current strong",
      )?.textContent,
    ).toBe("AgentTerm");
    expect(
      screen.getAllByText(displayPath(projectA.path)).length,
    ).toBeGreaterThan(0);
    const removeButtons = screen.getAllByRole("button", {
      name: "移除项目记录",
    }) as HTMLButtonElement[];
    expect(removeButtons).toHaveLength(2);
    expect(removeButtons[0].disabled).toBe(true);
    expect(removeButtons[0].getAttribute("title")).toBe(
      "请先关闭该项目的已打开会话",
    );
    expect(removeButtons[1].disabled).toBe(false);
    expect(removeButtons[1].getAttribute("title")).toBeNull();
    fireEvent.click(removeButtons[1]);
    expect(onRequestRemove).toHaveBeenCalledWith("p-2");
  });

  it("shows the removal confirmation and disables both actions while busy", () => {
    const onCancelRemove = vi.fn();
    const onConfirmRemove = vi.fn();
    const view = render(
      <WorkspaceSidebar
        {...makeProps({
          pendingRemoval: projectB,
          onCancelRemove,
          onConfirmRemove,
        })}
      />,
    );
    expect(
      screen.getByText("移除“Other”的列表记录，项目文件保留。"),
    ).toBeTruthy();
    expect(view.container.querySelectorAll(".sidebar-removal")).toHaveLength(1);
    expect(
      screen.getAllByRole("button", { name: "移除项目记录" }),
    ).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(onCancelRemove).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "确认移除" }));
    expect(onConfirmRemove).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          pendingRemoval: projectB,
          projectBusy: true,
          onCancelRemove,
          onConfirmRemove,
        })}
      />,
    );
    const cancel = screen.getByRole("button", {
      name: "取消",
    }) as HTMLButtonElement;
    const confirm = screen.getByRole("button", {
      name: "确认移除",
    }) as HTMLButtonElement;
    expect(cancel.disabled).toBe(true);
    expect(confirm.disabled).toBe(true);
    expect(
      (
        screen.getByRole("button", {
          name: "移除项目记录",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("hands out the details element through the ref for the caller to open", () => {
    const detailsRef = createRef<HTMLDetailsElement | null>();
    const view = render(<WorkspaceSidebar {...makeProps({ detailsRef })} />);
    const details = view.container.querySelector("details.sidebar-details");
    expect(detailsRef.current).toBe(details);
    expect(detailsRef.current?.querySelector("summary")?.textContent).toBe(
      "项目管理（2）",
    );
    expect(detailsRef.current?.open).toBe(false);
    if (detailsRef.current) detailsRef.current.open = true;
    expect(detailsRef.current?.open).toBe(true);
  });

  it("reports the session summary note", () => {
    const view = render(
      <WorkspaceSidebar
        {...makeProps({ sessions: [active, ended], runningCount: 1 })}
      />,
    );
    expect(screen.getByText("2 个会话 · 1 个进程运行中")).toBeTruthy();
    view.rerender(
      <WorkspaceSidebar
        {...makeProps({
          sessions: [active, ended, unknown],
          runningCount: 1,
          unknownCount: 1,
        })}
      />,
    );
    expect(
      screen.getByText("3 个会话 · 1 个进程运行中 · 1 个状态未知"),
    ).toBeTruthy();
    view.rerender(<WorkspaceSidebar {...makeProps({ sessions: [] })} />);
    expect(screen.getByText("本机 CLI 会话工作区")).toBeTruthy();
  });
});
