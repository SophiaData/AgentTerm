type Observation = RecoveryAssessment["items"][number]["observation"];

export interface RecoveryAssessment {
  items: {
    itemId: string;
    dispatchId: string;
    observation: "exited" | "alive" | "reused" | "unknown" | "missingIdentity";
    terminalExit: boolean;
  }[];
  allTerminal: boolean;
}

export interface RecoveryStatus {
  assessment: RecoveryAssessment;
  recoverable: boolean;
  reason: string | null;
}

interface ManagedRunRecoveryProps {
  status: RecoveryStatus | null;
  busy: boolean;
  error: string;
  onInspect: () => void;
  onRecover: () => void;
}

const OBSERVATION_LABELS: Record<Observation, string> = {
  exited: "已退出",
  alive: "仍在运行",
  reused: "进程编号已被占用",
  unknown: "尚未核实",
  missingIdentity: "缺少启动记录",
};

export default function ManagedRunRecovery({
  status,
  busy,
  error,
  onInspect,
  onRecover,
}: ManagedRunRecoveryProps) {
  const assessment = status?.assessment;
  const showTerminalWarning = Boolean(status && !assessment?.allTerminal);

  return (
    <section className="task-notice" aria-label="运行恢复核对" aria-busy={busy}>
      <div className="action-row">
        <h3>核对中断运行</h3>
        <button
          className="ghost-button"
          type="button"
          onClick={onInspect}
          disabled={busy}
        >
          重新核对执行进程
        </button>
      </div>

      {error ? (
        <p className="inline-error" role="alert">
          {error}
        </p>
      ) : null}

      {!status ? (
        <p>先核对各工作项的实际进程和退出回执。</p>
      ) : (
        <>
          {status.reason !== null ? <p role="status">{status.reason}</p> : null}

          {showTerminalWarning ? (
            <p role="status">尚有工作项未确认退出，请核对进程与退出回执。</p>
          ) : null}

          {assessment && assessment.items.length > 0 ? (
            <ul aria-label="工作项恢复状态">
              {assessment.items.map((item) => (
                <li key={item.itemId}>
                  <div className="action-row">
                    <span>{item.itemId}</span>
                    <span>{OBSERVATION_LABELS[item.observation]}</span>
                  </div>
                  <span>
                    {item.terminalExit ? "已收到退出回执" : "未收到退出回执"}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <p>当前没有可核对的工作项。</p>
          )}

          {status.recoverable ? (
            <div className="action-row">
              <button
                className="primary-button"
                type="button"
                onClick={onRecover}
                disabled={busy}
              >
                接回原任务
              </button>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}
