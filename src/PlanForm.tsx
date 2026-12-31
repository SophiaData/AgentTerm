import { useState, type FormEvent } from "react";
import type { Project } from "./projects/types";
import {
  planProblem,
  selectedProject,
  type PlanInput,
  type TeambitionPlanSource,
} from "./workbenchState";

export function PlanForm({
  projects,
  busy,
  projectBusy,
  activeProject,
  source,
  blocker,
  draft,
  submitLabel,
  onDraftChange,
  onAddProject,
  onCancelSource,
  onSubmit,
}: {
  projects: Project[];
  busy: boolean;
  projectBusy: boolean;
  activeProject?: string;
  source?: TeambitionPlanSource | null;
  blocker?: string | null;
  draft: PlanInput;
  submitLabel?: string;
  onDraftChange: (input: PlanInput) => void;
  onAddProject: () => void;
  onCancelSource?: () => void;
  onSubmit: (input: PlanInput) => void;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const projectId =
    source?.projectId ?? selectedProject(draft, projects, activeProject);
  const actionLabel =
    submitLabel ?? (source ? "确认并预留排障计划" : "保存任务计划");
  function change(field: keyof PlanInput, value: string) {
    setProblem(null);
    setConfirmed(false);
    onDraftChange({ ...draft, [field]: value });
  }
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (blocker) {
      setProblem(blocker);
      return;
    }
    if (source && !confirmed) {
      setProblem("请先确认负责人、工作范围和已有交付目录。");
      return;
    }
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
  const ownerAndOutput = (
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
  );
  return (
    <div
      className="plan-layout"
      id={source ? "teambition-plan-form" : undefined}
    >
      <form className="task-form" onSubmit={submit}>
        <div>
          <p className="eyebrow">
            {source ? "来源任务排障" : activeProject ? "继续整理" : "新任务"}
          </p>
          <h2>
            {source
              ? "确认本地排障计划"
              : activeProject
                ? "补全任务计划"
                : "安排下一项工作"}
          </h2>
          <p className="tool-detail">
            {source
              ? "来源标题与原文仅作为只读资料，请自行确认本地目标、范围和交付边界。"
              : "写清目标和范围，让计划与交付放在一起。"}
          </p>
        </div>
        {source ? (
          <section className="task-section" aria-label="来源任务资料">
            <div className="board-section-heading">
              <h4>来源任务资料（只读）</h4>
              <span>{source.sourceSystem}</span>
            </div>
            <dl className="task-facts">
              <dt>看板任务</dt>
              <dd className="task-id">{source.boardTaskId}</dd>
              <dt>来源身份</dt>
              <dd className="task-id">
                {`${source.sourceOrganizationId}/${source.sourceProjectId}/${source.sourceTaskId}`}
              </dd>
              <dt>原标题</dt>
              <dd>{source.title}</dd>
            </dl>
            {source.description ? (
              <pre className="board-detail-source">{source.description}</pre>
            ) : (
              <p className="tool-detail">来源任务无备注原文。</p>
            )}
            <p className="tool-detail">
              来源资料不会自动作为执行指令、外部授权或写回依据。
            </p>
          </section>
        ) : null}
        <div className="project-picker">
          <label>
            所属项目
            <select
              name="project"
              value={projectId}
              onChange={(event) => change("projectId", event.target.value)}
              disabled={busy || projectBusy || !!activeProject || !!source}
              required
            >
              <option value="">
                {projects.length === 0 ? "先添加一个本地项目" : "请选择项目"}
              </option>
              {activeProject &&
                !projects.some((project) => project.id === activeProject) && (
                  <option value={activeProject}>{activeProject}</option>
                )}
              {source &&
                !projects.some(
                  (project) => project.id === source.projectId,
                ) && (
                  <option value={source.projectId}>{source.projectId}</option>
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
            disabled={busy || projectBusy || !!source}
            onClick={onAddProject}
          >
            {projectBusy ? "正在读取…" : "添加项目"}
          </button>
        </div>
        <label>
          {source ? "本地任务目标（可修改）" : "任务目标"}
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
        {source ? (
          <div className="plan-options">
            <p className="eyebrow">本地人工确认</p>
            {ownerAndOutput}
            <label>
              <input
                type="checkbox"
                checked={confirmed}
                onChange={(event) => setConfirmed(event.target.checked)}
                disabled={busy}
                required
              />
              我已确认负责人、工作范围和已有交付目录，并同意只创建本地预留
            </label>
          </div>
        ) : (
          <details className="plan-options">
            <summary>负责人和交付目录</summary>
            {ownerAndOutput}
          </details>
        )}
        {!source ? (
          <small id="output-hint">
            默认使用项目目录（.）。也可填写项目内已有的相对目录。
          </small>
        ) : (
          <small id="output-hint">
            交付目录必须已经存在于来源项目内；工作范围仅填写本次允许处理的边界。
          </small>
        )}
        {(blocker || problem) && (
          <p className="form-error" role="alert">
            {blocker ?? problem}
          </p>
        )}
        <div className="form-submit">
          <button
            className="primary-button"
            disabled={
              busy ||
              projectBusy ||
              projects.length === 0 ||
              Boolean(blocker) ||
              Boolean(source && !confirmed)
            }
          >
            {busy ? "正在处理…" : actionLabel}
          </button>
          {source && onCancelSource ? (
            <button
              type="button"
              className="ghost-button"
              disabled={busy}
              onClick={onCancelSource}
            >
              取消来源计划
            </button>
          ) : null}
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
