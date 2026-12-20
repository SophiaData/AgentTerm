import { describe, expect, it } from "vitest";
import { formatCountdown, normalizeRuntimeStatus } from "./runtimeTypes";

describe("runtimeTypes", () => {
  it("formats countdown values as mm:ss", () => {
    expect(formatCountdown(0)).toBe("00:00");
    expect(formatCountdown(1_000)).toBe("00:01");
    expect(formatCountdown(61_000)).toBe("01:01");
    expect(formatCountdown(610_000)).toBe("10:10");
  });

  it("accepts complete runtime snapshots and rejects malformed ones", () => {
    expect(normalizeRuntimeStatus(null)).toBeNull();
    expect(normalizeRuntimeStatus({ revision: 1 })).toBeNull();
    expect(
      normalizeRuntimeStatus({
        revision: 2,
        generatedAt: 100,
        maxWorkers: 3,
        activeWorkers: 1,
        workers: [],
        rateLimits: [],
        runningRuns: 1,
        pausedRuns: 0,
        waitingApprovalRuns: 0,
        queuedRuns: 0,
      }),
    ).toMatchObject({ revision: 2, activeWorkers: 1, maxWorkers: 3 });
  });
});
