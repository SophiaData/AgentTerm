import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AcpSnapshot } from "./types";
import type { SessionExit, SessionInfo } from "../terminal/types";
import { isReactImeComposing } from "../keyboard";

type Props = {
  session: SessionInfo;
  visible: boolean;
  focused: boolean;
  running: boolean;
  busy: boolean;
  onConnection: (
    id: string,
    phase: "connecting" | "ready" | "exited" | "error",
    error: string | null,
  ) => void;
  onExit: (id: string, reason: string) => void;
  onOutputActivity?: (id: string, text?: string) => void;
  onUserInput?: (id: string) => void;
};

function initialSnapshot(): AcpSnapshot {
  return {
    phase: "connecting",
    busy: false,
    messages: [],
    toolCalls: [],
    version: 0,
  };
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export default function AcpRawSessionView({
  session,
  visible,
  focused,
  running,
  busy,
  onConnection,
  onExit,
  onOutputActivity,
  onUserInput,
}: Props) {
  const [snapshot, setSnapshot] = useState<AcpSnapshot>(initialSnapshot);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const version = useRef(0);
  const input = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    let disposed = false;
    version.current = 0;
    setSnapshot(initialSnapshot());
    setError(null);
    onConnection(session.id, "connecting", null);
    let stopState: (() => void) | undefined;
    let stopExit: (() => void) | undefined;
    let exitNotified = false;
    const apply = (next: AcpSnapshot) => {
      if (disposed || next.version < version.current) return;
      version.current = next.version;
      setSnapshot(next);
      onConnection(session.id, next.phase, next.error ?? null);
      if (next.phase === "exited" && !exitNotified) {
        exitNotified = true;
        onExit(session.id, next.exitReason ?? "ACP 已退出");
      }
      if (next.version > 1) onOutputActivity?.(session.id, "acp-raw-update");
    };
    void (async () => {
      try {
        const unlistenExit = await listen<SessionExit>(
          `session-exit-${session.id}`,
          (event) => {
            if (!disposed && !exitNotified) {
              exitNotified = true;
              onExit(session.id, event.payload.reason);
            }
          },
        );
        if (disposed) {
          unlistenExit();
          return;
        }
        stopExit = unlistenExit;
        const unlistenState = await listen<AcpSnapshot>(
          `acp-state-${session.id}`,
          (event) => apply(event.payload),
        );
        if (disposed) {
          unlistenState();
          return;
        }
        stopState = unlistenState;
        const initial = await invoke<AcpSnapshot>("acp_snapshot", {
          sessionId: session.id,
        });
        if (!disposed) apply(initial);
      } catch (reason: unknown) {
        if (disposed) return;
        const message = errorText(reason);
        setError(message);
        onConnection(session.id, "error", message);
      }
    })();
    return () => {
      disposed = true;
      stopState?.();
      stopExit?.();
    };
  }, [onConnection, onExit, onOutputActivity, session.id]);

  const raw = useMemo(() => JSON.stringify(snapshot, null, 2), [snapshot]);
  const send = async () => {
    const text = draft.trim();
    if (!text || !running || busy || snapshot.busy) return;
    setError(null);
    onUserInput?.(session.id);
    try {
      await invoke("acp_send_prompt", { sessionId: session.id, text });
      setDraft("");
    } catch (reason) {
      setError(errorText(reason));
    }
  };

  return (
    <div className="acp-raw-view" aria-label="ACP 原始协议流">
      <div className="acp-raw-toolbar">
        <span>同一 ACP 进程 · 原始协议快照</span>
        <span>{snapshot.phase}</span>
      </div>
      <pre className="acp-raw-output">{raw}</pre>
      {error ? <p className="acp-action-error">{error}</p> : null}
      <div className="acp-raw-input">
        <textarea
          ref={input}
          value={draft}
          disabled={!visible || !focused || !running || busy || snapshot.busy}
          rows={3}
          placeholder="发送一轮 ACP prompt；Ctrl/Cmd+Enter 发送"
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (isReactImeComposing(event)) return;
            if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
              event.preventDefault();
              void send();
            }
          }}
        />
        <button
          type="button"
          className="primary-button"
          disabled={!draft.trim() || !running || busy || snapshot.busy}
          onClick={() => void send()}
        >
          发送
        </button>
      </div>
    </div>
  );
}
