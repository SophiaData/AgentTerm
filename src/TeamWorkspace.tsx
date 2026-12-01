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

function sessionState(session: ActiveSession | undefined): {
  label: string;
  tone: "active" | "waiting" | "neutral";
} {
  if (!session) return { label: "空闲", tone: "neutral" };
  if (session.statusUnknown) return { label: "状态未知", tone: "waiting" };
  if (session.running) return { label: "运行中", tone: "active" };
  return { label: "已结束", tone: "neutral" };
}

function toolSummary(tool: ToolStatus) {
  if (tool.state.kind === "installed") {
    return tool.state.version ? `版本 ${tool.state.version}` : tool.state.path;
  }
  return detailText(tool.state);
}

export default function TeamWorkspace({
  tools,
  projects,
  sessions,
  loading,
  error,
}: TeamWorkspaceProps) {
  const running = sessions.filter((session) => session.running);
  const projectName = (path: string) =>
    projects.find((project) => project.path === path)?.name ?? "未登记项目";

  return (
    <section className="team-workspace" aria-label="团队工作区">
      <aside className="team-workspace-sidebar" aria-label="团队导航">
        <header className="team-workspace-sidebar-header">
          <h1>团队</h1>
          <span className="team-workspace-local">本机</span>
        </header>
        <section aria-labelledby="team-agents-heading">
          <h2 id="team-agents-heading">智能体</h2>
          <p className="team-workspace-nav-item" aria-current="page">
            <span className="team-dot team-dot-active" aria-hidden="true" />
            已登记工具 <strong>{tools.length}</strong>
          </p>
        </section>
        <section aria-labelledby="team-members-heading">
          <h2 id="team-members-heading">小队与成员</h2>
          <p className="team-workspace-muted">当前为本机单用户工作区</p>
          <p className="team-workspace-muted">多人邀请和云端小队尚未接入</p>
        </section>
        <section aria-labelledby="team-resources-heading">
          <h2 id="team-resources-heading">资源</h2>
          <p className="team-workspace-nav-item">
            <span aria-hidden="true">▱</span> 项目{" "}
            <strong>{projects.length}</strong>
          </p>
          <p className="team-workspace-nav-item">
            <span aria-hidden="true">▶</span> 活跃会话{" "}
            <strong>{running.length}</strong>
          </p>
        </section>
      </aside>

      <main className="team-workspace-main">
        <header className="team-workspace-header">
          <div>
            <p className="team-workspace-kicker">本机执行环境</p>
            <h2>智能体</h2>
            <p>查看已安装的 CLI、当前会话和项目上下文。</p>
          </div>
          <div className="team-workspace-summary" aria-label="团队摘要">
            <span>{tools.length} 个工具</span>
            <span>{running.length} 个运行中</span>
          </div>
        </header>

        {loading ? (
          <p className="team-workspace-state">正在读取工具状态…</p>
        ) : null}
        {error ? (
          <div className="team-workspace-error" role="alert">
            <strong>工具状态读取失败</strong>
            <p>{error}</p>
          </div>
        ) : null}
        {!loading && !error && tools.length === 0 ? (
          <div className="team-workspace-empty">
            <strong>还没有可用工具</strong>
            <p>
              在左侧工具状态中刷新检测，或先安装 Claude Code、Codex 或 Agy。
            </p>
          </div>
        ) : null}

        {!loading && tools.length > 0 ? (
          <div className="team-workspace-table-wrap">
            <table className="team-workspace-table">
              <caption>已登记工具和本机会话</caption>
              <thead>
                <tr>
                  <th scope="col">智能体</th>
                  <th scope="col">状态</th>
                  <th scope="col">运行时</th>
                  <th scope="col">模型</th>
                  <th scope="col">最近活跃</th>
                  <th scope="col">运行次数</th>
                </tr>
              </thead>
              <tbody>
                {tools.map((tool) => {
                  const toolSessions = sessions.filter(
                    (session) => session.info.toolId === tool.id,
                  );
                  const latest = toolSessions.at(-1);
                  const state = sessionState(latest);
                  const status =
                    tool.state.kind === "installed"
                      ? state
                      : {
                          label: badgeLabel(tool.state),
                          tone: "waiting" as const,
                        };
                  return (
                    <tr key={tool.id}>
                      <th scope="row">
                        <span className="team-agent-name">{tool.name}</span>
                        <small>{tool.id}</small>
                      </th>
                      <td>
                        <span
                          className={`team-status team-status-${status.tone}`}
                        >
                          <span className="team-dot" aria-hidden="true" />
                          {status.label}
                        </span>
                      </td>
                      <td>
                        {tool.state.kind === "installed"
                          ? "本机 CLI"
                          : "未连接"}
                      </td>
                      <td className="team-workspace-secondary">
                        {toolSummary(tool)}
                      </td>
                      <td>
                        {latest
                          ? `${projectName(latest.info.projectPath)} · ${latest.label}`
                          : "暂无会话"}
                      </td>
                      <td>{toolSessions.length}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : null}
      </main>
    </section>
  );
}
