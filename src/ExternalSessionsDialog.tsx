import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import ExternalSessionHistory, {
  EXTERNAL_HISTORY_RESUME_NOTICE,
  externalHistoryRecordKey,
  type ExternalSessionHistoryCollection,
  type ExternalSessionHistoryRecord,
  type ExternalSessionHistorySnapshot,
} from "./ExternalSessionHistory";
import { displayPath } from "./projects/displayPath";
import type { Project } from "./projects/types";
import { agentBadgeLabel } from "./terminal/types";
import type { ToolStatus } from "./tools/types";

export type ExternalUnavailableReason =
  | "platformUnsupported"
  | "processEnumerationFailed"
  | "processLimitExceeded"
  | "managedIdentityUnavailable"
  | "processStartTimeUnavailable"
  | "cwdUnavailable"
  | "parentProcessUnavailable"
  | "parentNotObserved"
  | "parentStartTimeUnavailable"
  | "parentStartedAfterChild"
  | "commandLineUnavailable"
  | "noExplicitSessionIdentifier"
  | "invalidSessionIdentifier"
  | "conflictingSessionIdentifiers"
  | "terminalNotReliablyDiscoverable";

export type ExternalSessionSource =
  "agentTermManaged" | "externalAlive" | "historyRecord";

export type ExternalManagedRuntime = "localPty" | "acp" | "daemon";

type SessionIdentifier = {
  kind: "sessionId" | "rolloutId";
  value: string;
  source: "commandLineExplicit" | "cliMetadataUnique";
};

export type ExternalSession = {
  pid: number;
  toolId: string;
  executable: string;
  cwd: string | null;
  cwdUnavailableReason: ExternalUnavailableReason | null;
  parentPid: number | null;
  parentStartedAtMs: number | null;
  parentRelationshipVerified: boolean;
  parentUnavailableReason: ExternalUnavailableReason | null;
  terminalWindow: string | null;
  terminalSession: string | null;
  terminalUnavailableReason: ExternalUnavailableReason | null;
  startedAtMs: number | null;
  startedAtUnavailableReason: ExternalUnavailableReason | null;
  sessionIdentifier: SessionIdentifier | null;
  sessionIdentifierUnavailableReason: ExternalUnavailableReason | null;
  source: ExternalSessionSource;
};

export type ManagedSessionExclusion = {
  runtime: ExternalManagedRuntime;
  sessionId: string;
  toolId: string;
  pid: number;
  startedAtMs: number | null;
  identityVerified: boolean;
  coveredDescendants: number;
  source: ExternalSessionSource;
};

export type ExternalSessionDiscovery = {
  capturedAtMs: number;
  platform: "windows" | "linux" | "macOs" | "unsupported";
  available: boolean;
  unavailableReason: ExternalUnavailableReason | null;
  sessions: ExternalSession[];
  excludedManaged: ManagedSessionExclusion[];
};

function reasonText(reason: ExternalUnavailableReason | null): string {
  switch (reason) {
    case "platformUnsupported":
      return "当前平台不支持只读发现";
    case "processEnumerationFailed":
      return "无法读取本机进程快照";
    case "processLimitExceeded":
      return "进程数量超过安全上限";
    case "managedIdentityUnavailable":
      return "无法核对 AgentTerm 受管进程身份";
    case "processStartTimeUnavailable":
      return "无法读取可靠的进程启动时间";
    case "cwdUnavailable":
      return "当前权限或进程状态不允许读取工作目录";
    case "parentProcessUnavailable":
      return "没有可核对的父进程";
    case "parentNotObserved":
      return "父进程不在本次快照中";
    case "parentStartTimeUnavailable":
      return "无法核对父子启动时间";
    case "parentStartedAfterChild":
      return "父子启动时间倒置，已失败关闭";
    case "commandLineUnavailable":
      return "当前权限或进程状态不允许读取命令行";
    case "noExplicitSessionIdentifier":
      return "命令行没有显式会话标识";
    case "invalidSessionIdentifier":
      return "命令行会话标识无效";
    case "conflictingSessionIdentifiers":
      return "命令行存在多个不同会话标识";
    case "terminalNotReliablyDiscoverable":
      return "操作系统未提供可靠的终端窗口或会话映射";
    case null:
      return "原因未确认";
  }
}

function unavailableText(reason: ExternalUnavailableReason | null): string {
  return `不可发现（${reasonText(reason)}）`;
}

function formatTime(value: number | null): string {
  if (value === null) return "不可发现";
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

function sourceLabel(source: ExternalSessionSource): string {
  switch (source) {
    case "agentTermManaged":
      return "AgentTerm 受管";
    case "externalAlive":
      return "外部存活";
    case "historyRecord":
      return "历史记录";
  }
}

function runtimeLabel(runtime: ExternalManagedRuntime): string {
  switch (runtime) {
    case "localPty":
      return "本地 PTY";
    case "acp":
      return "ACP";
    case "daemon":
      return "daemon";
  }
}

function identifierText(identifier: SessionIdentifier | null): string | null {
  if (!identifier) return null;
  const label = identifier.kind === "sessionId" ? "会话 ID" : "Rollout ID";
  return `${label} ${identifier.value}`;
}

function cwdText(session: ExternalSession): string {
  return session.cwd
    ? displayPath(session.cwd)
    : unavailableText(session.cwdUnavailableReason);
}

function startedText(session: ExternalSession): string {
  return session.startedAtMs !== null
    ? formatTime(session.startedAtMs)
    : unavailableText(session.startedAtUnavailableReason);
}

function parentText(session: ExternalSession): string {
  if (session.parentRelationshipVerified) {
    return `PID ${session.parentPid ?? "未知"} · 启动于 ${formatTime(session.parentStartedAtMs)} · 已验证`;
  }
  const prefix =
    session.parentPid !== null ? `观察父 PID ${session.parentPid} · ` : "";
  return `${prefix}${unavailableText(session.parentUnavailableReason)}`;
}

function terminalText(session: ExternalSession): string {
  if (!session.terminalWindow && !session.terminalSession) {
    return unavailableText(session.terminalUnavailableReason);
  }
  return [session.terminalWindow, session.terminalSession]
    .filter(Boolean)
    .join(" · ");
}

function sessionIdentifierText(session: ExternalSession): string {
  return (
    identifierText(session.sessionIdentifier) ??
    unavailableText(session.sessionIdentifierUnavailableReason)
  );
}

type ExternalSessionResumePreflight = {
  canResume: boolean;
  unavailableReason: string | null;
  provider: string | null;
  canonical_project_path?: string | null;
  canonicalProjectPath?: string | null;
  sessionId: string | null;
  history_revision?: string | null;
  historyRevision?: string | null;
};

type SelectedHistoryRecord = {
  key: string;
  snapshot: ExternalSessionHistorySnapshot;
  record: ExternalSessionHistoryRecord;
};

type PreflightState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "ready"; result: ExternalSessionResumePreflight }
  | { kind: "rejected"; reason: string };

export const EXTERNAL_HISTORY_PREFLIGHT_COMMAND =
  "preflight_external_session_resume";
const UNREGISTERED_PROJECT_ERROR =
  "未找到唯一匹配的已登记项目，已禁止启动。";
const AMBIGUOUS_PROJECT_ERROR =
  "存在多个匹配的已登记项目，已禁止启动。";
const MISSING_TOOL_ERROR = "未找到匹配的已安装工具，已禁止启动。";
const PREFLIGHT_REMOVED_ERROR = "所选历史记录已失效，请重新选择。";
const LAUNCH_FAILED_ERROR = "无法启动外部历史恢复会话，请检查当前运行状态后重试。";
const LAUNCH_REJECTED_ERROR = "恢复会话已开始，但启动结果需要核实。";

function preflightReasonText(reason: string | null): string {
  switch (reason) {
    case "selectionUnavailable":
      return "所选历史记录已不可用";
    case "providerUnavailable":
      return "该提供方的历史记录暂时不可用";
    case "historyChanged":
      return "历史记录已变化，请刷新后重试";
    case "projectUnavailable":
      return "目标项目未登记或路径已变化";
    case "sessionStateUnavailable":
      return "无法读取当前会话状态";
    case "agentTermManaged":
      return "该历史已被 AgentTerm 受管会话占用";
    case "externalAlive":
      return "该外部会话仍在运行";
    case "unknownExternalIdentity":
      return "存在无法核实的同提供方外部进程";
    case "externalDiscoveryUnavailable":
      return "无法核实当前外部进程状态";
    default:
      return "无法确认该历史记录可恢复";
  }
}

function normalizeComparableProjectPath(path: string): string {
  const comparable = displayPath(path);
  if (/^[A-Za-z]:\\/.test(comparable) || comparable.startsWith("\\\\")) {
    const trimmed = comparable.replace(/\//g, "\\").replace(/\\+$/, "");
    return (trimmed || "\\").toLowerCase();
  }
  if (comparable === "/") return "/";
  return comparable.replace(/\/+$/, "");
}

function matchingRegisteredProject(
  path: string,
  projects: Project[],
): { project: Project | null; error: string | null } {
  const normalized = normalizeComparableProjectPath(path);
  const matches = projects.filter(
    (project) =>
      normalizeComparableProjectPath(project.path) === normalized,
  );
  if (matches.length === 0) {
    return { project: null, error: UNREGISTERED_PROJECT_ERROR };
  }
  if (matches.length > 1) {
    return { project: null, error: AMBIGUOUS_PROJECT_ERROR };
  }
  return { project: matches[0], error: null };
}

function matchingInstalledTool(
  provider: string,
  tools: ToolStatus[],
): ToolStatus | null {
  return (
    tools.find(
      (tool) => tool.id === provider && tool.state.kind === "installed",
    ) ?? null
  );
}

function preflightCanonicalProjectPath(
  result: ExternalSessionResumePreflight,
): string | null {
  return result.canonicalProjectPath ?? result.canonical_project_path ?? null;
}

function preflightHistoryRevision(
  result: ExternalSessionResumePreflight,
): string | null {
  return result.historyRevision ?? result.history_revision ?? null;
}

const BOUNDARY_TEXT =
  "外部进程与历史发现本身始终只读，不会接管、输入、停止或修改原外部终端。只有用户明确确认的独立动作才会新开 AgentTerm 受管 CLI 进程并让 CLI 原生恢复历史。外部存活与 CLI 历史计数完全独立。";

type Props = {
  onClose: () => void;
  projects?: Project[];
  tools?: ToolStatus[];
  onResumeExternalHistory?: (
    project: Project,
    tool: ToolStatus,
    cliSessionId: string,
    externalHistoryRevision: string,
  ) => Promise<boolean>;
};

/**
 * Read-only discovery plus a separate explicitly confirmed managed resume action.
 */
export default function ExternalSessionsDialog({
  onClose,
  projects = [],
  tools = [],
  onResumeExternalHistory = async () => false,
}: Props) {
  const [snapshot, setSnapshot] = useState<ExternalSessionDiscovery | null>(
    null,
  );
  const [liveLoading, setLiveLoading] = useState(true);
  const [liveError, setLiveError] = useState(false);
  const [history, setHistory] =
    useState<ExternalSessionHistoryCollection | null>(null);
  const [historyLoading, setHistoryLoading] = useState(true);
  const [historyError, setHistoryError] = useState(false);
  const [selected, setSelected] = useState<SelectedHistoryRecord | null>(null);
  const [preflight, setPreflight] = useState<PreflightState>({
    kind: "idle",
  });
  const [confirmed, setConfirmed] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [launchStatus, setLaunchStatus] = useState<string | null>(null);
  const [launchError, setLaunchError] = useState<string | null>(null);
  const liveRequestRef = useRef(0);
  const historyRequestRef = useRef(0);
  const preflightEpochRef = useRef(0);
  const launchEpochRef = useRef(0);
  const launchInFlightRef = useRef(false);

  const invalidateHistoryAction = useCallback(() => {
    preflightEpochRef.current += 1;
    launchEpochRef.current += 1;
    setSelected(null);
    setPreflight({ kind: "idle" });
    setConfirmed(false);
    setLaunchStatus(null);
    setLaunchError(null);
  }, []);

  const loadLive = useCallback(async () => {
    const request = ++liveRequestRef.current;
    invalidateHistoryAction();
    setLiveLoading(true);
    setLiveError(false);
    setSnapshot(null);
    try {
      const result = await invoke<ExternalSessionDiscovery>(
        "list_external_sessions",
        {},
      );
      if (liveRequestRef.current !== request) return;
      setSnapshot(result);
    } catch {
      if (liveRequestRef.current !== request) return;
      invalidateHistoryAction();
      setLiveError(true);
    } finally {
      if (liveRequestRef.current === request) setLiveLoading(false);
    }
  }, [invalidateHistoryAction]);

  const loadHistory = useCallback(async () => {
    const request = ++historyRequestRef.current;
    invalidateHistoryAction();
    setHistoryLoading(true);
    setHistoryError(false);
    setHistory(null);
    try {
      const result = await invoke<ExternalSessionHistoryCollection>(
        "list_external_session_history",
        {},
      );
      if (historyRequestRef.current !== request) return;
      setHistory(result);
    } catch {
      if (historyRequestRef.current !== request) return;
      invalidateHistoryAction();
      setHistoryError(true);
    } finally {
      if (historyRequestRef.current === request) setHistoryLoading(false);
    }
  }, [invalidateHistoryAction]);

  const historyRevisions = useMemo(
    () =>
      history
        ? history.snapshots
            .map(
              (item) =>
                `${item.provider}:${item.available ? "1" : "0"}:${item.revision}`,
            )
            .join("|")
        : "none",
    [history],
  );

  useEffect(() => {
    invalidateHistoryAction();
  }, [historyRevisions, invalidateHistoryAction]);

  useEffect(() => {
    void loadLive();
    void loadHistory();
    return () => {
      liveRequestRef.current += 1;
      historyRequestRef.current += 1;
      preflightEpochRef.current += 1;
      launchEpochRef.current += 1;
    };
  }, [loadLive, loadHistory]);

  const close = useCallback(() => {
    liveRequestRef.current += 1;
    historyRequestRef.current += 1;
    invalidateHistoryAction();
    onClose();
  }, [invalidateHistoryAction, onClose]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [close]);

  const excluded = snapshot?.excludedManaged.length ?? 0;
  const refreshing = liveLoading || historyLoading || launching;
  const refresh = useCallback(() => {
    invalidateHistoryAction();
    void loadLive();
    void loadHistory();
  }, [invalidateHistoryAction, loadLive, loadHistory]);

  const selectHistory = useCallback(
    (
      record: ExternalSessionHistoryRecord,
      historySnapshot: ExternalSessionHistorySnapshot,
    ) => {
      if (launchInFlightRef.current) return;
      const epoch = ++preflightEpochRef.current;
      launchEpochRef.current = epoch;
      const selectedRecord: SelectedHistoryRecord = {
        key: externalHistoryRecordKey(historySnapshot, record),
        snapshot: historySnapshot,
        record,
      };
      setSelected(selectedRecord);
      setPreflight({ kind: "loading" });
      setConfirmed(false);
      setLaunchStatus(null);
      setLaunchError(null);
      void invoke<ExternalSessionResumePreflight>(
        EXTERNAL_HISTORY_PREFLIGHT_COMMAND,
        {
          provider: record.provider,
          canonicalProjectPath: record.canonicalProjectPath,
          sessionId: record.sessionId,
          expectedHistoryRevision: historySnapshot.revision,
        },
      )
        .then((result) => {
          if (preflightEpochRef.current !== epoch) return;
          const verified =
            result.canResume &&
            result.provider === record.provider &&
            preflightCanonicalProjectPath(result) ===
              record.canonicalProjectPath &&
            result.sessionId === record.sessionId &&
            preflightHistoryRevision(result) === historySnapshot.revision;
          setPreflight(
            verified
              ? { kind: "ready", result }
              : {
                  kind: "rejected",
                  reason: preflightReasonText(result.unavailableReason),
                },
          );
        })
        .catch(() => {
          if (preflightEpochRef.current !== epoch) return;
          setPreflight({
            kind: "rejected",
            reason: preflightReasonText(null),
          });
        });
    },
    [],
  );

  const projectMatch = selected
    ? matchingRegisteredProject(selected.record.canonicalProjectPath, projects)
    : { project: null, error: null };
  const matchedTool = selected
    ? matchingInstalledTool(selected.record.provider, tools)
    : null;
  const selectedStillCurrent =
    selected !== null &&
    history?.snapshots.some(
      (item) =>
        item.provider === selected.snapshot.provider &&
        item.revision === selected.snapshot.revision &&
        item.available,
    ) === true;
  const startBlockedReason =
    !selected
      ? null
      : (projectMatch.error ??
        (matchedTool ? null : MISSING_TOOL_ERROR));
  const preflightReady =
    selected !== null &&
    preflight.kind === "ready" &&
    preflight.result.canResume &&
    preflight.result.provider === selected.record.provider &&
    preflightCanonicalProjectPath(preflight.result) ===
      selected.record.canonicalProjectPath &&
    preflight.result.sessionId === selected.record.sessionId &&
    preflightHistoryRevision(preflight.result) === selected.snapshot.revision;
  const canSubmit = () =>
    preflightEpochRef.current === launchEpochRef.current &&
    selectedStillCurrent &&
    preflightReady &&
    !startBlockedReason &&
    !refreshing;
  const canConfirm = canSubmit();
  useEffect(() => {
    setConfirmed(false);
  }, [projectMatch.project?.id, matchedTool?.id, canConfirm]);

  const startSelected = useCallback(async () => {
    if (
      launchInFlightRef.current ||
      !confirmed ||
      !canSubmit() ||
      !selected ||
      !projectMatch.project ||
      !matchedTool
    ) {
      return;
    }
    launchInFlightRef.current = true;
    const epoch = preflightEpochRef.current;
    setLaunching(true);
    setLaunchStatus(null);
    setLaunchError(null);
    try {
      const started = await onResumeExternalHistory(
        projectMatch.project,
        matchedTool,
        selected.record.sessionId,
        selected.snapshot.revision,
      );
      if (preflightEpochRef.current !== epoch) {
        return;
      }
      if (started) {
        setLaunchStatus("已提交启动；结果由现有会话状态展示。");
        setLaunching(false);
      } else {
        setLaunchError(LAUNCH_REJECTED_ERROR);
      }
    } catch {
      if (preflightEpochRef.current === epoch) {
        setLaunchError(LAUNCH_FAILED_ERROR);
      }
    } finally {
      launchInFlightRef.current = false;
      if (preflightEpochRef.current === epoch) setLaunching(false);
    }
  }, [
    confirmed,
    matchedTool,
    onResumeExternalHistory,
    preflightReady,
    projectMatch.project,
    refreshing,
    selected,
    selectedStillCurrent,
    startBlockedReason,
  ]);

  const showLaunching = launching;

  return (
    <div
      className="at-approval-backdrop external-sessions-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) close();
      }}
    >
      <section
        className="external-sessions-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="external-sessions-title"
        aria-describedby="external-sessions-boundary"
      >
        <header className="external-sessions-header">
          <div>
            <span className="at-kicker">只读发现</span>
            <h2 id="external-sessions-title">外部 Claude Code / Codex 会话</h2>
          </div>
          <div className="external-sessions-header-actions">
            <button
              type="button"
              className="ghost-button"
              disabled={refreshing}
              onClick={refresh}
            >
              {refreshing ? "读取中…" : "刷新"}
            </button>
            <button
              type="button"
              className="ghost-button"
              aria-label="关闭外部会话列表"
              autoFocus
              onClick={close}
            >
              关闭
            </button>
          </div>
        </header>

        <p id="external-sessions-boundary" className="external-sessions-note">
          {BOUNDARY_TEXT}
        </p>

        <section
          className="external-live-section"
          aria-labelledby="external-live-title"
        >
          <div className="external-live-header">
            <span className="at-kicker">只读进程</span>
            <h3 id="external-live-title">外部存活</h3>
          </div>

          {liveError ? (
            <p className="tools-error" role="alert">
              无法读取外部存活会话，请稍后重试。
            </p>
          ) : null}

          {liveLoading ? (
            <p className="external-sessions-state" role="status">
              正在只读检查进程快照…
            </p>
          ) : null}

          {!liveLoading && !liveError && snapshot ? (
            <>
              {!snapshot.available ? (
                <div className="external-sessions-unavailable" role="alert">
                  <strong>当前无法发现外部会话</strong>
                  <span>{reasonText(snapshot.unavailableReason)}</span>
                </div>
              ) : (
                <>
                  <div className="external-sessions-summary" role="status">
                    <span>外部存活 {snapshot.sessions.length}</span>
                    <span>已排除 AgentTerm 受管根 {excluded}</span>
                    <span>快照时间 {formatTime(snapshot.capturedAtMs)}</span>
                  </div>

                  {snapshot.sessions.length ? (
                    <ul className="external-sessions-list">
                      {snapshot.sessions.map((session) => (
                        <li
                          className="external-session-card"
                          key={`${session.pid}:${session.startedAtMs ?? "unknown"}:${session.toolId}`}
                        >
                          <div className="external-session-heading">
                            <span
                              className="session-agent-tag"
                              data-agent={session.toolId}
                              title={session.toolId}
                            >
                              {agentBadgeLabel(session.toolId)}
                            </span>
                            <strong>PID {session.pid}</strong>
                            <span>{session.executable}</span>
                            <span className="external-session-source">
                              {sourceLabel(session.source)}
                            </span>
                          </div>
                          <dl className="external-session-facts">
                            <div>
                              <dt>工作目录</dt>
                              <dd title={session.cwd ?? undefined}>
                                {cwdText(session)}
                              </dd>
                            </div>
                            <div>
                              <dt>启动时间</dt>
                              <dd>{startedText(session)}</dd>
                            </div>
                            <div>
                              <dt>父进程关系</dt>
                              <dd>{parentText(session)}</dd>
                            </div>
                            <div>
                              <dt>终端窗口 / 会话</dt>
                              <dd>{terminalText(session)}</dd>
                            </div>
                            <div>
                              <dt>命令行显式会话标识</dt>
                              <dd>{sessionIdentifierText(session)}</dd>
                            </div>
                          </dl>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p className="external-sessions-state">
                      当前未发现外部存活的 Claude Code / Codex 会话。
                    </p>
                  )}

                  {snapshot.excludedManaged.length ? (
                    <details className="external-sessions-managed">
                      <summary>
                        AgentTerm 受管进程根已排除（{excluded}）
                      </summary>
                      <ul>
                        {snapshot.excludedManaged.map((item) => (
                          <li
                            key={`${item.runtime}:${item.sessionId}:${item.pid}`}
                          >
                            <span>{runtimeLabel(item.runtime)}</span>
                            <span>PID {item.pid}</span>
                            <span>{item.toolId}</span>
                            <span>
                              {item.identityVerified
                                ? "身份已核对"
                                : "身份未核对"}
                            </span>
                            <span>覆盖后代 {item.coveredDescendants}</span>
                          </li>
                        ))}
                      </ul>
                    </details>
                  ) : null}
                </>
              )}
            </>
          ) : null}
        </section>

        <ExternalSessionHistory
          collection={history}
          error={historyError}
          loading={historyLoading}
          selectedKey={selected?.key ?? null}
          disabled={launching}
          onSelect={selectHistory}
        />

        <section
          className="external-history-confirm"
          aria-labelledby="external-history-confirm-title"
        >
          <div className="external-history-header">
            <span className="at-kicker">显式确认</span>
            <h3 id="external-history-confirm-title">受控原生恢复</h3>
          </div>
          <p className="external-sessions-note">
            {EXTERNAL_HISTORY_RESUME_NOTICE}
          </p>

          {selected ? (
            <>
              <dl className="external-history-facts">
                <div>
                  <dt>提供方</dt>
                  <dd>{selected.record.provider}</dd>
                </div>
                <div>
                  <dt>规范项目路径</dt>
                  <dd title={displayPath(selected.record.canonicalProjectPath)}>
                    {displayPath(selected.record.canonicalProjectPath)}
                  </dd>
                </div>
                <div>
                  <dt>会话 ID</dt>
                  <dd>{selected.record.sessionId}</dd>
                </div>
                <div>
                  <dt>历史 revision</dt>
                  <dd>{selected.snapshot.revision}</dd>
                </div>
              </dl>

              {preflight.kind === "loading" ? (
                <p className="external-sessions-state" role="status">
                  正在重新检查历史与当前占用状态…
                </p>
              ) : null}
              {preflight.kind === "rejected" ? (
                <p className="tools-error" role="alert">
                  预检未通过：{preflight.reason}。请刷新或重新选择。
                </p>
              ) : null}
              {!selectedStillCurrent && preflight.kind === "ready" ? (
                <p className="tools-error" role="alert">
                  {PREFLIGHT_REMOVED_ERROR}
                </p>
              ) : null}
              {selectedStillCurrent && preflightReady && startBlockedReason ? (
                <p className="tools-error" role="alert">
                  {startBlockedReason}
                </p>
              ) : null}
              {startBlockedReason ? null : preflight.kind === "ready" &&
                preflightReady ? (
                <p className="external-sessions-state" role="status">
                  只读预检已通过，仍需用户显式确认。
                </p>
              ) : null}
              {launchError ? (
                <p className="tools-error" role="alert">
                  {launchError}
                </p>
              ) : null}
              {launchStatus ? (
                <p className="external-sessions-state" role="status">
                  {launchStatus}
                </p>
              ) : null}

              <label className="external-history-confirmation">
                <input
                  type="checkbox"
                  checked={confirmed}
                  disabled={!canConfirm || showLaunching}
                  onChange={(event) => setConfirmed(event.target.checked)}
                />
                <span>{EXTERNAL_HISTORY_RESUME_NOTICE}</span>
              </label>
              <button
                type="button"
                className="primary-button"
                disabled={!confirmed || !canConfirm || showLaunching}
                onClick={() => void startSelected()}
              >
                {showLaunching ? "正在启动…" : "确认并启动受管会话"}
              </button>
            </>
          ) : (
            <p className="external-sessions-state">
              请选择一条 CLI 历史记录后执行只读预检。
            </p>
          )}
        </section>
      </section>
    </div>
  );
}
