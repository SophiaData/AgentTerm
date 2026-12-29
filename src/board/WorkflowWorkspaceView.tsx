import WorkflowGraphView from "./WorkflowGraphView";
import WorkflowRunRow from "./WorkflowRunRow";
import ParallelWorkflow from "./ParallelWorkflow";
import { BOT_COMM_EDGE_LABELS } from "./botCommsTypes";
import {
  clampMaxLoopsDraft,
  type WorkflowWorkspaceModel,
} from "./useWorkflowWorkspace";

export default function WorkflowWorkspaceView({
  model,
}: {
  model: WorkflowWorkspaceModel;
}) {
  const {
    snapshot,
    automation,
    queue,
    selectedTaskId,
    selectedWorktreeId,
    maxLoopsInput,
    verificationCommand,
    coderCli,
    reviewerCli,
    loading,
    busy,
    policyBusy,
    error,
    feedback,
    focusHint,
    windowLeaseHint,
    leaseRetryRunId,
    leaseRetryError,
    resumeRunId,
    resumeError,
    selectedTask,
    worktrees,
    attempts,
    runs,
    policies,
    load,
    openWorktree,
    dispatchWorkflow,
    manageQueuedTask,
    togglePolicy,
    retryReleaseRetainedLease,
    resumeWorkflow,
    setSelectedTaskId,
    setSelectedWorktreeId,
    setMaxLoopsInput,
    setVerificationCommand,
    setCoderCli,
    setReviewerCli,
  } = model;
  const parallelActive = snapshot?.parallelGroups?.some(
    (group) => group.taskId === selectedTaskId && !group.released,
  );

  return (
    <section
      className="at-space workflow-workspace"
      aria-labelledby="workflow-space-title"
    >
      <div className="at-space-heading">
        <div>
          <span className="at-kicker">Workflow graph</span>
          <h1 id="workflow-space-title">流转拓扑与 Bot 通信审计</h1>
        </div>
        <button
          type="button"
          className="at-subtle-button"
          disabled={loading}
          onClick={() => void load()}
        >
          {loading ? "读取中…" : "刷新"}
        </button>
      </div>

      {error ? (
        <div className="at-inline-error" role="alert">
          <strong>无法读取工作流</strong>
          <span>{error}</span>
        </div>
      ) : null}
      {feedback ? (
        <div className="at-inline-feedback" role="status">
          {feedback}
        </div>
      ) : null}
      {focusHint ? (
        <div className="at-inline-feedback" role="status">
          {focusHint}
        </div>
      ) : null}
      {windowLeaseHint ? (
        <p className="workflow-lease-window-note" role="status">
          {windowLeaseHint}
        </p>
      ) : null}

      {!loading && snapshot && snapshot.tasks.length === 0 ? (
        <div className="at-empty-state">
          <strong>还没有可展示的工作流</strong>
          <p>在 Board 创建任务并启动 Bot 后，这里会呈现拓扑和通信审计。</p>
        </div>
      ) : null}

      {snapshot && snapshot.tasks.length > 0 ? (
        <div className="workflow-workspace-layout">
          <nav className="workflow-task-list" aria-label="工作流任务">
            {snapshot.tasks.map((task) => (
              <button
                key={task.id}
                type="button"
                aria-current={task.id === selectedTaskId ? "true" : undefined}
                onClick={() => setSelectedTaskId(task.id)}
              >
                <span>{task.title}</span>
                <small>
                  {task.status} · 轮次 {task.reviewRound}/{task.maxReviewRounds}
                </small>
              </button>
            ))}
          </nav>
          {selectedTask ? (
            <div className="workflow-workspace-graph">
              <div className="workflow-automation-grid">
                <section
                  className="workflow-rule-card"
                  aria-labelledby="workflow-dispatch-budget"
                >
                  <div>
                    <span className="at-kicker">Bounded run</span>
                    <strong id="workflow-dispatch-budget">派发预算</strong>
                  </div>
                  <div className="workflow-rule-controls">
                    <label>
                      <span>Worktree</span>
                      <select
                        value={selectedWorktreeId ?? ""}
                        onChange={(event) =>
                          setSelectedWorktreeId(event.target.value || null)
                        }
                      >
                        {worktrees.length === 0 ? (
                          <option value="">自动创建独立 Worktree</option>
                        ) : null}
                        {worktrees.map((worktree) => (
                          <option key={worktree.id} value={worktree.id}>
                            {worktree.branch}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label>
                      <span>max_loops</span>
                      <input
                        type="number"
                        min={1}
                        max={12}
                        value={maxLoopsInput}
                        onChange={(event) =>
                          setMaxLoopsInput(event.target.value)
                        }
                        onBlur={() =>
                          setMaxLoopsInput(
                            String(clampMaxLoopsDraft(maxLoopsInput)),
                          )
                        }
                      />
                    </label>
                    <label>
                      <span>Coder CLI</span>
                      <select
                        value={coderCli}
                        disabled={busy}
                        onChange={(event) => setCoderCli(event.target.value)}
                      >
                        <option value="">默认配置</option>
                        <option value="codex">Codex</option>
                        <option value="claude">Claude Code</option>
                      </select>
                    </label>
                    <label>
                      <span>Reviewer CLI</span>
                      <select
                        value={reviewerCli}
                        disabled={busy}
                        onChange={(event) => setReviewerCli(event.target.value)}
                      >
                        <option value="">默认配置</option>
                        <option value="codex">Codex</option>
                        <option value="claude">Claude Code</option>
                      </select>
                    </label>
                    <label>
                      <span>验收命令（可选 JSON 参数数组）</span>
                      <input
                        value={verificationCommand}
                        disabled={busy}
                        onChange={(event) =>
                          setVerificationCommand(event.target.value)
                        }
                        placeholder='["python","scripts/check.py"]'
                      />
                    </label>
                    <button
                      type="button"
                      className="at-subtle-button"
                      disabled={busy || parallelActive}
                      onClick={() => void dispatchWorkflow()}
                    >
                      {busy ? "派发中…" : "派发有界运行"}
                    </button>
                    <button
                      type="button"
                      className="at-subtle-button"
                      disabled={busy || parallelActive}
                      onClick={() => void dispatchWorkflow(true)}
                    >
                      加入队列
                    </button>
                  </div>
                </section>

                <section
                  className="workflow-rule-card"
                  aria-labelledby="workflow-comm-policy"
                >
                  <div>
                    <span className="at-kicker">Communication policy</span>
                    <strong id="workflow-comm-policy">方向性通信权限</strong>
                  </div>
                  <div className="workflow-policy-list">
                    {policies.map((policy) => {
                      const key = `${policy.fromRole}:${policy.toRole}:${policy.edgeType}`;
                      return (
                        <label key={key}>
                          <input
                            type="checkbox"
                            checked={policy.allowed}
                            disabled={policyBusy !== null}
                            onChange={() => void togglePolicy(policy)}
                          />
                          <span>
                            {policy.fromRole} → {policy.toRole}
                          </span>
                          <small>{BOT_COMM_EDGE_LABELS[policy.edgeType]}</small>
                        </label>
                      );
                    })}
                  </div>
                </section>
              </div>

              <ParallelWorkflow key={selectedTask.id} model={model} />

              {queue.length > 0 ? (
                <section className="workflow-runs" aria-label="持久任务队列">
                  <div className="workflow-section-heading">
                    <strong>持久任务队列</strong>
                    <span>{queue.length} 项</span>
                  </div>
                  <ol>
                    {queue.map((entry) => (
                      <li key={entry.sequence}>
                        <strong>
                          {entry.position}.{" "}
                          {snapshot.tasks.find(
                            (task) => task.id === entry.dispatch.taskId,
                          )?.title ?? entry.dispatch.taskId}
                        </strong>
                        <button
                          type="button"
                          disabled={busy || entry.position !== 1}
                          className="at-subtle-button"
                          onClick={() => void manageQueuedTask(entry, true)}
                        >
                          派发队首
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          className="at-subtle-button"
                          onClick={() => void manageQueuedTask(entry, false)}
                        >
                          取消排队
                        </button>
                      </li>
                    ))}
                  </ol>
                </section>
              ) : null}
              <section
                className="workflow-runs"
                aria-labelledby="workflow-runs-title"
              >
                <div className="workflow-section-heading">
                  <strong id="workflow-runs-title">实时流转状态</strong>
                  <span>{runs.length} 条</span>
                </div>
                {runs.length === 0 ? (
                  <p className="workflow-run-empty">该任务尚无有界运行。</p>
                ) : (
                  <ol>
                    {runs.map((run) => {
                      const lease = automation?.leases?.find(
                        (candidate) => candidate.runId === run.id,
                      );
                      const failedStop =
                        run.status === "PAUSED" &&
                        run.pauseReason === "WORKER_TERMINATION_FAILED";
                      const blockedReview =
                        run.status === "WAITING_APPROVAL" &&
                        run.pauseReason === "BLOCKED_NEEDS_HUMAN" &&
                        lease?.ownerRole === "HUMAN" &&
                        lease.childPid === null &&
                        lease.worktreeId === run.worktreeId;
                      const retainedLease =
                        failedStop || blockedReview ? lease : undefined;
                      return (
                        <WorkflowRunRow
                          key={run.id}
                          run={run}
                          usage={automation?.runUsage?.find(
                            (usage) => usage.runId === run.id,
                          )}
                          comms={automation?.comms}
                          retainedLease={retainedLease}
                          leaseRetryDisabled={leaseRetryRunId !== null}
                          leaseRetryBusy={leaseRetryRunId === run.id}
                          leaseRetryError={
                            leaseRetryError?.runId === run.id
                              ? leaseRetryError.message
                              : null
                          }
                          onRetryReleaseLease={retryReleaseRetainedLease}
                          resumeDisabled={
                            resumeRunId !== null || lease !== undefined
                          }
                          resumeBusy={resumeRunId === run.id}
                          resumeError={
                            resumeError?.runId === run.id
                              ? resumeError.message
                              : null
                          }
                          onResume={resumeWorkflow}
                        />
                      );
                    })}
                  </ol>
                )}
              </section>

              <WorkflowGraphView
                task={selectedTask}
                worktrees={worktrees}
                attempts={attempts}
                onOpenWorktree={openWorktree}
              />
            </div>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
