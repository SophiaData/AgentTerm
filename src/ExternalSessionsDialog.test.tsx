// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ExternalSessionsDialog, {
  type ExternalSessionDiscovery,
} from "./ExternalSessionsDialog";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

afterEach(cleanup);
beforeEach(() => {
  mocks.invoke.mockReset();
});

function snapshot(
  overrides: Partial<ExternalSessionDiscovery> = {},
): ExternalSessionDiscovery {
  return {
    capturedAtMs: Date.UTC(2026, 11, 31, 4, 0, 0),
    platform: "windows",
    available: true,
    unavailableReason: null,
    sessions: [
      {
        pid: 4312,
        toolId: "claude",
        executable: "claude.exe",
        cwd: "E:\\work\\external",
        cwdUnavailableReason: null,
        parentPid: 4100,
        parentStartedAtMs: 1_700_000_000_000,
        parentRelationshipVerified: true,
        parentUnavailableReason: null,
        terminalWindow: null,
        terminalSession: null,
        terminalUnavailableReason: "terminalNotReliablyDiscoverable",
        startedAtMs: 1_700_000_001_000,
        startedAtUnavailableReason: null,
        sessionIdentifier: {
          kind: "sessionId",
          value: "11111111-1111-4111-8111-111111111111",
          source: "commandLineExplicit",
        },
        sessionIdentifierUnavailableReason: null,
        source: "externalAlive",
      },
    ],
    excludedManaged: [
      {
        runtime: "daemon",
        sessionId: "managed-session",
        toolId: "codex",
        pid: 2200,
        startedAtMs: 1_699_999_999_000,
        identityVerified: true,
        coveredDescendants: 1,
        source: "agentTermManaged",
      },
    ],
    ...overrides,
  };
}

describe("ExternalSessionsDialog", () => {
  it("lists only read-only actions and refreshes without retaining exited PIDs", async () => {
    const base = snapshot();
    mocks.invoke
      .mockResolvedValueOnce(base)
      .mockResolvedValueOnce(
        snapshot({
          sessions: [
            {
              ...base.sessions[0],
              pid: 5000,
              executable: "codex.exe",
              toolId: "codex",
            },
          ],
        }),
      );
    const onClose = vi.fn();
    render(<ExternalSessionsDialog onClose={onClose} />);

    expect(await screen.findByText("PID 4312")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("list_external_sessions", {});
    expect(screen.getByText("外部存活 1")).toBeTruthy();
    expect(
      screen.getByText("AgentTerm 受管进程根已排除（1）"),
    ).toBeTruthy();
    expect(screen.getByText("daemon")).toBeTruthy();
    expect(screen.getByText("覆盖后代 1")).toBeTruthy();
    expect(
      screen.getByText("会话 ID 11111111-1111-4111-8111-111111111111"),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "不可发现（操作系统未提供可靠的终端窗口或会话映射）",
      ),
    ).toBeTruthy();

    const actionLabels = screen
      .getAllByRole("button")
      .map((button) => button.textContent?.trim() ?? "");
    expect(actionLabels).toEqual(["刷新", "关闭"]);
    expect(
      actionLabels.some((label) => /接管|输入|resume|停止|继续/i.test(label)),
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    expect(await screen.findByText("PID 5000")).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("PID 4312")).toBeNull());
    expect(mocks.invoke).toHaveBeenCalledTimes(2);

    fireEvent.click(
      screen.getByRole("button", { name: "关闭外部会话列表" }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("shows a fixed fail-closed reason when the whole snapshot is unavailable", async () => {
    mocks.invoke.mockResolvedValueOnce(
      snapshot({
        platform: "macOs",
        available: false,
        unavailableReason: "platformUnsupported",
        sessions: [],
        excludedManaged: [],
      }),
    );
    render(<ExternalSessionsDialog onClose={vi.fn()} />);
    expect(await screen.findByText("当前无法发现外部会话")).toBeTruthy();
    expect(screen.getByText("当前平台不支持只读发现")).toBeTruthy();
    expect(
      screen.queryByText("当前未发现外部存活的 Claude Code / Codex 会话。"),
    ).toBeNull();
  });
});
