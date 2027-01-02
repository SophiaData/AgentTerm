import { useEffect, useMemo, useSyncExternalStore } from "react";
import type { Project } from "../projects/types";
import type { ToolStatus } from "../tools/types";
import {
  deriveAutoTitleFromPrompt,
  normalizeManualTitle,
} from "./sessionNaming";
import { newSessionId, type SessionInfo } from "./types";
import { DEFAULT_ROWS, DEFAULT_COLS } from "./defaults";

export type TitleSource = "default" | "auto" | "manual";

export type StartOptions = {
  resume?: boolean;
  cliSessionId?: string | null;
  recoverySourceId?: string | null;
  externalHistoryRevision?: string | null;
  title?: string | null;
  worktreeId?: string | null;
  modelOverride?: string | null;
};

export type RenameResult =
  { ok: true; title: string } | { ok: false; error: string };

export type ActiveSession = {
  info: SessionInfo;
  label: string;
  titleSource: TitleSource;
  running: boolean;
  statusUnknown: boolean;
  connectionPhase?: "connecting" | "ready" | "exited" | "error";
  exitReason: string | null;
  closeError: string | null;
};

type SessionState = {
  sessions: ActiveSession[];
  activeId: string | null;
  paneIds: string[];
  focusRequest: number;
  starting: boolean;
  closingId: string | null;
  startError: string | null;
};

type Invoke = <T>(command: string, args: Record<string, unknown>) => Promise<T>;

const CLOSE_TIMEOUT_MS = 10_000;

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Owns every open session; selecting a tab never starts or stops a process. */
export function createSessionStore(invoke: Invoke) {
  let state: SessionState = {
    sessions: [],
    activeId: null,
    paneIds: [],
    focusRequest: 0,
    starting: false,
    closingId: null,
    startError: null,
  };
  let sequence = 0;
  let operation = false;
  let reconciling = false;
  let mutationEpoch = 0;
  let navigationEpoch = 0;
  const renameEpochs = new Map<string, number>();
  const autoNaming = new Set<string>();
  const pendingCloseCommands = new Map<string, Promise<unknown>>();
  const listeners = new Set<() => void>();
  const update = (patch: Partial<SessionState>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };
  const select = (id: string) => {
    if (state.sessions.some((s) => s.info.id === id)) {
      navigationEpoch += 1;
      const paneIds = state.paneIds.includes(id)
        ? state.paneIds
        : state.paneIds.length === 2
          ? state.paneIds.map((pane, index) =>
              index ===
              Math.max(
                0,
                state.paneIds.indexOf(state.activeId ?? state.paneIds[1]),
              )
                ? id
                : pane,
            )
          : [id];
      update({
        activeId: id,
        paneIds,
        focusRequest: state.focusRequest + 1,
      });
    }
  };
  // Focusing a visible pane must not steal focus from its buttons or selection.
  const focus = (id: string) => {
    if (
      state.activeId !== null &&
      state.activeId !== id &&
      state.paneIds.includes(id)
    ) {
      navigationEpoch += 1;
      update({ activeId: id });
    }
  };
  const split = (partnerId?: string) => {
    const active = state.sessions.find((s) => s.info.id === state.activeId);
    if (!active) return;
    const candidates = state.sessions.filter(
      (s) => s.info.id !== active.info.id,
    );
    const partner = partnerId
      ? candidates.find((s) => s.info.id === partnerId)
      : (candidates
          .filter((s) => s.info.projectPath === active.info.projectPath)
          .slice(-1)[0] ?? candidates[candidates.length - 1]);
    if (!partner) return;
    update({
      paneIds: [active.info.id, partner.info.id],
      focusRequest: state.focusRequest + 1,
    });
  };
  const single = () => {
    if (state.activeId)
      update({
        paneIds: [state.activeId],
        focusRequest: state.focusRequest + 1,
      });
  };
  const showLauncher = () => {
    navigationEpoch += 1;
    update({ activeId: null, startError: null });
  };

  const start = async (
    project: Project,
    tool: ToolStatus,
    options?: StartOptions,
  ): Promise<string | null> => {
    const isResume = options?.resume === true;
    if (operation) return null;
    if (isResume && !options.cliSessionId?.trim()) {
      update({
        startError:
          "无法确认原对话，请使用「新开终端」；不会自动接续最近一次对话。",
      });
      return null;
    }
    if (
      isResume &&
      options?.recoverySourceId !== undefined &&
      !options.recoverySourceId?.trim()
    ) {
      update({
        startError: "无法确认待核实的历史记录，请刷新历史后重试。",
      });
      return null;
    }
    const externalHistoryMode =
      options?.externalHistoryRevision !== undefined;
    if (externalHistoryMode) {
      if (
        !isResume ||
        !options.cliSessionId?.trim() ||
        !options.externalHistoryRevision?.trim() ||
        options.recoverySourceId !== undefined ||
        options.worktreeId !== undefined ||
        options.modelOverride !== undefined
      ) {
        update({
          startError: "外部历史恢复参数不完整，请重新确认后重试。",
        });
        return null;
      }
    }
    operation = true;
    mutationEpoch += 1;
    const navigationEpochAtStart = navigationEpoch;
    update({ starting: true, startError: null });
    const id = newSessionId();
    try {
      const baseArgs = {
        sessionId: id,
        toolId: tool.id,
        projectPath: project.path,
        rows: DEFAULT_ROWS,
        cols: DEFAULT_COLS,
      };
      const args: Record<string, unknown> = externalHistoryMode
        ? {
            ...baseArgs,
            resume: true,
            cliSessionId: options.cliSessionId,
            externalHistoryRevision: options.externalHistoryRevision,
          }
        : {
            ...baseArgs,
            ...(options?.worktreeId ? { worktreeId: options.worktreeId } : {}),
            ...(isResume ? { resume: true } : {}),
            ...(options?.cliSessionId
              ? { cliSessionId: options.cliSessionId }
              : {}),
            ...(isResume && options?.recoverySourceId !== undefined
              ? { recoverySourceId: options.recoverySourceId }
              : {}),
            ...(options?.externalHistoryRevision !== undefined
              ? { externalHistoryRevision: options.externalHistoryRevision }
              : {}),
            ...(options?.title?.trim() ? { title: options.title.trim() } : {}),
            ...(options?.modelOverride
              ? { modelOverride: options.modelOverride }
              : {}),
          };
      const info = await invoke<SessionInfo>("start_session", args);
      const navigatedDuringResume =
        isResume && navigationEpoch !== navigationEpochAtStart;
      const resolvedTitle =
        info.title?.trim() ||
        (externalHistoryMode ? null : options?.title?.trim()) ||
        null;
      const next: ActiveSession = {
        info: resolvedTitle ? { ...info, title: resolvedTitle } : info,
        label: resolvedTitle || `${tool.name} · ${++sequence}`,
        titleSource: resolvedTitle ? "manual" : "default",
        running: true,
        statusUnknown: false,
        connectionPhase: "connecting",
        exitReason: null,
        closeError: null,
      };
      update({ sessions: [...state.sessions, next] });
      if (!navigatedDuringResume) select(info.id);
      return info.id;
    } catch (error) {
      const navigatedDuringResume =
        isResume && navigationEpoch !== navigationEpochAtStart;
      if (!navigatedDuringResume) {
        update({ startError: `无法启动会话：${errorMessage(error)}` });
      }
      return null;
    } finally {
      operation = false;
      update({ starting: false });
    }
  };

  const startHandoff = async (
    project: Project,
    tool: ToolStatus,
    worktreeId: string,
    mode: "chat" | "terminal",
    sourceSessionId: string,
  ): Promise<boolean> => {
    const targetSessionId = await start(project, tool, {
      title: `Handoff · ${tool.name}`,
      worktreeId,
    });
    if (!targetSessionId) return false;
    try {
      await invoke("worktree_handoff", {
        worktreeId,
        sessionId: sourceSessionId,
        targetSessionId,
        mode,
      });
      return true;
    } catch (error) {
      update({ startError: `Handoff 发送失败：${errorMessage(error)}` });
      return false;
    }
  };

  const handleExit = (id: string, reason: string) => {
    if (!state.sessions.some((s) => s.info.id === id)) return;
    mutationEpoch += 1;
    update({
      sessions: state.sessions.map((s) =>
        s.info.id === id
          ? {
              ...s,
              running: false,
              statusUnknown: false,
              connectionPhase: "exited",
              exitReason: reason,
            }
          : s,
      ),
    });
  };

  const handleConnection = (
    id: string,
    phase: "connecting" | "ready" | "exited" | "error",
  ) => {
    if (!state.sessions.some((session) => session.info.id === id)) return;
    update({
      sessions: state.sessions.map((session) =>
        session.info.id === id
          ? {
              ...session,
              connectionPhase: phase,
              statusUnknown:
                phase === "error"
                  ? true
                  : phase === "ready"
                    ? false
                    : session.statusUnknown,
            }
          : session,
      ),
    });
  };

  /**
   * Rebuilds the tab list from the backend-owned PTY map. This is the recovery
   * path after a WebView reload, renderer crash, window restore or focus.
   */
  const reconcile = async (): Promise<boolean> => {
    if (operation || reconciling) return false;
    reconciling = true;
    const startedAtEpoch = mutationEpoch;
    try {
      const live = await invoke<SessionInfo[]>("list_sessions", {});
      // A start, close or exit newer than this read invalidates the snapshot.
      // Otherwise a slow response could resurrect an already-ended session.
      if (mutationEpoch !== startedAtEpoch) return false;
      const liveById = new Map(live.map((info) => [info.id, info]));
      const known = new Set(state.sessions.map((session) => session.info.id));
      const sessions: ActiveSession[] = state.sessions.map((session) => {
        const info = liveById.get(session.info.id);
        if (info) {
          return {
            ...session,
            info: {
              ...session.info,
              ...info,
              title: info.title ?? session.info.title,
            },
            running: true,
            statusUnknown: false,
            connectionPhase: session.connectionPhase ?? "connecting",
            exitReason: null,
          };
        }
        return session.running
          ? {
              ...session,
              running: false,
              statusUnknown: false,
              connectionPhase: "exited",
              exitReason: session.exitReason ?? "后端会话已结束",
            }
          : session;
      });
      for (const info of live) {
        if (known.has(info.id)) continue;
        sessions.push({
          info,
          label: info.title?.trim() || `${info.toolName} · ${++sequence}`,
          titleSource: info.title?.trim() ? "manual" : "default",
          running: true,
          statusUnknown: false,
          connectionPhase: "connecting",
          exitReason: null,
          closeError: null,
        });
      }
      const activeId =
        state.activeId &&
        sessions.some((item) => item.info.id === state.activeId)
          ? state.activeId
          : null;
      const paneIds = state.paneIds.filter((id) =>
        sessions.some((item) => item.info.id === id),
      );
      update({
        sessions,
        activeId,
        paneIds: paneIds.length || !activeId ? paneIds : [activeId],
        startError: null,
      });
      return true;
    } catch (error) {
      if (mutationEpoch !== startedAtEpoch) return false;
      update({
        sessions: state.sessions.map((session) =>
          session.running ? { ...session, statusUnknown: true } : session,
        ),
        startError: `无法核对后台会话：${errorMessage(error)}`,
      });
      return false;
    } finally {
      reconciling = false;
    }
  };

  const rename = async (
    id: string,
    rawTitle: string,
  ): Promise<RenameResult> => {
    if (!state.sessions.some((s) => s.info.id === id)) {
      return { ok: false, error: "会话不存在或已关闭" };
    }
    const checked = normalizeManualTitle(rawTitle);
    if (!checked.ok) return checked;
    const epoch = (renameEpochs.get(id) ?? 0) + 1;
    renameEpochs.set(id, epoch);
    try {
      const saved = await invoke<string>("rename_session", {
        sessionId: id,
        title: checked.title,
      });
      if (renameEpochs.get(id) === epoch) {
        update({
          sessions: state.sessions.map((s) =>
            s.info.id === id
              ? {
                  ...s,
                  label: saved,
                  titleSource: "manual",
                  info: { ...s.info, title: saved },
                }
              : s,
          ),
        });
      }
      return { ok: true, title: saved };
    } catch (error) {
      return { ok: false, error: `无法修改会话名称：${errorMessage(error)}` };
    }
  };

  const autoName = async (id: string, promptLine: string): Promise<void> => {
    const target = state.sessions.find((s) => s.info.id === id);
    if (!target || target.titleSource !== "default" || autoNaming.has(id)) {
      return;
    }
    const candidate = deriveAutoTitleFromPrompt(promptLine);
    if (!candidate) return;
    const epoch = renameEpochs.get(id) ?? 0;
    autoNaming.add(id);
    try {
      const saved = await invoke<string>("rename_session", {
        sessionId: id,
        title: candidate,
      });
      if ((renameEpochs.get(id) ?? 0) !== epoch) return;
      update({
        sessions: state.sessions.map((s) =>
          s.info.id === id && s.titleSource === "default"
            ? {
                ...s,
                label: saved,
                titleSource: "auto",
                info: { ...s.info, title: saved },
              }
            : s,
        ),
      });
    } catch {
      // Best-effort automatic naming must never interrupt terminal input.
    } finally {
      autoNaming.delete(id);
    }
  };

  const close = async (id: string) => {
    const previous = state.sessions.find((s) => s.info.id === id);
    if (!previous || operation) return;
    operation = true;
    mutationEpoch += 1;
    update({
      closingId: id,
      sessions: state.sessions.map((s) =>
        s.info.id === id ? { ...s, closeError: null } : s,
      ),
    });
    // A deadline limits the UI wait, not the native command. Retain in-flight
    // requests so a manual retry waits for the same command instead of sending
    // a second stop. Late replies only settle their request, never this close.
    const deadline = Date.now() + CLOSE_TIMEOUT_MS;
    const timeout = new Error("关闭请求等待超时");
    const invokeClose = async <T>(command: string): Promise<T> => {
      const remaining = deadline - Date.now();
      if (remaining <= 0) throw timeout;
      const key = `${id}:${command}`;
      let pending = pendingCloseCommands.get(key);
      if (!pending) {
        pending = invoke(command, { sessionId: id });
        pendingCloseCommands.set(key, pending);
        const settle = () => {
          if (pendingCloseCommands.get(key) === pending)
            pendingCloseCommands.delete(key);
        };
        void pending.then(settle, settle);
      }
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        return (await Promise.race([
          pending,
          new Promise<never>((_resolve, reject) => {
            timer = setTimeout(() => reject(timeout), remaining);
          }),
        ])) as T;
      } finally {
        clearTimeout(timer);
      }
    };
    let forgotten = false;
    try {
      if (previous.running) {
        try {
          await invokeClose("stop_session");
        } catch (error) {
          if (error === timeout) throw error;
          try {
            const snapshot = await invokeClose<{ running: boolean }>(
              "session_snapshot",
            );
            if (snapshot.running) throw error;
          } catch (snapshotError) {
            if (snapshotError === timeout) throw snapshotError;
            if (snapshotError === error) throw error;
            // No live backend record exists. forget_session also rejects a
            // live PTY, so this safely removes an already-ended orphan tab.
            await invokeClose("forget_session");
            forgotten = true;
          }
        }
        // Stopping is confirmed even if releasing the archived output later
        // fails. Keep the retained tab ended instead of claiming it is live.
        handleExit(
          id,
          state.sessions.find((s) => s.info.id === id)?.exitReason ?? "已停止",
        );
      }
      // Release archived output as well; the native command rejects live PTYs.
      if (!forgotten) await invokeClose("forget_session");
      renameEpochs.delete(id);
      autoNaming.delete(id);
      const index = state.sessions.findIndex((s) => s.info.id === id);
      const remaining = state.sessions.filter((s) => s.info.id !== id);
      const panes = state.paneIds.filter((pane) => pane !== id);
      const fallback =
        panes[0] ??
        remaining[Math.min(index, remaining.length - 1)]?.info.id ??
        null;
      const activeId = state.activeId === id ? fallback : state.activeId;
      update({
        sessions: remaining,
        paneIds: panes.length ? panes : fallback ? [fallback] : [],
        activeId,
        focusRequest: state.focusRequest + (state.activeId === id ? 1 : 0),
      });
    } catch (error) {
      update({
        sessions: state.sessions.map((s) =>
          s.info.id === id
            ? {
                ...s,
                statusUnknown:
                  error === timeout && s.running ? true : s.statusUnknown,
                closeError:
                  error === timeout
                    ? s.running
                      ? "关闭请求等待超时，尚未确认进程已退出。会话已保留，可重试核实；不会重复发送仍在等待的请求。"
                      : "关闭请求等待超时，进程已结束。标签已保留，请重试关闭。"
                    : `无法关闭会话：${errorMessage(error)}。请重试。`,
              }
            : s,
        ),
      });
    } finally {
      operation = false;
      update({ closingId: null });
    }
  };

  return {
    getSnapshot: () => state,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    select,
    focus,
    split,
    single,
    showLauncher,
    start,
    startHandoff,
    close,
    handleExit,
    handleConnection,
    reconcile,
    rename,
    autoName,
  };
}

export function useLauncher() {
  const store = useMemo(
    () =>
      createSessionStore(
        async <T>(command: string, args: Record<string, unknown>) => {
          const { invoke } = await import("@tauri-apps/api/core");
          return invoke<T>(command, args);
        },
      ),
    [],
  );
  const state = useSyncExternalStore(
    store.subscribe,
    store.getSnapshot,
    store.getSnapshot,
  );
  useEffect(() => {
    void store.reconcile();
    const reconcileOnFocus = () => void store.reconcile();
    const reconcileWhenVisible = () => {
      if (document.visibilityState === "visible") void store.reconcile();
    };
    window.addEventListener("focus", reconcileOnFocus);
    document.addEventListener("visibilitychange", reconcileWhenVisible);
    return () => {
      window.removeEventListener("focus", reconcileOnFocus);
      document.removeEventListener("visibilitychange", reconcileWhenVisible);
    };
  }, [store]);
  return {
    ...state,
    session: state.sessions.find((s) => s.info.id === state.activeId) ?? null,
    busy: state.starting || state.closingId !== null,
    select: store.select,
    focus: store.focus,
    split: store.split,
    single: store.single,
    showLauncher: store.showLauncher,
    start: store.start,
    startHandoff: store.startHandoff,
    close: store.close,
    handleExit: store.handleExit,
    handleConnection: store.handleConnection,
    reconcile: store.reconcile,
    rename: store.rename,
    autoName: store.autoName,
  };
}
