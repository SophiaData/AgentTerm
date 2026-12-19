import { useRef, useState } from "react";
import AcpSessionView from "../acp/AcpSessionView";
import AcpRawSessionView from "../acp/AcpRawSessionView";
import { isAcpTool } from "../acp/types";
import { displayPath } from "../projects/displayPath";
import TerminalView from "./TerminalView";
import { SESSION_TITLE_MAX_CHARS, normalizeManualTitle } from "./sessionNaming";
import { agentBadgeLabel, sessionTitle, type SessionInfo } from "./types";
import type { ThemeId } from "../theme";
import type { RenameResult } from "./useLauncher";
import { activityLabel, type SessionActivity } from "./useSessionActivity";
import { isReactImeComposing } from "../keyboard";

type Props = {
  session: SessionInfo;
  label: string;
  visible: boolean;
  focused: boolean;
  focusRequest: number;
  running: boolean;
  statusUnknown: boolean;
  activity?: SessionActivity;
  exitReason: string | null;
  busy: boolean;
  closeError?: string | null;
  onClose: () => void;
  onExit: (id: string, reason: string) => void;
  onConnection: (
    id: string,
    phase: "connecting" | "ready" | "exited" | "error",
  ) => void;
  onRename: (title: string) => Promise<RenameResult>;
  onPromptLine: (id: string, line: string) => void;
  onOutputActivity?: (id: string) => void;
  onUserInput?: (id: string) => void;
  viewMode?: "chat" | "terminal";
  onViewMode?: (mode: "chat" | "terminal") => void;
  themeId?: ThemeId;
};

export default function SessionPanel({
  session,
  label,
  visible,
  focused,
  focusRequest,
  running,
  statusUnknown,
  activity = "idle",
  themeId,
  exitReason,
  busy,
  closeError,
  onClose,
  onExit,
  onConnection,
  onRename,
  onPromptLine,
  onOutputActivity,
  onUserInput,
  viewMode = "terminal",
  onViewMode,
}: Props) {
  const [confirmClose, setConfirmClose] = useState(false);
  const [editingTitle, setEditingTitle] = useState(false);
  const [draftTitle, setDraftTitle] = useState(label);
  const [savingTitle, setSavingTitle] = useState(false);
  const [renameError, setRenameError] = useState<string | null>(null);
  const canceling = useRef(false);

  const beginRename = () => {
    setDraftTitle(label);
    setRenameError(null);
    setEditingTitle(true);
  };

  const cancelRename = () => {
    canceling.current = true;
    setEditingTitle(false);
    setRenameError(null);
  };

  const submitRename = async () => {
    if (savingTitle) return;
    const checked = normalizeManualTitle(draftTitle);
    if (!checked.ok) {
      setRenameError(checked.error);
      return;
    }
    if (checked.title === label) {
      setEditingTitle(false);
      setRenameError(null);
      return;
    }
    setSavingTitle(true);
    setRenameError(null);
    const result = await onRename(checked.title);
    setSavingTitle(false);
    if (result.ok) {
      setEditingTitle(false);
    } else {
      setRenameError(result.error);
    }
  };

  const readablePath = displayPath(session.projectPath);
  return (
    <section className="session-panel" aria-label="终端会话" hidden={!visible}>
      <div className="session-header">
        <div className="session-title-group">
          {editingTitle ? (
            <form
              className="session-rename-form"
              onSubmit={(event) => {
                event.preventDefault();
                void submitRename();
              }}
            >
              <input
                type="text"
                className="session-rename-input"
                aria-label="编辑会话名称"
                value={draftTitle}
                maxLength={SESSION_TITLE_MAX_CHARS}
                disabled={savingTitle}
                autoFocus
                onFocus={(event) => event.currentTarget.select()}
                onChange={(event) => setDraftTitle(event.target.value)}
                onBlur={() => {
                  if (canceling.current) {
                    canceling.current = false;
                    return;
                  }
                  void submitRename();
                }}
                onKeyDown={(event) => {
                  if (isReactImeComposing(event)) return;
                  if (event.key === "Escape") {
                    event.preventDefault();
                    cancelRename();
                    event.currentTarget.blur();
                  }
                }}
              />
            </form>
          ) : (
            <button
              type="button"
              className="session-title"
              title={`${sessionTitle(session)} · 点击修改名称`}
              onClick={beginRename}
            >
              {label}
            </button>
          )}
          <span
            className="session-agent-tag"
            data-agent={session.toolId}
            title={session.toolName}
          >
            {agentBadgeLabel(session.toolId, session.toolName)}
          </span>
          <span
            className={`badge ${
              !running
                ? ""
                : statusUnknown
                  ? "badge-attention"
                  : activity === "working"
                    ? "badge-working"
                    : "badge-installed"
            }`}
          >
            {running
              ? activityLabel(activity, running, statusUnknown)
              : exitReason
                ? `已退出：${exitReason}`
                : "已结束"}
          </span>
        </div>
        <button
          type="button"
          className="ghost-button"
          onClick={() => (running ? setConfirmClose(true) : onClose())}
          disabled={busy}
        >
          {busy
            ? "正在结束…"
            : running
              ? statusUnknown
                ? "核实并停止"
                : "结束会话"
              : "关闭会话"}
        </button>
      </div>
      {renameError ? (
        <p className="session-close-error" role="alert">
          {renameError}
        </p>
      ) : null}
      <p className="session-context" title={readablePath}>
        {readablePath}
      </p>
      <div className="session-view-switcher" role="group" aria-label="会话视图">
        <button
          type="button"
          className="ghost-button"
          aria-pressed={viewMode === "terminal"}
          disabled={false}
          onClick={() => onViewMode?.("terminal")}
        >
          {isAcpTool(session.toolId) ? "Raw Protocol" : "Raw Terminal"}
        </button>
        <button
          type="button"
          className="ghost-button"
          aria-pressed={viewMode === "chat"}
          disabled={!isAcpTool(session.toolId)}
          title={
            !isAcpTool(session.toolId)
              ? "当前 CLI 没有 ACP Chat 通道"
              : undefined
          }
          onClick={() => onViewMode?.("chat")}
        >
          ACP Chat
        </button>
      </div>
      {confirmClose && running ? (
        <div className="session-confirm" role="group" aria-label="确认结束会话">
          <span>结束会停止这个 CLI。尚未提交的输入可能丢失。</span>
          <button
            type="button"
            className="ghost-button"
            autoFocus
            disabled={busy}
            onClick={() => setConfirmClose(false)}
          >
            继续使用
          </button>
          <button
            type="button"
            className="danger-button"
            disabled={busy}
            onClick={onClose}
          >
            确认结束
          </button>
        </div>
      ) : null}
      {closeError ? (
        <p className="session-close-error" role="alert">
          {closeError}
        </p>
      ) : null}
      {isAcpTool(session.toolId) && viewMode === "terminal" ? (
        <AcpRawSessionView
          session={session}
          visible={visible}
          focused={focused}
          running={running}
          busy={busy}
          onExit={onExit}
          onConnection={onConnection}
          onOutputActivity={onOutputActivity}
          onUserInput={onUserInput}
        />
      ) : isAcpTool(session.toolId) && viewMode === "chat" ? (
        <AcpSessionView
          session={session}
          visible={visible}
          focused={focused}
          focusRequest={focusRequest}
          running={running}
          busy={busy}
          onExit={onExit}
          onConnection={onConnection}
          onPromptLine={onPromptLine}
          onOutputActivity={onOutputActivity}
          onUserInput={onUserInput}
        />
      ) : (
        <TerminalView
          session={session}
          visible={visible}
          focused={focused}
          focusRequest={focusRequest}
          running={running}
          busy={busy}
          themeId={themeId}
          onExit={onExit}
          onConnection={onConnection}
          onPromptLine={onPromptLine}
          onOutputActivity={onOutputActivity}
          onUserInput={onUserInput}
        />
      )}
    </section>
  );
}
