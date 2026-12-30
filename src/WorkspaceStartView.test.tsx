// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  CODEX_VERIFICATION_STORAGE_PREFIX,
  cancelVerificationCandidate,
  getProjectVerificationState,
  markVerificationSubmitted,
  removeVerificationRecord,
  startVerification,
} from "./codexVerifications";
import type { Project } from "./projects/types";
import type { SessionHistoryRecord } from "./terminal/types";
import type { ToolStatus } from "./tools/types";
import WorkspaceStartView from "./WorkspaceStartView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(cleanup);
let project: Project;
let projectSequence = 0;
beforeEach(() => {
  projectSequence += 1;
  localStorage.clear();
  project = {
    id: `project-${projectSequence}`,
    name: "AgentTerm",
    path: `E:\\AgentTerm-${projectSequence}`,
  };
});

const threadA = "11111111-1111-4111-8111-111111111111";
const turnA = "22222222-2222-4222-8222-222222222222";
const threadB = "33333333-3333-4333-8333-333333333333";
const turnB = "44444444-4444-4444-8444-444444444444";
const verificationStorageKey = (path: string) =>
  `${CODEX_VERIFICATION_STORAGE_PREFIX}:${path}`;

const installed: ToolStatus = {
  id: "codex",
  name: "Codex",
  state: { kind: "installed", path: "codex.exe", version: "1.0" },
};
const installedClaude: ToolStatus = {
  id: "claude",
  name: "Claude Code",
  state: { kind: "installed", path: "claude.exe", version: "1.0" },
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
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke).mockResolvedValueOnce([
      active,
      { id: threadB, status: "approval", turnId: null },
    ]);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    expect(invoke).toHaveBeenCalledWith("codex_connected_threads", {
      projectPath: project.path,
    });
    expect(await screen.findByText("等待原会话审批")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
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
        {...makeProps({
          selectedProject: { ...project, path: `${project.path}-other` },
        })}
      />,
    );
    expect(screen.queryByText(/Codex 已接收指令/)).toBeNull();
  });

  it("keeps a read-only turn check after steering without treating completion as delivery", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "completed",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "只读核对当前结果" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    const check = await screen.findByRole("region", {
      name: "原轮次只读核对",
    });
    expect(check.textContent).toContain(`原项目：${project.path}`);
    expect(check.textContent).toContain(`会话：${threadA}`);
    expect(check.textContent).toContain(`轮次：${turnA}`);
    expect(invoke).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(invoke).toHaveBeenLastCalledWith("codex_verify_turn", {
      projectPath: project.path,
      threadId: active.id,
      turnId: active.turnId,
    });
    expect(await screen.findByText("原轮次已完成")).toBeTruthy();
    expect(check.textContent).toContain("不代表指令已执行或任务已交付");
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);
  });

  it("retains the turn check when sending or verifying loses its connection", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockRejectedValueOnce(
        "连接中断，指令结果待核实。请先在原会话中核对，避免重复发送。",
      )
      .mockRejectedValueOnce(
        "无法连接本地 Codex 服务，无法核对原轮次。请确认 Codex CLI 已安装，原会话仍在运行且本机 app-server 使用同一账号目录，然后重试；不会自动重发指令。",
      )
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "unverified",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "核对原轮次" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/连接中断，指令结果待核实/)).toBeTruthy();
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("无法连接本地 Codex 服务");
    expect(alert.textContent).toContain("不会自动重发指令");
    expect(screen.getByRole("button", { name: "只读核对" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("结果待核实")).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_verify_turn"),
    ).toHaveLength(2);
  });

  it("does not retain a turn check after explicit send cancellation", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockRejectedValueOnce("已取消发送");
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "只读核对当前结果" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      await screen.findByText("已取消发送，未向原轮次提交指令。"),
    ).toBeTruthy();
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
    expect(screen.queryByText(/Codex 已接收指令/)).toBeNull();
  });

  it("interrupts only the confirmed active turn and keeps verification separate", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "interrupted",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    expect(
      screen.getAllByRole("button", { name: "中断当前轮次" }),
    ).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "中断当前轮次" }));
    expect(invoke).toHaveBeenCalledWith("codex_interrupt_thread", {
      projectPath: project.path,
      threadId: active.id,
      turnId: active.turnId,
    });
    expect(
      await screen.findByText(/Codex 已接受中断请求；请只读核对/),
    ).toBeTruthy();
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();
    expect(screen.queryByText("原轮次已中断")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("原轮次已中断")).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_interrupt_thread"),
    ).toHaveLength(1);
  });

  it("retains verification after an indeterminate interrupt without retrying it", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockRejectedValueOnce(
        "连接中断，中断结果待核实。请只读核对原轮次，不要重复提交。",
      )
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "running",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "中断当前轮次" }));
    expect(await screen.findByText(/连接中断，中断结果待核实/)).toBeTruthy();
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("原轮次运行中")).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_interrupt_thread"),
    ).toHaveLength(1);
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_verify_turn"),
    ).toHaveLength(1);
  });

  it("does not retain verification after explicit interrupt cancellation", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockRejectedValueOnce("已取消中断");
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "中断当前轮次" }));
    expect(
      await screen.findByText("已取消中断，未向原轮次提交中断请求。"),
    ).toBeTruthy();
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
  });

  it("drops a late interrupt result after switching projects", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    let resolveInterrupt: ((value: unknown) => void) | undefined;
    const pending = new Promise((resolve) => {
      resolveInterrupt = resolve;
    });
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockReturnValueOnce(pending as never);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "中断当前轮次" }));
    expect(invoke).toHaveBeenCalledTimes(2);

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: { ...project, path: `${project.path}-other` },
        })}
      />,
    );
    await act(async () => {
      resolveInterrupt?.(undefined);
      await pending;
    });
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
    expect(screen.queryByText(/Codex 已接受中断请求/)).toBeNull();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_interrupt_thread"),
    ).toHaveLength(1);
    view.rerender(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();
    expect(screen.getByText(`会话：${active.id}`)).toBeTruthy();
    expect(screen.queryByText(/Codex 已接受中断请求/)).toBeNull();
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it.each([
    "找不到文件夹：E:\\AgentTerm",
    "已有主任务占用执行位置，当前任务须排队",
  ])(
    "shows a definite pre-submit error without retaining a turn check: %s",
    async (detail) => {
      vi.mocked(invoke).mockClear();
      const active = { id: threadA, status: "active", turnId: turnA };
      vi.mocked(invoke)
        .mockResolvedValueOnce([active])
        .mockRejectedValueOnce(detail);
      render(<WorkspaceStartView {...makeProps()} />);
      fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
      await screen.findByText("运行中");
      fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
      fireEvent.change(screen.getByLabelText(/追加到会话/), {
        target: { value: "只读核对当前结果" },
      });
      fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
      expect(await screen.findByText(detail)).toBeTruthy();
      expect(
        screen.queryByRole("region", { name: "原轮次只读核对" }),
      ).toBeNull();
      expect(screen.queryByText(/待核实/)).toBeNull();
    },
  );

  it("reports an interrupted turn without calling it completed", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "interrupted",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "只读核对当前结果" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    await screen.findByRole("region", { name: "原轮次只读核对" });
    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("原轮次已中断")).toBeTruthy();
    expect(screen.queryByText("原轮次已完成")).toBeNull();
  });

  it("drops an in-flight turn check result after switching projects", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    let resolveCheck: ((value: unknown) => void) | undefined;
    const pending = new Promise((resolve) => {
      resolveCheck = resolve;
    });
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined)
      .mockReturnValueOnce(pending as never);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "只读核对当前结果" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    await screen.findByRole("region", { name: "原轮次只读核对" });
    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByRole("button", { name: "核对中…" })).toBeTruthy();

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: { ...project, path: `${project.path}-other` },
        })}
      />,
    );
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
    await act(async () => {
      resolveCheck?.({
        threadId: active.id,
        turnId: active.turnId,
        status: "completed",
      });
      await pending;
    });
    expect(screen.queryByText("原轮次已完成")).toBeNull();
  });

  it("persists only minimal target metadata and restores manual checks without auto calls", async () => {
    vi.mocked(invoke).mockClear();
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        threadId: active.id,
        turnId: active.turnId,
        status: "completed",
      });
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "不可落盘的正文" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    expect(screen.getByText("待核实")).toBeTruthy();

    const storageKey = verificationStorageKey(project.path);
    const raw = localStorage.getItem(storageKey);
    expect(raw).toBeTruthy();
    expect(JSON.parse(raw ?? "null")).toEqual({
      version: 1,
      records: [{ action: "steer", threadId: threadA, turnId: turnA }],
    });
    expect(raw).not.toContain("不可落盘的正文");
    expect(raw).not.toContain("Codex 已接收指令");

    view.unmount();
    vi.mocked(invoke).mockClear();
    const restored = render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("待核实")).toBeTruthy();
    expect(invoke).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(invoke).toHaveBeenCalledWith("codex_verify_turn", {
      projectPath: project.path,
      threadId: threadA,
      turnId: turnA,
    });
    expect(await screen.findByText("原轮次已完成")).toBeTruthy();

    restored.unmount();
    vi.mocked(invoke).mockClear();
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("待核实")).toBeTruthy();
    expect(screen.queryByText("原轮次已完成")).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("keeps a restored in-flight target locked after an unverified check", async () => {
    const record = { action: "steer", threadId: threadA, turnId: turnA };
    const storageKey = verificationStorageKey(project.path);
    const original = JSON.stringify({
      version: 1,
      records: [record],
      pending: [record],
    });
    localStorage.setItem(storageKey, original);
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({
      threadId: threadA,
      turnId: turnA,
      status: "unverified",
    });
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("发送结果待核实")).toBeTruthy();
    expect(invoke).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("结果待核实")).toBeTruthy();
    expect(screen.getByText("发送结果待核实")).toBeTruthy();
    expect(localStorage.getItem(storageKey)).toBe(original);

    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce([active]);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "未核实期间重复提交" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      await screen.findByText("该目标正在提交，请稍候再试。"),
    ).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(0);

    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({
      threadId: threadA,
      turnId: turnA,
      status: "completed",
    });
    fireEvent.click(screen.getByRole("button", { name: "只读核对" }));
    expect(await screen.findByText("原轮次已完成")).toBeTruthy();
    expect(screen.queryByText("发送结果待核实")).toBeNull();
    const stored = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    expect(stored).toEqual({ version: 1, records: [record] });

    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce(undefined);
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "人工核对后重试" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);
  });

  it("removes a restored in-flight target without calling the CLI", () => {
    const record = { action: "steer", threadId: threadA, turnId: turnA };
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({
        version: 1,
        records: [record],
        pending: [record],
      }),
    );
    vi.mocked(invoke).mockClear();
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("发送结果待核实")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "移除记录" }));
    expect(screen.queryByText("发送结果待核实")).toBeNull();
    expect(
      JSON.parse(
        localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
      ),
    ).toEqual({ version: 1, records: [] });
    expect(getProjectVerificationState(project.path).pending).toEqual([]);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("prioritizes a new in-flight lock inside the twenty-target persistence budget", () => {
    const makeUuid = (value: number) =>
      `00000000-0000-4000-8000-${value.toString(16).padStart(12, "0")}`;
    const records = Array.from({ length: 20 }, (_, index) => ({
      action: "steer" as const,
      threadId: makeUuid(index + 1),
      turnId: makeUuid(index + 101),
    }));
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({ version: 1, records }),
    );
    const next = {
      action: "steer" as const,
      threadId: threadA,
      turnId: turnA,
    };
    const started = startVerification(
      project.path,
      next.action,
      next.threadId,
      next.turnId,
    );
    expect(started.kind).toBe("staged");
    const inFlight = JSON.parse(
      localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
    ) as { records: typeof records; pending?: typeof records };
    expect(inFlight.records).toHaveLength(20);
    expect(inFlight.records).toContainEqual(next);
    expect(inFlight.pending).toEqual([next]);

    markVerificationSubmitted(started);
    expect(
      JSON.parse(
        localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
      ),
    ).toEqual({ version: 1, records });
  });

  it("blocks a twenty-first in-flight target before CLI and after restart", async () => {
    const makeUuid = (value: number) =>
      `00000000-0000-4000-8000-${value.toString(16).padStart(12, "0")}`;
    const pendingTargets = Array.from({ length: 20 }, (_, index) => ({
      action: "steer" as const,
      threadId: makeUuid(index + 1),
      turnId: makeUuid(index + 101),
    }));
    const raw = JSON.stringify({
      version: 1,
      records: pendingTargets,
      pending: pendingTargets,
    });
    const storageKey = verificationStorageKey(project.path);
    localStorage.setItem(storageKey, raw);
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce([active]);
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "第二十一条在途请求" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      await screen.findByText(
        "发送结果待核实的在途目标已达 20 条，请先只读核对或移除记录后再试。",
      ),
    ).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(0);
    expect(localStorage.getItem(storageKey)).toBe(raw);

    const restartedProject = {
      ...project,
      path: `${project.path}-restarted`,
    };
    localStorage.setItem(verificationStorageKey(restartedProject.path), raw);
    expect(
      startVerification(restartedProject.path, "steer", threadA, turnA).kind,
    ).toBe("capacity");
  });

  it("restores at most twenty pending-priority persisted targets from split data", () => {
    const makeUuid = (value: number) =>
      `00000000-0000-4000-8000-${value.toString(16).padStart(12, "0")}`;
    const records = Array.from({ length: 20 }, (_, index) => ({
      action: "steer" as const,
      threadId: makeUuid(index + 1),
      turnId: makeUuid(index + 101),
    }));
    const pending = Array.from({ length: 20 }, (_, index) => ({
      action: "interrupt" as const,
      threadId: makeUuid(index + 201),
      turnId: makeUuid(index + 301),
    }));
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({ version: 1, records, pending }),
    );
    const state = getProjectVerificationState(project.path);
    expect(state.records).toHaveLength(40);
    expect(state.pending).toEqual(pending);
    expect(state.persisted).toEqual(pending);

    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(
      40,
    );
    expect(screen.getAllByText("发送结果待核实")).toHaveLength(20);
    expect(screen.getAllByText("仅当前窗口核对（未持久化）")).toHaveLength(20);
  });

  it("rejects invalid pending metadata without overwriting storage", () => {
    const storageKey = verificationStorageKey(project.path);
    localStorage.setItem(
      storageKey,
      JSON.stringify({
        version: 1,
        records: [{ action: "steer", threadId: threadA, turnId: turnA }],
        pending: [{ action: "steer", threadId: "do-not-echo-pending" }],
      }),
    );
    const before = localStorage.getItem(storageKey);
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText(/损坏或无效/)).toBeTruthy();
    expect(screen.queryByText(/do-not-echo-pending/)).toBeNull();
    expect(localStorage.getItem(storageKey)).toBe(before);
  });

  it("blocks a duplicate pending submission after switching away and back", async () => {
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({
        version: 1,
        records: [{ action: "steer", threadId: threadA, turnId: turnA }],
      }),
    );
    const active = { id: threadA, status: "active", turnId: turnA };
    let resolveSteer: ((value: unknown) => void) | undefined;
    const pending = new Promise((resolve) => {
      resolveSteer = resolve;
    });
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockReturnValueOnce(pending as never)
      .mockResolvedValueOnce([active]);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("待核对：追加指令")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "第一次提交" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: { ...project, path: `${project.path}-other` },
        })}
      />,
    );
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
    view.rerender(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("待核对：追加指令")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "重复提交" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      await screen.findByText("该目标正在提交，请稍候再试。"),
    ).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);

    await act(async () => {
      resolveSteer?.(undefined);
      await pending;
    });
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);
  });

  it("keeps an existing target on cancellation and checks different targets independently", async () => {
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({
        version: 1,
        records: [{ action: "steer", threadId: threadA, turnId: turnA }],
      }),
    );
    const activeA = { id: threadA, status: "active", turnId: turnA };
    const activeB = { id: threadB, status: "active", turnId: turnB };
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke)
      .mockResolvedValueOnce([activeA])
      .mockRejectedValueOnce("已取消发送")
      .mockResolvedValueOnce([activeB])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        threadId: threadA,
        turnId: turnA,
        status: "completed",
      })
      .mockResolvedValueOnce({
        threadId: threadB,
        turnId: turnB,
        status: "running",
      });
    render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "同目标重试" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(
      await screen.findByText("已取消发送，未向原轮次提交指令。"),
    ).toBeTruthy();
    expect(screen.getByText("待核对：追加指令")).toBeTruthy();
    expect(
      JSON.parse(
        localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
      ),
    ).toEqual({
      version: 1,
      records: [{ action: "steer", threadId: threadA, turnId: turnA }],
    });

    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "第二目标" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(2);
    fireEvent.click(screen.getAllByRole("button", { name: "只读核对" })[0]);
    expect(await screen.findByText("原轮次已完成")).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: "只读核对" })[1]);
    expect(await screen.findByText("原轮次运行中")).toBeTruthy();
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_verify_turn"),
    ).toHaveLength(2);
  });

  it("deduplicates a read-only check for two actions on the same turn", async () => {
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({
        version: 1,
        records: [
          { action: "steer", threadId: threadA, turnId: turnA },
          { action: "interrupt", threadId: threadA, turnId: turnA },
        ],
      }),
    );
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({
      threadId: threadA,
      turnId: turnA,
      status: "completed",
    });
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText("待核对：追加指令")).toBeTruthy();
    expect(screen.getByText("待核对：中断当前轮次")).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: "只读核对" })[0]);
    expect(await screen.findAllByText("原轮次已完成")).toHaveLength(2);
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("keeps twenty persisted targets and allows a current-window-only check", async () => {
    const makeUuid = (value: number) =>
      `00000000-0000-4000-8000-${value.toString(16).padStart(12, "0")}`;
    const records = Array.from({ length: 20 }, (_, index) => ({
      action: index % 2 === 0 ? "steer" : "interrupt",
      threadId: makeUuid(index + 1),
      turnId: makeUuid(index + 101),
    }));
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({ version: 1, records }),
    );
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined);
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(
      20,
    );
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "第二十一条" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(
      21,
    );
    expect(screen.getByText("仅当前窗口核对（未持久化）")).toBeTruthy();
    expect(screen.getByText(/仅在当前窗口核对/)).toBeTruthy();
    const stored = JSON.parse(
      localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
    ) as { records: unknown[] };
    expect(stored.records).toEqual(records);
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([command]) => command === "codex_steer_thread"),
    ).toHaveLength(1);
  });

  it("retains earlier targets when an overflow submission is cancelled", () => {
    const makeUuid = (value: number) =>
      `00000000-0000-4000-8000-${value.toString(16).padStart(12, "0")}`;
    const target = (value: number) => ({
      action: "steer" as const,
      threadId: makeUuid(value),
      turnId: makeUuid(value + 100),
    });
    for (let index = 1; index <= 40; index += 1) {
      const record = target(index);
      const started = startVerification(
        project.path,
        record.action,
        record.threadId,
        record.turnId,
      );
      expect(started.kind).toBe("staged");
      markVerificationSubmitted(started);
    }

    const cancelledRecord = target(41);
    const cancelled = startVerification(
      project.path,
      cancelledRecord.action,
      cancelledRecord.threadId,
      cancelledRecord.turnId,
    );
    expect(cancelled.kind).toBe("staged");
    expect(getProjectVerificationState(project.path).records).toHaveLength(41);
    cancelVerificationCandidate(cancelled);
    expect(getProjectVerificationState(project.path).records).toEqual(
      Array.from({ length: 40 }, (_, index) => target(index + 1)),
    );

    const overflowRecord = target(42);
    const overflow = startVerification(
      project.path,
      overflowRecord.action,
      overflowRecord.threadId,
      overflowRecord.turnId,
    );
    markVerificationSubmitted(overflow);
    const records = getProjectVerificationState(project.path).records;
    expect(records).toHaveLength(40);
    expect(records[0]).toEqual(target(1));
    expect(records[20]).toEqual(target(22));
    expect(records[39]).toEqual(overflowRecord);
  });

  it("keeps an in-flight target locked after its record is removed", () => {
    const record = {
      action: "steer" as const,
      threadId: threadA,
      turnId: turnA,
    };
    const started = startVerification(
      project.path,
      record.action,
      record.threadId,
      record.turnId,
    );
    expect(started.kind).toBe("staged");
    if (started.kind !== "staged") return;

    removeVerificationRecord(project.path, started.record);
    expect(getProjectVerificationState(project.path).records).toEqual([]);
    expect(
      startVerification(
        project.path,
        record.action,
        record.threadId,
        record.turnId,
      ).kind,
    ).toBe("pending");

    markVerificationSubmitted(started);
    expect(
      startVerification(
        project.path,
        record.action,
        record.threadId,
        record.turnId,
      ).kind,
    ).toBe("staged");
  });

  it("removes a record by updating the list without touching the CLI turn", () => {
    localStorage.setItem(
      verificationStorageKey(project.path),
      JSON.stringify({
        version: 1,
        records: [{ action: "steer", threadId: threadA, turnId: turnA }],
      }),
    );
    const removeItemSpy = vi.spyOn(Storage.prototype, "removeItem");
    try {
      vi.mocked(invoke).mockClear();
      render(<WorkspaceStartView {...makeProps()} />);
      fireEvent.click(screen.getByRole("button", { name: "移除记录" }));
      expect(invoke).not.toHaveBeenCalled();
      expect(removeItemSpy).not.toHaveBeenCalled();
      expect(
        screen.queryByRole("region", { name: "原轮次只读核对" }),
      ).toBeNull();
      expect(
        JSON.parse(
          localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
        ),
      ).toEqual({ version: 1, records: [] });
    } finally {
      removeItemSpy.mockRestore();
    }
  });

  it("does not rebuild a removed target when its late action receipt arrives", async () => {
    const active = { id: threadA, status: "active", turnId: turnA };
    let resolveSteer: ((value: unknown) => void) | undefined;
    const pending = new Promise((resolve) => {
      resolveSteer = resolve;
    });
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockReturnValueOnce(pending as never);
    const view = render(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "待移除" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(screen.getByRole("region", { name: "原轮次只读核对" })).toBeTruthy();

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          selectedProject: { ...project, path: `${project.path}-other` },
        })}
      />,
    );
    view.rerender(<WorkspaceStartView {...makeProps()} />);
    fireEvent.click(screen.getByRole("button", { name: "移除记录" }));
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();

    await act(async () => {
      resolveSteer?.(undefined);
      await pending;
    });
    expect(screen.queryByRole("region", { name: "原轮次只读核对" })).toBeNull();
    expect(
      JSON.parse(
        localStorage.getItem(verificationStorageKey(project.path)) ?? "null",
      ),
    ).toEqual({ version: 1, records: [] });
  });

  it("keeps in-memory checks working when stored data is corrupt without overwriting it", async () => {
    const storageKey = verificationStorageKey(project.path);
    const corruptValue = "{not-json do-not-echo";
    localStorage.setItem(storageKey, corruptValue);
    const active = { id: threadA, status: "active", turnId: turnA };
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke)
      .mockResolvedValueOnce([active])
      .mockResolvedValueOnce(undefined);
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getByText(/损坏或无效/)).toBeTruthy();
    expect(screen.queryByText(/do-not-echo/)).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
    await screen.findByText("运行中");
    fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
    fireEvent.change(screen.getByLabelText(/追加到会话/), {
      target: { value: "损坏存储" },
    });
    fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
    expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "只读核对" })).toBeTruthy();
    expect(localStorage.getItem(storageKey)).toBe(corruptValue);
    expect(screen.getByText(/损坏或无效/)).toBeTruthy();
  });

  it("rejects invalid ids and duplicate stored entries without echoing them", () => {
    const storageKey = verificationStorageKey(project.path);
    localStorage.setItem(
      storageKey,
      JSON.stringify({
        version: 1,
        records: [
          { action: "steer", threadId: threadA, turnId: turnA },
          { action: "steer", threadId: threadA, turnId: turnA },
          { action: "steer", threadId: "do-not-echo-id", turnId: turnA },
        ],
      }),
    );
    const before = localStorage.getItem(storageKey);
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(1);
    expect(screen.queryByText(/do-not-echo-id/)).toBeNull();
    expect(screen.getByText(/损坏或无效/)).toBeTruthy();
    expect(localStorage.getItem(storageKey)).toBe(before);
  });

  it("rejects duplicate stored entries without rewriting them", () => {
    const storageKey = verificationStorageKey(project.path);
    localStorage.setItem(
      storageKey,
      JSON.stringify({
        version: 1,
        records: [
          { action: "steer", threadId: threadA, turnId: turnA },
          { action: "steer", threadId: threadA, turnId: turnA },
        ],
      }),
    );
    const before = localStorage.getItem(storageKey);
    render(<WorkspaceStartView {...makeProps()} />);
    expect(screen.getAllByRole("button", { name: "只读核对" })).toHaveLength(1);
    expect(screen.getByText(/损坏或无效/)).toBeTruthy();
    expect(localStorage.getItem(storageKey)).toBe(before);
  });

  it("keeps an in-memory target when localStorage is unavailable", async () => {
    const getItemSpy = vi
      .spyOn(Storage.prototype, "getItem")
      .mockImplementation(() => {
        throw new Error("blocked");
      });
    const setItemSpy = vi
      .spyOn(Storage.prototype, "setItem")
      .mockImplementation(() => {
        throw new Error("blocked");
      });
    try {
      const active = { id: threadA, status: "active", turnId: turnA };
      vi.mocked(invoke).mockClear();
      vi.mocked(invoke)
        .mockResolvedValueOnce([active])
        .mockResolvedValueOnce(undefined);
      render(<WorkspaceStartView {...makeProps()} />);
      expect(screen.getByText(/无法持久化/)).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "连接已有会话" }));
      await screen.findByText("运行中");
      fireEvent.click(screen.getByRole("button", { name: "追加指令" }));
      fireEvent.change(screen.getByLabelText(/追加到会话/), {
        target: { value: "内存核对" },
      });
      fireEvent.click(screen.getByRole("button", { name: "核对并发送" }));
      expect(await screen.findByText(/Codex 已接收指令/)).toBeTruthy();
      expect(screen.getByRole("button", { name: "只读核对" })).toBeTruthy();
      expect(screen.getByText(/无法持久化/)).toBeTruthy();
      expect(setItemSpy).not.toHaveBeenCalled();
    } finally {
      getItemSpy.mockRestore();
      setItemSpy.mockRestore();
    }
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
    expect(resume).toHaveLength(1);
    expect(resume[0].disabled).toBe(false);
    fireEvent.click(resume[0]);
    expect(onOpenHistory).toHaveBeenCalledWith(record, installed, true);
    const recover = screen.getByRole("button", {
      name: "确认接续",
    }) as HTMLButtonElement;
    expect(recover.disabled).toBe(true);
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

  it("requires the backend recovery gate before confirming an abnormal resume", () => {
    const recovery: SessionHistoryRecord = {
      ...record,
      id: "h-recovery",
      endedAtMs: null,
      exitReason: null,
      recoveryAllowed: false,
      recoveryReason: "旧进程树没有隔离证明，暂不允许接续",
    };
    const onOpenHistory = vi.fn();
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [recovery],
          closedHistoryCount: 1,
          onOpenHistory,
        })}
      />,
    );
    expect(screen.getByText(/结果待核实 ·/)).toBeTruthy();
    expect(screen.getByText(/「结果待核实」表示上次未正常结束/)).toBeTruthy();
    const blocked = screen.getByRole("button", {
      name: "确认接续",
    }) as HTMLButtonElement;
    expect(blocked.disabled).toBe(true);
    expect(blocked.getAttribute("title")).toBe(
      "旧进程树没有隔离证明，暂不允许接续",
    );
    expect(onOpenHistory).not.toHaveBeenCalled();

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [
            {
              ...recovery,
              recoveryAllowed: undefined,
              recoveryReason: null,
            },
          ],
          closedHistoryCount: 1,
          onOpenHistory,
        })}
      />,
    );
    const unconfirmed = screen.getByRole("button", {
      name: "确认接续",
    }) as HTMLButtonElement;
    expect(unconfirmed.disabled).toBe(true);
    expect(unconfirmed.getAttribute("title")).toBe(
      "尚未核实旧进程已退出，暂不允许接续",
    );
    fireEvent.click(unconfirmed);
    expect(onOpenHistory).not.toHaveBeenCalled();

    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [{ ...recovery, recoveryAllowed: true }],
          closedHistoryCount: 1,
          onOpenHistory,
        })}
      />,
    );
    const confirm = screen.getByRole("button", {
      name: "确认接续",
    }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(false);
    fireEvent.click(confirm);
    expect(onOpenHistory).toHaveBeenCalledWith(
      { ...recovery, recoveryAllowed: true },
      installed,
      true,
    );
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

  it("passes a per-session model only to fresh Claude Code and Codex sessions", () => {
    const onStartSession = vi.fn();
    const onSelectTool = vi.fn();
    const view = render(
      <WorkspaceStartView
        {...makeProps({
          onStartSession,
          onSelectTool,
          tools: [installed, installedClaude, dsh],
        })}
      />,
    );
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    const modelInput = screen.getByLabelText(
      /本次会话模型/,
    ) as HTMLInputElement;
    expect(modelInput.value).toBe("");
    expect(
      screen.getByText(/留空使用 CLI 默认；可输入模型 ID 或别名/),
    ).toBeTruthy();

    fireEvent.change(modelInput, {
      target: { value: " openrouter/anthropic/claude-sonnet-4 " },
    });
    expect(
      screen.getByText(/将使用模型「openrouter\/anthropic\/claude-sonnet-4」/),
    ).toBeTruthy();
    expect(screen.getByText(/不写入全局配置/)).toBeTruthy();

    fireEvent.click(options[0]);
    expect(onStartSession).toHaveBeenLastCalledWith(
      project,
      installed,
      "openrouter/anthropic/claude-sonnet-4",
    );
    fireEvent.click(options[1]);
    expect(onStartSession).toHaveBeenLastCalledWith(
      project,
      installedClaude,
      "openrouter/anthropic/claude-sonnet-4",
    );
    fireEvent.click(options[2]);
    expect(onStartSession).toHaveBeenLastCalledWith(project, dsh);
    expect(onStartSession.mock.calls.at(-1)).toHaveLength(2);

    fireEvent.click(screen.getByRole("button", { name: "使用 CLI 默认" }));
    expect(modelInput.value).toBe("");
    fireEvent.change(modelInput, { target: { value: "   " } });
    fireEvent.click(options[0]);
    expect(onStartSession).toHaveBeenLastCalledWith(project, installed);
    expect(onStartSession.mock.calls.at(-1)).toHaveLength(2);
  });

  it("blocks invalid model input with feedback and clears it on project change", () => {
    const onStartSession = vi.fn();
    const view = render(
      <WorkspaceStartView {...makeProps({ onStartSession })} />,
    );
    const options = view.container.querySelectorAll<HTMLButtonElement>(
      ".workspace-agent-option",
    );
    const modelInput = screen.getByLabelText(
      /本次会话模型/,
    ) as HTMLInputElement;

    fireEvent.change(modelInput, { target: { value: "bad&whoami" } });
    expect(screen.getByRole("alert").textContent).toBe(
      "模型 ID 不能包含命令行特殊字符",
    );
    expect(modelInput.getAttribute("aria-invalid")).toBe("true");
    fireEvent.click(options[0]);
    expect(onStartSession).not.toHaveBeenCalled();
    fireEvent.click(options[2]);
    expect(onStartSession).toHaveBeenLastCalledWith(project, dsh);
    expect(onStartSession.mock.calls.at(-1)).toHaveLength(2);

    for (const invalid of ["-flag", "two words", "a".repeat(129)]) {
      onStartSession.mockClear();
      fireEvent.change(modelInput, { target: { value: invalid } });
      expect(screen.getByRole("alert")).toBeTruthy();
      fireEvent.click(options[0]);
      expect(onStartSession).not.toHaveBeenCalled();
    }

    fireEvent.change(modelInput, { target: { value: "sonnet" } });
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(options[0]);
    expect(onStartSession).toHaveBeenLastCalledWith(
      project,
      installed,
      "sonnet",
    );

    const otherProject = {
      ...project,
      id: `${project.id}-other`,
      path: `${project.path}-other`,
    };
    view.rerender(
      <WorkspaceStartView
        {...makeProps({
          onStartSession,
          selectedProject: otherProject,
        })}
      />,
    );
    expect(
      (screen.getByLabelText(/本次会话模型/) as HTMLInputElement).value,
    ).toBe("");
    onStartSession.mockClear();
    fireEvent.click(
      view.container.querySelectorAll<HTMLButtonElement>(
        ".workspace-agent-option",
      )[0],
    );
    expect(onStartSession).toHaveBeenLastCalledWith(otherProject, installed);
    expect(onStartSession.mock.calls.at(-1)).toHaveLength(2);
  });

  it("does not forward the session model to history reopen actions", () => {
    const onOpenHistory = vi.fn();
    render(
      <WorkspaceStartView
        {...makeProps({
          recentHistory: [record],
          closedHistoryCount: 1,
          onOpenHistory,
        })}
      />,
    );
    fireEvent.change(screen.getByLabelText(/本次会话模型/), {
      target: { value: "sonnet" },
    });
    fireEvent.click(screen.getByRole("button", { name: "接续对话" }));
    expect(onOpenHistory).toHaveBeenCalledWith(record, installed, true);
    fireEvent.click(screen.getByRole("button", { name: "再次打开" }));
    expect(onOpenHistory).toHaveBeenCalledWith(record, installed, false);
  });
});
