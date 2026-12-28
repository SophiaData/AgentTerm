// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import ResourceUsage from "./ResourceUsage";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  mocks.invoke.mockReset();
});

describe("ResourceUsage", () => {
  it("shows separate resource groups and reports unavailable samples", async () => {
    mocks.invoke.mockResolvedValue({
      sampledAt: Date.now(),
      agentScopeComplete: false,
      groups: [
        {
          kind: "desktop",
          id: "desktop",
          label: "桌面工作台",
          processCount: 2,
          residentBytes: 50 * 1024 * 1024,
          cpuPercent: 12.5,
          partial: false,
        },
        {
          kind: "session",
          id: "session-1",
          label: "Claude Code",
          processCount: 1,
          residentBytes: 10 * 1024 * 1024,
          cpuPercent: null,
          partial: true,
        },
      ],
    });
    render(<ResourceUsage />);
    expect(await screen.findByText("CPU 12.5% · 内存 50.0 MiB")).toBeTruthy();
    expect(screen.getByText("CPU 待采样 · 内存 ≥ 10.0 MiB")).toBeTruthy();
    expect(screen.getByText(/资源统计可能不完整/)).toBeTruthy();
    expect(
      screen.getByRole("list", { name: "工作台和 daemon 资源" }),
    ).toBeTruthy();
    expect(screen.getByRole("list", { name: "Agent 资源" })).toBeTruthy();
  });

  it("avoids overlapping requests and stops polling when the panel closes", async () => {
    vi.useFakeTimers();
    let finish!: (value: unknown) => void;
    mocks.invoke.mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const view = render(<ResourceUsage />);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    act(() => {
      vi.advanceTimersByTime(9000);
    });
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    await act(async () =>
      finish({ sampledAt: Date.now(), groups: [], agentScopeComplete: true }),
    );
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    view.unmount();
    await act(async () =>
      finish({ sampledAt: Date.now(), groups: [], agentScopeComplete: true }),
    );
    act(() => {
      vi.advanceTimersByTime(9000);
    });
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
  });

  it("displays a sampling failure without inventing zero usage", async () => {
    mocks.invoke.mockRejectedValue(new Error("资源不可用"));
    render(<ResourceUsage />);
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain("资源不可用"),
    );
    expect(screen.queryByText(/CPU 0/)).toBeNull();
  });
});
