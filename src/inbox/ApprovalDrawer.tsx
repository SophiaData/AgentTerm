import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isImeComposing } from "../keyboard";
import type { ApprovalAction, ApprovalDecisionResult } from "./types";

type Props = {
  approval: ApprovalAction;
  onClose: () => void;
  onDecided: () => void;
};

const ACTION_LABELS: Record<string, string> = {
  git_push: "Git Push",
  gh_pr_create: "GitHub Pull Request",
  gh_release_create: "GitHub Release",
  package_publish: "Package Publish",
  image_publish: "Container Image Push",
};

function ctaLabel(actionType: string): string {
  switch (actionType) {
    case "git_push":
      return "Approve & Push";
    case "gh_pr_create":
      return "Approve & Create PR";
    case "gh_release_create":
      return "Approve & Release";
    case "package_publish":
      return "Approve & Publish";
    case "image_publish":
      return "Approve & Push";
    default:
      return "Approve action";
  }
}

export default function ApprovalDrawer({
  approval,
  onClose,
  onDecided,
}: Props) {
  const [busy, setBusy] = useState<"approve" | "reject" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const actionLabel = ACTION_LABELS[approval.actionType] ?? approval.actionType;
  const primaryLabel = useMemo(
    () => ctaLabel(approval.actionType),
    [approval.actionType],
  );

  useEffect(() => {
    const escape = (event: KeyboardEvent) => {
      if (isImeComposing(event)) return;
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (!busy) onClose();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [busy, onClose]);

  async function decide(approve: boolean) {
    if (busy) return;
    setBusy(approve ? "approve" : "reject");
    setError(null);
    try {
      await invoke<ApprovalDecisionResult>("workflow_decide_approval", {
        request: {
          approvalId: approval.approvalId,
          approve,
          leaseEpoch: approval.leaseEpoch,
          idempotencyKey: `approval:${approval.approvalId}:${
            approve ? "approve" : "reject"
          }`,
          decidedBy: "HUMAN",
        },
      });
      onDecided();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(null);
    }
  }

  return (
    <div
      className="at-approval-backdrop"
      onClick={(event) => {
        if (event.target === event.currentTarget && !busy) onClose();
      }}
    >
      <aside
        className="at-approval-drawer"
        role="dialog"
        aria-modal="true"
        aria-labelledby="approval-drawer-title"
      >
        <div className="at-drawer-heading">
          <div>
            <span className="at-kicker">High-risk gate</span>
            <strong id="approval-drawer-title">人工审批</strong>
          </div>
          <button
            type="button"
            className="at-icon-button"
            aria-label="关闭审批抽屉"
            disabled={busy !== null}
            onClick={onClose}
          >
            ×
          </button>
        </div>
        <div className="at-approval-body">
          <dl className="at-approval-facts">
            <div>
              <dt>动作</dt>
              <dd>{actionLabel}</dd>
            </div>
            <div>
              <dt>Run</dt>
              <dd>
                <code>{approval.runId}</code>
              </dd>
            </div>
            <div>
              <dt>Worktree</dt>
              <dd>
                <code>{approval.worktreeId}</code>
              </dd>
            </div>
            <div>
              <dt>Lease epoch</dt>
              <dd>{approval.leaseEpoch}</dd>
            </div>
          </dl>
          <section className="at-approval-command" aria-label="待执行命令">
            <span className="at-kicker">Controlled command</span>
            <code>{approval.command}</code>
          </section>
          <p className="at-approval-note">
            批准后才会恢复工作流并执行该受控动作；未审批的 push、PR
            创建和发布操作不会自动执行。
          </p>
          {error ? (
            <div className="at-inline-error" role="alert">
              {error}
            </div>
          ) : null}
        </div>
        <div className="at-approval-actions">
          <button
            type="button"
            className="at-subtle-button at-approval-reject"
            disabled={busy !== null}
            onClick={() => void decide(false)}
          >
            {busy === "reject" ? "正在驳回…" : "Reject"}
          </button>
          <button
            type="button"
            className="at-approval-primary-cta"
            disabled={busy !== null}
            onClick={() => void decide(true)}
          >
            {busy === "approve" ? "正在执行…" : primaryLabel}
          </button>
        </div>
      </aside>
    </div>
  );
}
