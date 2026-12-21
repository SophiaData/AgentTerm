import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PRODUCT_NAME } from "./meta";
import { loadStoredLayout, saveStoredLayout } from "./layout";
import {
  THEMES,
  applyDocumentTheme,
  loadStoredTheme,
  saveStoredTheme,
  type ThemeId,
} from "./theme";
import TaskWorkbench from "./TaskWorkbench";
import type { WorktreeReviewRequest } from "./worktree/types";
import { displayPath } from "./projects/displayPath";
import { useProjects } from "./projects/useProjects";
import SessionWorkspace from "./terminal/SessionWorkspace";
import {
  projectFromRecord,
  recentClosedHistory,
} from "./terminal/sessionHistory";
import { useLauncher, type ActiveSession } from "./terminal/useLauncher";
import { agentBadgeLabel, type SessionHistoryRecord } from "./terminal/types";
import {
  activityLabel,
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
import { useDaemonCompatibilityIssues } from "./shared/useDaemonCompatibilityIssues";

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
  const [sidebarWidth, setSidebarWidth] = useState(228);
  const [sideWidth, setSideWidth] = useState(420);
  const [themeId, setThemeId] = useState<ThemeId>(() => loadStoredTheme());
  const [closeConfirmation, setCloseConfirmation] =
    useState<ActiveSession | null>(null);
  const [taskNotice, setTaskNotice] = useState<string | null>(null);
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
  const reloadHistory = history.reload;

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
    const media = window.matchMedia("(max-width: 900px)");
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
  const sessionActivities: Record<string, SessionActivity> = {};
  for (const s of launcher.sessions) {
    sessionActivities[s.info.id] = activity.getActivity(s);
  }
  const sessionLink = (session: ActiveSession) => {
    const state = sessionActivities[session.info.id] ?? "idle";
    const dotClass = session.statusUnknown
      ? " is-unknown"
      : !session.running
        ? ""
        : state === "working"
          ? " is-working"
          : " is-running";
    return (
      <button
        type="button"
        key={session.info.id}
        className="workspace-session-link"
        aria-current={
          launcher.activeId === session.info.id ? "true" : undefined
        }
        onClick={() => selectSession(session)}
        title={displayPath(session.info.projectPath)}
      >
        <span className={`session-dot${dotClass}`} aria-hidden="true" />
        <span
          className="session-agent-tag"
          data-agent={session.info.toolId}
          title={session.info.toolName}
        >
          {agentBadgeLabel(session.info.toolId, session.info.toolName)}
        </span>
        <span className="workspace-session-label">{session.label}</span>
        <small>
          {activityLabel(state, session.running, session.statusUnknown)}
        </small>
      </button>
    );
  };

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

  const shellCommands: ShellCommand[] = [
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
      run: () => selectTheme(theme.id),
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
      id: "ask-orchestrator",
      label: "Ask Orchestrator · 自然语言派发或插话",
      detail: "解析为结构化任务派发，或对活跃 Run 安全插话",
      keywords: "orchestrator 编排 插话 派发 ask",
      run: () => setAskOrchestratorOpen(true),
    },
    {
      id: "remote-pairing",
      label: "远程配对",
      detail: "打开远程 Host 与移动配对",
      keywords: "host 手机",
      run: openRemoteDrawer,
    },
    {
      id: "check-update",
      label: "检查更新",
      detail: "查询当前版本与可用更新",
      keywords: "升级 version",
      run: () => void handleCheckUpdate(),
    },
  ];

  return (
    <AppShell
      activeSpace={activeSpace}
      onSpaceChange={(space) => {
        setActiveSpace(space);
        if (narrowLayout) setSidebarOpen(false);
      }}
      sidebar={
        <div
          className="workspace-sidebar at-context-sidebar"
          aria-label="项目与会话"
        >
          <div className="workspace-brand at-context-brand">
            <span className="at-kicker">Context</span>
            <strong>{PRODUCT_NAME}</strong>
            <span className="workspace-local">本地</span>
          </div>
          <div className="sidebar-heading">
            <h2>项目</h2>
            <button
              type="button"
              className="sidebar-icon-button"
              aria-label="添加项目"
              title="添加已有项目目录"
              disabled={projectBusy}
              onClick={() => void projects.add()}
            >
              ＋
            </button>
          </div>
          <button
            type="button"
            className="workspace-new-session"
            onClick={launcher.showLauncher}
            disabled={launcher.starting}
          >
            ＋ 新建会话
          </button>
          {projects.loading ? (
            <p className="sidebar-message">正在读取项目…</p>
          ) : null}
          {projects.error ? (
            <p className="sidebar-error" role="alert">
              {projects.error}
            </p>
          ) : null}
          <ul className="workspace-projects">
            {projects.projects.map((project) => (
              <li key={project.id}>
                <button
                  type="button"
                  className="workspace-project"
                  aria-current={
                    selectedProject?.id === project.id ? "true" : undefined
                  }
                  title={displayPath(project.path)}
                  onClick={() => {
                    setProjectId(project.id);
                    const recent = launcher.sessions
                      .filter((s) => s.info.projectPath === project.path)
                      .slice(-1)[0];
                    if (recent) selectSession(recent);
                    else launcher.showLauncher();
                  }}
                >
                  <span aria-hidden="true">▱</span>
                  <span>{project.name}</span>
                </button>
                {launcher.sessions
                  .filter((s) => s.info.projectPath === project.path)
                  .map(sessionLink)}
              </li>
            ))}
          </ul>
          {!projects.loading && !projects.projects.length ? (
            <p className="sidebar-message">
              添加已有目录，在项目里打开 Agent 会话。
            </p>
          ) : null}
          {launcher.sessions.some(
            (s) =>
              !projects.projects.some((p) => p.path === s.info.projectPath),
          ) ? (
            <div className="sidebar-current-session">
              <h2>其他已打开会话</h2>
              {launcher.sessions
                .filter(
                  (s) =>
                    !projects.projects.some(
                      (p) => p.path === s.info.projectPath,
                    ),
                )
                .map(sessionLink)}
            </div>
          ) : null}
          <section className="at-runtime-health" aria-label="Runtime 健康">
            <div className="at-runtime-health-row">
              <span
                className="at-runtime-dot"
                data-online={daemonOnline}
                aria-hidden="true"
              />
              <strong>Runtime</strong>
              <span>
                {tools.loading
                  ? "检测中"
                  : `${tools.tools.filter((tool) => tool.state.kind === "installed").length}/${tools.tools.length} CLI 就绪`}
              </span>
              <button
                type="button"
                className="at-icon-button"
                aria-label="重新检测 Runtime 与 CLI 工具"
                disabled={tools.loading || launcher.busy}
                onClick={() => {
                  void tools.refresh();
                  void launcher.reconcile();
                }}
              >
                ↻
              </button>
            </div>
            {tools.error ? (
              <div className="sidebar-inline-error" role="alert">
                <p>{tools.error}</p>
              </div>
            ) : null}
          </section>
          <div className="sidebar-bottom">
            {projects.projects.length ? (
              <details className="sidebar-details">
                <summary>项目管理（{projects.projects.length}）</summary>
                <ul className="sidebar-project-settings-list">
                  {projects.projects.map((project) => {
                    const isCurrent = selectedProject?.id === project.id;
                    const hasSessions = launcher.sessions.some(
                      (s) => s.info.projectPath === project.path,
                    );
                    const removingThis =
                      projects.pendingRemoval?.id === project.id;
                    return (
                      <li
                        key={project.id}
                        className={`sidebar-project-setting-item${isCurrent ? " is-current" : ""}`}
                      >
                        <div className="sidebar-project-setting-head">
                          <strong>{project.name}</strong>
                          {isCurrent ? (
                            <span className="sidebar-current-badge">当前</span>
                          ) : null}
                        </div>
                        <p title={displayPath(project.path)}>
                          {displayPath(project.path)}
                        </p>
                        {removingThis ? (
                          <div className="sidebar-removal">
                            <p>
                              移除“{project.name}”的列表记录，项目文件保留。
                            </p>
                            <button
                              type="button"
                              className="ghost-button"
                              disabled={projectBusy}
                              onClick={projects.cancelRemove}
                            >
                              取消
                            </button>
                            <button
                              type="button"
                              className="danger-button"
                              disabled={projectBusy}
                              onClick={() => void projects.confirmRemove()}
                            >
                              确认移除
                            </button>
                          </div>
                        ) : (
                          <button
                            type="button"
                            className="ghost-button"
                            disabled={projectBusy || hasSessions}
                            title={
                              hasSessions
                                ? "请先关闭该项目的已打开会话"
                                : undefined
                            }
                            onClick={() => projects.requestRemove(project.id)}
                          >
                            移除项目记录
                          </button>
                        )}
                      </li>
                    );
                  })}
                </ul>
              </details>
            ) : null}
            <p className="workspace-note">
              {launcher.sessions.length
                ? `${launcher.sessions.length} 个会话 · ${runningCount} 个进程运行中${unknownCount ? ` · ${unknownCount} 个状态未知` : ""}`
                : "本机 CLI 会话工作区"}
            </p>
          </div>
        </div>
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
          document
            .querySelector<HTMLDetailsElement>(".sidebar-details")
            ?.setAttribute("open", "");
        });
      }}
      commands={shellCommands}
    >
      {activeSpace === "threads" ? (
        <section className="workspace-main" aria-label="Agent 会话工作区">
          <div className="threads-toolbar" aria-label="当前会话工具">
            <button
              type="button"
              className="at-subtle-button"
              disabled={!fileProject}
              aria-pressed={filesOpen && !!fileProject}
              onClick={() => {
                const opening = !(filesOpen && !!fileProject);
                setFilesOpen(opening);
                setWorktreeOpen(false);
                setWorktreeTarget(null);
                setWorktreeReturnsToBoard(false);
                setRemoteOpen(false);
              }}
            >
              文件
            </button>
            <button
              type="button"
              className="at-subtle-button"
              aria-pressed={launcher.paneIds.length === 2}
              disabled={!currentSession || launcher.sessions.length < 2}
              onClick={() =>
                launcher.paneIds.length === 2
                  ? launcher.single()
                  : launcher.split()
              }
            >
              {launcher.paneIds.length === 2 ? "返回单屏" : "分屏查看"}
            </button>
            <button
              type="button"
              className="at-subtle-button"
              aria-pressed={worktreeOpen}
              disabled={!fileProject}
              onClick={() => {
                if (worktreeOpen) {
                  closeWorktreeReview();
                  return;
                }
                setWorktreeTarget(null);
                setWorktreeReturnsToBoard(false);
                setWorktreeOpen(true);
                setRemoteOpen(false);
                setFilesOpen(false);
              }}
            >
              Worktree Diff
            </button>
          </div>
          {launcher.sessions.length ? (
            <div
              className="workspace-tabs"
              role="tablist"
              aria-label="已打开的会话"
            >
              {launcher.sessions.map((session) => (
                <div className="workspace-tab-item" key={session.info.id}>
                  <button
                    type="button"
                    role="tab"
                    id={`tab-${session.info.id}`}
                    aria-controls={`pane-${session.info.id}`}
                    aria-selected={launcher.activeId === session.info.id}
                    tabIndex={
                      launcher.activeId === session.info.id ||
                      (!launcher.activeId && launcher.sessions[0] === session)
                        ? 0
                        : -1
                    }
                    className={`workspace-tab${
                      session.running &&
                      !session.statusUnknown &&
                      sessionActivities[session.info.id] === "working"
                        ? " is-working"
                        : ""
                    }`}
                    title={displayPath(session.info.projectPath)}
                    onClick={() => selectSession(session)}
                    onKeyDown={(event) => {
                      if (["Delete", "Backspace"].includes(event.key)) {
                        event.preventDefault();
                        requestClose(session);
                        return;
                      }
                      const keys = ["ArrowLeft", "ArrowRight", "Home", "End"];
                      if (!keys.includes(event.key)) return;
                      event.preventDefault();
                      const tabs = Array.from(
                        event.currentTarget.parentElement?.parentElement?.querySelectorAll<HTMLButtonElement>(
                          '[role="tab"]',
                        ) ?? [],
                      );
                      const index = tabs.indexOf(event.currentTarget);
                      const next =
                        event.key === "Home"
                          ? 0
                          : event.key === "End"
                            ? tabs.length - 1
                            : (index +
                                (event.key === "ArrowRight" ? 1 : -1) +
                                tabs.length) %
                              tabs.length;
                      tabs[next]?.focus();
                    }}
                  >
                    <span
                      className={`session-dot${
                        session.statusUnknown
                          ? " is-unknown"
                          : !session.running
                            ? ""
                            : sessionActivities[session.info.id] === "working"
                              ? " is-working"
                              : " is-running"
                      }`}
                      aria-hidden="true"
                    />
                    <span
                      className="session-agent-tag"
                      data-agent={session.info.toolId}
                      title={session.info.toolName}
                    >
                      {agentBadgeLabel(
                        session.info.toolId,
                        session.info.toolName,
                      )}
                    </span>
                    <span className="workspace-tab-label">{session.label}</span>
                    {session.running &&
                    !session.statusUnknown &&
                    sessionActivities[session.info.id] === "working" ? (
                      <span className="workspace-tab-state is-working">
                        输出中
                      </span>
                    ) : null}
                  </button>
                  <button
                    type="button"
                    className="workspace-tab-close"
                    aria-label={`关闭 ${session.label}`}
                    onClick={() => requestClose(session)}
                  >
                    ×
                  </button>
                </div>
              ))}
              <button
                type="button"
                className="workspace-tab-add"
                aria-label="新建会话"
                onClick={launcher.showLauncher}
                disabled={launcher.starting}
              >
                ＋
              </button>
            </div>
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
            <div
              className="workspace-close-confirmation"
              role="alertdialog"
              aria-modal="true"
              aria-label="确认结束运行中的会话"
            >
              <span>
                “{closeConfirmation.label}”仍在
                {closeConfirmation.statusUnknown
                  ? "后台运行，当前连接状态未知"
                  : "运行"}
                。结束会停止这个 CLI，尚未提交的输入可能丢失。
              </span>
              <button
                type="button"
                className="ghost-button"
                autoFocus
                disabled={launcher.busy}
                onClick={() => setCloseConfirmation(null)}
              >
                继续使用
              </button>
              <button
                type="button"
                className="danger-button"
                disabled={launcher.busy}
                onClick={() => {
                  const target = closeConfirmation;
                  setCloseConfirmation(null);
                  void launcher.close(target.info.id);
                }}
              >
                确认结束
              </button>
            </div>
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
              onSelectTool={setToolId}
              onStartSession={(project, tool) =>
                void launcher.start(project, tool)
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
              <h1 id="board-space-title">Board</h1>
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
