import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import AutomationWorkspace, {
  type AutomationAction,
  type AutomationFeedback,
} from "./AutomationWorkspace";
import type { ScheduledTask } from "./schedule/types";

type ScheduleSnapshot = [ScheduledTask[], string | null];
type Props = { onManageSchedules: () => void; visible?: boolean };

function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export default function LocalAutomationWorkspace({
  onManageSchedules,
  visible = true,
}: Props) {
  const [snapshot, setSnapshot] = useState<ScheduleSnapshot | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [feedback, setFeedback] = useState<AutomationFeedback | null>(null);
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  const active = useRef(false);
  const commandPending = useRef(false);
  const reading = useRef(false);
  const readVersion = useRef(0);
  const runningId = snapshot?.[1] ?? null;

  const refresh = useCallback(async () => {
    const version = ++readVersion.current;
    reading.current = true;
    try {
      const next = await invoke<ScheduleSnapshot>("scheduled_tasks_snapshot");
      if (version !== readVersion.current) return;
      setSnapshot(next);
      setLoadError(null);
    } catch (cause) {
      if (version === readVersion.current) setLoadError(errorText(cause));
    } finally {
      if (version === readVersion.current) {
        reading.current = false;
        setLoading(false);
        if (!commandPending.current) setBusy(false);
      }
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    if (!visible) {
      setLoading(true);
      return;
    }
    active.current = true;
    setLoadError(null);
    void refresh();
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const onChange = () => {
      if (!disposed && !commandPending.current) void refresh();
    };
    void listen("scheduled-tasks-changed", onChange)
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // The timer still reconciles native changes when event delivery is unavailable.
      });
    return () => {
      disposed = true;
      active.current = false;
      reading.current = false;
      readVersion.current += 1;
      unlisten?.();
    };
  }, [refresh, visible]);

  useEffect(() => {
    if (!visible) return;
    // Match the schedule manager's cadence. Only Rust starts scheduled runs.
    const timer = window.setInterval(
      () => {
        if (!commandPending.current && !reading.current) void refresh();
      },
      runningId === null ? 5_000 : 1_500,
    );
    return () => window.clearInterval(timer);
  }, [refresh, runningId, visible]);

  async function act(task: ScheduledTask, action: AutomationAction) {
    if (
      !active.current ||
      loading ||
      busy ||
      commandPending.current ||
      !snapshot ||
      loadError !== null
    )
      return;
    commandPending.current = true;
    readVersion.current += 1;
    setBusy(true);
    setFeedback(null);
    const id = task.id;
    try {
      let response: string;
      switch (action) {
        case "enable":
        case "pause":
          await invoke("set_scheduled_task_enabled", {
            id,
            enabled: action === "enable",
          });
          response = action === "enable" ? "已启用调度" : "已暂停调度";
          break;
        case "run":
          await invoke("run_scheduled_task_now", { id });
          response = "已提交运行请求";
          break;
        case "stop": {
          const accepted = await invoke<boolean>("cancel_scheduled_task", {
            id,
          });
          response = accepted ? "已请求停止" : "当前已无此运行";
          break;
        }
        case "remove":
          await invoke("remove_scheduled_task", { id });
          response = "已删除";
          break;
      }
      if (mounted.current)
        setFeedback({ kind: "notice", text: `“${task.name}”${response}` });
    } catch (cause) {
      if (mounted.current)
        setFeedback({
          kind: "error",
          text: `“${task.name}”操作失败：${errorText(cause)}`,
        });
    } finally {
      commandPending.current = false;
      if (active.current) await refresh();
      else if (mounted.current) setBusy(false);
    }
  }

  return (
    <AutomationWorkspace
      visible={visible}
      tasks={snapshot?.[0] ?? []}
      runningId={runningId}
      loading={loading}
      loadError={loadError}
      feedback={feedback}
      busy={busy}
      onAction={act}
      onRetry={() => {
        setLoading(true);
        setLoadError(null);
        void refresh();
      }}
      onManageSchedules={onManageSchedules}
    />
  );
}
