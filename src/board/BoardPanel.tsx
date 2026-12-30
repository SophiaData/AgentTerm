import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Project } from "../projects/types";
import { selectedProject, type PlanInput } from "../workbenchState";
import BoardDetailDrawer from "./BoardDetailDrawer";
import WorktreeOverview from "./WorktreeOverview";
import type {
  AttemptRecord,
  BoardSnapshot,
  BoardStatus,
  BoardTask,
  ReviewComment,
  TaskEvent,
  WorktreeRecord,
} from "./types";
import {
  BOARD_STATUS_LABELS,
  TASK_ASSIGNEE_LABELS,
  TASK_PRIORITIES,
  TASK_PRIORITY_LABELS,
  activeAttemptFor,
  isAwaitingHumanReview,
} from "./types";
import type {
  WorktreeReviewLocation,
  WorktreeReviewRequest,
} from "../worktree/types";

const BOARD_STATUSES: BoardStatus[] = [
  "Todo",
  "InProgress",
  "InReview",
  "Blocked",
  "Done",
];

// Shared empty fallbacks: a fresh [] on every render would give the memoized
// drawer (and its memoized timeline/graph children) a new prop reference for
// tasks that have no rows yet, defeating the memo comparison.
const EMPTY_WORKTREES: WorktreeRecord[] = [];
const EMPTY_ATTEMPTS: AttemptRecord[] = [];
const EMPTY_COMMENTS: ReviewComment[] = [];
const EMPTY_EVENTS: TaskEvent[] = [];
const EMPTY_DEPENDENCIES: Record<string, string[]> = {};

type TeambitionPage = {
  projectId: string;
  projectName: string;
  tasks: { sourceTaskId: string; title: string; description: string | null }[];
  nextPageToken: string | null;
};

type BoardChangedPayload = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};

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
  initialSelectedTaskId = null,
  defaultExpanded = false,
  onHandoffPlan,
  handoffPending = false,
  onStartTeambitionPlan,
  boundTeambitionTaskId = null,
  onSelectedTaskChange,
  onOpenWorktreeReview,
}: {
  projects: Project[];
  draft: PlanInput;
  initialSelectedTaskId?: string | null;
  defaultExpanded?: boolean;
  onHandoffPlan?: () => Promise<boolean | undefined>;
  handoffPending?: boolean;
  onStartTeambitionPlan?: (task: BoardTask, revision: number) => void;
  boundTeambitionTaskId?: string | null;
  onSelectedTaskChange?: (taskId: string | null) => void;
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
}) {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const draftProjectId = selectedProject(draft, projects);
  const [expanded, setExpanded] = useState(
    defaultExpanded || Boolean(initialSelectedTaskId),
  );
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(
    initialSelectedTaskId,
  );
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [importProjectId, setImportProjectId] = useState("");
  const [remoteProjectId, setRemoteProjectId] = useState("");
  const [remotePage, setRemotePage] = useState<TeambitionPage | null>(null);
  const [remoteTaskId, setRemoteTaskId] = useState("");
  const selectedRemoteTask = remotePage?.tasks.find(
    (task) => task.sourceTaskId === remoteTaskId,
  );
  const requestSequence = useRef(0);
  const readsInFlight = useRef(0);
  const manualReadsInFlight = useRef(0);
  const mutationInFlight = useRef(false);
  const expandedRef = useRef(false);
  const lastAppliedRevision = useRef(0);
  const activeRevision = useRef<number | null>(null);
  const pendingRevision = useRef<number | null>(null);
  const pendingResync = useRef(false);
  const drainSilentRef = useRef<() => void>(() => {});
  const snapshotSignature = useRef("");

  const selectTask = useCallback(
    (taskId: string | null) => {
      setSelectedTaskId(taskId);
      onSelectedTaskChange?.(taskId);
    },
    [onSelectedTaskChange],
  );

  const applySnapshot = useCallback((next: BoardSnapshot) => {
    const signature = JSON.stringify(next);
    if (signature === snapshotSignature.current) return;
    snapshotSignature.current = signature;
    setSnapshot(next);
  }, []);

  const load = useCallback(
    async (silent = false, revision?: number, resync = false) => {
      if (silent && (mutationInFlight.current || readsInFlight.current > 0)) {
        if (revision !== undefined) {
          pendingRevision.current = Math.max(
            pendingRevision.current ?? 0,
            revision,
          );
        }
        pendingResync.current ||= resync;
        return;
      }
      const request = ++requestSequence.current;
      readsInFlight.current += 1;
      if (silent && revision !== undefined) activeRevision.current = revision;
      if (!silent) {
        manualReadsInFlight.current += 1;
        setLoading(true);
      }
      try {
        const next = await invoke<BoardSnapshot>("board_snapshot");
        if (request === requestSequence.current) {
          applySnapshot(next);
          setError(null);
          if (silent && revision !== undefined) {
            lastAppliedRevision.current = Math.max(
              lastAppliedRevision.current,
              revision,
            );
          }
        } else if (silent) {
          if (revision !== undefined) {
            pendingRevision.current = Math.max(
              pendingRevision.current ?? 0,
              revision,
            );
          }
          pendingResync.current ||= resync;
        }
      } catch (cause) {
        if (request === requestSequence.current) {
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      } finally {
        readsInFlight.current -= 1;
        if (silent && activeRevision.current === revision) {
          activeRevision.current = null;
        }
        if (!silent) {
          manualReadsInFlight.current -= 1;
          if (manualReadsInFlight.current === 0) setLoading(false);
        }
        drainSilentRef.current();
      }
    },
    [applySnapshot],
  );

  const drainSilent = useCallback(() => {
    if (
      !expandedRef.current ||
      mutationInFlight.current ||
      readsInFlight.current > 0
    ) {
      return;
    }
    const revision = pendingRevision.current;
    const resync = pendingResync.current;
    if (revision === null && !resync) return;
    pendingRevision.current = null;
    pendingResync.current = false;
    void load(true, revision ?? undefined, resync);
  }, [load]);
  drainSilentRef.current = drainSilent;

  useEffect(() => {
    if (!expanded) return;
    expandedRef.current = true;
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    void listen<BoardChangedPayload>("board:changed", (event) => {
      if (disposed) return;
      const revision = event.payload.revision;
      if (event.payload.resync) pendingResync.current = true;
      if (typeof revision === "number") {
        const knownRevision = Math.max(
          lastAppliedRevision.current,
          pendingRevision.current ?? 0,
          activeRevision.current ?? 0,
        );
        if (revision > knownRevision) pendingRevision.current = revision;
      }
      drainSilentRef.current();
    })
      .then((stop) => {
        if (disposed) stop();
        else {
          unlisten = stop;
          void load(false);
        }
      })
      .catch((cause: unknown) => {
        if (!disposed) {
          setError(cause instanceof Error ? cause.message : String(cause));
          void load(false);
        }
      });
    return () => {
      disposed = true;
      expandedRef.current = false;
      activeRevision.current = null;
      pendingRevision.current = null;
      pendingResync.current = false;
      lastAppliedRevision.current = 0;
      unlisten?.();
    };
  }, [expanded, load]);

  useEffect(() => {
    if (
      selectedTaskId &&
      snapshot &&
      !snapshot.tasks.some((task) => task.id === selectedTaskId)
    ) {
      selectTask(null);
    }
  }, [selectedTaskId, selectTask, snapshot]);

  // Stable identity: the drawer is memoized on shallow props, so this must not
  // be re-created by unrelated BoardPanel renders (loading/error/feedback).
  // The in-flight ref guards repeated clicks without replacing this callback.
  const mutate = useCallback(
    async (
      command: string,
      args: Record<string, unknown>,
      success?: string,
      onSnapshot?: (snapshot: BoardSnapshot) => void,
    ): Promise<boolean> => {
      if (mutationInFlight.current) return false;
      mutationInFlight.current = true;
      requestSequence.current += 1;
      setBusy(true);
      try {
        const next = await invoke<BoardSnapshot>(command, args);
        applySnapshot(next);
        onSnapshot?.(next);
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
        drainSilentRef.current();
      }
    },
    [applySnapshot],
  );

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
      drainSilentRef.current();
    }
  }

  async function queryExternalTasks(pageToken: string | null = null) {
    const projectId = remoteProjectId.trim();
    if (!projectId || mutationInFlight.current) return;
    mutationInFlight.current = true;
    setBusy(true);
    setError(null);
    setRemoteTaskId("");
    if (!pageToken) setRemotePage(null);
    try {
      const page = await invoke<TeambitionPage>("query_teambition_tasks", {
        projectId,
        pageToken,
      });
      setRemotePage(page);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      mutationInFlight.current = false;
      setBusy(false);
      drainSilentRef.current();
    }
  }

  async function importExternalTask(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      !selectedRemoteTask ||
      !projects.some((project) => project.id === importProjectId)
    )
      return;
    const { sourceTaskId, title, description } = selectedRemoteTask;
    const imported = await mutate(
      "board_import_task",
      {
        task: {
          id: crypto.randomUUID(),
          projectId: importProjectId,
          title,
          sourceSystem: "teambition",
          sourceTaskId,
          sourceDescription: description,
          sourceUrl: null,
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
      "外部任务已导入，可在工作流中确认派发。",
      (next) => {
        const task = next.tasks.find(
          (task) =>
            task.sourceSystem === "teambition" &&
            task.sourceTaskId === sourceTaskId,
        );
        if (task) selectTask(task.id);
      },
    );
    if (imported) {
      setImportOpen(false);
      setRemoteTaskId("");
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
    for (const tasks of map.values()) {
      tasks.sort(
        (left, right) =>
          TASK_PRIORITIES.indexOf(left.priority ?? "normal") -
          TASK_PRIORITIES.indexOf(right.priority ?? "normal"),
      );
    }
    return map;
  }, [snapshot]);

  const selectedTask =
    snapshot?.tasks.find((task) => task.id === selectedTaskId) ?? null;
  const selectedWorktrees = selectedTask
    ? (worktreesByTask.get(selectedTask.id) ?? EMPTY_WORKTREES)
    : EMPTY_WORKTREES;
  const selectedAttempts = selectedTask
    ? (attemptsByTask.get(selectedTask.id) ?? EMPTY_ATTEMPTS)
    : EMPTY_ATTEMPTS;
  const selectedComments = selectedTask
    ? (commentsByTask.get(selectedTask.id) ?? EMPTY_COMMENTS)
    : EMPTY_COMMENTS;
  const selectedEvents = selectedTask
    ? (eventsByTask.get(selectedTask.id) ?? EMPTY_EVENTS)
    : EMPTY_EVENTS;

  // Stable identity keeps the memoized drawer and its memoized children from
  // re-rendering on BoardPanel state changes (loading/error/feedback) that do
  // not touch the selected task's data.
  const openSelectedWorktree = useCallback(
    (worktree: WorktreeRecord, location?: WorktreeReviewLocation) => {
      if (!selectedTask) return;
      onOpenWorktreeReview({
        projectId: selectedTask.projectId,
        worktreeId: worktree.id,
        path: worktree.path,
        branch: worktree.branch,
        location,
      });
    },
    [onOpenWorktreeReview, selectedTask],
  );
  const closeDetail = useCallback(() => selectTask(null), [selectTask]);

  function focusTask(taskId: string) {
    const card = document.getElementById(`board-task-${taskId}`);
    card?.focus();
    card?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    selectTask(taskId);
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
          {expanded ? (
            <button
              type="button"
              className="ghost-button"
              disabled={busy}
              onClick={() => {
                setImportOpen((open) => !open);
                if (
                  !importProjectId &&
                  projects.some((project) => project.id === draft.projectId)
                ) {
                  setImportProjectId(draft.projectId);
                }
              }}
            >
              {importOpen ? "收起导入" : "导入外部任务"}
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
        {importOpen ? (
          <form
            className="board-import-form"
            onSubmit={(event) => void importExternalTask(event)}
          >
            <label>
              本地项目
              <select
                value={importProjectId}
                disabled={busy}
                onChange={(event) => setImportProjectId(event.target.value)}
                required
              >
                <option value="">选择本地项目</option>
                {projects.map((project) => (
                  <option key={project.id} value={project.id}>
                    {project.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Teambition 项目 ID
              <input
                value={remoteProjectId}
                disabled={busy}
                onChange={(event) => {
                  setRemoteProjectId(event.target.value);
                  setRemotePage(null);
                  setRemoteTaskId("");
                }}
                required
              />
            </label>
            <button
              type="button"
              className="ghost-button"
              disabled={busy || !remoteProjectId.trim()}
              onClick={() => void queryExternalTasks()}
            >
              查询未完成任务
            </button>
            {remotePage ? (
              <>
                <label>
                  {remotePage.projectName} · 来源任务
                  <select
                    value={remoteTaskId}
                    disabled={busy}
                    onChange={(event) => setRemoteTaskId(event.target.value)}
                  >
                    <option value="">
                      {remotePage.tasks.length
                        ? "选择任务"
                        : "本页没有未完成任务"}
                    </option>
                    {remotePage.tasks.map((task) => (
                      <option key={task.sourceTaskId} value={task.sourceTaskId}>
                        {task.title}
                      </option>
                    ))}
                  </select>
                </label>
                {selectedRemoteTask ? (
                  <pre className="board-detail-source">
                    {selectedRemoteTask.description || "无备注"}
                  </pre>
                ) : null}
                {remotePage.nextPageToken ? (
                  <button
                    type="button"
                    className="ghost-button"
                    disabled={busy}
                    onClick={() =>
                      void queryExternalTasks(remotePage.nextPageToken)
                    }
                  >
                    下一页
                  </button>
                ) : null}
              </>
            ) : null}
            <button
              type="submit"
              className="primary-button"
              disabled={busy || !selectedRemoteTask || !importProjectId}
            >
              导入所选任务
            </button>
          </form>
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
            {onHandoffPlan ? (
              <div className="board-empty">
                <button
                  type="button"
                  className="primary-button"
                  disabled={busy || handoffPending}
                  onClick={() => void onHandoffPlan()}
                >
                  将已保存计划交接受管工作流
                </button>
              </div>
            ) : null}
            {snapshot && snapshot.tasks.length === 0 && !onHandoffPlan ? (
              <div className="board-empty">
                <p>SQLite 看板目前没有任务。</p>
                <button
                  type="button"
                  className="primary-button"
                  disabled={busy || !draftProjectId || !draft.goal.trim()}
                  onClick={() => {
                    const id = crypto.randomUUID();
                    void mutate(
                      "board_import_task",
                      {
                        task: {
                          id,
                          projectId: draftProjectId,
                          title: draft.goal.trim(),
                          sourceSystem: "agentterm-local",
                          sourceTaskId: id,
                          sourceDescription: draft.scope.trim() || null,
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
                      "任务已写入 SQLite 看板，可在流转中确认派发。",
                    );
                  }}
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
                        onClick={() => selectTask(task.id)}
                      >
                        <strong className="board-card-title" title={task.title}>
                          {task.title}
                        </strong>
                        <span className="board-card-context">
                          {projectName} · {activeWorktreeCount} 个 Worktree
                        </span>
                        {task.assignee ? (
                          <span className="board-card-context">
                            {TASK_ASSIGNEE_LABELS[task.assignee.kind]} ·{" "}
                            {task.assignee.name}
                          </span>
                        ) : null}
                        <span className="board-card-badges">
                          {task.priority && task.priority !== "normal" ? (
                            <span className="board-badge">
                              {TASK_PRIORITY_LABELS[task.priority]}
                            </span>
                          ) : null}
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
              revision={snapshot?.revision ?? 0}
              tasks={snapshot?.tasks ?? []}
              taskDependencies={
                snapshot?.taskDependencies ?? EMPTY_DEPENDENCIES
              }
              worktrees={selectedWorktrees}
              attempts={selectedAttempts}
              comments={selectedComments}
              events={selectedEvents}
              workflowAdmission={snapshot?.workflowAdmission ?? null}
              parallelActive={
                snapshot?.parallelGroups?.some(
                  (group) =>
                    group.taskId === selectedTask.id && !group.released,
                ) ?? false
              }
              busy={busy}
              mutate={mutate}
              onStartTeambitionPlan={onStartTeambitionPlan}
              boundTeambitionTaskId={boundTeambitionTaskId}
              onOpenWorktree={openSelectedWorktree}
              onClose={closeDetail}
            />
          ) : null}
        </div>
      </div>
    </section>
  );
}
