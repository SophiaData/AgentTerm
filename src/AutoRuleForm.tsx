import type { Project } from "./projects/types";
import type { BoardTaskOption } from "./useAutopilotRules";
import type { ScheduleSpec } from "./schedule/types";

export type RuleFormValues = {
  name: string;
  projectId: string;
  taskId: string;
  scheduleKind: ScheduleSpec["kind"];
  minutesInput: string;
  dailyTime: string;
  cronExpression: string;
  prompt: string;
  maxLoopsInput: string;
  maxWallSecsInput: string;
};

export const EMPTY_RULE_FORM: RuleFormValues = {
  name: "",
  projectId: "",
  taskId: "",
  scheduleKind: "interval",
  minutesInput: "30",
  dailyTime: "09:00",
  cronExpression: "0 9 * * *",
  prompt: "",
  maxLoopsInput: "3",
  maxWallSecsInput: "1800",
};

export default function AutoRuleForm({
  projects,
  value,
  onChange,
  taskOptions,
  selectedTaskMissing,
  editing,
  saving,
  onReset,
  onSave,
}: {
  projects: Project[];
  value: RuleFormValues;
  onChange: (patch: Partial<RuleFormValues>) => void;
  taskOptions: BoardTaskOption[];
  selectedTaskMissing: boolean;
  editing: boolean;
  saving: boolean;
  onReset: () => void;
  onSave: () => void;
}) {
  return (
    <section className="autopilot-card" aria-label="Autopilot 规则表单">
      <div className="autopilot-card-heading">
        <h2>{editing ? "编辑规则" : "新建规则"}</h2>
        {editing ? (
          <button
            type="button"
            className="at-subtle-button"
            disabled={saving}
            onClick={onReset}
          >
            取消
          </button>
        ) : null}
      </div>
      <label className="autopilot-field">
        <span>名称</span>
        <input
          value={value.name}
          onChange={(event) => onChange({ name: event.target.value })}
          placeholder="例如：每日检查"
        />
      </label>
      <label className="autopilot-field">
        <span>项目</span>
        <select
          value={value.projectId}
          onChange={(event) =>
            onChange({ projectId: event.target.value, taskId: "" })
          }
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
          value={value.taskId}
          onChange={(event) => onChange({ taskId: event.target.value })}
        >
          <option value="">
            {value.scheduleKind === "gitEvent"
              ? "请选择任务"
              : "自动选择唯一候选"}
          </option>
          {selectedTaskMissing ? (
            <option value={value.taskId}>{value.taskId}（当前绑定）</option>
          ) : null}
          {taskOptions.map((task) => (
            <option key={task.id} value={task.id}>
              {task.title} · {task.id}（{task.status}）
            </option>
          ))}
        </select>
      </label>
      <label className="autopilot-field">
        <span>触发方式</span>
        <select
          value={value.scheduleKind}
          onChange={(event) =>
            onChange({
              scheduleKind: event.target
                .value as RuleFormValues["scheduleKind"],
            })
          }
        >
          <option value="interval">固定间隔</option>
          <option value="daily">每日定时</option>
          <option value="cron">Cron</option>
          <option value="gitEvent">Git HEAD 变化</option>
        </select>
      </label>
      {value.scheduleKind === "interval" ? (
        <label className="autopilot-field">
          <span>间隔（分钟）</span>
          <input
            type="number"
            min={1}
            max={10080}
            step={1}
            inputMode="numeric"
            value={value.minutesInput}
            onChange={(event) => onChange({ minutesInput: event.target.value })}
          />
        </label>
      ) : null}
      {value.scheduleKind === "daily" ? (
        <label className="autopilot-field">
          <span>每日时间</span>
          <input
            type="time"
            value={value.dailyTime}
            onChange={(event) => onChange({ dailyTime: event.target.value })}
          />
        </label>
      ) : null}
      {value.scheduleKind === "cron" ? (
        <label className="autopilot-field">
          <span>Cron 表达式</span>
          <input
            value={value.cronExpression}
            onChange={(event) =>
              onChange({ cronExpression: event.target.value })
            }
          />
        </label>
      ) : null}
      {value.scheduleKind === "gitEvent" ? (
        <p className="autopilot-safety-note">
          启用时记录仓库当前 HEAD。后续观察到 HEAD
          变化才触发任务。保存修改后须重新启用。
        </p>
      ) : null}
      <label className="autopilot-field">
        <span>目标提示词</span>
        <textarea
          value={value.prompt}
          onChange={(event) => onChange({ prompt: event.target.value })}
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
            value={value.maxLoopsInput}
            onChange={(event) =>
              onChange({ maxLoopsInput: event.target.value })
            }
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
            value={value.maxWallSecsInput}
            onChange={(event) =>
              onChange({ maxWallSecsInput: event.target.value })
            }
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
        disabled={
          saving ||
          !value.name.trim() ||
          !value.projectId ||
          !value.prompt.trim()
        }
        onClick={onSave}
      >
        {saving ? "保存中…" : editing ? "保存规则" : "创建规则"}
      </button>
    </section>
  );
}
