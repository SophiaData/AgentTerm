import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import WorkflowGraphView from "./WorkflowGraphView";
import type { BoardSnapshot, WorktreeRecord } from "./types";
import type { WorktreeReviewRequest } from "../worktree/types";

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export default function WorkflowWorkspace({
  onOpenWorktreeReview,
}: {
  onOpenWorktreeReview: (request: WorktreeReviewRequest) => void;
}) {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = await invoke<BoardSnapshot>("board_snapshot");
      setSnapshot(next);
      setError(null);
      setSelectedTaskId((current) => {
        if (current && next.tasks.some((task) => task.id === current)) {
          return current;
        }
        return (
          next.tasks.find((task) => task.status === "InProgress")?.id ??
          next.tasks.find((task) => task.status !== "Done")?.id ??
          next.tasks[0]?.id ??
          null
        );
      });
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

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

  function openWorktree(worktree: WorktreeRecord) {
    if (!selectedTask) return;
    onOpenWorktreeReview({
      projectId: selectedTask.projectId,
      worktreeId: worktree.id,
      path: worktree.path,
      branch: worktree.branch,
    });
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
