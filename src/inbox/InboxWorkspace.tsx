import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import ApprovalDrawer from "./ApprovalDrawer";
import type {
  ApprovalAction,
  InboxItem,
  InboxItemKind,
  InboxSnapshot,
} from "./types";

type Props = {
  onOpenWorkflow: () => void;
};

const KIND_LABELS: Record<InboxItemKind, string> = {
  WAITING_APPROVAL: "等待审批",
  INTERRUPTED: "已中断",
  CIRCUIT_PAUSED: "熔断暂停",
  PENDING_HIGH_RISK_ACTION: "高危动作",
};

const KIND_ORDER: InboxItemKind[] = [
  "PENDING_HIGH_RISK_ACTION",
  "WAITING_APPROVAL",
  "INTERRUPTED",
  "CIRCUIT_PAUSED",
];

function formatTime(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "时间未知";
  return new Date(value).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

function InboxWorkspace({ onOpenWorkflow }: Props) {
  const [snapshot, setSnapshot] = useState<InboxSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selectedApproval, setSelectedApproval] =
    useState<ApprovalAction | null>(null);
  const mountedRef = useRef(true);
  const requestSequence = useRef(0);
  const reloadTimer = useRef<number | null>(null);
  const hasSnapshotRef = useRef(false);

  const load = useCallback(async () => {
    const sequence = ++requestSequence.current;
    if (!hasSnapshotRef.current) setLoading(true);
    try {
      const next = await invoke<InboxSnapshot>("inbox_snapshot");
      if (!mountedRef.current || sequence !== requestSequence.current) return;
      hasSnapshotRef.current = true;
      setSnapshot(next);
      setError(null);
    } catch (cause) {
      if (!mountedRef.current || sequence !== requestSequence.current) return;
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (mountedRef.current && sequence === requestSequence.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisteners: UnlistenFn[] = [];
    mountedRef.current = true;
    const scheduleReload = () => {
      if (reloadTimer.current !== null) {
        window.clearTimeout(reloadTimer.current);
      }
      reloadTimer.current = window.setTimeout(() => {
        reloadTimer.current = null;
        void load();
      }, 30);
    };
    Promise.all([
      listen("inbox:changed", scheduleReload),
      listen("workflow:changed", scheduleReload),
    ])
      .then((stops) => {
        if (disposed) {
          stops.forEach((stop) => stop());
          return;
        }
        unlisteners = stops;
        void load();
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
      if (reloadTimer.current !== null) {
        window.clearTimeout(reloadTimer.current);
      }
      unlisteners.forEach((stop) => stop());
    };
  }, [load]);

  const approvalsById = useMemo(
    () =>
      new Map(
        (snapshot?.approvals ?? []).map((approval) => [
          approval.approvalId,
          approval,
        ]),
      ),
    [snapshot?.approvals],
  );
  const counts = useMemo(() => {
    const result: Record<InboxItemKind, number> = {
      WAITING_APPROVAL: 0,
      INTERRUPTED: 0,
      CIRCUIT_PAUSED: 0,
      PENDING_HIGH_RISK_ACTION: 0,
    };
    (snapshot?.items ?? []).forEach((item) => {
      result[item.kind] += 1;
    });
    return result;
  }, [snapshot?.items]);

  function openItem(item: InboxItem) {
    const approval = item.approvalId
      ? approvalsById.get(item.approvalId)
      : undefined;
    if (approval?.status === "PENDING") {
      setSelectedApproval(approval);
    }
  }

  return (
    <section
      className="at-space inbox-space"
      aria-labelledby="inbox-space-title"
    >
      <div className="at-space-heading">
        <div>
          <span className="at-kicker">Needs you</span>
          <h1 id="inbox-space-title">Inbox</h1>
        </div>
        <button
          type="button"
          className="at-subtle-button"
          disabled={loading}
          onClick={() => void load()}
        >
          {loading ? "刷新中…" : "刷新"}
        </button>
      </div>
      <div className="inbox-summary" aria-label="待办统计">
        {KIND_ORDER.map((kind) => (
          <div key={kind} data-kind={kind}>
            <span>{KIND_LABELS[kind]}</span>
            <strong>{counts[kind]}</strong>
          </div>
        ))}
      </div>
      {error ? (
        <div className="at-inline-error" role="alert">
          <strong>Inbox 加载失败</strong>
          <span>{error}</span>
          <button
            type="button"
            className="at-subtle-button"
            onClick={() => void load()}
          >
            重试
          </button>
        </div>
      ) : null}
      {loading && !snapshot ? (
        <div
          className="inbox-list inbox-skeleton"
          role="status"
          aria-label="正在加载 Inbox"
        >
          <span />
          <span />
          <span />
        </div>
      ) : null}
      {!loading && snapshot && snapshot.items.length === 0 && !error ? (
        <div className="at-empty-state">
          <strong>当前没有需要你决策的事项</strong>
          <p>等待审批、故障中断、预算熔断和待确认高危动作会集中出现在这里。</p>
        </div>
      ) : null}
      {snapshot?.items.length ? (
        <ol className="inbox-list">
          {snapshot.items.map((item) => {
            const approval = item.approvalId
              ? approvalsById.get(item.approvalId)
              : undefined;
            const actionable =
              approval?.status === "PENDING" && selectedApproval === null;
            return (
              <li key={item.id} data-kind={item.kind}>
                <div className="inbox-item-heading">
                  <span className="inbox-kind">{KIND_LABELS[item.kind]}</span>
                  <time
                    dateTime={
                      Number.isFinite(item.createdAt) && item.createdAt > 0
                        ? new Date(item.createdAt).toISOString()
                        : undefined
                    }
                  >
                    {formatTime(item.createdAt)}
                  </time>
                </div>
                <strong>{item.title}</strong>
                <p>{item.detail}</p>
                <div className="inbox-item-meta">
                  {item.runId ? <code>{item.runId}</code> : null}
                  {item.reason ? <span>{item.reason}</span> : null}
                </div>
                {actionable ? (
                  <button
                    type="button"
                    className="at-subtle-button"
                    onClick={() => openItem(item)}
                  >
                    查看审批
                  </button>
                ) : !item.approvalId ? (
                  <button
                    type="button"
                    className="at-subtle-button"
                    onClick={onOpenWorkflow}
                  >
                    打开 Workflow
                  </button>
                ) : null}
              </li>
            );
          })}
        </ol>
      ) : null}
      {selectedApproval ? (
        <ApprovalDrawer
          approval={selectedApproval}
          onClose={() => setSelectedApproval(null)}
          onDecided={() => {
            setSelectedApproval(null);
            void load();
          }}
        />
      ) : null}
    </section>
  );
}

export default memo(InboxWorkspace);
