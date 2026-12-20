import { useState, type FormEvent } from "react";
import type { Project } from "./projects/types";
import { planProblem, selectedProject, type PlanInput } from "./workbenchState";

export function PlanForm({
  projects,
  busy,
  projectBusy,
  activeProject,
  draft,
  onDraftChange,
  onAddProject,
  onSubmit,
}: {
  projects: Project[];
  busy: boolean;
  projectBusy: boolean;
  activeProject?: string;
  draft: PlanInput;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onSubmit: (input: PlanInput) => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const projectId = selectedProject(draft, projects, activeProject);
  function change(field: keyof PlanInput, value: string) {
    setProblem(null);
    onDraftChange({ ...draft, [field]: value });
  }
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const input = {
      ...draft,
      projectId,
      goal: draft.goal.trim(),
      owner: draft.owner.trim(),
      scope: draft.scope.trim(),
      outputDir: draft.outputDir.trim(),
    };
    const issue = planProblem(input);
    if (issue) {
      setProblem(issue);
      return;
    }
    onSubmit(input);
  }
  return (
    <div className="plan-layout">
      <form className="task-form" onSubmit={submit}>
        <div>
          <p className="eyebrow">{activeProject ? "继续整理" : "新任务"}</p>
          <h2>{activeProject ? "补全任务计划" : "安排下一项工作"}</h2>
          <p className="tool-detail">写清目标和范围，让计划与交付放在一起。</p>
        </div>
        <div className="project-picker">
          <label>
            所属项目
            <select
              name="project"
              value={projectId}
              onChange={(event) => change("projectId", event.target.value)}
              disabled={busy || projectBusy || !!activeProject}
              required
            >
              <option value="">
                {projects.length === 0 ? "先添加一个本地项目" : "请选择项目"}
              </option>
              {activeProject &&
                !projects.some((project) => project.id === activeProject) && (
                  <option value={activeProject}>{activeProject}</option>
                )}
              {projects.map((project) => (
                <option value={project.id} key={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            className="ghost-button"
            disabled={busy || projectBusy}
            onClick={onAddProject}
          >
            {projectBusy ? "正在读取…" : "添加项目"}
          </button>
        </div>
        <label>
          任务目标
          <textarea
            name="goal"
            value={draft.goal}
            onChange={(event) => change("goal", event.target.value)}
            placeholder="例如：定位昨天订单数据减少的原因，输出核对报告"
            required
            maxLength={4000}
            disabled={busy}
            rows={3}
          />
        </label>
        <label>
          工作范围
          <textarea
            name="scope"
            value={draft.scope}
            onChange={(event) => change("scope", event.target.value)}
            placeholder="说明需要处理的文件、对象和边界，例如：只分析本地 SQL 与日志"
            required
            maxLength={2000}
            disabled={busy}
            rows={2}
          />
        </label>
        <details className="plan-options">
          <summary>负责人和交付目录</summary>
          <div className="form-options-grid">
            <label>
              负责人
              <input
                name="owner"
                value={draft.owner}
                onChange={(event) => change("owner", event.target.value)}
                maxLength={60}
                disabled={busy}
              />
            </label>
            <label>
              交付目录
              <input
                name="output"
                value={draft.outputDir}
                onChange={(event) => change("outputDir", event.target.value)}
                disabled={busy}
                aria-describedby="output-hint"
              />
            </label>
          </div>
          <small id="output-hint">
            默认使用项目目录（.）。也可填写项目内已有的相对目录。
          </small>
        </details>
        {problem && (
          <p className="form-error" role="alert">
            {problem}
          </p>
        )}
        <div className="form-submit">
          <button
            className="primary-button"
            disabled={busy || projectBusy || projects.length === 0}
          >
            {busy ? "正在处理…" : "保存任务计划"}
          </button>
          <span>暂存内容在切换页面后保留，关闭应用后不保留。</span>
        </div>
      </form>
      <aside className="plan-guide" aria-label="任务流程说明">
        <p className="eyebrow">从计划到交付</p>
        <ol>
          <li>
            <strong>明确要做什么</strong>
            <p>选择项目，写下目标和允许处理的范围。</p>
          </li>
          <li>
            <strong>围绕同一任务推进</strong>
            <p>记录执行与验收过程，始终保留当前任务。</p>
          </li>
          <li>
            <strong>核对交付内容</strong>
            <p>查看文件和版本，确认结果是否符合预期。</p>
          </li>
        </ol>
        <div className="availability-note">
          <strong>当前可用</strong>
          <p>计划保存、文件版本和未执行任务的恢复。自动执行入口尚未开放。</p>
        </div>
      </aside>
    </div>
  );
}
