import { displayPath } from "./projects/displayPath";
import { agentBadgeLabel } from "./terminal/types";
import type { ActiveSession } from "./terminal/useLauncher";
import type { SessionActivity } from "./terminal/useSessionActivity";

type SessionTabStripProps = {
  sessions: ActiveSession[];
  activeId: string | null;
  sessionActivities: Record<string, SessionActivity>;
  launcherStarting: boolean;
  onSelectSession: (session: ActiveSession) => void;
  onRequestClose: (session: ActiveSession) => void;
  onShowLauncher: () => void;
};

/** Open-session tabs with their keyboard navigation and close/new actions. */
export default function SessionTabStrip({
  sessions,
  activeId,
  sessionActivities,
  launcherStarting,
  onSelectSession,
  onRequestClose,
  onShowLauncher,
}: SessionTabStripProps) {
  return (
    <div className="workspace-tabs" role="tablist" aria-label="已打开的会话">
      {sessions.map((session) => (
        <div className="workspace-tab-item" key={session.info.id}>
          <button
            type="button"
            role="tab"
            id={`tab-${session.info.id}`}
            aria-controls={`pane-${session.info.id}`}
            aria-selected={activeId === session.info.id}
            tabIndex={
              activeId === session.info.id ||
              (!activeId && sessions[0] === session)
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
            onClick={() => onSelectSession(session)}
            onKeyDown={(event) => {
              if (
                (event.ctrlKey || event.metaKey) &&
                !event.altKey &&
                event.key.toLowerCase() === "w"
              ) {
                event.preventDefault();
                onRequestClose(session);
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
              {agentBadgeLabel(session.info.toolId, session.info.toolName)}
            </span>
            <span className="workspace-tab-label">{session.label}</span>
            {session.running &&
            !session.statusUnknown &&
            sessionActivities[session.info.id] === "working" ? (
              <span className="workspace-tab-state is-working">输出中</span>
            ) : null}
          </button>
          <button
            type="button"
            className="workspace-tab-close"
            aria-label={`关闭 ${session.label}`}
            onClick={() => onRequestClose(session)}
          >
            ×
          </button>
        </div>
      ))}
      <button
        type="button"
        className="workspace-tab-add"
        aria-label="新建会话"
        onClick={onShowLauncher}
        disabled={launcherStarting}
      >
        ＋
      </button>
    </div>
  );
}
