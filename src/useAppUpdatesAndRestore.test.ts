// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "./projects/types";
import type { ActiveSession } from "./terminal/useLauncher";
import type { ToolStatus } from "./tools/types";
import type {
  RecoverableSession,
  UpdateActivity,
  UpdateRecoverySnapshot,
  UpdateStatus,
} from "./updates/types";
import {
  useAppUpdatesAndRestore,
  type AppUpdatesAndRestoreDeps,
} from "./useAppUpdatesAndRestore";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const project: Project = { id: "project-1", name: "Demo", path: "E:\\Demo" };
const installedTool: ToolStatus = {
  id: "codex",
  name: "Codex",
  state: { kind: "installed", path: "codex.exe", version: "1.0" },
};

function makeSession(id: string): ActiveSession {
  return {
    info: { id, toolId: "codex", toolName: "Codex", projectPath: project.path },
    label: `Codex · ${id}`,
    titleSource: "default",
    running: true,
    statusUnknown: false,
    exitReason: null,
    closeError: null,
  };
}

function activity(overrides: Partial<UpdateActivity> = {}): UpdateActivity {
  return {
    liveSessions: [],
    dispatchActive: false,
    scheduledTaskId: null,
    hasActiveWork: false,
    ...overrides,
  };
}

function availableStatus(overrides: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    currentVersion: "0.1.0",
    latestVersion: "0.2.0",
    updateAvailable: true,
    downloadUrl: "https://example.test/app.exe",
    notes: null,
    channel: "stable",
    message: "发现新版本",
    ...overrides,
  };
}

function snapshot(sessions: RecoverableSession[]): UpdateRecoverySnapshot {
  return { createdAtMs: 1, sessions, hadActiveDispatch: false };
}

const restorable: RecoverableSession = {
  id: "recover-1",
  toolId: "codex",
  toolName: "Codex",
  projectPath: project.path,
  title: "可恢复会话",
  cliSessionId: "cli-session-1",
};

function makeDeps(
  overrides: Partial<AppUpdatesAndRestoreDeps> = {},
): AppUpdatesAndRestoreDeps {
  return {
    sessions: [],
    launcherBusy: false,
    startSession: vi.fn(async (): Promise<string | null> => "session-new"),
    tools: [installedTool],
    toolsLoading: false,
    projects: [project],
    recovery: null,
    recoveryLoading: false,
    consumeRecoverySession: vi.fn(async () => undefined),
    setProjectId: vi.fn(),
    ...overrides,
  };
}

beforeEach(() => {
  invoke.mockReset();
});

describe("useAppUpdatesAndRestore updates", () => {
  it("sets a status notice when no update is available", async () => {
    invoke.mockResolvedValueOnce(
      availableStatus({
        updateAvailable: false,
        downloadUrl: null,
        message: "当前已是最新版本",
      }),
    );
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleCheckUpdate();
    });
    expect(invoke).toHaveBeenCalledWith("check_for_update");
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "当前已是最新版本",
    });
    expect(result.current.checkingUpdate).toBe(false);
  });

  it("merges frontend running sessions into the available update activity", async () => {
    const local = makeSession("local-1");
    const available = availableStatus();
    invoke.mockImplementation(async (command: string) => {
      if (command === "check_for_update") return available;
      if (command === "get_update_activity") return activity();
      throw new Error(`unexpected command: ${command}`);
    });
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(makeDeps({ sessions: [local] })),
    );
    await act(async () => {
      await result.current.handleCheckUpdate();
    });
    expect(result.current.updateNotice).toEqual({
      kind: "available",
      status: available,
      activity: {
        liveSessions: [local.info],
        dispatchActive: false,
        scheduledTaskId: null,
        hasActiveWork: true,
      },
      blockedAfterDownload: false,
    });
  });

  it("surfaces a check error and clears checkingUpdate", async () => {
    invoke.mockRejectedValueOnce(new Error("offline"));
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleCheckUpdate();
    });
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "offline",
      isError: true,
    });
    expect(result.current.checkingUpdate).toBe(false);
  });

  it("downloads a package and records the prepared update", async () => {
    const prepared = {
      downloadUrl: "https://example.test/app.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    invoke.mockResolvedValueOnce(prepared);
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    const available = availableStatus();
    await act(async () => {
      await result.current.handleDownloadUpdateOnly(available);
    });
    expect(invoke).toHaveBeenCalledWith("download_update", {
      downloadUrl: available.downloadUrl,
      latestVersion: available.latestVersion,
    });
    expect(result.current.preparedUpdate).toEqual(prepared);
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "0.2.0 更新包已下载就绪，当前会话不受影响",
    });
  });

  it("keeps a blocked install as an available update with merged activity", async () => {
    const blocked = {
      status: "blocked" as const,
      activity: activity({ dispatchActive: true, hasActiveWork: true }),
      installerReady: true,
    };
    invoke.mockResolvedValueOnce(blocked);
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    const available = availableStatus();
    await act(async () => {
      await result.current.handleInstallUpdate(available, true);
    });
    expect(invoke).toHaveBeenCalledWith("install_update", {
      downloadUrl: available.downloadUrl,
      latestVersion: available.latestVersion,
      allowStopActive: true,
    });
    expect(result.current.preparedUpdate).toEqual({
      downloadUrl: available.downloadUrl,
      latestVersion: available.latestVersion,
      ready: true,
    });
    expect(result.current.updateNotice).toEqual({
      kind: "available",
      status: available,
      activity: blocked.activity,
      blockedAfterDownload: true,
    });
  });

  it("reports the installing outcome text", async () => {
    invoke.mockResolvedValueOnce({ status: "installing", version: "0.2.0" });
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleInstallUpdate(availableStatus());
    });
    expect(invoke).toHaveBeenCalledWith("install_update", {
      downloadUrl: "https://example.test/app.exe",
      latestVersion: "0.2.0",
      allowStopActive: false,
    });
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "更新已下载，正在退出并安装 0.2.0",
    });
  });

  it("holds a prepared install when the backend reports active work", async () => {
    const prepared = {
      downloadUrl: "https://example.test/app.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    invoke.mockResolvedValueOnce(prepared);
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleDownloadUpdateOnly(availableStatus());
    });
    invoke.mockReset();
    invoke.mockImplementation(async (command: string) => {
      if (command === "get_update_activity") {
        return activity({ dispatchActive: true, hasActiveWork: true });
      }
      throw new Error(`unexpected command: ${command}`);
    });
    await act(async () => {
      await result.current.triggerPreparedInstall();
    });
    expect(invoke).toHaveBeenCalledWith("get_update_activity");
    expect(invoke).not.toHaveBeenCalledWith(
      "install_update",
      expect.anything(),
    );
    expect(result.current.updateNotice).toMatchObject({
      kind: "available",
      blockedAfterDownload: true,
      status: {
        currentVersion: "",
        latestVersion: "0.2.0",
        updateAvailable: true,
        downloadUrl: "https://example.test/app.exe",
        channel: "stable",
      },
    });
    expect(result.current.checkingUpdate).toBe(false);
  });

  it("runs the prepared install with allowStopActive false when no work is active", async () => {
    const prepared = {
      downloadUrl: "https://example.test/app.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    invoke.mockResolvedValueOnce(prepared);
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleDownloadUpdateOnly(availableStatus());
    });
    invoke.mockReset();
    invoke.mockImplementation(async (command: string) => {
      if (command === "get_update_activity") return activity();
      if (command === "install_update") {
        return { status: "installing", version: "0.2.0" };
      }
      throw new Error(`unexpected command: ${command}`);
    });
    await act(async () => {
      await result.current.triggerPreparedInstall();
    });
    expect(invoke).toHaveBeenCalledWith("get_update_activity");
    expect(invoke).toHaveBeenCalledWith("install_update", {
      downloadUrl: prepared.downloadUrl,
      latestVersion: "0.2.0",
      allowStopActive: false,
    });
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "更新已下载，正在退出并安装 0.2.0",
    });
    expect(result.current.checkingUpdate).toBe(false);
  });
  it("surfaces a download error without recording a prepared update", async () => {
    const status = availableStatus();
    invoke.mockRejectedValueOnce(new Error("download failed"));
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleDownloadUpdateOnly(status);
    });
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("download_update", {
      downloadUrl: status.downloadUrl,
      latestVersion: "0.2.0",
    });
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "download failed",
      isError: true,
    });
    expect(result.current.preparedUpdate).toBeNull();
  });

  it("surfaces an install error as an error notice", async () => {
    const status = availableStatus();
    invoke.mockRejectedValueOnce(new Error("install failed"));
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleInstallUpdate(status, true);
    });
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("install_update", {
      downloadUrl: status.downloadUrl,
      latestVersion: "0.2.0",
      allowStopActive: true,
    });
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "install failed",
      isError: true,
    });
    expect(result.current.preparedUpdate).toBeNull();
  });

  it("surfaces a prepared-install activity error and resets checkingUpdate", async () => {
    const prepared = {
      downloadUrl: "https://example.test/app.exe",
      latestVersion: "0.2.0",
      ready: true,
    };
    invoke.mockResolvedValueOnce(prepared);
    const { result } = renderHook(() => useAppUpdatesAndRestore(makeDeps()));
    await act(async () => {
      await result.current.handleDownloadUpdateOnly(availableStatus());
    });
    invoke.mockReset();
    invoke.mockRejectedValueOnce(new Error("activity failed"));
    await act(async () => {
      await result.current.triggerPreparedInstall();
    });
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("get_update_activity");
    expect(invoke).not.toHaveBeenCalledWith(
      "install_update",
      expect.anything(),
    );
    expect(result.current.preparedUpdate).toEqual(prepared);
    expect(result.current.updateNotice).toEqual({
      kind: "status",
      text: "activity failed",
      isError: true,
    });
    expect(result.current.checkingUpdate).toBe(false);
  });

  it("restores every session in order and consumes only successful starts", async () => {
    const second: RecoverableSession = {
      ...restorable,
      id: "recover-2",
      cliSessionId: "cli-session-2",
      title: "第二会话",
    };
    const startSession = vi.fn();
    startSession
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce("session-new");
    const consumeRecoverySession = vi.fn(async () => undefined);
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(
        makeDeps({
          recovery: snapshot([restorable, second]),
          // Suppress the automatic restore effect so only the explicit call
          // below drives the two starts.
          recoveryLoading: true,
          startSession,
          consumeRecoverySession,
        }),
      ),
    );
    await act(async () => {
      await result.current.restoreAllSessions();
    });
    expect(startSession).toHaveBeenCalledTimes(2);
    expect(startSession).toHaveBeenNthCalledWith(1, project, installedTool, {
      resume: true,
      cliSessionId: "cli-session-1",
      title: "可恢复会话",
    });
    expect(startSession).toHaveBeenNthCalledWith(2, project, installedTool, {
      resume: true,
      cliSessionId: "cli-session-2",
      title: "第二会话",
    });
    expect(consumeRecoverySession).toHaveBeenCalledTimes(1);
    expect(consumeRecoverySession).toHaveBeenCalledWith("recover-2");
    expect(result.current.restoringUpdates).toBe(false);
  });

  it("resets restoringUpdates when a restored session start rejects", async () => {
    const startSession = vi.fn(async (): Promise<string | null> => {
      throw new Error("restore failed");
    });
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(
        makeDeps({
          recovery: snapshot([restorable]),
          recoveryLoading: true,
          startSession,
        }),
      ),
    );
    let caught: unknown;
    await act(async () => {
      try {
        await result.current.restoreAllSessions();
      } catch (error: unknown) {
        caught = error;
      }
    });
    expect((caught as Error).message).toBe("restore failed");
    expect(startSession).toHaveBeenCalledTimes(1);
    expect(result.current.restoringUpdates).toBe(false);
  });

  it("starts a fresh terminal without a conversation when resume is false", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const consumeRecoverySession = vi.fn(async () => undefined);
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(
        makeDeps({ startSession, consumeRecoverySession }),
      ),
    );
    let outcome = false;
    await act(async () => {
      outcome = await result.current.restoreOneSession(restorable, false);
    });
    expect(outcome).toBe(true);
    expect(startSession).toHaveBeenCalledWith(project, installedTool, {
      resume: false,
      cliSessionId: undefined,
      title: undefined,
    });
    expect(consumeRecoverySession).toHaveBeenCalledWith("recover-1");
  });
});

describe("useAppUpdatesAndRestore recovery", () => {
  it("restores a confirmed conversation and consumes its recovery record", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const consumeRecoverySession = vi.fn(async () => undefined);
    const setProjectId = vi.fn();
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(
        makeDeps({ startSession, consumeRecoverySession, setProjectId }),
      ),
    );
    let outcome = true;
    await act(async () => {
      outcome = await result.current.restoreOneSession(restorable, true);
    });
    expect(outcome).toBe(true);
    expect(setProjectId).toHaveBeenCalledWith("project-1");
    expect(startSession).toHaveBeenCalledWith(project, installedTool, {
      resume: true,
      cliSessionId: "cli-session-1",
      title: "可恢复会话",
    });
    expect(consumeRecoverySession).toHaveBeenCalledWith("recover-1");
  });

  it("does not start when resume lacks a conversation or the tool is not installed", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(makeDeps({ startSession })),
    );
    let outcome = true;
    await act(async () => {
      outcome = await result.current.restoreOneSession(
        { ...restorable, cliSessionId: "  " },
        true,
      );
    });
    expect(outcome).toBe(false);
    await act(async () => {
      outcome = await result.current.restoreOneSession(
        { ...restorable, toolId: "missing" },
        false,
      );
    });
    expect(outcome).toBe(false);
    expect(startSession).not.toHaveBeenCalled();
  });

  it("returns from restoreAllSessions when there is no recovery snapshot", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const { result } = renderHook(() =>
      useAppUpdatesAndRestore(makeDeps({ startSession })),
    );
    await act(async () => {
      await result.current.restoreAllSessions();
    });
    expect(startSession).not.toHaveBeenCalled();
  });

  it("auto-restores a recoverable conversation once after loading settles", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const deps = makeDeps({
      recovery: snapshot([restorable]),
      startSession,
    });
    const view = renderHook(
      (incoming: AppUpdatesAndRestoreDeps) => useAppUpdatesAndRestore(incoming),
      { initialProps: deps },
    );
    await waitFor(() => expect(startSession).toHaveBeenCalledTimes(1));
    expect(startSession).toHaveBeenCalledWith(project, installedTool, {
      resume: true,
      cliSessionId: "cli-session-1",
      title: "可恢复会话",
    });
    view.rerender({ ...deps, recoveryLoading: true });
    view.rerender({ ...deps, recoveryLoading: false });
    await act(async () => {});
    expect(startSession).toHaveBeenCalledTimes(1);
  });

  it("waits for loading before the automatic restore attempt", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const deps = makeDeps({
      recovery: snapshot([restorable]),
      recoveryLoading: true,
      startSession,
    });
    const view = renderHook(
      (incoming: AppUpdatesAndRestoreDeps) => useAppUpdatesAndRestore(incoming),
      { initialProps: deps },
    );
    await act(async () => {});
    expect(startSession).not.toHaveBeenCalled();
    view.rerender({ ...deps, recoveryLoading: false });
    await waitFor(() => expect(startSession).toHaveBeenCalledTimes(1));
  });

  it("does not auto-restore without a confirmed conversation", async () => {
    const startSession = vi.fn(
      async (): Promise<string | null> => "session-new",
    );
    const deps = makeDeps({
      recovery: snapshot([{ ...restorable, cliSessionId: null }]),
      startSession,
    });
    renderHook(
      (incoming: AppUpdatesAndRestoreDeps) => useAppUpdatesAndRestore(incoming),
      { initialProps: deps },
    );
    await act(async () => {});
    expect(startSession).not.toHaveBeenCalled();
  });
});
