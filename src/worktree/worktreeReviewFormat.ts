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
