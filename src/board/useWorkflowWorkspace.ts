import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { BoardSnapshot, WorktreeRecord } from "./types";
import type { WorktreeReviewRequest } from "../worktree/types";
import type {
  BotCommPolicy,
  BotCommsSnapshot,
  ParallelWorkflowAssignment,
  ReviewedDelivery,
  WorkflowDispatchResult,
  QueuedWorkflow,
  WorkflowRun,
  WorktreeLease,
} from "./botCommsTypes";
import { useDebouncedEventRefresh } from "../shared/async/useDebouncedEventRefresh";
import { useLatestRequestGuard } from "../shared/async/useLatestRequestGuard";

export type WorkflowWorkspaceProps = {
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
  focusRun?: { runId: string; seq: number } | null;
};

export function clampMaxLoopsDraft(value: string): number {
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

function isSamePolicy(
  left: Pick<BotCommPolicy, "fromRole" | "toRole" | "edgeType">,
  right: Pick<BotCommPolicy, "fromRole" | "toRole" | "edgeType">,
): boolean {
  return (
    left.fromRole === right.fromRole &&
    left.toRole === right.toRole &&
    left.edgeType === right.edgeType
  );
}

type WindowLeaseLookup = {
  runId: string;
  run: WorkflowRun | null;
  failed: boolean;
};

export function useWorkflowWorkspace({
  onOpenWorktreeReview,
  focusRun,
}: WorkflowWorkspaceProps) {
  const guard = useLatestRequestGuard();
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [automation, setAutomation] = useState<BotCommsSnapshot | null>(null);
  const [queue, setQueue] = useState<QueuedWorkflow[]>([]);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [selectedWorktreeId, setSelectedWorktreeId] = useState<string | null>(
    null,
  );
  const [maxLoopsInput, setMaxLoopsInput] = useState("3");
  const [verificationCommand, setVerificationCommand] = useState("");
  const [coderCli, setCoderCli] = useState("");
  const [reviewerCli, setReviewerCli] = useState("");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [policyBusy, setPolicyBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [focusHint, setFocusHint] = useState<string | null>(null);
  const [windowLeaseRuns, setWindowLeaseRuns] = useState<WorkflowRun[]>([]);
  const [windowLeaseHint, setWindowLeaseHint] = useState<string | null>(null);
  // Run ids the current window-lease hint was computed from, and how many
  // orphaned leases that lookup round omitted. A later snapshot that no longer
  // reports one of the ids as orphaned, or that changes the omitted count
  // ("另有 N 条…未补拉"), makes the hint stale even if every looked-up run id
  // is still orphaned.
  const windowLeaseHintRunIdsRef = useRef<Set<string>>(new Set());
  const windowLeaseHintOmittedRef = useRef(0);
  const [leaseRetryRunId, setLeaseRetryRunId] = useState<string | null>(null);
  const leaseRetryRef = useRef(false);
  // Optimistic policy flip whose `workflow_set_comm_policy` call is still in
  // flight. A refresh accepted by the revision guard can carry the list as it
  // was before that call, so the flip is overlaid on every accepted snapshot
  // until the mutation settles (success replaces it, failure rolls it back).
  const pendingPolicyRef = useRef<BotCommPolicy | null>(null);
  // Synchronous mutex for the policy mutation. `policyBusy` only disables the
  // checkboxes after React re-renders, so a same-frame second click (another
  // policy, or a double click on the same one) would still see `policyBusy ===
  // null`; the ref is what actually keeps one `togglePolicy` in flight.
  const policyBusyRef = useRef(false);
  const [leaseRetryError, setLeaseRetryError] = useState<{
    runId: string;
    message: string;
  } | null>(null);
  const [resumeRunId, setResumeRunId] = useState<string | null>(null);
  const [resumeError, setResumeError] = useState<{
    runId: string;
    message: string;
  } | null>(null);
  const fullLoadRef = useRef(false);
  const fullQueuedRef = useRef(false);
  // Highest board/automation revisions that `load` has accepted. The state
  // updaters below ignore a response older than the state they would
  // replace; side effects driven by that response (window-lease hint
  // cleanup, per-run lookups) must follow the same monotonic rule, since
  // they run before React evaluates those updaters.
  const appliedBoardRevisionRef = useRef<number | null>(null);
  const appliedAutomationRevisionRef = useRef<number | null>(null);
  const loadRef = useRef<(quiet?: boolean) => Promise<void>>(
    async () => undefined,
  );

  // Per-run lookups for leases outside the runs window. They run after the
  // main snapshot is already on screen, and a newer snapshot or unmount
  // invalidates their result through the shared sequence number.
  const reconcileWindowLeases = useCallback(
    async (orphanRunIds: string[]) => {
      const leaseSeq = guard.begin();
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
      if (!guard.isCurrent(leaseSeq)) return;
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
      windowLeaseHintRunIdsRef.current =
        notes.length > 0 ? new Set(lookupIds) : new Set();
      windowLeaseHintOmittedRef.current = notes.length > 0 ? omitted : 0;
    },
    [guard],
  );
  const load = useCallback(
    async (quiet = false) => {
      if (fullLoadRef.current) {
        fullQueuedRef.current = true;
        return;
      }
      // Only a load that really starts owns a sequence number: asking for a
      // reload while one is in flight must not supersede the in-flight request.
      const seq = guard.begin();
      fullLoadRef.current = true;
      if (!quiet) setLoading(true);
      try {
        const [nextBoard, nextAutomation, nextQueue] = await Promise.all([
          invoke<BoardSnapshot>("board_snapshot"),
          invoke<BotCommsSnapshot>("bot_comms_list", {
            query: { limit: RUN_WINDOW_LIMIT },
          }),
          // Queue support was added after the board RPC. An older daemon can
          // still serve the board and automation snapshot, so treat its
          // missing queue method as an empty queue instead of failing the
          // whole workspace load.
          invoke<QueuedWorkflow[]>("workflow_queue").catch(() => []),
        ]);
        if (!guard.isCurrent(seq)) return;
        setQueue(nextQueue ?? []);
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
        // `setSnapshot` / `setAutomation` below ignore a response whose
        // revision is older than the state they would replace. The window
        // lease hint belongs to that same state: a late, out-of-order
        // snapshot must not clear a hint that still matches the newer
        // automation state on screen (nor start lookups from its stale
        // orphan list).
        const boardIsStale =
          appliedBoardRevisionRef.current !== null &&
          nextBoard.revision < appliedBoardRevisionRef.current;
        const automationIsStale =
          appliedAutomationRevisionRef.current !== null &&
          nextAutomation.revision < appliedAutomationRevisionRef.current;
        if (!boardIsStale) appliedBoardRevisionRef.current = nextBoard.revision;
        if (!automationIsStale) {
          appliedAutomationRevisionRef.current = nextAutomation.revision;
        }
        setSnapshot((current) =>
          current && nextBoard.revision < current.revision
            ? current
            : nextBoard,
        );
        setAutomation((current) => {
          // A stale response is ignored as a whole: the accepted state already
          // carries any pending optimistic policy, so rebuilding it would only
          // allocate a new object and re-render for nothing.
          if (current && nextAutomation.revision < current.revision) {
            return current;
          }
          const comms = (nextAutomation.comms ?? []).filter(
            (item) => item.fromActor === "SYSTEM" && item.edgeType === "system",
          );
          const accepted = { ...nextAutomation, comms };
          const pendingPolicy = pendingPolicyRef.current;
          if (!pendingPolicy) return accepted;
          return {
            ...accepted,
            policies: accepted.policies.map((item) =>
              isSamePolicy(item, pendingPolicy) ? pendingPolicy : item,
            ),
          };
        });
        // The main snapshot is applied first and never waits for the per-run
        // lookups; the lookups publish their own result when they finish.
        if (!automationIsStale) {
          if (orphanRunIds.length > 0) {
            // The previous hint names the run ids whose lease lookups produced
            // it and the number of orphaned leases those lookups omitted. Once
            // this snapshot no longer reports one of the ids as orphaned (it is
            // back in the runs window or its lease is gone), or its omitted
            // count differs (the "另有 N 条…未补拉" part would be wrong), drop
            // the stale warning now; this round's reconcile writes the new one
            // as a whole when it lands.
            const pending = new Set(orphanRunIds);
            const hintedRunIds = windowLeaseHintRunIdsRef.current;
            const omitted = Math.max(
              0,
              orphanRunIds.length - WINDOW_LEASE_LOOKUP_LIMIT,
            );
            if (
              hintedRunIds.size > 0 &&
              (!Array.from(hintedRunIds).every((runId) => pending.has(runId)) ||
                windowLeaseHintOmittedRef.current !== omitted)
            ) {
              windowLeaseHintRunIdsRef.current = new Set();
              windowLeaseHintOmittedRef.current = 0;
              setWindowLeaseHint(null);
            }
            // Keep previously recovered rows that are still orphaned and the
            // rest of the hint on screen until this round's lookups replace them
            // as a whole, so a routine refresh does not flash the warning away.
            setWindowLeaseRuns((current) =>
              current.filter((run) => pending.has(run.id)),
            );
          } else {
            windowLeaseHintRunIdsRef.current = new Set();
            windowLeaseHintOmittedRef.current = 0;
            setWindowLeaseRuns([]);
            setWindowLeaseHint(null);
          }
        }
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
        if (orphanRunIds.length > 0 && !automationIsStale) {
          void reconcileWindowLeases(orphanRunIds);
        }
      } catch (cause) {
        if (guard.isCurrent(seq)) setError(errorText(cause));
      } finally {
        fullLoadRef.current = false;
        if (guard.active) setLoading(false);
        if (guard.active && fullQueuedRef.current) {
          fullQueuedRef.current = false;
          void loadRef.current(true);
        }
      }
    },
    [guard, reconcileWindowLeases],
  );
  loadRef.current = load;

  useDebouncedEventRefresh(
    ["workflow:changed", "board:changed"],
    () => {
      void loadRef.current(true);
    },
    {
      delayMs: 60,
      onSubscribed: () => {
        void loadRef.current();
      },
      onError: (cause) => {
        setError(errorText(cause));
        setLoading(false);
      },
    },
  );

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

  function openWorktree(worktree: WorktreeRecord, runId?: string) {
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
      runId: runId ?? run?.id,
    });
  }

  const parallelBusyRef = useRef(false);
  async function mutateParallel(
    command: string,
    args: Record<string, unknown>,
    success: string,
  ) {
    if (busy || parallelBusyRef.current) return;
    parallelBusyRef.current = true;
    setBusy(true);
    setError(null);
    setFeedback(null);
    let failure: string | null = null;
    try {
      await invoke(command, args);
      if (guard.active) setFeedback(success);
    } catch (cause) {
      failure = errorText(cause);
    } finally {
      // Admission and worker startup are separate; refresh even if startup
      // failed, so the occupied group remains visible and recoverable.
      if (guard.active) {
        await load(true);
        if (failure) setError(failure);
        setBusy(false);
      }
      parallelBusyRef.current = false;
    }
  }

  async function dispatchParallelWorkflow(
    groupId: string,
    assignments: [ParallelWorkflowAssignment, ParallelWorkflowAssignment],
  ) {
    if (!selectedTask) return;
    await mutateParallel(
      "workflow_parallel_dispatch",
      { dispatch: { groupId, taskId: selectedTask.id, assignments } },
      "已请求并行派发，请核对两项运行状态。",
    );
  }

  async function finalizeParallelWorkflow(deliveries: ReviewedDelivery[]) {
    if (!selectedTask) return;
    await mutateParallel(
      "board_human_finalize",
      { taskId: selectedTask.id, reviewedDeliveries: deliveries },
      "两项终审均已放行。",
    );
  }

  async function abandonParallelWorkflow(groupId: string) {
    if (!selectedTask || !snapshot) return;
    await mutateParallel(
      "workflow_parallel_abandon",
      { taskId: selectedTask.id, groupId, expectedRevision: snapshot.revision },
      "并行组已放弃，任务进入 Blocked。",
    );
  }

  async function pauseParallelRun(lease: WorktreeLease) {
    await mutateParallel(
      "workflow_pause",
      {
        runId: lease.runId,
        leaseEpoch: lease.leaseEpoch,
        reason: "OPERATOR_PAUSED_PARALLEL_RUN",
      },
      "已暂停分工，请核对租约状态。",
    );
  }

  async function dispatchWorkflow(enqueue = false) {
    if (!selectedTask || busy || parallelBusyRef.current) return;
    let verificationArgv: string[] = [];
    if (verificationCommand.trim()) {
      try {
        const parsed: unknown = JSON.parse(verificationCommand);
        if (
          !Array.isArray(parsed) ||
          !parsed.length ||
          !parsed.every((arg) => typeof arg === "string") ||
          !parsed[0].trim()
        ) {
          throw new Error("invalid argv");
        }
        verificationArgv = parsed;
      } catch {
        setError(
          '验收命令需要 JSON 字符串数组，例如 ["python","scripts/check.py"]',
        );
        return;
      }
    }
    const maxLoops = clampMaxLoopsDraft(maxLoopsInput);
    setMaxLoopsInput(String(maxLoops));
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const dispatch = {
        issueId: selectedTask.id,
        taskId: selectedTask.id,
        worktreeId: selectedWorktreeId ?? "",
        budgets: { maxLoops },
        ...(verificationArgv.length ? { verificationArgv } : {}),
        ...(coderCli ? { coderCli } : {}),
        ...(reviewerCli ? { reviewerCli } : {}),
      };
      if (enqueue) {
        const next = await invoke<QueuedWorkflow[]>("workflow_enqueue", {
          dispatch,
        });
        if (!guard.active) return;
        setQueue(next);
        setFeedback("任务已加入持久队列");
      } else {
        const result = await invoke<WorkflowDispatchResult>(
          "workflow_dispatch",
          { dispatch },
        );
        if (!guard.active) return;
        setFeedback(
          result.created ? "已派发新的有界运行" : "该事项已有活跃运行",
        );
      }
      await load(true);
    } catch (cause) {
      if (guard.active) setError(errorText(cause));
    } finally {
      if (guard.active) setBusy(false);
    }
  }

  async function manageQueuedTask(entry: QueuedWorkflow, promote: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    setFeedback(null);
    const params = { taskId: entry.dispatch.taskId, sequence: entry.sequence };
    try {
      if (promote) {
        await invoke<WorkflowDispatchResult>("workflow_promote", params);
        if (!guard.active) return;
        setFeedback("队首任务已派发");
      } else {
        const next = await invoke<QueuedWorkflow[]>(
          "workflow_cancel_queued",
          params,
        );
        if (!guard.active) return;
        setQueue(next);
        setFeedback("已取消排队任务");
      }
      await load(true);
    } catch (cause) {
      if (guard.active) setError(errorText(cause));
    } finally {
      if (guard.active) setBusy(false);
    }
  }

  async function togglePolicy(policy: BotCommPolicy) {
    // Ref first: it is set synchronously, so a second call in the same frame
    // (before the disabled checkbox re-renders) is rejected without touching
    // the in-flight request's overlay, busy state or server write.
    if (policyBusyRef.current || policyBusy) return;
    policyBusyRef.current = true;
    const key = `${policy.fromRole}:${policy.toRole}:${policy.edgeType}`;
    const optimistic = { ...policy, allowed: !policy.allowed };
    pendingPolicyRef.current = optimistic;
    setPolicyBusy(key);
    setError(null);
    setAutomation((current) =>
      current
        ? {
            ...current,
            policies: current.policies.map((item) =>
              isSamePolicy(item, optimistic) ? optimistic : item,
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
      if (!guard.active) return;
      setAutomation((current) =>
        current
          ? {
              ...current,
              policies: current.policies.map((item) =>
                isSamePolicy(item, updated) ? updated : item,
              ),
            }
          : current,
      );
    } catch (cause) {
      if (guard.active) {
        setAutomation((current) =>
          current
            ? {
                ...current,
                policies: current.policies.map((item) =>
                  isSamePolicy(item, policy) ? policy : item,
                ),
              }
            : current,
        );
        setError(errorText(cause));
      }
    } finally {
      // Clear only the overlay this request installed; never a newer one.
      if (pendingPolicyRef.current === optimistic)
        pendingPolicyRef.current = null;
      // The ref is released even when the guard is inactive (unmount), the
      // mutex belongs to this call; the React state only updates while mounted.
      policyBusyRef.current = false;
      if (guard.active) setPolicyBusy(null);
    }
  }

  // Stable identity so the memoized WorkflowRunRow is not re-rendered on
  // every keystroke in the workspace.
  const retryReleaseRetainedLease = useCallback(
    async (run: WorkflowRun, lease: WorktreeLease) => {
      if (leaseRetryRef.current) return;
      const blocked = run.pauseReason === "BLOCKED_NEEDS_HUMAN";
      leaseRetryRef.current = true;
      setLeaseRetryRunId(run.id);
      setLeaseRetryError(null);
      setFeedback(null);
      setError(null);
      try {
        await invoke("workflow_pause", {
          runId: run.id,
          leaseEpoch: lease.leaseEpoch,
          reason: blocked
            ? "OPERATOR_PAUSED_BLOCKED_REVIEW"
            : "OPERATOR_RETRY_RELEASE_LEASE",
        });
        if (!guard.active) return;
        setFeedback(
          blocked
            ? "已暂停本次复核并释放租约。产物和记录已保留，核实后可重新派发。"
            : `已停止 Worker 并释放运行 ${run.id} 的租约`,
        );
        await load(true);
      } catch (cause) {
        if (guard.active) {
          setLeaseRetryError({ runId: run.id, message: errorText(cause) });
        }
      } finally {
        leaseRetryRef.current = false;
        if (guard.active) setLeaseRetryRunId(null);
      }
    },
    [guard, load],
  );

  const resumeWorkflow = useCallback(
    async (run: WorkflowRun) => {
      if (resumeRunId) return;
      setResumeRunId(run.id);
      setResumeError(null);
      setError(null);
      setFeedback(null);
      try {
        await invoke<WorkflowDispatchResult>("workflow_resume", {
          runId: run.id,
        });
        if (!guard.active) return;
        setFeedback(`已核对版本并恢复运行 ${run.id}`);
        await load(true);
      } catch (cause) {
        if (guard.active) {
          setResumeError({ runId: run.id, message: errorText(cause) });
        }
      } finally {
        if (guard.active) setResumeRunId(null);
      }
    },
    [guard, load, resumeRunId],
  );

  return {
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
    dispatchParallelWorkflow,
    finalizeParallelWorkflow,
    abandonParallelWorkflow,
    pauseParallelRun,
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
  };
}

export type WorkflowWorkspaceModel = ReturnType<typeof useWorkflowWorkspace>;
