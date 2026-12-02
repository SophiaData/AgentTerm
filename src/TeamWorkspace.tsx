import { useState } from "react";
import TeamWorkspaceSquads from "./TeamWorkspaceSquads";
import type { ActiveSession } from "./terminal/useLauncher";
import type { Project } from "./projects/types";
import { badgeLabel, detailText, type ToolStatus } from "./tools/types";
import "./TeamWorkspace.css";

type TeamWorkspaceProps = {
  tools: ToolStatus[];
  projects: Project[];
  sessions: ActiveSession[];
  loading: boolean;
  error: string | null;
};

type ViewKind = "agents" | "runtimes" | "squads";
type SessionStateView = {
  label: string;
  tone: "active" | "waiting" | "neutral";
};
const VIEW_LABELS: Record<ViewKind, string> = {
  agents: "智能体",
  runtimes: "运行时",
  squads: "小队",
};

function sessionState(session: ActiveSession): SessionStateView {
  if (session.statusUnknown) return { label: "状态未知", tone: "waiting" };
  return session.running
    ? { label: "运行中", tone: "active" }
    : { label: "已结束", tone: "neutral" };
}

function toolRunState(
  tool: ToolStatus,
  sessions: ActiveSession[],
): SessionStateView {
  if (tool.state.kind !== "installed")
    return { label: badgeLabel(tool.state), tone: "waiting" };
  if (sessions.some((session) => session.running && !session.statusUnknown))
    return { label: "有会话运行中", tone: "active" };
  if (sessions.some((session) => session.statusUnknown))
    return { label: "会话状态未知", tone: "waiting" };
  return { label: "CLI 可用", tone: "neutral" };
}

function StateBadge({ state }: { state: SessionStateView }) {
  return (
    <span className={`team-status team-status-${state.tone}`}>
      <span className="team-dot" aria-hidden="true" />
      {state.label}
    </span>
  );
}

export default function TeamWorkspace({
  tools,
  projects,
  sessions,
  loading,
  error,
}: TeamWorkspaceProps) {
  const [view, setView] = useState<ViewKind>("agents");
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [squadsVisited, setSquadsVisited] = useState(false);
  const projectName = (path: string) =>
    projects.find((project) => project.path === path)?.name ?? path;
  const matches = (...fields: string[]) =>
    fields.some((field) =>
      field.toLowerCase().includes(query.trim().toLowerCase()),
    );
  const sessionsFor = (id: string) =>
    sessions.filter((session) => session.info.toolId === id);
  const agents = tools.filter((tool) =>
    matches(tool.name, tool.id, detailText(tool.state)),
  );
  const runtimes = sessions.filter((session) =>
    matches(
      session.label,
      session.info.toolName,
      session.info.toolId,
      projectName(session.info.projectPath),
    ),
  );
  const agent =
    view === "agents"
      ? agents.find((item) => item.id === selectedId)
      : undefined;
  const runtime =
    view === "runtimes"
      ? runtimes.find((item) => item.info.id === selectedId)
      : undefined;
  const empty = view === "agents" ? agents.length === 0 : runtimes.length === 0;
  const stateCounts = new Map<string, number>();
  for (const session of sessions) {
    const { label } = sessionState(session);
    stateCounts.set(label, (stateCounts.get(label) ?? 0) + 1);
  }

  return (
    <section className="team-workspace" aria-label="团队工作区">
      <aside className="team-workspace-sidebar" aria-label="团队导航">
        <header className="team-workspace-sidebar-header">
          <h1>团队</h1>
        </header>
        <div className="team-view-switch" role="group" aria-label="工作区视图">
          {(Object.keys(VIEW_LABELS) as ViewKind[]).map((kind) => (
            <button
              key={kind}
              type="button"
              aria-pressed={view === kind}
              className={`team-view-tab${view === kind ? " team-view-tab-active" : ""}`}
              onClick={() => {
                if (view === kind) return;
                setView(kind);
                setQuery("");
                setSelectedId(null);
                if (kind === "squads") setSquadsVisited(true);
              }}
            >
              {VIEW_LABELS[kind]}
            </button>
          ))}
        </div>
      </aside>

      <div className="team-workspace-main">
        {squadsVisited && (
          <TeamWorkspaceSquads
            active={view === "squads"}
            tools={tools}
            loadingTools={loading && tools.length === 0}
            toolsError={tools.length === 0 ? error : null}
          />
        )}
        {view !== "squads" && (
          <>
            <header className="team-workspace-header">
              <h2>{view === "agents" ? "本机智能体" : "本机会话"}</h2>
              {view === "runtimes" && sessions.length > 0 && (
                <div
                  className="team-workspace-summary"
                  role="group"
                  aria-label="会话状态统计"
                >
                  {Array.from(stateCounts, ([label, count]) => (
                    <span key={label}>
                      {label} {count}
                    </span>
                  ))}
                </div>
              )}
            </header>
            <div className="team-workspace-toolbar">
              <label className="team-workspace-search">
                <span className="team-workspace-sr">搜索</span>
                <input
                  type="search"
                  value={query}
                  placeholder={
                    view === "agents" ? "搜索工具" : "搜索会话或项目"
                  }
                  onChange={(event) => setQuery(event.target.value)}
                />
              </label>
            </div>
            {loading && (
              <p className="team-workspace-state" role="status">
                正在读取资源…
              </p>
            )}
            {error && (
              <p className="team-workspace-error" role="alert">
                本机资源读取失败：{error}
              </p>
            )}
            <div className="team-workspace-content">
              <div className="team-workspace-list-col">
                {empty && !loading && !error && (
                  <p className="team-workspace-empty">
                    {query
                      ? view === "agents"
                        ? "没有匹配的智能体"
                        : "没有匹配的会话"
                      : view === "agents"
                        ? "暂无工具"
                        : "暂无会话"}
                  </p>
                )}
                {view === "agents" && agents.length > 0 && (
                  <ul className="team-workspace-list" aria-label="智能体列表">
                    {agents.map((tool) => (
                      <li key={tool.id}>
                        <button
                          type="button"
                          className="team-list-item"
                          aria-pressed={selectedId === tool.id}
                          onClick={() => setSelectedId(tool.id)}
                        >
                          <span className="team-list-primary">
                            <span className="team-agent-name">{tool.name}</span>
                            <small>{tool.id}</small>
                          </span>
                          <StateBadge
                            state={toolRunState(tool, sessionsFor(tool.id))}
                          />
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                {view === "runtimes" && runtimes.length > 0 && (
                  <ul className="team-workspace-list" aria-label="本机会话列表">
                    {runtimes.map((session) => (
                      <li key={session.info.id}>
                        <button
                          type="button"
                          className="team-list-item"
                          aria-pressed={selectedId === session.info.id}
                          onClick={() => setSelectedId(session.info.id)}
                        >
                          <span className="team-list-primary">
                            <span className="team-agent-name">
                              {session.label}
                            </span>
                            <small>
                              {projectName(session.info.projectPath)}
                            </small>
                          </span>
                          <StateBadge state={sessionState(session)} />
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              {agent && (
                <aside
                  className="team-workspace-detail team-detail-body"
                  aria-label="详情"
                >
                  <h3>{agent.name}</h3>
                  <dl className="team-detail-list">
                    <div>
                      <dt>标识</dt>
                      <dd>{agent.id}</dd>
                    </div>
                    <div>
                      <dt>状态</dt>
                      <dd>
                        <StateBadge
                          state={toolRunState(agent, sessionsFor(agent.id))}
                        />
                      </dd>
                    </div>
                    <div>
                      <dt>工具检测</dt>
                      <dd>{detailText(agent.state)}</dd>
                    </div>
                    <div>
                      <dt>当前会话数</dt>
                      <dd>{sessionsFor(agent.id).length}</dd>
                    </div>
                  </dl>
                </aside>
              )}
              {runtime && (
                <aside
                  className="team-workspace-detail team-detail-body"
                  aria-label="详情"
                >
                  <h3>{runtime.label}</h3>
                  <dl className="team-detail-list">
                    <div>
                      <dt>状态</dt>
                      <dd>
                        <StateBadge state={sessionState(runtime)} />
                      </dd>
                    </div>
                    <div>
                      <dt>工具</dt>
                      <dd>{runtime.info.toolName}</dd>
                    </div>
                    <div>
                      <dt>项目</dt>
                      <dd>{projectName(runtime.info.projectPath)}</dd>
                    </div>
                    {runtime.exitReason && (
                      <div>
                        <dt>退出原因</dt>
                        <dd>{runtime.exitReason}</dd>
                      </div>
                    )}
                  </dl>
                </aside>
              )}
            </div>
          </>
        )}
      </div>
    </section>
  );
}
