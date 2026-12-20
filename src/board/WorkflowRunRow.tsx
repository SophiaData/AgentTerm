import { memo } from "react";
import {
  WORKFLOW_RUN_STATUS_LABELS,
  type WorkflowRun,
  type WorktreeLease,
} from "./botCommsTypes";

const WorkflowRunRow = memo(function WorkflowRunRow({
  run,
  retainedLease,
  leaseRetryDisabled,
  leaseRetryBusy,
  leaseRetryError,
  onRetryReleaseLease,
}: {
  run: WorkflowRun;
  retainedLease?: WorktreeLease;
  leaseRetryDisabled?: boolean;
  leaseRetryBusy?: boolean;
  leaseRetryError?: string | null;
  onRetryReleaseLease?: (
    run: WorkflowRun,
    lease: WorktreeLease,
  ) => void | Promise<void>;
}) {
  return (
    <li data-status={run.status}>
      <div>
        <strong>{run.id}</strong>
        <span
          className={`workflow-run-status status-${run.status.toLowerCase()}`}
        >
          {WORKFLOW_RUN_STATUS_LABELS[run.status]}
        </span>
      </div>
      <dl>
        <div>
          <dt>Loop</dt>
          <dd>
            {run.currentLoop}/{run.maxLoops}
          </dd>
        </div>
        <div>
          <dt>Turns</dt>
          <dd>
            {run.currentTurns}/{run.maxTurns}
          </dd>
        </div>
        <div>
          <dt>Wall</dt>
          <dd>{run.maxWallSecs}s</dd>
        </div>
      </dl>
      {run.pauseReason ? <p>暂停原因：{run.pauseReason}</p> : null}
      {retainedLease ? (
        <div className="workflow-lease-warning">
          <strong>保留租约告警</strong>
          <span>
            旧 Worker 未能可靠终止：运行已暂停，但 worktree 租约仍被保留（epoch{" "}
            {retainedLease.leaseEpoch}
            ），期间不会放行新的写入者。确认旧进程状态后重试停止并释放租约。
          </span>
          {leaseRetryError ? (
            <p className="at-inline-error" role="alert">
              重试仍未释放租约：{leaseRetryError}
            </p>
          ) : null}
          <button
            type="button"
            className="at-subtle-button"
            aria-label="重试停止并释放租约"
            disabled={leaseRetryDisabled}
            onClick={() => onRetryReleaseLease?.(run, retainedLease)}
          >
            {leaseRetryBusy ? "重试中…" : "重试停止并释放租约"}
          </button>
        </div>
      ) : null}
    </li>
  );
});

export default WorkflowRunRow;
