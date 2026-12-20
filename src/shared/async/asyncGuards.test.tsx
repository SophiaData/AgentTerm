// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createLatestRequestGuard,
  type LatestRequestGuard,
} from "./latestRequest";
import { useLatestRequestGuard } from "./useLatestRequestGuard";
import { useDebouncedEventRefresh } from "./useDebouncedEventRefresh";

const mocks = vi.hoisted(() => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("createLatestRequestGuard", () => {
  it("accepts only the newest request while the owner is active", () => {
    const guard = createLatestRequestGuard();
    expect(guard.active).toBe(false);
    expect(guard.isCurrent(guard.begin())).toBe(false);
    guard.activate();
    const first = guard.begin();
    expect(guard.isCurrent(first)).toBe(true);
    const second = guard.begin();
    expect(guard.isCurrent(first)).toBe(false);
    expect(guard.isCurrent(second)).toBe(true);
    guard.invalidate();
    expect(guard.isCurrent(second)).toBe(false);
    expect(guard.isCurrent(guard.begin())).toBe(true);
    guard.dispose();
    expect(guard.active).toBe(false);
  });

  it("rejects every result after dispose until activated again", () => {
    const guard = createLatestRequestGuard();
    guard.activate();
    const seq = guard.begin();
    guard.dispose();
    expect(guard.isCurrent(seq)).toBe(false);
    expect(guard.isCurrent(guard.begin())).toBe(false);
    guard.activate();
    const next = guard.begin();
    expect(guard.isCurrent(next)).toBe(true);
  });
});

describe("useLatestRequestGuard", () => {
  it("activates on mount and disposes on unmount", () => {
    const captured: { guard: LatestRequestGuard | null } = { guard: null };
    function Probe() {
      const guard = useLatestRequestGuard();
      captured.guard = guard;
      return <span>{guard.active ? "active" : "disposed"}</span>;
    }
    const { unmount } = render(<Probe />);
    expect(screen.getByText("active")).toBeTruthy();
    const guard = captured.guard as LatestRequestGuard;
    expect(guard.active).toBe(true);
    const request = guard.begin();
    expect(guard.isCurrent(request)).toBe(true);
    unmount();
    expect(guard.active).toBe(false);
    expect(guard.isCurrent(request)).toBe(false);
  });
});

describe("useDebouncedEventRefresh", () => {
  beforeEach(() => {
    mocks.listen.mockReset();
    vi.useFakeTimers();
  });

  it("coalesces event bursts into one trailing refresh", async () => {
    const handlers = new Map<string, () => void>();
    const stop = vi.fn();
    mocks.listen.mockImplementation(
      async (name: string, handler: () => void) => {
        handlers.set(name, handler);
        return stop;
      },
    );
    const onRefresh = vi.fn();
    function Probe() {
      useDebouncedEventRefresh(
        ["board:changed", "workflow:changed"],
        onRefresh,
        { delayMs: 60 },
      );
      return null;
    }
    const { unmount } = render(<Probe />);
    await act(async () => {
      await Promise.resolve();
    });
    expect([...handlers.keys()].sort()).toEqual([
      "board:changed",
      "workflow:changed",
    ]);

    act(() => {
      handlers.get("board:changed")?.();
      handlers.get("workflow:changed")?.();
      handlers.get("board:changed")?.();
    });
    act(() => {
      vi.advanceTimersByTime(59);
    });
    expect(onRefresh).not.toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(onRefresh).toHaveBeenCalledTimes(1);

    unmount();
    expect(stop).toHaveBeenCalledTimes(2);
    act(() => {
      vi.advanceTimersByTime(120);
    });
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("cancels a pending timer and unlistens when subscribe resolves after unmount", async () => {
    let resolveListen!: (stop: () => void) => void;
    const stop = vi.fn();
    mocks.listen.mockImplementation(
      () =>
        new Promise<() => void>((resolve) => {
          resolveListen = resolve;
        }),
    );
    const onRefresh = vi.fn();
    function Probe() {
      useDebouncedEventRefresh(["workflow:changed"], onRefresh, {
        delayMs: 60,
      });
      return null;
    }
    const { unmount } = render(<Probe />);
    unmount();
    await act(async () => {
      resolveListen(stop);
      await Promise.resolve();
    });
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it("reports a subscription failure through onError", async () => {
    mocks.listen.mockRejectedValue(new Error("listen failed"));
    const onError = vi.fn();
    function Probe() {
      useDebouncedEventRefresh(["board:changed"], vi.fn(), {
        delayMs: 60,
        onError,
      });
      return null;
    }
    render(<Probe />);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(onError).toHaveBeenCalledTimes(1);
    expect(String(onError.mock.calls[0][0])).toContain("listen failed");
  });
});
