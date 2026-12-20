import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import ThreadHandoffPanel from "../handoff/ThreadHandoffPanel";
import {
  BOT_COMM_EDGE_LABELS,
  type BotComm,
  type BotCommsAppendedEvent,
  type BotCommsSnapshot,
} from "./botCommsTypes";

const COMM_LIMIT = 200;
const EMPTY_COMMS: BotComm[] = [];

function sortComms(comms: BotComm[]): BotComm[] {
  return [...comms].sort(
    (left, right) =>
      right.createdAt - left.createdAt ||
      right.commId.localeCompare(left.commId),
  );
}

function mergeComm(comms: BotComm[], comm: BotComm): BotComm[] {
  const byId = new Map(comms.map((item) => [item.commId, item]));
  byId.set(comm.commId, comm);
  return sortComms([...byId.values()]).slice(0, COMM_LIMIT);
}

function formatTime(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "时间未知";
  return new Date(value).toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export default function BotCommsPanel({
  focusRun,
}: {
  focusRun?: { runId: string; seq: number } | null;
} = {}) {
  const [snapshot, setSnapshot] = useState<BotCommsSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const lastSeqRef = useRef<number | null>(null);
  const pendingEventsRef = useRef<BotCommsAppendedEvent[]>([]);
  const loadInFlightRef = useRef(false);
  const loadQueuedRef = useRef(false);
  const pendingOverflowRef = useRef(false);
  const mountedRef = useRef(true);
  const loadRef = useRef<() => Promise<void>>(async () => undefined);

  const load = useCallback(async () => {
    if (loadInFlightRef.current) {
      loadQueuedRef.current = true;
      return;
    }
    loadInFlightRef.current = true;
    setLoading(true);
    try {
      let bufferedWithGap = false;
      const next = await invoke<BotCommsSnapshot>("bot_comms_list", {
        query: { limit: COMM_LIMIT },
      });
      if (!mountedRef.current) return;
      const overflowed = pendingOverflowRef.current;
      pendingOverflowRef.current = false;
      let merged = { ...next, comms: sortComms(next.comms) };
      let lastSeq = next.seq;
      let needsAnotherLoad = false;
      const buffered = pendingEventsRef.current
        .splice(0)
        .sort((left, right) => (left.seq ?? 0) - (right.seq ?? 0));
      for (const event of buffered) {
        if (event.resync) {
          needsAnotherLoad = true;
          continue;
        }
        if (event.seq !== null) {
          if (event.seq <= lastSeq) continue;
          if (event.seq > lastSeq + 1) bufferedWithGap = true;
          lastSeq = event.seq;
        }
        if (event.comm) {
          merged = {
            ...merged,
            revision: Math.max(
              merged.revision,
              event.revision ?? merged.revision,
            ),
            comms: mergeComm(merged.comms, event.comm),
          };
        }
      }
      if (needsAnotherLoad || bufferedWithGap || overflowed) {
        loadQueuedRef.current = true;
      }
      lastSeqRef.current = lastSeq;
      setSnapshot((current) =>
        current && merged.revision < current.revision ? current : merged,
      );
      setError(null);
    } catch (cause) {
      if (mountedRef.current) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    } finally {
      loadInFlightRef.current = false;
      if (mountedRef.current) setLoading(false);
      if (mountedRef.current && loadQueuedRef.current) {
        loadQueuedRef.current = false;
        void loadRef.current();
      }
    }
  }, []);
  loadRef.current = load;

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    mountedRef.current = true;
    const bufferEvent = (payload: BotCommsAppendedEvent) => {
      const pending = pendingEventsRef.current;
      if (pending.length >= COMM_LIMIT) {
        pending.splice(0, pending.length - (COMM_LIMIT - 1));
        pendingOverflowRef.current = true;
      }
      pending.push(payload);
    };
    void listen<BotCommsAppendedEvent>("bot_comms:appended", (event) => {
      if (disposed) return;
      const payload = event.payload;
      if (payload.resync) {
        lastSeqRef.current = null;
        pendingEventsRef.current = [];
        pendingOverflowRef.current = false;
        void loadRef.current();
        return;
      }
      if (loadInFlightRef.current || lastSeqRef.current === null) {
        bufferEvent(payload);
        return;
      }
      if (payload.seq !== null) {
        if (payload.seq <= lastSeqRef.current) return;
        if (payload.seq > lastSeqRef.current + 1) {
          bufferEvent(payload);
          void loadRef.current();
          return;
        }
        lastSeqRef.current = payload.seq;
      }
      const comm = payload.comm;
      if (!comm) return;
      setSnapshot((current) => {
        if (!current) return current;
        return {
          ...current,
          revision: Math.max(
            current.revision,
            payload.revision ?? current.revision,
          ),
          comms: mergeComm(current.comms, comm),
        };
      });
    })
      .then((stop) => {
        if (disposed) {
          stop();
          return;
        }
        unlisten = stop;
        void loadRef.current();
      })
      .catch((cause: unknown) => {
        if (!disposed) {
          setError(cause instanceof Error ? cause.message : String(cause));
          setLoading(false);
        }
      });
    return () => {
      disposed = true;
      mountedRef.current = false;
      unlisten?.();
    };
  }, []);

  const comms = snapshot?.comms ?? EMPTY_COMMS;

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
      {loading && !snapshot ? (
        <div
          className="at-comms-skeleton"
          role="status"
          aria-label="正在加载 Bot 通信审计"
        >
          <span />
          <span />
          <span />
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
                <time
                  dateTime={
                    Number.isFinite(comm.createdAt) && comm.createdAt > 0
                      ? new Date(comm.createdAt).toISOString()
                      : undefined
                  }
                >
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
      <ThreadHandoffPanel
        runs={snapshot?.runs ?? []}
        revision={snapshot?.revision}
        focusRun={focusRun}
      />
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
