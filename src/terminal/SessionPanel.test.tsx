// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import SessionPanel from "./SessionPanel";

vi.mock("../acp/AcpSessionView", () => ({
  default: () => <div data-testid="acp-chat">对话视图内容</div>,
}));
vi.mock("../acp/AcpRawSessionView", () => ({
  default: () => <div data-testid="acp-raw">协议日志内容</div>,
}));

afterEach(cleanup);

type Props = Parameters<typeof SessionPanel>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    session: {
      id: "s-1",
      toolId: "dsh",
      toolName: "DeepSeek Harness",
      projectPath: "E:\\AgentTerm",
    },
    label: "ACP 会话",
    visible: true,
    focused: true,
    focusRequest: 0,
    running: true,
    statusUnknown: false,
    activity: "idle",
    exitReason: null,
    busy: false,
    onClose: vi.fn(),
    onExit: vi.fn(),
    onConnection: vi.fn(),
    onRename: vi.fn(async (title: string) => ({ ok: true as const, title })),
    onPromptLine: vi.fn(),
    viewMode: "chat",
    onViewMode: vi.fn(),
    ...overrides,
  };
}

describe("SessionPanel compact session bar", () => {
  it("keeps the chat view mounted while switching to the protocol log debug pane", () => {
    const onViewMode = vi.fn();
    const view = render(<SessionPanel {...makeProps({ onViewMode })} />);
    expect(screen.getByTestId("acp-chat")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "PTY 终端视图" })).toBeNull();
    expect(screen.queryByRole("button", { name: "协议日志" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "调试" }));
    fireEvent.click(screen.getByRole("button", { name: "协议日志" }));
    expect(onViewMode).toHaveBeenCalledWith("terminal");
    view.rerender(
      <SessionPanel {...makeProps({ viewMode: "terminal", onViewMode })} />,
    );
    expect(screen.getByTestId("acp-raw")).toBeTruthy();
    // The chat component is hidden, never unmounted.
    expect(screen.getByTestId("acp-chat")).toBeTruthy();
    expect(screen.getByTestId("acp-chat").closest("[hidden]")).not.toBeNull();
    view.rerender(
      <SessionPanel {...makeProps({ viewMode: "chat", onViewMode })} />,
    );
    expect(screen.getByTestId("acp-chat")).toBeTruthy();
    expect(screen.getByTestId("acp-raw")).toBeTruthy();
  });

  it("puts the path in the title tooltip and hosts split, files, diff and close actions", () => {
    const onToggleFiles = vi.fn();
    const onToggleSplit = vi.fn();
    const onToggleWorktree = vi.fn();
    const onClose = vi.fn();
    render(
      <SessionPanel
        {...makeProps({
          session: {
            id: "s-2",
            toolId: "codex",
            toolName: "Codex",
            projectPath: "E:\\AgentTerm",
          },
          label: "Codex 会话",
          running: false,
          viewMode: "terminal",
          onToggleFiles,
          onToggleSplit,
          onToggleWorktree,
          onClose,
          splitActive: false,
          canSplit: true,
        })}
      />,
    );
    expect(screen.queryByRole("button", { name: "对话视图" })).toBeNull();
    expect(screen.getByRole("button", { name: "Codex 会话" }).title).toContain(
      "E:\\AgentTerm",
    );
    expect(screen.getByRole("group", { name: "会话工具" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "文件" }));
    fireEvent.click(screen.getByRole("button", { name: "分屏查看" }));
    fireEvent.click(screen.getByRole("button", { name: "差异" }));
    fireEvent.click(screen.getByRole("button", { name: "关闭会话" }));
    expect(onToggleFiles).toHaveBeenCalledTimes(1);
    expect(onToggleSplit).toHaveBeenCalledTimes(1);
    expect(onToggleWorktree).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("disables the files and diff tools when the project cannot back them", () => {
    render(
      <SessionPanel
        {...makeProps({
          filesDisabled: true,
          worktreeDisabled: true,
          onToggleFiles: vi.fn(),
          onToggleWorktree: vi.fn(),
        })}
      />,
    );
    const files = screen.getByRole("button", {
      name: "文件",
    }) as HTMLButtonElement;
    const diff = screen.getByRole("button", {
      name: "差异",
    }) as HTMLButtonElement;
    expect(files.disabled).toBe(true);
    expect(diff.disabled).toBe(true);
  });

  it("shows when a daemon-backed session has no scheduling tool", () => {
    render(
      <SessionPanel
        {...makeProps({
          session: {
            id: "s-daemon",
            toolId: "codex",
            toolName: "Codex",
            projectPath: "E:\\AgentTerm",
            scheduleTaskAvailable: false,
            daemonFailureReason: "后台 PTY 清理未确认，快照不可信",
            reattached: true,
            replayGap: true,
            reattachNotice: "回放窗口已裁剪，前缀丢失",
          },
          viewMode: "terminal",
        })}
      />,
    );
    expect(screen.getByText("定时任务不可用")).toBeTruthy();
    expect(
      screen.getByTitle(
        "桌面重启后重附着的后台会话不会恢复定时任务凭据，请新建会话",
      ),
    ).toBeTruthy();
    expect(screen.getByText("已重附着")).toBeTruthy();
    expect(screen.getByText("尾部回放缺口")).toBeTruthy();
    expect(screen.getByText("后台状态待核实")).toBeTruthy();
  });

  it("offers a manual handoff action for ready sources and respects disabling", () => {
    const onOpenHandoff = vi.fn();
    const view = render(
      <SessionPanel
        {...makeProps({
          session: {
            id: "source",
            toolId: "codex",
            toolName: "Codex",
            projectPath: "E:\\AgentTerm",
          },
          viewMode: "terminal",
          onOpenHandoff,
        })}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "交接任务" }));
    expect(onOpenHandoff).toHaveBeenCalledOnce();

    view.rerender(
      <SessionPanel
        {...makeProps({
          session: {
            id: "source",
            toolId: "codex",
            toolName: "Codex",
            projectPath: "E:\\AgentTerm",
          },
          viewMode: "terminal",
          onOpenHandoff,
          handoffDisabled: true,
        })}
      />,
    );
    expect(
      (
        screen.getByRole("button", {
          name: "交接任务",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });
});
