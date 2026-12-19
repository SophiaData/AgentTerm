export type WorktreeInfo = {
  id: string;
  projectId: string;
  projectPath: string;
  path: string;
  branch: string;
  baseSha: string;
  status: string;
};

export type DiffLine = {
  kind: "add" | "del" | "context" | "meta";
  oldLine?: number | null;
  newLine?: number | null;
  text: string;
};

export type DiffHunk = {
  header: string;
  lines: DiffLine[];
};

export type DiffFile = {
  path: string;
  hunks: DiffHunk[];
};

export type WorktreeAnnotation = {
  filePath: string;
  line: number;
  side: "old" | "new";
  text: string;
};

export type WorktreeReview = {
  worktree: WorktreeInfo;
  files: DiffFile[];
  untrackedFiles: string[];
  annotations: WorktreeAnnotation[];
};

export type WorktreeReviewLocation = {
  filePath: string;
  line: number;
  side?: "old" | "new";
};

export type WorktreeReviewRequest = {
  projectId: string;
  worktreeId: string;
  path: string;
  branch: string;
  runId?: string;
  location?: WorktreeReviewLocation;
};

export type WorktreeReviewTarget = WorktreeReviewRequest & {
  requestId: number;
};
