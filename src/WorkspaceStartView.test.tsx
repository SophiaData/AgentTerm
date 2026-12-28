// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Project } from "./projects/types";
import type { SessionHistoryRecord } from "./terminal/types";
import type { ToolStatus } from "./tools/types";
import WorkspaceStartView from "./WorkspaceStartView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(cleanup);

const project: Project = {
  id: "project-1",
  name: "AgentTerm",
  path: "E:\\AgentTerm",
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
const missingCodex: ToolStatus = {
  id: "codex",
  name: "Codex",
  state: { kind: "missing" },
};
const dsh: ToolStatus = {
  id: "dsh",
  name: "DeepSeek Harness",
  state: { kind: "installed", path: "dsh.exe", version: "0.1" },
};

const record: SessionHistoryRecord = {
  id: "h-1",
  toolId: "codex",
  toolName: "Codex",
  projectPath: "E:\\AgentTerm",
  title: "修复登录",
  cliSessionId: "cli-1",
  startedAtMs: 1_763_650_000_000,
  endedAtMs: 1_763_650_100_000,
  exitReason: "已关闭",
  outputBytes: 1200,
};

const unconfirmed: SessionHistoryRecord = {
  id: "h-2",
  toolId: "codex",
  toolName: "Codex",
  projectPath: "E:\\AgentTerm",
  title: null,
  cliSessionId: null,
  startedAtMs: 1_763_650_000_000,
  endedAtMs: null,
  exitReason: null,
  outputBytes: null,
};

type Props = Parameters<typeof WorkspaceStartView>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    startError: null,
    toolError: null,
    selectedProject: project,
    selectedTool: installed,
    tools: [installed, missing, dsh],
    toolsLoading: false,
    launcherBusy: false,
    projectBusy: false,
    historyError: null,
    historyLoading: false,
    recentHistory: [],
    closedHistoryCount: 0,
    historyExpanded: false,
    filesOpen: false,
    onToggleFiles: vi.fn(),
    onSelectTool: vi.fn(),
    onStartSession: vi.fn(),
    onAddProject: vi.fn(),
    onToggleHistory: vi.fn(),
    onReloadHistory: vi.fn(),
    onOpenHistory: vi.fn(),
    ...overrides,
  };
}

describe("WorkspaceStartView", () => {
  it("opens project files from the launch view without starting a CLI", () => {
    const props = makeProps();
    const view = render(<WorkspaceStartView {...props} />);
    const button = screen.getByRole("button", { name: "项目文件" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    expect(props.onToggleFiles).toHaveBeenCalledOnce();
    expect(props.onStartSession).not.toHaveBeenCalled();
    view.rerender(<WorkspaceStartView {...props} filesOpen />);
    expect(button.getAttribute("aria-pressed")).toBe("true");
  });

  it("renders the project start view and selects a CLI", () => {
    const onSelectTool = vi.fn();
    const view = render(
      <WorkspaceStartView {...makeProps({ onSelectTool })} />,
    );
    expect(
      screen.getByRole("heading", {
        level: 1,
        name: "在 AgentTerm 中打开 Agent",
      }),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "打开一个独立的 CLI 会话。已有会话继续保留，随时切换回来。",
      ),
    ).toBeTruthy();
    expect(screen.getByText("Agent 工作区")).toBeTruthy();
    expect(view.container.querySelector(".workspace-start-mark")).toBeNull();
    expect(
      view.container.querySelector(".workspace-entry-boundary"),
    ).toBeNull();
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    expect(options).toHaveLength(3);
    expect(options[0].getAttribute("aria-pressed")).toBe("true");
    expect(options[1].getAttribute("aria-pressed")).toBe("false");
    expect(options[0].disabled).toBe(false);
    expect(options[1].disabled).toBe(true);
    expect(options[0].textContent).toContain("Codex");
    expect(options[0].textContent).toContain("打开原生 CLI");
    expect(options[1].textContent).toContain("Claude Code");
    expect(options[1].textContent).toContain("未安装");
    expect(options[2].textContent).toContain("打开 ACP 对话");
    fireEvent.click(options[2]);
    expect(onSelectTool).toHaveBeenCalledWith("dsh");
    expect(options[2].getAttribute("aria-pressed")).toBe("false");
  });

  it("only steers a confirmed active turn and clears it on project change", async () => {
    const active = { id: "thread-a", status: "active", turnId: "turn-a" };
    vi.mocked(invoke).mockResolvedValueOnce([
      active,
      { id: "thread-b", status: "approval", turnId: null },
    ]);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    expect(invoke).toHaveBeenCalledWith("codex_connected_threads", {
      projectPath: project.path,
    });
    expect(await screen.findByText("等待原会话审批")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: "只读核对当前结果" },
    });
    vi.mocked(invoke).mockResolvedValueOnce(undefined);
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(invoke).toHaveBeenCalledWith("codex_steer_thread", {
      projectPath: project.path,
      threadId: active.id,
      turnId: active.turnId,
      text: "只读核对当前结果",
    });
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    view.rerender(
      <WorkspaceStartView
        {...makeProps({ selectedProject: { ...project, path: "other" } })}
      />,
    );
    expect(screen.queryByText(/Codex 已接收指令/)).toBeNull();
  });

  it("disables every CLI option while the launcher is busy", () => {
    const view = render(
      <WorkspaceStartView
        {...makeProps({ launcherBusy: true, projectBusy: false })}
      />,
    );
    expect(screen.getByText("正在打开…")).toBeTruthy();
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    expect(options[0].disabled).toBe(true);
  });

  it("starts a CLI in one click from its option and disables options while busy", () => {
    const onStartSession = vi.fn();
    const onSelectTool = vi.fn();
    const view = render(
      <WorkspaceStartView {...makeProps({ onStartSession, onSelectTool })} />,
    );
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    expect(options[0].disabled).toBe(false);
    fireEvent.click(options[0]);
    expect(onSelectTool).toHaveBeenCalledWith("codex");
    expect(onStartSession).toHaveBeenCalledWith(project, installed);
    expect(
      screen.queryByRole("button", { name: "打开 Codex 会话" }),
    ).toBeNull();
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          onStartSession,
          launcherBusy: true,
          projectBusy: true,
        })}
      />,
    );
    expect(screen.getByText("正在打开…")).toBeTruthy();
    const busyOptions = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    expect(busyOptions[0].disabled).toBe(true);
  });

  it("disables the CLI options while the project is busy or tools are loading", () => {
    const view = render(
      <WorkspaceStartView {...makeProps({ projectBusy: true })} />,
    );
    expect(
      view.container.querySelector<HTMLButtonElement>(".workspace-agent-option")
        ?.disabled,
    ).toBe(true);
    view.rerender(
      <WorkspaceStartView {...makeProps({ toolsLoading: true })} />,
    );
    expect(screen.getByText("正在检测可用 CLI…")).toBeTruthy();
    expect(
      view.container.querySelector<HTMLButtonElement>(".workspace-agent-option")
        ?.disabled,
    ).toBe(true);
  });

  it("explains the missing CLI state and leaves every option disabled", () => {
    const view = render(
      <WorkspaceStartView {...makeProps({ selectedTool: undefined })} />,
    );
    expect(
      screen.getByText("尚未找到可用 CLI，可在左下角重新检测。"),
    ).toBeTruthy();
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    expect(options[0].disabled).toBe(false);
    expect(options[1].disabled).toBe(true);
    expect(
      document.querySelectorAll('.workspace-agent-option[aria-pressed="true"]')
        .length,
    ).toBe(0);
  });

  it("renders the no-project empty state and adds a project", () => {
    const onAddProject = vi.fn();
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: undefined,
          selectedTool: undefined,
          tools: [],
          onAddProject,
        })}
      />,
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "从一个项目开始" }),
    ).toBeTruthy();
    expect(
      screen.getByText("选择已有项目目录，把 Agent 的终端会话放在一起管理。"),
    ).toBeTruthy();
    expect(screen.queryByRole("group", { name: "选择 CLI" })).toBeNull();
    const add = screen.getByRole("button", {
      name: "添加项目",
    }) as HTMLButtonElement;
    expect(add.disabled).toBe(false);
    fireEvent.click(add);
    expect(onAddProject).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: undefined,
          selectedTool: undefined,
          tools: [],
          onAddProject,
          projectBusy: true,
        })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "添加项目" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("shows start and tool errors as alerts", () => {
    render(
      <WorkspaceStartView
        {...makeProps({
          startError: "spawn ENOENT",
          toolError: "无法检测 CLI",
        })}
      />,
    );
    const alerts = screen.getAllByRole("alert");
    expect(alerts).toHaveLength(2);
    expect(alerts[0].textContent).toContain("会话启动失败");
    expect(alerts[0].textContent).toContain("spawn ENOENT");
    expect(alerts[0].textContent).toContain("下一步：检查所选工具状态后重试。");
    expect(alerts[1].textContent).toContain("工具检测失败");
    expect(alerts[1].textContent).toContain("无法检测 CLI");
  });

  it("opens a recorded conversation with resume or fresh mode", () => {
    const onOpenHistory = vi.fn();
    render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record, unconfirmed],
          closedHistoryCount: 2,
          onOpenHistory,
        })}
      />,
    );
    expect(screen.getByRole("region", { name: "最近会话" })).toBeTruthy();
    expect(screen.getByText("按原项目与工具新开")).toBeTruthy();
    expect(screen.getByText("修复登录")).toBeTruthy();
    expect(
      screen.getByText(
        "历史记录只保存项目位置、时间与结束状态；再次打开会按原项目与工具新开终端。",
      ),
    ).toBeTruthy();
    const resume = screen.getAllByRole("button", {
      name: "接续对话",
    }) as HTMLButtonElement[];
    expect(resume).toHaveLength(2);
    expect(resume[0].disabled).toBe(false);
    expect(resume[1].disabled).toBe(true);
    fireEvent.click(resume[0]);
    expect(onOpenHistory).toHaveBeenCalledWith(record, installed, true);
    const reopen = screen.getAllByRole("button", {
      name: "再次打开",
    }) as HTMLButtonElement[];
    expect(reopen).toHaveLength(2);
    expect(reopen[0].disabled).toBe(false);
    expect(reopen[1].disabled).toBe(false);
    fireEvent.click(reopen[1]);
    expect(onOpenHistory).toHaveBeenCalledWith(unconfirmed, installed, false);
  });

  it("disables history actions throughout when no matching CLI is installed", () => {
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 1,
          tools: [missing],
        })}
      />,
    );
    const resume = screen.getByRole("button", {
      name: "接续对话",
    }) as HTMLButtonElement;
    const reopen = screen.getByRole("button", {
      name: "再次打开",
    }) as HTMLButtonElement;
    expect(resume.disabled).toBe(true);
    expect(reopen.disabled).toBe(true);
    expect(reopen.getAttribute("title")).toBe("未找到 Codex");
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 1,
          tools: [missingCodex],
        })}
      />,
    );
    expect(
      (
        screen.getByRole("button", { name: "再次打开" }) as HTMLButtonElement
      ).getAttribute("title"),
    ).toBe("Codex未安装");
  });

  it("disables history actions while the launcher is busy or tools are loading", () => {
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 1,
          launcherBusy: true,
        })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "接续对话" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "再次打开" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 1,
          toolsLoading: true,
        })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "再次打开" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("treats a whitespace-only cliSessionId as non-resumable", () => {
    const blankId: SessionHistoryRecord = {
      ...record,
      id: "h-3",
      cliSessionId: "   ",
    };
    render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [blankId],
          closedHistoryCount: 1,
        })}
      />,
    );
    const resume = screen.getByRole("button", {
      name: "接续对话",
    }) as HTMLButtonElement;
    expect(resume.disabled).toBe(true);
    expect(resume.getAttribute("title")).toBe(
      "该会话未记录可恢复标识，可使用右侧「再次打开」",
    );
    const reopen = screen.getByRole("button", {
      name: "再次打开",
    }) as HTMLButtonElement;
    expect(reopen.disabled).toBe(false);
  });

  it("shows the expand toggle only above 20 closed sessions", () => {
    const onToggleHistory = vi.fn();
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 25,
          onToggleHistory,
        })}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "展开全部（25）" }));
    expect(onToggleHistory).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 25,
          historyExpanded: true,
          onToggleHistory,
        })}
      />,
    );
    expect(screen.getByRole("button", { name: "收起" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "展开全部（25）" })).toBeNull();
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 20,
          onToggleHistory,
        })}
      />,
    );
    expect(screen.queryByRole("button", { name: /展开全部/ })).toBeNull();
  });

  it("shows the history load error and reloads it", () => {
    const onReloadHistory = vi.fn();
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          historyError: "无法读取历史",
          recentHistory: [],
          closedHistoryCount: 0,
          onReloadHistory,
        })}
      />,
    );
    expect(screen.getByRole("region", { name: "最近会话" })).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("无法读取历史");
    const reload = screen.getByRole("button", {
      name: "重新读取",
    }) as HTMLButtonElement;
    expect(reload.disabled).toBe(false);
    fireEvent.click(reload);
    expect(onReloadHistory).toHaveBeenCalledTimes(1);
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          historyError: "无法读取历史",
          recentHistory: [],
          closedHistoryCount: 0,
          onReloadHistory,
          historyLoading: true,
        })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "重新读取" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("hides the history section without records or error", () => {
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.queryByRole("region", { name: "最近会话" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "最近会话" })).toBeNull();
  });
});
