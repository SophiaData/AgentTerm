import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AttemptRecord, BoardTask, WorktreeRecord } from "./types";
import { activeAttemptFor } from "./types";
import {
  WORKFLOW_EDGE_LABELS,
  WORKFLOW_PERMISSION_LABELS,
  type WorkflowBinding,
  type WorkflowEdge,
  type WorkflowGraph,
  type WorkflowNodeKind,
  type WorkflowReadBinding,
  type WorkflowRole,
  type WorkflowSnapshot,
} from "./workflowTypes";

type ChangedPayload = {
  revision?: number | null;
  seq?: number | null;
  resync?: boolean;
};

const ROLE_ORDER: Record<WorkflowRole, number> = {
  Planner: 0,
  Coder: 1,
  Reviewer: 2,
};

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke: call } = await import("@tauri-apps/api/core");
  return call<T>(command, args);
}

function sessionFor(taskId: string, role: "Coder" | "Reviewer"): string {
  return `workflow-${taskId}-${role.toLowerCase()}`;
}

function standardGraph(
  task: BoardTask,
  worktree: WorktreeRecord,
  reviewWorktree: WorktreeRecord,
  ownerSessionId: string,
): WorkflowGraph {
  const coderSessionId = sessionFor(task.id, "Coder");
  const reviewerSessionId = sessionFor(task.id, "Reviewer");
  const node = (
    id: string,
    role: WorkflowRole,
    boundWorktreeId: string,
    sessionId: string,
  ) => {
    const kind: WorkflowNodeKind = role === "Planner" ? "session" : "bot";
    return {
      id,
      kind,
      role,
      projectId: task.projectId,
      taskId: task.id,
      worktreeId: boundWorktreeId,
      sessionId,
    };
  };
  return {
    id: `workflow-${crypto.randomUUID()}`,
    projectId: task.projectId,
    taskId: task.id,
    worktreeId: worktree.id,
    ownerSessionId,
    currentNodeId: "planner",
    nodes: [
      node("planner", "Planner", worktree.id, ownerSessionId),
      node("coder", "Coder", worktree.id, coderSessionId),
      node("reviewer", "Reviewer", reviewWorktree.id, reviewerSessionId),
    ],
    edges: [
      {
        id: "planner-to-coder",
        fromNodeId: "planner",
        toNodeId: "coder",
        edgeType: "handoff",
        directionPermission: "coordinate",
        requiresHumanApproval: false,
        authorized: true,
      },
      {
        id: "coder-to-reviewer",
        fromNodeId: "coder",
        toNodeId: "reviewer",
        edgeType: "review_loop",
        directionPermission: "read_only",
        requiresHumanApproval: false,
        authorized: true,
      },
      {
        id: "reviewer-to-coder-merge",
        fromNodeId: "reviewer",
        toNodeId: "coder",
        edgeType: "merge",
        directionPermission: "human_gate",
        requiresHumanApproval: true,
        authorized: true,
      },
    ],
  };
}

function eventTime(timestamp: number): string {
  return new Date(timestamp).toLocaleTimeString("zh-CN", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function WorkflowGraphView({
  task,
  worktrees,
  attempts,
  onOpenWorktree,
}: {
  task: BoardTask;
  worktrees: WorktreeRecord[];
  attempts: AttemptRecord[];
  onOpenWorktree: (worktree: WorktreeRecord) => void;
}) {
  const activeAttempt = activeAttemptFor(task, attempts);
  const activeWorktrees = worktrees.filter((worktree) => !worktree.archived);
  const worktree =
    activeWorktrees.find(
      (candidate) => candidate.id === activeAttempt?.worktreeId,
    ) ?? activeWorktrees[0];
  const worktreeId = worktree?.id;
  const [snapshot, setSnapshot] = useState<WorkflowSnapshot | null>(null);
  const [loading, setLoading] = useState(Boolean(worktree));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const snapshotRef = useRef<WorkflowSnapshot | null>(null);
  const signatureRef = useRef("");
  const requestSequenceRef = useRef(0);
  const inFlightRef = useRef(false);
  const busyRef = useRef(false);
  const activeRevisionRef = useRef<number | null>(null);
  const pendingRevisionRef = useRef<number | null>(null);
  const pendingResyncRef = useRef(false);
  const lastAppliedRevisionRef = useRef(0);
  const drainRef = useRef<() => void>(() => {});
  // The graph is a task-domain control object, so its binding must survive
  // Attempt replacement and must not be fed back from the snapshot into the
  // effect that loads that snapshot.
  const ownerSessionId = `workflow-${task.id}-planner`;

  const applySnapshot = useCallback((next: WorkflowSnapshot) => {
    snapshotRef.current = next;
    inFlightRef.current = false;
    const signature = JSON.stringify(next);
    if (signature !== signatureRef.current) {
      signatureRef.current = signature;
      setSnapshot(next);
    }
    lastAppliedRevisionRef.current = Math.max(
      lastAppliedRevisionRef.current,
      next.revision,
    );
  }, []);

  const currentBinding = useCallback((): WorkflowBinding | null => {
    const graph = snapshotRef.current?.graphs[0]?.graph;
    const currentNode = graph
      ? graph.nodes.find((candidate) => candidate.id === graph.currentNodeId)
      : undefined;
    const boundWorktreeId = currentNode?.worktreeId ?? worktreeId;
    const sessionId = currentNode?.sessionId ?? ownerSessionId;
    if (!boundWorktreeId) return null;
    return {
      projectId: task.projectId,
      taskId: task.id,
      worktreeId: boundWorktreeId,
      sessionId,
      expectedRevision: snapshotRef.current?.revision ?? 0,
    };
  }, [ownerSessionId, task.id, task.projectId, worktreeId]);

  const load = useCallback(
    async (silent = false, revision?: number, resync = false) => {
      if (!worktreeId) return;
      if (inFlightRef.current || busyRef.current) {
        if (revision !== undefined) {
          pendingRevisionRef.current = Math.max(
            pendingRevisionRef.current ?? 0,
            revision,
          );
        }
        pendingResyncRef.current ||= resync;
        return;
      }
      const binding = currentBinding();
      if (!binding) return;
      const request = ++requestSequenceRef.current;
      inFlightRef.current = true;
      if (silent && revision !== undefined) {
        activeRevisionRef.current = revision;
      }
      if (!silent) setLoading(true);
      try {
        const readBinding: WorkflowReadBinding = {
          projectId: binding.projectId,
          taskId: binding.taskId,
          worktreeId: binding.worktreeId,
          sessionId: binding.sessionId,
        };
        const next = await invoke<WorkflowSnapshot>("workflow_snapshot", {
          binding: readBinding,
        });
        if (request === requestSequenceRef.current) {
          applySnapshot(next);
          if (silent && revision !== undefined) {
            lastAppliedRevisionRef.current = Math.max(
              lastAppliedRevisionRef.current,
              revision,
            );
          }
          setError(null);
        } else if (silent) {
          if (revision !== undefined) {
            pendingRevisionRef.current = Math.max(
              pendingRevisionRef.current ?? 0,
              revision,
            );
          }
          pendingResyncRef.current ||= resync;
        }
      } catch (cause) {
        if (request === requestSequenceRef.current) {
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      } finally {
        if (request === requestSequenceRef.current) {
          inFlightRef.current = false;
          if (!silent) setLoading(false);
          if (silent && activeRevisionRef.current === revision) {
            activeRevisionRef.current = null;
          }
          drainRef.current();
        }
      }
    },
    [applySnapshot, currentBinding, worktreeId],
  );

  const drain = useCallback(() => {
    if (inFlightRef.current || busyRef.current) return;
    const revision = pendingRevisionRef.current;
    const resync = pendingResyncRef.current;
    if (
      (revision === null || revision <= lastAppliedRevisionRef.current) &&
      !resync
    ) {
      pendingRevisionRef.current = null;
      pendingResyncRef.current = false;
      return;
    }
    pendingRevisionRef.current = null;
    pendingResyncRef.current = false;
    void load(true, revision ?? undefined, resync);
  }, [load]);
  drainRef.current = drain;

  useEffect(() => {
    snapshotRef.current = null;
    signatureRef.current = "";
    inFlightRef.current = false;
    requestSequenceRef.current += 1;
    lastAppliedRevisionRef.current = 0;
    pendingRevisionRef.current = null;
    pendingResyncRef.current = false;
    setSnapshot(null);
    setError(null);
    setFeedback(null);
    if (!worktreeId) {
      setLoading(false);
      return;
    }

    let disposed = false;
    let unlisteners: UnlistenFn[] = [];
    const onChanged = (event: { payload: ChangedPayload }) => {
      if (disposed) return;
      if (event.payload.resync) pendingResyncRef.current = true;
      const revision = event.payload.revision;
      if (typeof revision === "number") {
        const known = Math.max(
          lastAppliedRevisionRef.current,
          pendingRevisionRef.current ?? 0,
          activeRevisionRef.current ?? 0,
        );
        if (revision > known) pendingRevisionRef.current = revision;
      }
      drainRef.current();
    };
    void Promise.all([
      listen<ChangedPayload>("workflow:changed", onChanged),
      listen<ChangedPayload>("board:changed", onChanged),
    ])
      .then((stops) => {
        if (disposed) {
          for (const stop of stops) stop();
          return;
        }
        unlisteners = stops;
        void load();
      })
      .catch((cause: unknown) => {
        if (!disposed) {
          setLoading(false);
          setError(cause instanceof Error ? cause.message : String(cause));
        }
      });
    return () => {
      disposed = true;
      requestSequenceRef.current += 1;
      for (const stop of unlisteners) stop();
    };
  }, [load, worktreeId]);

  async function mutate(
    command: "workflow_upsert" | "workflow_advance",
    args: Record<string, unknown>,
    success: string,
  ): Promise<boolean> {
    if (busyRef.current) return false;
    busyRef.current = true;
    requestSequenceRef.current += 1;
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const next = await invoke<WorkflowSnapshot>(command, args);
      applySnapshot(next);
      setFeedback(success);
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      return false;
    } finally {
      busyRef.current = false;
      setBusy(false);
      drainRef.current();
    }
  }

  const graphState = snapshot?.graphs[0];
  const graph = graphState?.graph;
  const orderedNodes = useMemo(
    () =>
      graph
        ? [...graph.nodes].sort(
            (left, right) => ROLE_ORDER[left.role] - ROLE_ORDER[right.role],
          )
        : [],
    [graph],
  );
  const currentRole = orderedNodes.find(
    (node) => node.id === graph?.currentNodeId,
  )?.role;

  async function initializeGraph() {
    if (!worktree || !snapshot) return;
    const reviewWorktree =
      activeWorktrees.find((candidate) => candidate.id !== worktree.id) ??
      worktree;
    const binding: WorkflowBinding = {
      projectId: task.projectId,
      taskId: task.id,
      worktreeId: worktree.id,
      sessionId: ownerSessionId,
      expectedRevision: snapshot.revision,
    };
    await mutate(
      "workflow_upsert",
      {
        binding,
        graph: standardGraph(task, worktree, reviewWorktree, ownerSessionId),
      },
      "标准 Planner → Coder → Reviewer 工作流已初始化。",
    );
  }

  async function advance(edge: WorkflowEdge) {
    const binding = currentBinding();
    if (!snapshot || !graph || !binding) return;
    binding.expectedRevision = snapshot.revision;
    await mutate(
      "workflow_advance",
      { binding, graphId: graph.id, edgeId: edge.id },
      `已沿 ${edge.edgeType} 推进到下一节点。`,
    );
  }

  const columns = Math.min(3, Math.max(1, orderedNodes.length));
  const rows = Math.max(1, Math.ceil(orderedNodes.length / columns));
  const stageHeight = rows * 104 - 28;
  const nodePosition = (nodeId: string) => {
    const index = orderedNodes.findIndex((node) => node.id === nodeId);
    if (index < 0) return null;
    return {
      x: ((index % columns) + 0.5) * (280 / columns),
      y: Math.floor(index / columns) * 104 + 35,
    };
  };

  return (
    <section className="board-detail-section workflow-graph-view">
      <div className="board-section-heading">
        <h4>工作流图</h4>
        <span>{graph ? graph.nodes.length + " 节点" : "未初始化"}</span>
      </div>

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

      {!worktree ? (
        <p className="board-empty-line is-unavailable">
          <span>无可用 Worktree</span>
          <strong>请先挂载 Worktree</strong>
        </p>
      ) : loading && !snapshot ? (
        <p className="workflow-empty-line">读取工作流图…</p>
      ) : !graph ? (
        <button
          type="button"
          className="board-empty-line workflow-empty-line"
          disabled={busy || !snapshot}
          onClick={() => void initializeGraph()}
        >
          <span>暂无工作流图</span>
          <strong>＋ 初始化 Planner → Coder → Reviewer</strong>
        </button>
      ) : (
        <>
          <div
            className="workflow-graph-stage"
            style={{ height: stageHeight }}
            aria-label="Planner、Coder、Reviewer 工作流图"
          >
            <svg
              className="workflow-graph-lines"
              viewBox={`0 0 280 ${stageHeight}`}
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              <defs>
                <marker
                  id="workflow-arrow"
                  viewBox="0 0 8 8"
                  refX="7"
                  refY="4"
                  markerWidth="6"
                  markerHeight="6"
                  orient="auto-start-reverse"
                >
                  <path d="M 0 0 L 8 4 L 0 8 z" />
                </marker>
              </defs>
              {graph.edges.map((edge) => {
                const from = nodePosition(edge.fromNodeId);
                const to = nodePosition(edge.toNodeId);
                if (!from || !to) return null;
                return (
                  <path
                    key={edge.id}
                    className={`workflow-edge-path is-${edge.edgeType}${
                      edge.authorized ? "" : " is-unauthorized"
                    }`}
                    d={`M ${from.x} ${from.y} C ${from.x} ${
                      (from.y + to.y) / 2 + 18
                    }, ${to.x} ${(from.y + to.y) / 2 - 18}, ${to.x} ${to.y}`}
                    markerEnd="url(#workflow-arrow)"
                  />
                );
              })}
            </svg>
            <div
              className="workflow-node-grid"
              style={
                {
                  "--workflow-columns": columns,
                } as CSSProperties
              }
            >
              {orderedNodes.map((node) => {
                const bound = worktrees.find(
                  (candidate) => candidate.id === node.worktreeId,
                );
                const active = node.id === graph.currentNodeId;
                const available = Boolean(bound && !bound.archived);
                return (
                  <button
                    type="button"
                    key={node.id}
                    className={`workflow-node is-${node.role.toLowerCase()}${
                      active ? " is-active" : ""
                    }`}
                    disabled={!available}
                    aria-pressed={active}
                    title={
                      available
                        ? `打开 ${bound?.branch ?? node.worktreeId} 的 Diff / 交付`
                        : bound?.archived
                          ? "Worktree 已归档"
                          : "Worktree 不存在"
                    }
                    onClick={() => {
                      if (bound && !bound.archived) onOpenWorktree(bound);
                    }}
                  >
                    <strong>{node.role}</strong>
                    <span>
                      {node.kind} · {active ? "活跃" : "待命"}
                    </span>
                    <small title={bound?.branch ?? node.worktreeId}>
                      {bound?.archived
                        ? "已归档"
                        : (bound?.branch ?? node.worktreeId)}
                    </small>
                    <small title={node.sessionId}>{node.sessionId}</small>
                  </button>
                );
              })}
            </div>
          </div>

          <ol className="workflow-edge-list" aria-label="受控工作流边">
            {graph.edges.map((edge) => {
              const from = graph.nodes.find(
                (node) => node.id === edge.fromNodeId,
              );
              const to = graph.nodes.find((node) => node.id === edge.toNodeId);
              const current = edge.fromNodeId === graph.currentNodeId;
              const humanBlocked =
                edge.requiresHumanApproval && !task.humanApproved;
              const blockedReason = !edge.authorized
                ? "未授权"
                : humanBlocked
                  ? "需人工终审"
                  : null;
              return (
                <li
                  key={edge.id}
                  className={`workflow-edge-item is-${edge.edgeType}${
                    current ? " is-current" : ""
                  }`}
                >
                  <div className="workflow-edge-copy">
                    <strong>
                      {edge.edgeType} · {WORKFLOW_EDGE_LABELS[edge.edgeType]}
                    </strong>
                    <span>
                      {from?.role ?? edge.fromNodeId} →{" "}
                      {to?.role ?? edge.toNodeId}
                    </span>
                    <small>
                      {WORKFLOW_PERMISSION_LABELS[edge.directionPermission]}
                      {edge.requiresHumanApproval ? " · 需人工终审" : ""}
                    </small>
                  </div>
                  {current && edge.authorized && !humanBlocked ? (
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={busy}
                      onClick={() => void advance(edge)}
                    >
                      推进 {edge.edgeType}
                    </button>
                  ) : blockedReason ? (
                    <span className="workflow-edge-blocker">
                      {blockedReason}
                    </span>
                  ) : (
                    <span className="workflow-edge-wait">
                      当前 {currentRole ?? "节点"}
                    </span>
                  )}
                </li>
              );
            })}
          </ol>

          <ol className="workflow-event-list" aria-label="工作流图事件回放">
            {(graphState?.events ?? []).map((event) => (
              <li key={event.id ?? `${event.kind}-${event.createdAt}`}>
                <span className="workflow-event-marker" />
                <div>
                  <strong>{event.kind}</strong>
                  <span>
                    {event.kind === "edge_advanced"
                      ? `${event.edgeId ?? "edge"} · ${
                          event.fromNodeId ?? "?"
                        } → ${event.toNodeId ?? "?"}`
                      : event.kind === "graph_upserted"
                        ? `当前 ${event.toNodeId ?? "?"}`
                        : event.sessionId}
                  </span>
                </div>
                <time>{eventTime(event.createdAt)}</time>
              </li>
            ))}
          </ol>
        </>
      )}
    </section>
  );
}

export default memo(WorkflowGraphView);
