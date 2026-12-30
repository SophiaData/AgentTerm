import { useEffect, useState } from "react";
import CodexSessions from "./CodexSessions";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import {
  historyDisplayTitle,
  historySubtitleText,
  installedToolForRecord,
} from "./terminal/sessionHistory";
import {
  normalizeSessionModel,
  supportsSessionModel,
} from "./terminal/sessionModel";
import { agentBadgeLabel, type SessionHistoryRecord } from "./terminal/types";
import { badgeLabel, detailText, type ToolStatus } from "./tools/types";

type WorkspaceStartViewProps = {
  startError: string | null;
  toolError: string | null;
  selectedProject: Project | undefined;
  selectedTool: ToolStatus | undefined;
  tools: ToolStatus[];
  toolsLoading: boolean;
  launcherBusy: boolean;
  projectBusy: boolean;
  historyError: string | null;
  historyLoading: boolean;
  recentHistory: SessionHistoryRecord[];
  closedHistoryCount: number;
  historyExpanded: boolean;
  filesOpen: boolean;
  onToggleFiles: () => void;
  onSelectTool: (toolId: string) => void;
  onStartSession: (
    project: Project,
    tool: ToolStatus,
    modelOverride?: string,
  ) => void;
  onAddProject: () => void;
  onToggleHistory: () => void;
  onReloadHistory: () => void;
  onOpenHistory: (
    record: SessionHistoryRecord,
    reopenTool: ToolStatus,
    resume: boolean,
  ) => void;
};

/** Empty state: project/tool selection, session start and recent history. */
export default function WorkspaceStartView({
  startError,
  toolError,
  selectedProject,
  selectedTool,
  tools,
  toolsLoading,
  launcherBusy,
  projectBusy,
  historyError,
  historyLoading,
  recentHistory,
  closedHistoryCount,
  historyExpanded,
  filesOpen,
  onToggleFiles,
  onSelectTool,
  onStartSession,
  onAddProject,
  onToggleHistory,
  onReloadHistory,
  onOpenHistory,
}: WorkspaceStartViewProps) {
  const hasUnconfirmedHistory = recentHistory.some(
    (record) => record.endedAtMs === null,
  );
  const [modelOverride, setModelOverride] = useState("");
  useEffect(() => {
    setModelOverride("");
  }, [selectedProject?.path]);
  const modelCheck = normalizeSessionModel(modelOverride);
  const modelError = modelCheck.ok ? null : modelCheck.error;
  const modelValue = modelCheck.ok ? modelCheck.model : null;
  const canSetSessionModel = tools.some(
    (tool) => supportsSessionModel(tool.id) && tool.state.kind === "installed",
  );
  return (
    <div className="workspace-start">
      <div className="workspace-start-content">
        {startError ? (
          <div className="workspace-error-bar" role="alert">
            <span className="status-icon status-error-icon" aria-hidden="true">
              !
            </span>
            <div>
              <strong>会话启动失败</strong>
              <p>{startError}</p>
              <small>下一步：检查所选工具状态后重试。</small>
            </div>
          </div>
        ) : null}
        {toolError ? (
          <div className="workspace-error-bar" role="alert">
            <span className="status-icon status-error-icon" aria-hidden="true">
              !
            </span>
            <div>
              <strong>工具检测失败</strong>
              <p>{toolError}</p>
              <small>下一步：点击左侧工具状态旁的重新检测。</small>
            </div>
          </div>
        ) : null}
        <p className="workspace-kicker">Agent 工作区</p>
        <h1>
          {selectedProject
            ? `在 ${selectedProject.name} 中打开 Agent`
            : "从一个项目开始"}
        </h1>
        <p className="workspace-start-description">
          {selectedProject
            ? "打开一个独立的 CLI 会话。已有会话继续保留，随时切换回来。"
            : "选择已有项目目录，把 Agent 的终端会话放在一起管理。"}
        </p>
        {selectedProject ? (
          <>
            {canSetSessionModel ? (
              <div className="workspace-model-field">
                <div className="workspace-model-label-row">
                  <label htmlFor="workspace-session-model">
                    本次会话模型（可选）
                  </label>
                  <span>仅新建 Claude Code / Codex</span>
                </div>
                <div className="workspace-model-controls">
                  <input
                    id="workspace-session-model"
                    className="workspace-model-input"
                    type="text"
                    value={modelOverride}
                    placeholder="留空使用 CLI 默认"
                    autoComplete="off"
                    spellCheck={false}
                    disabled={projectBusy || launcherBusy || toolsLoading}
                    aria-invalid={modelError ? "true" : undefined}
                    aria-describedby="workspace-session-model-hint"
                    onChange={(event) => setModelOverride(event.target.value)}
                  />
                  <button
                    type="button"
                    className="ghost-button workspace-model-default"
                    disabled={
                      !modelOverride ||
                      projectBusy ||
                      launcherBusy ||
                      toolsLoading
                    }
                    onClick={() => setModelOverride("")}
                  >
                    使用 CLI 默认
                  </button>
                </div>
                <p
                  id="workspace-session-model-hint"
                  className={
                    modelError
                      ? "workspace-model-error"
                      : "workspace-model-hint"
                  }
                  role={modelError ? "alert" : undefined}
                >
                  {modelError
                    ? modelError
                    : modelValue
                      ? `本次新建的 Claude Code / Codex 会话将使用模型「${modelValue}」，不写入全局配置；其他工具和历史接续仍用默认。`
                      : "留空使用 CLI 默认；可输入模型 ID 或别名，仅作用于本次新建的 Claude Code / Codex 会话。"}
                </p>
              </div>
            ) : null}
            <div
              className="workspace-agent-options"
              role="group"
              aria-label="选择 CLI"
            >
              {tools.map((tool) => (
                <button
                  type="button"
                  key={tool.id}
                  className="workspace-agent-option"
                  aria-pressed={selectedTool?.id === tool.id}
                  disabled={
                    projectBusy ||
                    launcherBusy ||
                    toolsLoading ||
                    tool.state.kind !== "installed" ||
                    (supportsSessionModel(tool.id) && !modelCheck.ok)
                  }
                  title={detailText(tool.state)}
                  onClick={() => {
                    onSelectTool(tool.id);
                    if (!supportsSessionModel(tool.id)) {
                      onStartSession(selectedProject, tool);
                      return;
                    }
                    if (!modelCheck.ok) return;
                    if (modelValue) {
                      onStartSession(selectedProject, tool, modelValue);
                    } else {
                      onStartSession(selectedProject, tool);
                    }
                  }}
                >
                  <strong>{tool.name}</strong>
                  <span>
                    {tool.state.kind === "installed"
                      ? tool.id === "dsh"
                        ? "打开 ACP 对话"
                        : "打开原生 CLI"
                      : badgeLabel(tool.state)}
                  </span>
                </button>
              ))}
            </div>
            {toolsLoading ? (
              <p className="workspace-start-description">正在检测可用 CLI…</p>
            ) : null}
            {!toolsLoading && !selectedTool ? (
              <p className="workspace-start-description">
                尚未找到可用 CLI，可在左下角重新检测。
              </p>
            ) : null}
            {launcherBusy ? (
              <p className="workspace-start-description" role="status">
                正在打开…
              </p>
            ) : null}
            <p
              className="workspace-start-path"
              title={displayPath(selectedProject.path)}
            >
              {displayPath(selectedProject.path)}
            </p>
            <button
              type="button"
              className="ghost-button"
              aria-pressed={filesOpen}
              onClick={onToggleFiles}
            >
              项目文件
            </button>
            {tools.some(
              (tool) => tool.id === "codex" && tool.state.kind === "installed",
            ) ? (
              <CodexSessions
                key={selectedProject.path}
                projectPath={selectedProject.path}
              />
            ) : null}
          </>
        ) : (
          <button
            type="button"
            className="primary-button workspace-start-button"
            disabled={projectBusy}
            onClick={onAddProject}
          >
            添加项目
          </button>
        )}

        {historyError || recentHistory.length ? (
          <section className="workspace-history" aria-label="最近会话">
            <div className="workspace-history-heading">
              <h2>最近会话</h2>
              <div className="workspace-history-heading-actions">
                <span>按原项目与工具新开</span>
                {closedHistoryCount > 20 ? (
                  <button
                    type="button"
                    className="ghost-button"
                    onClick={onToggleHistory}
                  >
                    {historyExpanded
                      ? "收起"
                      : `展开全部（${closedHistoryCount}）`}
                  </button>
                ) : null}
              </div>
            </div>
            {historyError ? (
              <div className="workspace-history-error">
                <p className="tools-error" role="alert">
                  {historyError}
                </p>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={historyLoading}
                  onClick={onReloadHistory}
                >
                  重新读取
                </button>
              </div>
            ) : null}
            {recentHistory.length ? (
              <>
                <ul className="workspace-history-list">
                  {recentHistory.map((record) => {
                    const reopenTool = installedToolForRecord(record, tools);
                    const registeredTool = tools.find(
                      (item) => item.id === record.toolId,
                    );
                    const missingCliSessionId = !record.cliSessionId?.trim();
                    const unconfirmedRecovery =
                      record.endedAtMs === null &&
                      record.recoveryAllowed !== true;
                    const reasonTitle = reopenTool
                      ? displayPath(record.projectPath)
                      : registeredTool
                        ? `${record.toolName}${badgeLabel(registeredTool.state)}`
                        : `未找到 ${record.toolName}`;
                    return (
                      <li key={record.id} className="workspace-history-item">
                        <div className="workspace-history-meta">
                          <div className="workspace-history-title-row">
                            <span
                              className="session-agent-tag"
                              data-agent={record.toolId}
                              title={record.toolName}
                            >
                              {agentBadgeLabel(record.toolId, record.toolName)}
                            </span>
                            <strong>{historyDisplayTitle(record)}</strong>
                          </div>
                          <span title={displayPath(record.projectPath)}>
                            {historySubtitleText(record)}
                          </span>
                        </div>
                        <div className="workspace-history-actions">
                          {[
                            {
                              label:
                                record.endedAtMs === null
                                  ? "确认接续"
                                  : "接续对话",
                              resume: true,
                            },
                            { label: "再次打开", resume: false },
                          ].map(({ label, resume }) => (
                            <button
                              key={label}
                              type="button"
                              className="ghost-button"
                              disabled={
                                launcherBusy ||
                                toolsLoading ||
                                !reopenTool ||
                                (resume &&
                                  (missingCliSessionId || unconfirmedRecovery))
                              }
                              title={
                                resume && record.recoveryReason
                                  ? record.recoveryReason
                                  : resume && missingCliSessionId
                                    ? "该会话未记录可恢复标识，可使用右侧「再次打开」"
                                    : resume && unconfirmedRecovery
                                      ? "尚未核实旧进程已退出，暂不允许接续"
                                      : reasonTitle
                              }
                              onClick={() => {
                                if (!reopenTool) return;
                                onOpenHistory(record, reopenTool, resume);
                              }}
                            >
                              {label}
                            </button>
                          ))}
                        </div>
                      </li>
                    );
                  })}
                </ul>
                <p className="workspace-history-note">
                  历史记录只保存项目位置、时间与结束状态；再次打开会按原项目与工具新开终端。
                </p>
                {hasUnconfirmedHistory ? (
                  <p className="workspace-history-note">
                    「结果待核实」表示上次未正常结束；仅在旧进程已退出、无同会话运行且后端确认可恢复时才能确认接续，失败仍保留待核实，不会自动重试。
                  </p>
                ) : null}
              </>
            ) : null}
          </section>
        ) : null}
      </div>
    </div>
  );
}
