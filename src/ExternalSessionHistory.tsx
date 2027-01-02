import { displayPath } from "./projects/displayPath";
import { agentBadgeLabel } from "./terminal/types";

export type ExternalSessionHistoryProvider = "codex" | "claude";

export type ExternalSessionHistoryState = "historicalMetadata";

export type ExternalSessionHistoryUnavailableReason =
  | "rootMissing"
  | "rootUnreadable"
  | "rootInvalid"
  | "projectRegistryUnavailable"
  | "projectPathUnsupported"
  | "invalidMetadata"
  | "limitExceeded"
  | "linkOrReparse"
  | "conflict";

export type ExternalSessionHistoryRecord = {
  provider: ExternalSessionHistoryProvider;
  canonicalProjectPath: string;
  sessionId: string;
  startedAtMs: number | null;
  updatedAtMs: number | null;
  historyState: ExternalSessionHistoryState;
};

export type ExternalSessionHistorySnapshot = {
  provider: ExternalSessionHistoryProvider;
  available: boolean;
  unavailableReason: ExternalSessionHistoryUnavailableReason | null;
  revision: string;
  historyState: ExternalSessionHistoryState;
  records: ExternalSessionHistoryRecord[];
};

export type ExternalSessionHistoryCollection = {
  snapshots: ExternalSessionHistorySnapshot[];
};

export function externalHistoryRecordKey(
  snapshot: ExternalSessionHistorySnapshot,
  record: ExternalSessionHistoryRecord,
): string {
  return `${snapshot.provider}:${snapshot.revision}:${record.canonicalProjectPath}:${record.sessionId}`;
}

type Props = {
  collection: ExternalSessionHistoryCollection | null;
  error: boolean;
  loading: boolean;
  selectedKey: string | null;
  disabled: boolean;
  onSelect: (
    record: ExternalSessionHistoryRecord,
    snapshot: ExternalSessionHistorySnapshot,
  ) => void;
};

const HISTORY_UNRELIABLE_TIME = "不可发现（历史元数据未提供可靠时间）";
export const EXTERNAL_HISTORY_RESUME_NOTICE =
  "将新开 AgentTerm 受管 CLI 进程并原生 resume，不是接管、attach 或注入原外部进程。";

export function externalSessionHistoryReasonText(
  reason: ExternalSessionHistoryUnavailableReason | string | null,
): string {
  switch (reason) {
    case "rootMissing":
      return "未找到受信任的历史目录";
    case "rootUnreadable":
      return "无法读取受信任的历史目录";
    case "rootInvalid":
      return "受信任的历史目录类型或路径无效";
    case "projectRegistryUnavailable":
      return "项目列表暂时不可用";
    case "projectPathUnsupported":
      return "项目路径无法按 Claude 目录规则安全映射";
    case "invalidMetadata":
      return "历史元数据无效";
    case "limitExceeded":
      return "历史发现超过安全上限";
    case "linkOrReparse":
      return "检测到符号链接、junction 或重解析点，已失败关闭";
    case "conflict":
      return "历史身份或项目映射存在冲突";
    default:
      return "原因未确认";
  }
}

function providerLabel(provider: ExternalSessionHistoryProvider): string {
  switch (provider) {
    case "claude":
      return "Claude Code";
    case "codex":
      return "Codex";
    default:
      return "原因未确认";
  }
}

function historyStateText(): string {
  return "历史元数据（只证明 CLI 曾保存记录，不代表当前存活）";
}

function historyTimeText(value: number | null): string {
  if (value === null || !Number.isFinite(value)) {
    return HISTORY_UNRELIABLE_TIME;
  }
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

function ProviderSnapshot({
  snapshot,
  selectedKey,
  disabled,
  onSelect,
}: {
  snapshot: ExternalSessionHistorySnapshot;
  selectedKey: string | null;
  disabled: boolean;
  onSelect: (
    record: ExternalSessionHistoryRecord,
    snapshot: ExternalSessionHistorySnapshot,
  ) => void;
}) {
  const providerTitleId = `external-history-${snapshot.provider}-title`;
  return (
    <article
      className="external-history-provider"
      data-provider={snapshot.provider}
      aria-labelledby={providerTitleId}
    >
      <header className="external-history-provider-heading">
        <span
          className="session-agent-tag"
          data-agent={snapshot.provider}
          title={providerLabel(snapshot.provider)}
        >
          {agentBadgeLabel(snapshot.provider)}
        </span>
        <h4 id={providerTitleId}>{providerLabel(snapshot.provider)}</h4>
        <span className="external-history-provider-state">
          {snapshot.available ? "可用" : "不可发现"}
        </span>
        <span className="external-history-count">
          历史记录 {snapshot.records.length}
        </span>
      </header>

      {!snapshot.available ? (
        <p className="external-history-unavailable" role="status">
          不可发现（
          {externalSessionHistoryReasonText(snapshot.unavailableReason)}）
        </p>
      ) : snapshot.records.length ? (
        <ul className="external-history-list">
          {snapshot.records.map((record) => {
            const recordKey = externalHistoryRecordKey(snapshot, record);
            const selected = selectedKey === recordKey;
            return (
              <li
                className="external-history-record"
                key={recordKey}
                data-selected={selected ? "true" : undefined}
              >
                <div className="external-history-record-heading">
                  <span
                    className="session-agent-tag"
                    data-agent={record.provider}
                    title={providerLabel(record.provider)}
                  >
                    {agentBadgeLabel(record.provider)}
                  </span>
                  <span>会话 ID</span>
                  <strong>{record.sessionId}</strong>
                  <button
                    type="button"
                    className="ghost-button external-history-select"
                    aria-pressed={selected}
                    disabled={disabled || !snapshot.available || selected}
                    onClick={() => onSelect(record, snapshot)}
                  >
                    {selected ? "已选择" : "选择此历史"}
                  </button>
                </div>
                <dl className="external-history-facts">
                  <div>
                    <dt>提供方</dt>
                    <dd>{providerLabel(record.provider)}</dd>
                  </div>
                  <div>
                    <dt>规范项目路径</dt>
                    <dd title={displayPath(record.canonicalProjectPath)}>
                      {displayPath(record.canonicalProjectPath)}
                    </dd>
                  </div>
                  <div>
                    <dt>历史状态</dt>
                    <dd>{historyStateText()}</dd>
                  </div>
                  <div>
                    <dt>开始时间</dt>
                    <dd>{historyTimeText(record.startedAtMs)}</dd>
                  </div>
                  <div>
                    <dt>更新时间</dt>
                    <dd>{historyTimeText(record.updatedAtMs)}</dd>
                  </div>
                </dl>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="external-sessions-state">
          当前未发现该提供方的历史记录。
        </p>
      )}
    </article>
  );
}

export default function ExternalSessionHistory({
  collection,
  error,
  loading,
  selectedKey,
  disabled,
  onSelect,
}: Props) {
  return (
    <section
      className="external-history-section"
      aria-labelledby="external-history-title"
    >
      <div className="external-history-header">
        <span className="at-kicker">只读历史</span>
        <h3 id="external-history-title">CLI 历史记录</h3>
      </div>
      <p className="external-sessions-note">
        CLI 历史只证明 CLI
        曾保存记录，不代表当前存活。选择记录只会执行只读预检；只有显式确认后才新开受管会话。
      </p>

      {error ? (
        <p className="tools-error" role="alert">
          无法读取 CLI 历史记录，请稍后重试。
        </p>
      ) : null}

      {loading ? (
        <p className="external-sessions-state" role="status">
          正在只读检查 CLI 历史元数据…
        </p>
      ) : null}

      {!loading && !error && collection ? (
        collection.snapshots.length ? (
          <div className="external-history-providers">
            {collection.snapshots.map((snapshot) => (
              <ProviderSnapshot
                key={snapshot.provider}
                snapshot={snapshot}
                selectedKey={selectedKey}
                disabled={disabled}
                onSelect={onSelect}
              />
            ))}
          </div>
        ) : (
          <p className="external-sessions-state">
            当前未发现可展示的 CLI 历史记录提供方。
          </p>
        )
      ) : null}
    </section>
  );
}
