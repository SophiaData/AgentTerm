// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ThreadHandoffPanel from "./ThreadHandoffPanel";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

const handoff = {
  handoffId: "handoff:run-1:key-1",
  runId: "run-1",
  issueId: "issue-1",
  taskTitle: "遥测",
  worktreeId: "worktree-1",
  worktreePath: "/tmp/worktree",
  branch: "agentterm/task-1",
  checkpointRef: "refs/agentterm/checkpoints/thread-1/loop-1",
  checkpointCommit: "commit-diff",
  reviewerDecision: "request_changes",
  reviewerSummary: "补充测试",
  goal: "补齐 429 退避",
  constraints: ["不改变并发上限"],
  fromActor: "CODER",
  toActor: "NEXT_THREAD",
  createdAt: 1_700_000_000_000,
};

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.invoke.mockResolvedValue({ revision: 3, items: [handoff] });
});
afterEach(() => cleanup());

describe("ThreadHandoffPanel", () => {
  it("loads audit history only after the section is expanded", async () => {
    const user = userEvent.setup();
    render(<ThreadHandoffPanel runs={[{ id: "run-1", status: "RUNNING" }]} />);
    expect(mocks.invoke).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: "展开 Thread Handoff" }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("thread_handoff_list", {
        query: { limit: 50 },
      }),
    );
    expect(await screen.findByText("补齐 429 退避")).toBeTruthy();
    expect(
      screen.getByText("refs/agentterm/checkpoints/thread-1/loop-1"),
    ).toBeTruthy();
    expect(screen.getByText("补充测试", { exact: false })).toBeTruthy();
  });
});
