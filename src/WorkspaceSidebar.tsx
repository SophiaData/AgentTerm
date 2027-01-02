import type { RefObject } from "react";
import { PRODUCT_NAME } from "./meta";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import { agentBadgeLabel } from "./terminal/types";
import type { ActiveSession } from "./terminal/useLauncher";
import {
  activityLabel,
  type SessionActivity,
} from "./terminal/useSessionActivity";
import type { ToolStatus } from "./tools/types";

type WorkspaceSidebarProps = {
  projects: Project[];
  projectsLoading: boolean;
  projectsError: string | null;
  pendingRemoval: Project | null;
  selectedProject: Project | undefined;
  projectBusy: boolean;
  sessions: ActiveSession[];
  activeSessionId: string | null;
  sessionActivities: Record<string, SessionActivity>;
  launcherBusy: boolean;
  launcherStarting: boolean;
  daemonOnline: boolean;
  tools: ToolStatus[];
  toolsLoading: boolean;
  toolsError: string | null;
  runningCount: number;
  unknownCount: number;
  detailsRef: RefObject<HTMLDetailsElement | null>;
  onAddProject: () => void;
  onShowLauncher: () => void;
  onSelectProject: (project: Project) => void;
  onSelectSession: (session: ActiveSession) => void;
  onRefreshRuntime: () => void;
  onOpenExternalSessions: () => void;
  onRequestRemove: (projectId: string) => void;
  onCancelRemove: () => void;
  onConfirmRemove: () => void;
};

/** Project/session navigation, runtime health and project management sidebar. */
export default function WorkspaceSidebar({
  projects,
  projectsLoading,
  projectsError,
  pendingRemoval,
  selectedProject,
  projectBusy,
  sessions,
  activeSessionId,
  sessionActivities,
  launcherBusy,
  launcherStarting,
  daemonOnline,
  tools,
  toolsLoading,
  toolsError,
  runningCount,
  unknownCount,
  detailsRef,
  onAddProject,
  onShowLauncher,
  onSelectProject,
  onSelectSession,
  onRefreshRuntime,
  onOpenExternalSessions,
  onRequestRemove,
  onCancelRemove,
  onConfirmRemove,
}: WorkspaceSidebarProps) {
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
        aria-current={activeSessionId === session.info.id ? "true" : undefined}
        onClick={() => onSelectSession(session)}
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

  return (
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
          onClick={onAddProject}
        >
          ＋
        </button>
      </div>
      <button
        type="button"
        className="workspace-new-session"
        onClick={onShowLauncher}
        disabled={launcherStarting}
      >
        ＋ 新建会话
      </button>
      {projectsLoading ? (
        <p className="sidebar-message">正在读取项目…</p>
      ) : null}
      {projectsError ? (
        <p className="sidebar-error" role="alert">
          {projectsError}
        </p>
      ) : null}
      <ul className="workspace-projects">
        {projects.map((project) => (
          <li key={project.id}>
            <button
              type="button"
              className="workspace-project"
              aria-current={
                selectedProject?.id === project.id ? "true" : undefined
              }
              title={displayPath(project.path)}
              onClick={() => onSelectProject(project)}
            >
              <span aria-hidden="true">▱</span>
              <span>{project.name}</span>
            </button>
            {sessions
              .filter((s) => s.info.projectPath === project.path)
              .map(sessionLink)}
          </li>
        ))}
      </ul>
      {!projectsLoading && !projects.length ? (
        <p className="sidebar-message">
          添加已有目录，在项目里打开 Agent 会话。
        </p>
      ) : null}
      {sessions.some(
        (s) => !projects.some((p) => p.path === s.info.projectPath),
      ) ? (
        <div className="sidebar-current-session">
          <h2>其他已打开会话</h2>
          {sessions
            .filter((s) => !projects.some((p) => p.path === s.info.projectPath))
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
            {toolsLoading
              ? "检测中"
              : `${tools.filter((tool) => tool.state.kind === "installed").length}/${tools.length} CLI 就绪`}
          </span>
          <button
            type="button"
            className="at-icon-button"
            aria-label="重新检测 Runtime 与 CLI 工具"
            disabled={toolsLoading || launcherBusy}
            onClick={onRefreshRuntime}
          >
            ↻
          </button>
        </div>
        {toolsError ? (
          <div className="sidebar-inline-error" role="alert">
            <p>{toolsError}</p>
          </div>
        ) : null}
      </section>
      <button
        type="button"
        className="workspace-external-sessions"
        title="查看本机外部 Claude Code / Codex 进程与历史；只有显式确认后才新开受管会话"
        onClick={onOpenExternalSessions}
      >
        <span>外部会话</span>
        <small>只读发现</small>
      </button>
      <div className="sidebar-bottom">
        {projects.length ? (
          <details className="sidebar-details" ref={detailsRef}>
            <summary>项目管理（{projects.length}）</summary>
            <ul className="sidebar-project-settings-list">
              {projects.map((project) => {
                const isCurrent = selectedProject?.id === project.id;
                const hasSessions = sessions.some(
                  (s) => s.info.projectPath === project.path,
                );
                const removingThis = pendingRemoval?.id === project.id;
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
                        <p>移除“{project.name}”的列表记录，项目文件保留。</p>
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={projectBusy}
                          onClick={onCancelRemove}
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          className="danger-button"
                          disabled={projectBusy}
                          onClick={onConfirmRemove}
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
                          hasSessions ? "请先关闭该项目的已打开会话" : undefined
                        }
                        onClick={() => onRequestRemove(project.id)}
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
          {sessions.length
            ? `${sessions.length} 个会话 · ${runningCount} 个进程运行中${unknownCount ? ` · ${unknownCount} 个状态未知` : ""}`
            : "本机 CLI 会话工作区"}
        </p>
      </div>
    </div>
  );
}
