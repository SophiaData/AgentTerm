import { useCallback, useEffect, useState } from "react";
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
};

function timeLabel(value: number): string {
  if (
    !Number.isFinite(value) ||
    value <= 0 ||
    value === Number.MAX_SAFE_INTEGER
  )
    return "未安排";
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

export default function AutoWorkspace({ projects }: { projects: Project[] }) {
  const [rules, setRules] = useState<Rule[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [projectId, setProjectId] = useState("");
  const [minutes, setMinutes] = useState(30);
  const [prompt, setPrompt] = useState("");
  const [maxLoops, setMaxLoops] = useState(3);
  const [maxWallSecs, setMaxWallSecs] = useState(1800);
  const [editingId, setEditingId] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setRules(await invoke<Rule[]>("autopilot_list"));
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, []);
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void load();
    const timer = window.setInterval(() => void load(), 15000);
    void listen("workflow:changed", () => {
      if (!disposed) void load();
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
      window.clearInterval(timer);
    };
  }, [load]);
  useEffect(() => {
    if (!projectId && projects[0]) setProjectId(projects[0].id);
  }, [projectId, projects]);

  function reset() {
    setEditingId(null);
    setName("");
    setPrompt("");
    setMinutes(30);
    setMaxLoops(3);
    setMaxWallSecs(1800);
  }
  function edit(rule: Rule) {
    setEditingId(rule.id);
    setName(rule.name);
    setProjectId(rule.projectId);
    setMinutes(rule.schedule.minutes);
    setPrompt(rule.prompt);
    setMaxLoops(rule.maxLoops);
    setMaxWallSecs(rule.maxWallSecs);
  }
  async function save() {
    if (!name.trim() || !projectId || !prompt.trim() || busy) return;
    setBusy(true);
    setError(null);
    const draft = {
      name: name.trim(),
      projectId,
      schedule: { kind: "interval", minutes },
      prompt: prompt.trim(),
      maxLoops,
      maxWallSecs,
      concurrencyLimit: 1,
      enabled: false,
    };
    try {
      if (editingId) await invoke("autopilot_update", { id: editingId, draft });
      else await invoke("autopilot_create", { draft });
      reset();
      await load();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  }
  async function toggle(rule: Rule) {
    try {
      await invoke("autopilot_set_enabled", {
        id: rule.id,
        enabled: !rule.enabled,
      });
      await load();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }
  async function dryRun(rule: Rule) {
    try {
      const result = await invoke<{ summary: string }>("autopilot_dry_run", {
        id: rule.id,
      });
      setError(result.summary);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }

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
      {error ? (
        <div className="at-inline-error" role="status">
          {error}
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
              {rules.map((rule) => (
                <li key={rule.id} className="autopilot-rule">
                  <div>
                    <strong>{rule.name}</strong>
                    <span>
                      {rule.enabled ? "已启用" : "已停用"} · 下次{" "}
                      {timeLabel(rule.nextRunAtMs)}
                    </span>
                    <span>
                      最近 {rule.lastRun?.status ?? "尚未运行"} · loops{" "}
                      {rule.maxLoops} · wall {rule.maxWallSecs}s
                    </span>
                  </div>
                  <div className="autopilot-actions">
                    <button
                      type="button"
                      className="at-subtle-button"
                      onClick={() => void toggle(rule)}
                    >
                      {rule.enabled ? "停用" : "启用"}
                    </button>
                    <button
                      type="button"
                      className="at-subtle-button"
                      onClick={() => void dryRun(rule)}
                    >
                      Dry-Run
                    </button>
                    <button
                      type="button"
                      className="at-subtle-button"
                      onClick={() => edit(rule)}
                    >
                      编辑
                    </button>
                  </div>
                </li>
              ))}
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
              onChange={(event) => setProjectId(event.target.value)}
            >
              {projects.map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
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
              value={minutes}
              onChange={(event) => setMinutes(Number(event.target.value) || 1)}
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
              <span>max_loops</span>
              <input
                type="number"
                min={1}
                max={8}
                value={maxLoops}
                onChange={(event) =>
                  setMaxLoops(Number(event.target.value) || 1)
                }
              />
            </label>
            <label className="autopilot-field">
              <span>max_wall_secs</span>
              <input
                type="number"
                min={60}
                max={10800}
                value={maxWallSecs}
                onChange={(event) =>
                  setMaxWallSecs(Number(event.target.value) || 60)
                }
              />
            </label>
          </div>
          <p className="autopilot-safety-note">
            所有运行走现有 workflow.dispatch、review_loop 与 worktree lease。git
            push、gh pr create、发布操作仍进入 Inbox 人工审批，不会自动推送。
          </p>
          <button
            type="button"
            className="at-subtle-button"
            disabled={busy || !name.trim() || !projectId || !prompt.trim()}
            onClick={() => void save()}
          >
            {busy ? "保存中…" : editingId ? "保存规则" : "创建规则"}
          </button>
        </section>
      </div>
    </section>
  );
}
