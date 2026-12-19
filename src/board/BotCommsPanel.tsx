import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { BoardSnapshot } from "./types";

function formatTime(value: number): string {
  if (!value) return "时间未知";
  return new Date(value).toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export default function BotCommsPanel() {
  const [snapshot, setSnapshot] = useState<BoardSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSnapshot(await invoke<BoardSnapshot>("board_snapshot"));
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const events = snapshot?.taskEvents.slice(-20).reverse() ?? [];
  const titles = new Map(
    snapshot?.tasks.map((task) => [task.id, task.title]) ?? [],
  );

  return (
    <section className="at-bot-comms" aria-label="Bot 通信审计">
      <div className="at-comms-heading">
        <div>
          <span className="at-kicker">Bot Comms</span>
          <strong>最近通信审计</strong>
        </div>
        <button
          type="button"
          className="at-icon-button"
          aria-label="刷新 Bot 通信审计"
          disabled={loading}
          onClick={() => void load()}
        >
          ↻
        </button>
      </div>
      {error ? (
        <div className="at-inline-error" role="alert">
          {error}
        </div>
      ) : null}
      {!loading && !error && events.length === 0 ? (
        <div className="at-compact-empty">
          <strong>暂无 Bot 通信记录</strong>
          <span>Board 任务开始流转后，事件会按时间倒序显示。</span>
        </div>
      ) : null}
      {events.length ? (
        <ol className="at-comms-list">
          {events.map((event, index) => (
            <li key={`${event.id ?? "event"}-${event.createdAt}-${index}`}>
              <div>
                <strong>{titles.get(event.taskId) ?? event.taskId}</strong>
                <time dateTime={new Date(event.createdAt).toISOString()}>
                  {formatTime(event.createdAt)}
                </time>
              </div>
              <span>{event.kind}</span>
              <p>{event.payload}</p>
            </li>
          ))}
        </ol>
      ) : null}
    </section>
  );
}
