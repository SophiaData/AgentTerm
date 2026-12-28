import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import ResourceUsage from "./ResourceUsage";
import {
  RATE_LIMIT_STATE_LABELS,
  formatCountdown,
  type RuntimeStatus,
} from "./runtimeTypes";

function clock(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "--:--:--";
  return new Date(value).toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export default function RuntimeInspector({
  status,
  error,
  refresh,
  onClose,
  showResources = false,
}: {
  status: RuntimeStatus | null;
  error: string | null;
  refresh: () => void | Promise<void>;
  onClose: () => void;
  showResources?: boolean;
}) {
  const [now, setNow] = useState(() => Date.now());
  const [clearing, setClearing] = useState<string | null>(null);
  const [clearError, setClearError] = useState<string | null>(null);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  useEffect(() => {
    if (!status?.rateLimits.some((limit) => limit.retryAt > Date.now())) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [status]);
  async function clearRateLimit(provider: string) {
    if (clearing || !mountedRef.current) return;
    setClearing(provider);
    setClearError(null);
    try {
      await invoke<boolean>("runtime_clear_rate_limit", { provider });
      if (!mountedRef.current) return;
      await refresh();
    } catch (cause) {
      if (mountedRef.current)
        setClearError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (mountedRef.current) setClearing(null);
    }
  }
  return (
    <section className="at-runtime-inspector" aria-label="运行态明细">
      <header className="at-comms-heading">
        <div>
          <span className="at-kicker">运行态明细</span>
          <strong>运行态与退避</strong>
        </div>
        <div className="at-runtime-inspector-actions">
          <button
            type="button"
            className="at-icon-button"
            aria-label="刷新运行态"
            onClick={refresh}
          >
            ↻
          </button>
          <button
            type="button"
            className="at-icon-button"
            aria-label="关闭运行态 Inspector"
            onClick={onClose}
          >
            ×
          </button>
        </div>
      </header>
      {error ? (
        <div className="at-inline-error" role="alert">
          {error}
        </div>
      ) : null}
      {showResources ? <ResourceUsage /> : null}
      {!status ? (
        <div className="at-compact-empty">
          <strong>暂无运行态快照</strong>
          <span>需要 agenttermd 在线才能读取真实 Worker 与配额状态。</span>
        </div>
      ) : (
        <>
          <dl className="at-runtime-summary">
            <div>
              <dt>活跃 Worker 槽位</dt>
              <dd>
                {status.activeWorkers}/{status.maxWorkers}
              </dd>
            </div>
            <div>
              <dt>运行中 Run</dt>
              <dd>{status.runningRuns}</dd>
            </div>
            <div>
              <dt>等待审批</dt>
              <dd>{status.waitingApprovalRuns}</dd>
            </div>
            <div>
              <dt>暂停 / 中断</dt>
              <dd>{status.pausedRuns}</dd>
            </div>
            <div>
              <dt>排队</dt>
              <dd>{status.queuedRuns}</dd>
            </div>
            <div>
              <dt>生成时间</dt>
              <dd>{clock(status.generatedAt)}</dd>
            </div>
          </dl>
          <h3>Worker 槽位</h3>
          {status.workers.length === 0 ? (
            <p className="at-runtime-empty">当前没有已注册的 Worker。</p>
          ) : (
            <ul className="at-runtime-workers">
              {status.workers.map((worker) => (
                <li
                  key={`${worker.runId}:${worker.loopIndex}:${worker.leaseEpoch}:${worker.role}`}
                >
                  <strong>{worker.role}</strong>
                  <span>Run {worker.runId}</span>
                  <span>
                    Loop {worker.loopIndex} · epoch {worker.leaseEpoch} · pid{" "}
                    {worker.pid}
                  </span>
                </li>
              ))}
            </ul>
          )}
          <h3>Provider 限流 / 配额</h3>
          {clearError ? (
            <div className="at-inline-error" role="alert">
              {clearError}
            </div>
          ) : null}
          {status.rateLimits.length === 0 ? (
            <p className="at-runtime-empty">
              未观察到 429、rate limit 或配额异常。
            </p>
          ) : (
            <ul className="at-runtime-limits">
              {status.rateLimits.map((limit) => (
                <li key={limit.provider}>
                  <strong>{limit.provider}</strong>
                  <span>
                    {RATE_LIMIT_STATE_LABELS[limit.state] ?? limit.state}
                  </span>
                  <span>
                    {limit.httpStatus
                      ? `HTTP ${limit.httpStatus}`
                      : "无 HTTP 状态"}
                  </span>
                  <span>
                    重试{" "}
                    {Math.max(0, limit.retryAt - now) > 0
                      ? formatCountdown(limit.retryAt - now)
                      : "已到期"}
                  </span>
                  <span>
                    第 {limit.attempts} 次 · 退避{" "}
                    {Math.round(limit.backoffMs / 1000)}s
                  </span>
                  <p>{limit.reason || "未提供原因文本"}</p>
                  <button
                    type="button"
                    className="at-subtle-button at-runtime-limit-clear"
                    disabled={clearing !== null}
                    onClick={() => void clearRateLimit(limit.provider)}
                  >
                    {clearing === limit.provider ? "清除中…" : "清除限流"}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
