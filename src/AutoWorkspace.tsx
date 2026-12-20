import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Project } from "./projects/types";

type ScheduleSpec = { kind: "interval"; minutes: number };
type Run = {
  startedAtMs: number;
  finishedAtMs: number;
  status: string;
  output: string;
};
type Rule = {
  id: string;
  name: string;
  projectId: string;
  schedule: ScheduleSpec;
  prompt: string;
  maxLoops: number;
  maxWallSecs: number;
  concurrencyLimit: number;
  enabled: boolean;
  nextRunAtMs: number;
  lastRun?: Run;
  lastIdempotencyKey?: string;
  lastRunId?: string | null;
  taskId?: string | null;
  error?: string | null;
};
type BoardTaskOption = {
  id: string;
  projectId: string;
  title: string;
  status: string;
};
type DryRunResult = { accepted: boolean; summary: string };
type RulePending = "toggle" | "dry-run";
type ParsedNumber = { ok: true; value: number } | { ok: false; error: string };

function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function parseBound(
  raw: string,
  label: string,
  min: number,
  max: number,
): ParsedNumber {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return { ok: false, error: `${label}必须是整数` };
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value < min || value > max) {
    return {
      ok: false,
      error: `${label}需在 ${min} 到 ${max} 之间`,
    };
  }
  return { ok: true, value };
}

function timeLabel(value: number): string {
  if (
    !Number.isFinite(value) ||
    value <= 0 ||
    value === Number.MAX_SAFE_INTEGER
  )
    return "未安排";
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

export default function AutoWorkspace({
  projects,
  onOpenRun,
  onOpenTask,
}: {
  projects: Project[];
  onOpenRun?: (runId: string) => void;
  onOpenTask?: (taskId: string) => void;
}) {
  const [rules, setRules] = useState<Rule[]>([]);
  const [boardTasks, setBoardTasks] = useState<BoardTaskOption[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [pending, setPending] = useState<Record<string, RulePending>>({});
  const [name, setName] = useState("");
  const [projectId, setProjectId] = useState("");
  const [taskId, setTaskId] = useState("");
  const [minutesInput, setMinutesInput] = useState("30");
  const [prompt, setPrompt] = useState("");
  const [maxLoopsInput, setMaxLoopsInput] = useState("3");
  const [maxWallSecsInput, setMaxWallSecsInput] = useState("1800");
  const [editingId, setEditingId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const loadSeqRef = useRef(0);
  const boardTasksSeqRef = useRef(0);
  const pendingRef = useRef<Set<string>>(new Set());
  const savingRef = useRef(false);

  const load = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    try {
      const next = await invoke<Rule[]>("autopilot_list");
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setRules(Array.isArray(next) ? next : []);
      setLoadError(null);
    } catch (cause) {
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setLoadError(errorText(cause));
    }
  }, []);

  const loadBoardTasks = useCallback(async () => {
    const seq = ++boardTasksSeqRef.current;
    try {
      const board = await invoke<{
        tasks?: Array<{
          id: string;
          projectId: string;
          title: string;
          status: string;
        }>;
        worktrees?: Array<{
          taskId: string;
          archived: boolean;
          writerLeaseId: string | null;
        }>;
      }>("board_snapshot");
      if (!mountedRef.current || seq !== boardTasksSeqRef.current) return;
      if (
        !board ||
        !Array.isArray(board.tasks) ||
        !Array.isArray(board.worktrees)
      ) {
        // Keep the previous options rather than clearing the selector on a
        // malformed snapshot; the next successful read replaces them.
        return;
      }
      const idleTaskIds = new Set(
        board.worktrees
          .filter(
            (worktree) =>
              !worktree.archived && !(worktree.writerLeaseId ?? "").trim(),
          )
          .map((worktree) => worktree.taskId),
      );
      setBoardTasks(
        board.tasks
          .filter((task) => task.status !== "Done" && idleTaskIds.has(task.id))
          .map((task) => ({
            id: task.id,
            projectId: task.projectId,
            title: task.title,
            status: task.status,
          })),
      );
    } catch {
      // The task selector is optional; a board read failure must not hide rules
      // or discard the options that were already loaded.
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    mountedRef.current = true;
    const unlisten: Array<() => void> = [];
    const reload = () => {
      if (disposed) return;
      void load();
      void loadBoardTasks();
    };
    void load();
    void loadBoardTasks();
    const timer = window.setInterval(() => void load(), 15000);
    for (const eventName of ["workflow:changed", "scheduled-tasks-changed"]) {
      void listen(eventName, reload)
        .then((stop) => {
          if (disposed) stop();
          else unlisten.push(stop);
        })
        .catch(() => undefined);
    }
    return () => {
      disposed = true;
      mountedRef.current = false;
      loadSeqRef.current += 1;
      boardTasksSeqRef.current += 1;
      for (const stop of unlisten) stop();
      window.clearInterval(timer);
    };
  }, [load, loadBoardTasks]);

  useEffect(() => {
    if (projectId && projects.some((project) => project.id === projectId)) {
      return;
    }
    setProjectId(projects[0]?.id ?? "");
  }, [projectId, projects]);

  function reset() {
    setEditingId(null);
    setName("");
    setTaskId("");
    setPrompt("");
    setMinutesInput("30");
    setMaxLoopsInput("3");
    setMaxWallSecsInput("1800");
    setActionError(null);
  }

  function edit(rule: Rule) {
    if (savingRef.current || pendingRef.current.has(rule.id)) return;
    setActionError(null);
    setFeedback(null);
    setEditingId(rule.id);
    setName(rule.name);
    setProjectId(rule.projectId);
    setTaskId(rule.taskId ?? "");
    setMinutesInput(String(rule.schedule.minutes));
    setPrompt(rule.prompt);
    setMaxLoopsInput(String(rule.maxLoops));
    setMaxWallSecsInput(String(rule.maxWallSecs));
  }

  async function save() {
    if (savingRef.current) return;
    setActionError(null);
    setFeedback(null);
    if (!name.trim()) {
      setActionError("请填写规则名称");
      return;
    }
    if (!prompt.trim()) {
      setActionError("请填写目标提示词");
      return;
    }
    if (!projects.some((project) => project.id === projectId)) {
      setActionError("请选择已登记的项目");
      return;
    }
    const minutes = parseBound(minutesInput, "间隔（分钟）", 1, 10080);
    if (!minutes.ok) {
      setActionError(minutes.error);
      return;
    }
    const maxLoops = parseBound(maxLoopsInput, "最大循环轮数", 1, 8);
    if (!maxLoops.ok) {
      setActionError(maxLoops.error);
      return;
    }
    const maxWallSecs = parseBound(
      maxWallSecsInput,
      "最长运行时间（秒）",
      60,
      10800,
    );
    if (!maxWallSecs.ok) {
      setActionError(maxWallSecs.error);
      return;
    }
    const wasEditing = editingId !== null;
    const existing = rules.find((rule) => rule.id === editingId);
    const repairingCorruptRule = Boolean(existing?.error);
    const draft = {
      name: name.trim(),
      projectId,
      schedule: { kind: "interval" as const, minutes: minutes.value },
      prompt: prompt.trim(),
      maxLoops: maxLoops.value,
      maxWallSecs: maxWallSecs.value,
      concurrencyLimit: 1,
      // Editing a readable rule keeps its enabled state. A new rule and a
      // repaired corrupt rule both start disabled until an operator verifies
      // the saved content and enables it explicitly.
      enabled: existing && !existing.error ? existing.enabled : false,
      // An empty selection omits the field entirely: the backend then uses
      // the legacy "unique dispatchable candidate" selection.
      ...(taskId ? { taskId } : {}),
    };
    savingRef.current = true;
    setSaving(true);
    try {
      if (editingId) await invoke("autopilot_update", { id: editingId, draft });
      else await invoke("autopilot_create", { draft });
      if (!mountedRef.current) return;
      reset();
      await load();
      if (!mountedRef.current) return;
      setFeedback(
        wasEditing
          ? repairingCorruptRule
            ? "损坏规则已修复保存，默认停用，请核验后手动启用"
            : "规则已保存，启用状态保持不变"
          : "规则已创建，默认停用",
      );
    } catch (cause) {
      if (mountedRef.current) setActionError(errorText(cause));
    } finally {
      savingRef.current = false;
      if (mountedRef.current) setSaving(false);
    }
  }

  async function toggle(rule: Rule) {
    if (savingRef.current || pendingRef.current.has(rule.id)) return;
    const nextEnabled = !rule.enabled;
    pendingRef.current.add(rule.id);
    setPending((current) => ({ ...current, [rule.id]: "toggle" }));
    setActionError(null);
    setFeedback(null);
    try {
      await invoke("autopilot_set_enabled", {
        id: rule.id,
        enabled: nextEnabled,
      });
      if (!mountedRef.current) return;
      await load();
      if (!mountedRef.current) return;
      setFeedback(
        nextEnabled
          ? `已启用规则「${rule.name}」`
          : `已停用规则「${rule.name}」`,
      );
    } catch (cause) {
      if (mountedRef.current) setActionError(errorText(cause));
    } finally {
      pendingRef.current.delete(rule.id);
      if (mountedRef.current) {
        setPending((current) => {
          const next = { ...current };
          delete next[rule.id];
          return next;
        });
      }
    }
  }

  async function dryRun(rule: Rule) {
    if (savingRef.current || pendingRef.current.has(rule.id)) return;
    pendingRef.current.add(rule.id);
    setPending((current) => ({ ...current, [rule.id]: "dry-run" }));
    setActionError(null);
    setFeedback(null);
    try {
      const result = await invoke<DryRunResult>("autopilot_dry_run", {
        id: rule.id,
      });
      if (!mountedRef.current) return;
      if (result.accepted) setFeedback(result.summary);
      else setActionError(result.summary);
    } catch (cause) {
      if (mountedRef.current) setActionError(errorText(cause));
    } finally {
      pendingRef.current.delete(rule.id);
      if (mountedRef.current) {
        setPending((current) => {
          const next = { ...current };
          delete next[rule.id];
          return next;
        });
      }
    }
  }

  const taskOptions = boardTasks.filter((task) => task.projectId === projectId);
  const selectedTaskMissing =
    taskId !== "" && !taskOptions.some((task) => task.id === taskId);

  return (
    <section
      className="at-space autopilot-space"
      aria-labelledby="auto-space-title"
    >
      <div className="at-space-heading">
        <div>
          <span className="at-kicker">Automation · v2.1</span>
          <h1 id="auto-space-title">Auto</h1>
        </div>
        <button
          type="button"
          className="at-subtle-button"
          onClick={() => void load()}
        >
          刷新
        </button>
      </div>
      {loadError ? (
        <div className="at-inline-error" role="alert">
          {loadError}
        </div>
      ) : null}
      {actionError ? (
        <div className="at-inline-error" role="alert">
          {actionError}
        </div>
      ) : null}
      {feedback ? (
        <div className="at-inline-feedback" role="status">
          {feedback}
        </div>
      ) : null}
      <div className="autopilot-grid">
        <section className="autopilot-card" aria-label="Autopilot 规则列表">
          <div className="autopilot-card-heading">
            <h2>规则台</h2>
            <span>{rules.length}/50</span>
          </div>
          {rules.length === 0 ? (
            <div className="at-empty-state">
              <strong>还没有受控规则</strong>
              <p>创建后规则默认关闭，启用前请检查项目、预算与提示词。</p>
            </div>
          ) : (
            <ul className="autopilot-rule-list">
              {rules.map((rule) => {
                const rulePending = pending[rule.id];
                const rowBusy = Boolean(rulePending) || saving;
                return (
                  <li key={rule.id} className="autopilot-rule">
                    <div>
                      <strong>{rule.name}</strong>
                      <span>
                        {rule.enabled ? "已启用" : "已停用"} · 下次{" "}
                        {timeLabel(rule.nextRunAtMs)}
                      </span>
                      <span>
                        最近 {rule.lastRun?.status ?? "尚未运行"} ·{" "}
                        <span className="autopilot-numeric">
                          loops {rule.maxLoops} · wall {rule.maxWallSecs}s
                        </span>
                      </span>
                      <span>
                        {rule.taskId
                          ? `绑定 Board 任务：${rule.taskId}`
                          : "目标任务：自动选择唯一候选"}
                      </span>
                      {rule.lastIdempotencyKey || rule.lastRunId ? (
                        <span className="autopilot-rule-run-link">
                          {rule.lastIdempotencyKey ? (
                            <>
                              最近幂等键 <code>{rule.lastIdempotencyKey}</code>
                            </>
                          ) : null}
                          {rule.lastIdempotencyKey && rule.lastRunId
                            ? " · "
                            : null}
                          {rule.lastRunId ? (
                            <>
                              关联 Run <code>{rule.lastRunId}</code>
                            </>
                          ) : null}
                        </span>
                      ) : null}
                      {rule.error ? (
                        <p className="autopilot-rule-error">
                          规则内容无法读取，请编辑后重新保存：{rule.error}
                        </p>
                      ) : null}
                    </div>
                    <div className="autopilot-actions">
                      {onOpenRun && rule.lastRunId ? (
                        <button
                          type="button"
                          className="at-subtle-button"
                          aria-label={`打开运行上下文：${rule.name}`}
                          onClick={() => {
                            if (rule.lastRunId) onOpenRun(rule.lastRunId);
                          }}
                        >
                          打开 Handoff 运行
                        </button>
                      ) : null}
                      {onOpenTask && rule.taskId ? (
                        <button
                          type="button"
                          className="at-subtle-button"
                          aria-label={`在 Board 查看任务：${rule.name}`}
                          onClick={() => {
                            if (rule.taskId) onOpenTask(rule.taskId);
                          }}
                        >
                          在 Board 查看任务
                        </button>
                      ) : null}
                      <button
                        type="button"
                        className="at-subtle-button"
                        aria-label={`${rule.enabled ? "停用" : "启用"}规则：${rule.name}`}
                        disabled={rowBusy}
                        onClick={() => void toggle(rule)}
                      >
                        {rulePending === "toggle"
                          ? "提交中…"
                          : rule.enabled
                            ? "停用"
                            : "启用"}
                      </button>
                      <button
                        type="button"
                        className="at-subtle-button"
                        aria-label={`Dry-Run 规则：${rule.name}`}
                        disabled={rowBusy}
                        onClick={() => void dryRun(rule)}
                      >
                        {rulePending === "dry-run" ? "预检中…" : "Dry-Run"}
                      </button>
                      <button
                        type="button"
                        className="at-subtle-button"
                        aria-label={`编辑规则：${rule.name}`}
                        disabled={rowBusy}
                        onClick={() => edit(rule)}
                      >
                        编辑
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        <section className="autopilot-card" aria-label="Autopilot 规则表单">
          <div className="autopilot-card-heading">
            <h2>{editingId ? "编辑规则" : "新建规则"}</h2>
            {editingId ? (
              <button
                type="button"
                className="at-subtle-button"
                disabled={saving}
                onClick={reset}
              >
                取消
              </button>
            ) : null}
          </div>
          <label className="autopilot-field">
            <span>名称</span>
            <input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="例如：每日检查"
            />
          </label>
          <label className="autopilot-field">
            <span>项目</span>
            <select
              value={projectId}
              onChange={(event) => {
                setProjectId(event.target.value);
                setTaskId("");
              }}
            >
              {projects.map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </label>
          <label className="autopilot-field">
            <span>目标任务</span>
            <select
              value={taskId}
              onChange={(event) => setTaskId(event.target.value)}
            >
              <option value="">自动选择唯一候选</option>
              {selectedTaskMissing ? (
                <option value={taskId}>{taskId}（当前绑定）</option>
              ) : null}
              {taskOptions.map((task) => (
                <option key={task.id} value={task.id}>
                  {task.title} · {task.id}（{task.status}）
                </option>
              ))}
            </select>
          </label>
          <label className="autopilot-field">
            <span>间隔（分钟）</span>
            <input
              type="number"
              min={1}
              max={10080}
              step={1}
              inputMode="numeric"
              value={minutesInput}
              onChange={(event) => setMinutesInput(event.target.value)}
            />
          </label>
          <label className="autopilot-field">
            <span>目标提示词</span>
            <textarea
              value={prompt}
              onChange={(event) => setPrompt(event.target.value)}
              rows={5}
              placeholder="描述要在项目工作树中完成的受控任务"
            />
          </label>
          <div className="autopilot-budget-row">
            <label className="autopilot-field">
              <span>最大循环轮数（1–8）</span>
              <input
                type="number"
                min={1}
                max={8}
                step={1}
                inputMode="numeric"
                value={maxLoopsInput}
                onChange={(event) => setMaxLoopsInput(event.target.value)}
              />
            </label>
            <label className="autopilot-field">
              <span>最长运行时间（秒，60–10800）</span>
              <input
                type="number"
                min={60}
                max={10800}
                step={1}
                inputMode="numeric"
                value={maxWallSecsInput}
                onChange={(event) => setMaxWallSecsInput(event.target.value)}
              />
            </label>
          </div>
          <p className="autopilot-safety-note">
            所有运行走现有 workflow.dispatch、review_loop 与 worktree lease。git
            push、gh pr create、发布操作仍进入 Inbox
            人工审批，不会自动推送；无人值守运行缺少审批门禁时会拒绝启动。
          </p>
          <button
            type="button"
            className="at-subtle-button"
            disabled={saving || !name.trim() || !projectId || !prompt.trim()}
            onClick={() => void save()}
          >
            {saving ? "保存中…" : editingId ? "保存规则" : "创建规则"}
          </button>
        </section>
      </div>
    </section>
  );
}
