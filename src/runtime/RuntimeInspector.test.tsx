// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import RuntimeInspector from "./RuntimeInspector";
import type { RuntimeStatus } from "./runtimeTypes";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

const now = Date.now();

const status: RuntimeStatus = {
  revision: 7,
  generatedAt: now,
  maxWorkers: 3,
  activeWorkers: 1,
  workers: [
    { runId: "run-42", role: "coder", loopIndex: 2, leaseEpoch: 5, pid: 4321 },
  ],
  rateLimits: [
    {
      provider: "codex",
      state: "RATE_LIMITED",
      httpStatus: 429,
      reason: "429 too many requests",
      attempts: 2,
      backoffMs: 60_000,
      retryAt: now + 60_000,
      recordedAt: now,
    },
    {
      provider: "claude",
      state: "QUOTA_EXHAUSTED",
      httpStatus: null,
      reason: "",
      attempts: 1,
      backoffMs: 30_000,
      retryAt: now - 1_000,
      recordedAt: now - 31_000,
    },
  ],
  runningRuns: 1,
  pausedRuns: 2,
  waitingApprovalRuns: 0,
  queuedRuns: 4,
};

beforeEach(() => {
  mocks.invoke.mockReset();
});
afterEach(() => cleanup());

describe("RuntimeInspector", () => {
  it("renders worker slots and provider backoff details from a snapshot", () => {
    render(
      <RuntimeInspector
        status={status}
        error={null}
        refresh={() => {}}
        onClose={() => {}}
      />,
    );
    expect(screen.getByRole("region", { name: "运行态明细" })).toBeTruthy();
    expect(screen.getByText("1/3")).toBeTruthy();
    expect(screen.getByText("run-42", { exact: false })).toBeTruthy();
    expect(screen.getByText("Loop 2 · epoch 5 · pid 4321")).toBeTruthy();
    expect(screen.getByText("429 退避中")).toBeTruthy();
    expect(screen.getByText("HTTP 429")).toBeTruthy();
    expect(screen.getByText("第 2 次 · 退避 60s")).toBeTruthy();
    expect(screen.getByText("429 too many requests")).toBeTruthy();
    expect(screen.getByText("配额受限")).toBeTruthy();
    expect(screen.getByText("无 HTTP 状态")).toBeTruthy();
    expect(screen.getByText("未提供原因文本")).toBeTruthy();
    expect(screen.getByText(/已到期/)).toBeTruthy();
    expect(screen.getByText(/重试 \d{2}:\d{2}/)).toBeTruthy();
  });

  it("shows empty states without a snapshot or observations, and reports errors", () => {
    const { rerender } = render(
      <RuntimeInspector
        status={null}
        error={null}
        refresh={() => {}}
        onClose={() => {}}
      />,
    );
    expect(screen.getByText("暂无运行态快照")).toBeTruthy();
    rerender(
      <RuntimeInspector
        status={{ ...status, workers: [], rateLimits: [] }}
        error="runtime_status 暂不可用"
        refresh={() => {}}
        onClose={() => {}}
      />,
    );
    expect(screen.getByRole("alert").textContent).toContain(
      "runtime_status 暂不可用",
    );
    expect(screen.getByText("当前没有已注册的 Worker。")).toBeTruthy();
    expect(
      screen.getByText("未观察到 429、rate limit 或配额异常。"),
    ).toBeTruthy();
  });

  it("wires refresh and close buttons", async () => {
    const refresh = vi.fn();
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(
      <RuntimeInspector
        status={status}
        error={null}
        refresh={refresh}
        onClose={onClose}
      />,
    );
    await user.click(screen.getByRole("button", { name: "刷新运行态" }));
    await user.click(
      screen.getByRole("button", { name: "关闭运行态 Inspector" }),
    );
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("clears a provider rate limit and refreshes the snapshot", async () => {
    mocks.invoke.mockResolvedValue(true);
    const refresh = vi.fn(async () => undefined);
    const user = userEvent.setup();
    render(
      <RuntimeInspector
        status={status}
        error={null}
        refresh={refresh}
        onClose={() => {}}
      />,
    );
    const clearButtons = screen.getAllByRole("button", { name: "清除限流" });
    expect(clearButtons).toHaveLength(2);
    expect(clearButtons[0].className).toContain("at-subtle-button");
    expect(clearButtons[0].className).not.toContain("primary");

    await user.click(clearButtons[0]);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("runtime_clear_rate_limit", {
        provider: "codex",
      }),
    );
    await waitFor(() => expect(refresh).toHaveBeenCalledTimes(1));
  });

  it("reports a failed clear without refreshing the snapshot", async () => {
    mocks.invoke.mockRejectedValue(new Error("permission denied"));
    const refresh = vi.fn(async () => undefined);
    const user = userEvent.setup();
    render(
      <RuntimeInspector
        status={status}
        error={null}
        refresh={refresh}
        onClose={() => {}}
      />,
    );
    await user.click(screen.getAllByRole("button", { name: "清除限流" })[0]);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "permission denied",
    );
    expect(refresh).not.toHaveBeenCalled();
    expect(screen.getByText("429 退避中")).toBeTruthy();
  });
});
