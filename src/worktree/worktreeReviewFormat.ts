import type { DiffLine } from "./types";

export type ReviewScope = "unstaged" | "loopCheckpoint" | "branchBase";

export const REVIEW_SCOPES: ReadonlyArray<readonly [ReviewScope, string]> = [
  ["unstaged", "Uncommitted"],
  ["loopCheckpoint", "Loop Checkpoint"],
  ["branchBase", "Branch vs Base"],
];

// Matches the daemon's `limit` clamp; `bot_comms_list` also caps workflow_runs.
export const WORKTREE_RUN_LOOKUP_LIMIT = 200;

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function emptyDiffText(scope: ReviewScope): string {
  switch (scope) {
    case "loopCheckpoint":
      return "当前 Worktree 还没有 AgentTerm Loop Checkpoint。";
    case "branchBase":
      return "当前分支相对 Base 没有 Diff，或尚未记录可验证的 Base SHA。";
    default:
      return "当前没有未提交 Diff。";
  }
}

export function lineSide(line: DiffLine): "old" | "new" {
  return line.newLine ? "new" : "old";
}

export function lineHasSide(line: DiffLine, side: "old" | "new"): boolean {
  return side === "old" ? line.oldLine != null : line.newLine != null;
}

export function highlightedLineNumber(line: DiffLine, side?: "old" | "new") {
  return side === "old"
    ? line.oldLine
    : side === "new"
      ? line.newLine
      : (line.newLine ?? line.oldLine);
}
