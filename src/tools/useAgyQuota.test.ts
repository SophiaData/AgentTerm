// @vitest-environment jsdom

import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  formatAgyQuotaSummary,
  formatAgyQuotaTooltip,
  lowestQuotaPercent,
  type AgyQuotaSnapshot,
} from "./types";
import { useAgyQuota } from "./useAgyQuota";

const sampleQuota: AgyQuotaSnapshot = {
  fetchedAtMs: 1_764_580_000_000,
  groups: [
    {
      name: "Gemini Models",
      description: "Models within this group: Gemini 4 Hydrogen",
      fiveHour: {
        window: "5h",
        name: "Five Hour Limit Remaining",
        remainingPercent: 49,
        resetTime: "2026-12-01T13:25:34Z",
      },
      weekly: {
        window: "weekly",
        name: "Weekly Limit Remaining",
        remainingPercent: 87,
        resetTime: "2026-12-08T08:25:34Z",
      },
    },
  ],
};

describe("Agy quota helpers and hook", () => {
  it("formats 5h and weekly quota summary, tooltip, and lowest percent", () => {
    expect(formatAgyQuotaSummary(sampleQuota)).toBe(
      "Agy 限额 · 5h 49% · 周 87%",
    );
    expect(lowestQuotaPercent(sampleQuota)).toBe(49);
    const tip = formatAgyQuotaTooltip(sampleQuota);
    expect(tip).toContain(
      "Gemini Models（Models within this group: Gemini 4 Hydrogen）",
    );
    expect(tip).toContain("5 小时剩余：49%");
    expect(tip).toContain("周限额剩余：87%");
    expect(tip).toContain("点击刷新限额");
  });

  it("fetches on initial tracking, refreshes when a new agy session opens, and deduplicates concurrent refreshes", async () => {
    let resolvePending: ((value: AgyQuotaSnapshot) => void) | null = null;
    const invoke = vi
      .fn()
      .mockImplementationOnce(
        () =>
          new Promise<AgyQuotaSnapshot>((resolve) => {
            resolvePending = resolve;
          }),
      )
      .mockResolvedValue(sampleQuota);

    const { result, rerender } = renderHook(
      ({ track, count }: { track: boolean; count: number }) =>
        useAgyQuota(track, count, invoke),
      { initialProps: { track: false, count: 0 } },
    );

    expect(invoke).not.toHaveBeenCalled();

    rerender({ track: true, count: 1 });
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    expect(result.current.loading).toBe(true);

    // Concurrent manual refresh while in-flight is ignored.
    await act(async () => {
      await result.current.refresh();
    });
    expect(invoke).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolvePending?.(sampleQuota);
    });
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.quota).toEqual(sampleQuota);

    // Opening another agy session triggers a refresh.
    rerender({ track: true, count: 2 });
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  });
});
