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

export type ControlPlaneFailure =
  | "pairing-link-invalid"
  | "pairing-unavailable"
  | "invalid-response"
  | "connection-unknown"
  | "approval-not-submitted"
  | "approval-uncertain"
  | "approval-refresh-uncertain"
  | "approval-refresh-pairing";

export class ControlPlaneError extends Error {
  readonly code: ControlPlaneFailure;

  constructor(code: ControlPlaneFailure) {
    super(code);
    this.name = "ControlPlaneError";
    this.code = code;
  }
}

function controlPlaneFailureMessage(code: ControlPlaneFailure): string {
  switch (code) {
    case "pairing-link-invalid":
      return "移动审批入口无效，请在桌面重新生成配对链接。";
    case "pairing-unavailable":
      return "移动审批配对不可用，请在桌面重新生成配对链接。";
    case "invalid-response":
      return "移动审批入口响应无效，已停止自动请求；请手动核对，或在桌面重新生成配对链接。";
    case "approval-not-submitted":
      return "审批未提交，审批状态可能已变化；请手动核对后刷新。";
    case "approval-uncertain":
      return "审批结果待核实，已停止自动请求；请核对原会话后手动刷新，请勿重复提交。";
    case "approval-refresh-uncertain":
      return "审批回执已核实，但列表刷新失败，结果待核实；已停止自动请求，请手动核对，请勿重复提交。";
    case "approval-refresh-pairing":
      return "审批回执已核实，但移动配对不可用，列表未刷新；请在桌面重新生成链接，请勿重复提交。";
    default:
      return "连接状态未知，已停止自动请求；请核对原会话后手动刷新。";
  }
}

export function controlPlaneErrorMessage(reason: unknown): string {
  return controlPlaneFailureMessage(
    reason instanceof ControlPlaneError ? reason.code : "connection-unknown",
  );
}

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
  const [error, setError] = useState<ControlPlaneFailure | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [status, setStatus] = useState<MobileStatus | null>(null);
  const operation = useRef(false);
  const manualOnly = useRef(false);
  const fail = (code: ControlPlaneFailure) => {
    manualOnly.current = true;
    setApprovals([]);
    setStatus(null);
    setNotice(null);
    setError(code);
  };
  const refresh = async (manual = false) => {
    if (operation.current || (manualOnly.current && !manual)) return;
    operation.current = true;
    if (manual) setRefreshing(true);
    try {
      if (transport.readStatus) {
        const nextStatus = await transport.readStatus();
        if (!nextStatus.paired) {
          throw new ControlPlaneError("pairing-unavailable");
        }
        setStatus(nextStatus);
      }
      setApprovals(await transport.listApprovals());
      setError(null);
      if (manual) setNotice("连接已核实，待处理列表已刷新。");
    } catch (reason) {
      const code =
        reason instanceof ControlPlaneError
          ? reason.code
          : "connection-unknown";
      fail(code);
    } finally {
      operation.current = false;
      if (manual) setRefreshing(false);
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
    setNotice(null);
    let submitted = false;
    try {
      await transport.respondApproval(approval, optionId);
      submitted = true;
      let nextStatus: MobileStatus | null = null;
      if (transport.readStatus) {
        nextStatus = await transport.readStatus();
        if (!nextStatus.paired) {
          throw new ControlPlaneError("pairing-unavailable");
        }
      }
      const nextApprovals = await transport.listApprovals();
      if (nextStatus) setStatus(nextStatus);
      setApprovals(nextApprovals);
      setError(null);
      setNotice("审批已提交，待处理列表已刷新。");
    } catch (reason) {
      const code =
        reason instanceof ControlPlaneError
          ? reason.code
          : "connection-unknown";
      if (!submitted) {
        fail(
          code === "pairing-unavailable" || code === "approval-not-submitted"
            ? code
            : "approval-uncertain",
        );
      } else {
        fail(
          code === "pairing-unavailable"
            ? "approval-refresh-pairing"
            : "approval-refresh-uncertain",
        );
      }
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
          disabled={busy || refreshing}
          onClick={() => void refresh(true)}
        >
          {error ? "核对连接" : "刷新"}
        </button>
      </header>
      {error ? <p role="alert">{controlPlaneFailureMessage(error)}</p> : null}
      {notice ? <p role="status">{notice}</p> : null}
      {status ? (
        <p aria-label="连接状态">
          连接已核实 · 待审批 {approvals.length} · 修订 {status.revision}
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
