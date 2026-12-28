import { useEffect, useMemo, useState } from "react";
import type { Project } from "./projects/types";
import { scheduleLabel } from "./schedule/parseSchedule";
import type { WorkflowRun } from "./board/botCommsTypes";
import {
  AUTOPILOT_RUN_LOOKUP_LIMIT,
  summarizeLastRun,
  type Rule,
  type RulePending,
} from "./useAutopilotRules";

function timeLabel(value: number): string {
  if (!Number.isFinite(value) || value <= 0 || value >= Number.MAX_SAFE_INTEGER)
    return "未安排";
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

export default function AutoRuleList({
  rules,
  pending,
  saving,
  projects,
  workflowRuns,
  workflowRunsDegraded,
  onOpenRun,
  onOpenTask,
  onToggle,
  onDryRun,
  onEdit,
}: {
  rules: Rule[];
  pending: Record<string, RulePending>;
  saving: boolean;
  projects: Project[];
  workflowRuns: WorkflowRun[];
  workflowRunsDegraded: boolean;
  onOpenRun?: (runId: string) => void;
  onOpenTask?: (taskId: string) => void;
  onToggle: (rule: Rule) => void;
  onDryRun: (rule: Rule) => void;
  onEdit: (rule: Rule) => void;
}) {
  const [projectFilter, setProjectFilter] = useState("");
  const projectOptions = useMemo(() => {
    const options = new Map(
      projects.map((project) => [project.id, project.name]),
    );
    for (const rule of rules) {
      if (!options.has(rule.projectId))
        options.set(rule.projectId, rule.projectId);
    }
    return Array.from(options, ([id, name]) => ({ id, name }));
  }, [projects, rules]);
  const effectiveFilter = projectOptions.some(
    (project) => project.id === projectFilter,
  )
    ? projectFilter
    : "";
  useEffect(() => {
    // The selected project disappeared (removed or reloaded with a new rule
    // list): clear the stale selection so it cannot silently re-apply if that
    // project shows up again later.
    if (effectiveFilter === "" && projectFilter !== "") setProjectFilter("");
  }, [effectiveFilter, projectFilter]);
  const visibleRules = effectiveFilter
    ? rules.filter((rule) => rule.projectId === effectiveFilter)
    : rules;
  return (
    <section className="autopilot-card" aria-label="Autopilot 规则列表">
      <div className="autopilot-card-heading">
        <h2>规则台</h2>
        <span>
          {effectiveFilter
            ? `${visibleRules.length}/${rules.length} 条`
            : `${rules.length}/50`}
        </span>
      </div>
      <div className="autopilot-rule-filters">
        <label className="autopilot-field">
          <span>按项目筛选</span>
          <select
            value={effectiveFilter}
            onChange={(event) => setProjectFilter(event.target.value)}
          >
            <option value="">全部项目</option>
            {projectOptions.map((project) => (
              <option key={project.id} value={project.id}>
                {project.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      {workflowRunsDegraded ? (
        <p className="autopilot-rule-degraded">
          Workflow 运行超过 {AUTOPILOT_RUN_LOOKUP_LIMIT} 条，仅最近{" "}
          {AUTOPILOT_RUN_LOOKUP_LIMIT}{" "}
          条用于最近一次运行摘要；其余规则降级为调度记录。
        </p>
      ) : null}
      {rules.length === 0 ? (
        <div className="at-empty-state">
          <strong>还没有受控规则</strong>
          <p>创建后规则默认关闭，启用前请检查项目、预算与提示词。</p>
        </div>
      ) : visibleRules.length === 0 ? (
        <div className="at-empty-state">
          <strong>没有符合筛选条件的规则</strong>
          <p>切换到「全部项目」查看其它项目的规则。</p>
        </div>
      ) : (
        <ul className="autopilot-rule-list">
          {visibleRules.map((rule) => {
            const rulePending = pending[rule.id];
            const rowBusy = Boolean(rulePending) || saving;
            const summary = summarizeLastRun(
              rule,
              workflowRuns,
              workflowRunsDegraded,
            );
            return (
              <li key={rule.id} className="autopilot-rule">
                <div>
                  <strong>{rule.name}</strong>
                  <span>
                    {rule.enabled ? "已启用" : "已停用"} ·{" "}
                    {scheduleLabel(rule.schedule)}
                    {rule.schedule.kind === "gitEvent"
                      ? rule.nextRunAtMs > Number.MAX_SAFE_INTEGER
                        ? " · 等待 HEAD 变化"
                        : " · 事件待派发"
                      : " · 下次 " + timeLabel(rule.nextRunAtMs)}
                  </span>
                  {rule.gitHead ? (
                    <span>已观察 HEAD {rule.gitHead.slice(0, 12)}</span>
                  ) : null}
                  {rule.gitEventError ? (
                    <span role="alert">{rule.gitEventError}</span>
                  ) : null}
                  <span
                    className="autopilot-rule-last-run"
                    data-run-source={summary?.source ?? "none"}
                  >
                    <span className="autopilot-last-run-summary">
                      {summary
                        ? `最近一次运行：${summary.statusLabel} · ${summary.durationLabel === "进行中" || summary.durationLabel === "耗时未知" ? summary.durationLabel : `耗时 ${summary.durationLabel}`}`
                        : "最近一次运行：尚未运行"}
                    </span>
                    {summary?.degraded ? (
                      <span className="autopilot-rule-degraded-note">
                        {summary.source === "scheduled"
                          ? `（Workflow 运行超过 ${AUTOPILOT_RUN_LOOKUP_LIMIT} 条，已降级为调度记录）`
                          : `（Workflow 运行超过 ${AUTOPILOT_RUN_LOOKUP_LIMIT} 条，超出查找窗口）`}
                      </span>
                    ) : null}
                    {" · "}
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
                      {rule.lastIdempotencyKey && rule.lastRunId ? " · " : null}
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
                    onClick={() => onToggle(rule)}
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
                    onClick={() => onDryRun(rule)}
                  >
                    {rulePending === "dry-run" ? "预检中…" : "Dry-Run"}
                  </button>
                  <button
                    type="button"
                    className="at-subtle-button"
                    aria-label={`编辑规则：${rule.name}`}
                    disabled={rowBusy}
                    onClick={() => onEdit(rule)}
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
  );
}
