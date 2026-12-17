import { useEffect, useState } from "react";

export type MobileApproval = {
  requestId: string;
  sessionId: string;
  prompt: string;
  options: { id: string; label: string }[];
  revision: number;
};

export type ControlPlaneTransport = {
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
  const refresh = async () => {
    try {
      setApprovals(await transport.listApprovals());
      setError(null);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };
  useEffect(() => {
    void refresh();
    return transport.subscribe?.(() => void refresh());
  }, [transport]);
  const respond = async (approval: MobileApproval, optionId: string | null) => {
    try {
      await transport.respondApproval(approval, optionId);
      await refresh();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };
  return (
    <main className="mobile-approval-view" aria-label="移动端审批">
      <header>
        <span className="workspace-panel-kicker">AgentTerm Mobile</span>
        <h1>待处理审批</h1>
        <button type="button" onClick={() => void refresh()}>
          刷新
        </button>
      </header>
      {error ? <p role="alert">{error}</p> : null}
      {!approvals.length && !error ? <p>当前没有待处理审批。</p> : null}
      <ul>
        {approvals.map((approval) => (
          <li key={approval.requestId}>
            <p>{approval.prompt}</p>
            <small>会话 {approval.sessionId}</small>
            <div>
              {approval.options.map((option, index) => (
                <button
                  key={option.id}
                  type="button"
                  onClick={() => void respond(approval, option.id)}
                >
                  {index === 0 ? `${option.label} (Alt+Y)` : option.label}
                </button>
              ))}
              <button
                type="button"
                onClick={() => void respond(approval, null)}
              >
                拒绝 (Alt+N)
              </button>
            </div>
          </li>
        ))}
      </ul>
    </main>
  );
}
