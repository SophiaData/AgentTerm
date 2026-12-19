import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import WorkflowGraphView from "./WorkflowGraphView";
import type { BoardSnapshot, WorktreeRecord } from "./types";
import type { WorktreeReviewRequest } from "../worktree/types";
import {
  BOT_COMM_EDGE_LABELS,
  WORKFLOW_RUN_STATUS_LABELS,
  type BotComm,
  type BotCommsAppendedEvent,
  type BotCommPolicy,
  type BotCommsSnapshot,
  type WorkflowDispatchResult,
  type WorkflowRun,
} from "./botCommsTypes";

type ChangedEvent = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};

function sortComms(comms: BotComm[]): BotComm[] {
  return [...comms].sort(
    (left, right) =>
      right.createdAt - left.createdAt ||
      right.commId.localeCompare(left.commId),
  );
}

function mergeComms(comms: BotComm[], comm: BotComm): BotComm[] {
  const byId = new Map(comms.map((item) => [item.commId, item]));
  byId.set(comm.commId, comm);
  return sortComms([...byId.values()]).slice(0, 200);
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export default function WorkflowWorkspace({
  onOpenWorktreeReview,
}: {
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
}) {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [automation, setAutomation] = useState<BotCommsSnapshot | null>(null);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [selectedWorktreeId, setSelectedWorktreeId] = useState<string | null>(
    null,
  );
  const [maxLoops, setMaxLoops] = useState(3);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [policyBusy, setPolicyBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const fullLoadRef = useRef(false);
  const fullQueuedRef = useRef(false);
  const commsLoadRef = useRef(false);
  const commsQueuedRef = useRef(false);
  const fullTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const commsTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const loadRef = useRef<(quiet?: boolean) => Promise<void>>(
    async () => undefined,
  );
  const loadCommsRef = useRef<() => Promise<void>>(async () => undefined);

  const load = useCallback(async (quiet = false) => {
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
          query: { limit: 200 },
        }),
      ]);
      setSnapshot((current) =>
        current && nextBoard.revision < current.revision ? current : nextBoard,
      );
      setAutomation((current) =>
        current && nextAutomation.revision < current.revision
          ? current
          : {
              ...nextAutomation,
              comms: sortComms(nextAutomation.comms),
            },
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
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      fullLoadRef.current = false;
      setLoading(false);
      if (fullQueuedRef.current) {
        fullQueuedRef.current = false;
        void loadRef.current(true);
      }
    }
  }, []);
  loadRef.current = load;

  const loadComms = useCallback(async () => {
    if (commsLoadRef.current) {
      commsQueuedRef.current = true;
      return;
    }
    commsLoadRef.current = true;
    try {
      const next = await invoke<BotCommsSnapshot>("bot_comms_list", {
        query: { limit: 200 },
      });
      setAutomation((current) =>
        current && next.revision < current.revision
          ? current
          : { ...next, comms: sortComms(next.comms) },
      );
      setError(null);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      commsLoadRef.current = false;
      if (commsQueuedRef.current) {
        commsQueuedRef.current = false;
        void loadCommsRef.current();
      }
    }
  }, []);
  loadCommsRef.current = loadComms;

  useEffect(() => {
    let disposed = false;
    let unlisteners: UnlistenFn[] = [];
    const reload = () => {
      if (disposed || fullTimerRef.current !== null) return;
      fullTimerRef.current = setTimeout(() => {
        fullTimerRef.current = null;
        void loadRef.current(true);
      }, 60);
    };
    const reloadComms = () => {
      if (disposed || commsTimerRef.current !== null) return;
      commsTimerRef.current = setTimeout(() => {
        commsTimerRef.current = null;
        void loadCommsRef.current();
      }, 60);
    };
    void Promise.all([
      listen<ChangedEvent>("workflow:changed", reload),
      listen<ChangedEvent>("board:changed", reload),
      listen<BotCommsAppendedEvent>("bot_comms:appended", (event) => {
        if (disposed) return;
        const payload = event.payload;
        if (payload.resync) {
          reloadComms();
          return;
        }
        const comm = payload.comm;
        if (!comm) return;
        setAutomation((current) => {
          if (!current) return current;
          if (payload.seq !== null && payload.seq <= current.seq) {
            return current;
          }
          return {
            ...current,
            revision: Math.max(
              current.revision,
              payload.revision ?? current.revision,
            ),
            seq: Math.max(current.seq, payload.seq ?? current.seq),
            comms: mergeComms(current.comms, comm),
          };
        });
      }),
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
      unlisteners.forEach((stop) => stop());
      if (fullTimerRef.current !== null) clearTimeout(fullTimerRef.current);
      if (commsTimerRef.current !== null) clearTimeout(commsTimerRef.current);
    };
  }, []);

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
  const runs = useMemo(
    () =>
      automation?.runs?.filter((run) => run.taskId === selectedTaskId) ?? [],
    [automation, selectedTaskId],
  );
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
    onOpenWorktreeReview({
      projectId: selectedTask.projectId,
      worktreeId: worktree.id,
      path: worktree.path,
      branch: worktree.branch,
    });
  }

  async function dispatchWorkflow() {
    if (!selectedTask || !selectedWorktreeId || busy) return;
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
      setFeedback(result.created ? "已派发新的有界运行" : "该事项已有活跃运行");
      await load(true);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  async function togglePolicy(policy: BotCommPolicy) {
    const key = `${policy.fromRole}:${policy.toRole}:${policy.edgeType}`;
    if (policyBusy) return;
    setPolicyBusy(key);
    setError(null);
    try {
      const updated = await invoke<BotCommPolicy>("workflow_set_comm_policy", {
        update: {
          fromRole: policy.fromRole,
          toRole: policy.toRole,
          edgeType: policy.edgeType,
          allowed: !policy.allowed,
        },
      });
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
      setError(errorText(cause));
    } finally {
      setPolicyBusy(null);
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
                        value={maxLoops}
                        onChange={(event) =>
                          setMaxLoops(
                            Math.min(
                              12,
                              Math.max(1, Number(event.target.value) || 1),
                            ),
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
                    {runs.map((run) => (
                      <WorkflowRunRow key={run.id} run={run} />
                    ))}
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

function WorkflowRunRow({ run }: { run: WorkflowRun }) {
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
    </li>
  );
}
