import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";
import type { Project } from "./projects/types";
import type { ActiveSession } from "./terminal/useLauncher";
import type { ToolStatus } from "./tools/types";
import type {
  InstallUpdateOutcome,
  PreparedUpdateStatus,
  RecoverableSession,
  UpdateActivity,
  UpdateRecoverySnapshot,
  UpdateStatus,
} from "./updates/types";
import {
  mergeUpdateActivity,
  projectForRecovery,
} from "./updates/updateHelpers";

export type UpdateNotice =
  | { kind: "status"; text: string; isError?: boolean }
  | {
      kind: "available";
      status: UpdateStatus;
      activity: UpdateActivity;
      blockedAfterDownload?: boolean;
    }
  | { kind: "downloading"; version: string };

type StartSessionOptions = {
  resume: boolean;
  cliSessionId?: string;
  title?: string;
};

export type AppUpdatesAndRestoreDeps = {
  sessions: ActiveSession[];
  launcherBusy: boolean;
  startSession: (
    project: Project,
    tool: ToolStatus,
    options: StartSessionOptions,
  ) => Promise<string | null>;
  tools: ToolStatus[];
  toolsLoading: boolean;
  projects: Project[];
  recovery: UpdateRecoverySnapshot | null;
  recoveryLoading: boolean;
  consumeRecoverySession: (sessionId: string) => Promise<void>;
  setProjectId: Dispatch<SetStateAction<string | null>>;
};

/** Update check/download/install plus recoverable-session restore actions. */
export function useAppUpdatesAndRestore({
  sessions,
  launcherBusy,
  startSession,
  tools,
  toolsLoading,
  projects,
  recovery,
  recoveryLoading,
  consumeRecoverySession,
  setProjectId,
}: AppUpdatesAndRestoreDeps) {
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateNotice, setUpdateNotice] = useState<UpdateNotice | null>(null);
  const [preparedUpdate, setPreparedUpdate] =
    useState<PreparedUpdateStatus | null>(null);
  const [restoringUpdates, setRestoringUpdates] = useState(false);
  const autoRestoreAttempted = useRef(false);

  const handleCheckUpdate = async () => {
    if (checkingUpdate || updateNotice?.kind === "downloading") return;
    setCheckingUpdate(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const status = await invoke<UpdateStatus>("check_for_update");
      if (!status.updateAvailable || !status.downloadUrl) {
        setUpdateNotice({ kind: "status", text: status.message });
        return;
      }
      const backendActivity = await invoke<UpdateActivity>(
        "get_update_activity",
      );
      const mergedActivity = mergeUpdateActivity(backendActivity, sessions);
      setUpdateNotice({
        kind: "available",
        status,
        activity: mergedActivity,
        blockedAfterDownload: false,
      });
    } catch (error: unknown) {
      setUpdateNotice({
        kind: "status",
        text: error instanceof Error ? error.message : String(error),
        isError: true,
      });
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleDownloadUpdateOnly = async (status: UpdateStatus) => {
    if (!status.downloadUrl || updateNotice?.kind === "downloading") return;
    const targetVersion = status.latestVersion ?? "新版本";
    setUpdateNotice({ kind: "downloading", version: targetVersion });
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const prepared = await invoke<PreparedUpdateStatus>("download_update", {
        downloadUrl: status.downloadUrl,
        latestVersion: status.latestVersion,
      });
      setPreparedUpdate(prepared);
      setUpdateNotice({
        kind: "status",
        text: `${targetVersion} 更新包已下载就绪，当前会话不受影响`,
      });
    } catch (error: unknown) {
      setUpdateNotice({
        kind: "status",
        text: error instanceof Error ? error.message : String(error),
        isError: true,
      });
    }
  };

  const handleInstallUpdate = async (
    status: UpdateStatus,
    allowStopActive = false,
  ) => {
    if (!status.downloadUrl || updateNotice?.kind === "downloading") return;
    const targetVersion = status.latestVersion ?? "新版本";
    setUpdateNotice({ kind: "downloading", version: targetVersion });
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const outcome = await invoke<InstallUpdateOutcome>("install_update", {
        downloadUrl: status.downloadUrl,
        latestVersion: status.latestVersion,
        allowStopActive,
      });
      if (outcome.status === "blocked") {
        setPreparedUpdate({
          downloadUrl: status.downloadUrl,
          latestVersion: status.latestVersion,
          ready: outcome.installerReady,
        });
        setUpdateNotice({
          kind: "available",
          status,
          activity: mergeUpdateActivity(outcome.activity, sessions),
          blockedAfterDownload: true,
        });
        return;
      }
      setUpdateNotice({
        kind: "status",
        text: `更新已下载，正在退出并安装 ${outcome.version ?? targetVersion}`,
      });
    } catch (error: unknown) {
      setUpdateNotice({
        kind: "status",
        text: error instanceof Error ? error.message : String(error),
        isError: true,
      });
    }
  };

  const triggerPreparedInstall = async () => {
    if (
      checkingUpdate ||
      updateNotice?.kind === "downloading" ||
      !preparedUpdate
    )
      return;
    setCheckingUpdate(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const backendActivity = await invoke<UpdateActivity>(
        "get_update_activity",
      );
      const mergedActivity = mergeUpdateActivity(backendActivity, sessions);
      const status: UpdateStatus = {
        currentVersion: "",
        latestVersion: preparedUpdate.latestVersion,
        updateAvailable: true,
        downloadUrl: preparedUpdate.downloadUrl,
        notes: null,
        channel: "stable",
        message: "",
      };
      if (mergedActivity.hasActiveWork) {
        setUpdateNotice({
          kind: "available",
          status,
          activity: mergedActivity,
          blockedAfterDownload: true,
        });
        return;
      }
      setCheckingUpdate(false);
      await handleInstallUpdate(status, false);
    } catch (error: unknown) {
      setUpdateNotice({
        kind: "status",
        text: error instanceof Error ? error.message : String(error),
        isError: true,
      });
    } finally {
      setCheckingUpdate(false);
    }
  };

  const restoreOneSession = async (
    item: RecoverableSession,
    resume: boolean,
  ): Promise<boolean> => {
    if (resume && !item.cliSessionId?.trim()) return false;
    const tool = tools.find(
      (candidate) =>
        candidate.id === item.toolId && candidate.state.kind === "installed",
    );
    if (!tool) return false;
    const project = projectForRecovery(item, projects);
    const existingProject = projects.find(
      (candidate) => candidate.path === item.projectPath,
    );
    if (existingProject) setProjectId(existingProject.id);
    const startedSessionId = await startSession(project, tool, {
      resume,
      cliSessionId: resume ? (item.cliSessionId ?? undefined) : undefined,
      title: resume ? (item.title ?? undefined) : undefined,
    });
    if (startedSessionId) {
      await consumeRecoverySession(item.id);
    }
    return startedSessionId !== null;
  };
  const restoreAllSessions = async () => {
    const snapshot = recovery;
    if (!snapshot || restoringUpdates) return;
    setRestoringUpdates(true);
    try {
      for (const item of snapshot.sessions) {
        await restoreOneSession(item, true);
      }
    } finally {
      setRestoringUpdates(false);
    }
  };
  const hasAutoRestorableSession = Boolean(
    recovery?.sessions.some(
      (item) =>
        !!item.cliSessionId?.trim() &&
        tools.some(
          (tool) => tool.id === item.toolId && tool.state.kind === "installed",
        ),
    ),
  );
  useEffect(() => {
    if (
      autoRestoreAttempted.current ||
      recoveryLoading ||
      toolsLoading ||
      launcherBusy ||
      restoringUpdates
    ) {
      return;
    }
    autoRestoreAttempted.current = true;
    if (hasAutoRestorableSession) {
      void restoreAllSessions();
    }
  }, [
    recoveryLoading,
    toolsLoading,
    launcherBusy,
    restoringUpdates,
    hasAutoRestorableSession,
  ]);

  return {
    checkingUpdate,
    updateNotice,
    setUpdateNotice,
    preparedUpdate,
    restoringUpdates,
    handleCheckUpdate,
    handleDownloadUpdateOnly,
    handleInstallUpdate,
    triggerPreparedInstall,
    restoreOneSession,
    restoreAllSessions,
  };
}
