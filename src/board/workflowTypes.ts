export type WorkflowRole = "Planner" | "Coder" | "Reviewer";
export type WorkflowNodeKind = "session" | "bot";
export type WorkflowEdgeType = "handoff" | "parallel" | "merge" | "review_loop";
export type DirectionPermission =
  "read_only" | "write" | "coordinate" | "human_gate";

export type WorkflowBinding = {
  projectId: string;
  taskId: string;
  worktreeId: string;
  sessionId: string;
  expectedRevision: number;
};

export type WorkflowReadBinding = Omit<WorkflowBinding, "expectedRevision">;

export type WorkflowNode = {
  id: string;
  kind: WorkflowNodeKind;
  role: WorkflowRole;
  projectId: string;
  taskId: string;
  worktreeId: string;
  sessionId: string;
};

export type WorkflowEdge = {
  id: string;
  fromNodeId: string;
  toNodeId: string;
  edgeType: WorkflowEdgeType;
  directionPermission: DirectionPermission;
  requiresHumanApproval: boolean;
  authorized: boolean;
};

export type WorkflowGraph = {
  id: string;
  projectId: string;
  taskId: string;
  worktreeId: string;
  ownerSessionId: string;
  currentNodeId: string;
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
};

export type WorkflowEvent = {
  id: number | null;
  graphId: string;
  kind: string;
  edgeId: string | null;
  fromNodeId: string | null;
  toNodeId: string | null;
  sessionId: string;
  createdAt: number;
};

export type WorkflowGraphState = {
  graph: WorkflowGraph;
  events: WorkflowEvent[];
};

export type WorkflowSnapshot = {
  revision: number;
  graphs: WorkflowGraphState[];
};

export const WORKFLOW_EDGE_LABELS: Record<WorkflowEdgeType, string> = {
  handoff: "交接",
  parallel: "并行",
  merge: "人工放行",
  review_loop: "审阅返工",
};

export const WORKFLOW_PERMISSION_LABELS: Record<DirectionPermission, string> = {
  read_only: "只读",
  write: "写权限",
  coordinate: "协调",
  human_gate: "人工门禁",
};
