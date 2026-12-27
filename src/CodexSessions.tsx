import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

const labels = {
  idle: "空闲",
  active: "运行中",
  approval: "等待原会话审批",
  input: "等待原会话输入",
  unknown: "状态待核实",
};

type Thread = {
  id: string;
  status: keyof typeof labels;
  turnId: string | null;
};

export default function CodexSessions({
  projectPath,
}: {
  projectPath: string;
}) {
  const [threads, setThreads] = useState<Thread[] | null>(null);
  const [selected, setSelected] = useState<Thread | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  const refresh = async () => {
    setBusy(true);
    setThreads(null);
    setSelected(null);
    setText("");
    setMessage("");
    try {
      setThreads(
        await invoke<Thread[]>("codex_connected_threads", { projectPath }),
      );
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  };

  const send = async () => {
    if (!selected?.turnId || busy || !text.trim()) return;
    setBusy(true);
    setMessage("");
    try {
      await invoke("codex_steer_thread", {
        projectPath,
        threadId: selected.id,
        turnId: selected.turnId,
        text,
      });
      setMessage("Codex 已接收指令，请在原会话中查看执行结果。");
    } catch (error) {
      setMessage(String(error));
    } finally {
      setSelected(null);
      setThreads(null);
      setText("");
      setBusy(false);
    }
  };

  return (
    <section className="workspace-history" aria-label="外部 Codex 会话">
      <div className="workspace-history-heading">
        <h2>外部 Codex 会话</h2>
        <button
          type="button"
          className="ghost-button"
          disabled={busy}
          onClick={() => void refresh()}
        >
          {busy ? "处理中…" : threads ? "刷新状态" : "连接已有会话"}
        </button>
      </div>
      {message ? <p role="status">{message}</p> : null}
      {threads?.length === 0 ? (
        <p className="workspace-history-note">
          此项目没有已加载的 Codex 会话。
        </p>
      ) : null}
      {threads?.length ? (
        <ul className="workspace-history-list">
          {threads.map((thread) => (
            <li className="workspace-history-item" key={thread.id}>
              <div className="workspace-history-meta">
                <strong>{thread.id}</strong>
                <span>
                  {thread.status === "active" && !thread.turnId
                    ? "运行中，轮次待核实"
                    : labels[thread.status]}
                </span>
              </div>
              {thread.status === "active" && thread.turnId ? (
                <button
                  type="button"
                  className="ghost-button"
                  disabled={busy}
                  onClick={() => {
                    setSelected(thread);
                    setText("");
                  }}
                >
                  追加指令
                </button>
              ) : null}
            </li>
          ))}
        </ul>
      ) : null}
      {selected ? (
        <div className="task-form">
          <label>
            追加到会话 {selected.id}
            <textarea
              disabled={busy}
              maxLength={1000}
              value={text}
              onChange={(event) => setText(event.target.value)}
            />
          </label>
          <button
            type="button"
            className="primary-button"
            disabled={busy || !text.trim()}
            onClick={() => void send()}
          >
            核对并发送
          </button>
        </div>
      ) : null}
    </section>
  );
}
