import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { copyToClipboard } from "../acp/AcpRichText";

export type ThreadHandoff = {
  handoffId: string;
  runId: string;
  issueId: string;
  taskTitle: string;
  worktreeId: string;
  worktreePath: string;
  branch: string;
  checkpointRef: string | null;
  checkpointCommit: string | null;
  reviewerDecision: string | null;
  reviewerSummary: string | null;
  goal: string;
  constraints: string[];
  fromActor: string;
  toActor: string;
  createdAt: number;
};

type ThreadHandoffList = { revision: number; items: ThreadHandoff[] };

function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function newDraftKey(): string {
  if (
    typeof crypto !== "undefined" &&
    typeof crypto.randomUUID === "function"
  ) {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

function timeLabel(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "时间未知";
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

export function handoffMarkdown(item: ThreadHandoff): string {
  const checkpoint = item.checkpointRef ?? "尚未生成不可变 checkpoint";
  const reviewer = item.reviewerDecision ?? "暂无 Reviewer 结论";
  const lines = [
    `# Thread Handoff：${item.handoffId}`,
    "",
    `- 交接：${item.fromActor} → ${item.toActor}`,
    `- Run：${item.runId}`,
    `- Issue：${item.issueId || "—"}`,
    `- 任务：${item.taskTitle || "—"}`,
    `- 目标：${item.goal || item.taskTitle || "—"}`,
    `- Worktree：${item.worktreeId || "—"}${item.worktreePath ? `（${item.worktreePath}）` : ""}`,
    `- 分支：${item.branch || "—"}`,
    `- Checkpoint：${checkpoint}${item.checkpointCommit ? ` @ ${item.checkpointCommit}` : ""}`,
    `- Reviewer：${reviewer}${item.reviewerSummary ? ` · ${item.reviewerSummary}` : ""}`,
    `- 创建时间：${item.createdAt > 0 ? new Date(item.createdAt).toISOString() : "未知"}`,
    "",
    "## 未决约束",
    "",
    ...(item.constraints.length
      ? item.constraints.map(
          (constraint, index) => `${index + 1}. ${constraint}`,
        )
      : ["无"]),
    "",
  ];
  return lines.join("\n");
}

export default function ThreadHandoffPanel({
  runs,
  revision,
  focusRun,
}: {
  runs: { id: string; status: string }[];
  revision?: number;
  focusRun?: { runId: string; seq: number } | null;
}) {
  const [expanded, setExpanded] = useState(false);
  const [items, setItems] = useState<ThreadHandoff[]>([]);
  const [runId, setRunId] = useState("");
  const [goal, setGoal] = useState("");
  const [constraints, setConstraints] = useState("");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<{
    handoffId: string;
    copied: boolean;
  } | null>(null);
  const mountedRef = useRef(true);
  // Only the newest list response and the newest clipboard write may update
  // state; older ones finish silently after unmount or after a newer request.
  const loadSeqRef = useRef(0);
  const copySeqRef = useRef(0);
  // A handoff draft keeps one idempotency key across retries; editing a field,
  // switching the run or succeeding clears it so the next draft is new.
  const draftKeyRef = useRef<string | null>(null);

  const load = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setCopyStatus(null);
    try {
      const next = await invoke<ThreadHandoffList>("thread_handoff_list", {
        query: { limit: 50 },
      });
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      if (next && Array.isArray(next.items)) setItems(next.items);
      setError(null);
    } catch (cause) {
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setError(errorText(cause));
    } finally {
      if (mountedRef.current && seq === loadSeqRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      loadSeqRef.current += 1;
      copySeqRef.current += 1;
    };
  }, []);

  useEffect(() => {
    if (expanded) void load();
  }, [expanded, load, revision]);

  useEffect(() => {
    if (!runId && runs.length) setRunId(runs[runs.length - 1].id);
  }, [runId, runs]);

  // A deep link from an Autopilot rule opens the Handoff form and preselects
  // the run that the rule's last dispatch produced.
  useEffect(() => {
    if (!focusRun) return;
    setExpanded(true);
    setRunId(focusRun.runId);
    draftKeyRef.current = null;
  }, [focusRun]);

  async function createHandoff() {
    if (!runId || busy) return;
    setBusy(true);
    setError(null);
    setFeedback(null);
    try {
      const list = constraints
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter(Boolean);
      const draftKey =
        draftKeyRef.current ?? (draftKeyRef.current = newDraftKey());
      const created = await invoke<ThreadHandoff>("thread_handoff_create", {
        request: {
          runId,
          fromActor: "CODER",
          toActor: "NEXT_THREAD",
          goal: goal.trim(),
          constraints: list,
          idempotencyKey: `ui-handoff:${runId}:${draftKey}`,
        },
      });
      if (!mountedRef.current) return;
      draftKeyRef.current = null;
      setFeedback(`已生成 Handoff ${created.handoffId}`);
      setGoal("");
      setConstraints("");
      await load();
    } catch (cause) {
      if (mountedRef.current) setError(errorText(cause));
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  }

  async function copyHandoff(item: ThreadHandoff) {
    const seq = ++copySeqRef.current;
    const copied = await copyToClipboard(handoffMarkdown(item));
    if (!mountedRef.current || seq !== copySeqRef.current) return;
    setCopyStatus({ handoffId: item.handoffId, copied });
  }

  return (
    <section className="at-thread-handoff" aria-label="Thread Handoff 审计">
      <div className="at-comms-heading">
        <div>
          <span className="at-kicker">Thread Handoff</span>
          <strong>结构化交接</strong>
        </div>
        <div className="at-handoff-heading-actions">
          {expanded ? (
            <button
              type="button"
              className="at-icon-button"
              aria-label="刷新 Thread Handoff"
              disabled={loading}
              onClick={() => void load()}
            >
              ↻
            </button>
          ) : null}
          <button
            type="button"
            className="at-subtle-button"
            aria-expanded={expanded}
            aria-label={
              expanded ? "收起 Thread Handoff" : "展开 Thread Handoff"
            }
            onClick={() => setExpanded((open) => !open)}
          >
            {expanded ? "收起" : "审阅 / 生成"}
          </button>
        </div>
      </div>
      {expanded ? (
        <>
          <div className="at-handoff-form">
            <label>
              <span>目标 Run</span>
              <select
                aria-label="Handoff 目标 Run"
                value={runId}
                onChange={(event) => {
                  setRunId(event.target.value);
                  draftKeyRef.current = null;
                }}
              >
                {runs.length === 0 ? <option value="">尚无 Run</option> : null}
                {runId && !runs.some((run) => run.id === runId) ? (
                  <option value={runId}>{runId}（不在当前列表）</option>
                ) : null}
                {runs.map((run) => (
                  <option key={run.id} value={run.id}>
                    {run.id} · {run.status}
                  </option>
                ))}
              </select>
            </label>
            <label>
              <span>任务目标（留空沿用任务标题）</span>
              <input
                aria-label="Handoff 任务目标"
                value={goal}
                onChange={(event) => {
                  setGoal(event.target.value);
                  draftKeyRef.current = null;
                }}
              />
            </label>
            <label>
              <span>未决约束（每行一条）</span>
              <textarea
                aria-label="Handoff 未决约束"
                rows={2}
                value={constraints}
                onChange={(event) => {
                  setConstraints(event.target.value);
                  draftKeyRef.current = null;
                }}
              />
            </label>
            <button
              type="button"
              className="at-subtle-button"
              disabled={!runId || busy}
              onClick={() => void createHandoff()}
            >
              {busy ? "生成中…" : "生成可审阅 Handoff"}
            </button>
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
          {!loading && items.length === 0 ? (
            <div className="at-compact-empty">
              <strong>暂无 Thread Handoff</strong>
              <span>
                生成后会写入 bot_comms 审计流，并在此显示最新不可变 checkpoint
                与 Reviewer 结论。
              </span>
            </div>
          ) : null}
          {items.length ? (
            <ol className="at-handoff-list">
              {items.map((item) => (
                <li key={item.handoffId}>
                  <div>
                    <strong>{item.goal || item.taskTitle || item.runId}</strong>
                    <time
                      dateTime={
                        item.createdAt > 0
                          ? new Date(item.createdAt).toISOString()
                          : undefined
                      }
                    >
                      {timeLabel(item.createdAt)}
                    </time>
                  </div>
                  <dl>
                    <div>
                      <dt>Run</dt>
                      <dd>{item.runId}</dd>
                    </div>
                    <div>
                      <dt>Worktree / 分支</dt>
                      <dd>
                        {item.branch || "—"}
                        {item.worktreeId ? ` · ${item.worktreeId}` : ""}
                      </dd>
                    </div>
                    <div>
                      <dt>Checkpoint</dt>
                      <dd>
                        {item.checkpointRef ?? "尚未生成不可变 checkpoint"}
                      </dd>
                    </div>
                    <div>
                      <dt>Reviewer</dt>
                      <dd>
                        {item.reviewerDecision ?? "暂无 Reviewer 结论"}
                        {item.reviewerSummary
                          ? ` · ${item.reviewerSummary}`
                          : ""}
                      </dd>
                    </div>
                    <div>
                      <dt>未决约束</dt>
                      <dd>
                        {item.constraints.length
                          ? item.constraints.join("；")
                          : "无"}
                      </dd>
                    </div>
                    <div>
                      <dt>交接</dt>
                      <dd>
                        {item.fromActor} → {item.toActor}
                      </dd>
                    </div>
                  </dl>
                  <div className="at-handoff-actions">
                    <button
                      type="button"
                      className="at-subtle-button"
                      onClick={() => void copyHandoff(item)}
                    >
                      复制 Markdown 交接摘要
                    </button>
                    {copyStatus?.handoffId === item.handoffId ? (
                      copyStatus.copied ? (
                        <span className="at-handoff-copy-status" role="status">
                          已复制 Markdown 交接摘要
                        </span>
                      ) : (
                        <span
                          className="at-handoff-copy-status is-error"
                          role="alert"
                        >
                          复制失败，请检查剪贴板权限
                        </span>
                      )
                    ) : null}
                  </div>
                </li>
              ))}
            </ol>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
