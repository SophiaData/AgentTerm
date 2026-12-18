import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "../projects/types";
import type { PlanInput } from "../workbenchState";

type BoardStatus = "Todo" | "InProgress" | "InReview" | "Blocked" | "Done";
type AttemptRole = "Planner" | "Coder" | "Reviewer";
type AttemptStatus = "Running" | "Reported" | "Failed" | "Blocked" | "Exited";
type BoardTask = {
  id: string;
  projectId: string;
  title: string;
  status: BoardStatus;
  maxReviewRounds: number;
  reviewRound: number;
  humanApproved: boolean;
  activeAttemptId: string | null;
  writerLeaseId: string | null;
  createdAt: number;
  updatedAt: number;
};
type WorktreeRecord = {
  id: string;
  taskId: string;
  path: string;
  branch: string;
  writerLeaseId: string | null;
  archived: boolean;
};
type AttemptRecord = {
  id: string;
  taskId: string;
  worktreeId: string;
  role: AttemptRole;
  status: AttemptStatus;
  sessionId: string | null;
  summary: string;
  startedAt: number;
  endedAt: number | null;
};
type TaskEvent = {
  id: number | null;
  taskId: string;
  worktreeId: string | null;
  attemptId: string | null;
  kind: string;
  payload: string;
  createdAt: number;
};
type BoardSnapshot = {
  schemaVersion: number;
  tasks: BoardTask[];
  worktrees: WorktreeRecord[];
  attempts: AttemptRecord[];
  taskEvents: TaskEvent[];
  reviewComments: unknown[];
};

const STATUS_LABELS: Record<BoardStatus, string> = {
  Todo: "Todo",
  InProgress: "In Progress",
  InReview: "In Review",
  Blocked: "Blocked",
  Done: "Done",
};

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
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
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [pollExpired, setPollExpired] = useState(false);
  const [steerTask, setSteerTask] = useState<string | null>(null);
  const [steerText, setSteerText] = useState("");
  const [attachTask, setAttachTask] = useState<string | null>(null);
  const [attachPath, setAttachPath] = useState("");
  const [attachBranch, setAttachBranch] = useState("");
  const pollInFlight = useRef(false);

  const load = useCallback(async () => {
    if (pollInFlight.current) return;
    pollInFlight.current = true;
    setLoading(true);
    try {
      setSnapshot(await invoke<BoardSnapshot>("board_snapshot"));
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      pollInFlight.current = false;
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!expanded) return;
    void load();
    const startedAt = Date.now();
    const timer = window.setInterval(() => {
      if (Date.now() - startedAt >= 30 * 60 * 1000) {
        window.clearInterval(timer);
        setPollExpired(true);
        return;
      }
      if (document.visibilityState === "visible") void load();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [expanded, load]);

  async function mutate(
    command: string,
    args: Record<string, unknown>,
    success?: string,
  ) {
    if (busy) return;
    setBusy(true);
    try {
      setSnapshot(await invoke<BoardSnapshot>(command, args));
      setError(success ?? null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  }

  const worktreesByTask = useMemo(() => {
    const map = new Map<string, WorktreeRecord[]>();
    for (const worktree of snapshot?.worktrees ?? []) {
      const current = map.get(worktree.taskId) ?? [];
      current.push(worktree);
      map.set(worktree.taskId, current);
    }
    return map;
  }, [snapshot]);

  const attemptsByTask = useMemo(() => {
    const map = new Map<string, AttemptRecord[]>();
    for (const attempt of snapshot?.attempts ?? []) {
      const current = map.get(attempt.taskId) ?? [];
      current.push(attempt);
      map.set(attempt.taskId, current);
    }
    return map;
  }, [snapshot]);

  return (
    <section
      className="task-section board-panel"
      aria-labelledby="sqlite-board-title"
    >
      <div className="section-heading">
        <div>
          <p className="eyebrow">SQLite WAL · 实时轨迹</p>
          <h2 id="sqlite-board-title">多 Worktree 看板</h2>
        </div>
        <button
          type="button"
          className="ghost-button"
          disabled={loading || busy}
          onClick={() => {
            if (!expanded) setExpanded(true);
            else void load();
          }}
        >
          {loading ? "读取中…" : expanded ? "刷新看板" : "打开看板"}
        </button>
      </div>
      <div hidden={!expanded}>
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
        {(snapshot?.tasks ?? []).length === 0 ? (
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
          {(
            [
              "Todo",
              "InProgress",
              "InReview",
              "Blocked",
              "Done",
            ] as BoardStatus[]
          ).map((status) => (
            <section
              className="board-column"
              key={status}
              aria-labelledby={`board-${status}`}
            >
              <div className="section-heading">
                <h3 id={`board-${status}`}>{STATUS_LABELS[status]}</h3>
                <span className="section-caption">
                  {
                    (snapshot?.tasks ?? []).filter(
                      (task) => task.status === status,
                    ).length
                  }
                </span>
              </div>
              {(snapshot?.tasks ?? [])
                .filter((task) => task.status === status)
                .map((task) => {
                  const worktrees = worktreesByTask.get(task.id) ?? [];
                  const attempts = attemptsByTask.get(task.id) ?? [];
                  const activeAttempt =
                    attempts.find(
                      (attempt) => attempt.id === task.activeAttemptId,
                    ) ?? attempts.at(-1);
                  const events =
                    (snapshot?.taskEvents ?? []).filter(
                      (event) => event.taskId === task.id,
                    ) ?? [];
                  return (
                    <article className="board-card" key={task.id}>
                      <strong>{task.title}</strong>
                      <small>
                        项目：
                        {projects.find(
                          (project) => project.id === task.projectId,
                        )?.name ?? task.projectId}
                      </small>
                      <small>
                        评审轮次：{task.reviewRound}/{task.maxReviewRounds}
                      </small>
                      {worktrees.map((worktree) => (
                        <small key={worktree.id}>
                          Worktree：{worktree.branch} · 写者{" "}
                          {worktree.writerLeaseId ?? "空闲"}
                        </small>
                      ))}
                      {activeAttempt ? (
                        <small>
                          Attempt：{activeAttempt.role} · {activeAttempt.status}
                        </small>
                      ) : (
                        <small>当前没有 Attempt</small>
                      )}
                      <small>
                        轨迹事件：{events.length} · 批注：
                        {(snapshot?.reviewComments ?? []).filter(
                          (comment) =>
                            (comment as { taskId?: string }).taskId === task.id,
                        ).length ?? 0}
                      </small>
                      <div className="action-row">
                        <button
                          type="button"
                          className="ghost-button"
                          disabled={busy}
                          onClick={() => {
                            setAttachTask(task.id);
                            setAttachPath("");
                            setAttachBranch("");
                          }}
                        >
                          挂载 Worktree
                        </button>
                        {task.status === "InReview" ||
                        task.status === "Blocked" ? (
                          <button
                            type="button"
                            className="primary-button"
                            disabled={busy}
                            onClick={() =>
                              void mutate(
                                "board_human_finalize",
                                { taskId: task.id },
                                "人工终审已放行，任务进入 Done。",
                              )
                            }
                          >
                            人工终审放行
                          </button>
                        ) : null}
                        {activeAttempt?.role === "Reviewer" ||
                        task.status === "InReview" ? (
                          <>
                            <button
                              type="button"
                              className="ghost-button"
                              disabled={busy}
                              onClick={() =>
                                void mutate(
                                  "board_reviewer_decision",
                                  {
                                    input: {
                                      taskId: task.id,
                                      passed: true,
                                      summary: "Reviewer 通过结构化评审",
                                    },
                                  },
                                  "Reviewer 结果已记录。",
                                )
                              }
                            >
                              Reviewer 通过
                            </button>
                            <button
                              type="button"
                              className="danger-button"
                              disabled={busy}
                              onClick={() =>
                                void mutate(
                                  "board_reviewer_decision",
                                  {
                                    input: {
                                      taskId: task.id,
                                      passed: false,
                                      summary: "Reviewer 打回修复",
                                    },
                                  },
                                  "Reviewer 已打回，进入修复流程。",
                                )
                              }
                            >
                              打回修复
                            </button>
                          </>
                        ) : null}
                      </div>
                      {attachTask === task.id ? (
                        <form
                          className="board-attach"
                          onSubmit={(event) => {
                            event.preventDefault();
                            if (!attachPath.trim() || !attachBranch.trim())
                              return;
                            void mutate(
                              "board_attach_worktree",
                              {
                                worktree: {
                                  id: crypto.randomUUID(),
                                  taskId: task.id,
                                  path: attachPath.trim(),
                                  branch: attachBranch.trim(),
                                  writerLeaseId: null,
                                  archived: false,
                                },
                              },
                              "Worktree 已挂载。",
                            );
                            setAttachTask(null);
                          }}
                        >
                          <input
                            value={attachPath}
                            onChange={(event) =>
                              setAttachPath(event.target.value)
                            }
                            placeholder="Worktree 路径"
                            aria-label="Worktree 路径"
                          />
                          <input
                            value={attachBranch}
                            onChange={(event) =>
                              setAttachBranch(event.target.value)
                            }
                            placeholder="分支名"
                            aria-label="分支名"
                          />
                          <button
                            type="submit"
                            className="primary-button"
                            disabled={
                              busy || !attachPath.trim() || !attachBranch.trim()
                            }
                          >
                            保存挂载
                          </button>
                          <button
                            type="button"
                            className="ghost-button"
                            onClick={() => setAttachTask(null)}
                          >
                            取消
                          </button>
                        </form>
                      ) : null}
                      {activeAttempt?.role === "Coder" &&
                      activeAttempt.status === "Running" ? (
                        <div className="board-steer">
                          {steerTask === task.id ? (
                            <>
                              <input
                                value={steerText}
                                onChange={(event) =>
                                  setSteerText(event.target.value)
                                }
                                placeholder="输入纠偏指令"
                                aria-label="纠偏指令"
                              />
                              <button
                                type="button"
                                className="ghost-button"
                                disabled={busy || !steerText.trim()}
                                onClick={() => {
                                  const worktree = worktrees.find(
                                    (item) =>
                                      item.id === activeAttempt.worktreeId,
                                  );
                                  if (!worktree?.writerLeaseId) return;
                                  void mutate(
                                    "board_steer",
                                    {
                                      input: {
                                        taskId: task.id,
                                        worktreeId: activeAttempt.worktreeId,
                                        attemptId: activeAttempt.id,
                                        leaseId: worktree.writerLeaseId,
                                        instruction: steerText.trim(),
                                      },
                                    },
                                    "纠偏指令已写入 task_events。",
                                  );
                                  setSteerTask(null);
                                  setSteerText("");
                                }}
                              >
                                发送 Steer
                              </button>
                            </>
                          ) : (
                            <button
                              type="button"
                              className="ghost-button"
                              onClick={() => setSteerTask(task.id)}
                            >
                              Steer
                            </button>
                          )}
                        </div>
                      ) : null}
                    </article>
                  );
                })}
            </section>
          ))}
        </div>
      </div>
    </section>
  );
}
