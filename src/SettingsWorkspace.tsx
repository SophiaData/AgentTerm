import { useMemo, useState } from "react";
import type { Project } from "./projects/types";
import type { ToolStatus } from "./tools/types";
import { detailText } from "./tools/types";
import type { ThemeId, ThemePreset } from "./theme";
import "./SettingsWorkspace.css";

type SettingsSection =
  | "appearance"
  | "projects"
  | "tools"
  | "tasks"
  | "delivery"
  | "connections"
  | "updates";

type SettingsWorkspaceProps = {
  themeId: ThemeId;
  themes: readonly ThemePreset[];
  onThemeChange: (theme: ThemeId) => void;
  projects: Project[];
  projectLoading: boolean;
  projectError: string | null;
  onAddProject: () => void;
  tools: ToolStatus[];
  toolsLoading: boolean;
  toolsError: string | null;
  onRefreshTools: () => void;
  onOpenSchedule: () => void;
  onOpenDelivery: () => void;
  onOpenTeam: () => void;
  onCheckUpdate: () => void;
  checkingUpdate: boolean;
  updateMessage: string | null;
};

const sections: { id: SettingsSection; group: string; label: string }[] = [
  { id: "appearance", group: "个人", label: "外观" },
  { id: "projects", group: "工作区", label: "项目" },
  { id: "tools", group: "工作区", label: "工具状态" },
  { id: "tasks", group: "任务与工作流", label: "定时任务" },
  { id: "delivery", group: "任务与工作流", label: "接单与交付" },
  { id: "connections", group: "连接与扩展", label: "连接与插件" },
  { id: "updates", group: "连接与扩展", label: "应用更新" },
];

function toolStateText(tool: ToolStatus): string {
  return `${tool.state.kind === "installed" ? "可用" : "不可用"} · ${detailText(tool.state)}`;
}

export default function SettingsWorkspace({
  themeId,
  themes,
  onThemeChange,
  projects,
  projectLoading,
  projectError,
  onAddProject,
  tools,
  toolsLoading,
  toolsError,
  onRefreshTools,
  onOpenSchedule,
  onOpenDelivery,
  onOpenTeam,
  onCheckUpdate,
  checkingUpdate,
  updateMessage,
}: SettingsWorkspaceProps) {
  const [section, setSection] = useState<SettingsSection>("appearance");
  const [query, setQuery] = useState("");
  const current = sections.find((item) => item.id === section)!;

  const normalizedQuery = query.trim().toLowerCase();
  const visibleSections = useMemo(
    () =>
      normalizedQuery
        ? sections.filter(
            (item) =>
              item.label.toLowerCase().includes(normalizedQuery) ||
              item.group.toLowerCase().includes(normalizedQuery),
          )
        : sections,
    [normalizedQuery],
  );
  const groups = [...new Set(visibleSections.map((item) => item.group))];
  const noMatches = visibleSections.length === 0;

  // 连接与插件：区分「已接入本机能力」与「未接入的云端/外部渠道」。
  const connectedTools = tools;
  const connectedProjects = projects;
  const installedCount = connectedTools.filter(
    (tool) => tool.state.kind === "installed",
  ).length;
  const unconnectedCapabilities = [
    {
      id: "cloud-sync",
      label: "云端同步与账号",
      detail: "未接入：本机模式不提供云端账号或跨设备同步。",
    },
    {
      id: "oauth-apps",
      label: "OAuth 连接应用",
      detail: "未接入：外部渠道授权与回调尚未实现。",
    },
    {
      id: "members",
      label: "空间成员与邀请",
      detail: "未接入：当前只有单人本机工作区。",
    },
    {
      id: "agent-catalog",
      label: "智能体市场",
      detail: "未接入：仅展示本机检测到的 CLI。",
    },
  ];

  return (
    <section className="settings-workspace" aria-label="设置工作区">
      <aside className="settings-workspace-sidebar" aria-label="设置导航">
        <header className="settings-workspace-sidebar-header">
          <h1>设置</h1>
          <span>本机</span>
        </header>
        <label className="settings-search">
          <span className="settings-search-label">搜索设置</span>
          <input
            type="search"
            value={query}
            placeholder="搜索设置项或分组"
            aria-label="搜索设置项或分组"
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <nav aria-label="设置">
          {noMatches ? (
            <p className="settings-nav-empty">
              没有匹配「{query.trim()}」的设置项。
            </p>
          ) : null}
          {groups.map((group) => (
            <section key={group} className="settings-workspace-group">
              <h2>{group}</h2>
              <div className="settings-workspace-nav-list">
                {visibleSections
                  .filter((item) => item.group === group)
                  .map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      aria-current={section === item.id ? "page" : undefined}
                      onClick={() => setSection(item.id)}
                    >
                      {item.label}
                    </button>
                  ))}
              </div>
            </section>
          ))}
        </nav>
      </aside>

      <main className="settings-workspace-main">
        <header className="settings-workspace-header">
          <div>
            <p className="settings-workspace-kicker">设置 · {current.group}</p>
            <h2>{current.label}</h2>
          </div>
          <button type="button" className="ghost-button" onClick={onOpenTeam}>
            查看团队
          </button>
        </header>

        {section === "appearance" ? (
          <section className="settings-card" aria-labelledby="appearance-title">
            <h3 id="appearance-title">界面皮肤</h3>
            <p>皮肤只保存在本机，终端和工作台会一起应用。</p>
            <div className="settings-theme-grid">
              {themes.map((theme) => (
                <button
                  type="button"
                  key={theme.id}
                  className={`settings-theme-option${theme.id === themeId ? " is-selected" : ""}`}
                  aria-pressed={theme.id === themeId}
                  onClick={() => onThemeChange(theme.id)}
                >
                  <span
                    className="settings-theme-swatch"
                    style={{ background: theme.swatch }}
                  />
                  <span>
                    <strong>{theme.name}</strong>
                    <small>{theme.description}</small>
                  </span>
                </button>
              ))}
            </div>
          </section>
        ) : null}

        {section === "projects" ? (
          <section className="settings-card" aria-labelledby="projects-title">
            <div className="settings-card-heading">
              <div>
                <h3 id="projects-title">项目目录</h3>
                <p>项目记录只保存目录位置，不会删除项目文件。</p>
              </div>
              <button
                type="button"
                className="primary-button"
                onClick={onAddProject}
              >
                添加项目
              </button>
            </div>
            {projectLoading ? (
              <p className="settings-inline-state">正在读取项目…</p>
            ) : null}
            {projectError ? (
              <p className="settings-inline-error" role="alert">
                {projectError}
              </p>
            ) : null}
            <ul className="settings-project-list">
              {projects.map((project) => (
                <li key={project.id}>
                  <strong>{project.name}</strong>
                  <span>{project.path}</span>
                </li>
              ))}
            </ul>
            {!projectLoading && projects.length === 0 ? (
              <p className="settings-inline-state">还没有登记项目。</p>
            ) : null}
          </section>
        ) : null}

        {section === "tools" ? (
          <section className="settings-card" aria-labelledby="tools-title">
            <div className="settings-card-heading">
              <div>
                <h3 id="tools-title">CLI 工具</h3>
                <p>可用性来自本机检测，不代表工具当前已接单。</p>
              </div>
              <button
                type="button"
                className="ghost-button"
                disabled={toolsLoading}
                onClick={onRefreshTools}
              >
                {toolsLoading ? "检测中…" : "重新检测"}
              </button>
            </div>
            {toolsError ? (
              <p className="settings-inline-error" role="alert">
                {toolsError}
              </p>
            ) : null}
            <ul className="settings-tool-list">
              {tools.map((tool) => (
                <li key={tool.id}>
                  <span className={`settings-tool-dot is-${tool.state.kind}`} />
                  <strong>{tool.name}</strong>
                  <span>
                    {tool.state.kind === "installed"
                      ? (tool.state.version ?? "已安装")
                      : "不可用"}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ) : null}

        {section === "tasks" ? (
          <section className="settings-card" aria-labelledby="tasks-title">
            <h3 id="tasks-title">定时任务</h3>
            <p>查看和管理由本机 Agent 会话创建的定时任务。</p>
            <button
              type="button"
              className="primary-button"
              onClick={onOpenSchedule}
            >
              打开定时任务
            </button>
          </section>
        ) : null}

        {section === "delivery" ? (
          <section className="settings-card" aria-labelledby="delivery-title">
            <h3 id="delivery-title">接单与交付</h3>
            <p>Teambition 接单、任务占用、审批和恢复记录集中在任务工作台。</p>
            <button
              type="button"
              className="primary-button"
              onClick={onOpenDelivery}
            >
              打开任务与接单
            </button>
          </section>
        ) : null}

        {section === "connections" ? (
          <section
            className="settings-card"
            aria-labelledby="connections-title"
          >
            <h3 id="connections-title">连接与插件</h3>

            <div className="settings-capability-block">
              <div className="settings-card-heading">
                <div>
                  <h4>本机 CLI 工具</h4>
                  <p>
                    已检测到 {installedCount}/{connectedTools.length} 个可用工具
                  </p>
                </div>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={toolsLoading}
                  onClick={onRefreshTools}
                >
                  {toolsLoading ? "检测中…" : "重新检测"}
                </button>
              </div>
              {toolsError ? (
                <p className="settings-inline-error" role="alert">
                  {toolsError}
                </p>
              ) : null}
              {connectedTools.length === 0 && !toolsLoading ? (
                <p className="settings-inline-state">
                  还没有检测到本机 CLI 工具。
                </p>
              ) : (
                <ul className="settings-tool-list" aria-label="本机 CLI 工具">
                  {connectedTools.map((tool) => (
                    <li key={tool.id}>
                      <span
                        className={`settings-tool-dot is-${tool.state.kind}`}
                      />
                      <strong>{tool.name}</strong>
                      <span>{toolStateText(tool)}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <div className="settings-capability-block">
              <div className="settings-card-heading">
                <div>
                  <h4>本机项目</h4>
                  <p>已登记 {connectedProjects.length} 个项目目录。</p>
                </div>
                <button
                  type="button"
                  className="ghost-button"
                  onClick={onAddProject}
                >
                  添加项目
                </button>
              </div>
              {projectError ? (
                <p className="settings-inline-error" role="alert">
                  {projectError}
                </p>
              ) : null}
              {connectedProjects.length === 0 && !projectLoading ? (
                <p className="settings-inline-state">还没有登记项目。</p>
              ) : (
                <ul className="settings-project-list" aria-label="本机项目">
                  {connectedProjects.map((project) => (
                    <li key={project.id}>
                      <strong>{project.name}</strong>
                      <span>{project.path}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <div className="settings-capability-block">
              <div className="settings-card-heading">
                <div>
                  <h4>应用更新能力</h4>
                  <p>更新会先检查并校验远程制品，运行中的会话需单独确认。</p>
                </div>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={checkingUpdate}
                  onClick={onCheckUpdate}
                >
                  {checkingUpdate ? "检查中…" : "检查更新"}
                </button>
              </div>
              {updateMessage ? (
                <p className="settings-inline-state" role="status">
                  {updateMessage}
                </p>
              ) : null}
            </div>

            <div className="settings-capability-block">
              <h4>未接入的能力</h4>
              <ul
                className="settings-unavailable-list"
                aria-label="未接入的能力"
              >
                {unconnectedCapabilities.map((item) => (
                  <li key={item.id}>
                    <span className="settings-tool-dot is-missing" />
                    <div>
                      <strong>{item.label}</strong>
                      <span>{item.detail}</span>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          </section>
        ) : null}

        {section === "updates" ? (
          <section className="settings-card" aria-labelledby="updates-title">
            <h3 id="updates-title">应用更新</h3>
            <p>更新会先检查并校验远程制品，运行中的会话需要单独确认。</p>
            <button
              type="button"
              className="primary-button"
              disabled={checkingUpdate}
              onClick={onCheckUpdate}
            >
              {checkingUpdate ? "检查中…" : "检查更新"}
            </button>
            {updateMessage ? (
              <p className="settings-inline-state" role="status">
                {updateMessage}
              </p>
            ) : null}
          </section>
        ) : null}
      </main>
    </section>
  );
}
