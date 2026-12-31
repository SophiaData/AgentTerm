import { useEffect, useMemo, useRef, useState } from "react";
import AcpSessionView from "../acp/AcpSessionView";
import AcpRawSessionView from "../acp/AcpRawSessionView";
import { isAcpTool } from "../acp/types";
import { createAcpSnapshotFeed } from "../acp/snapshotFeed";
import { displayPath } from "../projects/displayPath";
import TerminalView from "./TerminalView";
import { SESSION_TITLE_MAX_CHARS, normalizeManualTitle } from "./sessionNaming";
import { agentBadgeLabel, sessionTitle, type SessionInfo } from "./types";
import type { ThemeId } from "../theme";
import type { RenameResult } from "./useLauncher";
import { activityLabel, type SessionActivity } from "./useSessionActivity";
import { isReactImeComposing } from "../keyboard";
import type { FileReferenceRequest } from "../files/ProjectFiles";
import type { ManualHandoffDraftRequest } from "../handoff/manualHandoff";

function scheduleUnavailableTitle(session: SessionInfo): string {
  if (session.reattached) {
    return "桌面重启后重附着的后台会话不会恢复定时任务凭据，请新建会话";
  }
  if (session.daemonFailureReason) {
    return "该会话的定时任务能力已撤销，后台状态需人工核实";
  }
  return "该后台会话未获得 schedule_task 定时任务能力";
}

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
  filesOpen?: boolean;
  filesDisabled?: boolean;
  onToggleFiles?: () => void;
  worktreeOpen?: boolean;
  worktreeDisabled?: boolean;
  onToggleWorktree?: () => void;
  splitActive?: boolean;
  canSplit?: boolean;
  onToggleSplit?: () => void;
  fileReference?: FileReferenceRequest;
  onOpenHandoff?: () => void;
  handoffDisabled?: boolean;
  handoffDraft?: ManualHandoffDraftRequest;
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
  filesOpen,
  filesDisabled,
  onToggleFiles,
  worktreeOpen,
  worktreeDisabled,
  onToggleWorktree,
  splitActive,
  canSplit,
  onToggleSplit,
  fileReference,
  onOpenHandoff,
  handoffDisabled = false,
  handoffDraft,
}: Props) {
  const acp = isAcpTool(session.toolId);
  const showingRaw = acp && viewMode === "terminal";
  const [rawMounted, setRawMounted] = useState(showingRaw);
  const snapshotFeed = useMemo(() => createAcpSnapshotFeed(), [session.id]);
  const [debugOpen, setDebugOpen] = useState(false);
  useEffect(() => {
    if (showingRaw) setRawMounted(true);
  }, [showingRaw]);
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
      <div className="session-header at-session-bar" title={readablePath}>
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
              title={`${sessionTitle(session)} · ${readablePath} · 点击修改名称`}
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
          {session.scheduleTaskAvailable === false ? (
            <span
              className="badge badge-attention"
              title={scheduleUnavailableTitle(session)}
            >
              定时任务不可用
            </span>
          ) : null}
          {session.reattached === true ? (
            <span
              className="badge badge-installed"
              title={
                session.reattachNotice ??
                "桌面重启后已重新附着到后台 daemon 会话"
              }
            >
              已重附着
            </span>
          ) : null}
          {session.replayGap === true ? (
            <span
              className="badge badge-attention"
              title={
                session.reattachNotice ??
                "回放窗口已裁剪或发生非连续 epoch，终端前缀丢失"
              }
            >
              尾部回放缺口
            </span>
          ) : null}
          {session.daemonFailureReason ? (
            <span
              className="badge badge-attention"
              title={session.daemonFailureReason}
            >
              后台状态待核实
            </span>
          ) : null}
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
        <div className="at-session-actions" role="group" aria-label="会话工具">
          {acp ? (
            <>
              <button
                type="button"
                className="at-icon-button"
                aria-pressed={viewMode === "chat"}
                aria-label="对话视图"
                title="对话视图"
                onClick={() => onViewMode?.("chat")}
              >
                对话
              </button>
              <button
                type="button"
                className="at-icon-button"
                aria-expanded={debugOpen}
                aria-label="调试"
                title="调试"
                onClick={() => setDebugOpen((open) => !open)}
              >
                ⋯
              </button>
              {debugOpen ? (
                <button
                  type="button"
                  className="at-subtle-button"
                  aria-pressed={showingRaw}
                  aria-label="协议日志"
                  title="查看 ACP 原始协议快照"
                  onClick={() => onViewMode?.(showingRaw ? "chat" : "terminal")}
                >
                  协议日志
                </button>
              ) : null}
            </>
          ) : null}
          {onToggleSplit ? (
            <button
              type="button"
              className="at-icon-button"
              aria-pressed={splitActive}
              aria-label={splitActive ? "返回单屏" : "分屏查看"}
              title={splitActive ? "返回单屏" : "分屏查看"}
              disabled={!canSplit}
              onClick={onToggleSplit}
            >
              ◫
            </button>
          ) : null}
          {onToggleFiles ? (
            <button
              type="button"
              className="at-icon-button"
              aria-pressed={filesOpen}
              aria-label="文件"
              title="文件"
              disabled={filesDisabled}
              onClick={onToggleFiles}
            >
              ▤
            </button>
          ) : null}
          {onToggleWorktree ? (
            <button
              type="button"
              className="at-icon-button"
              aria-pressed={worktreeOpen}
              aria-label="差异"
              title="Worktree 差异"
              disabled={worktreeDisabled}
              onClick={onToggleWorktree}
            >
              ±
            </button>
          ) : null}
          {onOpenHandoff ? (
            <button
              type="button"
              className="at-icon-button"
              aria-label="交接任务"
              title="把任务交给同项目已打开的可编辑对话会话"
              disabled={handoffDisabled}
              onClick={onOpenHandoff}
            >
              交接
            </button>
          ) : null}
          <button
            type="button"
            className="ghost-button at-session-close"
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
      </div>
      {renameError ? (
        <p className="session-close-error" role="alert">
          {renameError}
        </p>
      ) : null}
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
      {acp ? (
        <>
          <div className="session-view-pane" hidden={showingRaw}>
            <AcpSessionView
              session={session}
              visible={visible && !showingRaw}
              focused={focused}
              focusRequest={focusRequest}
              running={running}
              busy={busy}
              onExit={onExit}
              onConnection={onConnection}
              onPromptLine={onPromptLine}
              onOutputActivity={onOutputActivity}
              onUserInput={onUserInput}
              fileReference={fileReference}
              handoffDraft={showingRaw ? undefined : handoffDraft}
              onSnapshot={snapshotFeed.publish}
            />
          </div>
          {rawMounted ? (
            <div className="session-view-pane" hidden={!showingRaw}>
              <AcpRawSessionView
                session={session}
                visible={visible && showingRaw}
                focused={focused}
                running={running}
                busy={busy}
                snapshotFeed={snapshotFeed}
                onUserInput={onUserInput}
                handoffDraft={showingRaw ? handoffDraft : undefined}
              />
            </div>
          ) : null}
        </>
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
          fileReference={fileReference}
        />
      )}
    </section>
  );
}
