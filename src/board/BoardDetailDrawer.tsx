import {
  memo,
  useCallback,
  useMemo,
  useState,
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import BoardTimeline from "./BoardTimeline";
import WorkflowGraphView from "./WorkflowGraphView";
import type {
  AttemptRecord,
  BoardTask,
  ReviewComment,
  TaskPriority,
  TaskEvent,
  WorktreeRecord,
} from "./types";
import {
  TASK_ASSIGNEE_LABELS,
  TASK_PRIORITIES,
  TASK_PRIORITY_LABELS,
} from "./types";
import type { WorktreeReviewLocation } from "../worktree/types";
import { isReactImeComposing } from "../keyboard";
import {
  parseTeambitionSourceId,
  workflowAdmissionBlocker,
  type WorkflowAdmission,
} from "../workbenchState";
import {
  deliveryEvidence,
  deriveBoardDetailView,
  pickCommentWorktree,
} from "./boardDetailModel";

type FormKind =
  "worktree" | "comment" | "event" | "steer" | "assignment" | null;

function BoardDetailDrawer({
  task,
  revision,
  tasks,
  taskDependencies,
  worktrees,
  attempts,
  comments,
  events,
  parallelActive = false,
  busy,
  mutate,
  onStartTeambitionPlan,
  boundTeambitionTaskId,
  workflowAdmission,
  onOpenWorktree,
  onClose,
}: {
  task: BoardTask;
  revision: number;
  tasks: BoardTask[];
  taskDependencies: Record<string, string[]>;
  worktrees: WorktreeRecord[];
  attempts: AttemptRecord[];
  comments: ReviewComment[];
  events: TaskEvent[];
  parallelActive?: boolean;
  busy: boolean;
  mutate: (
    command: string,
    args: Record<string, unknown>,
    success?: string,
  ) => Promise<boolean>;
  onStartTeambitionPlan?: (task: BoardTask, revision: number) => void;
  boundTeambitionTaskId?: string | null;
  workflowAdmission?: WorkflowAdmission | null;
  onOpenWorktree: (
    worktree: WorktreeRecord,
    location?: WorktreeReviewLocation,
  ) => void;
  onClose: () => void;
}) {
  const [linkError, setLinkError] = useState<string | null>(null);
  const [form, setForm] = useState<FormKind>(null);
  const [assignmentRevision, setAssignmentRevision] = useState(revision);
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [assigneeKind, setAssigneeKind] = useState<"" | "person" | "agent">("");
  const [assigneeName, setAssigneeName] = useState("");
  const [prerequisiteIds, setPrerequisiteIds] = useState<string[]>([]);
  const assignmentStale = assignmentRevision !== revision;
  const prerequisites = tasks.filter((item) =>
    taskDependencies[task.id]?.includes(item.id),
  );
  const teambitionSource = parseTeambitionSourceId(task.sourceTaskId);
  const prerequisitesReady = (taskDependencies[task.id] ?? []).every((id) => {
    const prerequisite = tasks.find((item) => item.id === id);
    return prerequisite
      ? prerequisite.status === "Done" && prerequisite.humanApproved
      : false;
  });
  const worktreeWriterLease = worktrees.some(
    (worktree) => worktree.taskId === task.id && worktree.writerLeaseId,
  );
  const workflowBlocker = workflowAdmissionBlocker(workflowAdmission);
  let teambitionPlanBlocker: string | null = null;
  if (!teambitionSource) {
    teambitionPlanBlocker = "来源身份须为 org/project/task 三段格式。";
  } else if (task.status !== "Todo") {
    teambitionPlanBlocker = "仅 Todo 来源任务可进入排障计划。";
  } else if (
    task.activeAttemptId ||
    task.writerLeaseId ||
    worktreeWriterLease
  ) {
    teambitionPlanBlocker = "来源任务已有执行占用或写者租约。";
  } else if (!prerequisitesReady) {
    teambitionPlanBlocker = "前置任务尚未完成人工终审。";
  } else if (parallelActive) {
    teambitionPlanBlocker = "已有并行工作流占用当前主任务槽。";
  } else if (workflowBlocker) {
    teambitionPlanBlocker = workflowBlocker;
  }
  const canStartTeambitionPlan = teambitionPlanBlocker === null;
  const teambitionPlanBound = boundTeambitionTaskId === task.id;
  const dependencyCandidates = tasks.filter(
    (item) => item.projectId === task.projectId && item.id !== task.id,
  );
  const canEditDependencies = task.status === "Todo" && !task.activeAttemptId;
  const [attachPath, setAttachPath] = useState("");
  const [attachBranch, setAttachBranch] = useState("");
  const [commentWorktree, setCommentWorktree] = useState("");
  const [commentFile, setCommentFile] = useState("");
  const [commentLine, setCommentLine] = useState("1");
  const [commentText, setCommentText] = useState("");
  const [steerText, setSteerText] = useState("");
  const [eventKind, setEventKind] = useState("Note");
  const [eventPayload, setEventPayload] = useState("");
  const {
    activeAttempt,
    coderAttempt,
    coderWorktree,
    needsHumanAction,
    showReviewerActions,
    activeWorktreeIds,
  } = useMemo(
    () => deriveBoardDetailView(task, worktrees, attempts),
    [task, worktrees, attempts],
  );

  const managedApproval = [...events]
    .reverse()
    .find((event) => event.kind === "ManagedReviewerApproved");
  const delivery = managedApproval
    ? deliveryEvidence(managedApproval, events)
    : null;
  const reviewedTree = worktrees.find(
    (tree) => tree.id === managedApproval?.worktreeId && !tree.archived,
  );
  const blockedDelivery =
    !!managedApproval &&
    (!delivery ||
      !reviewedTree ||
      (delivery.check !== 0 &&
        !(delivery.check === null && delivery.scriptRequired === false)));

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLElement>) => {
      if (
        isReactImeComposing(event) &&
        (event.key === "Enter" || event.key === "Escape")
      ) {
        event.stopPropagation();
        if (event.key === "Enter") event.preventDefault();
        return;
      }
      if (event.key === "Escape") onClose();
    },
    [onClose],
  );

  async function submitWorktree(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!attachPath.trim() || !attachBranch.trim()) return;
    const saved = await mutate(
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
    if (saved) {
      setForm(null);
      setAttachPath("");
      setAttachBranch("");
    }
  }

  async function submitComment(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const line = Number.parseInt(commentLine, 10);
    if (
      !commentWorktree ||
      !commentFile.trim() ||
      !Number.isInteger(line) ||
      line < 1 ||
      !commentText.trim()
    ) {
      return;
    }
    const saved = await mutate(
      "board_add_review_comment",
      {
        comment: {
          id: null,
          taskId: task.id,
          worktreeId: commentWorktree,
          attemptId:
            activeAttempt?.role === "Reviewer" ? activeAttempt.id : null,
          filePath: commentFile.trim(),
          line,
          side: "new",
          body: commentText.trim(),
          authorRole: "Reviewer",
          createdAt: Date.now(),
        },
      },
      "结构化评审批注已保存。",
    );
    if (saved) {
      setForm(null);
      setCommentFile("");
      setCommentLine("1");
      setCommentText("");
    }
  }

  async function submitEvent(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!eventKind.trim() || !eventPayload.trim()) return;
    const saved = await mutate(
      "board_append_event",
      {
        event: {
          id: null,
          taskId: task.id,
          worktreeId:
            activeAttempt?.worktreeId ??
            worktrees.find((worktree) => !worktree.archived)?.id ??
            null,
          attemptId: activeAttempt?.id ?? null,
          kind: eventKind.trim(),
          payload: eventPayload.trim(),
          createdAt: Date.now(),
        },
      },
      "轨迹事件已追加。",
    );
    if (saved) {
      setForm(null);
      setEventKind("Note");
      setEventPayload("");
    }
  }

  async function submitSteer(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!coderAttempt || !coderWorktree?.writerLeaseId || !steerText.trim()) {
      return;
    }
    const saved = await mutate(
      "board_steer",
      {
        input: {
          taskId: task.id,
          worktreeId: coderAttempt.worktreeId,
          attemptId: coderAttempt.id,
          leaseId: coderWorktree.writerLeaseId,
          instruction: steerText.trim(),
        },
      },
      "纠偏指令已写入 task_events。",
    );
    if (saved) {
      setForm(null);
      setSteerText("");
    }
  }

  const openCommentForm = useCallback(
    (worktreeId?: string) => {
      const selectedWorktree = pickCommentWorktree(
        worktrees,
        worktreeId,
        activeAttempt,
      );
      if (!selectedWorktree) return;
      setCommentWorktree(selectedWorktree.id);
      setCommentFile("");
      setCommentLine("1");
      setCommentText("");
      setForm("comment");
    },
    [worktrees, activeAttempt],
  );

  const openComment = useCallback(
    (comment: ReviewComment) => {
      const worktree = worktrees.find(
        (candidate) =>
          candidate.id === comment.worktreeId && !candidate.archived,
      );
      if (!worktree) return;
      onOpenWorktree(worktree, {
        filePath: comment.filePath,
        line: comment.line,
        side: comment.side === "old" ? "old" : "new",
      });
    },
    [worktrees, onOpenWorktree],
  );

  return (
    <aside
      className="board-detail-drawer"
      role="dialog"
      aria-modal="false"
      aria-label={`${task.title} 任务详情`}
      onKeyDown={handleKeyDown}
    >
      <header className="board-detail-header">
        <div>
          <span className="board-drawer-kicker">TASK DETAIL</span>
          <h3>{task.title}</h3>
        </div>
        <button
          type="button"
          className="board-drawer-close"
          aria-label="关闭任务详情"
          onClick={onClose}
        >
          ×
        </button>
      </header>

      <div className="board-detail-scroll">
        <section className="board-detail-section" aria-label="优先级与负责人">
          <div className="board-section-heading">
            <h4>优先级与负责人</h4>
            <button
              type="button"
              className="ghost-button"
              disabled={busy}
              onClick={() => {
                setPriority(task.priority ?? "normal");
                setAssigneeKind(task.assignee?.kind ?? "");
                setAssigneeName(task.assignee?.name ?? "");
                setPrerequisiteIds(taskDependencies[task.id] ?? []);
                setAssignmentRevision(revision);
                setForm("assignment");
              }}
            >
              编辑分配
            </button>
          </div>
          <p>
            {TASK_PRIORITY_LABELS[task.priority ?? "normal"]} ·{" "}
            {task.assignee
              ? TASK_ASSIGNEE_LABELS[task.assignee.kind] +
                " " +
                task.assignee.name
              : "未分配"}
          </p>
          {prerequisites.length ? (
            <ul aria-label="前置任务">
              {prerequisites.map((item) => (
                <li key={item.id}>
                  {item.title} ·{" "}
                  {item.status === "Done" && item.humanApproved
                    ? "已验收"
                    : "待验收"}
                </li>
              ))}
            </ul>
          ) : null}
          {form === "assignment" ? (
            <form
              className="board-detail-form"
              onSubmit={async (event) => {
                event.preventDefault();
                if (assignmentStale || (assigneeKind && !assigneeName.trim()))
                  return;
                const saved = await mutate(
                  "board_update_task_assignment",
                  {
                    taskId: task.id,
                    projectId: task.projectId,
                    priority,
                    assignee: assigneeKind
                      ? { kind: assigneeKind, name: assigneeName.trim() }
                      : null,
                    expectedRevision: assignmentRevision,
                    ...(canEditDependencies ? { prerequisiteIds } : {}),
                  },
                  "已保存任务分配。",
                );
                if (saved) setForm(null);
              }}
            >
              <label>
                优先级
                <select
                  value={priority}
                  onChange={(event) =>
                    setPriority(event.target.value as TaskPriority)
                  }
                >
                  {TASK_PRIORITIES.map((option) => (
                    <option key={option} value={option}>
                      {TASK_PRIORITY_LABELS[option]}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                负责人类型
                <select
                  value={assigneeKind}
                  onChange={(event) =>
                    setAssigneeKind(
                      event.target.value as "" | "person" | "agent",
                    )
                  }
                >
                  <option value="">未分配</option>
                  <option value="person">人员</option>
                  <option value="agent">Agent</option>
                </select>
              </label>
              {assigneeKind ? (
                <label>
                  负责人名称
                  <input
                    value={assigneeName}
                    onChange={(event) => setAssigneeName(event.target.value)}
                    maxLength={120}
                    required
                  />
                </label>
              ) : null}
              {canEditDependencies && dependencyCandidates.length ? (
                <fieldset>
                  <legend>前置任务</legend>
                  {dependencyCandidates.map((item) => (
                    <label key={item.id}>
                      <input
                        type="checkbox"
                        checked={prerequisiteIds.includes(item.id)}
                        disabled={
                          busy ||
                          (!prerequisiteIds.includes(item.id) &&
                            prerequisiteIds.length >= 16)
                        }
                        onChange={(event) => {
                          const checked = event.target.checked;
                          setPrerequisiteIds((ids) =>
                            checked
                              ? [...ids, item.id]
                              : ids.filter((id) => id !== item.id),
                          );
                        }}
                      />
                      {item.title}
                    </label>
                  ))}
                </fieldset>
              ) : null}
              <div className="board-form-actions">
                {assignmentStale ? (
                  <p role="status">看板记录已更新，请重新打开分配编辑。</p>
                ) : null}
                <button
                  type="submit"
                  className="primary-button"
                  disabled={busy || assignmentStale}
                >
                  保存分配
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  onClick={() => setForm(null)}
                >
                  取消分配编辑
                </button>
              </div>
            </form>
          ) : null}
        </section>
        {task.sourceSystem && task.sourceTaskId ? (
          <section className="board-detail-section">
            <div className="board-section-heading">
              <h4>来源任务</h4>
              <span>{task.sourceSystem}</span>
            </div>
            <p className="board-detail-source">{task.sourceTaskId}</p>
            {task.sourceDescription ? (
              <pre className="board-detail-source">
                {task.sourceDescription}
              </pre>
            ) : null}
            {task.sourceSystem === "teambition" && onStartTeambitionPlan ? (
              <div className="board-form-actions">
                <button
                  type="button"
                  className="primary-button"
                  disabled={
                    busy || !canStartTeambitionPlan || teambitionPlanBound
                  }
                  onClick={() => onStartTeambitionPlan(task, revision)}
                >
                  {teambitionPlanBound
                    ? "已在工作台排障计划中"
                    : "进入工作台排障计划"}
                </button>
                {teambitionPlanBound ? (
                  <p role="status">当前来源任务已绑定工作台计划。</p>
                ) : teambitionPlanBlocker ? (
                  <p role="status">{teambitionPlanBlocker}</p>
                ) : null}
              </div>
            ) : null}
            {task.sourceUrl ? (
              <button
                type="button"
                className="ghost-button"
                onClick={() => {
                  const url = task.sourceUrl;
                  if (!url) return;
                  setLinkError(null);
                  void import("@tauri-apps/api/core")
                    .then(({ invoke }) => invoke("open_external_link", { url }))
                    .catch((error: unknown) => setLinkError(String(error)));
                }}
              >
                打开来源任务
              </button>
            ) : null}
            {linkError ? <p role="alert">{linkError}</p> : null}
          </section>
        ) : null}
        <section className="board-detail-section">
          <div className="board-section-heading">
            <h4>Worktree</h4>
            <span>{worktrees.length}</span>
          </div>
          {worktrees.length === 0 ? (
            <button
              type="button"
              className="board-empty-line"
              onClick={() => setForm("worktree")}
            >
              <span>无 Worktree</span>
              <strong>＋ 挂载 Worktree</strong>
            </button>
          ) : (
            <div className="board-drawer-worktrees">
              {worktrees.map((worktree) => (
                <article key={worktree.id} className="board-drawer-worktree">
                  <div className="board-worktree-copy">
                    <strong title={worktree.branch}>{worktree.branch}</strong>
                    <small title={worktree.path}>{worktree.path}</small>
                    <span>
                      {worktree.archived
                        ? "已归档 · 只读"
                        : worktree.writerLeaseId
                          ? `写者 ${worktree.writerLeaseId}`
                          : "写者空闲"}
                    </span>
                  </div>
                  <div className="board-inline-actions">
                    {worktree.archived ? null : (
                      <button
                        type="button"
                        className="ghost-button"
                        onClick={() => onOpenWorktree(worktree)}
                      >
                        打开 Diff / 交付
                      </button>
                    )}
                    {worktree.writerLeaseId ? (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy}
                        onClick={() =>
                          void mutate(
                            "board_release_writer_lease",
                            {
                              worktreeId: worktree.id,
                              leaseId: worktree.writerLeaseId,
                            },
                            "写者租约已释放。",
                          )
                        }
                      >
                        释放写者租约
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy || worktree.archived}
                        onClick={() =>
                          void mutate(
                            "board_acquire_writer_lease",
                            {
                              worktreeId: worktree.id,
                              leaseId: `writer-${crypto.randomUUID()}`,
                            },
                            "写者租约已获取。",
                          )
                        }
                      >
                        获取写者租约
                      </button>
                    )}
                    {(task.status === "Todo" ||
                      task.status === "InProgress") && (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy || !worktree.writerLeaseId}
                        onClick={() =>
                          void mutate(
                            "board_start_attempt",
                            {
                              attempt: {
                                id: crypto.randomUUID(),
                                taskId: task.id,
                                worktreeId: worktree.id,
                                role: "Coder",
                                status: "Running",
                                sessionId: null,
                                summary: "Coder 开始执行",
                                startedAt: Date.now(),
                                endedAt: null,
                              },
                              leaseId: worktree.writerLeaseId,
                            },
                            "Coder Attempt 已启动，任务进入 In Progress。",
                          )
                        }
                      >
                        启动 Coder
                      </button>
                    )}
                    {task.status === "InProgress" && (
                      <button
                        type="button"
                        className="ghost-button"
                        disabled={busy || worktree.archived}
                        onClick={() =>
                          void mutate(
                            "board_start_attempt",
                            {
                              attempt: {
                                id: crypto.randomUUID(),
                                taskId: task.id,
                                worktreeId: worktree.id,
                                role: "Reviewer",
                                status: "Running",
                                sessionId: null,
                                summary: "Reviewer 开始评审",
                                startedAt: Date.now(),
                                endedAt: null,
                              },
                              leaseId: null,
                            },
                            "Reviewer Attempt 已启动，任务进入 In Review。",
                          )
                        }
                      >
                        启动 Reviewer
                      </button>
                    )}
                    <button
                      type="button"
                      className="ghost-button"
                      onClick={() => openCommentForm(worktree.id)}
                    >
                      添加批注
                    </button>
                  </div>
                </article>
              ))}
              <button
                type="button"
                className="board-inline-add"
                onClick={() => setForm("worktree")}
              >
                ＋ 挂载 Worktree
              </button>
            </div>
          )}
          {form === "worktree" ? (
            <form className="board-detail-form" onSubmit={submitWorktree}>
              <div className="board-form-grid">
                <label>
                  <span>项目内相对路径</span>
                  <input
                    value={attachPath}
                    onChange={(event) => setAttachPath(event.target.value)}
                    placeholder=".worktrees/feature"
                  />
                </label>
                <label>
                  <span>分支名</span>
                  <input
                    value={attachBranch}
                    onChange={(event) => setAttachBranch(event.target.value)}
                    placeholder="agent/feature"
                  />
                </label>
              </div>
              <div className="board-form-actions">
                <button
                  type="submit"
                  className="ghost-button"
                  disabled={busy || !attachPath.trim() || !attachBranch.trim()}
                >
                  保存挂载
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  onClick={() => setForm(null)}
                >
                  取消
                </button>
              </div>
            </form>
          ) : null}
        </section>

        <WorkflowGraphView
          task={task}
          worktrees={worktrees}
          attempts={attempts}
          onOpenWorktree={onOpenWorktree}
        />

        <section className="board-detail-section">
          <div className="board-section-heading">
            <h4>当前执行</h4>
            <span>{activeAttempt ? activeAttempt.role : "未启动"}</span>
          </div>
          {activeAttempt ? (
            <div className="board-attempt-summary">
              <strong>
                {activeAttempt.role} · {activeAttempt.status}
              </strong>
              <p>{activeAttempt.summary}</p>
              {activeAttempt.sessionId ? (
                <small>会话 {activeAttempt.sessionId}</small>
              ) : (
                <small>尚未绑定会话</small>
              )}
            </div>
          ) : (
            <p className="board-section-empty">暂无执行角色</p>
          )}
          {coderAttempt ? (
            coderWorktree?.writerLeaseId ? (
              form === "steer" ? (
                <form className="board-detail-form" onSubmit={submitSteer}>
                  <label>
                    <span>纠偏指令</span>
                    <textarea
                      value={steerText}
                      onChange={(event) => setSteerText(event.target.value)}
                      placeholder="说明当前实现需要调整的方向"
                    />
                  </label>
                  <div className="board-form-actions">
                    <button
                      type="submit"
                      className="ghost-button"
                      disabled={busy || !steerText.trim()}
                    >
                      发送 Steer
                    </button>
                    <button
                      type="button"
                      className="ghost-button"
                      onClick={() => setForm(null)}
                    >
                      取消
                    </button>
                  </div>
                </form>
              ) : (
                <button
                  type="button"
                  className="ghost-button board-drawer-wide"
                  onClick={() => setForm("steer")}
                >
                  Steer
                </button>
              )
            ) : (
              <p className="board-section-empty">
                先获取写者租约，再发送 Steer。
              </p>
            )
          ) : null}
          {showReviewerActions && !managedApproval && !parallelActive ? (
            <div className="board-review-actions">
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
                Reviewer 打回
              </button>
            </div>
          ) : null}
          {parallelActive ? (
            <p>该任务包含并行分工，请在工作流页面核对两项证据并统一终审。</p>
          ) : null}
          {managedApproval && !task.humanApproved && !parallelActive ? (
            <div className="board-detail-source">
              <strong>人工终审依据</strong>
              {delivery ? (
                <>
                  <p>运行 {delivery.runId}</p>
                  <p>
                    提交 <code>{delivery.commitSha}</code>
                  </p>
                  <p>检查点 git-checkpoint-v1</p>
                  <p>
                    {delivery.check === null
                      ? delivery.scriptRequired === false
                        ? "此任务未配置项目验收脚本"
                        : "账本中没有匹配的项目脚本记录"
                      : `项目脚本退出码 ${delivery.check}`}
                  </p>
                  {delivery.summary ? <p>{delivery.summary}</p> : null}
                  {reviewedTree ? (
                    <button
                      type="button"
                      className="subtle-button"
                      onClick={() => onOpenWorktree(reviewedTree)}
                    >
                      查看复核分支 {reviewedTree.branch}
                    </button>
                  ) : null}
                </>
              ) : null}
              {blockedDelivery ? (
                <p role="alert">交付证据不完整或不一致，请刷新后重新核对。</p>
              ) : null}
            </div>
          ) : null}
          {needsHumanAction && !parallelActive ? (
            <button
              type="button"
              className="primary-button board-drawer-wide"
              disabled={busy || blockedDelivery}
              onClick={() =>
                void mutate(
                  "board_human_finalize",
                  delivery
                    ? {
                        taskId: task.id,
                        reviewedRunId: delivery.runId,
                        reviewedCommitSha: delivery.commitSha,
                      }
                    : { taskId: task.id },
                  "人工终审已放行，任务进入 Done。",
                )
              }
            >
              人工终审放行
            </button>
          ) : null}
        </section>

        <section className="board-detail-section">
          <div className="board-section-heading">
            <h4>事件与批注</h4>
            <span>{comments.length + events.length}</span>
          </div>
          {worktrees.length === 0 ? (
            <p className="board-empty-line is-unavailable">
              <span>{comments.length === 0 ? "无批注" : "批注只读"}</span>
              <strong>请先挂载 Worktree</strong>
            </p>
          ) : comments.length === 0 ? (
            <button
              type="button"
              className="board-empty-line"
              onClick={() => openCommentForm()}
            >
              <span>无批注</span>
              <strong>＋ 添加批注</strong>
            </button>
          ) : null}
          {events.length === 0 ? (
            <button
              type="button"
              className="board-empty-line"
              onClick={() => setForm("event")}
            >
              <span>无事件</span>
              <strong>＋ 添加事件</strong>
            </button>
          ) : null}
          <BoardTimeline
            comments={comments}
            events={events}
            activeWorktreeIds={activeWorktreeIds}
            onOpenComment={openComment}
          />
          {comments.length > 0 && worktrees.length > 0 ? (
            <button
              type="button"
              className="ghost-button"
              onClick={() => openCommentForm()}
            >
              添加批注
            </button>
          ) : null}
          {events.length > 0 ? (
            <button
              type="button"
              className="ghost-button"
              onClick={() => setForm("event")}
            >
              添加事件
            </button>
          ) : null}
          {form === "comment" && worktrees.length > 0 ? (
            <form className="board-detail-form" onSubmit={submitComment}>
              <div className="board-form-grid">
                <label>
                  <span>文件路径</span>
                  <input
                    value={commentFile}
                    onChange={(event) => setCommentFile(event.target.value)}
                    placeholder="src/lib.rs"
                  />
                </label>
                <label>
                  <span>行号</span>
                  <input
                    value={commentLine}
                    onChange={(event) => setCommentLine(event.target.value)}
                    inputMode="numeric"
                  />
                </label>
                <label className="is-wide">
                  <span>批注内容</span>
                  <textarea
                    value={commentText}
                    onChange={(event) => setCommentText(event.target.value)}
                    placeholder="写清问题和期望修改"
                  />
                </label>
              </div>
              <div className="board-form-actions">
                <button
                  type="submit"
                  className="ghost-button"
                  disabled={
                    busy ||
                    !commentFile.trim() ||
                    !commentText.trim() ||
                    !commentWorktree ||
                    !Number.isInteger(Number(commentLine)) ||
                    Number(commentLine) < 1
                  }
                >
                  保存批注
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  onClick={() => setForm(null)}
                >
                  取消
                </button>
              </div>
            </form>
          ) : null}
          {form === "event" ? (
            <form className="board-detail-form" onSubmit={submitEvent}>
              <div className="board-form-grid">
                <label className="is-wide">
                  <span>事件类型</span>
                  <input
                    value={eventKind}
                    onChange={(event) => setEventKind(event.target.value)}
                    placeholder="Note"
                  />
                </label>
                <label className="is-wide">
                  <span>事件内容</span>
                  <textarea
                    value={eventPayload}
                    onChange={(event) => setEventPayload(event.target.value)}
                    placeholder="记录需要回放的决策或轨迹"
                  />
                </label>
              </div>
              <div className="board-form-actions">
                <button
                  type="submit"
                  className="ghost-button"
                  disabled={busy || !eventKind.trim() || !eventPayload.trim()}
                >
                  保存事件
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  onClick={() => setForm(null)}
                >
                  取消
                </button>
              </div>
            </form>
          ) : null}
        </section>
      </div>
    </aside>
  );
}

export default memo(BoardDetailDrawer);
