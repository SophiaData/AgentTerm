import type { WorkflowRun } from "./botCommsTypes";
import type { WorkflowAdmission } from "../workbenchState";

export type BoardStatus =
  "Todo" | "InProgress" | "InReview" | "Blocked" | "Done";

export type AttemptRole = "Planner" | "Coder" | "Reviewer";

export const TASK_PRIORITIES = ["urgent", "high", "normal", "low"] as const;
export type TaskPriority = (typeof TASK_PRIORITIES)[number];
export const TASK_PRIORITY_LABELS: Record<TaskPriority, string> = {
  urgent: "紧急",
  high: "高",
  normal: "普通",
  low: "低",
};

export type TaskAssignee = { kind: "person" | "agent"; name: string };
export const TASK_ASSIGNEE_LABELS = { person: "人员", agent: "Agent" };

export type AttemptStatus =
  "Running" | "Reported" | "Failed" | "Blocked" | "Exited" | "Interrupted";

export type BoardTask = {
  id: string;
  projectId: string;
  title: string;
  sourceSystem?: string | null;
  sourceTaskId?: string | null;
  sourceDescription?: string | null;
  sourceUrl?: string | null;
  priority?: TaskPriority;
  assignee?: TaskAssignee | null;
  status: BoardStatus;
  maxReviewRounds: number;
  reviewRound: number;
  humanApproved: boolean;
  activeAttemptId: string | null;
  writerLeaseId: string | null;
  createdAt: number;
  updatedAt: number;
};

export type WorktreeRecord = {
  id: string;
  taskId: string;
  path: string;
  branch: string;
  writerLeaseId: string | null;
  archived: boolean;
};

export type AttemptRecord = {
  id: string;
  taskId: string;
  worktreeId: string;
  role: AttemptRole;
  status: AttemptStatus;
  sessionId: string | null;
  summary: string;
  startedAt: number;
  endedAt: number | null;
};

export type TaskEvent = {
  id: number | null;
  taskId: string;
  worktreeId: string | null;
  attemptId: string | null;
  kind: string;
  payload: string;
  createdAt: number;
};

export type ReviewComment = {
  id: number | null;
  taskId: string;
  worktreeId: string;
  attemptId: string | null;
  filePath: string;
  line: number;
  side: string;
  body: string;
  authorRole: AttemptRole;
  createdAt: number;
};

export type BoardSnapshot = {
  revision: number;
  schemaVersion: number;
  tasks: BoardTask[];
  worktrees: WorktreeRecord[];
  attempts: AttemptRecord[];
  taskEvents: TaskEvent[];
  reviewComments: ReviewComment[];
  taskDependencies?: Record<string, string[]>;
  parallelGroups?: ParallelWorkflowGroup[];
  workflowAdmission?: WorkflowAdmission | null;
};

export type ParallelWorkflowGroup = {
  groupId: string;
  taskId: string;
  released: boolean;
  runs: [WorkflowRun, WorkflowRun];
};

export const BOARD_STATUS_LABELS: Record<BoardStatus, string> = {
  Todo: "Todo",
  InProgress: "In Progress",
  InReview: "In Review",
  Blocked: "Blocked",
  Done: "Done",
};

export function activeAttemptFor(
  task: BoardTask,
  attempts: AttemptRecord[],
): AttemptRecord | undefined {
  return (
    attempts.find((attempt) => attempt.id === task.activeAttemptId) ??
    attempts.at(-1)
  );
}

export function isAwaitingHumanReview(task: BoardTask): boolean {
  return (
    !task.humanApproved &&
    (task.status === "InReview" || task.status === "Blocked")
  );
}
