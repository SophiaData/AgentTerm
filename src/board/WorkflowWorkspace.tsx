import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import WorkflowGraphView from "./WorkflowGraphView";
import type { BoardSnapshot, WorktreeRecord } from "./types";
import type { WorktreeReviewRequest } from "../worktree/types";
import {
  BOT_COMM_EDGE_LABELS,
  WORKFLOW_RUN_STATUS_LABELS,
  type BotCommPolicy,
  type BotCommsSnapshot,
  type WorkflowDispatchResult,
  type WorkflowRun,
  type WorktreeLease,
} from "./botCommsTypes";

type ChangedEvent = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};

function clampMaxLoopsDraft(value: string): number {
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return 1;
  return Math.min(12, Math.max(1, Math.trunc(parsed)));
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

// `bot_comms_list` caps workflow_runs at `limit`; the run list stays on that
// newest-200 window, while retained leases outside it are fetched back by id.
const RUN_WINDOW_LIMIT = 200;
// One reload never fans out into an unbounded number of per-run lookups.
const WINDOW_LEASE_LOOKUP_LIMIT = 20;

type WindowLeaseLookup = {
  runId: string;
  run: WorkflowRun | null;
  failed: boolean;
};

function WorkflowWorkspace({
  onOpenWorktreeReview,
  focusRun,
}: {
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
  focusRun?: { runId: string; seq: number } | null;
}) {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [automation, setAutomation] = useState<BotCommsSnapshot | null>(null);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [selectedWorktreeId, setSelectedWorktreeId] = useState<string | null>(
    null,
  );
  const [maxLoopsInput, setMaxLoopsInput] = useState("3");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [policyBusy, setPolicyBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [focusHint, setFocusHint] = useState<string | null>(null);
  const [windowLeaseRuns, setWindowLeaseRuns] = useState<WorkflowRun[]>([]);
  const [windowLeaseHint, setWindowLeaseHint] = useState<string | null>(null);
  const [leaseRetryRunId, setLeaseRetryRunId] = useState<string | null>(null);
  const leaseRetryRef = useRef(false);
  const [leaseRetryError, setLeaseRetryError] = useState<{
    runId: string;
    message: string;
  } | null>(null);
  const fullLoadRef = useRef(false);
  const fullQueuedRef = useRef(false);
  const fullTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);
  const loadRef = useRef<(quiet?: boolean) => Promise<void>>(
    async () => undefined,
  );
  const leaseLookupSeqRef = useRef(0);

  // Per-run lookups for leases outside the runs window. They run after the
  // main snapshot is already on screen, and a newer snapshot or unmount
  // invalidates their result through the shared sequence number.
  const reconcileWindowLeases = useCallback(async (orphanRunIds: string[]) => {
    const seq = ++leaseLookupSeqRef.current;
    const lookupIds = orphanRunIds.slice(0, WINDOW_LEASE_LOOKUP_LIMIT);
    const omitted = orphanRunIds.length - lookupIds.length;
    const results = await Promise.all(
      lookupIds.map(async (runId): Promise<WindowLeaseLookup> => {
        try {
          const snapshot = await invoke<BotCommsSnapshot>("bot_comms_list", {
            query: { runId, limit: 1 },
          });
          return {
            runId,
            run: snapshot?.runs?.find((run) => run.id === runId) ?? null,
            failed: false,
          };
        } catch {
          return { runId, run: null, failed: true };
        }
      }),
    );
    if (!mountedRef.current || seq !== leaseLookupSeqRef.current) return;
    const recovered = results.filter(
      (entry): entry is WindowLeaseLookup & { run: WorkflowRun } =>
        entry.run !== null &&
        entry.run.status === "PAUSED" &&
        entry.run.pauseReason === "WORKER_TERMINATION_FAILED",
    );
    const failedRunIds = results
      .filter((entry) => entry.failed)
      .map((entry) => entry.runId);
    setWindowLeaseRuns(recovered.map((entry) => entry.run));
    const notes: string[] = [];
    if (recovered.length > 0) {
      notes.push(
        `最近 ${RUN_WINDOW_LIMIT} 条运行之外仍有保留租约的暂停运行：${recovered
          .map((entry) => entry.runId)
          .join("、")}。已按 run id 补拉，可在对应任务中重试停止并释放租约。`,
      );
    }
    if (failedRunIds.length > 0) {
      notes.push(
        `以下窗口外保留租约的 Run 补拉失败，状态未确认，请稍后刷新重试：${failedRunIds.join("、")}。`,
      );
    }
    if (omitted > 0) {
      notes.push(
        `另有 ${omitted} 条窗口外保留租约的 Run 超过单次补拉上限 ${WINDOW_LEASE_LOOKUP_LIMIT} 条，未补拉。`,
      );
    }
    setWindowLeaseHint(notes.length > 0 ? notes.join(" ") : null);
  }, []);
  const load = useCallback(
    async (quiet = false) => {
      if (fullLoadRef.current) {
        fullQueuedRef.current = true;
        return;
      }
      fullLoadRef.current = true;
      if (!quiet) setLoading(true);
      try {
        const [nextBoard, nextAutomation] = await Promise.all([
          invoke<BoardSnapshot>("board_snapshot"),
          invoke<BotCommsSnapshot>("bot_comms_list", {
            query: { limit: RUN_WINDOW_LIMIT },
          }),
        ]);
        if (!mountedRef.current) return;
        // A newer snapshot invalidates every in-flight window-lease lookup.
        leaseLookupSeqRef.current += 1;
        // `leases` is not truncated with the runs window. A paused run that kept
        // its lease can fall outside the newest runs, so look those runs up by
        // id instead of silently losing its recovery entry. The lease table is
        // keyed by worktree, so the same run id can appear on several rows and
        // must only be looked up (and rendered) once.
        const listedRunIds = new Set(nextAutomation.runs.map((run) => run.id));
        const orphanRunIds = Array.from(
          new Set(
            (nextAutomation.leases ?? [])
              .map((lease) => lease.runId)
              .filter((runId) => !listedRunIds.has(runId)),
          ),
        );
        // The main snapshot is applied first and never waits for the per-run
        // lookups; the lookups publish their own result when they finish.
        setWindowLeaseRuns([]);
        setWindowLeaseHint(null);
        setSnapshot((current) =>
          current && nextBoard.revision < current.revision
            ? current
            : nextBoard,
        );
        setAutomation((current) =>
          current && nextAutomation.revision < current.revision
            ? current
            : { ...nextAutomation, comms: [] },
        );
        setError(null);
        setSelectedTaskId((current) => {
          if (current && nextBoard.tasks.some((task) => task.id === current)) {
            return current;
          }
          return (
            nextBoard.tasks.find((task) => task.status === "InProgress")?.id ??
            nextBoard.tasks.find((task) => task.status !== "Done")?.id ??
            nextBoard.tasks[0]?.id ??
            null
          );
        });
        if (orphanRunIds.length > 0) {
          void reconcileWindowLeases(orphanRunIds);
        }
      } catch (cause) {
        if (mountedRef.current) setError(errorText(cause));
      } finally {
        fullLoadRef.current = false;
        if (mountedRef.current) setLoading(false);
        if (mountedRef.current && fullQueuedRef.current) {
          fullQueuedRef.current = false;
          void loadRef.current(true);
        }
      }
    },
    [reconcileWindowLeases],
  );
  loadRef.current = load;

  useEffect(() => {
    let disposed = false;
    let unlisteners: UnlistenFn[] = [];
    mountedRef.current = true;
    const reload = () => {
      if (disposed || fullTimerRef.current !== null) return;
      fullTimerRef.current = setTimeout(() => {
        fullTimerRef.current = null;
        void loadRef.current(true);
      }, 60);
    };
    void Promise.all([
      listen<ChangedEvent>("workflow:changed", reload),
      listen<ChangedEvent>("board:changed", reload),
    ])
      .then((stops) => {
        if (disposed) {
          stops.forEach((stop) => stop());
          return;
        }
        unlisteners = stops;
        void loadRef.current();
      })
      .catch((cause: unknown) => {
        if (!disposed) {
          setError(errorText(cause));
          setLoading(false);
        }
      });
    return () => {
      disposed = true;
      mountedRef.current = false;
      unlisteners.forEach((stop) => stop());
      if (fullTimerRef.current !== null) clearTimeout(fullTimerRef.current);
    };
  }, []);

  const appliedFocusSeq = useRef(0);
  useEffect(() => {
    if (!focusRun || appliedFocusSeq.current === focusRun.seq) return;
    const run = automation?.runs?.find((item) => item.id === focusRun.runId);
    if (!run) {
      // The first automation read may not have finished yet; wait for it
      // before reporting that the deep-linked run is outside the list.
      if (loading || !automation) return;
      appliedFocusSeq.current = focusRun.seq;
      setFocusHint(
        `未在当前最近 ${RUN_WINDOW_LIMIT} 条自动化运行中找到 ${focusRun.runId}，可能已超出列表范围。`,
      );
      return;
    }
    // Apply the deep link once. Later automation reloads must not pull the
    // selection back after the operator navigates to another task.
    appliedFocusSeq.current = focusRun.seq;
    setFocusHint(null);
    setSelectedTaskId(run.taskId);
    setSelectedWorktreeId(run.worktreeId ?? null);
  }, [focusRun, automation, loading]);

  const selectedTask = useMemo(
    () => snapshot?.tasks.find((task) => task.id === selectedTaskId) ?? null,
    [selectedTaskId, snapshot],
  );
  const worktrees = useMemo(
    () =>
      snapshot?.worktrees.filter(
        (worktree) => worktree.taskId === selectedTaskId,
      ) ?? [],
    [selectedTaskId, snapshot],
  );
  const attempts = useMemo(
    () =>
      snapshot?.attempts.filter(
        (attempt) => attempt.taskId === selectedTaskId,
      ) ?? [],
    [selectedTaskId, snapshot],
  );
  const runs = useMemo(() => {
    const listed =
      automation?.runs?.filter((run) => run.taskId === selectedTaskId) ?? [];
    const listedIds = new Set(listed.map((run) => run.id));
    return [
      ...listed,
      ...windowLeaseRuns.filter(
        (run) => run.taskId === selectedTaskId && !listedIds.has(run.id),
      ),
    ];
  }, [automation, selectedTaskId, windowLeaseRuns]);
  const policies = useMemo(
    () =>
      automation?.policies?.filter((policy) => policy.edgeType !== "system") ??
      [],
    [automation],
  );

  useEffect(() => {
    if (
      selectedWorktreeId &&
      worktrees.some((worktree) => worktree.id === selectedWorktreeId)
    ) {
      return;
    }
    setSelectedWorktreeId(
      worktrees.find((worktree) => !worktree.archived)?.id ??
        worktrees[0]?.id ??
        null,
    );
  }, [selectedWorktreeId, worktrees]);

  function openWorktree(worktree: WorktreeRecord) {
    if (!selectedTask) return;
    const run =
      automation?.runs.find(
        (candidate) =>
          candidate.worktreeId === worktree.id &&
          (candidate.status === "RUNNING" ||
            candidate.status === "WAITING_APPROVAL" ||
            candidate.status === "PAUSED"),
      ) ??
      automation?.runs.find(
        (candidate) => candidate.worktreeId === worktree.id,
      );
    onOpenWorktreeReview({
      projectId: selectedTask.projectId,
      worktreeId: worktree.id,
      path: worktree.path,
      branch: worktree.branch,
      runId: run?.id,
    });
  }

  async function dispatchWorkflow() {
    if (!selectedTask || !selectedWorktreeId || busy) return;
    const maxLoops = clampMaxLoopsDraft(maxLoopsInput);
    setMaxLoopsInput(String(maxLoops));
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const result = await invoke<WorkflowDispatchResult>("workflow_dispatch", {
        dispatch: {
          issueId: selectedTask.id,
          taskId: selectedTask.id,
          worktreeId: selectedWorktreeId,
          budgets: { maxLoops },
        },
      });
      if (!mountedRef.current) return;
      setFeedback(result.created ? "已派发新的有界运行" : "该事项已有活跃运行");
      await load(true);
    } catch (cause) {
      if (mountedRef.current) setError(errorText(cause));
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  }

  async function togglePolicy(policy: BotCommPolicy) {
    const key = `${policy.fromRole}:${policy.toRole}:${policy.edgeType}`;
    if (policyBusy) return;
    const optimistic = { ...policy, allowed: !policy.allowed };
    setPolicyBusy(key);
    setError(null);
    setAutomation((current) =>
      current
        ? {
            ...current,
            policies: current.policies.map((item) =>
              item.fromRole === policy.fromRole &&
              item.toRole === policy.toRole &&
              item.edgeType === policy.edgeType
                ? optimistic
                : item,
            ),
          }
        : current,
    );
    try {
      const updated = await invoke<BotCommPolicy>("workflow_set_comm_policy", {
        update: {
          fromRole: policy.fromRole,
          toRole: policy.toRole,
          edgeType: policy.edgeType,
          allowed: !policy.allowed,
        },
      });
      if (!mountedRef.current) return;
      setAutomation((current) =>
        current
          ? {
              ...current,
              policies: current.policies.map((item) =>
                item.fromRole === updated.fromRole &&
                item.toRole === updated.toRole &&
                item.edgeType === updated.edgeType
                  ? updated
                  : item,
              ),
            }
          : current,
      );
    } catch (cause) {
      if (mountedRef.current) {
        setAutomation((current) =>
          current
            ? {
                ...current,
                policies: current.policies.map((item) =>
                  item.fromRole === policy.fromRole &&
                  item.toRole === policy.toRole &&
                  item.edgeType === policy.edgeType
                    ? policy
                    : item,
                ),
              }
            : current,
        );
        setError(errorText(cause));
      }
    } finally {
      if (mountedRef.current) setPolicyBusy(null);
    }
  }

  async function retryReleaseRetainedLease(
    run: WorkflowRun,
    lease: WorktreeLease,
  ) {
    if (leaseRetryRef.current) return;
    leaseRetryRef.current = true;
    setLeaseRetryRunId(run.id);
    setLeaseRetryError(null);
    setFeedback(null);
    setError(null);
    try {
      await invoke("workflow_pause", {
        runId: run.id,
        leaseEpoch: lease.leaseEpoch,
        reason: "OPERATOR_RETRY_RELEASE_LEASE",
      });
      if (!mountedRef.current) return;
      setFeedback(`已停止 Worker 并释放运行 ${run.id} 的租约`);
      await load(true);
    } catch (cause) {
      if (mountedRef.current) {
        setLeaseRetryError({ runId: run.id, message: errorText(cause) });
      }
    } finally {
      leaseRetryRef.current = false;
      if (mountedRef.current) setLeaseRetryRunId(null);
    }
  }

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
                          <option value="">尚无 Worktree</option>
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
                    <button
                      type="button"
                      className="at-subtle-button"
                      disabled={!selectedWorktreeId || busy}
                      onClick={() => void dispatchWorkflow()}
                    >
                      {busy ? "派发中…" : "派发有界运行"}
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
                      const retainedLease =
                        run.status === "PAUSED" &&
                        run.pauseReason === "WORKER_TERMINATION_FAILED"
                          ? lease
                          : undefined;
                      return (
                        <WorkflowRunRow
                          key={run.id}
                          run={run}
                          retainedLease={retainedLease}
                          leaseRetryDisabled={leaseRetryRunId !== null}
                          leaseRetryBusy={leaseRetryRunId === run.id}
                          leaseRetryError={
                            leaseRetryError?.runId === run.id
                              ? leaseRetryError.message
                              : null
                          }
                          onRetryReleaseLease={(target, retained) =>
                            void retryReleaseRetainedLease(target, retained)
                          }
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

export default memo(WorkflowWorkspace);

function WorkflowRunRow({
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
  onRetryReleaseLease?: (run: WorkflowRun, lease: WorktreeLease) => void;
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
}
