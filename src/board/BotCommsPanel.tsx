import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  BOT_COMM_EDGE_LABELS,
  type BotComm,
  type BotCommsAppendedEvent,
  type BotCommsSnapshot,
} from "./botCommsTypes";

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
  const [snapshot, setSnapshot] = useState<BotCommsSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const next = await invoke<BotCommsSnapshot>("bot_comms_list", {
        query: { limit: 200 },
      });
      setSnapshot((current) =>
        current && next.revision < current.revision ? current : next,
      );
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    void listen<BotCommsAppendedEvent>("bot_comms:appended", (event) => {
      if (disposed) return;
      if (event.payload.resync) {
        void load();
        return;
      }
      const comm = event.payload.comm;
      if (!comm) return;
      setSnapshot((current) => {
        if (!current) return current;
        if (current.comms.some((item) => item.commId === comm.commId)) {
          return {
            ...current,
            revision: Math.max(
              current.revision,
              event.payload.revision ?? current.revision,
            ),
          };
        }
        return {
          ...current,
          revision: Math.max(
            current.revision,
            event.payload.revision ?? current.revision,
          ),
          comms: [comm, ...current.comms].slice(0, 200),
        };
      });
    })
      .then((stop) => {
        if (disposed) {
          stop();
          return;
        }
        unlisten = stop;
        void load();
      })
      .catch((cause: unknown) => {
        if (!disposed) {
          setError(cause instanceof Error ? cause.message : String(cause));
          setLoading(false);
        }
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [load]);

  const comms = Array.isArray(snapshot?.comms) ? snapshot.comms : [];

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
      {!loading && !error && comms.length === 0 ? (
        <div className="at-compact-empty">
          <strong>暂无 Bot 通信记录</strong>
          <span>工作流派发后，通信审计会按时间倒序增量显示。</span>
        </div>
      ) : null}
      {comms.length ? (
        <ol className="at-comms-list">
          {comms.map((comm) => (
            <li
              key={comm.commId}
              data-edge={comm.edgeType}
              data-status={comm.deliveryStatus}
            >
              <div>
                <strong>
                  {comm.fromActor} → {comm.toActor}
                </strong>
                <time dateTime={new Date(comm.createdAt).toISOString()}>
                  {formatTime(comm.createdAt)}
                </time>
              </div>
              <div className="at-comm-meta">
                <span className={`at-comm-edge edge-${comm.edgeType}`}>
                  {BOT_COMM_EDGE_LABELS[comm.edgeType]}
                </span>
                <span
                  className={`at-comm-status status-${comm.deliveryStatus.toLowerCase()}`}
                >
                  {comm.deliveryStatus}
                </span>
                <span>Loop {comm.loopIndex}</span>
              </div>
              <p>{summarizePayload(comm)}</p>
            </li>
          ))}
        </ol>
      ) : null}
    </section>
  );
}

function summarizePayload(comm: BotComm): string {
  try {
    const payload = JSON.parse(comm.payloadJson) as Record<string, unknown>;
    const kind = typeof payload.kind === "string" ? payload.kind : null;
    const summary =
      typeof payload.summary === "string" ? payload.summary : null;
    const reason = typeof payload.reason === "string" ? payload.reason : null;
    return (
      [kind, summary ?? reason].filter(Boolean).join(" · ") || comm.payloadJson
    );
  } catch {
    return comm.payloadJson;
  }
}
