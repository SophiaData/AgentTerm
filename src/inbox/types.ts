import type { WorkflowRun } from "../board/botCommsTypes";

export type ApprovalStatus = "PENDING" | "APPROVED" | "REJECTED";

export type ApprovalAction = {
  approvalId: string;
  runId: string;
  issueId: string;
  worktreeId: string;
  actionType: string;
  command: string;
  status: ApprovalStatus;
  leaseEpoch: number;
  idempotencyKey: string;
  decisionIdempotencyKey: string | null;
  requestedAt: number;
  decidedAt: number | null;
  decidedBy: string | null;
};

export type ApprovalDecisionResult = {
  approval: ApprovalAction;
  run: WorkflowRun;
  leaseEpoch: number;
  duplicate: boolean;
  comm: {
    commId: string;
  };
};

export type InboxItemKind =
  | "WAITING_APPROVAL"
  | "INTERRUPTED"
  | "CIRCUIT_PAUSED"
  | "PENDING_HIGH_RISK_ACTION";

export type InboxItem = {
  id: string;
  kind: InboxItemKind;
  title: string;
  detail: string;
  runId: string | null;
  taskId: string | null;
  worktreeId: string | null;
  approvalId: string | null;
  reason: string | null;
  createdAt: number;
};

export type InboxSnapshot = {
  revision: number;
  items: InboxItem[];
  approvals: ApprovalAction[];
  runs: WorkflowRun[];
};
