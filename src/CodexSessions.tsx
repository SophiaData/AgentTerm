import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

const labels = {
  idle: "空闲",
  active: "运行中",
  approval: "等待原会话审批",
  input: "等待原会话输入",
  unknown: "状态待核实",
};

const turnLabels = {
  running: "原轮次运行中",
  completed: "原轮次已完成",
  failed: "原轮次失败",
  interrupted: "原轮次已中断",
  unverified: "结果待核实",
};

type Thread = {
  id: string;
  status: keyof typeof labels;
  turnId: string | null;
};

type TurnVerification = {
  threadId: string;
  turnId: string;
  status: keyof typeof turnLabels;
};

type VerificationTarget = {
  projectPath: string;
  threadId: string;
  turnId: string;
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
  const [verification, setVerification] = useState<VerificationTarget | null>(
    null,
  );
  const [verificationResult, setVerificationResult] =
    useState<TurnVerification | null>(null);
  const [verificationError, setVerificationError] = useState("");
  const [checking, setChecking] = useState(false);
  const requestRef = useRef(0);

  useEffect(() => {
    return () => {
      requestRef.current += 1;
    };
  }, []);

  const refresh = async () => {
    const request = ++requestRef.current;
    setBusy(true);
    setThreads(null);
    setSelected(null);
    setText("");
    setMessage("");
    setVerificationResult(null);
    setVerificationError("");
    try {
      const result = await invoke<Thread[]>("codex_connected_threads", {
        projectPath,
      });
      if (requestRef.current !== request) return;
      setThreads(result);
    } catch (error) {
      if (requestRef.current !== request) return;
      setMessage(String(error));
    } finally {
      if (requestRef.current === request) setBusy(false);
    }
  };

  const send = async () => {
    if (!selected?.turnId || busy || checking || !text.trim()) return;
    const target = {
      projectPath,
      threadId: selected.id,
      turnId: selected.turnId,
    };
    const request = ++requestRef.current;
    setBusy(true);
    setMessage("");
    setVerificationResult(null);
    setVerificationError("");
    try {
      await invoke("codex_steer_thread", {
        projectPath,
        threadId: selected.id,
        turnId: selected.turnId,
        text,
      });
      if (requestRef.current !== request) return;
      setVerification(target);
      setMessage("Codex 已接收指令。");
    } catch (error) {
      if (requestRef.current !== request) return;
      const detail = String(error);
      if (detail.includes("指令结果待核实")) {
        setVerification(target);
        setMessage(detail);
      } else if (detail === "已取消发送") {
        setVerification(null);
        setMessage("已取消发送，未向原轮次提交指令。");
      } else {
        setVerification(null);
        setMessage(detail);
      }
    } finally {
      if (requestRef.current === request) {
        setSelected(null);
        setThreads(null);
        setText("");
        setBusy(false);
      }
    }
  };

  const interruptTurn = async (thread: Thread) => {
    if (!thread.turnId || busy || checking) return;
    const target = {
      projectPath,
      threadId: thread.id,
      turnId: thread.turnId,
    };
    const request = ++requestRef.current;
    setBusy(true);
    setMessage("");
    setVerificationResult(null);
    setVerificationError("");
    try {
      await invoke("codex_interrupt_thread", {
        projectPath,
        threadId: target.threadId,
        turnId: target.turnId,
      });
      if (requestRef.current !== request) return;
      setVerification(target);
      setMessage("Codex 已接受中断请求；请只读核对原轮次是否停止。");
    } catch (error) {
      if (requestRef.current !== request) return;
      const detail = String(error);
      if (detail.includes("中断结果待核实")) {
        setVerification(target);
        setMessage(detail);
      } else if (detail === "已取消中断") {
        setVerification(null);
        setMessage("已取消中断，未向原轮次提交中断请求。");
      } else {
        setVerification(null);
        setMessage(detail);
      }
    } finally {
      if (requestRef.current === request) {
        setSelected(null);
        setThreads(null);
        setText("");
        setBusy(false);
      }
    }
  };

  const verify = async () => {
    if (!verification || busy || checking) return;
    const target = verification;
    const request = ++requestRef.current;
    setChecking(true);
    setVerificationResult(null);
    setVerificationError("");
    try {
      const result = await invoke<TurnVerification>("codex_verify_turn", {
        projectPath: target.projectPath,
        threadId: target.threadId,
        turnId: target.turnId,
      });
      if (requestRef.current !== request) return;
      if (
        result.threadId !== target.threadId ||
        result.turnId !== target.turnId
      ) {
        setVerificationError(
          "返回的会话或轮次与待核对目标不一致，结果待核实；不会自动重发指令。",
        );
        return;
      }
      setVerificationResult(result);
    } catch (error) {
      if (requestRef.current !== request) return;
      setVerificationError(String(error));
    } finally {
      if (requestRef.current === request) setChecking(false);
    }
  };

  return (
    <section className="workspace-history" aria-label="外部 Codex 会话">
      <div className="workspace-history-heading">
        <h2>外部 Codex 会话</h2>
        <button
          type="button"
          className="ghost-button"
          disabled={busy || checking}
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
                <>
                  <button
                    type="button"
                    className="ghost-button"
                    disabled={busy || checking}
                    onClick={() => {
                      setSelected(thread);
                      setText("");
                    }}
                  >
                    追加指令
                  </button>
                  <button
                    type="button"
                    className="ghost-button"
                    disabled={busy || checking}
                    onClick={() => void interruptTurn(thread)}
                  >
                    中断当前轮次
                  </button>
                </>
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
              disabled={busy || checking}
              maxLength={1000}
              value={text}
              onChange={(event) => setText(event.target.value)}
            />
          </label>
          <button
            type="button"
            className="primary-button"
            disabled={busy || checking || !text.trim()}
            onClick={() => void send()}
          >
            核对并发送
          </button>
        </div>
      ) : null}
      {verification ? (
        <section className="task-form" aria-label="原轮次只读核对">
          <div className="workspace-history-meta">
            <strong>原轮次状态</strong>
            <span>原项目：{verification.projectPath}</span>
            <span>会话：{verification.threadId}</span>
            <span>轮次：{verification.turnId}</span>
            {verificationResult ? (
              <span role="status">{turnLabels[verificationResult.status]}</span>
            ) : null}
          </div>
          <button
            type="button"
            className="ghost-button"
            disabled={busy || checking}
            onClick={() => void verify()}
          >
            {checking ? "核对中…" : "只读核对"}
          </button>
          {verificationError ? (
            <p className="tools-error" role="alert">
              {verificationError}
            </p>
          ) : null}
          <p className="workspace-history-note">
            只读查询不会重发指令或启动新会话；原轮次完成不代表指令已执行或任务已交付。
          </p>
        </section>
      ) : null}
    </section>
  );
}
