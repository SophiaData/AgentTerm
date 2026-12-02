import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ConnectionPhase } from "../terminal/sessionTransport";
import type { SessionExit, SessionInfo } from "../terminal/types";
import AcpComposer from "./AcpComposer";
import AcpRichText, {
  AcpCopyButton,
  AcpDiffBlock,
  extractToolDiff,
} from "./AcpRichText";
import type {
  AcpImageAttachment,
  AcpMessage,
  AcpSnapshot,
  AcpToolCall,
  AcpUsage,
} from "./types";

type Props = {
  session: SessionInfo;
  visible: boolean;
  focused: boolean;
  focusRequest: number;
  running: boolean;
  busy: boolean;
  onExit: (id: string, reason: string) => void;
  onConnection: (
    id: string,
    phase: ConnectionPhase,
    error: string | null,
  ) => void;
  onPromptLine?: (id: string, line: string) => void;
  onOutputActivity?: (id: string, text?: string) => void;
  onUserInput?: (id: string) => void;
};

type CancelIntent = { sessionId: string; turnId: number; atMs: number };
const CANCEL_WAIT_MS = 10_000;
const SNAPSHOT_WAIT_MS = 10_000;

function toolStatusLabel(status: string): string {
  switch (status) {
    case "pending":
      return "等待中";
    case "in_progress":
    case "running":
      return "执行中";
    case "completed":
      return "已完成";
    case "failed":
    case "error":
      return "失败";
    default:
      return status;
  }
}

function formatTokens(count: number): string {
  if (count >= 1000) {
    return `${(count / 1000).toFixed(count >= 100_000 ? 0 : 1)}k`;
  }
  return String(count);
}

function formatUsageLabel(usage?: AcpUsage | null): string | null {
  if (!usage || usage.size <= 0) return null;
  const pct = Math.min(100, Math.round((usage.used / usage.size) * 100));
  return `上下文 ${formatTokens(usage.used)} / ${formatTokens(usage.size)} (${pct}%)`;
}

type FeedEntry =
  { kind: "message"; item: AcpMessage } | { kind: "tool"; item: AcpToolCall };

function resolveFeedEntries(snapshot: AcpSnapshot): FeedEntry[] {
  if (snapshot.timeline && snapshot.timeline.length > 0) {
    const messageMap = new Map(snapshot.messages.map((m) => [m.id, m]));
    const toolMap = new Map(snapshot.toolCalls.map((t) => [t.id, t]));
    const seenMessages = new Set<string>();
    const seenTools = new Set<string>();
    const entries: FeedEntry[] = [];
    for (const ref of snapshot.timeline) {
      if (ref.kind === "message") {
        const msg = messageMap.get(ref.id);
        if (msg && !seenMessages.has(msg.id)) {
          seenMessages.add(msg.id);
          entries.push({ kind: "message", item: msg });
        }
      } else {
        const call = toolMap.get(ref.id);
        if (call && !seenTools.has(call.id)) {
          seenTools.add(call.id);
          entries.push({ kind: "tool", item: call });
        }
      }
    }
    for (const msg of snapshot.messages) {
      if (!seenMessages.has(msg.id))
        entries.push({ kind: "message", item: msg });
    }
    for (const call of snapshot.toolCalls) {
      if (!seenTools.has(call.id)) entries.push({ kind: "tool", item: call });
    }
    return entries;
  }
  return [
    ...snapshot.messages.map((item): FeedEntry => ({ kind: "message", item })),
    ...snapshot.toolCalls.map((item): FeedEntry => ({ kind: "tool", item })),
  ];
}

const AcpToolCard = memo(function AcpToolCard({ call }: { call: AcpToolCall }) {
  const [expanded, setExpanded] = useState(false);
  const toolDiff = useMemo(
    () => extractToolDiff(call.title, call.input, call.detail),
    [call.title, call.input, call.detail],
  );
  const failed = call.status === "failed" || call.status === "error";
  const resultPreview = useMemo(() => {
    const text = call.detail?.replace(/\s+/g, " ").trim();
    if (!text) {
      if (failed) return "未提供失败详情";
      if (toolDiff) return "代码变更，展开查看对比";
      return call.status === "completed" ? "未返回文字结果" : "等待工具结果";
    }
    const chars = Array.from(text);
    return `${failed ? "失败详情" : "结果"}：${chars.slice(0, 160).join("")}${chars.length > 160 ? "…" : ""}`;
  }, [call.detail, call.status, failed, toolDiff]);
  return (
    <details
      className="acp-tool-card"
      open={expanded}
      onToggle={(event) => setExpanded(event.currentTarget.open)}
    >
      <summary className="acp-tool-summary">
        <span className="acp-tool-title">{call.title}</span>
        <span className={`acp-tool-status is-${call.status}`}>
          {toolStatusLabel(call.status)}
        </span>
        <span className={`acp-tool-preview${failed ? " is-failed" : ""}`}>
          {resultPreview}
        </span>
      </summary>
      {toolDiff || call.input || call.detail ? (
        <div className="acp-tool-body">
          {toolDiff ? (
            <div className="acp-tool-section">
              <div className="acp-tool-section-label">
                {toolDiff.path ? `变更 Diff · ${toolDiff.path}` : "变更 Diff"}
              </div>
              <AcpDiffBlock lines={toolDiff.lines} />
            </div>
          ) : null}
          {call.input ? (
            <div className="acp-tool-section">
              <div className="acp-tool-section-heading">
                <span className="acp-tool-section-label">输入</span>
                <AcpCopyButton text={call.input} label="复制输入" />
              </div>
              <pre className="acp-tool-detail">{call.input}</pre>
            </div>
          ) : null}
          {call.detail ? (
            <div className="acp-tool-section">
              <div className="acp-tool-section-heading">
                <span className="acp-tool-section-label">输出</span>
                <AcpCopyButton text={call.detail} label="复制输出" />
              </div>
              <pre className="acp-tool-detail">{call.detail}</pre>
            </div>
          ) : null}
        </div>
      ) : null}
    </details>
  );
});

const AcpMessageRow = memo(function AcpMessageRow({
  message,
  toolName,
  isActiveThought,
}: {
  message: AcpMessage;
  toolName: string;
  isActiveThought: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  if (message.role === "thought") {
    return (
      <details
        className="acp-thought-card"
        open={expanded}
        onToggle={(event) => setExpanded(event.currentTarget.open)}
      >
        <summary className="acp-thought-summary">
          <span>{isActiveThought ? "正在思考…" : "思考过程"}</span>
        </summary>
        <div className="acp-thought-body">
          <AcpRichText text={message.text} />
        </div>
      </details>
    );
  }

  return (
    <article className={`acp-message is-${message.role}`}>
      <header className="acp-message-header">
        <span className="acp-message-role">
          {message.role === "user"
            ? "你"
            : message.role === "assistant"
              ? toolName
              : "系统"}
        </span>
        {message.role === "assistant" ? (
          <AcpCopyButton text={message.text} />
        ) : null}
      </header>
      {message.role === "assistant" ? (
        <div className="acp-message-body is-rich">
          <AcpRichText text={message.text} />
        </div>
      ) : (
        <div className="acp-message-body">{message.text}</div>
      )}
    </article>
  );
});

function initialSnapshot(): AcpSnapshot {
  return {
    phase: "connecting",
    busy: false,
    messages: [],
    toolCalls: [],
    version: 0,
  };
}

export default function AcpSessionView({
  session,
  visible,
  focused,
  focusRequest,
  running,
  busy,
  onExit,
  onConnection,
  onPromptLine,
  onOutputActivity,
  onUserInput,
}: Props) {
  const [snapshot, setSnapshot] = useState<AcpSnapshot>(initialSnapshot);
  const [pendingConfigValues, setPendingConfigValues] = useState<
    Record<string, string>
  >({});
  const [actionError, setActionError] = useState<string | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [readingSnapshot, setReadingSnapshot] = useState(false);
  const retrySnapshotRef = useRef<() => Promise<void>>(async () => {});
  const [respondingPerm, setRespondingPerm] = useState(false);
  const [atBottom, setAtBottom] = useState(true);
  const [cancelIntent, setCancelIntent] = useState<CancelIntent | null>(null);
  const [expiredCancel, setExpiredCancel] = useState<string | null>(null);
  const cancelIntentRef = useRef<CancelIntent | null>(null);
  const snapshotRef = useRef(snapshot);
  const sessionEpochRef = useRef(0);
  const applySnapshotRef = useRef<(next: AcpSnapshot) => void>(() => {});

  const versionRef = useRef(0);
  const feedRef = useRef<HTMLDivElement | null>(null);
  const followBottomRef = useRef(true);
  const lastScrollTopRef = useRef(0);
  const scrollFrameRef = useRef(0);
  const firstConfigSelectRef = useRef<HTMLSelectElement | null>(null);
  const current = useRef({
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
  });
  current.current = {
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
  };

  useEffect(() => {
    let disposed = false;
    let exited = false;
    let reading = false;
    sessionEpochRef.current += 1;
    cancelIntentRef.current = null;
    setCancelIntent(null);
    snapshotRef.current = initialSnapshot();
    versionRef.current = 0;
    followBottomRef.current = true;
    lastScrollTopRef.current = 0;
    setAtBottom(true);
    setPendingConfigValues({});
    setSnapshot(initialSnapshot());
    setActionError(null);
    setReadError(null);
    setReadingSnapshot(false);
    current.current.onConnection(session.id, "connecting", null);

    const applySnapshot = (next: AcpSnapshot, fromLiveEvent: boolean) => {
      if (disposed || next.version < versionRef.current) return;
      if (exited && next.phase !== "exited" && next.phase !== "error") return;
      if (next.phase === "exited") exited = true;
      const changed = next.version > versionRef.current;
      versionRef.current = next.version;
      snapshotRef.current = next;
      if (
        !next.busy ||
        next.phase !== "ready" ||
        next.activeTurnId !== cancelIntentRef.current?.turnId
      ) {
        cancelIntentRef.current = null;
        setCancelIntent(null);
      }
      setSnapshot(next);
      if (changed) {
        setPendingConfigValues((prev) => {
          const keys = Object.keys(prev);
          if (keys.length === 0) return prev;
          if (next.error) return {};
          const remaining: Record<string, string> = {};
          for (const key of keys) {
            const matched = next.configOptions?.find((opt) => opt.id === key);
            if (matched && matched.currentValue !== prev[key]) {
              remaining[key] = prev[key];
            }
          }
          return Object.keys(remaining).length === keys.length
            ? prev
            : remaining;
        });
      }
      current.current.onConnection(session.id, next.phase, next.error ?? null);
      if (fromLiveEvent && changed && (next.busy || next.messages.length > 0)) {
        current.current.onOutputActivity?.(session.id, "acp-update");
      }
    };
    applySnapshotRef.current = (next) => applySnapshot(next, false);

    let unlistenState: (() => void) | undefined;
    let unlistenExit: (() => void) | undefined;

    void Promise.all([
      import("@tauri-apps/api/core"),
      import("@tauri-apps/api/event"),
    ])
      .then(async ([{ invoke }, { listen }]) => {
        if (disposed) return;
        const stopState = await listen<AcpSnapshot>(
          `acp-state-${session.id}`,
          (event) => {
            applySnapshot(event.payload, true);
          },
        );
        if (disposed) {
          stopState();
          return;
        }
        unlistenState = stopState;

        const stopExit = await listen<SessionExit>(
          `session-exit-${session.id}`,
          (event) => {
            if (!disposed) {
              exited = true;
              const next = {
                ...snapshotRef.current,
                phase: "exited" as const,
                busy: false,
                pendingPermission: null,
                exitReason: event.payload.reason,
              };
              applySnapshot(next, false);
              current.current.onExit(session.id, event.payload.reason);
            }
          },
        );
        if (disposed) {
          stopExit();
          return;
        }
        unlistenExit = stopExit;

        const readSnapshot = async () => {
          if (disposed || reading) return;
          reading = true;
          setReadingSnapshot(true);
          let timer: ReturnType<typeof setTimeout> | undefined;
          try {
            const next = await Promise.race([
              invoke<AcpSnapshot>("acp_snapshot", { sessionId: session.id }),
              new Promise<never>((_, reject) => {
                timer = setTimeout(
                  () =>
                    reject(
                      new Error("读取会话超时，请重试；不会重新启动 DSH。"),
                    ),
                  SNAPSHOT_WAIT_MS,
                );
              }),
            ]);
            if (disposed) return;
            setReadError(null);
            applySnapshot(next, false);
          } catch (error: unknown) {
            if (disposed || exited) return;
            const message =
              error instanceof Error ? error.message : String(error);
            setReadError(message);
            current.current.onConnection(session.id, "error", message);
          } finally {
            clearTimeout(timer);
            reading = false;
            if (!disposed) setReadingSnapshot(false);
          }
        };
        retrySnapshotRef.current = readSnapshot;
        await readSnapshot();
      })
      .catch((error: unknown) => {
        if (disposed) return;
        const message =
          error instanceof Error ? error.message : String(error ?? "加载失败");
        setActionError(message);
        const failed = {
          ...snapshotRef.current,
          phase: "error" as const,
          error: message,
        };
        snapshotRef.current = failed;
        setSnapshot(failed);
        current.current.onConnection(session.id, "error", message);
      });

    return () => {
      disposed = true;
      retrySnapshotRef.current = async () => {};
      sessionEpochRef.current += 1;
      unlistenState?.();
      unlistenExit?.();
    };
  }, [session.id]);

  const cancelAt =
    running && snapshot.busy && snapshot.phase === "ready"
      ? (snapshot.cancelRequestedAtMs ??
        (cancelIntent?.sessionId === session.id &&
        cancelIntent.turnId === snapshot.activeTurnId
          ? cancelIntent.atMs
          : null))
      : null;
  const stopping = cancelAt !== null;
  const cancelKey = stopping
    ? `${session.id}:${snapshot.activeTurnId}:${cancelAt}`
    : null;
  const stopUnconfirmed =
    stopping &&
    (expiredCancel === cancelKey || Date.now() - cancelAt >= CANCEL_WAIT_MS);
  useEffect(() => {
    if (cancelKey === null || cancelAt === null) return;
    const timer = setTimeout(
      () => setExpiredCancel(cancelKey),
      Math.max(0, CANCEL_WAIT_MS - (Date.now() - cancelAt)),
    );
    return () => clearTimeout(timer);
  }, [cancelKey, cancelAt]);

  const scrollToBottom = useCallback((forceFollow = false) => {
    if (forceFollow) {
      followBottomRef.current = true;
      setAtBottom(true);
    }
    const snapFeedToBottom = () => {
      const feed = feedRef.current;
      if (!feed) return;
      feed.scrollTop = feed.scrollHeight;
      lastScrollTopRef.current = feed.scrollTop;
    };
    snapFeedToBottom();
    cancelAnimationFrame(scrollFrameRef.current);
    scrollFrameRef.current = requestAnimationFrame(() => {
      scrollFrameRef.current = 0;
      if (feedRef.current && followBottomRef.current) {
        snapFeedToBottom();
      }
    });
  }, []);

  useEffect(() => {
    return () => cancelAnimationFrame(scrollFrameRef.current);
  }, []);

  useEffect(() => {
    const feed = feedRef.current;
    if (!feed || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (visible && followBottomRef.current) {
        scrollToBottom(false);
      }
    });
    observer.observe(feed);
    return () => observer.disconnect();
  }, [visible, scrollToBottom]);

  useEffect(() => {
    if (visible && followBottomRef.current) {
      scrollToBottom(false);
    }
  }, [
    visible,
    scrollToBottom,
    snapshot.busy,
    snapshot.messages,
    snapshot.toolCalls,
    snapshot.timeline,
    snapshot.pendingPermission,
    snapshot.configOptions,
    snapshot.error,
    actionError,
    snapshot.phase,
  ]);

  const handleSendPrompt = useCallback(
    async (text: string, images: AcpImageAttachment[]): Promise<boolean> => {
      const epoch = sessionEpochRef.current;
      followBottomRef.current = true;
      setAtBottom(true);
      setActionError(null);
      current.current.onUserInput?.(session.id);
      if (text) {
        current.current.onPromptLine?.(session.id, text);
      }
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        if (sessionEpochRef.current !== epoch) return false;
        if (images.length > 0) {
          await invoke("acp_send_prompt", {
            sessionId: session.id,
            text,
            images,
          });
        } else {
          await invoke("acp_send_prompt", { sessionId: session.id, text });
        }
        if (sessionEpochRef.current !== epoch) return false;
        scrollToBottom(true);
        return true;
      } catch (error) {
        if (sessionEpochRef.current !== epoch) return false;
        setActionError(error instanceof Error ? error.message : String(error));
        return false;
      }
    },
    [session.id, scrollToBottom],
  );

  const handleCancelTurn = useCallback(async () => {
    const state = snapshotRef.current;
    if (!running || !state.busy || state.phase !== "ready") return;
    const turnId = state.activeTurnId;
    if (turnId == null) {
      setActionError(
        "无法确认当前轮次，请重新接回会话后核实；未发送停止请求。",
      );
      return;
    }
    if (
      state.cancelRequestedAtMs != null ||
      (cancelIntentRef.current?.sessionId === session.id &&
        cancelIntentRef.current.turnId === turnId)
    )
      return;
    const intent = { sessionId: session.id, turnId, atMs: Date.now() };
    const epoch = sessionEpochRef.current;
    const apply = applySnapshotRef.current;
    cancelIntentRef.current = intent;
    setCancelIntent(intent);
    setActionError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (epoch !== sessionEpochRef.current) return;
      const next = await invoke<AcpSnapshot | undefined>("acp_cancel_turn", {
        sessionId: session.id,
        turnId,
      });
      if (next && epoch === sessionEpochRef.current) apply(next);
    } catch (error) {
      if (
        epoch !== sessionEpochRef.current ||
        cancelIntentRef.current !== intent ||
        snapshotRef.current.activeTurnId !== turnId ||
        !snapshotRef.current.busy
      )
        return;
      if (snapshotRef.current.cancelRequestedAtMs == null) {
        cancelIntentRef.current = null;
        setCancelIntent(null);
      }
      setActionError(error instanceof Error ? error.message : String(error));
    }
  }, [session.id, running]);

  const handleFocusConfig = useCallback(() => {
    firstConfigSelectRef.current?.focus();
  }, []);

  async function respondPermission(optionId: string | null) {
    const perm = snapshot.pendingPermission;
    if (!perm || respondingPerm || stopping || cancelIntentRef.current) return;
    setRespondingPerm(true);
    setActionError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("acp_respond_permission", {
        sessionId: session.id,
        requestId: perm.requestId,
        optionId,
      });
    } catch (error) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setRespondingPerm(false);
    }
  }

  const switchingConfig = Object.keys(pendingConfigValues).length > 0;

  async function changeConfigOption(configId: string, value: string) {
    if (pendingConfigValues[configId] !== undefined) return;
    setPendingConfigValues((prev) => ({ ...prev, [configId]: value }));
    setActionError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("acp_set_config_option", {
        sessionId: session.id,
        configId,
        value,
      });
    } catch (error) {
      setPendingConfigValues((prev) => {
        const next = { ...prev };
        delete next[configId];
        return next;
      });
      setActionError(error instanceof Error ? error.message : String(error));
    }
  }

  const usageLabel = formatUsageLabel(snapshot.usage);
  const retention = snapshot.historyRetention;
  const feedEntries = useMemo(() => resolveFeedEntries(snapshot), [snapshot]);
  const lastAssistantText = useMemo(() => {
    for (let i = snapshot.messages.length - 1; i >= 0; i -= 1) {
      if (snapshot.messages[i].role === "assistant") {
        return snapshot.messages[i].text;
      }
    }
    return null;
  }, [snapshot.messages]);

  const statusText =
    !running || snapshot.phase === "exited"
      ? "ACP 会话已结束，对话记录保留在下方"
      : readError
        ? "暂时无法读取会话状态，请重新读取会话。"
        : snapshot.phase === "connecting"
          ? "正在连接 DeepSeek Harness (ACP)…"
          : snapshot.phase === "error"
            ? "ACP 连接遇到错误"
            : stopping
              ? stopUnconfirmed
                ? "尚未确认停止，可继续查看输出；需要结束进程时请使用结束会话。"
                : "正在停止本轮，等待 DSH 确认…"
              : snapshot.pendingPermission
                ? "等待你的确认，请核对下方操作。"
                : snapshot.busy
                  ? "Agent 正在思考与执行工具…（Esc 停止）"
                  : "ACP 已就绪 · Enter 发送 · Shift+Enter 换行 · ↑↓ 历史指令";

  return (
    <div
      className="acp-view"
      aria-label="ACP 会话面板"
      onKeyDown={(event) => {
        if (
          event.key === "Escape" &&
          snapshot.busy &&
          running &&
          !(event.target instanceof HTMLSelectElement)
        ) {
          event.preventDefault();
          void handleCancelTurn();
        }
      }}
    >
      <div className="terminal-toolbar">
        <span role="status">{statusText}</span>
        <div className="terminal-actions">
          {usageLabel ? (
            <span className="acp-usage-badge" aria-label="上下文占用">
              {usageLabel}
            </span>
          ) : null}
          {snapshot.busy && running ? (
            <button
              type="button"
              className="danger-button"
              disabled={stopping}
              onClick={() => void handleCancelTurn()}
            >
              {stopping
                ? stopUnconfirmed
                  ? "等待停止确认"
                  : "正在停止…"
                : "停止本轮"}
            </button>
          ) : null}
        </div>
      </div>

      {snapshot.configOptions?.length ? (
        <div className="acp-config-bar" role="group" aria-label="ACP 会话配置">
          {snapshot.configOptions.map((option, optIdx) => {
            const activeValue =
              pendingConfigValues[option.id] ?? option.currentValue;
            const activeChoice = option.choices.find(
              (choice) => choice.value === activeValue,
            );
            const ungrouped = option.choices.filter((c) => !c.group);
            const groupOrder: string[] = [];
            const byGroup = new Map<string, typeof option.choices>();
            for (const choice of option.choices) {
              if (!choice.group) continue;
              if (!byGroup.has(choice.group)) {
                groupOrder.push(choice.group);
                byGroup.set(choice.group, []);
              }
              byGroup.get(choice.group)!.push(choice);
            }
            return (
              <label key={option.id} className="acp-config-item">
                <span>
                  {option.category === "model"
                    ? "模型"
                    : option.category === "thought_level"
                      ? "思考强度"
                      : option.name}
                </span>
                <select
                  ref={optIdx === 0 ? firstConfigSelectRef : undefined}
                  className="acp-config-select"
                  aria-label={option.name}
                  title={activeChoice?.name ?? activeValue}
                  value={activeValue}
                  disabled={
                    !running ||
                    busy ||
                    switchingConfig ||
                    snapshot.phase !== "ready" ||
                    snapshot.busy
                  }
                  onChange={(event) =>
                    void changeConfigOption(option.id, event.target.value)
                  }
                >
                  {!activeChoice && activeValue ? (
                    <option key={`cur-${activeValue}`} value={activeValue}>
                      {activeValue}
                    </option>
                  ) : null}
                  {ungrouped.map((choice) => (
                    <option
                      key={`opt-${choice.value}`}
                      value={choice.value}
                      title={choice.description ?? undefined}
                    >
                      {choice.name}
                    </option>
                  ))}
                  {groupOrder.map((group) => (
                    <optgroup key={`grp-${group}`} label={group}>
                      {byGroup.get(group)!.map((choice) => (
                        <option
                          key={`opt-${choice.value}`}
                          value={choice.value}
                          title={choice.description ?? undefined}
                        >
                          {choice.name}
                        </option>
                      ))}
                    </optgroup>
                  ))}
                </select>
              </label>
            );
          })}
        </div>
      ) : null}

      {readError ? (
        <div className="terminal-problem" role="alert">
          <span>{readError}</span>
          <button
            type="button"
            className="ghost-button"
            disabled={readingSnapshot}
            onClick={() => void retrySnapshotRef.current()}
          >
            {readingSnapshot ? "正在读取…" : "重新读取会话"}
          </button>
        </div>
      ) : null}

      {snapshot.phase === "error" ? (
        <p className="terminal-problem">
          未能连接或恢复原会话。请先结束此会话，再从历史记录选择原对话重试；也可以新开会话。
        </p>
      ) : null}

      {snapshot.error || actionError ? (
        <div className="terminal-problem" role="alert">
          <span>{actionError ?? snapshot.error}</span>
          <button
            type="button"
            className="ghost-button"
            onClick={() => setActionError(null)}
          >
            关闭
          </button>
        </div>
      ) : null}

      {retention &&
      (snapshot.messages.length >= retention.messageLimit ||
        snapshot.toolCalls.length >= retention.toolCallLimit ||
        retention.droppedMessages > 0 ||
        retention.droppedToolCalls > 0 ||
        retention.textTruncated) ? (
        <p className="terminal-problem" aria-label="对话显示范围">
          当前窗口最多保留最近 {retention.messageLimit} 条消息、
          {retention.toolCallLimit} 个工具记录； 已省略{" "}
          {retention.droppedMessages} 条消息、{retention.droppedToolCalls}{" "}
          个工具记录。
          {retention.textTruncated ? "部分过长内容已截短。" : ""}
          此提示仅说明窗口显示范围，不代表 DSH 的完整会话历史。
        </p>
      ) : null}

      <div className="acp-feed-wrap">
        <div
          className="acp-feed"
          ref={feedRef}
          aria-live="polite"
          onScroll={(event) => {
            const el = event.currentTarget;
            const nearBottom =
              el.scrollHeight - el.scrollTop - el.clientHeight <= 24;
            if (nearBottom) {
              followBottomRef.current = true;
              setAtBottom(true);
            } else if (
              el.scrollTop < lastScrollTopRef.current - 1 ||
              (lastScrollTopRef.current === 0 && el.scrollTop > 0)
            ) {
              followBottomRef.current = false;
              setAtBottom(false);
            }
            lastScrollTopRef.current = el.scrollTop;
          }}
        >
          {!feedEntries.length ? (
            <div className="acp-empty">
              {!running || snapshot.phase === "exited" ? (
                <p>会话已结束，本窗口暂无可显示的消息。</p>
              ) : readError || snapshot.phase === "error" ? (
                <p>会话尚未就绪，请按上方提示处理。</p>
              ) : snapshot.phase === "connecting" ? (
                <p>正在初始化 DeepSeek Harness ACP 会话…</p>
              ) : (
                <p>
                  已通过原生 ACP 协议连接 {session.toolName}
                  ，直接输入任务即可开始协作。
                </p>
              )}
            </div>
          ) : null}

          {feedEntries.map((entry, entryIdx) =>
            entry.kind === "tool" ? (
              <AcpToolCard key={`tool-${entry.item.id}`} call={entry.item} />
            ) : (
              <AcpMessageRow
                key={`msg-${entry.item.id}`}
                message={entry.item}
                toolName={session.toolName}
                isActiveThought={
                  entry.item.role === "thought" &&
                  snapshot.busy &&
                  entryIdx === feedEntries.length - 1
                }
              />
            ),
          )}
        </div>

        {!atBottom ? (
          <button
            type="button"
            className="acp-float-scroll"
            aria-label="回到底部"
            onClick={() => scrollToBottom(true)}
          >
            ↓ 回到底部
          </button>
        ) : null}
      </div>

      {snapshot.pendingPermission ? (
        <section
          className="acp-permission-bar"
          role="region"
          aria-label="权限确认"
        >
          <div className="acp-permission-copy">
            <strong>{snapshot.pendingPermission.title}</strong>
            {snapshot.pendingPermission.description ? (
              <p>{snapshot.pendingPermission.description}</p>
            ) : null}
          </div>
          <div className="acp-permission-actions">
            {snapshot.pendingPermission.options.length ? (
              snapshot.pendingPermission.options.map((option) => (
                <button
                  key={option.optionId}
                  type="button"
                  className={
                    option.kind.startsWith("reject")
                      ? "danger-button"
                      : "primary-button"
                  }
                  disabled={respondingPerm || stopping}
                  onClick={() => void respondPermission(option.optionId)}
                >
                  {option.name}
                </button>
              ))
            ) : (
              <button
                type="button"
                className="danger-button"
                disabled={respondingPerm || stopping}
                onClick={() => void respondPermission(null)}
              >
                拒绝
              </button>
            )}
          </div>
        </section>
      ) : null}

      <AcpComposer
        sessionId={session.id}
        phase={readError ? "error" : snapshot.phase}
        running={running}
        busy={busy}
        modelBusy={snapshot.busy}
        visible={visible}
        focused={focused}
        focusRequest={focusRequest}
        availableCommands={snapshot.availableCommands ?? []}
        lastAssistantText={lastAssistantText}
        onSendPrompt={handleSendPrompt}
        onCancelTurn={handleCancelTurn}
        onFocusConfig={handleFocusConfig}
        onActionError={setActionError}
      />
    </div>
  );
}
