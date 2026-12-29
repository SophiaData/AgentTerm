// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { SessionHistoryRecord } from "./types";
import { useSessionHistory } from "./useSessionHistory";

const pending: SessionHistoryRecord = {
  id: "crashed",
  toolId: "codex",
  toolName: "Codex",
  projectPath: "E:\\AgentTerm",
  title: "长时任务",
  cliSessionId: "01234567-89ab-4cde-8123-456789abcdef",
  startedAtMs: 1000,
  endedAtMs: null,
  exitReason: null,
  outputBytes: null,
  recoveryAllowed: true,
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

type Invoke = (
  command: string,
  args: Record<string, unknown>,
) => Promise<unknown>;

function historyApi(invoke: Invoke) {
  return async <T,>(command: string, args: Record<string, unknown>) =>
    (await invoke(command, args)) as T;
}

describe("useSessionHistory", () => {
  it("keeps a pending record visible when a reload fails", async () => {
    const invoke = vi.fn<Invoke>(async () => [pending]);
    const api = historyApi(invoke);
    const { result } = renderHook(() => useSessionHistory(api));

    await waitFor(() => expect(result.current.records).toEqual([pending]));
    invoke.mockRejectedValueOnce(new Error("读取失败"));
    await act(async () => {
      await result.current.reload();
    });

    expect(result.current.records).toEqual([pending]);
    expect(result.current.error).toContain("读取失败");
    expect(result.current.loading).toBe(false);
  });

  it("ignores an older reload response that arrives after a newer one", async () => {
    const older = deferred<unknown>();
    const newer = deferred<unknown>();
    const invoke = vi
      .fn<Invoke>()
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(newer.promise);
    const api = historyApi(invoke);
    const { result } = renderHook(() => useSessionHistory(api));
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));

    let latestReload = Promise.resolve();
    act(() => {
      latestReload = result.current.reload();
    });
    expect(invoke).toHaveBeenCalledTimes(2);

    const latest = [{ ...pending, recoveryAllowed: false }];
    await act(async () => {
      newer.resolve(latest);
      await latestReload;
    });
    expect(result.current.records).toEqual(latest);

    await act(async () => {
      older.resolve([pending]);
      await Promise.resolve();
    });
    expect(result.current.records).toEqual(latest);
    expect(result.current.loading).toBe(false);
  });
});
