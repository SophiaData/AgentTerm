import { useState } from "react";
import type { Project } from "./projects/types";
import type { ToolStatus } from "./tools/types";
import type { ThemeId, ThemePreset } from "./theme";
import "./SettingsWorkspace.css";

type SettingsSection =
  "appearance" | "projects" | "tools" | "tasks" | "delivery" | "updates";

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
  { id: "updates", group: "连接与扩展", label: "应用更新" },
];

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
  const groups = [...new Set(sections.map((item) => item.group))];
  const current = sections.find((item) => item.id === section)!;

  return (
    <section className="settings-workspace" aria-label="设置工作区">
      <aside className="settings-workspace-sidebar" aria-label="设置导航">
        <header className="settings-workspace-sidebar-header">
          <h1>设置</h1>
          <span>本机</span>
        </header>
        <nav aria-label="设置">
          {groups.map((group) => (
            <section key={group} className="settings-workspace-group">
              <h2>{group}</h2>
              <div className="settings-workspace-nav-list">
                {sections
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
            <p className="settings-workspace-kicker">设置</p>
            <h2>{current.label}</h2>
            <p>管理 AgentTerm 的本机工作区能力。</p>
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
