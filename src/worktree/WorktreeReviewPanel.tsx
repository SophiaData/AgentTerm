import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Project } from "../projects/types";
import type { ActiveSession } from "../terminal/useLauncher";
import type { ToolStatus } from "../tools/types";
import type {
  DiffLine,
  WorktreeReview,
  WorktreeReviewLocation,
  WorktreeReviewTarget,
} from "./types";
import type { BotCommsSnapshot } from "../board/botCommsTypes";
import { isReactImeComposing } from "../keyboard";

type ReviewScope = "unstaged" | "loopCheckpoint" | "branchBase";

const REVIEW_SCOPES: ReadonlyArray<readonly [ReviewScope, string]> = [
  ["unstaged", "Uncommitted"],
  ["loopCheckpoint", "Loop Checkpoint"],
  ["branchBase", "Branch vs Base"],
];

// Matches the daemon's `limit` clamp; `bot_comms_list` also caps workflow_runs.
const WORKTREE_RUN_LOOKUP_LIMIT = 200;

function emptyDiffText(scope: ReviewScope): string {
  switch (scope) {
    case "loopCheckpoint":
      return "当前 Worktree 还没有 AgentTerm Loop Checkpoint。";
    case "branchBase":
      return "当前分支相对 Base 没有 Diff，或尚未记录可验证的 Base SHA。";
    default:
      return "当前没有未提交 Diff。";
  }
}

type Props = {
  project: Project;
  currentSession: ActiveSession | null;
  target?: WorktreeReviewTarget | null;
  onClose: () => void;
  onNotice: (message: string) => void;
  tools: ToolStatus[];
  onStartHandoff: (
    tool: ToolStatus,
    mode: "chat" | "terminal",
    worktreeId: string,
    sourceSessionId: string,
  ) => Promise<boolean>;
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function lineSide(line: DiffLine): "old" | "new" {
  return line.newLine ? "new" : "old";
}

function lineHasSide(line: DiffLine, side: "old" | "new"): boolean {
  return side === "old" ? line.oldLine != null : line.newLine != null;
}

function highlightedLineNumber(line: DiffLine, side?: "old" | "new") {
  return side === "old"
    ? line.oldLine
    : side === "new"
      ? line.newLine
      : (line.newLine ?? line.oldLine);
}

export default function WorktreeReviewPanel({
  project,
  currentSession,
  target = null,
  onClose,
  onNotice,
  tools,
  onStartHandoff,
}: Props) {
  const [taskId, setTaskId] = useState(target?.worktreeId ?? "review");
  const [scope, setScope] = useState<ReviewScope>("unstaged");
  const [review, setReview] = useState<WorktreeReview | null>(null);
  const [loading, setLoading] = useState(false);
  const [annotation, setAnnotation] = useState<{
    path: string;
    line: number;
    side: "old" | "new";
  } | null>(null);
  const [annotationText, setAnnotationText] = useState("");
  const [interjectMode, setInterjectMode] = useState<
    "QUEUE_NEXT_TURN" | "INTERRUPT_AND_STEER"
  >("QUEUE_NEXT_TURN");
  const [sendingInterjection, setSendingInterjection] = useState(false);
  const [workflowRunId, setWorkflowRunId] = useState<string | null>(
    target?.runId ?? null,
  );
  const [workflowRunsTruncated, setWorkflowRunsTruncated] = useState(false);
  const interjectionSequence = useRef(0);
  const [commitMessage, setCommitMessage] = useState("完成审阅后的修改");
  const [prTitle, setPrTitle] = useState("AgentTerm 工作项");
  const [prBody, setPrBody] = useState("## 变更\n\n请补充测试和验收结果。 ");
  const [removeArmed, setRemoveArmed] = useState(false);
  const [highlight, setHighlight] = useState<WorktreeReviewLocation | null>(
    target?.location ?? null,
  );
  const panelRef = useRef<HTMLElement | null>(null);
  const highlightedLineRef = useRef<HTMLButtonElement | null>(null);
  const openedRequest = useRef<number | null>(null);

  const openReview = useCallback(
    async (
      taskKey: string,
      attachedTarget?: WorktreeReviewTarget,
      selectedScope: ReviewScope = scope,
    ) => {
      if (!currentSession) {
        onNotice("请先打开一个会话，Worktree 写者租约需要绑定到当前会话");
        return;
      }
      setLoading(true);
      try {
        const args: Record<string, unknown> = {
          projectId: project.id,
          taskId: taskKey,
          sessionId: currentSession.info.id,
          attachedWorktree: attachedTarget
            ? {
                id: attachedTarget.worktreeId,
                path: attachedTarget.path,
                branch: attachedTarget.branch,
              }
            : null,
          scope: selectedScope,
        };
        const existing = await invoke<WorktreeReview | null>(
          "worktree_open_or_create",
          args,
        );
        setReview(existing);
      } catch (error) {
        onNotice(`读取 Worktree 失败：${errorText(error)}`);
      } finally {
        setLoading(false);
      }
    },
    [currentSession, onNotice, project.id, scope],
  );

  const refresh = useCallback(
    () =>
      openReview(
        taskId,
        target?.worktreeId === taskId ? target : undefined,
        scope,
      ),
    [openReview, scope, target, taskId],
  );

  const selectScope = async (nextScope: ReviewScope) => {
    setScope(nextScope);
    if (!review) return;
    setLoading(true);
    try {
      const updated = await invoke<WorktreeReview>("worktree_snapshot", {
        worktreeId: review.worktree.id,
        scope: nextScope,
      });
      setReview(updated);
    } catch (error) {
      onNotice(`切换 Diff Scope 失败：${errorText(error)}`);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    // External targets come only from an explicit Board action; editing taskId
    // remains inert until the user clicks the open or refresh button.
    if (!target) return;
    panelRef.current?.focus();
    if (openedRequest.current === target.requestId) return;
    setTaskId(target.worktreeId);
    setScope("unstaged");
    setAnnotation(null);
    setHighlight(target.location ?? null);
    if (!currentSession) return;
    openedRequest.current = target.requestId;
    void openReview(target.worktreeId, target, "unstaged");
  }, [currentSession, openReview, target]);

  useEffect(() => {
    if (target?.runId) {
      setWorkflowRunId(target.runId);
      setWorkflowRunsTruncated(false);
      return;
    }
    // Never leave the previous worktree's run eligible for interjection while
    // the next worktree's lookup is in flight, or when the target is cleared.
    setWorkflowRunId(null);
    setWorkflowRunsTruncated(false);
    if (!target?.worktreeId) return;
    let disposed = false;
    void invoke<BotCommsSnapshot>("bot_comms_list", {
      // `limit` caps workflow_runs too; scope the window to this worktree so
      // runs of other worktrees cannot push its run out of the newest 200.
      query: {
        limit: WORKTREE_RUN_LOOKUP_LIMIT,
        worktreeId: target.worktreeId,
      },
    })
      .then((snapshot) => {
        if (disposed) return;
        const runs = snapshot.runs.filter(
          (run) => run.worktreeId === target.worktreeId,
        );
        const run =
          runs.find((candidate) => candidate.status === "RUNNING") ??
          runs.find((candidate) => candidate.status === "WAITING_APPROVAL") ??
          runs.find((candidate) => candidate.status === "PAUSED") ??
          runs[0];
        setWorkflowRunId(run?.id ?? null);
        setWorkflowRunsTruncated(snapshot.runsTruncated === true);
      })
      .catch(() => {
        if (!disposed) {
          setWorkflowRunId(null);
          setWorkflowRunsTruncated(false);
        }
      });
    return () => {
      disposed = true;
    };
  }, [target?.runId, target?.worktreeId]);

  useEffect(() => {
    const line = highlightedLineRef.current;
    if (!highlight || !line) return;
    line.scrollIntoView?.({ block: "center" });
    line.focus({ preventScroll: true });
  }, [highlight, review]);

  const files = review?.files ?? [];
  const untrackedFiles = review?.untrackedFiles ?? [];
  const annotationCount = review?.annotations.length ?? 0;
  const archived = review?.worktree.status === "archived";
  const highlightedFile = highlight
    ? files.find((file) => file.path === highlight.filePath)
    : undefined;
  const highlightedLine = highlight
    ? highlightedFile?.hunks
        .flatMap((hunk) => hunk.lines)
        .find(
          (line) =>
            highlightedLineNumber(line, highlight.side) === highlight.line &&
            (!highlight.side || lineHasSide(line, highlight.side)),
        )
    : undefined;
  const highlightedUntracked =
    highlight?.filePath && untrackedFiles.includes(highlight.filePath);
  const currentAnnotation = useMemo(
    () =>
      annotation
        ? `${annotation.path}:${annotation.line} (${annotation.side})`
        : null,
    [annotation],
  );

  const addAnnotation = async () => {
    if (!review || !currentSession || !annotation || !annotationText.trim())
      return;
    try {
      const updated = await invoke<WorktreeReview>("worktree_add_annotation", {
        worktreeId: review.worktree.id,
        sessionId: currentSession.info.id,
        filePath: annotation.path,
        line: annotation.line,
        side: annotation.side,
        text: annotationText,
      });
      setReview(updated);
      setAnnotation(null);
      setAnnotationText("");
    } catch (error) {
      onNotice(`添加批注失败：${errorText(error)}`);
    }
  };

  const sendInterjection = async () => {
    if (!review || !annotation || !annotationText.trim()) return;
    if (!workflowRunId) {
      onNotice("当前 Worktree 没有可插话的工作流 Run");
      return;
    }
    const instruction = `针对 ${annotation.path}:${annotation.line} (${annotation.side})：${annotationText.trim()}`;
    setSendingInterjection(true);
    try {
      if (currentSession) {
        const updated = await invoke<WorktreeReview>(
          "worktree_add_annotation",
          {
            worktreeId: review.worktree.id,
            sessionId: currentSession.info.id,
            filePath: annotation.path,
            line: annotation.line,
            side: annotation.side,
            text: annotationText.trim(),
          },
        );
        setReview(updated);
      }
      interjectionSequence.current += 1;
      await invoke("workflow_interject", {
        request: {
          runId: workflowRunId,
          instruction,
          mode: interjectMode,
          idempotencyKey: `worktree-diff:${review.worktree.id}:${
            interjectionSequence.current
          }:${Date.now()}`,
        },
      });
      setAnnotation(null);
      setAnnotationText("");
      onNotice(
        interjectMode === "QUEUE_NEXT_TURN"
          ? "行级意见已排队到下一轮"
          : "已中断当前 Worker 并发送定向指令",
      );
    } catch (error) {
      onNotice(`发送人工插话失败：${errorText(error)}`);
    } finally {
      setSendingInterjection(false);
    }
  };

  const removeAnnotation = async (
    saved: WorktreeReview["annotations"][number],
  ) => {
    if (!review || !currentSession) return;
    try {
      const updated = await invoke<WorktreeReview>(
        "worktree_remove_annotation",
        {
          worktreeId: review.worktree.id,
          sessionId: currentSession.info.id,
          filePath: saved.filePath,
          line: saved.line,
          side: saved.side,
          text: saved.text,
        },
      );
      setReview(updated);
      onNotice("批注已删除");
    } catch (error) {
      onNotice(`删除批注失败：${errorText(error)}`);
    }
  };

  const sendHandoff = async (mode: "chat" | "terminal") => {
    if (!review || !currentSession) return;
    try {
      const handoff = await invoke<string>("worktree_handoff", {
        worktreeId: review.worktree.id,
        sessionId: currentSession.info.id,
        mode,
      });
      onNotice(`Small Handoff 已发送（${handoff.length} 字符）`);
    } catch (error) {
      onNotice(`发送 Small Handoff 失败：${errorText(error)}`);
    }
  };

  const startNewHandoff = async (
    tool: ToolStatus,
    mode: "chat" | "terminal",
  ) => {
    if (!review || !currentSession) return;
    const ok = await onStartHandoff(
      tool,
      mode,
      review.worktree.id,
      currentSession.info.id,
    );
    if (ok) onNotice(`已用 ${tool.name} 新开会话并发送 Small Handoff`);
  };

  const removeWorktree = async () => {
    if (!review || !currentSession) return;
    try {
      const info = await invoke<WorktreeReview["worktree"]>(
        "worktree_archive",
        {
          worktreeId: review.worktree.id,
          sessionId: currentSession.info.id,
        },
      );
      setReview((current) =>
        current ? { ...current, worktree: info } : current,
      );
      setRemoveArmed(false);
      onNotice("Worktree 已归档；目录和分支已保留");
    } catch (error) {
      onNotice(`归档 Worktree 失败：${errorText(error)}`);
    }
  };

  const runAction = async (command: string, args: Record<string, unknown>) => {
    if (!review || !currentSession) return;
    try {
      const result = await invoke<
        WorktreeReview | WorktreeReview["worktree"] | string
      >(command, {
        worktreeId: review.worktree.id,
        sessionId: currentSession.info.id,
        ...args,
      });
      if (typeof result === "object" && result && "worktree" in result) {
        setReview(result as WorktreeReview);
      } else if (typeof result === "object" && result && "id" in result) {
        setReview((current) =>
          current
            ? { ...current, worktree: result as WorktreeReview["worktree"] }
            : current,
        );
      }
      onNotice(`${command} 已完成`);
    } catch (error) {
      onNotice(`${command} 失败：${errorText(error)}`);
    }
  };

  function handleKeyDown(event: ReactKeyboardEvent<HTMLElement>) {
    if (
      isReactImeComposing(event) &&
      (event.key === "Enter" || event.key === "Escape")
    ) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (event.key === "Escape") onClose();
  }

  return (
    <aside
      ref={panelRef}
      className="workspace-records worktree-review-panel"
      aria-label="Worktree 审阅"
      tabIndex={-1}
      onKeyDown={handleKeyDown}
    >
      <div className="workspace-records-heading">
        <div className="workspace-records-title">
          <span className="workspace-panel-kicker">研发闭环</span>
          <strong>Worktree 审阅</strong>
        </div>
        <button
          type="button"
          className="sidebar-icon-button"
          aria-label="关闭 Worktree 审阅"
          onClick={onClose}
        >
          ×
        </button>
      </div>
      <div
        className="worktree-scope-tabs"
        role="tablist"
        aria-label="Diff 范围"
      >
        {REVIEW_SCOPES.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={scope === id}
            disabled={loading}
            onClick={() => void selectScope(id)}
          >
            {label}
          </button>
        ))}
      </div>
      {workflowRunsTruncated ? (
        <p className="worktree-run-window-note" role="status">
          该 Worktree 的自动化运行超过 {WORKTREE_RUN_LOOKUP_LIMIT} 条，仅从最近{" "}
          {WORKTREE_RUN_LOOKUP_LIMIT} 条中匹配可插话的 Run。
        </p>
      ) : null}
      {scope === "unstaged" || review ? (
        <>
          <div className="worktree-review-controls">
            <label>
              任务标识
              <input
                value={taskId}
                maxLength={80}
                onChange={(event) => setTaskId(event.target.value)}
              />
            </label>
            <button
              type="button"
              className="primary-button"
              disabled={loading || !taskId.trim() || !currentSession}
              onClick={() => void refresh()}
            >
              {loading
                ? "准备中…"
                : review &&
                    (review.worktree.branch === `agent/${taskId}` ||
                      target?.worktreeId === taskId)
                  ? "刷新 Diff"
                  : "打开/创建 Worktree"}
            </button>
          </div>
          {review ? (
            <>
              <div className="worktree-review-meta">
                <strong>{review.worktree.branch}</strong>
                <span>
                  {review.worktree.status === "clean"
                    ? "干净"
                    : review.worktree.status === "archived"
                      ? "已归档"
                      : "有修改"}
                </span>
                <small title={review.worktree.path}>
                  {review.worktree.path}
                </small>
              </div>
              <div className="worktree-review-actions">
                <button
                  type="button"
                  className="ghost-button"
                  disabled={archived}
                  onClick={() =>
                    void runAction("worktree_commit", {
                      message: commitMessage,
                    })
                  }
                >
                  Commit
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={archived}
                  onClick={() => void runAction("worktree_push", {})}
                >
                  Push
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={archived}
                  onClick={() =>
                    void runAction("worktree_create_pr", {
                      title: prTitle,
                      body: prBody,
                    })
                  }
                >
                  Create Draft PR
                </button>
                <button
                  type="button"
                  className="danger-button"
                  disabled={review.worktree.status === "archived"}
                  onClick={() => {
                    if (!removeArmed) {
                      setRemoveArmed(true);
                      return;
                    }
                    void removeWorktree();
                  }}
                >
                  {removeArmed ? "再次点击确认归档" : "安全归档 Worktree"}
                </button>
              </div>
              <label className="worktree-review-field">
                提交说明
                <input
                  value={commitMessage}
                  onChange={(event) => setCommitMessage(event.target.value)}
                />
              </label>
              <label className="worktree-review-field">
                PR 标题
                <input
                  value={prTitle}
                  onChange={(event) => setPrTitle(event.target.value)}
                />
              </label>
              <label className="worktree-review-field">
                PR 描述
                <textarea
                  value={prBody}
                  onChange={(event) => setPrBody(event.target.value)}
                  rows={3}
                />
              </label>
              <div className="worktree-review-summary">
                {files.length} 个文件 · {untrackedFiles.length} 个未跟踪新增文件
                · {annotationCount} 条批注
              </div>
              {highlight ? (
                <p className="worktree-highlight-summary" role="status">
                  {highlightedLine
                    ? `已定位 ${highlight.filePath}:${highlight.line}`
                    : highlightedFile
                      ? `已打开 ${highlight.filePath}，当前 Diff 未包含第 ${highlight.line} 行`
                      : highlightedUntracked
                        ? `${highlight.filePath} 是未跟踪文件，当前没有行级 Diff`
                        : `当前 Diff 不包含 ${highlight.filePath}`}
                </p>
              ) : null}
              {untrackedFiles.length ? (
                <section
                  className="worktree-untracked-files"
                  aria-label="未跟踪新增文件"
                >
                  <h3>未跟踪新增文件</h3>
                  <ul>
                    {untrackedFiles.map((path) => (
                      <li
                        key={path}
                        className={
                          highlight?.filePath === path ? "is-target-file" : ""
                        }
                      >
                        <code>{path}</code>
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}
              <div className="worktree-diff-list">
                {files.length ? (
                  files.map((file) => (
                    <section
                      key={file.path}
                      className={`worktree-diff-file${
                        highlight?.filePath === file.path
                          ? " is-target-file"
                          : ""
                      }`}
                    >
                      <h3>{file.path}</h3>
                      {file.hunks.map((hunk) => (
                        <div key={hunk.header} className="worktree-diff-hunk">
                          <code>{hunk.header}</code>
                          {hunk.lines.map((line, index) => {
                            const lineNumber =
                              line.newLine ?? line.oldLine ?? 0;
                            const side = lineSide(line);
                            const isHighlighted =
                              highlight !== null &&
                              highlightedLineNumber(line, highlight.side) ===
                                highlight.line &&
                              file.path === highlight.filePath &&
                              (!highlight.side ||
                                lineHasSide(line, highlight.side));
                            return (
                              <button
                                type="button"
                                key={`${hunk.header}-${index}`}
                                ref={
                                  isHighlighted ? highlightedLineRef : undefined
                                }
                                aria-current={
                                  isHighlighted ? "location" : undefined
                                }
                                className={`worktree-diff-line is-${line.kind}${
                                  isHighlighted ? " is-target-line" : ""
                                }`}
                                onClick={() => {
                                  if (lineNumber > 0) {
                                    const selected = {
                                      path: file.path,
                                      line: lineNumber,
                                      side,
                                    };
                                    setAnnotation(selected);
                                    setHighlight({
                                      filePath: selected.path,
                                      line: selected.line,
                                      side: selected.side,
                                    });
                                  }
                                }}
                              >
                                <span>{line.oldLine ?? ""}</span>
                                <span>{line.newLine ?? ""}</span>
                                <code>
                                  {line.kind === "add"
                                    ? "+"
                                    : line.kind === "del"
                                      ? "-"
                                      : " "}
                                  {line.text}
                                </code>
                              </button>
                            );
                          })}
                        </div>
                      ))}
                    </section>
                  ))
                ) : (
                  <p className="worktree-review-empty">
                    {emptyDiffText(scope)}
                  </p>
                )}
              </div>
              {currentAnnotation ? (
                <div className="worktree-annotation-editor">
                  <strong className="worktree-anchor-chip">
                    行锚点 {currentAnnotation}
                  </strong>
                  <textarea
                    value={annotationText}
                    onChange={(event) => setAnnotationText(event.target.value)}
                    rows={3}
                    placeholder="写给当前 Agent 的定向修复意见"
                    autoFocus
                  />
                  <div
                    className="worktree-interject-mode"
                    role="group"
                    aria-label="人工插话模式"
                  >
                    <button
                      type="button"
                      className="at-subtle-button"
                      aria-pressed={interjectMode === "QUEUE_NEXT_TURN"}
                      onClick={() => setInterjectMode("QUEUE_NEXT_TURN")}
                    >
                      下一轮排队
                    </button>
                    <button
                      type="button"
                      className="at-subtle-button"
                      aria-pressed={interjectMode === "INTERRUPT_AND_STEER"}
                      onClick={() => setInterjectMode("INTERRUPT_AND_STEER")}
                    >
                      中断并转向
                    </button>
                  </div>
                  <div>
                    <button
                      type="button"
                      className="ghost-button"
                      onClick={() => setAnnotation(null)}
                    >
                      取消
                    </button>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={!annotationText.trim()}
                      onClick={() => void addAnnotation()}
                    >
                      保存批注
                    </button>
                    <button
                      type="button"
                      className="at-subtle-button"
                      disabled={
                        !annotationText.trim() ||
                        !workflowRunId ||
                        sendingInterjection
                      }
                      title={
                        workflowRunId
                          ? undefined
                          : "当前 Worktree 没有可插话的工作流 Run"
                      }
                      onClick={() => void sendInterjection()}
                    >
                      {sendingInterjection ? "发送中…" : "发送插话"}
                    </button>
                  </div>
                </div>
              ) : null}
              {review.annotations.length ? (
                <section
                  className="worktree-saved-annotations"
                  aria-label="已保存批注"
                >
                  <h3>已保存批注</h3>
                  <ul>
                    {review.annotations.map((saved, index) => (
                      <li
                        key={`${saved.filePath}:${saved.line}:${saved.side}:${index}`}
                      >
                        <div>
                          <strong>
                            {saved.filePath}:{saved.line} ({saved.side})
                          </strong>
                          <p>{saved.text}</p>
                        </div>
                        <button
                          type="button"
                          className="danger-button"
                          disabled={archived || !currentSession}
                          aria-label={`删除批注 ${saved.filePath}:${saved.line}`}
                          onClick={() => void removeAnnotation(saved)}
                        >
                          删除
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}
              <div className="worktree-handoff-actions">
                <span>发送 Small Handoff 到当前会话</span>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={!currentSession}
                  onClick={() => void sendHandoff("chat")}
                >
                  Chat
                </button>
                <button
                  type="button"
                  className="ghost-button"
                  disabled={!currentSession}
                  onClick={() => void sendHandoff("terminal")}
                >
                  Terminal
                </button>
                <span className="worktree-handoff-new-label">
                  新开 CLI 接力：
                </span>
                {tools
                  .filter((tool) => tool.state.kind === "installed")
                  .map((tool) => (
                    <button
                      type="button"
                      className="ghost-button"
                      key={tool.id}
                      onClick={() =>
                        void startNewHandoff(
                          tool,
                          tool.id === "dsh" ? "chat" : "terminal",
                        )
                      }
                    >
                      {tool.name}
                    </button>
                  ))}
              </div>
            </>
          ) : target ? (
            <>
              <div className="worktree-review-meta">
                <strong>{target.branch}</strong>
                <span>{loading ? "正在打开" : "等待项目会话"}</span>
                <small title={target.path}>{target.path}</small>
              </div>
              <p className="worktree-review-empty">
                {loading
                  ? "正在载入 Worktree Diff 与批注。"
                  : currentSession
                    ? "Worktree 尚未打开，请使用上方按钮重试。"
                    : "该项目当前没有运行中的会话，打开会话后可从看板再次进入。"}
              </p>
            </>
          ) : (
            <p className="worktree-review-empty">
              选择任务标识后创建隔离 Worktree。
            </p>
          )}
        </>
      ) : (
        <div className="at-compact-empty worktree-scope-empty">
          <strong>
            {scope === "loopCheckpoint" ? "Loop Checkpoint" : "Branch vs Base"}
          </strong>
          <span>{emptyDiffText(scope)}</span>
        </div>
      )}
    </aside>
  );
}
