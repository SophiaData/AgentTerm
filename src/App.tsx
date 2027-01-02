import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  DEFAULT_SIDE_WIDTH,
  DEFAULT_SIDEBAR_WIDTH,
  loadStoredLayout,
  saveStoredLayout,
} from "./layout";
import {
  THEMES,
  applyDocumentTheme,
  loadStoredTheme,
  saveStoredTheme,
  type ThemeId,
} from "./theme";
import TaskWorkbench from "./TaskWorkbench";
import type { WorktreeReviewRequest } from "./worktree/types";
import type { Project } from "./projects/types";
import { useProjects } from "./projects/useProjects";
import SessionWorkspace from "./terminal/SessionWorkspace";
import type { FileReferenceRequest } from "./files/ProjectFiles";
import {
  projectFromRecord,
  recentClosedHistory,
} from "./terminal/sessionHistory";
import { useLauncher, type ActiveSession } from "./terminal/useLauncher";
import type { SessionHistoryRecord } from "./terminal/types";
import {
  useSessionActivity,
  type SessionActivity,
} from "./terminal/useSessionActivity";
import { useSessionHistory } from "./terminal/useSessionHistory";
import type { ToolStatus } from "./tools/types";
import { useTools } from "./tools/useTools";
import { useUpdateRecovery } from "./updates/useUpdateRecovery";
import MobileApp from "./mobile/MobileApp";
import RemoteApp from "./remote/RemoteApp";
import WorkflowWorkspace from "./board/WorkflowWorkspace";
import BotCommsPanel from "./board/BotCommsPanel";
import InboxWorkspace from "./inbox/InboxWorkspace";
import AppShell, { APP_SPACES, type ShellCommand } from "./shell/AppShell";
import RightDrawer from "./shell/RightDrawer";
import { isImeComposing } from "./keyboard";
import { useRuntimeStatus } from "./runtime/useRuntimeStatus";
import RuntimeInspector from "./runtime/RuntimeInspector";
import AskOrchestrator from "./orchestrator/AskOrchestrator";
import AutoWorkspace from "./AutoWorkspace";
import { useWorkspaceNavigation } from "./useWorkspaceNavigation";
import { useWorkspacePanels } from "./useWorkspacePanels";
import { useAppUpdatesAndRestore } from "./useAppUpdatesAndRestore";
import WorkspaceStartView from "./WorkspaceStartView";
import UpdateRecoveryBanner from "./UpdateRecoveryBanner";
import WorkspaceNotices from "./WorkspaceNotices";
import WorkspaceSidebar from "./WorkspaceSidebar";
import SessionTabStrip from "./SessionTabStrip";
import CloseSessionDialog from "./CloseSessionDialog";
import ExternalSessionsDialog from "./ExternalSessionsDialog";
import { useDaemonCompatibilityIssues } from "./shared/useDaemonCompatibilityIssues";
import ManualHandoffDialog from "./handoff/ManualHandoffDialog";
import {
  manualHandoffSourceError,
  manualHandoffTargetError,
  manualHandoffTextError,
  type ManualHandoffDraftRequest,
} from "./handoff/manualHandoff";

import { emptyPlan } from "./workbenchState";

function DesktopApp() {
  const tools = useTools();
  const projects = useProjects();
  const launcher = useLauncher();
  const history = useSessionHistory();
  const updateRecovery = useUpdateRecovery();
  const runtimeStatus = useRuntimeStatus();
  const daemonCompatibilityIssues = useDaemonCompatibilityIssues();
  const {
    activeSpace,
    setActiveSpace,
    workflowFocus,
    boardTaskId,
    setBoardTaskId,
    openWorkflowRun,
    openBoardTask,
    openWorkflowSpace,
  } = useWorkspaceNavigation();
  const [askOrchestratorOpen, setAskOrchestratorOpen] = useState(false);
  const [projectId, setProjectId] = useState<string | null>(null);
  const [toolId, setToolId] = useState<string | null>(null);
  const worktreeRequestSequence = useRef(0);
  const [sidebarWidth, setSidebarWidth] = useState(DEFAULT_SIDEBAR_WIDTH);
  const [sideWidth, setSideWidth] = useState(DEFAULT_SIDE_WIDTH);
  const [themeId, setThemeId] = useState<ThemeId>(() => loadStoredTheme());
  const [closeConfirmation, setCloseConfirmation] =
    useState<ActiveSession | null>(null);
  const [externalSessionsOpen, setExternalSessionsOpen] = useState(false);
  const [taskNotice, setTaskNotice] = useState<string | null>(null);
  const [fileReference, setFileReference] = useState<
    FileReferenceRequest | undefined
  >();
  const [handoffSourceId, setHandoffSourceId] = useState<string | null>(null);
  const [handoffDraft, setHandoffDraft] = useState<
    ManualHandoffDraftRequest | undefined
  >();
  const [historyExpanded, setHistoryExpanded] = useState(false);
  const activity = useSessionActivity(launcher.sessions);
  const {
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
  } = useAppUpdatesAndRestore({
    sessions: launcher.sessions,
    launcherBusy: launcher.busy,
    startSession: launcher.start,
    tools: tools.tools,
    toolsLoading: tools.loading,
    projects: projects.projects,
    recovery: updateRecovery.recovery,
    recoveryLoading: updateRecovery.loading,
    consumeRecoverySession: updateRecovery.consumeSession,
    setProjectId,
  });
  const [draft, setDraft] = useState(emptyPlan);
  const selectedProject =
    projects.projects.find((p) => p.id === projectId) ?? projects.projects[0];
  const selectedTool =
    tools.tools.find((t) => t.id === toolId && t.state.kind === "installed") ??
    tools.tools.find((t) => t.state.kind === "installed");
  const currentSession = launcher.session;
  const handoffSource = handoffSourceId
    ? (launcher.sessions.find(
        (session) => session.info.id === handoffSourceId,
      ) ?? null)
    : null;
  const fileProject = currentSession
    ? projects.projects.find((p) => p.path === currentSession.info.projectPath)
    : selectedProject;
  const {
    runtimeInspectorOpen,
    setRuntimeInspectorOpen,
    sidebarCollapsed,
    setSidebarCollapsed,
    filesOpen,
    setFilesOpen,
    worktreeOpen,
    setWorktreeOpen,
    botCommsOpen,
    setBotCommsOpen,
    worktreeTarget,
    setWorktreeTarget,
    worktreeReturnsToBoard,
    setWorktreeReturnsToBoard,
    remoteOpen,
    setRemoteOpen,
    sidebarOpen,
    setSidebarOpen,
    narrowLayout,
    setNarrowLayout,
    hasSidePanel,
    toggleSidebar,
    closeAllRightPanels,
    toggleRightDrawer,
    openRemoteDrawer,
  } = useWorkspacePanels({
    activeSpace,
    hasFileProject: Boolean(fileProject),
  });
  const worktreeProject = worktreeTarget
    ? projects.projects.find(
        (project) => project.id === worktreeTarget.projectId,
      )
    : fileProject;
  const worktreeSession = worktreeTarget
    ? (launcher.sessions
        .filter(
          (session) =>
            session.running &&
            session.info.projectPath === worktreeProject?.path,
        )
        .at(-1) ?? null)
    : currentSession;
  const projectBusy = projects.loading || projects.busy || launcher.busy;
  const activeSessionIds = useMemo(
    () => new Set(launcher.sessions.map((s) => s.info.id)),
    [launcher.sessions],
  );
  const closedHistory = useMemo(
    () =>
      recentClosedHistory(
        history.records,
        activeSessionIds,
        history.records.length,
      ),
    [history.records, activeSessionIds],
  );
  const recentHistory = useMemo(
    () => (historyExpanded ? closedHistory : closedHistory.slice(0, 20)),
    [historyExpanded, closedHistory],
  );
  const runningCount = useMemo(
    () => launcher.sessions.filter((s) => s.running && !s.statusUnknown).length,
    [launcher.sessions],
  );
  const unknownCount = useMemo(
    () => launcher.sessions.filter((s) => s.statusUnknown).length,
    [launcher.sessions],
  );
  const historyReloaded = useRef(false);
  const closeTriggerFocus = useRef<HTMLElement | null>(null);
  const projectDetailsRef = useRef<HTMLDetailsElement | null>(null);
  const handoffSequence = useRef(0);
  const sessionsRef = useRef(launcher.sessions);
  const closingIdRef = useRef(launcher.closingId);
  const activeSpaceRef = useRef(activeSpace);
  const closeConfirmationRef = useRef(closeConfirmation);
  sessionsRef.current = launcher.sessions;
  closingIdRef.current = launcher.closingId;
  activeSpaceRef.current = activeSpace;
  closeConfirmationRef.current = closeConfirmation;
  const reloadHistory = history.reload;

  useEffect(() => {
    if (
      fileReference &&
      (activeSpace !== "threads" ||
        !currentSession?.running ||
        currentSession.statusUnknown ||
        currentSession.info.id !== fileReference.sessionId ||
        currentSession.info.projectPath !== fileReference.projectPath ||
        launcher.closingId === fileReference.sessionId ||
        closeConfirmation?.info.id === fileReference.sessionId)
    ) {
      fileReference.complete(false);
    }
  }, [
    fileReference,
    activeSpace,
    currentSession,
    launcher.closingId,
    closeConfirmation,
  ]);

  useEffect(() => {
    if (!handoffSourceId) return;
    if (
      activeSpace !== "threads" ||
      !handoffSource ||
      manualHandoffSourceError(handoffSource, {
        closingSource: launcher.closingId === handoffSource.info.id,
      })
    ) {
      setHandoffSourceId(null);
    }
  }, [activeSpace, handoffSource, handoffSourceId, launcher.closingId]);

  useEffect(() => {
    if (!handoffDraft) return;
    const source = launcher.sessions.find(
      (session) => session.info.id === handoffDraft.sourceSessionId,
    );
    const target = launcher.sessions.find(
      (session) => session.info.id === handoffDraft.targetSessionId,
    );
    const invalid =
      activeSpace !== "threads" ||
      closeConfirmation !== null ||
      !source ||
      !target ||
      manualHandoffTargetError(source, target, {
        closingSource: launcher.closingId === source.info.id,
        closingTarget: launcher.closingId === target.info.id,
      }) !== null;
    if (invalid) handoffDraft.complete(false);
  }, [
    activeSpace,
    closeConfirmation,
    handoffDraft,
    launcher.closingId,
    launcher.sessions,
  ]);

  const openWorktreeReview = useCallback(
    (request: WorktreeReviewRequest) => {
      worktreeRequestSequence.current += 1;
      setWorktreeTarget({
        ...request,
        requestId: worktreeRequestSequence.current,
      });
      setProjectId(request.projectId);
      setWorktreeReturnsToBoard(true);
      setActiveSpace("threads");
      setWorktreeOpen(true);
      setRemoteOpen(false);
      setFilesOpen(false);
    },
    [setActiveSpace],
  );

  function closeWorktreeReview() {
    setWorktreeOpen(false);
    setWorktreeTarget(null);
    if (worktreeReturnsToBoard) setActiveSpace("board");
    setWorktreeReturnsToBoard(false);
  }

  function toggleProjectFiles() {
    if (!fileProject) return;
    setFilesOpen(!filesOpen);
    setWorktreeOpen(false);
    setWorktreeTarget(null);
    setWorktreeReturnsToBoard(false);
    setRemoteOpen(false);
    setRuntimeInspectorOpen(false);
  }

  // Auto rules deep-link to the workflow task context and its Handoff panel.
  const openAutoWorkflowRun = useCallback(
    (runId: string) => {
      openWorkflowRun(runId);
      setFilesOpen(false);
      setWorktreeOpen(false);
      setWorktreeTarget(null);
      setRemoteOpen(false);
      setRuntimeInspectorOpen(false);
      setBotCommsOpen(true);
    },
    [openWorkflowRun],
  );

  useEffect(() => {
    const layout = loadStoredLayout();
    if (!layout) return;
    setSidebarWidth(layout.sidebarWidth);
    setSideWidth(layout.sideWidth);
    // The first-release default is the task context panel; do not restore the
    // legacy file-panel-open flag or two right panels could compete for one slot.
    if (layout.projectId) setProjectId(layout.projectId);
  }, []);
  useEffect(() => {
    applyDocumentTheme(themeId);
  }, [themeId]);
  useEffect(() => {
    if (activeSpace !== "workflow" || hasSidePanel) setBotCommsOpen(false);
  }, [activeSpace, hasSidePanel]);
  function selectTheme(nextTheme: ThemeId) {
    setThemeId(nextTheme);
    saveStoredTheme(nextTheme);
    applyDocumentTheme(nextTheme);
  }
  useEffect(() => {
    const media = window.matchMedia("(max-width: 960px)");
    const update = () => {
      setNarrowLayout(media.matches);
      if (!media.matches) setSidebarOpen(false);
    };
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  useEffect(() => {
    if (!closeConfirmation) return;
    const previous = closeTriggerFocus.current;
    const escape = (event: KeyboardEvent) => {
      if (isImeComposing(event)) return;
      if (event.key === "Escape") setCloseConfirmation(null);
    };
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("keydown", escape);
      previous?.focus();
    };
  }, [closeConfirmation]);
  useEffect(() => {
    if (!closeConfirmation) return;
    const current = launcher.sessions.find(
      (session) => session.info.id === closeConfirmation.info.id,
    );
    if (!current?.running) setCloseConfirmation(null);
  }, [closeConfirmation, launcher.sessions]);
  useEffect(() => {
    if (updateNotice?.kind !== "available") return;
    const escape = (event: KeyboardEvent) => {
      if (isImeComposing(event)) return;
      if (event.key === "Escape") setUpdateNotice(null);
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [updateNotice]);
  useEffect(() => {
    saveStoredLayout({ sidebarWidth, sideWidth, filesOpen, projectId });
  }, [sidebarWidth, sideWidth, filesOpen, projectId]);
  useEffect(() => {
    if (!historyReloaded.current) {
      historyReloaded.current = true;
      return;
    }
    if (launcher.activeId === null) {
      void reloadHistory();
    }
  }, [
    launcher.activeId,
    launcher.sessions.length,
    runningCount,
    reloadHistory,
  ]);
  useEffect(() => {
    if (updateNotice?.kind !== "status" || updateNotice.isError) return;
    const timer = setTimeout(() => {
      setUpdateNotice(null);
    }, 6000);
    return () => clearTimeout(timer);
  }, [updateNotice]);

  const openHistoryRecord = (
    record: SessionHistoryRecord,
    reopenTool: ToolStatus,
    resume: boolean,
  ) => {
    const existingProject = projects.projects.find(
      (p) => p.path === record.projectPath,
    );
    if (existingProject) {
      setProjectId(existingProject.id);
    }
    void launcher.start(
      existingProject ?? projectFromRecord(record),
      reopenTool,
      resume
        ? {
            resume: true,
            cliSessionId: record.cliSessionId ?? undefined,
            title: record.title ?? undefined,
            ...(record.endedAtMs === null
              ? { recoverySourceId: record.id }
              : {}),
          }
        : undefined,
    );
  };

  const selectSession = (session: ActiveSession) => {
    const project = projects.projects.find(
      (p) => p.path === session.info.projectPath,
    );
    if (project) setProjectId(project.id);
    launcher.select(session.info.id);
    setSidebarOpen(false);
  };
  const requestClose = (session: ActiveSession) => {
    closeTriggerFocus.current = document.activeElement as HTMLElement | null;
    if (session.running) setCloseConfirmation(session);
    else void launcher.close(session.info.id);
  };
  const selectProject = (project: Project) => {
    setProjectId(project.id);
    const recent = launcher.sessions
      .filter((s) => s.info.projectPath === project.path)
      .slice(-1)[0];
    if (recent) selectSession(recent);
    else launcher.showLauncher();
  };
  const sessionActivities = useMemo(() => {
    const activities: Record<string, SessionActivity> = {};
    for (const s of launcher.sessions) {
      activities[s.info.id] = activity.getActivity(s);
    }
    return activities;
  }, [launcher.sessions, activity.getActivity]);

  const daemonOnline =
    !projects.error &&
    !tools.error &&
    !launcher.startError &&
    unknownCount === 0;
  const activeSpaceMeta =
    APP_SPACES.find((space) => space.id === activeSpace) ?? APP_SPACES[1];
  const breadcrumb =
    activeSpace === "threads"
      ? [
          activeSpaceMeta.label,
          currentSession?.label ?? selectedProject?.name ?? "新建会话",
        ]
      : [activeSpaceMeta.label, activeSpaceMeta.description];
  const branchLabel = worktreeTarget?.branch ?? null;

  function reconnectRuntime() {
    setTaskNotice("正在重新连接 Runtime…");
    void Promise.all([
      tools.refresh(),
      projects.refresh(),
      launcher.reconcile(),
      reloadHistory(),
    ]).then(() => {
      setTaskNotice("已重新检查 Runtime 与会话状态。");
    });
  }

  function openManualHandoff(sessionId: string) {
    if (handoffDraft || closeConfirmation) return;
    const source = launcher.sessions.find(
      (session) => session.info.id === sessionId,
    );
    if (!source) return;
    const error = manualHandoffSourceError(source, {
      closingSource: launcher.closingId === source.info.id,
    });
    if (error) {
      setTaskNotice(error);
      return;
    }
    setHandoffSourceId(source.info.id);
  }

  function confirmManualHandoff(targetSessionId: string, text: string) {
    const source = launcher.sessions.find(
      (session) => session.info.id === handoffSourceId,
    );
    const target = launcher.sessions.find(
      (session) => session.info.id === targetSessionId,
    );
    if (!source || !target) {
      setTaskNotice("来源或目标会话已不存在，未放入草稿");
      return;
    }
    const targetError = manualHandoffTargetError(source, target, {
      closingSource: launcher.closingId === source.info.id,
      closingTarget: launcher.closingId === target.info.id,
    });
    if (targetError) {
      setTaskNotice(targetError);
      return;
    }
    const textError = manualHandoffTextError(text);
    if (textError) {
      setTaskNotice(textError);
      return;
    }
    let settled = false;
    const request: ManualHandoffDraftRequest = {
      id: `manual-handoff-${++handoffSequence.current}`,
      sourceSessionId: source.info.id,
      sourceProjectPath: source.info.projectPath,
      targetSessionId: target.info.id,
      targetProjectPath: target.info.projectPath,
      text,
      validate: () => {
        if (
          activeSpaceRef.current !== "threads" ||
          closeConfirmationRef.current !== null
        ) {
          return false;
        }
        const currentSource = sessionsRef.current.find(
          (session) => session.info.id === request.sourceSessionId,
        );
        const currentTarget = sessionsRef.current.find(
          (session) => session.info.id === request.targetSessionId,
        );
        if (!currentSource || !currentTarget) return false;
        return (
          manualHandoffTargetError(currentSource, currentTarget, {
            closingSource: closingIdRef.current === currentSource.info.id,
            closingTarget: closingIdRef.current === currentTarget.info.id,
          }) === null
        );
      },
      complete: (inserted) => {
        if (settled) return;
        settled = true;
        setHandoffDraft((pending) =>
          pending === request ? undefined : pending,
        );
        setTaskNotice(
          inserted
            ? `已把交接说明放入“${target.label}”草稿，请核对后手动发送。`
            : "交接说明未放入目标草稿：目标会话状态、切换或就绪状态已变化。",
        );
      },
    };
    setHandoffSourceId(null);
    launcher.select(target.info.id);
    setHandoffDraft(request);
  }

  const commandHandlers = useRef({
    selectTheme,
    handleCheckUpdate,
    openRemoteDrawer,
  });
  commandHandlers.current = {
    selectTheme,
    handleCheckUpdate,
    openRemoteDrawer,
  };
  const shellCommands: ShellCommand[] = useMemo(
    () => [
      ...APP_SPACES.map((space) => ({
        id: `space-${space.id}`,
        label: `${space.label} · ${space.description}`,
        detail: "切换一级空间",
        keywords: "空间 导航",
        run: () => {
          setActiveSpace(space.id);
          if (narrowLayout) setSidebarOpen(false);
        },
      })),
      ...THEMES.map((theme) => ({
        id: `theme-${theme.id}`,
        label: `主题 · ${theme.name}`,
        detail: theme.description,
        keywords: "皮肤 外观",
        run: () => commandHandlers.current.selectTheme(theme.id),
      })),
      {
        id: "runtime-inspector",
        label: "运行态 Inspector · Worker 槽位与 Provider 限流",
        detail: "查看活跃 Worker、429/配额退避倒计时",
        keywords: "runtime status worker 429 quota 遥测 运行态",
        run: () => {
          closeAllRightPanels();
          setRuntimeInspectorOpen(true);
        },
      },
      {
        id: "external-sessions",
        label: "外部会话 · 发现与受控恢复",
        detail:
          "只读查看外部进程与历史；仅显式确认后才新开 AgentTerm 受管会话",
        keywords: "external session claude codex 外部 会话 只读 发现 恢复",
        run: () => setExternalSessionsOpen(true),
      },
      {
        id: "ask-orchestrator",
        label: "编排助手 · 自然语言派发或插话",
        detail: "解析为结构化任务派发，或对活跃 Run 安全插话",
        keywords: "orchestrator 编排 插话 派发 ask",
        run: () => setAskOrchestratorOpen(true),
      },
      {
        id: "remote-pairing",
        label: "远程配对",
        detail: "打开远程 Host 与移动配对",
        keywords: "host 手机",
        run: () => commandHandlers.current.openRemoteDrawer(),
      },
      {
        id: "check-update",
        label: "检查更新",
        detail: "查询当前版本与可用更新",
        keywords: "升级 version",
        run: () => void commandHandlers.current.handleCheckUpdate(),
      },
    ],
    [narrowLayout, closeAllRightPanels],
  );

  return (
    <AppShell
      activeSpace={activeSpace}
      onSpaceChange={(space) => {
        setActiveSpace(space);
        if (narrowLayout) setSidebarOpen(false);
      }}
      sidebar={
        <WorkspaceSidebar
          projects={projects.projects}
          projectsLoading={projects.loading}
          projectsError={projects.error}
          pendingRemoval={projects.pendingRemoval}
          selectedProject={selectedProject}
          projectBusy={projectBusy}
          sessions={launcher.sessions}
          activeSessionId={launcher.activeId}
          sessionActivities={sessionActivities}
          launcherBusy={launcher.busy}
          launcherStarting={launcher.starting}
          daemonOnline={daemonOnline}
          tools={tools.tools}
          toolsLoading={tools.loading}
          toolsError={tools.error}
          runningCount={runningCount}
          unknownCount={unknownCount}
          detailsRef={projectDetailsRef}
          onAddProject={() => void projects.add()}
          onShowLauncher={launcher.showLauncher}
          onSelectProject={selectProject}
          onSelectSession={selectSession}
          onRefreshRuntime={() => {
            void tools.refresh();
            void launcher.reconcile();
          }}
          onOpenExternalSessions={() => setExternalSessionsOpen(true)}
          onRequestRemove={(projectId) => projects.requestRemove(projectId)}
          onCancelRemove={projects.cancelRemove}
          onConfirmRemove={() => void projects.confirmRemove()}
        />
      }
      sidebarCollapsed={sidebarCollapsed}
      sidebarOpen={sidebarOpen}
      narrowSidebar={narrowLayout}
      onToggleSidebar={toggleSidebar}
      onCloseSidebar={() => setSidebarOpen(false)}
      breadcrumb={breadcrumb}
      branchLabel={branchLabel}
      rightDrawer={
        hasSidePanel ? (
          <RightDrawer
            filesOpen={filesOpen}
            filesProject={fileProject ?? null}
            remoteOpen={remoteOpen}
            worktreeOpen={worktreeOpen}
            worktreeProject={worktreeProject ?? null}
            worktreeSession={worktreeSession}
            worktreeTarget={worktreeTarget}
            tools={tools.tools}
            onStartHandoff={(tool, mode, worktreeId, sourceSessionId) =>
              worktreeSession
                ? launcher.startHandoff(
                    worktreeProject!,
                    tool,
                    worktreeId,
                    mode,
                    sourceSessionId,
                  )
                : Promise.resolve(false)
            }
            onNotice={setTaskNotice}
            onCloseFiles={() => setFilesOpen(false)}
            onCloseRemote={() => setRemoteOpen(false)}
            onCloseWorktree={closeWorktreeReview}
            onReferenceFile={
              activeSpace === "threads" &&
              currentSession?.running &&
              !currentSession.statusUnknown &&
              !launcher.closingId &&
              !closeConfirmation &&
              !fileReference &&
              fileProject?.path === currentSession.info.projectPath
                ? (relativePath) => {
                    let completed = false;
                    const request: FileReferenceRequest = {
                      sessionId: currentSession.info.id,
                      projectPath: currentSession.info.projectPath,
                      relativePath,
                      complete: (inserted) => {
                        if (completed) return;
                        completed = true;
                        setFileReference((pending) =>
                          pending === request ? undefined : pending,
                        );
                        setTaskNotice(
                          inserted
                            ? "已放入当前 Agent 输入区"
                            : "当前 Agent 暂不可接收文件引用，请在输入就绪后重试",
                        );
                      },
                    };
                    setFileReference(request);
                  }
                : undefined
            }
          />
        ) : null
      }
      secondaryPanel={<BotCommsPanel focusRun={workflowFocus} />}
      rightDrawerOpen={hasSidePanel || botCommsOpen || runtimeInspectorOpen}
      onToggleRightDrawer={toggleRightDrawer}
      onCloseRightDrawer={closeAllRightPanels}
      runtimeStatus={runtimeStatus.status}
      runtimeError={runtimeStatus.error}
      runtimeInspectorOpen={runtimeInspectorOpen}
      onOpenRuntimeInspector={() => {
        if (runtimeInspectorOpen) {
          setRuntimeInspectorOpen(false);
          return;
        }
        closeAllRightPanels();
        setRuntimeInspectorOpen(true);
      }}
      inspector={
        <RuntimeInspector
          showResources={runtimeInspectorOpen}
          status={runtimeStatus.status}
          error={runtimeStatus.error}
          refresh={runtimeStatus.refresh}
          onClose={() => setRuntimeInspectorOpen(false)}
        />
      }
      askOrchestratorOpen={askOrchestratorOpen}
      onOpenAskOrchestrator={() => setAskOrchestratorOpen(true)}
      onCloseAskOrchestrator={() => setAskOrchestratorOpen(false)}
      askOrchestrator={
        askOrchestratorOpen ? (
          <AskOrchestrator
            projects={projects.projects.map((project) => ({
              id: project.id,
              name: project.name,
            }))}
            onClose={() => setAskOrchestratorOpen(false)}
            onNotice={(text) => setTaskNotice(text)}
            onOpenBoard={(taskId) => {
              closeAllRightPanels();
              setAskOrchestratorOpen(false);
              setBoardTaskId(taskId);
              setActiveSpace("board");
            }}
          />
        ) : null
      }
      activeSessions={runningCount}
      daemonOnline={daemonOnline}
      daemonCompatibilityIssues={daemonCompatibilityIssues}
      onReconnect={reconnectRuntime}
      themeId={themeId}
      onThemeChange={selectTheme}
      onOpenRemote={openRemoteDrawer}
      onCheckUpdate={() => void handleCheckUpdate()}
      preparedUpdateVersion={preparedUpdate?.latestVersion ?? null}
      onInstallPrepared={() => void triggerPreparedInstall()}
      onManageProjects={() => {
        if (narrowLayout) setSidebarOpen(true);
        setSidebarCollapsed(false);
        window.requestAnimationFrame(() => {
          if (projectDetailsRef.current) projectDetailsRef.current.open = true;
        });
      }}
      commands={shellCommands}
      sidebarWidth={sidebarWidth}
      onSidebarWidthChange={setSidebarWidth}
      sideWidth={sideWidth}
      onSideWidthChange={setSideWidth}
    >
      {activeSpace === "threads" ? (
        <section className="workspace-main" aria-label="Agent 会话工作区">
          {launcher.sessions.length ? (
            <SessionTabStrip
              sessions={launcher.sessions}
              activeId={launcher.activeId}
              sessionActivities={sessionActivities}
              launcherStarting={launcher.starting}
              onSelectSession={selectSession}
              onRequestClose={requestClose}
              onShowLauncher={launcher.showLauncher}
            />
          ) : null}
          {updateRecovery.error || updateRecovery.recovery ? (
            <UpdateRecoveryBanner
              error={updateRecovery.error}
              recovery={updateRecovery.recovery}
              restoringUpdates={restoringUpdates}
              launcherBusy={launcher.busy}
              toolsLoading={tools.loading}
              tools={tools.tools}
              onRetry={() => void updateRecovery.reload()}
              onDismiss={() => void updateRecovery.dismiss()}
              onRestoreAll={() => void restoreAllSessions()}
              onRestoreOne={(item, resume) =>
                void restoreOneSession(item, resume)
              }
              onOpenBoard={() => {
                closeAllRightPanels();
                setActiveSpace("board");
              }}
              onOpenAuto={() => {
                closeAllRightPanels();
                setActiveSpace("auto");
              }}
            />
          ) : null}
          {closeConfirmation ? (
            <CloseSessionDialog
              session={closeConfirmation}
              launcherBusy={launcher.busy}
              onContinue={() => setCloseConfirmation(null)}
              onConfirm={() => {
                const target = closeConfirmation;
                setCloseConfirmation(null);
                void launcher.close(target.info.id);
              }}
            />
          ) : null}
          {handoffSource && !closeConfirmation ? (
            <ManualHandoffDialog
              key={handoffSource.info.id}
              source={handoffSource}
              sessions={launcher.sessions}
              closingId={launcher.closingId}
              onCancel={() => setHandoffSourceId(null)}
              onConfirm={confirmManualHandoff}
            />
          ) : null}
          <SessionWorkspace
            sessions={launcher.sessions}
            activities={sessionActivities}
            themeId={themeId}
            paneIds={launcher.paneIds}
            activeId={launcher.activeId}
            focusRequest={launcher.focusRequest}
            closingId={launcher.closingId}
            onFocus={(id) => {
              const session = launcher.sessions.find((s) => s.info.id === id);
              const project = projects.projects.find(
                (p) => p.path === session?.info.projectPath,
              );
              if (project) setProjectId(project.id);
              launcher.focus(id);
            }}
            onClose={(id) => void launcher.close(id)}
            onExit={launcher.handleExit}
            onConnection={launcher.handleConnection}
            onRename={launcher.rename}
            onPromptLine={(id, line) => void launcher.autoName(id, line)}
            onOutputActivity={activity.reportOutput}
            onUserInput={activity.reportInput}
            fileReference={closeConfirmation ? undefined : fileReference}
            onOpenHandoff={closeConfirmation ? undefined : openManualHandoff}
            handoffDraft={closeConfirmation ? undefined : handoffDraft}
            filesOpen={filesOpen && !!fileProject}
            filesDisabled={!fileProject}
            onToggleFiles={toggleProjectFiles}
            worktreeOpen={worktreeOpen}
            worktreeDisabled={!fileProject}
            onToggleWorktree={() => {
              if (worktreeOpen) {
                closeWorktreeReview();
                return;
              }
              setWorktreeTarget(null);
              setWorktreeReturnsToBoard(false);
              setWorktreeOpen(true);
              setRemoteOpen(false);
              setFilesOpen(false);
              setRuntimeInspectorOpen(false);
            }}
            splitActive={launcher.paneIds.length === 2}
            canSplit={Boolean(currentSession) && launcher.sessions.length >= 2}
            onToggleSplit={() =>
              launcher.paneIds.length === 2
                ? launcher.single()
                : launcher.split()
            }
          />
          {!currentSession ? (
            <WorkspaceStartView
              startError={launcher.startError}
              toolError={tools.error}
              selectedProject={selectedProject}
              selectedTool={selectedTool}
              tools={tools.tools}
              toolsLoading={tools.loading}
              launcherBusy={launcher.busy}
              projectBusy={projectBusy}
              historyError={history.error}
              historyLoading={history.loading}
              recentHistory={recentHistory}
              closedHistoryCount={closedHistory.length}
              historyExpanded={historyExpanded}
              filesOpen={filesOpen}
              onToggleFiles={toggleProjectFiles}
              onSelectTool={setToolId}
              onStartSession={(project, tool, modelOverride) =>
                void launcher.start(
                  project,
                  tool,
                  modelOverride ? { modelOverride } : undefined,
                )
              }
              onAddProject={() => void projects.add()}
              onToggleHistory={() => setHistoryExpanded((open) => !open)}
              onReloadHistory={() => void history.reload()}
              onOpenHistory={openHistoryRecord}
            />
          ) : null}
        </section>
      ) : null}
      {activeSpace === "board" ? (
        <section
          className="at-space board-space"
          aria-labelledby="board-space-title"
        >
          <div className="at-space-heading">
            <div>
              <span className="at-kicker">Multi-worktree control</span>
              <h1 id="board-space-title">看板</h1>
            </div>
          </div>
          <TaskWorkbench
            projects={projects.projects}
            projectBusy={projects.busy || projects.loading}
            projectError={projects.error}
            draft={draft}
            onDraftChange={setDraft}
            onAddProject={projects.add}
            onRefreshProjects={projects.refresh}
            currentSession={
              currentSession?.running ? currentSession.info : null
            }
            initialBoardTaskId={boardTaskId}
            boardExpanded
            onBoardTaskSelected={setBoardTaskId}
            onOpenWorktreeReview={openWorktreeReview}
          />
        </section>
      ) : null}
      {activeSpace === "workflow" ? (
        <WorkflowWorkspace
          onOpenWorktreeReview={openWorktreeReview}
          focusRun={workflowFocus}
        />
      ) : null}
      {activeSpace === "inbox" ? (
        <InboxWorkspace onOpenWorkflow={openWorkflowSpace} />
      ) : null}
      {activeSpace === "auto" ? (
        <AutoWorkspace
          projects={projects.projects}
          onOpenRun={openAutoWorkflowRun}
          onOpenTask={openBoardTask}
        />
      ) : null}
      {taskNotice || updateNotice ? (
        <WorkspaceNotices
          updateNotice={updateNotice}
          taskNotice={taskNotice}
          preparedUpdate={preparedUpdate}
          onDismissUpdate={() => setUpdateNotice(null)}
          onDismissTaskNotice={() => setTaskNotice(null)}
          onDownloadUpdateOnly={(status) =>
            void handleDownloadUpdateOnly(status)
          }
          onInstallUpdate={(status, allowStopActive) =>
            void handleInstallUpdate(status, allowStopActive)
          }
        />
      ) : null}
      {externalSessionsOpen ? (
        <ExternalSessionsDialog
          onClose={() => setExternalSessionsOpen(false)}
          projects={projects.projects}
          tools={tools.tools}
          onResumeExternalHistory={async (
            project,
            tool,
            cliSessionId,
            externalHistoryRevision,
          ) => {
            const started = await launcher.start(project, tool, {
              resume: true,
              cliSessionId,
              externalHistoryRevision,
            });
            if (started === null) {
              return false;
            }
            setActiveSpace("threads");
            setProjectId(project.id);
            setExternalSessionsOpen(false);
            return true;
          }}
        />
      ) : null}
    </AppShell>
  );
}

export default function App() {
  const mobile =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("mobile") === "1";
  const remote =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("remote") === "1";
  return mobile ? <MobileApp /> : remote ? <RemoteApp /> : <DesktopApp />;
}
