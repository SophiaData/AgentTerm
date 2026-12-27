import { useEffect, useRef, useState } from "react";

export type MobileApproval = {
  requestId: string;
  sessionId: string;
  prompt: string;
  options: { id: string; label: string }[];
  revision: number;
};

export type MobileStatus = {
  paired: boolean;
  pendingApprovals: number;
  revision: number;
};

export type ControlPlaneTransport = {
  readStatus?: () => Promise<MobileStatus>;
  listApprovals: () => Promise<MobileApproval[]>;
  respondApproval: (
    approval: MobileApproval,
    optionId: string | null,
  ) => Promise<void>;
  subscribe?: (onChange: () => void) => () => void;
};

type Props = { transport: ControlPlaneTransport };

export default function MobileApprovalView({ transport }: Props) {
  const [approvals, setApprovals] = useState<MobileApproval[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<MobileStatus | null>(null);
  const operation = useRef(false);
  const uncertain = useRef(false);
  const refresh = async (manual = false) => {
    if (operation.current || (uncertain.current && !manual)) return;
    operation.current = true;
    try {
      if (transport.readStatus) {
        const nextStatus = await transport.readStatus();
        if (!nextStatus.paired) throw new Error("移动配对已失效");
        setStatus(nextStatus);
      }
      setApprovals(await transport.listApprovals());
      uncertain.current = false;
      setError(null);
    } catch (reason) {
      setApprovals([]);
      setStatus(null);
      uncertain.current = true;
      const message = "连接状态未知，请核对原会话后手动刷新。";
      setError(
        message +
          (reason instanceof Error ? ` ${reason.message}` : ` ${String(reason)}`),
      );
    } finally {
      operation.current = false;
    }
  };
  useEffect(() => {
    void refresh();
    return transport.subscribe?.(() => void refresh());
  }, [transport]);
  const respond = async (approval: MobileApproval, optionId: string | null) => {
    if (operation.current || error) return;
    operation.current = true;
    setBusy(true);
    try {
      await transport.respondApproval(approval, optionId);
      if (transport.readStatus) {
        const nextStatus = await transport.readStatus();
        if (!nextStatus.paired) throw new Error("移动配对已失效");
        setStatus(nextStatus);
      }
      setApprovals(await transport.listApprovals());
      setError(null);
    } catch (reason) {
      setApprovals([]);
      setStatus(null);
      uncertain.current = true;
      const message = "审批结果待核实，请核对原会话后手动刷新。";
      setError(message + String(reason));
    } finally {
      operation.current = false;
      setBusy(false);
    }
  };
  return (
    <main className="mobile-approval-view" aria-label="移动端审批">
      <header>
        <span className="workspace-panel-kicker">AgentTerm Mobile</span>
        <h1>待处理审批</h1>
        <button
          type="button"
          disabled={busy}
          onClick={() => void refresh(true)}
        >
          刷新
        </button>
      </header>
      {error ? <p role="alert">{error}</p> : null}
      {status ? (
        <p aria-label="连接状态">
          连接已核实 · 待审批 {status.pendingApprovals} · 修订 {status.revision}
        </p>
      ) : null}
      {!approvals.length && !error ? <p>当前没有待处理审批。</p> : null}
      <ul>
        {approvals.map((approval) => (
          <li key={approval.requestId}>
            <p>{approval.prompt}</p>
            <small>会话 {approval.sessionId}</small>
            <div>
              {approval.options.map((option) => (
                <button
                  key={option.id}
                  type="button"
                  disabled={busy || !!error}
                  onClick={() => void respond(approval, option.id)}
                >
                  {option.label}
                </button>
              ))}
              <button
                type="button"
                disabled={busy || !!error}
                onClick={() => void respond(approval, null)}
              >
                拒绝
              </button>
            </div>
          </li>
        ))}
      </ul>
    </main>
  );
}
