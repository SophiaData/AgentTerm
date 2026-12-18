import type { AttemptRecord, BoardTask, WorktreeRecord } from "./types";
import { activeAttemptFor, isAwaitingHumanReview } from "./types";

export default function WorktreeOverview({
  worktrees,
  tasks,
  attemptsByTask,
  selectedTaskId,
  onSelect,
}: {
  worktrees: WorktreeRecord[];
  tasks: BoardTask[];
  attemptsByTask: Map<string, AttemptRecord[]>;
  selectedTaskId: string | null;
  onSelect: (taskId: string) => void;
}) {
  const active = worktrees.filter((worktree) => !worktree.archived);
  return (
    <aside className="board-worktree-overview" aria-label="Worktree 并行总览">
      <div className="board-worktree-overview-head">
        <span>WORKTREES</span>
        <strong>{active.length}</strong>
      </div>
      {active.length === 0 ? (
        <p className="board-worktree-overview-empty">暂无活跃 Worktree</p>
      ) : (
        <div className="board-worktree-overview-list">
          {active.map((worktree) => {
            const task = tasks.find(
              (candidate) => candidate.id === worktree.taskId,
            );
            if (!task) return null;
            const attempt = activeAttemptFor(
              task,
              attemptsByTask.get(task.id) ?? [],
            );
            const pending = isAwaitingHumanReview(task) ? 1 : 0;
            return (
              <button
                type="button"
                key={worktree.id}
                className="board-worktree-summary"
                aria-pressed={selectedTaskId === task.id}
                onClick={() => onSelect(task.id)}
              >
                <strong title={worktree.branch}>{worktree.branch}</strong>
                <span title={worktree.writerLeaseId ?? undefined}>
                  {worktree.writerLeaseId
                    ? `写者 ${worktree.writerLeaseId}`
                    : "写者空闲"}
                </span>
                <span>{attempt?.role ?? "未启动"}</span>
                <span className={pending ? "is-pending" : ""}>
                  待人工 {pending}
                </span>
              </button>
            );
          })}
        </div>
      )}
    </aside>
  );
}
