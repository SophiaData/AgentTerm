import { memo } from "react";
import {
  WORKFLOW_RUN_STATUS_LABELS,
  type BotComm,
  type RunUsageSummary,
  type WorkflowRun,
  type WorktreeLease,
} from "./botCommsTypes";

const failureHints = new Map([
  ["CLI_AUTH_REQUIRED", "请先在本机 CLI 完成登录，再核对工作区。"],
  ["CLI_ARGUMENT_REJECTED", "请核对 CLI 版本是否支持当前派发参数。"],
  ["CLI_PERMISSION_DENIED", "请核对项目的文件和命令权限。"],
  ["CLI_SANDBOX_UNAVAILABLE", "请检查 CLI 沙箱服务和子进程启动权限。"],
  ["CLI_CONNECTION_FAILED", "请检查 CLI 与模型服务的连接。"],
  ["CLI_PROVIDER_ERROR", "请检查模型服务是否可用。"],
  [
    "CLI_INVALID_REVIEW_DECISION",
    "请核对复核输出是否完整，确认决定和摘要格式正确。",
  ],
  ["CLI_NONZERO_EXIT", "请核对 CLI 退出状态和工作区改动，再决定是否重派。"],
]);

function failureHint(run: WorkflowRun, comms: BotComm[]) {
  if (run.status !== "PAUSED") return;
  const coder = run.pauseReason === "CODER_NONZERO_EXIT";
  if (!coder && run.pauseReason !== "INVALID_REVIEW_DECISION") return;
  const entry = comms.find(
    (item) =>
      item.runId === run.id &&
      item.loopIndex === run.currentLoop &&
      item.createdAt === run.updatedAt &&
      item.toActor === (coder ? "HUMAN" : "REVIEWER_SNAPSHOT"),
  );
  if (!entry) return;
  try {
    const event = JSON.parse(entry.payloadJson);
    if (
      coder &&
      event?.kind === "circuit_breaker" &&
      event.reason === run.pauseReason
    ) {
      return failureHints.get(event.stderrTail);
    }
    if (!coder && event?.kind === "decision_repair") {
      const diagnostic = event.diagnostic;
      if (typeof diagnostic !== "string") return;
      const code = diagnostic.replace(/^exit=-?\d+; /, "");
      return failureHints.get(code);
    }
  } catch {
    // Older ledgers may have plain-text diagnostics. Never render them verbatim.
  }
}

const WorkflowRunRow = memo(function WorkflowRunRow({
  run,
  usage,
  comms,
  retainedLease,
  leaseRetryDisabled,
  leaseRetryBusy,
  leaseRetryError,
  onRetryReleaseLease,
  resumeDisabled,
  resumeBusy,
  resumeError,
  onResume,
}: {
  run: WorkflowRun;
  usage?: RunUsageSummary;
  comms?: BotComm[];
  retainedLease?: WorktreeLease;
  leaseRetryDisabled?: boolean;
  leaseRetryBusy?: boolean;
  leaseRetryError?: string | null;
  onRetryReleaseLease?: (
    run: WorkflowRun,
    lease: WorktreeLease,
  ) => void | Promise<void>;
  resumeDisabled?: boolean;
  resumeBusy?: boolean;
  resumeError?: string | null;
  onResume?: (run: WorkflowRun) => void | Promise<void>;
}) {
  const hint = failureHint(run, comms ?? []);
  const blocked = run.pauseReason === "BLOCKED_NEEDS_HUMAN";
  const action = blocked ? "暂停复核并释放租约" : "重试停止并释放租约";
  const explanation = blocked
    ? "暂停保留提交和验收记录，交付仍需人工确认。"
    : `旧 Worker 未能可靠终止：运行已暂停，但 worktree 租约仍被保留（epoch ${retainedLease?.leaseEpoch}），期间不会放行新的写入者。确认旧进程状态后重试停止并释放租约。`;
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
      <div className="workflow-run-usage">
        {usage && usage.reportedAttempts > 0 ? (
          <>
            <p>
              已报告 Token · 输入 {usage.inputTokens.toLocaleString("zh-CN")} ·
              输出 {usage.outputTokens.toLocaleString("zh-CN")}
            </p>
            <p>
              Coder {usage.coderInputTokens.toLocaleString("zh-CN")} /{" "}
              {usage.coderOutputTokens.toLocaleString("zh-CN")} · Reviewer{" "}
              {usage.reviewerInputTokens.toLocaleString("zh-CN")} /{" "}
              {usage.reviewerOutputTokens.toLocaleString("zh-CN")}
            </p>
            {usage.cachedInputTokens !== null ? (
              <p>
                其中缓存读取 {usage.cachedInputTokens.toLocaleString("zh-CN")}
              </p>
            ) : null}
          </>
        ) : (
          <p>Token 用量未取得</p>
        )}
        {usage ? (
          <p>
            已取得 {usage.reportedAttempts}/{usage.attempts} 次 CLI 回执
            {usage.missingAttempts > 0 ? " · 用量不完整" : ""}
          </p>
        ) : null}
      </div>
      {run.pauseReason ? <p>暂停原因：{run.pauseReason}</p> : null}
      {hint ? <p>{hint}</p> : null}
      {run.status === "PAUSED" || run.status === "INTERRUPTED" ? (
        <div className="workflow-resume-actions">
          {resumeError ? (
            <p className="at-inline-error" role="alert">
              恢复失败：{resumeError}
            </p>
          ) : null}
          <button
            type="button"
            className="at-subtle-button"
            aria-label="核对版本并恢复运行"
            disabled={resumeDisabled || retainedLease !== undefined}
            onClick={() => onResume?.(run)}
          >
            {resumeBusy ? "核对并恢复中…" : "核对版本并恢复"}
          </button>
        </div>
      ) : null}
      {retainedLease ? (
        <div className="workflow-lease-warning">
          <strong>{blocked ? "复核需要人工介入" : "保留租约告警"}</strong>
          <span>{explanation}</span>
          {leaseRetryError ? (
            <p className="at-inline-error" role="alert">
              重试仍未释放租约：{leaseRetryError}
            </p>
          ) : null}
          <button
            type="button"
            className="at-subtle-button"
            aria-label={action}
            disabled={leaseRetryDisabled}
            onClick={() => onRetryReleaseLease?.(run, retainedLease)}
          >
            {leaseRetryBusy ? "重试中…" : action}
          </button>
        </div>
      ) : null}
    </li>
  );
});

export default WorkflowRunRow;
