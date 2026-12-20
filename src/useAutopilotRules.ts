import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  WORKFLOW_RUN_STATUS_LABELS,
  type WorkflowRun,
} from "./board/botCommsTypes";

export type ScheduleSpec = { kind: "interval"; minutes: number };
export type ScheduledRun = {
  startedAtMs: number;
  finishedAtMs: number;
  status: string;
  output: string;
};
export type Rule = {
  id: string;
  name: string;
  projectId: string;
  schedule: ScheduleSpec;
  prompt: string;
  maxLoops: number;
  maxWallSecs: number;
  concurrencyLimit: number;
  enabled: boolean;
  nextRunAtMs: number;
  lastRun?: ScheduledRun;
  lastIdempotencyKey?: string;
  lastRunId?: string | null;
  taskId?: string | null;
  error?: string | null;
};
export type BoardTaskOption = {
  id: string;
  projectId: string;
  title: string;
  status: string;
};
export type DryRunResult = { accepted: boolean; summary: string };
export type RulePending = "toggle" | "dry-run";

/** Most automation runs read for the last-run summary lookup. */
export const AUTOPILOT_RUN_LOOKUP_LIMIT = 200;

/** Coalesces the three-way reload bursts caused by workflow/scheduled events. */
export const EVENT_RELOAD_DEBOUNCE_MS = 120;

export function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export function useAutopilotRules() {
  const [rules, setRules] = useState<Rule[]>([]);
  const [boardTasks, setBoardTasks] = useState<BoardTaskOption[]>([]);
  const [workflowRuns, setWorkflowRuns] = useState<WorkflowRun[]>([]);
  const [workflowRunsDegraded, setWorkflowRunsDegraded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const loadSeqRef = useRef(0);
  const boardTasksSeqRef = useRef(0);
  const workflowRunsSeqRef = useRef(0);

  const load = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    try {
      const next = await invoke<Rule[]>("autopilot_list");
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setRules(Array.isArray(next) ? next : []);
      setLoadError(null);
    } catch (cause) {
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setLoadError(errorText(cause));
    }
  }, []);

  const loadBoardTasks = useCallback(async () => {
    const seq = ++boardTasksSeqRef.current;
    try {
      const board = await invoke<{
        tasks?: Array<{
          id: string;
          projectId: string;
          title: string;
          status: string;
        }>;
        worktrees?: Array<{
          taskId: string;
          archived: boolean;
          writerLeaseId: string | null;
        }>;
      }>("board_snapshot");
      if (!mountedRef.current || seq !== boardTasksSeqRef.current) return;
      if (
        !board ||
        !Array.isArray(board.tasks) ||
        !Array.isArray(board.worktrees)
      ) {
        // Keep the previous options rather than clearing the selector on a
        // malformed snapshot; the next successful read replaces them.
        return;
      }
      const idleTaskIds = new Set(
        board.worktrees
          .filter(
            (worktree) =>
              !worktree.archived && !(worktree.writerLeaseId ?? "").trim(),
          )
          .map((worktree) => worktree.taskId),
      );
      setBoardTasks(
        board.tasks
          .filter((task) => task.status !== "Done" && idleTaskIds.has(task.id))
          .map((task) => ({
            id: task.id,
            projectId: task.projectId,
            title: task.title,
            status: task.status,
          })),
      );
    } catch {
      // The task selector is optional; a board read failure must not hide rules
      // or discard the options that were already loaded.
    }
  }, []);

  const loadWorkflowRuns = useCallback(async () => {
    const seq = ++workflowRunsSeqRef.current;
    try {
      const snapshot = await invoke<{
        runs?: WorkflowRun[];
        runsTruncated?: boolean;
      } | null>("bot_comms_list", {
        query: { limit: AUTOPILOT_RUN_LOOKUP_LIMIT },
      });
      if (!mountedRef.current || seq !== workflowRunsSeqRef.current) return;
      const raw = snapshot?.runs;
      const runs = Array.isArray(raw) ? raw : [];
      setWorkflowRuns(runs.slice(0, AUTOPILOT_RUN_LOOKUP_LIMIT));
      setWorkflowRunsDegraded(
        Boolean(snapshot?.runsTruncated) ||
          runs.length > AUTOPILOT_RUN_LOOKUP_LIMIT,
      );
    } catch {
      // The workflow cross-reference is optional; keep the previous summary.
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    mountedRef.current = true;
    const unlisten: Array<() => void> = [];
    const reload = () => {
      if (disposed) return;
      void load();
      void loadBoardTasks();
      void loadWorkflowRuns();
    };
    let reloadTimer: number | null = null;
    const scheduleReload = () => {
      if (disposed) return;
      if (reloadTimer !== null) window.clearTimeout(reloadTimer);
      reloadTimer = window.setTimeout(() => {
        reloadTimer = null;
        reload();
      }, EVENT_RELOAD_DEBOUNCE_MS);
    };
    void load();
    void loadBoardTasks();
    void loadWorkflowRuns();
    const timer = window.setInterval(() => void load(), 15000);
    for (const eventName of ["workflow:changed", "scheduled-tasks-changed"]) {
      void listen(eventName, scheduleReload)
        .then((stop) => {
          if (disposed) stop();
          else unlisten.push(stop);
        })
        .catch(() => undefined);
    }
    return () => {
      disposed = true;
      mountedRef.current = false;
      loadSeqRef.current += 1;
      boardTasksSeqRef.current += 1;
      workflowRunsSeqRef.current += 1;
      if (reloadTimer !== null) window.clearTimeout(reloadTimer);
      reloadTimer = null;
      for (const stop of unlisten) stop();
      window.clearInterval(timer);
    };
  }, [load, loadBoardTasks, loadWorkflowRuns]);

  return {
    rules,
    boardTasks,
    workflowRuns,
    workflowRunsDegraded,
    loadError,
    load,
    mountedRef,
  };
}

const IN_FLIGHT_RUN_STATUSES: ReadonlySet<string> = new Set([
  "RUNNING",
  "WAITING_APPROVAL",
  "QUEUED",
]);

export function formatRunDuration(milliseconds: number): string {
  if (!Number.isFinite(milliseconds) || milliseconds < 0) return "耗时未知";
  const totalSeconds = Math.round(milliseconds / 1000);
  if (totalSeconds < 1) return "不足 1 秒";
  if (totalSeconds < 60) return `${totalSeconds} 秒`;
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return seconds === 0 ? `${minutes} 分` : `${minutes} 分 ${seconds} 秒`;
}

export type LastRunSummary = {
  statusLabel: string;
  durationLabel: string;
  source: "workflow" | "scheduled";
  /** True when lastRunId was not among the 200 most recent workflow runs. */
  degraded: boolean;
};

/**
 * Last-run summary for one rule. The workflow run matched by `lastRunId` is
 * preferred; when the workflow run list is capped at 200 entries and the run
 * falls outside that window, it degrades to the scheduler-recorded run.
 */
export function summarizeLastRun(
  rule: Rule,
  workflowRuns: WorkflowRun[],
  workflowRunsDegraded: boolean,
): LastRunSummary | null {
  const scheduled = rule.lastRun;
  const linked = rule.lastRunId
    ? workflowRuns.find((run) => run.id === rule.lastRunId)
    : undefined;
  if (linked) {
    const inFlight = IN_FLIGHT_RUN_STATUSES.has(linked.status);
    return {
      statusLabel: WORKFLOW_RUN_STATUS_LABELS[linked.status] ?? linked.status,
      durationLabel: inFlight
        ? "进行中"
        : Number.isFinite(linked.startedAt) &&
            linked.startedAt > 0 &&
            Number.isFinite(linked.updatedAt) &&
            linked.updatedAt >= linked.startedAt
          ? formatRunDuration(linked.updatedAt - linked.startedAt)
          : "耗时未知",
      source: "workflow",
      degraded: false,
    };
  }
  if (!scheduled && rule.lastRunId) {
    return {
      statusLabel: workflowRunsDegraded ? "记录超出窗口" : "状态未知",
      durationLabel: "耗时未知",
      source: "workflow",
      degraded: workflowRunsDegraded,
    };
  }
  if (!scheduled) return null;
  const hasDuration =
    scheduled.startedAtMs > 0 &&
    scheduled.finishedAtMs >= scheduled.startedAtMs;
  return {
    statusLabel: scheduled.status,
    durationLabel: hasDuration
      ? formatRunDuration(scheduled.finishedAtMs - scheduled.startedAtMs)
      : "耗时未知",
    source: "scheduled",
    degraded: workflowRunsDegraded && Boolean(rule.lastRunId),
  };
}
