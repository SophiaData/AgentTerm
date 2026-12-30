import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import {
  acknowledgeRestoredVerification,
  cancelVerificationCandidate,
  getProjectVerificationState,
  markVerificationSubmitted,
  removeVerificationRecord,
  startVerification,
  subscribeProjectVerifications,
  verificationKey,
  verificationTurnKey,
  type VerificationRecord,
} from "./codexVerifications";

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

const actionLabels = {
  steer: "追加指令",
  interrupt: "中断当前轮次",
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

function isVerifiableTurnStatus(
  status: TurnVerification["status"],
): status is Exclude<TurnVerification["status"], "unverified"> {
  return (
    status === "running" ||
    status === "completed" ||
    status === "failed" ||
    status === "interrupted"
  );
}

function withoutKey<T>(values: Record<string, T>, key: string) {
  if (!(key in values)) return values;
  const next: Record<string, T> = {};
  for (const [entryKey, value] of Object.entries(values)) {
    if (entryKey !== key) next[entryKey] = value;
  }
  return next;
}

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
  const [verificationRecords, setVerificationRecords] = useState<
    VerificationRecord[]
  >([]);
  const [verificationResults, setVerificationResults] = useState<
    Record<string, TurnVerification>
  >({});
  const [verificationErrors, setVerificationErrors] = useState<
    Record<string, string>
  >({});
  const [pendingVerificationKeys, setPendingVerificationKeys] = useState<
    string[]
  >([]);
  const [persistedVerificationKeys, setPersistedVerificationKeys] = useState<
    string[]
  >([]);
  const [checkingKey, setCheckingKey] = useState<string | null>(null);
  const [storageWarning, setStorageWarning] = useState("");
  const requestRef = useRef(0);
  const checking = checkingKey !== null;

  useEffect(() => {
    const sync = () => {
      const state = getProjectVerificationState(projectPath);
      setVerificationRecords(state.records);
      setPendingVerificationKeys(state.pending.map(verificationKey));
      setPersistedVerificationKeys(state.persisted.map(verificationKey));
      setStorageWarning(state.warning);
    };
    sync();
    const unsubscribe = subscribeProjectVerifications(projectPath, sync);
    return () => {
      unsubscribe();
      requestRef.current += 1;
    };
  }, [projectPath]);

  const clearTurnFeedback = (record: VerificationRecord) => {
    const turnKey = verificationTurnKey(record.threadId, record.turnId);
    const recordKey = verificationKey(record);
    setVerificationResults((current) => withoutKey(current, turnKey));
    setVerificationErrors((current) => withoutKey(current, recordKey));
  };

  const refresh = async () => {
    const request = ++requestRef.current;
    setBusy(true);
    setThreads(null);
    setSelected(null);
    setText("");
    setMessage("");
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
    const started = startVerification(
      projectPath,
      "steer",
      selected.id,
      selected.turnId,
    );
    if (started.kind === "invalid") {
      setMessage("请核对会话与轮次。");
      return;
    }
    if (started.kind === "pending") {
      setMessage("该目标正在提交，请稍候再试。");
      return;
    }
    if (started.kind === "capacity") {
      setMessage(
        "发送结果待核实的在途目标已达 20 条，请先只读核对或移除记录后再试。",
      );
      return;
    }
    const request = ++requestRef.current;
    setBusy(true);
    setMessage("");
    try {
      await invoke("codex_steer_thread", {
        projectPath,
        threadId: selected.id,
        turnId: selected.turnId,
        text,
      });
      markVerificationSubmitted(started);
      if (requestRef.current !== request) return;
      clearTurnFeedback(started.record);
      setMessage("Codex 已接收指令。");
    } catch (error) {
      const detail = String(error);
      if (detail.includes("指令结果待核实")) {
        markVerificationSubmitted(started);
        if (requestRef.current !== request) return;
        clearTurnFeedback(started.record);
        setMessage(detail);
      } else {
        cancelVerificationCandidate(started);
        if (requestRef.current !== request) return;
        setMessage(
          detail === "已取消发送" ? "已取消发送，未向原轮次提交指令。" : detail,
        );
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
    const started = startVerification(
      projectPath,
      "interrupt",
      thread.id,
      thread.turnId,
    );
    if (started.kind === "invalid") {
      setMessage("请核对会话与轮次。");
      return;
    }
    if (started.kind === "pending") {
      setMessage("该目标正在提交，请稍候再试。");
      return;
    }
    if (started.kind === "capacity") {
      setMessage(
        "发送结果待核实的在途目标已达 20 条，请先只读核对或移除记录后再试。",
      );
      return;
    }
    const request = ++requestRef.current;
    setBusy(true);
    setMessage("");
    try {
      await invoke("codex_interrupt_thread", {
        projectPath,
        threadId: started.record.threadId,
        turnId: started.record.turnId,
      });
      markVerificationSubmitted(started);
      if (requestRef.current !== request) return;
      clearTurnFeedback(started.record);
      setMessage("Codex 已接受中断请求；请只读核对原轮次是否停止。");
    } catch (error) {
      const detail = String(error);
      if (detail.includes("中断结果待核实")) {
        markVerificationSubmitted(started);
        if (requestRef.current !== request) return;
        clearTurnFeedback(started.record);
        setMessage(detail);
      } else {
        cancelVerificationCandidate(started);
        if (requestRef.current !== request) return;
        setMessage(
          detail === "已取消中断"
            ? "已取消中断，未向原轮次提交中断请求。"
            : detail,
        );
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

  const verify = async (record: VerificationRecord) => {
    if (busy || checking) return;
    const recordKey = verificationKey(record);
    if (
      !getProjectVerificationState(projectPath).records.some(
        (item) => verificationKey(item) === recordKey,
      )
    ) {
      return;
    }
    const turnKey = verificationTurnKey(record.threadId, record.turnId);
    const request = ++requestRef.current;
    setCheckingKey(recordKey);
    setVerificationResults((current) => withoutKey(current, turnKey));
    setVerificationErrors((current) => withoutKey(current, recordKey));
    try {
      const result = await invoke<TurnVerification>("codex_verify_turn", {
        projectPath,
        threadId: record.threadId,
        turnId: record.turnId,
      });
      if (requestRef.current !== request) return;
      if (
        !getProjectVerificationState(projectPath).records.some(
          (item) => verificationKey(item) === recordKey,
        )
      ) {
        return;
      }
      if (
        result.threadId !== record.threadId ||
        result.turnId !== record.turnId
      ) {
        setVerificationErrors((current) => ({
          ...current,
          [recordKey]:
            "返回的会话或轮次与待核对目标不一致，结果待核实；不会自动重发指令。",
        }));
        return;
      }
      const verified = isVerifiableTurnStatus(result.status);
      if (verified) acknowledgeRestoredVerification(projectPath, record);
      setVerificationResults((current) => ({
        ...current,
        [turnKey]: {
          ...result,
          status: verified ? result.status : "unverified",
        },
      }));
    } catch (error) {
      if (requestRef.current !== request) return;
      if (
        !getProjectVerificationState(projectPath).records.some(
          (item) => verificationKey(item) === recordKey,
        )
      ) {
        return;
      }
      setVerificationErrors((current) => ({
        ...current,
        [recordKey]: String(error),
      }));
    } finally {
      if (requestRef.current === request) setCheckingKey(null);
    }
  };

  const removeVerification = (record: VerificationRecord) => {
    if (busy || checking) return;
    const recordKey = verificationKey(record);
    removeVerificationRecord(projectPath, record);
    setVerificationErrors((current) => withoutKey(current, recordKey));
    const turnKey = verificationTurnKey(record.threadId, record.turnId);
    const remainingRecords = getProjectVerificationState(projectPath).records;
    if (
      !remainingRecords.some(
        (item) => verificationTurnKey(item.threadId, item.turnId) === turnKey,
      )
    ) {
      setVerificationResults((current) => withoutKey(current, turnKey));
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
      {storageWarning ? (
        <p className="workspace-history-note">{storageWarning}</p>
      ) : null}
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
      {verificationRecords.length ? (
        <section className="task-form" aria-label="原轮次只读核对">
          <div className="workspace-history-meta">
            <strong>待核对目标</strong>
            <span>恢复后仅显示待核实，需手动只读核对。</span>
          </div>
          <ul className="workspace-history-list">
            {verificationRecords.map((record) => {
              const recordKey = verificationKey(record);
              const turnKey = verificationTurnKey(
                record.threadId,
                record.turnId,
              );
              const result = verificationResults[turnKey];
              const error = verificationErrors[recordKey];
              const isChecking = checkingKey === recordKey;
              const pending = pendingVerificationKeys.includes(recordKey);
              const persisted = persistedVerificationKeys.includes(recordKey);
              return (
                <li className="workspace-history-item" key={recordKey}>
                  <div className="workspace-history-meta">
                    <strong>待核对：{actionLabels[record.action]}</strong>
                    <span>原项目：{projectPath}</span>
                    <span>会话：{record.threadId}</span>
                    <span>轮次：{record.turnId}</span>
                    {pending ? <span>发送结果待核实</span> : null}
                    {!persisted ? (
                      <span>仅当前窗口核对（未持久化）</span>
                    ) : null}
                    {result ? <span>原轮次状态</span> : null}
                    <span role="status">
                      {result ? turnLabels[result.status] : "待核实"}
                    </span>
                  </div>
                  <div className="workspace-history-actions">
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={busy || checking}
                      onClick={() => void verify(record)}
                    >
                      {isChecking ? "核对中…" : "只读核对"}
                    </button>
                    <button
                      type="button"
                      className="ghost-button"
                      disabled={busy || checking}
                      title="仅移除本地核对记录，不会中断或改变 Codex 原轮次"
                      onClick={() => removeVerification(record)}
                    >
                      移除记录
                    </button>
                  </div>
                  {error ? (
                    <p className="tools-error" role="alert">
                      {error}
                    </p>
                  ) : null}
                </li>
              );
            })}
          </ul>
          <p className="workspace-history-note">
            只读查询不会重发指令或启动新会话；原轮次完成不代表指令已执行或任务已交付。
          </p>
          <p className="workspace-history-note">
            恢复后标记「发送结果待核实」的记录，需手动只读核对得到明确状态或移除后才能再次提交。
          </p>
          <p className="workspace-history-note">
            移除记录只更新本地核对列表，不会中断或改变 Codex 原轮次。
          </p>
        </section>
      ) : null}
    </section>
  );
}
