import { useEffect, useMemo, useRef, useState } from "react";
import type {
  AcpMessage,
  AcpPermissionRequest,
  AcpTimelineEntry,
  AcpToolCall,
} from "./acp/types";
import "./ChatWorkspace.css";

export type ChatSession = {
  id: string;
  title: string;
  subtitle?: string | null;
  terminalOnly?: boolean;
};

export type ChatWorkspaceProps = {
  sessions: ChatSession[];
  messages: AcpMessage[];
  toolCalls?: AcpToolCall[];
  timeline?: AcpTimelineEntry[];
  draft: string;
  sending: boolean;
  error: string | null;
  retryText?: string;
  selectedSessionId: string | null;
  onDraftChange: (value: string) => void;
  onSend: () => void;
  onSelectSession: (id: string) => void;
  onRetry: () => void;
  visible?: boolean;
  blockedReason?: string | null;
  loadError?: string | null;
  sessionError?: string | null;
  permission?: AcpPermissionRequest | null;
  onReconnect?: () => void;
  onOpenSession?: (id: string) => void;
  onNewSession?: () => void;
};

const roleLabels: Record<AcpMessage["role"], string> = {
  user: "你",
  assistant: "助手",
  system: "系统",
  thought: "思考",
};

const toolStatuses: Record<string, string> = {
  pending: "等待中",
  running: "执行中",
  in_progress: "执行中",
  completed: "已完成",
  failed: "失败",
  error: "失败",
};

type Entry =
  { kind: "message"; item: AcpMessage } | { kind: "tool"; item: AcpToolCall };

const noTools: AcpToolCall[] = [];

function orderedEntries(
  messages: AcpMessage[],
  tools: AcpToolCall[],
  timeline?: AcpTimelineEntry[],
): Entry[] {
  const remaining = new Map<string, Entry>();
  for (const item of messages)
    remaining.set(`message:${item.id}`, { kind: "message", item });
  for (const item of tools)
    remaining.set(`tool:${item.id}`, { kind: "tool", item });
  const entries: Entry[] = [];
  for (const ref of timeline ?? []) {
    const key = `${ref.kind}:${ref.id}`;
    const entry = remaining.get(key);
    if (entry) {
      entries.push(entry);
      remaining.delete(key);
    }
  }
  return entries.concat(Array.from(remaining.values()));
}

function ToolRow({ tool }: { tool: AcpToolCall }) {
  const label = (
    <>
      <strong>{tool.title || tool.name || tool.id}</strong>
      <span className="chat-tool-status">
        {toolStatuses[tool.status] ?? tool.status}
      </span>
    </>
  );
  if (!tool.input && !tool.detail)
    return <div className="chat-tool-label">{label}</div>;
  return (
    <details>
      <summary className="chat-tool-label">{label}</summary>
      <dl className="chat-tool-details">
        {tool.input && (
          <>
            <dt>输入</dt>
            <dd>
              <pre>{tool.input}</pre>
            </dd>
          </>
        )}
        {tool.detail && (
          <>
            <dt>输出</dt>
            <dd>
              <pre>{tool.detail}</pre>
            </dd>
          </>
        )}
      </dl>
    </details>
  );
}

export default function ChatWorkspace({
  sessions,
  messages,
  toolCalls = noTools,
  timeline,
  draft,
  sending,
  error,
  retryText,
  selectedSessionId,
  onDraftChange,
  onSend,
  onSelectSession,
  onRetry,
  visible = true,
  blockedReason,
  loadError,
  sessionError,
  permission,
  onReconnect,
  onOpenSession,
  onNewSession,
}: ChatWorkspaceProps) {
  const timelineRef = useRef<HTMLDivElement | null>(null);
  const followEnd = useRef(true);
  const [showConversation, setShowConversation] = useState(false);
  const entries = useMemo(
    () => orderedEntries(messages, toolCalls, timeline),
    [messages, toolCalls, timeline],
  );
  useEffect(() => {
    followEnd.current = true;
  }, [selectedSessionId]);
  useEffect(() => {
    const node = timelineRef.current;
    if (node && visible && followEnd.current)
      node.scrollTop = node.scrollHeight;
  }, [entries, visible, showConversation]);

  const selected = sessions.find((session) => session.id === selectedSessionId);
  const available =
    visible &&
    !!selected &&
    !selected.terminalOnly &&
    !sending &&
    !blockedReason &&
    !loadError &&
    !permission;
  const canSend = available && draft.trim().length > 0;
  function submit() {
    if (canSend) onSend();
  }

  return (
    <section
      className="chat-workspace"
      aria-label="聊天工作区"
      hidden={!visible}
      data-conversation={showConversation && !!selected}
    >
      <aside className="chat-workspace-sidebar" aria-label="会话列表">
        <header className="chat-workspace-sidebar-header">
          <h1>聊天</h1>
          {onNewSession && (
            <button
              type="button"
              className="chat-action"
              onClick={onNewSession}
            >
              新建会话
            </button>
          )}
        </header>
        {sessions.length === 0 ? (
          <p className="chat-workspace-muted" role="status">
            暂无会话
          </p>
        ) : (
          <ul className="chat-session-list" aria-label="会话">
            {sessions.map((session) => {
              const active = session.id === selectedSessionId;
              return (
                <li key={session.id}>
                  <button
                    type="button"
                    className={`chat-session-item${active ? " chat-session-item-active" : ""}`}
                    aria-pressed={active}
                    aria-current={active ? "true" : undefined}
                    onClick={() => {
                      onSelectSession(session.id);
                      setShowConversation(true);
                    }}
                  >
                    <span className="chat-session-title">{session.title}</span>
                    {session.subtitle && (
                      <small className="chat-session-subtitle">
                        {session.subtitle}
                      </small>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </aside>
      <div className="chat-workspace-main">
        {selected && (
          <header className="chat-workspace-header">
            <button
              className="chat-action chat-back"
              type="button"
              onClick={() => setShowConversation(false)}
            >
              会话列表
            </button>
            <h2>{selected.title}</h2>
            {onOpenSession && !permission && !selected.terminalOnly && (
              <button
                type="button"
                className="chat-action"
                onClick={() => onOpenSession(selected.id)}
              >
                打开原终端
              </button>
            )}
          </header>
        )}
        {selected?.terminalOnly ? (
          <div className="chat-workspace-empty">
            <p>此会话在终端中对话。</p>
            {onOpenSession && (
              <button
                type="button"
                className="chat-action"
                onClick={() => onOpenSession(selected.id)}
              >
                打开原终端
              </button>
            )}
          </div>
        ) : (
          <>
            {loadError && (
              <div className="chat-workspace-error" role="alert">
                <strong>读取会话失败</strong>
                <p>{loadError}</p>
                {onReconnect && (
                  <button
                    type="button"
                    className="chat-retry-button"
                    onClick={onReconnect}
                  >
                    重新连接
                  </button>
                )}
              </div>
            )}
            {sessionError && sessionError !== error && (
              <p className="chat-workspace-error" role="alert">
                {sessionError}
              </p>
            )}
            {error && (
              <div className="chat-workspace-error" role="alert">
                <strong>发送失败</strong>
                <p>{error}</p>
                {retryText && retryText !== draft && (
                  <p className="chat-message-text">待重试消息：{retryText}</p>
                )}
                <button
                  type="button"
                  className="chat-retry-button"
                  onClick={onRetry}
                  disabled={!available}
                >
                  重试
                </button>
              </div>
            )}
            {!selected ? (
              sessions.length > 0 && (
                <p className="chat-workspace-empty" role="status">
                  请选择左侧会话
                </p>
              )
            ) : entries.length ? (
              <div
                className="chat-timeline"
                role="log"
                aria-label="消息时间线"
                aria-live="polite"
                ref={timelineRef}
                onScroll={(event) => {
                  const node = event.currentTarget;
                  followEnd.current =
                    node.scrollHeight - node.scrollTop - node.clientHeight < 48;
                }}
              >
                <ol className="chat-message-list">
                  {entries.map((entry) =>
                    entry.kind === "tool" ? (
                      <li
                        className="chat-message chat-message-tool"
                        key={`tool:${entry.item.id}`}
                      >
                        <ToolRow tool={entry.item} />
                      </li>
                    ) : (
                      <li
                        key={`message:${entry.item.id}`}
                        className={`chat-message chat-message-${entry.item.role}`}
                      >
                        <span className="chat-message-role">
                          {roleLabels[entry.item.role]}
                        </span>
                        <p className="chat-message-text">{entry.item.text}</p>
                      </li>
                    ),
                  )}
                </ol>
              </div>
            ) : !blockedReason &&
              !permission &&
              !loadError &&
              !sessionError &&
              !error &&
              !sending ? (
              <p className="chat-workspace-empty" role="status">
                暂无消息
              </p>
            ) : null}
            <div className="chat-compose-area">
              {permission && selected && (
                <div className="chat-permission" role="status">
                  <div>
                    <strong>等待权限确认</strong>
                    <p>{permission.title}</p>
                  </div>
                  {onOpenSession && (
                    <button
                      type="button"
                      className="chat-action"
                      onClick={() => onOpenSession(selected.id)}
                    >
                      在终端处理权限
                    </button>
                  )}
                </div>
              )}
              {sending ? (
                <p className="chat-sending" role="status">
                  正在发送…
                </p>
              ) : blockedReason && !permission && !loadError ? (
                <p className="chat-sending" role="status">
                  {blockedReason}
                </p>
              ) : null}
              <form
                className="chat-composer"
                onSubmit={(event) => {
                  event.preventDefault();
                  submit();
                }}
              >
                <label className="chat-composer-label">
                  <span className="chat-workspace-sr">消息</span>
                  <textarea
                    className="chat-composer-input"
                    value={draft}
                    placeholder={
                      selected
                        ? "输入消息，Enter 发送，Shift+Enter 换行"
                        : "请先选择会话"
                    }
                    disabled={!selected}
                    onChange={(event) => onDraftChange(event.target.value)}
                    onKeyDown={(event) => {
                      if (
                        event.key === "Enter" &&
                        !event.shiftKey &&
                        !event.nativeEvent.isComposing &&
                        event.nativeEvent.keyCode !== 229
                      ) {
                        event.preventDefault();
                        if (!event.repeat) submit();
                      }
                    }}
                  />
                </label>
                <button
                  type="submit"
                  className="chat-send-button"
                  disabled={!canSend}
                >
                  {sending ? "发送中…" : "发送"}
                </button>
              </form>
            </div>
          </>
        )}
      </div>
    </section>
  );
}
