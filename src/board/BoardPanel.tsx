import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "../projects/types";
import type { PlanInput } from "../workbenchState";
import BoardDetailDrawer from "./BoardDetailDrawer";
import WorktreeOverview from "./WorktreeOverview";
import type { BoardSnapshot, BoardStatus, BoardTask } from "./types";
import {
  BOARD_STATUS_LABELS,
  activeAttemptFor,
  isAwaitingHumanReview,
} from "./types";

const BOARD_STATUSES: BoardStatus[] = [
  "Todo",
  "InProgress",
  "InReview",
  "Blocked",
  "Done",
];

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}

function groupByTask<T extends { taskId: string }>(
  items: T[],
): Map<string, T[]> {
  const map = new Map<string, T[]>();
  for (const item of items) {
    const current = map.get(item.taskId) ?? [];
    current.push(item);
    map.set(item.taskId, current);
  }
  return map;
}

export default function BoardPanel({
  projects,
  draft,
}: {
  projects: Project[];
  draft: PlanInput;
}) {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [pollExpired, setPollExpired] = useState(false);
  const requestSequence = useRef(0);
  const pollInFlight = useRef(false);
  const mutationInFlight = useRef(false);
  const snapshotSignature = useRef("");

  const applySnapshot = useCallback((next: BoardSnapshot) => {
    const signature = JSON.stringify(next);
    if (signature === snapshotSignature.current) return;
    snapshotSignature.current = signature;
    setSnapshot(next);
  }, []);

  const load = useCallback(
    async (silent = false) => {
      if (mutationInFlight.current || (silent && pollInFlight.current)) return;
      if (silent) pollInFlight.current = true;
      const request = ++requestSequence.current;
      if (!silent) setLoading(true);
      try {
        const next = await invoke<BoardSnapshot>("board_snapshot");
        if (request === requestSequence.current) {
          applySnapshot(next);
          setError(null);
        }
      } catch (cause) {
        if (request === requestSequence.current) {
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      } finally {
        if (silent) pollInFlight.current = false;
        if (!silent) setLoading(false);
      }
    },
    [applySnapshot],
  );

  useEffect(() => {
    if (!expanded) return;
    void load(false);
    const startedAt = Date.now();
    const timer = window.setInterval(() => {
      if (Date.now() - startedAt >= 30 * 60 * 1000) {
        window.clearInterval(timer);
        setPollExpired(true);
        return;
      }
      if (document.visibilityState === "visible") void load(true);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [expanded, load]);

  useEffect(() => {
    if (
      selectedTaskId &&
      snapshot &&
      !snapshot.tasks.some((task) => task.id === selectedTaskId)
    ) {
      setSelectedTaskId(null);
    }
  }, [selectedTaskId, snapshot]);

  async function mutate(
    command: string,
    args: Record<string, unknown>,
    success?: string,
  ): Promise<boolean> {
    if (busy) return false;
    mutationInFlight.current = true;
    requestSequence.current += 1;
    setBusy(true);
    try {
      applySnapshot(await invoke<BoardSnapshot>(command, args));
      setError(null);
      setFeedback(success ?? null);
      return true;
    } catch (cause) {
      setFeedback(null);
      setError(cause instanceof Error ? cause.message : String(cause));
      return false;
    } finally {
      mutationInFlight.current = false;
      setBusy(false);
    }
  }

  async function exportBoard(): Promise<void> {
    if (busy) return;
    mutationInFlight.current = true;
    requestSequence.current += 1;
    setBusy(true);
    try {
      const path = await invoke<string>("board_export_json");
      setError(null);
      setFeedback(`看板 JSON 已导出：${path}`);
    } catch (cause) {
      setFeedback(null);
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      mutationInFlight.current = false;
      setBusy(false);
    }
  }

  const worktreesByTask = useMemo(
    () => groupByTask(snapshot?.worktrees ?? []),
    [snapshot],
  );
  const attemptsByTask = useMemo(
    () => groupByTask(snapshot?.attempts ?? []),
    [snapshot],
  );
  const eventsByTask = useMemo(
    () => groupByTask(snapshot?.taskEvents ?? []),
    [snapshot],
  );
  const commentsByTask = useMemo(
    () => groupByTask(snapshot?.reviewComments ?? []),
    [snapshot],
  );
  const tasksByStatus = useMemo(() => {
    const map = new Map<BoardStatus, BoardTask[]>();
    for (const status of BOARD_STATUSES) map.set(status, []);
    for (const task of snapshot?.tasks ?? []) map.get(task.status)?.push(task);
    return map;
  }, [snapshot]);

  const selectedTask =
    snapshot?.tasks.find((task) => task.id === selectedTaskId) ?? null;
  const selectedWorktrees = selectedTask
    ? (worktreesByTask.get(selectedTask.id) ?? [])
    : [];
  const selectedAttempts = selectedTask
    ? (attemptsByTask.get(selectedTask.id) ?? [])
    : [];
  const selectedComments = selectedTask
    ? (commentsByTask.get(selectedTask.id) ?? [])
    : [];
  const selectedEvents = selectedTask
    ? (eventsByTask.get(selectedTask.id) ?? [])
    : [];

  function focusTask(taskId: string) {
    const card = document.getElementById(`board-task-${taskId}`);
    card?.focus();
    card?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    setSelectedTaskId(taskId);
  }

  return (
    <section
      className="task-section board-panel"
      aria-labelledby="sqlite-board-title"
    >
      <div className="section-heading board-panel-heading">
        <div>
          <p className="eyebrow">SQLite WAL · 并行 Worktree</p>
          <h2 id="sqlite-board-title">多 Worktree 看板</h2>
        </div>
        <div className="action-row">
          {expanded ? (
            <button
              type="button"
              className="ghost-button"
              disabled={busy}
              onClick={() => void exportBoard()}
            >
              导出 JSON
            </button>
          ) : null}
          <button
            type="button"
            className="ghost-button"
            disabled={loading || busy}
            onClick={() => {
              if (!expanded) setExpanded(true);
              else void load(false);
            }}
          >
            {loading ? "读取中…" : expanded ? "刷新看板" : "打开看板"}
          </button>
        </div>
      </div>
      <div hidden={!expanded}>
        {feedback ? (
          <p className="feedback feedback-success" role="status">
            {feedback}
          </p>
        ) : null}
        {error ? (
          <p className="feedback feedback-error" role="alert">
            {error}
          </p>
        ) : null}
        {pollExpired ? (
          <p className="feedback" role="status">
            实时轮询已达到 30 分钟上限，请手动刷新看板。
          </p>
        ) : null}
        <div className={`board-layout${selectedTask ? " has-drawer" : ""}`}>
          <WorktreeOverview
            worktrees={snapshot?.worktrees ?? []}
            tasks={snapshot?.tasks ?? []}
            attemptsByTask={attemptsByTask}
            selectedTaskId={selectedTaskId}
            onSelect={focusTask}
          />

          <div className="board-canvas">
            {snapshot && snapshot.tasks.length === 0 ? (
              <div className="board-empty">
                <p>SQLite 看板目前没有任务。</p>
                <button
                  type="button"
                  className="primary-button"
                  disabled={busy || !draft.projectId || !draft.goal.trim()}
                  onClick={() =>
                    void mutate(
                      "board_create_task",
                      {
                        task: {
                          id: crypto.randomUUID(),
                          projectId: draft.projectId,
                          title: draft.goal.trim(),
                          status: "Todo",
                          maxReviewRounds: 3,
                          reviewRound: 0,
                          humanApproved: false,
                          activeAttemptId: null,
                          writerLeaseId: null,
                          createdAt: 0,
                          updatedAt: 0,
                        },
                      },
                      "任务已写入 SQLite 看板。",
                    )
                  }
                >
                  将当前计划写入看板
                </button>
              </div>
            ) : null}

            <div className="board-columns">
              {BOARD_STATUSES.map((status) => (
                <section
                  className="board-column"
                  key={status}
                  aria-labelledby={`board-${status}`}
                >
                  <div className="board-column-heading">
                    <h3 id={`board-${status}`}>
                      {BOARD_STATUS_LABELS[status]}
                    </h3>
                    <span>{tasksByStatus.get(status)?.length ?? 0}</span>
                  </div>
                  {(tasksByStatus.get(status) ?? []).map((task) => {
                    const worktrees = worktreesByTask.get(task.id) ?? [];
                    const attempts = attemptsByTask.get(task.id) ?? [];
                    const activeAttempt = activeAttemptFor(task, attempts);
                    const projectName =
                      projects.find((project) => project.id === task.projectId)
                        ?.name ?? task.projectId;
                    const activeWorktreeCount = worktrees.filter(
                      (worktree) => !worktree.archived,
                    ).length;
                    const awaitingHuman = isAwaitingHumanReview(task);
                    const attention =
                      task.status === "Blocked"
                        ? "Blocked · 需要处理"
                        : awaitingHuman
                          ? "待人工终审"
                          : null;
                    return (
                      <button
                        type="button"
                        key={task.id}
                        id={`board-task-${task.id}`}
                        className={`board-card board-status-${status.toLowerCase()}${
                          attention ? " has-attention" : ""
                        }`}
                        aria-pressed={selectedTaskId === task.id}
                        onClick={() => setSelectedTaskId(task.id)}
                      >
                        <strong className="board-card-title" title={task.title}>
                          {task.title}
                        </strong>
                        <span className="board-card-context">
                          {projectName} · {activeWorktreeCount} 个 Worktree
                        </span>
                        <span className="board-card-badges">
                          <span className="board-badge is-role">
                            {activeAttempt?.role ?? "未启动"}
                          </span>
                          <span
                            className={`board-badge is-status is-${task.status.toLowerCase()}`}
                          >
                            {BOARD_STATUS_LABELS[task.status]}
                          </span>
                          <span className="board-badge is-round">
                            轮次 {task.reviewRound}/{task.maxReviewRounds}
                          </span>
                        </span>
                        {attention ? (
                          <span className="board-card-attention">
                            {attention}
                          </span>
                        ) : null}
                      </button>
                    );
                  })}
                </section>
              ))}
            </div>
          </div>

          {selectedTask ? (
            <BoardDetailDrawer
              key={selectedTask.id}
              task={selectedTask}
              worktrees={selectedWorktrees}
              attempts={selectedAttempts}
              comments={selectedComments}
              events={selectedEvents}
              busy={busy}
              mutate={mutate}
              onClose={() => setSelectedTaskId(null)}
            />
          ) : null}
        </div>
      </div>
    </section>
  );
}
