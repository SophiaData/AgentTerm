import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { displayPath } from "./projects/displayPath";
import { agentBadgeLabel } from "./terminal/types";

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
  | "agentTermManaged"
  | "externalAlive"
  | "historyRecord";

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

const BOUNDARY_TEXT =
  "此面板只读查看本机进程快照与显式命令行会话标识，不会接管、输入、resume、停止或修改外部会话。历史记录不会作为当前存活会话。";

type Props = {
  onClose: () => void;
};

/**
 * Read-only discovery panel. It has no attach, input, resume or stop actions.
 */
export default function ExternalSessionsDialog({ onClose }: Props) {
  const [snapshot, setSnapshot] = useState<ExternalSessionDiscovery | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const requestRef = useRef(0);

  const load = useCallback(async () => {
    const request = ++requestRef.current;
    setLoading(true);
    setError(null);
    setSnapshot(null);
    try {
      const result = await invoke<ExternalSessionDiscovery>(
        "list_external_sessions",
        {},
      );
      if (requestRef.current !== request) return;
      setSnapshot(result);
    } catch (caught) {
      if (requestRef.current !== request) return;
      setError(String(caught));
    } finally {
      if (requestRef.current === request) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      requestRef.current += 1;
    };
  }, [load]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [onClose]);

  const excluded = snapshot?.excludedManaged.length ?? 0;
  return (
    <div
      className="at-approval-backdrop external-sessions-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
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
            <h2 id="external-sessions-title">
              外部 Claude Code / Codex 会话
            </h2>
          </div>
          <div className="external-sessions-header-actions">
            <button
              type="button"
              className="ghost-button"
              disabled={loading}
              onClick={() => void load()}
            >
              {loading ? "读取中…" : "刷新"}
            </button>
            <button
              type="button"
              className="ghost-button"
              aria-label="关闭外部会话列表"
              autoFocus
              onClick={onClose}
            >
              关闭
            </button>
          </div>
        </header>

        <p id="external-sessions-boundary" className="external-sessions-note">
          {BOUNDARY_TEXT}
        </p>

        {error ? (
          <p className="tools-error" role="alert">
            无法读取外部会话：{error}
          </p>
        ) : null}

        {loading ? (
          <p className="external-sessions-state" role="status">
            正在只读检查进程快照…
          </p>
        ) : null}

        {!loading && snapshot ? (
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
                    <summary>AgentTerm 受管进程根已排除（{excluded}）</summary>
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
    </div>
  );
}
