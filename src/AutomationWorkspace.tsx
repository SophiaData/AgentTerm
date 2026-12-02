import { useState } from "react";
import { scheduleLabel } from "./schedule/parseSchedule";
import type { ScheduledRun, ScheduledTask } from "./schedule/types";
import "./AutomationWorkspace.css";

type ScheduleState = "enabled" | "paused" | "pending";
type StatusFilter = ScheduleState | "all" | "running";
type Filter = { status: StatusFilter } | { project: string };

export type AutomationAction = "enable" | "pause" | "run" | "stop" | "remove";
export type AutomationFeedback = { kind: "notice" | "error"; text: string };

type Actions = {
  busy: boolean;
  onAction: (task: ScheduledTask, action: AutomationAction) => void;
};

type Props = Actions & {
  visible?: boolean;
  tasks: ScheduledTask[];
  runningId: string | null;
  loading: boolean;
  loadError: string | null;
  feedback: AutomationFeedback | null;
  onRetry: () => void;
  onManageSchedules: () => void;
};

const labels = {
  all: "全部",
  running: "运行中",
  enabled: "已启用",
  paused: "已暂停",
  pending: "待审批",
} satisfies Record<StatusFilter, string>;

const statusFilters: StatusFilter[] = [
  "all",
  "running",
  "enabled",
  "paused",
  "pending",
];

function scheduleState(task: ScheduledTask): ScheduleState {
  if (task.approvalPending) return "pending";
  return task.enabled ? "enabled" : "paused";
}

function matchesStatus(
  task: ScheduledTask,
  status: StatusFilter,
  runningId: string | null,
) {
  if (status === "all") return true;
  if (status === "running") return task.id === runningId;
  return scheduleState(task) === status;
}

function triggerLabel(task: ScheduledTask): string {
  return scheduleLabel(
    task.schedule ??
      (task.intervalMinutes
        ? { kind: "interval", minutes: task.intervalMinutes }
        : null),
  );
}

const timeFormat = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});

function Timestamp({ ms }: { ms: number }) {
  const date = new Date(ms);
  if (!(ms > 0) || !Number.isFinite(date.getTime())) return <>时间未知</>;
  return <time dateTime={date.toISOString()}>{timeFormat.format(date)}</time>;
}

function Status({ value }: { value: ScheduleState | "running" }) {
  return (
    <span className={`automation-status automation-status-${value}`}>
      <span className="automation-dot" aria-hidden="true" />
      {labels[value]}
    </span>
  );
}

function Outcome({ run }: { run: ScheduledRun }) {
  return (
    <span className="automation-outcome" data-status={run.status}>
      {run.status || "结果未知"}
    </span>
  );
}

function RunLog({ runs }: { runs: ScheduledRun[] }) {
  return (
    <section className="automation-logs" aria-label="运行日志">
      <h4>运行日志</h4>
      {runs.length === 0 ? (
        <p>暂无运行记录</p>
      ) : (
        runs.map((run, index) => (
          <details key={`${run.startedAtMs}-${run.finishedAtMs}-${index}`}>
            <summary>
              <Timestamp ms={run.finishedAtMs} /> · <Outcome run={run} />
            </summary>
            <dl className="automation-detail-list">
              <div>
                <dt>开始</dt>
                <dd>
                  <Timestamp ms={run.startedAtMs} />
                </dd>
              </div>
              <div>
                <dt>结束</dt>
                <dd>
                  <Timestamp ms={run.finishedAtMs} />
                </dd>
              </div>
              <div>
                <dt>退出码</dt>
                <dd>{run.exitCode ?? "未记录"}</dd>
              </div>
            </dl>
            <pre>{run.output || "无输出"}</pre>
          </details>
        ))
      )}
    </section>
  );
}

function TaskDetail({
  task,
  runningId,
  busy,
  onAction,
}: Actions & {
  task: ScheduledTask;
  runningId: string | null;
}) {
  const [confirmDelete, setConfirmDelete] = useState(false);
  const state = scheduleState(task);
  const running = runningId === task.id;
  const lastRun = task.runs[0];

  return (
    <>
      <h2>{task.name}</h2>
      <dl className="automation-detail-list">
        <div>
          <dt>项目</dt>
          <dd>{task.projectPath}</dd>
        </div>
        <div>
          <dt>执行工具</dt>
          <dd>{[task.toolId, task.model].filter(Boolean).join(" · ")}</dd>
        </div>
        <div>
          <dt>触发方式</dt>
          <dd>{triggerLabel(task)}</dd>
        </div>
        <div>
          <dt>调度状态</dt>
          <dd>
            <Status value={state} />
          </dd>
        </div>
        {running && (
          <div>
            <dt>本次执行</dt>
            <dd>
              <Status value="running" />
            </dd>
          </div>
        )}
        <div>
          <dt>下次运行</dt>
          <dd>
            {state === "enabled" ? (
              <Timestamp ms={task.nextRunAtMs} />
            ) : (
              "未排期"
            )}
          </dd>
        </div>
        <div>
          <dt>最近回执</dt>
          <dd>
            {lastRun ? (
              <>
                <Outcome run={lastRun} /> ·{" "}
                <Timestamp ms={lastRun.finishedAtMs} />
              </>
            ) : (
              "暂无回执"
            )}
          </dd>
        </div>
      </dl>
      <details className="automation-instruction" open={state === "pending"}>
        <summary>任务指令</summary>
        <pre>{task.prompt}</pre>
      </details>
      <div className="automation-actions">
        {state === "enabled" ? (
          <button
            type="button"
            className="automation-action"
            disabled={busy}
            onClick={() => onAction(task, "pause")}
          >
            暂停
          </button>
        ) : (
          <button
            type="button"
            className="automation-action"
            disabled={busy}
            onClick={() => onAction(task, "enable")}
          >
            {state === "pending" ? "确认启用" : "启用"}
          </button>
        )}
        {running ? (
          <button
            type="button"
            className="automation-action"
            disabled={busy}
            onClick={() => onAction(task, "stop")}
          >
            停止运行
          </button>
        ) : (
          <button
            type="button"
            className="automation-action"
            disabled={busy || state === "pending" || runningId !== null}
            onClick={() => onAction(task, "run")}
          >
            立即运行
          </button>
        )}
        {!confirmDelete && (
          <button
            type="button"
            className="automation-action automation-action-danger"
            disabled={busy || running}
            onClick={() => setConfirmDelete(true)}
          >
            删除
          </button>
        )}
      </div>
      {confirmDelete && (
        <div className="automation-confirm">
          <p role="alert">将永久删除“{task.name}”及其运行历史。</p>
          <button
            type="button"
            className="automation-action"
            disabled={busy}
            onClick={() => setConfirmDelete(false)}
          >
            取消
          </button>
          <button
            type="button"
            className="automation-action automation-action-danger"
            disabled={busy || running}
            onClick={() => {
              setConfirmDelete(false);
              onAction(task, "remove");
            }}
          >
            确认删除
          </button>
        </div>
      )}
      <RunLog runs={task.runs} />
    </>
  );
}

export default function AutomationWorkspace({
  tasks,
  runningId,
  loading,
  loadError,
  feedback,
  busy,
  onAction,
  onRetry,
  onManageSchedules,
  visible = true,
}: Props) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>({ status: "all" });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const ready = !loading && loadError === null;
  const projectCounts = new Map<string, number>();
  const visibleGroups = new Map<string, ScheduledTask[]>();
  const needle = query.trim().toLowerCase();

  for (const task of tasks) {
    projectCounts.set(
      task.projectPath,
      (projectCounts.get(task.projectPath) ?? 0) + 1,
    );
    const matchesFilter =
      "status" in filter
        ? matchesStatus(task, filter.status, runningId)
        : task.projectPath === filter.project;
    const matchesQuery = [task.name, task.projectPath, triggerLabel(task)].some(
      (text) => text.toLowerCase().includes(needle),
    );
    if (matchesFilter && matchesQuery) {
      const items = visibleGroups.get(task.projectPath);
      if (items) items.push(task);
      else visibleGroups.set(task.projectPath, [task]);
    }
  }

  const selected = [...visibleGroups.values()]
    .flat()
    .find((task) => task.id === selectedId);

  return (
    <section
      hidden={!visible}
      className="automation-workspace"
      aria-label="自动化工作区"
    >
      <aside className="automation-sidebar" aria-label="自动化导航">
        <section aria-label="按状态筛选">
          <h2>状态</h2>
          {statusFilters.map((status) => (
            <button
              type="button"
              key={status}
              className="automation-nav-item"
              aria-pressed={"status" in filter && filter.status === status}
              onClick={() => setFilter({ status })}
            >
              {labels[status]}
              {ready && (
                <strong>
                  {
                    tasks.filter((task) =>
                      matchesStatus(task, status, runningId),
                    ).length
                  }
                </strong>
              )}
            </button>
          ))}
        </section>
        {ready && projectCounts.size > 0 && (
          <section aria-label="按项目筛选">
            <h2>项目</h2>
            {[...projectCounts].map(([project, count]) => (
              <button
                type="button"
                key={project}
                className="automation-nav-item"
                aria-pressed={"project" in filter && filter.project === project}
                onClick={() => setFilter({ project })}
              >
                <span>{project}</span>
                <strong>{count}</strong>
              </button>
            ))}
          </section>
        )}
      </aside>

      <div className="automation-main">
        <header className="automation-header">
          <h1>自动化</h1>
          <button
            type="button"
            className="automation-action"
            onClick={onManageSchedules}
          >
            管理定时任务
          </button>
        </header>
        <div className="automation-toolbar">
          <label className="automation-search">
            <span className="automation-sr">搜索自动化</span>
            <input
              type="search"
              value={query}
              placeholder="搜索名称、项目或触发方式"
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
        </div>

        {feedback && (
          <p
            className={
              feedback.kind === "error"
                ? "automation-error"
                : "automation-state"
            }
            role={feedback.kind === "error" ? "alert" : "status"}
          >
            {feedback.text}
          </p>
        )}
        {loading && (
          <p className="automation-state" role="status">
            正在读取自动化记录…
          </p>
        )}
        {loadError !== null && (
          <div className="automation-error" role="alert">
            <strong>自动化记录读取失败</strong>
            <p>{loadError}</p>
            <button
              type="button"
              className="automation-action"
              onClick={onRetry}
            >
              重新加载
            </button>
          </div>
        )}

        {ready &&
          (visibleGroups.size === 0 ? (
            <p className="automation-empty">
              {tasks.length === 0 ? "还没有自动化任务" : "没有匹配的自动化"}
            </p>
          ) : (
            <div className="automation-content">
              <div className="automation-list-col">
                {[...visibleGroups].map(([project, items]) => (
                  <section key={project} className="automation-group">
                    <h2 className="automation-group-heading">{project}</h2>
                    <ul
                      className="automation-list"
                      aria-label={`${project} 自动化列表`}
                    >
                      {items.map((task) => (
                        <li key={task.id}>
                          <button
                            type="button"
                            className="automation-list-item"
                            aria-pressed={task.id === selectedId}
                            onClick={() => setSelectedId(task.id)}
                          >
                            <span className="automation-list-primary">
                              <span className="automation-name">
                                {task.name}
                              </span>
                              <small>{triggerLabel(task)}</small>
                            </span>
                            <span className="automation-list-meta">
                              <Status value={scheduleState(task)} />
                              {runningId === task.id && (
                                <Status value="running" />
                              )}
                              {task.runs[0] && (
                                <small>
                                  上次 <Outcome run={task.runs[0]} />
                                </small>
                              )}
                            </span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  </section>
                ))}
              </div>
              <aside className="automation-detail" aria-label="详情">
                {selected ? (
                  <TaskDetail
                    key={selected.id}
                    task={selected}
                    runningId={runningId}
                    busy={busy}
                    onAction={onAction}
                  />
                ) : (
                  <p className="automation-detail-empty">选择自动化查看详情</p>
                )}
              </aside>
            </div>
          ))}
      </div>
    </section>
  );
}
