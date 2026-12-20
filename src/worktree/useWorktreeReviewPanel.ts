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
  WorktreeReview,
  WorktreeReviewLocation,
  WorktreeReviewTarget,
} from "./types";
import type { BotCommsSnapshot } from "../board/botCommsTypes";
import { isReactImeComposing } from "../keyboard";
import { useLatestRequestGuard } from "../shared/async/useLatestRequestGuard";
import {
  WORKTREE_RUN_LOOKUP_LIMIT,
  errorText,
  highlightedLineNumber,
  lineHasSide,
  type ReviewScope,
} from "./worktreeReviewFormat";

export type WorktreeReviewPanelProps = {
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

export function useWorktreeReviewPanel({
  project,
  currentSession,
  target = null,
  onClose,
  onNotice,
  tools,
  onStartHandoff,
}: WorktreeReviewPanelProps) {
  // Three independent latest-request guards: a run lookup, an openReview
  // response and a Diff Scope snapshot must never cancel or accept each
  // other's stale results. Only the run lookup is invalidated by the target
  // effect. openReview and selectScope replace the same displayed review, so
  // each invalidates the other's guard when it starts.
  const runLookupGuard = useLatestRequestGuard();
  const openReviewGuard = useLatestRequestGuard();
  const scopeGuard = useLatestRequestGuard();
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
      const requestSeq = openReviewGuard.begin();
      // A Diff Scope snapshot still in flight belongs to the review this open
      // replaces; it must not land on top of the newly opened one.
      scopeGuard.invalidate();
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
        if (!openReviewGuard.isCurrent(requestSeq)) return;
        setReview(existing);
      } catch (error) {
        if (openReviewGuard.isCurrent(requestSeq)) {
          onNotice(`读取 Worktree 失败：${errorText(error)}`);
        }
      } finally {
        if (openReviewGuard.isCurrent(requestSeq)) setLoading(false);
      }
    },
    [currentSession, onNotice, project.id, scope, openReviewGuard, scopeGuard],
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
    const requestSeq = scopeGuard.begin();
    // A review open still in flight belongs to the snapshot this scope switch
    // replaces; an older openReview response must not overwrite the new scope
    // or clear its loading state before the scope snapshot lands.
    openReviewGuard.invalidate();
    setLoading(true);
    try {
      const updated = await invoke<WorktreeReview>("worktree_snapshot", {
        worktreeId: review.worktree.id,
        scope: nextScope,
      });
      if (!scopeGuard.isCurrent(requestSeq)) return;
      setReview(updated);
    } catch (error) {
      if (scopeGuard.isCurrent(requestSeq)) {
        onNotice(`切换 Diff Scope 失败：${errorText(error)}`);
      }
    } finally {
      if (scopeGuard.isCurrent(requestSeq)) setLoading(false);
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
    // A new target supersedes any lookup still in flight. This must run before
    // the early returns below: a target that already carries a runId (or a
    // cleared target) does not start a lookup, so without this invalidation a
    // slow response from the previous worktree would still pass isCurrent()
    // and overwrite workflowRunId with the wrong worktree's run.
    runLookupGuard.invalidate();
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
    const lookupSeq = runLookupGuard.begin();
    void invoke<BotCommsSnapshot>("bot_comms_list", {
      // `limit` caps workflow_runs too; scope the window to this worktree so
      // runs of other worktrees cannot push its run out of the newest 200.
      query: {
        limit: WORKTREE_RUN_LOOKUP_LIMIT,
        worktreeId: target.worktreeId,
      },
    })
      .then((snapshot) => {
        if (!runLookupGuard.isCurrent(lookupSeq)) return;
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
        if (runLookupGuard.isCurrent(lookupSeq)) {
          setWorkflowRunId(null);
          setWorkflowRunsTruncated(false);
        }
      });
  }, [runLookupGuard, target?.runId, target?.worktreeId]);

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

  return {
    taskId,
    setTaskId,
    scope,
    review,
    loading,
    annotation,
    setAnnotation,
    annotationText,
    setAnnotationText,
    interjectMode,
    setInterjectMode,
    sendingInterjection,
    workflowRunId,
    workflowRunsTruncated,
    commitMessage,
    setCommitMessage,
    prTitle,
    setPrTitle,
    prBody,
    setPrBody,
    removeArmed,
    setRemoveArmed,
    highlight,
    setHighlight,
    panelRef,
    highlightedLineRef,
    refresh,
    selectScope,
    files,
    untrackedFiles,
    annotationCount,
    archived,
    highlightedFile,
    highlightedLine,
    highlightedUntracked,
    currentAnnotation,
    addAnnotation,
    sendInterjection,
    removeAnnotation,
    sendHandoff,
    startNewHandoff,
    removeWorktree,
    runAction,
    handleKeyDown,
    currentSession,
    target,
    onClose,
    tools,
  };
}

export type WorktreeReviewPanelModel = ReturnType<
  typeof useWorktreeReviewPanel
>;
