import { memo, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Project } from "./projects/types";
import type { ScheduleSpec } from "./schedule/types";
import AutoRuleForm, {
  EMPTY_RULE_FORM,
  type RuleFormValues,
} from "./AutoRuleForm";
import AutoRuleList from "./AutoRuleList";
import PlaybookWorkspace from "./playbooks/PlaybookWorkspace";
import {
  errorText,
  useAutopilotRules,
  type DryRunResult,
  type Rule,
  type RulePending,
} from "./useAutopilotRules";

type ParsedNumber = { ok: true; value: number } | { ok: false; error: string };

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

function AutoWorkspace({
  projects,
  onOpenRun,
  onOpenTask,
}: {
  projects: Project[];
  onOpenRun?: (runId: string) => void;
  onOpenTask?: (taskId: string) => void;
}) {
  const {
    rules,
    boardTasks,
    workflowRuns,
    workflowRunsDegraded,
    loadError,
    load,
    requestGuard,
  } = useAutopilotRules();
  const [actionError, setActionError] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [playbookOpen, setPlaybookOpen] = useState(false);
  const [pending, setPending] = useState<Record<string, RulePending>>({});
  const [form, setForm] = useState<RuleFormValues>(() => ({
    ...EMPTY_RULE_FORM,
  }));
  const [editingId, setEditingId] = useState<string | null>(null);
  const pendingRef = useRef<Set<string>>(new Set());
  const savingRef = useRef(false);

  useEffect(() => {
    if (
      form.projectId &&
      projects.some((project) => project.id === form.projectId)
    ) {
      return;
    }
    setForm((current) => {
      const nextProjectId = projects[0]?.id ?? "";
      if (current.projectId === nextProjectId) return current;
      return { ...current, projectId: nextProjectId };
    });
  }, [form.projectId, projects]);

  function reset() {
    setEditingId(null);
    setForm((current) => ({
      ...EMPTY_RULE_FORM,
      projectId: current.projectId,
    }));
    setActionError(null);
  }

  function edit(rule: Rule) {
    if (savingRef.current || pendingRef.current.has(rule.id)) return;
    setActionError(null);
    setFeedback(null);
    setEditingId(rule.id);
    setForm({
      ...EMPTY_RULE_FORM,
      name: rule.name,
      projectId: rule.projectId,
      taskId: rule.taskId ?? "",
      scheduleKind: rule.schedule.kind,
      ...(rule.schedule.kind === "interval"
        ? { minutesInput: String(rule.schedule.minutes) }
        : null),
      ...(rule.schedule.kind === "daily"
        ? {
            dailyTime:
              String(rule.schedule.hour).padStart(2, "0") +
              ":" +
              String(rule.schedule.minute).padStart(2, "0"),
          }
        : null),
      ...(rule.schedule.kind === "cron"
        ? { cronExpression: rule.schedule.expression }
        : null),
      prompt: rule.prompt,
      maxLoopsInput: String(rule.maxLoops),
      maxWallSecsInput: String(rule.maxWallSecs),
    });
  }

  async function save() {
    if (savingRef.current) return;
    setActionError(null);
    setFeedback(null);
    const {
      name,
      projectId,
      taskId,
      scheduleKind,
      minutesInput,
      dailyTime,
      cronExpression,
      prompt,
      maxLoopsInput,
      maxWallSecsInput,
    } = form;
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
    let schedule: ScheduleSpec;
    if (scheduleKind === "interval") {
      const minutes = parseBound(minutesInput, "间隔（分钟）", 1, 10080);
      if (!minutes.ok) {
        setActionError(minutes.error);
        return;
      }
      schedule = { kind: "interval", minutes: minutes.value };
    } else if (scheduleKind === "daily") {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(dailyTime)) {
        setActionError("请选择每日执行时间");
        return;
      }
      const [hour, minute] = dailyTime.split(":").map(Number);
      schedule = { kind: "daily", hour, minute };
    } else if (scheduleKind === "cron") {
      if (!cronExpression.trim()) {
        setActionError("请填写 Cron 表达式");
        return;
      }
      schedule = { kind: "cron", expression: cronExpression.trim() };
    } else {
      if (!taskId) {
        setActionError("Git 事件规则必须绑定具体看板任务");
        return;
      }
      schedule = { kind: "gitEvent", event: "head-changed" };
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
    const requiresEnable =
      schedule.kind === "gitEvent" || existing?.schedule.kind === "gitEvent";
    const draft = {
      name: name.trim(),
      projectId,
      schedule,
      prompt: prompt.trim(),
      maxLoops: maxLoops.value,
      maxWallSecs: maxWallSecs.value,
      concurrencyLimit: 1,
      // Editing a readable rule keeps its enabled state. A new rule and a
      // repaired corrupt rule both start disabled until an operator verifies
      // the saved content and enables it explicitly.
      enabled:
        existing && !existing.error && !requiresEnable
          ? existing.enabled
          : false,
      // An empty selection omits the field entirely: the backend then uses
      // the legacy "unique dispatchable candidate" selection.
      ...(taskId ? { taskId } : {}),
    };
    savingRef.current = true;
    setSaving(true);
    try {
      if (editingId) await invoke("autopilot_update", { id: editingId, draft });
      else await invoke("autopilot_create", { draft });
      if (!requestGuard.active) return;
      reset();
      await load();
      if (!requestGuard.active) return;
      setFeedback(
        wasEditing
          ? repairingCorruptRule
            ? "损坏规则已修复保存，默认停用，请核验后手动启用"
            : requiresEnable
              ? "规则已保存，请核验后重新启用"
              : "规则已保存，启用状态保持不变"
          : "规则已创建，默认停用",
      );
    } catch (cause) {
      if (requestGuard.active) setActionError(errorText(cause));
    } finally {
      savingRef.current = false;
      if (requestGuard.active) setSaving(false);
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
      if (!requestGuard.active) return;
      await load();
      if (!requestGuard.active) return;
      setFeedback(
        nextEnabled
          ? `已启用规则「${rule.name}」`
          : `已停用规则「${rule.name}」`,
      );
    } catch (cause) {
      if (requestGuard.active) setActionError(errorText(cause));
    } finally {
      pendingRef.current.delete(rule.id);
      if (requestGuard.active) {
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
      if (!requestGuard.active) return;
      if (result.accepted) setFeedback(result.summary);
      else setActionError(result.summary);
    } catch (cause) {
      if (requestGuard.active) setActionError(errorText(cause));
    } finally {
      pendingRef.current.delete(rule.id);
      if (requestGuard.active) {
        setPending((current) => {
          const next = { ...current };
          delete next[rule.id];
          return next;
        });
      }
    }
  }

  const taskOptions = boardTasks.filter(
    (task) => task.projectId === form.projectId,
  );
  const selectedTaskMissing =
    form.taskId !== "" && !taskOptions.some((task) => task.id === form.taskId);

  return (
    <section
      className="at-space autopilot-space"
      aria-labelledby="auto-space-title"
    >
      <div className="at-space-heading">
        <div>
          <span className="at-kicker">Automation · v2.1</span>
          <h1 id="auto-space-title">自动化</h1>
        </div>
        <div className="autopilot-heading-actions">
          <button
            type="button"
            className="at-subtle-button"
            onClick={() => setPlaybookOpen((open) => !open)}
          >
            {playbookOpen ? "收起 Playbook" : "Playbook 与定时任务"}
          </button>
          <button
            type="button"
            className="at-subtle-button"
            onClick={() => void load()}
          >
            刷新
          </button>
        </div>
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
        <AutoRuleList
          rules={rules}
          pending={pending}
          saving={saving}
          projects={projects}
          workflowRuns={workflowRuns}
          workflowRunsDegraded={workflowRunsDegraded}
          onOpenRun={onOpenRun}
          onOpenTask={onOpenTask}
          onToggle={(rule) => void toggle(rule)}
          onDryRun={(rule) => void dryRun(rule)}
          onEdit={edit}
        />
        <AutoRuleForm
          projects={projects}
          value={form}
          onChange={(patch) => setForm((current) => ({ ...current, ...patch }))}
          taskOptions={taskOptions}
          selectedTaskMissing={selectedTaskMissing}
          editing={editingId !== null}
          saving={saving}
          onReset={reset}
          onSave={() => void save()}
        />
      </div>
      {playbookOpen ? (
        <PlaybookWorkspace
          projects={projects}
          onNotice={setFeedback}
          onClose={() => setPlaybookOpen(false)}
        />
      ) : null}
    </section>
  );
}

export default memo(AutoWorkspace);
