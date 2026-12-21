// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ToolStatus } from "./tools/types";
import type {
  RecoverableSession,
  UpdateRecoverySnapshot,
} from "./updates/types";
import UpdateRecoveryBanner from "./UpdateRecoveryBanner";

afterEach(cleanup);

const installed: ToolStatus = {
  id: "claude",
  name: "Claude Code",
  state: { kind: "installed", path: "claude.exe", version: "2.1.0" },
};
const missing: ToolStatus = {
  id: "claude",
  name: "Claude Code",
  state: { kind: "missing" },
};

const recoverable: RecoverableSession = {
  id: "s-1",
  toolId: "claude",
  toolName: "Claude Code",
  projectPath: "E:\\AgentTerm",
  title: "修登录",
  cliSessionId: "cli-1",
};

const recovery: UpdateRecoverySnapshot = {
  createdAtMs: 1,
  targetVersion: "0.2.0",
  sessions: [recoverable],
  hadActiveDispatch: false,
  interruptedScheduledTaskId: null,
};

type Props = Parameters<typeof UpdateRecoveryBanner>[0];

function makeProps(overrides: Partial<Props> = {}): Props {
  return {
    error: null,
    recovery: null,
    restoringUpdates: false,
    launcherBusy: false,
    toolsLoading: false,
    tools: [installed],
    onRetry: vi.fn(),
    onDismiss: vi.fn(),
    onRestoreAll: vi.fn(),
    onRestoreOne: vi.fn(),
    onOpenBoard: vi.fn(),
    onOpenAuto: vi.fn(),
    ...overrides,
  };
}

describe("UpdateRecoveryBanner", () => {
  it("shows only the load error and retries", () => {
    const onRetry = vi.fn();
    render(
      <UpdateRecoveryBanner
        {...makeProps({ error: "无法读取更新恢复记录：boom", onRetry })}
      />,
    );
    const banner = screen.getByRole("region", { name: "更新后恢复" });
    expect(banner.className).toBe("workspace-recovery-banner");
    expect(screen.getByRole("alert").textContent).toContain(
      "无法读取更新恢复记录：boom",
    );
    expect(screen.queryByText("暂不恢复")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("shows the target version heading and restores every recoverable session", () => {
    const onRestoreAll = vi.fn();
    render(<UpdateRecoveryBanner {...makeProps({ recovery, onRestoreAll })} />);
    expect(
      screen.getByText("应用已更新至 0.2.0，发现更新前未结束的工作"),
    ).toBeTruthy();
    expect(
      screen.getByText("可接续已确认的原对话；其余会话可按原项目新开终端"),
    ).toBeTruthy();
    expect(screen.getByText("修登录")).toBeTruthy();
    expect(screen.getByText("Claude Code · E:\\AgentTerm")).toBeTruthy();
    const restoreAll = screen.getByRole("button", {
      name: "恢复可接续会话",
    }) as HTMLButtonElement;
    expect(restoreAll.disabled).toBe(false);
    fireEvent.click(restoreAll);
    expect(onRestoreAll).toHaveBeenCalledTimes(1);
  });

  it("falls back to the generic heading without a target version", () => {
    render(
      <UpdateRecoveryBanner
        {...makeProps({ recovery: { ...recovery, targetVersion: null } })}
      />,
    );
    expect(screen.getByText("发现上次退出前未结束的工作")).toBeTruthy();
  });

  it("disables restore-all when no conversation can be resumed", () => {
    render(
      <UpdateRecoveryBanner
        {...makeProps({
          recovery: {
            ...recovery,
            sessions: [{ ...recoverable, cliSessionId: null }],
          },
        })}
      />,
    );
    const restoreAll = screen.getByRole("button", {
      name: "恢复可接续会话",
    }) as HTMLButtonElement;
    expect(restoreAll.disabled).toBe(true);
  });

  it("disables restore-all when the matching tool is not installed", () => {
    render(
      <UpdateRecoveryBanner {...makeProps({ recovery, tools: [missing] })} />,
    );
    const restoreAll = screen.getByRole("button", {
      name: "恢复可接续会话",
    }) as HTMLButtonElement;
    expect(restoreAll.disabled).toBe(true);
  });

  it("restores one session with resume and fresh modes", () => {
    const onRestoreOne = vi.fn();
    render(<UpdateRecoveryBanner {...makeProps({ recovery, onRestoreOne })} />);
    fireEvent.click(screen.getByRole("button", { name: "恢复并继续" }));
    expect(onRestoreOne).toHaveBeenCalledWith(recoverable, true);
    fireEvent.click(screen.getByRole("button", { name: "新开终端" }));
    expect(onRestoreOne).toHaveBeenCalledWith(recoverable, false);
  });

  it("marks unconfirmed conversations and disables only their resume action", () => {
    const unconfirmed: RecoverableSession = {
      ...recoverable,
      id: "s-2",
      title: null,
      cliSessionId: null,
    };
    render(
      <UpdateRecoveryBanner
        {...makeProps({ recovery: { ...recovery, sessions: [unconfirmed] } })}
      />,
    );
    expect(
      screen.getByText("无法确认原对话，请选择「新开终端」。"),
    ).toBeTruthy();
    expect(
      screen.getAllByText("Claude Code · E:\\AgentTerm").length,
    ).toBeGreaterThan(0);
    const resume = screen.getByRole("button", {
      name: "恢复并继续",
    }) as HTMLButtonElement;
    const fresh = screen.getByRole("button", {
      name: "新开终端",
    }) as HTMLButtonElement;
    expect(resume.disabled).toBe(true);
    expect(fresh.disabled).toBe(false);
  });

  it("disables both per-session actions when the tool is missing", () => {
    render(
      <UpdateRecoveryBanner {...makeProps({ recovery, tools: [missing] })} />,
    );
    expect(
      (screen.getByRole("button", { name: "恢复并继续" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "新开终端" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("locks every action while restoring or while the launcher is busy", () => {
    const view = render(
      <UpdateRecoveryBanner
        {...makeProps({ recovery, restoringUpdates: true })}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "正在恢复…" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "暂不恢复" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "恢复并继续" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "新开终端" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    view.rerender(
      <UpdateRecoveryBanner {...makeProps({ recovery, launcherBusy: true })} />,
    );
    expect(
      (
        screen.getByRole("button", {
          name: "恢复可接续会话",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    view.rerender(
      <UpdateRecoveryBanner {...makeProps({ recovery, toolsLoading: true })} />,
    );
    expect(
      (screen.getByRole("button", { name: "恢复并继续" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it("offers the task board and Auto notes for an interrupted dispatch", () => {
    const onOpenBoard = vi.fn();
    const onOpenAuto = vi.fn();
    render(
      <UpdateRecoveryBanner
        {...makeProps({
          recovery: {
            ...recovery,
            hadActiveDispatch: true,
            interruptedScheduledTaskId: "daily-sync",
          },
          onOpenBoard,
          onOpenAuto,
        })}
      />,
    );
    const banner = screen.getByRole("region", { name: "更新后恢复" });
    expect(banner.textContent).toContain("更新前任务工作台有受控任务正在执行");
    expect(banner.textContent).toContain("daily-sync");
    expect(banner.textContent).toContain(
      "被中断，可在「定时任务」中查看或立即重新运行",
    );
    fireEvent.click(screen.getByRole("button", { name: "打开任务上下文" }));
    expect(onOpenBoard).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "查看 Auto 说明" }));
    expect(onOpenAuto).toHaveBeenCalledTimes(1);
  });

  it("dismisses recovery and still shows the error alongside it", () => {
    const onDismiss = vi.fn();
    render(
      <UpdateRecoveryBanner
        {...makeProps({ error: "加载记录失败", recovery, onDismiss })}
      />,
    );
    expect(screen.getByRole("alert").textContent).toContain("加载记录失败");
    expect(
      screen.getByText("应用已更新至 0.2.0，发现更新前未结束的工作"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "暂不恢复" }));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("omits the restore-all action and list for an empty snapshot", () => {
    render(
      <UpdateRecoveryBanner
        {...makeProps({ recovery: { ...recovery, sessions: [] } })}
      />,
    );
    expect(screen.queryByRole("button", { name: "恢复可接续会话" })).toBeNull();
    expect(document.querySelector(".workspace-recovery-list")).toBeNull();
    expect(screen.getByRole("button", { name: "暂不恢复" })).toBeTruthy();
  });
});
