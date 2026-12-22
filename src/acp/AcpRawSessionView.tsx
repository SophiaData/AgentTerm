import { useLayoutEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AcpSnapshotFeed } from "./snapshotFeed";
import type { SessionInfo } from "../terminal/types";
import { isReactImeComposing } from "../keyboard";

type Props = {
  session: SessionInfo;
  visible: boolean;
  focused: boolean;
  running: boolean;
  busy: boolean;
  snapshotFeed: AcpSnapshotFeed;
  onUserInput?: (id: string) => void;
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export default function AcpRawSessionView({
  session,
  visible,
  focused,
  running,
  busy,
  snapshotFeed,
  onUserInput,
}: Props) {
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [frame, setFrame] = useState<{ phase: string; text: string } | null>(
    null,
  );

  useLayoutEffect(() => {
    if (!visible) return;
    let last = snapshotFeed.read();
    let timer: number | undefined;
    const paint = () => {
      timer = undefined;
      const next = snapshotFeed.read();
      if (next === last) return;
      last = next;
      setFrame(
        next
          ? { phase: next.phase, text: JSON.stringify(next, null, 2) }
          : null,
      );
    };
    // Refresh before paint when revealing an already mounted log.
    setFrame(
      last ? { phase: last.phase, text: JSON.stringify(last, null, 2) } : null,
    );
    const unsubscribe = snapshotFeed.subscribe(() => {
      const next = snapshotFeed.read();
      if (next?.phase === "exited" || next?.phase === "error") {
        window.clearTimeout(timer);
        paint();
      } else if (timer === undefined) {
        timer = window.setTimeout(paint, 120);
      }
    });
    return () => {
      unsubscribe();
      window.clearTimeout(timer);
    };
  }, [snapshotFeed, visible]);

  const snapshot = visible ? snapshotFeed.read() : null;
  const canSend = Boolean(
    visible &&
    focused &&
    running &&
    !busy &&
    snapshot?.phase === "ready" &&
    !snapshot.busy,
  );
  const send = async () => {
    const text = draft.trim();
    const current = snapshotFeed.read();
    if (!text || !canSend || current?.phase !== "ready" || current.busy) return;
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
        <span>{visible ? frame?.phase : null}</span>
      </div>
      <pre className="acp-raw-output">{visible ? frame?.text : null}</pre>
      {error ? <p className="acp-action-error">{error}</p> : null}
      <div className="acp-raw-input">
        <textarea
          value={draft}
          disabled={!canSend}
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
          disabled={!draft.trim() || !canSend}
          onClick={() => void send()}
        >
          发送
        </button>
      </div>
    </div>
  );
}
