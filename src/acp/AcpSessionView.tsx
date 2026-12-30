import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ConnectionPhase } from "../terminal/sessionTransport";
import type { SessionExit, SessionInfo } from "../terminal/types";
import type { FileReferenceRequest } from "../files/ProjectFiles";
import type { ManualHandoffDraftRequest } from "../handoff/manualHandoff";
import AcpComposer from "./AcpComposer";
import { ElapsedTimer } from "../shared/liveIndicators";
import AcpRichText, {
  AcpCopyButton,
  AcpDiffBlock,
  extractToolDiff,
} from "./AcpRichText";
import type {
  AcpApprovalShadowAudit,
  AcpApprovalShadowDecision,
  AcpApprovalShadowFailureReason,
  AcpImageAttachment,
  AcpMessage,
  AcpPermissionAction,
  AcpPermissionOption,
  AcpPolicyShadowSnapshot,
  AcpSnapshot,
  AcpToolCall,
  AcpUsage,
} from "./types";
import { isReactImeComposing } from "../keyboard";
import { computeFeedWindow } from "./feedWindow";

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
  onSnapshot?: (snapshot: AcpSnapshot) => void;
  fileReference?: FileReferenceRequest;
  handoffDraft?: ManualHandoffDraftRequest;
};

type CancelIntent = { sessionId: string; turnId: number; atMs: number };
type StandardPermissionKind = Exclude<AcpPermissionAction, "cancel">;
const CANCEL_WAIT_MS = 10_000;

const VIRTUAL_FEED_THRESHOLD = 80;
const VIRTUAL_FEED_OVERSCAN = 6;
/** Must match the flex row gap of .acp-feed. */
const FEED_ROW_GAP = 14;

type MeasureEntryRef = (element: HTMLElement | null) => void;

function permissionOptionIdsAreValidAndUnique(
  options: AcpPermissionOption[],
): boolean {
  const seen = new Set<string>();
  for (const option of options) {
    if (!option.optionId.trim() || seen.has(option.optionId)) {
      return false;
    }
    seen.add(option.optionId);
  }
  return true;
}

function isStandardPermissionKind(
  kind: string | null | undefined,
): kind is StandardPermissionKind {
  return (
    kind === "allow_once" ||
    kind === "allow_always" ||
    kind === "reject_once" ||
    kind === "reject_always"
  );
}

function uniquePermissionOption(
  options: AcpPermissionOption[],
  kind: StandardPermissionKind,
): AcpPermissionOption | null {
  if (!permissionOptionIdsAreValidAndUnique(options)) return null;
  const matches = options.filter((option) => option.kind === kind);
  return matches.length === 1 ? matches[0] : null;
}

function permissionScopeLabel(kind: StandardPermissionKind): string {
  if (kind === "allow_once") return "单次允许";
  if (kind === "reject_once") return "单次拒绝";
  if (kind === "allow_always") return "持续允许（范围由 CLI 管理）";
  return "持续拒绝（范围由 CLI 管理）";
}

const SHADOW_FAILURE_REASON_LABELS: Record<
  AcpApprovalShadowFailureReason,
  string
> = {
  missingOptionIdentities: "缺少权限选项标识",
  invalidOptionIdentities: "权限选项标识无效或重复",
  unsupportedOptionKind: "存在不支持的选项类型",
  permanentOptionPresent: "存在长期授权选项",
  noAllowOnceOption: "没有单次允许选项",
  ambiguousAllowOnce: "单次允许选项不唯一",
  missingTrustedStructuredScope: "缺少可信结构化范围",
  noMatchingPolicy: "没有匹配策略",
  ambiguousPolicies: "匹配到多条策略",
};

function shadowDecisionLabel(decision: AcpApprovalShadowDecision): string {
  if (decision.kind === "shadowDisabled") return "影子模式关闭";
  if (decision.kind === "failedClosed") {
    return `失败关闭（${SHADOW_FAILURE_REASON_LABELS[decision.reason]}）`;
  }
  return `仅影子命中（${decision.policyId}）`;
}

function policySummaryText(snapshot: AcpPolicyShadowSnapshot): string {
  const autoResponse = snapshot.automaticResponseSupported ? "可用" : "不支持";
  const trustedScope = snapshot.trustedScopeAvailable ? "可用" : "不可用";
  return [
    `策略 ${snapshot.policies.length} 条`,
    `revision ${snapshot.revision}`,
    `自动响应能力：${autoResponse}`,
    `可信范围：${trustedScope}`,
  ].join(" · ");
}

function shadowAuditSummaryText(audit: AcpApprovalShadowAudit | null): string {
  if (!audit) return "最新对应影子审计：尚未记录 · autoResponseSent=false";
  const autoResponseSent = audit.autoResponseSent ? "true" : "false";
  return [
    `最新对应影子审计：${shadowDecisionLabel(audit.decision)}`,
    `autoResponseSent=${autoResponseSent}`,
  ].join(" · ");
}

function latestShadowAudit(
  snapshot: AcpPolicyShadowSnapshot | null,
  sessionId: string,
  requestId: string | null,
): AcpApprovalShadowAudit | null {
  if (!snapshot || !requestId) return null;
  for (let index = snapshot.audits.length - 1; index >= 0; index -= 1) {
    const audit = snapshot.audits[index];
    if (audit.sessionId === sessionId && audit.requestId === requestId) {
      return audit;
    }
  }
  return null;
}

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

function toolStatusGlyph(status: string): string {
  switch (status) {
    case "pending":
    case "in_progress":
    case "running":
      return "◌";
    case "completed":
      return "✓";
    case "failed":
    case "error":
      return "✗";
    default:
      return "•";
  }
}

function classifyToolCall(call: AcpToolCall): {
  tag: string;
  targetHint: string | null;
} {
  const safeKind = (call.kind ?? "").trim().toLowerCase();
  const safeName = (call.name ?? "").trim().toLowerCase();
  const safeTitle = call.title ?? "";

  let tag = "工具";
  if (safeKind === "read") tag = "读取";
  else if (safeKind === "edit" || safeKind === "delete" || safeKind === "move")
    tag = "编辑";
  else if (safeKind === "execute") tag = "执行";
  else if (safeKind === "search") tag = "搜索";
  else if (safeKind === "fetch") tag = "联网";
  else {
    const hint = `${safeName} ${safeTitle}`.toLowerCase();
    if (
      /(?:^|[^a-z])(web_?search|web_?fetch|fetch|http|crawl|url)(?:$|[^a-z])/.test(
        hint,
      )
    ) {
      tag = "联网";
    } else if (
      /(?:^|[^a-z])(read|read_file|view|get_file|cat|list_dir|list_directory)(?:$|[^a-z])/.test(
        hint,
      )
    ) {
      tag = "读取";
    } else if (
      /(?:^|[^a-z])(edit|write|patch|replace|delete|remove|move)(?:$|[^a-z])/.test(
        hint,
      )
    ) {
      tag = "编辑";
    } else if (
      /(?:^|[^a-z])(pwsh|bash|shell|exec|terminal|cmd|run_command)(?:$|[^a-z])/.test(
        hint,
      )
    ) {
      tag = "执行";
    } else if (
      /(?:^|[^a-z])(search|grep|find|rg|glob|ripgrep)(?:$|[^a-z])/.test(hint)
    ) {
      tag = "搜索";
    }
  }

  let targetHint: string | null = null;
  if (call.input) {
    try {
      const parsed = JSON.parse(call.input) as Record<string, unknown>;
      if (parsed && typeof parsed === "object") {
        const candidate =
          parsed.file_path ??
          parsed.path ??
          parsed.command ??
          parsed.script ??
          parsed.query ??
          parsed.pattern ??
          parsed.url;
        if (typeof candidate === "string") {
          const rawLines = candidate.replace(/\r\n?/g, "\n").split("\n");
          const firstLine = rawLines[0].trim();
          if (firstLine && firstLine !== safeTitle.trim()) {
            const truncated =
              firstLine.length > 64 ? `${firstLine.slice(0, 61)}…` : firstLine;
            targetHint =
              rawLines.length > 1
                ? `${truncated} (+${rawLines.length - 1}行)`
                : truncated;
          }
        }
      }
    } catch {
      // 非 JSON 参数仅保留标题展示
    }
  }

  return { tag, targetHint };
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

function formatProjectTail(projectPath: string): string {
  const clean = projectPath.replace(/[\\/]+$/, "");
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? projectPath;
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

const AcpToolCard = memo(function AcpToolCard({
  call,
  measureRef,
  expanded,
  onExpand,
}: {
  call: AcpToolCall;
  measureRef?: MeasureEntryRef;
  expanded: boolean;
  onExpand: (id: string, open: boolean) => void;
}) {
  const toolDiff = useMemo(
    () => extractToolDiff(call.title, call.input, call.detail),
    [call.title, call.input, call.detail],
  );
  const { tag, targetHint } = useMemo(() => classifyToolCall(call), [call]);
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
      ref={measureRef}
      onToggle={(event) => onExpand(call.id, event.currentTarget.open)}
    >
      <summary className="acp-tool-summary">
        <span className="acp-tool-summary-main">
          <span
            className={`acp-tool-glyph is-${call.status}`}
            aria-hidden="true"
          >
            {toolStatusGlyph(call.status)}
          </span>
          <span className="acp-tool-tag" aria-hidden="true">
            {tag}
          </span>
          <span className="acp-tool-title">{call.title}</span>
          {targetHint ? (
            <span className="acp-tool-target" title={targetHint}>
              {targetHint}
            </span>
          ) : null}
        </span>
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
  measureRef,
  expanded,
  onExpand,
}: {
  message: AcpMessage;
  toolName: string;
  isActiveThought: boolean;
  measureRef?: MeasureEntryRef;
  expanded: boolean;
  onExpand: (id: string, open: boolean) => void;
}) {
  if (message.role === "thought") {
    return (
      <details
        className="acp-thought-card"
        open={expanded}
        ref={measureRef}
        onToggle={(event) => onExpand(message.id, event.currentTarget.open)}
      >
        <summary className="acp-thought-summary">
          <span className="acp-thought-glyph" aria-hidden="true">
            {isActiveThought ? "◌" : expanded ? "▾" : "▸"}
          </span>
          <span>{isActiveThought ? "正在思考…" : "思考过程"}</span>
        </summary>
        <div className="acp-thought-body">
          <AcpRichText text={message.text} />
        </div>
      </details>
    );
  }

  return (
    <article className={`acp-message is-${message.role}`} ref={measureRef}>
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
  onSnapshot,
  fileReference,
  handoffDraft,
}: Props) {
  const [snapshot, setSnapshot] = useState<AcpSnapshot>(initialSnapshot);
  const [expandedRows, setExpandedRows] = useState(() => new Set<string>());
  const setRowExpanded = useCallback((key: string, open: boolean) => {
    setExpandedRows((previous) => {
      if (previous.has(key) === open) return previous;
      const next = new Set(previous);
      if (open) next.add(key);
      else next.delete(key);
      return next;
    });
  }, []);
  const expandTool = useCallback(
    (id: string, open: boolean) => {
      setRowExpanded(`tool-${id}`, open);
    },
    [setRowExpanded],
  );
  const expandThought = useCallback(
    (id: string, open: boolean) => {
      setRowExpanded(`msg-${id}`, open);
    },
    [setRowExpanded],
  );
  const [pendingConfigValues, setPendingConfigValues] = useState<
    Record<string, string>
  >({});
  const [actionError, setActionError] = useState<string | null>(null);
  const [respondingPerm, setRespondingPerm] = useState(false);
  const [policySnapshot, setPolicySnapshot] =
    useState<AcpPolicyShadowSnapshot | null>(null);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const [atBottom, setAtBottom] = useState(true);
  const [viewport, setViewport] = useState({ scrollTop: 0, height: 0 });
  const sessionIdRef = useRef(session.id);
  const visibleRef = useRef(visible);
  sessionIdRef.current = session.id;
  visibleRef.current = visible;
  const [, setMeasureVersion] = useState(0);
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
  const scrollViewportFrameRef = useRef(0);
  const readingPositionRef = useRef<number | null>(null);
  const restoreReadingRef = useRef(false);
  const entryHeightsRef = useRef(new Map<string, number>());
  const entryNodesRef = useRef(new Map<string, HTMLElement>());
  const entryKeyByNodeRef = useRef(new WeakMap<Element, string>());
  const entryObserverRef = useRef<ResizeObserver | null>(null);
  const measureCallbacksRef = useRef(new Map<string, MeasureEntryRef>());
  const firstConfigSelectRef = useRef<HTMLSelectElement | null>(null);
  const current = useRef({
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
    onSnapshot,
  });
  current.current = {
    onExit,
    onConnection,
    onPromptLine,
    onOutputActivity,
    onUserInput,
    onSnapshot,
  };

  useLayoutEffect(() => {
    followBottomRef.current = true;
    lastScrollTopRef.current = 0;
    readingPositionRef.current = null;
    restoreReadingRef.current = false;
    cancelAnimationFrame(scrollFrameRef.current);
    scrollFrameRef.current = 0;
    cancelAnimationFrame(scrollViewportFrameRef.current);
    scrollViewportFrameRef.current = 0;
    setViewport((previous) =>
      previous.scrollTop === 0 && previous.height === 0
        ? previous
        : { scrollTop: 0, height: 0 },
    );
    setAtBottom(true);
  }, [session.id]);

  useEffect(() => {
    let disposed = false;
    sessionEpochRef.current += 1;
    setExpandedRows(new Set());
    entryHeightsRef.current.clear();
    cancelIntentRef.current = null;
    setCancelIntent(null);
    snapshotRef.current = initialSnapshot();
    versionRef.current = 0;
    setPendingConfigValues({});
    setSnapshot(initialSnapshot());
    setActionError(null);
    setPolicySnapshot(null);
    setPolicyError(null);
    current.current.onConnection(session.id, "connecting", null);

    const applySnapshot = (next: AcpSnapshot, fromLiveEvent: boolean) => {
      if (disposed || next.version < versionRef.current) return;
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
      current.current.onSnapshot?.(next);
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
              current.current.onExit(session.id, event.payload.reason);
            }
          },
        );
        if (disposed) {
          stopExit();
          return;
        }
        unlistenExit = stopExit;

        const initial = await invoke<AcpSnapshot>("acp_snapshot", {
          sessionId: session.id,
        });
        applySnapshot(initial, false);
      })
      .catch((error: unknown) => {
        if (disposed) return;
        const message =
          error instanceof Error ? error.message : String(error ?? "加载失败");
        setActionError(message);
        current.current.onConnection(session.id, "error", message);
      });

    return () => {
      disposed = true;
      sessionEpochRef.current += 1;
      unlistenState?.();
      unlistenExit?.();
    };
  }, [session.id]);

  const pendingPermissionRequestId =
    snapshot.pendingPermission?.requestId ?? null;
  useEffect(() => {
    if (!pendingPermissionRequestId) return;
    let disposed = false;
    setPolicySnapshot(null);
    setPolicyError(null);
    void import("@tauri-apps/api/core").then(async ({ invoke }) => {
      try {
        const next = await invoke<AcpPolicyShadowSnapshot>(
          "acp_policy_shadow_snapshot",
        );
        if (!disposed) setPolicySnapshot(next);
      } catch (error: unknown) {
        if (disposed) return;
        setPolicyError(
          error instanceof Error ? error.message : String(error ?? "读取失败"),
        );
      }
    });
    return () => {
      disposed = true;
    };
  }, [pendingPermissionRequestId]);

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
    const sessionId = sessionIdRef.current;
    if (forceFollow) {
      followBottomRef.current = true;
      readingPositionRef.current = null;
      restoreReadingRef.current = false;
      setAtBottom(true);
    }
    const snapFeedToBottom = () => {
      const feed = feedRef.current;
      if (!feed || !visibleRef.current || sessionIdRef.current !== sessionId) {
        return;
      }
      feed.scrollTop = feed.scrollHeight;
      lastScrollTopRef.current = feed.scrollTop;
      if (!(feed.clientHeight > 0)) return;
      setViewport((previous) =>
        previous.scrollTop === feed.scrollTop &&
        previous.height === feed.clientHeight
          ? previous
          : { scrollTop: feed.scrollTop, height: feed.clientHeight },
      );
    };
    snapFeedToBottom();
    cancelAnimationFrame(scrollFrameRef.current);
    scrollFrameRef.current = 0;
    if (!visibleRef.current) return;
    scrollFrameRef.current = requestAnimationFrame(() => {
      scrollFrameRef.current = 0;
      if (sessionIdRef.current === sessionId && followBottomRef.current) {
        snapFeedToBottom();
      }
    });
  }, []);

  useEffect(() => {
    return () => {
      cancelAnimationFrame(scrollFrameRef.current);
      cancelAnimationFrame(scrollViewportFrameRef.current);
    };
  }, []);

  const syncViewport = useCallback(() => {
    const feed = feedRef.current;
    if (!feed || !visibleRef.current || !(feed.clientHeight > 0)) {
      return;
    }
    const next = { scrollTop: feed.scrollTop, height: feed.clientHeight };
    setViewport((previous) =>
      previous.scrollTop === next.scrollTop && previous.height === next.height
        ? previous
        : next,
    );
  }, []);

  const alignViewport = useCallback(() => {
    const feed = feedRef.current;
    if (!visibleRef.current || !feed) return;
    if (followBottomRef.current) {
      scrollToBottom(false);
      return;
    }
    if (feed.clientHeight <= 0) return;
    if (restoreReadingRef.current && readingPositionRef.current !== null) {
      // Hidden WebViews may reset scrollTop. Restore it only on reveal, not on resize.
      feed.scrollTop = Math.min(
        readingPositionRef.current,
        Math.max(0, feed.scrollHeight - feed.clientHeight),
      );
      lastScrollTopRef.current = readingPositionRef.current = feed.scrollTop;
    }
    restoreReadingRef.current = false;
    syncViewport();
  }, [scrollToBottom, syncViewport]);

  useLayoutEffect(() => {
    restoreReadingRef.current = readingPositionRef.current !== null;
    if (visible) alignViewport();
  }, [visible, session.id, alignViewport]);

  const recordEntryHeight = useCallback((key: string, height: number) => {
    if (!(height > 0)) return;
    const previous = entryHeightsRef.current.get(key);
    if (previous !== undefined && Math.abs(previous - height) < 0.5) return;
    entryHeightsRef.current.set(key, height);
    setMeasureVersion((value) => value + 1);
  }, []);

  const measureRefFor = useCallback(
    (key: string): MeasureEntryRef => {
      const cached = measureCallbacksRef.current.get(key);
      if (cached) return cached;
      const callback: MeasureEntryRef = (element) => {
        const previous = entryNodesRef.current.get(key);
        if (previous === element) return;
        if (previous) entryObserverRef.current?.unobserve(previous);
        if (!element) {
          entryNodesRef.current.delete(key);
          return;
        }
        entryNodesRef.current.set(key, element);
        entryKeyByNodeRef.current.set(element, key);
        entryObserverRef.current?.observe(element, { box: "border-box" });
        const rect = element.getBoundingClientRect();
        if (rect.height > 0) recordEntryHeight(key, rect.height);
      };
      measureCallbacksRef.current.set(key, callback);
      return callback;
    },
    [recordEntryHeight],
  );

  // Measure the scroll viewport as soon as the feed is laid out so a long
  // conversation is windowed from the first frame; ResizeObserver then keeps
  // the viewport and every rendered row measurement fresh.
  useLayoutEffect(() => {
    const feed = feedRef.current;
    if (!feed) return;
    let rowObserver: ResizeObserver | null = null;
    let feedObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      rowObserver = new ResizeObserver((entries) => {
        for (const entry of entries) {
          const key = entryKeyByNodeRef.current.get(entry.target);
          if (key)
            recordEntryHeight(key, entry.target.getBoundingClientRect().height);
        }
      });
      for (const node of entryNodesRef.current.values()) {
        rowObserver.observe(node, { box: "border-box" });
      }
      entryObserverRef.current = rowObserver;
      feedObserver = new ResizeObserver(alignViewport);
      feedObserver.observe(feed);
    }
    return () => {
      rowObserver?.disconnect();
      feedObserver?.disconnect();
      if (entryObserverRef.current === rowObserver) {
        entryObserverRef.current = null;
      }
    };
  }, [alignViewport, recordEntryHeight, session.id]);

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

  const respondPermission = useCallback(
    async (optionId: string | null) => {
      const perm = snapshot.pendingPermission;
      if (!perm || respondingPerm || stopping || cancelIntentRef.current)
        return;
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
    },
    [snapshot.pendingPermission, respondingPerm, stopping, session.id],
  );

  const respondPermissionAction = useCallback(
    async (action: AcpPermissionAction) => {
      const perm = snapshot.pendingPermission;
      if (!perm || respondingPerm || stopping || cancelIntentRef.current)
        return;
      setRespondingPerm(true);
      setActionError(null);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("acp_respond_permission_action", {
          sessionId: session.id,
          requestId: perm.requestId,
          action,
        });
      } catch (error) {
        setActionError(error instanceof Error ? error.message : String(error));
      } finally {
        setRespondingPerm(false);
      }
    },
    [snapshot.pendingPermission, respondingPerm, stopping, session.id],
  );

  useLayoutEffect(() => {
    const perm = snapshot.pendingPermission;
    if (
      !visible ||
      !focused ||
      !perm ||
      respondingPerm ||
      stopping ||
      cancelIntentRef.current
    ) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        !event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.repeat ||
        event.isComposing ||
        event.keyCode === 229
      ) {
        return;
      }
      if (event.code === "KeyY") {
        const approveOption = uniquePermissionOption(
          perm.options,
          "allow_once",
        );
        if (!approveOption) {
          setActionError(
            "当前没有唯一明确的单次允许选项，未发送批准，请人工核对。",
          );
          return;
        }
        event.preventDefault();
        void respondPermissionAction("allow_once");
      } else if (event.code === "KeyN") {
        event.preventDefault();
        void respondPermissionAction("reject_once");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    visible,
    focused,
    snapshot.pendingPermission,
    respondingPerm,
    stopping,
    respondPermissionAction,
  ]);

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
  const projectName = useMemo(
    () => formatProjectTail(session.projectPath),
    [session.projectPath],
  );
  const feedEntries = useMemo(() => resolveFeedEntries(snapshot), [snapshot]);
  // Windowing: rows near the last visible viewport render, with spacers
  // standing in for the rest. Unmeasured rows (including before first layout)
  // fall back to the estimate. Short feeds render everything.
  const feedKeys = useMemo(
    () =>
      feedEntries.map((entry) =>
        entry.kind === "tool"
          ? `tool-${entry.item.id}`
          : `msg-${entry.item.id}`,
      ),
    [feedEntries],
  );
  const virtualizeFeed = feedEntries.length > VIRTUAL_FEED_THRESHOLD;
  const feedWindow = virtualizeFeed
    ? computeFeedWindow(
        feedKeys,
        entryHeightsRef.current,
        viewport.scrollTop,
        viewport.height,
        FEED_ROW_GAP,
        VIRTUAL_FEED_OVERSCAN,
      )
    : { start: 0, end: feedEntries.length, lead: 0, tail: 0 };
  const windowStart = feedWindow.start;
  const windowEnd = feedWindow.end;
  const renderedEntries = virtualizeFeed
    ? feedEntries.slice(windowStart, windowEnd)
    : feedEntries;
  const lastAssistantText = useMemo(() => {
    for (let i = snapshot.messages.length - 1; i >= 0; i -= 1) {
      if (snapshot.messages[i].role === "assistant") {
        return snapshot.messages[i].text;
      }
    }
    return null;
  }, [snapshot.messages]);

  const statusText =
    snapshot.phase === "connecting"
      ? "正在连接 DeepSeek Harness (ACP)…"
      : snapshot.phase === "error"
        ? "ACP 连接遇到错误"
        : !running || snapshot.phase === "exited"
          ? "ACP 会话已结束，对话记录保留在下方"
          : stopping
            ? stopUnconfirmed
              ? "尚未确认停止，可继续查看输出；需要结束进程时请使用结束会话。"
              : "正在停止本轮，等待 DSH 确认…"
            : snapshot.pendingPermission
              ? "等待你的确认，请核对下方操作。"
              : snapshot.busy
                ? "Agent 正在思考与执行工具…（Esc 停止）"
                : "ACP 已就绪 · Enter 发送 · Shift+Enter 换行 · ↑↓ 历史指令";

  const statusTone =
    snapshot.phase === "error"
      ? "is-error"
      : !running || snapshot.phase === "exited"
        ? "is-exited"
        : snapshot.phase === "connecting"
          ? "is-connecting"
          : snapshot.busy
            ? "is-busy"
            : "is-ready";

  const pendingPermission = snapshot.pendingPermission;
  const pendingPermissionIdsValid = pendingPermission
    ? permissionOptionIdsAreValidAndUnique(pendingPermission.options)
    : false;
  const matchingShadowAudit = latestShadowAudit(
    policySnapshot,
    session.id,
    pendingPermissionRequestId,
  );
  const policySummary = policySnapshot
    ? policySummaryText(policySnapshot)
    : null;
  const shadowAuditSummary = shadowAuditSummaryText(matchingShadowAudit);

  const configControls = snapshot.configOptions?.length ? (
    <div className="acp-config-pills" role="group" aria-label="ACP 会话配置">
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
            <span className="acp-config-label">
              {option.category === "model"
                ? "模型"
                : option.category === "thought_level"
                  ? "思考"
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
  ) : null;

  return (
    <div
      className="acp-view"
      aria-label="ACP 会话面板"
      onKeyDown={(event) => {
        if (isReactImeComposing(event)) return;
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

      <div className="acp-feed-wrap">
        <div className="terminal-toolbar acp-status-bar">
          <div className="acp-status-left">
            <span
              className={`acp-status-dot ${statusTone}`}
              aria-hidden="true"
            />
            <span className="acp-status-text" role="status">
              {statusText}
            </span>
            <ElapsedTimer
              active={snapshot.busy && running}
              className="acp-turn-timer"
            />
          </div>
          <div className="terminal-actions">
            <span className="acp-workspace-chip" title={session.projectPath}>
              {projectName}
            </span>
            {usageLabel ? (
              <span className="acp-usage-badge" aria-label="上下文占用">
                {usageLabel}
              </span>
            ) : null}
          </div>
        </div>

        <div
          className="acp-feed"
          ref={feedRef}
          aria-live="polite"
          onScroll={(event) => {
            const el = event.currentTarget;
            if (!visibleRef.current || !(el.clientHeight > 0)) {
              return;
            }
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
            readingPositionRef.current = followBottomRef.current
              ? null
              : el.scrollTop;
            restoreReadingRef.current = false;
            lastScrollTopRef.current = el.scrollTop;
            // Coalesce viewport updates into one rAF so windowing never
            // re-renders faster than the next paint.
            if (scrollViewportFrameRef.current) return;
            const sessionId = sessionIdRef.current;
            scrollViewportFrameRef.current = requestAnimationFrame(() => {
              scrollViewportFrameRef.current = 0;
              if (sessionIdRef.current === sessionId) syncViewport();
            });
          }}
        >
          {!feedEntries.length ? (
            <div className="acp-empty">
              {snapshot.phase === "connecting" ? (
                <div className="acp-welcome">
                  <div className="acp-welcome-title">
                    <span className="acp-welcome-mark" aria-hidden="true">
                      ✦
                    </span>
                    <span>正在连接 {session.toolName}</span>
                  </div>
                  <p className="acp-welcome-copy">
                    正在初始化原生 ACP 会话与沙箱上下文…
                  </p>
                </div>
              ) : (
                <div className="acp-welcome">
                  <div className="acp-welcome-title">
                    <span className="acp-welcome-mark" aria-hidden="true">
                      ✦
                    </span>
                    <span>{session.toolName}</span>
                    <span className="acp-welcome-badge">ACP</span>
                  </div>
                  <p className="acp-welcome-copy">
                    直接在下方描述需求，模型可读取、检索与修改当前项目文件。
                  </p>
                  <div className="acp-welcome-hints">
                    <span>
                      <kbd>/</kbd> 斜杠命令
                    </span>
                    <span>
                      <kbd>@</kbd> 引用文件
                    </span>
                    <span>
                      <kbd>Ctrl+V</kbd> 粘贴截图
                    </span>
                    <span>
                      <kbd>Esc</kbd> 中断执行
                    </span>
                  </div>
                </div>
              )}
            </div>
          ) : null}

          {virtualizeFeed && windowStart > 0 ? (
            <div
              className="acp-feed-spacer"
              aria-hidden="true"
              style={{ height: feedWindow.lead }}
            />
          ) : null}
          {renderedEntries.map((entry, offset) => {
            const entryIdx = windowStart + offset;
            const measureRef = virtualizeFeed
              ? measureRefFor(feedKeys[entryIdx])
              : undefined;
            return entry.kind === "tool" ? (
              <AcpToolCard
                key={`tool-${entry.item.id}`}
                call={entry.item}
                measureRef={measureRef}
                expanded={expandedRows.has(feedKeys[entryIdx])}
                onExpand={expandTool}
              />
            ) : (
              <AcpMessageRow
                key={`msg-${entry.item.id}`}
                message={entry.item}
                toolName={session.toolName}
                expanded={expandedRows.has(feedKeys[entryIdx])}
                onExpand={expandThought}
                isActiveThought={
                  entry.item.role === "thought" &&
                  snapshot.busy &&
                  entryIdx === feedEntries.length - 1
                }
                measureRef={measureRef}
              />
            );
          })}
          {virtualizeFeed && windowEnd < feedEntries.length ? (
            <div
              className="acp-feed-spacer"
              aria-hidden="true"
              style={{ height: feedWindow.tail }}
            />
          ) : null}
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

      {pendingPermission ? (
        <section
          className="acp-permission-bar"
          role="region"
          aria-label="权限确认"
        >
          <div className="acp-permission-copy">
            <strong>{pendingPermission.title}</strong>
            {pendingPermission.description ? (
              <p>{pendingPermission.description}</p>
            ) : null}
            {!pendingPermissionIdsValid ? (
              <p>权限选项编号缺失或重复，已禁用单项选择，请取消本次请求。</p>
            ) : null}
            <div
              className="acp-policy-shadow"
              role="status"
              aria-label="审批策略影子状态"
            >
              <span className="acp-policy-shadow-title">审批策略影子模式</span>
              {policySnapshot ? (
                <>
                  <span>
                    {policySnapshot.shadowEnabled
                      ? "影子模式已开启，当前不会发送任何自动批准或拒绝。"
                      : "默认关闭，当前不会发送任何自动批准或拒绝。"}
                  </span>
                  <span>
                    {policySnapshot.trustedScopeAvailable
                      ? "当前 ACP 请求具备可信结构化范围，仅用于影子评估。"
                      : "当前 ACP 请求缺少可信结构化范围，匹配统一失败关闭。"}
                  </span>
                  <span>{policySummary}</span>
                  <span>{shadowAuditSummary}</span>
                </>
              ) : policyError ? (
                <span>
                  审批策略影子状态读取失败：{policyError}
                  。当前不会发送任何自动批准或拒绝，请人工确认。
                </span>
              ) : (
                <span>正在读取审批策略影子状态…</span>
              )}
            </div>
          </div>
          <div className="acp-permission-actions">
            {pendingPermission.options.map((option, index) => {
              const standardKind = isStandardPermissionKind(option.kind)
                ? option.kind
                : null;
              const scopeLabel = standardKind
                ? permissionScopeLabel(standardKind)
                : null;
              const unsupported = !standardKind;
              return (
                <button
                  key={`${option.optionId}-${index}`}
                  type="button"
                  className={
                    option.kind?.startsWith("reject")
                      ? "danger-button"
                      : "primary-button"
                  }
                  disabled={
                    respondingPerm ||
                    stopping ||
                    !pendingPermissionIdsValid ||
                    unsupported
                  }
                  onClick={() => void respondPermission(option.optionId)}
                >
                  {option.name}
                  {scopeLabel
                    ? ` · ${scopeLabel}`
                    : unsupported
                      ? "（不支持的范围）"
                      : null}
                </button>
              );
            })}
            <button
              type="button"
              className="danger-button"
              disabled={respondingPerm || stopping}
              onClick={() => void respondPermission(null)}
            >
              取消本次
            </button>
          </div>
        </section>
      ) : null}

      <AcpComposer
        sessionId={session.id}
        projectPath={session.projectPath}
        phase={snapshot.phase}
        running={running}
        busy={busy}
        modelBusy={snapshot.busy}
        visible={visible}
        focused={focused}
        focusRequest={focusRequest}
        availableCommands={snapshot.availableCommands ?? []}
        lastAssistantText={lastAssistantText}
        footerLeft={configControls}
        stopping={stopping}
        stopUnconfirmed={stopUnconfirmed}
        onSendPrompt={handleSendPrompt}
        onCancelTurn={handleCancelTurn}
        onFocusConfig={handleFocusConfig}
        onActionError={setActionError}
        fileReference={fileReference}
        handoffDraft={handoffDraft}
      />
    </div>
  );
}
