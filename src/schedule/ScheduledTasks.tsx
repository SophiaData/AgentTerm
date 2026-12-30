import { useCallback, useEffect, useRef, useState } from "react";
import { scheduleLabel } from "./parseSchedule";
import type { ScheduledTask } from "./types";

type Props = {
  onClose: () => void;
  onNotice: (message: string) => void;
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function timeText(value: number): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime())
    ? "时间未知"
    : date.toLocaleString("zh-CN", {
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
        hour12: false,
      });
}

function toolName(id: string): string {
  return id === "claude" ? "Claude Code" : id === "codex" ? "Codex" : "Agy";
}

function taskSchedule(task: ScheduledTask) {
  return (
    task.schedule ??
    (task.intervalMinutes
      ? { kind: "interval" as const, minutes: task.intervalMinutes }
      : null)
  );
}

function shortDigest(value: string) {
  return value ? value.slice(0, 12) : "未知";
}

function RunPlaybookSource({
  source,
}: {
  source: NonNullable<ScheduledTask["runs"][number]["playbook"]>;
}) {
  return (
    <div className="schedule-playbook-provenance">
      <strong>
        {`Playbook ${source.playbookId} · v${source.version} · r${source.revision}`}
      </strong>
      <p>
        参数摘要 {shortDigest(source.parametersSha256)} · 指令摘要{" "}
        {shortDigest(source.promptSha256)}
      </p>
      <details>
        <summary>查看参数与展开指令</summary>
        <pre>{JSON.stringify(source.parameters, null, 2)}</pre>
        <pre>{source.prompt}</pre>
      </details>
    </div>
  );
}

export default function ScheduledTasks({ onClose, onNotice }: Props) {
  const [tasks, setTasks] = useState<ScheduledTask[]>([]);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [runningId, setRunningId] = useState<string | null>(null);
  const loadVersion = useRef(0);

  const load = useCallback(async (errorPrefix = "") => {
    const version = ++loadVersion.current;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const [next, running] = await invoke<[ScheduledTask[], string | null]>(
        "scheduled_tasks_snapshot",
      );
      if (version !== loadVersion.current) return;
      setTasks(next);
      setRunningId(running);
      setError(null);
    } catch (cause) {
      if (version === loadVersion.current)
        setError(`${errorPrefix}${errorText(cause)}`);
    } finally {
      if (version === loadVersion.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      loadVersion.current += 1;
    };
  }, [load]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const refresh = () => void load();
    // Poll faster while a run is in flight so the panel shows progress and the
    // stop action promptly.
    const timer = window.setInterval(refresh, runningId ? 1_500 : 5_000);
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen("scheduled-tasks-changed", () => {
          refresh();
        }),
      )
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // The next open or manual action still reads authoritative backend data.
      });
    return () => {
      disposed = true;
      window.clearInterval(timer);
      unlisten?.();
    };
  }, [load, runningId]);

  const act = async (command: string, args: Record<string, unknown>) => {
    setBusy(true);
    setError(null);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const result = await invoke(command, args);
      if (command === "run_scheduled_task_now")
        onNotice("定时任务已开始运行，可在面板中查看或停止");
      if (command === "cancel_scheduled_task" && result === true)
        onNotice("已请求停止定时任务");
    } catch (cause) {
      setError(`定时任务操作失败：${errorText(cause)}`);
      setBusy(false);
      return;
    }
    try {
      await load("操作已成功，但无法刷新任务列表：");
    } finally {
      setBusy(false);
    }
  };

  return (
    <aside
      className="workspace-records schedule-workspace"
      id="scheduled-tasks"
      aria-label="定时任务"
    >
      <div className="workspace-records-heading">
        <strong>定时任务</strong>
        <button
          type="button"
          className="sidebar-icon-button"
          aria-label="关闭定时任务"
          onClick={onClose}
        >
          ×
        </button>
      </div>

      <div className="schedule-scroll">
        {error ? (
          <p className="schedule-error" role="alert">
            {error}
          </p>
        ) : null}
        {loading ? (
          <div className="schedule-empty" aria-live="polite">
            <span>正在读取 Agent 创建的定时任务…</span>
          </div>
        ) : !tasks.length ? (
          <div className="schedule-empty">
            <strong>还没有定时任务</strong>
            <span>回到会话里直接告诉 Agent 要按时做什么。</span>
          </div>
        ) : (
          <ul className="schedule-list">
            {tasks.map((task) => (
              <li
                key={task.id}
                className={`schedule-card${task.enabled ? " is-enabled" : " is-disabled"}${task.approvalPending ? " is-pending" : ""}`}
              >
                <div className="schedule-card-head">
                  <strong>{task.name}</strong>
                  <span>
                    {task.approvalPending
                      ? "待确认"
                      : task.enabled
                        ? "启用"
                        : "停用"}
                  </span>
                </div>
                <p className="schedule-meta">
                  {scheduleLabel(taskSchedule(task))}
                  <i>·</i>
                  {toolName(task.toolId)}
                  {task.model ? ` · ${task.model}` : ""}
                </p>
                {task.playbook ? (
                  <p className="schedule-playbook">
                    {`Playbook ${task.playbook.playbookId} · v${task.playbook.version} · r${task.playbook.revision}`}
                  </p>
                ) : null}
                <p className="schedule-next">
                  {runningId === task.id
                    ? "正在运行…"
                    : task.enabled
                      ? `下次 ${timeText(task.nextRunAtMs)}`
                      : task.approvalPending
                        ? "确认启用后按计划运行"
                        : `启用后 ${timeText(task.nextRunAtMs)}`}
                </p>
                {task.sourceSessionId ? (
                  <p className="schedule-source">Agent 会话创建</p>
                ) : null}
                <details className="schedule-result">
                  <summary>查看任务指令</summary>
                  <pre>{task.prompt}</pre>
                </details>
                <div className="schedule-actions">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      void act("set_scheduled_task_enabled", {
                        id: task.id,
                        enabled: !task.enabled,
                      })
                    }
                  >
                    {task.approvalPending
                      ? "确认启用"
                      : task.enabled
                        ? "暂停"
                        : "启用"}
                  </button>
                  {runningId === task.id ? (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() =>
                        void act("cancel_scheduled_task", { id: task.id })
                      }
                    >
                      停止运行
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={
                        busy || task.approvalPending || runningId !== null
                      }
                      onClick={() =>
                        void act("run_scheduled_task_now", { id: task.id })
                      }
                    >
                      立即运行
                    </button>
                  )}
                  {deletingId === task.id ? (
                    <>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setDeletingId(null)}
                      >
                        取消
                      </button>
                      <button
                        type="button"
                        className="is-danger"
                        disabled={busy}
                        onClick={() => {
                          setDeletingId(null);
                          void act("remove_scheduled_task", { id: task.id });
                        }}
                      >
                        确认删除
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="is-danger"
                      disabled={busy}
                      onClick={() => setDeletingId(task.id)}
                    >
                      删除
                    </button>
                  )}
                </div>
                {deletingId === task.id ? (
                  <p className="schedule-delete-confirm" role="alert">
                    将永久删除“{task.name}”及其运行历史。
                  </p>
                ) : null}
                {task.runs[0] ? (
                  <details className="schedule-result">
                    <summary>
                      最近 {task.runs[0].status} ·{" "}
                      {timeText(task.runs[0].finishedAtMs)}
                    </summary>
                    {task.runs[0].playbook ? (
                      <RunPlaybookSource source={task.runs[0].playbook} />
                    ) : null}
                    <pre>{task.runs[0].output || "无输出"}</pre>
                  </details>
                ) : (
                  <p className="schedule-no-run">尚无运行记录</p>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>

      <section
        className="schedule-agent-note"
        aria-label="由 Agent 创建定时任务"
      >
        <span>创建入口在会话里</span>
        <strong>“每天 09:00 汇总项目进展”</strong>
        <p>
          Agent 会结合当前项目、CLI 和对话内容创建任务；这里只负责查看和管理。
        </p>
        <button type="button" onClick={onClose}>
          回到会话创建
        </button>
      </section>
    </aside>
  );
}
