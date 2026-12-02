import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import ChatWorkspace from "./ChatWorkspace";
import { isAcpTool, type AcpSnapshot } from "./acp/types";
import type { SessionExit } from "./terminal/types";
import type { ActiveSession } from "./terminal/useLauncher";

export type LocalChatWorkspaceProps = {
  sessions: readonly ActiveSession[];
  onOpenSession: (id: string) => void;
  onNewSession?: () => void;
  visible?: boolean;
};

type Feed = {
  id: string;
  snapshot: AcpSnapshot | null;
  exitReason: string | null;
  loadError: string | null;
  syncing: boolean;
};

type Connection = {
  state: () => Feed;
  afterSend: (previousVersion: number) => void;
};

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function useAcpFeed(id: string | null) {
  const current = useRef<Connection | null>(null);
  const [feed, setFeed] = useState<Feed | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (id === null) {
      setFeed(null);
      return;
    }
    const sessionId = id;
    let active = true;
    let subscribed = false;
    // A successful send can arrive while a read from before that send is still in flight.
    let awaitingVersionAfter: number | undefined;
    let state: Feed = {
      id,
      snapshot: null,
      exitReason: null,
      loadError: null,
      syncing: true,
    };
    const stops: (() => void)[] = [];
    function update(patch: Partial<Feed>) {
      if (!active) return;
      state = { ...state, ...patch };
      setFeed(state);
    }
    function accept(snapshot: AcpSnapshot) {
      const floor = Math.max(
        state.snapshot?.version ?? -1,
        awaitingVersionAfter ?? -1,
      );
      if (snapshot.version <= floor) return;
      awaitingVersionAfter = undefined;
      update({ snapshot, loadError: null, syncing: false });
    }
    async function read() {
      const afterVersion = awaitingVersionAfter;
      try {
        const snapshot = await invoke<AcpSnapshot>("acp_snapshot", {
          sessionId,
        });
        accept(snapshot);
        if (
          afterVersion !== undefined &&
          awaitingVersionAfter === afterVersion
        ) {
          update({
            loadError: "消息已提交，尚未取得更新后的会话记录。",
            syncing: false,
          });
        }
      } catch (reason) {
        // A newer live snapshot can already have satisfied this read.
        if (
          afterVersion === awaitingVersionAfter &&
          (afterVersion !== undefined || !state.snapshot)
        ) {
          update({ loadError: errorText(reason), syncing: false });
        }
      }
    }
    function stopListening() {
      for (const stop of stops.splice(0)) stop();
    }
    async function subscribe<T>(name: string, receive: (payload: T) => void) {
      const stop = await listen<T>(name, ({ payload }) => {
        if (active) receive(payload);
      });
      if (active) stops.push(stop);
      else stop();
      return active;
    }
    current.current = {
      state: () => state,
      afterSend(version) {
        if (active && (state.snapshot?.version ?? -1) <= version) {
          awaitingVersionAfter = version;
          update({ syncing: true });
          if (subscribed) void read();
        }
      },
    };
    setFeed(state);
    void (async () => {
      try {
        if (
          !(await subscribe<SessionExit>(`session-exit-${id}`, (exit) => {
            if (exit.id === id) update({ exitReason: exit.reason });
          }))
        )
          return;
        if (!(await subscribe<AcpSnapshot>(`acp-state-${id}`, accept))) return;
        subscribed = true;
        await read();
      } catch (reason) {
        update({ loadError: errorText(reason), syncing: false });
        active = false;
        stopListening();
      }
    })();
    return () => {
      active = false;
      current.current = null;
      stopListening();
    };
  }, [id, attempt]);

  return {
    feed: feed?.id === id ? feed : null,
    current,
    reconnect: () => setAttempt((value) => value + 1),
  };
}

function blockedReason(
  session: ActiveSession,
  feed: Feed | null,
): string | null {
  const snapshot = feed?.snapshot;
  if (
    !session.running ||
    feed?.exitReason != null ||
    snapshot?.phase === "exited"
  ) {
    return (
      feed?.exitReason ||
      snapshot?.exitReason ||
      session.exitReason ||
      "会话已结束"
    );
  }
  if (feed?.loadError) return "无法读取会话";
  if (session.statusUnknown) return "会话运行状态待确认";
  if (!snapshot) return "正在读取会话…";
  if (snapshot.phase === "error") return "会话连接出错";
  if (snapshot.phase !== "ready" || !snapshot.cliSessionId)
    return "等待会话就绪…";
  if (snapshot.pendingPermission) return "等待权限确认";
  if (snapshot.busy) return "正在等待本轮回复…";
  if (feed.syncing) return "正在同步会话…";
  return null;
}

type Draft = { text: string };
type Editor = {
  draft: Draft;
  sending: boolean;
  failed: { draft: Draft; message: string } | null;
};
const emptyEditor: Editor = {
  draft: { text: "" },
  sending: false,
  failed: null,
};

export default function LocalChatWorkspace({
  sessions,
  onOpenSession,
  onNewSession,
  visible = true,
}: LocalChatWorkspaceProps) {
  const [selectedId, setSelectedId] = useState<string | null>(
    () => sessions[0]?.info.id ?? null,
  );
  const selected =
    sessions.find((session) => session.info.id === selectedId) ?? sessions[0];
  const id = selected?.info.id;
  const acpId =
    visible && selected && isAcpTool(selected.info.toolId)
      ? selected.info.id
      : null;
  const { feed, current, reconnect } = useAcpFeed(acpId);
  const [editors, setEditors] = useState(() => new Map<string, Editor>());
  const pending = useRef(new Map<string, Draft>());
  const editor = (id && editors.get(id)) || emptyEditor;

  useEffect(() => {
    setSelectedId(id ?? null);
  }, [id]);

  useEffect(() => {
    const ids = new Set(sessions.map((session) => session.info.id));
    for (const key of pending.current.keys())
      if (!ids.has(key)) pending.current.delete(key);
    setEditors((previous) => {
      if (Array.from(previous.keys()).every((key) => ids.has(key)))
        return previous;
      return new Map(Array.from(previous).filter(([key]) => ids.has(key)));
    });
  }, [sessions]);

  function updateEditor(
    sessionId: string,
    transform: (previous: Editor) => Editor,
  ) {
    setEditors((previous) =>
      new Map(previous).set(
        sessionId,
        transform(previous.get(sessionId) ?? emptyEditor),
      ),
    );
  }

  async function send(draft: Draft) {
    const connection = current.current;
    const before = connection?.state();
    const text = draft.text.trim();
    if (
      !acpId ||
      !selected ||
      !before?.snapshot ||
      before.id !== acpId ||
      blockedReason(selected, before) ||
      pending.current.has(acpId) ||
      !text
    )
      return;
    const sessionId = acpId;
    pending.current.set(sessionId, draft);
    updateEditor(sessionId, (previous) => ({
      ...previous,
      sending: true,
      failed: null,
    }));
    try {
      // Rust returns (). Messages and execution results arrive only in snapshots.
      await invoke<void>("acp_send_prompt", { sessionId, text });
      if (pending.current.get(sessionId) !== draft) return;
      updateEditor(sessionId, (previous) => ({
        ...previous,
        draft: previous.draft === draft ? emptyEditor.draft : previous.draft,
        sending: false,
      }));
      const live = current.current;
      if (live?.state().id === sessionId)
        live.afterSend(before.snapshot.version);
    } catch (reason) {
      if (pending.current.get(sessionId) !== draft) return;
      updateEditor(sessionId, (previous) => ({
        ...previous,
        sending: false,
        failed: { draft, message: errorText(reason) },
      }));
    } finally {
      if (pending.current.get(sessionId) === draft)
        pending.current.delete(sessionId);
    }
  }

  return (
    <ChatWorkspace
      sessions={sessions.map(({ info, label }) => ({
        id: info.id,
        title: label,
        subtitle: info.projectPath,
        terminalOnly: !isAcpTool(info.toolId),
      }))}
      selectedSessionId={id ?? null}
      onSelectSession={setSelectedId}
      visible={visible}
      onOpenSession={onOpenSession}
      onNewSession={onNewSession}
      messages={feed?.snapshot?.messages ?? []}
      toolCalls={feed?.snapshot?.toolCalls}
      timeline={feed?.snapshot?.timeline}
      permission={
        selected?.running &&
        feed?.exitReason == null &&
        feed?.snapshot?.phase === "ready"
          ? feed.snapshot.pendingPermission
          : null
      }
      loadError={feed?.loadError}
      sessionError={feed?.snapshot?.error}
      onReconnect={reconnect}
      blockedReason={selected && acpId ? blockedReason(selected, feed) : null}
      draft={editor.draft.text}
      onDraftChange={(text) => {
        if (id)
          updateEditor(id, (previous) => ({
            ...previous,
            draft: { text },
            failed: null,
          }));
      }}
      sending={editor.sending}
      error={editor.failed?.message ?? null}
      retryText={editor.failed?.draft.text}
      onSend={() => void send(editor.draft)}
      onRetry={() => {
        if (editor.failed) void send(editor.failed.draft);
      }}
    />
  );
}
