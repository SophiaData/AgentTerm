import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { BotCommsSnapshot } from "../board/botCommsTypes";
import type { BoardSnapshot } from "../board/types";
import { useLatestRequestGuard } from "../shared/async/useLatestRequestGuard";

// `bot_comms_list` caps both the comms page and the runs window with `limit`.
// Active runs get their own server-filtered runs window instead, so newer
// finished runs cannot push them out of the snapshot.
const ACTIVE_RUN_LIMIT = 200;

type OrchestratorRun = { runId: string; status: string; title: string };
type OrchestratorProject = { id: string; name: string };
type OrchestratorPlan = {
  intent: "DISPATCH_TASK" | "INTERJECT_RUN" | "NEEDS_DETAILS";
  summary: string;
  question: string | null;
  dispatch: { projectId: string; title: string } | null;
  interject: {
    runId: string;
    instruction: string;
    mode: "QUEUE_NEXT_TURN" | "INTERRUPT_AND_STEER";
  } | null;
  requiresConfirmation: boolean;
  candidates: { id: string; label: string; kind: string }[];
};

function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function newDraftId(): string {
  if (
    typeof crypto !== "undefined" &&
    typeof crypto.randomUUID === "function"
  ) {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

type ExecutionDraft = { key: string; taskId: string };

export default function AskOrchestrator({
  projects,
  onClose,
  onNotice,
  onOpenBoard,
}: {
  projects: OrchestratorProject[];
  onClose: () => void;
  onNotice?: (text: string) => void;
  onOpenBoard?: (taskId: string) => void;
}) {
  const [input, setInput] = useState("");
  const [runs, setRuns] = useState<OrchestratorRun[]>([]);
  const [runsTruncated, setRunsTruncated] = useState(false);
  const [plan, setPlan] = useState<OrchestratorPlan | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [createdTaskId, setCreatedTaskId] = useState<string | null>(null);
  // One idempotency key / task id per parsed plan and draft. Retrying a failed
  // submit reuses it; only a new parse, an edit or a success rotates it.
  const draftRef = useRef<ExecutionDraft | null>(null);
  const activeRunsGuard = useLatestRequestGuard();

  useEffect(() => {
    const seq = activeRunsGuard.begin();
    // `limit` caps the comms page AND, by default, the runs window: `{ limit: 1 }`
    // returned at most the newest run and silently dropped older RUNNING runs.
    // Filter RUNNING server-side and give runs their own window instead.
    void invoke<BotCommsSnapshot>("bot_comms_list", {
      query: {
        limit: 1,
        runStatus: "RUNNING",
        runLimit: ACTIVE_RUN_LIMIT,
      },
    })
      .then((snapshot) => {
        if (
          !activeRunsGuard.isCurrent(seq) ||
          !snapshot ||
          !Array.isArray(snapshot.runs)
        )
          return;
        setRuns(
          snapshot.runs
            .filter((run) => run.status === "RUNNING")
            .map((run) => ({
              runId: run.id,
              status: run.status,
              title: "",
            })),
        );
        setRunsTruncated(snapshot.runsTruncated === true);
      })
      .catch(() => undefined);
  }, [activeRunsGuard]);

  const parse = useCallback(async () => {
    if (!input.trim() || busy) return;
    setBusy(true);
    setError(null);
    setFeedback(null);
    setCreatedTaskId(null);
    setPlan(null);
    setConfirmed(false);
    try {
      const next = await invoke<OrchestratorPlan>("orchestrator_plan", {
        request: { input: input.trim(), runs, projects },
      });
      draftRef.current = { key: newDraftId(), taskId: newDraftId() };
      setPlan(next);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }, [busy, input, projects, runs]);

  async function execute() {
    if (!plan || busy) return;
    if (plan.requiresConfirmation && !confirmed) return;
    setBusy(true);
    setError(null);
    setFeedback(null);
    const draft =
      draftRef.current ??
      (draftRef.current = { key: newDraftId(), taskId: newDraftId() });
    try {
      if (plan.intent === "DISPATCH_TASK" && plan.dispatch) {
        const taskId = draft.taskId;
        const board = await invoke<BoardSnapshot>("board_create_task", {
          task: {
            id: taskId,
            projectId: plan.dispatch.projectId,
            title: plan.dispatch.title,
            status: "Todo",
            maxReviewRounds: 3,
            reviewRound: 0,
            humanApproved: false,
            activeAttemptId: null,
            writerLeaseId: null,
            createdAt: 0,
            updatedAt: 0,
          },
        });
        const task = board.tasks.find((item) => item.id === taskId);
        if (!task) throw new Error("任务创建后未出现在看板快照中");
        const message = `已创建结构化任务「${task.title}」并写入看板 Todo；在 Board 挂载 Worktree 后即可派发有界运行`;
        setFeedback(message);
        setCreatedTaskId(task.id);
        onNotice?.(message);
      } else if (plan.intent === "INTERJECT_RUN" && plan.interject) {
        await invoke("workflow_interject", {
          request: {
            runId: plan.interject.runId,
            instruction: plan.interject.instruction,
            mode: plan.interject.mode,
            idempotencyKey: `orchestrator:${plan.interject.runId}:${draft.key}`,
          },
        });
        const message =
          plan.interject.mode === "INTERRUPT_AND_STEER"
            ? "已中断当前 Worker 并发送转向指令"
            : "指令已排队到下一回合";
        setFeedback(message);
        onNotice?.(message);
      }
      draftRef.current = null;
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  const canExecute =
    plan !== null &&
    plan.intent !== "NEEDS_DETAILS" &&
    (!plan.requiresConfirmation || confirmed) &&
    !busy;

  return (
    <div
      className="at-palette-backdrop"
      role="presentation"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <section
        className="at-command-palette at-ask-orchestrator"
        role="dialog"
        aria-modal="true"
        aria-label="Ask Orchestrator"
      >
        <div className="at-palette-heading">
          <strong>Ask Orchestrator</strong>
          <button
            type="button"
            className="at-icon-button"
            aria-label="关闭 Ask Orchestrator"
            onClick={onClose}
          >
            ×
          </button>
        </div>
        <p className="at-orchestrator-hint">
          用自然语言派发新任务，或对活跃 Run
          插话。默认只排队到下一回合；立即中断需要显式确认。
        </p>
        <textarea
          className="at-orchestrator-input"
          aria-label="Orchestrator 自然语言指令"
          placeholder="例如：派发：修复登录页布局回归　或　对 run-123 插话：先补测试再改实现"
          value={input}
          rows={3}
          onChange={(event) => {
            setInput(event.target.value);
            draftRef.current = null;
            setCreatedTaskId(null);
          }}
          onKeyDown={(event) => {
            if (
              event.nativeEvent.isComposing ||
              event.nativeEvent.keyCode === 229
            )
              return;
            if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              void parse();
            }
          }}
        />
        <div className="at-orchestrator-actions">
          <button
            type="button"
            className="at-subtle-button"
            disabled={!input.trim() || busy}
            onClick={() => void parse()}
          >
            {busy ? "解析中…" : "解析意图"}
          </button>
          {runs.length ? (
            <span className="at-orchestrator-meta">
              活跃 Run：{runs.map((run) => run.runId).join("、")}
              {runsTruncated
                ? `（运行中 Run 超过 ${ACTIVE_RUN_LIMIT} 条，仅显示最近 ${ACTIVE_RUN_LIMIT} 条）`
                : ""}
            </span>
          ) : null}
        </div>
        {error ? (
          <div className="at-inline-error" role="alert">
            {error}
          </div>
        ) : null}
        {feedback ? (
          <div className="at-inline-feedback" role="status">
            {feedback}
          </div>
        ) : null}
        {createdTaskId && onOpenBoard ? (
          <div className="at-orchestrator-next">
            <button
              type="button"
              className="at-subtle-button"
              onClick={() => onOpenBoard(createdTaskId)}
            >
              前往 Board 挂载 Worktree
            </button>
          </div>
        ) : null}
        {plan ? (
          <div className="at-orchestrator-plan" aria-label="结构化执行计划">
            <span className="at-kicker">{plan.intent}</span>
            <strong>{plan.summary}</strong>
            {plan.question ? <p>{plan.question}</p> : null}
            {plan.dispatch ? (
              <dl>
                <div>
                  <dt>项目</dt>
                  <dd>{plan.dispatch.projectId}</dd>
                </div>
                <div>
                  <dt>任务标题</dt>
                  <dd>{plan.dispatch.title}</dd>
                </div>
              </dl>
            ) : null}
            {plan.interject ? (
              <dl>
                <div>
                  <dt>目标 Run</dt>
                  <dd>{plan.interject.runId}</dd>
                </div>
                <div>
                  <dt>模式</dt>
                  <dd>{plan.interject.mode}</dd>
                </div>
                <div>
                  <dt>指令</dt>
                  <dd>{plan.interject.instruction}</dd>
                </div>
              </dl>
            ) : null}
            {plan.requiresConfirmation ? (
              <label className="at-orchestrator-confirm">
                <input
                  type="checkbox"
                  checked={confirmed}
                  onChange={(event) => setConfirmed(event.target.checked)}
                />
                我确认要立即中断当前 Worker 并改用新指令
              </label>
            ) : null}
            {plan.intent !== "NEEDS_DETAILS" ? (
              <button
                type="button"
                className={
                  plan.requiresConfirmation
                    ? "danger-button"
                    : "at-subtle-button"
                }
                disabled={!canExecute}
                onClick={() => void execute()}
              >
                {plan.intent === "DISPATCH_TASK"
                  ? "确认写入看板"
                  : plan.requiresConfirmation
                    ? "确认中断并转向"
                    : "确认排队插话"}
              </button>
            ) : null}
          </div>
        ) : null}
      </section>
    </div>
  );
}
