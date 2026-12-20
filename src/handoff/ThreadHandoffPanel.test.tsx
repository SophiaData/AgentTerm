// @vitest-environment jsdom
import { StrictMode } from "react";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ThreadHandoffPanel from "./ThreadHandoffPanel";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), writeText: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  writeText: mocks.writeText,
}));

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
  mocks.writeText.mockReset();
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

  it("keeps one handoff idempotency key across retries and rotates only after success or edits", async () => {
    const user = userEvent.setup();
    let createCalls = 0;
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "thread_handoff_list") return { revision: 3, items: [] };
      if (command === "thread_handoff_create") {
        createCalls += 1;
        if (createCalls === 1) throw new Error("transient");
        return { ...handoff, handoffId: `handoff:${createCalls}` };
      }
      throw new Error(`unexpected command ${command}`);
    });
    render(<ThreadHandoffPanel runs={[{ id: "run-1", status: "RUNNING" }]} />);
    await user.click(
      screen.getByRole("button", { name: "展开 Thread Handoff" }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("thread_handoff_list", {
        query: { limit: 50 },
      }),
    );
    await user.type(screen.getByLabelText("Handoff 任务目标"), "补齐 429 退避");
    const submit = screen.getByRole("button", { name: "生成可审阅 Handoff" });
    await user.click(submit);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "transient",
    );
    await user.click(submit);
    await waitFor(() => expect(createCalls).toBe(2));
    const keys = mocks.invoke.mock.calls
      .filter(([command]) => command === "thread_handoff_create")
      .map(([, args]) => args.request.idempotencyKey as string);
    expect(keys[0]).toMatch(/^ui-handoff:run-1:/);
    expect(keys[1]).toBe(keys[0]);
    await screen.findByText(/已生成 Handoff/);

    await user.type(screen.getByLabelText("Handoff 任务目标"), "第二轮交接");
    await user.click(
      screen.getByRole("button", { name: "生成可审阅 Handoff" }),
    );
    await waitFor(() => expect(createCalls).toBe(3));
    const afterEdit = mocks.invoke.mock.calls
      .filter(([command]) => command === "thread_handoff_create")
      .map(([, args]) => args.request.idempotencyKey as string);
    expect(afterEdit[2]).not.toBe(keys[0]);
  });

  it("copies a Markdown handoff summary for an audit entry", async () => {
    const user = userEvent.setup();
    mocks.writeText.mockResolvedValue(undefined);
    render(
      <StrictMode>
        <ThreadHandoffPanel runs={[{ id: "run-1", status: "RUNNING" }]} />
      </StrictMode>,
    );
    await user.click(
      screen.getByRole("button", { name: "展开 Thread Handoff" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "复制 Markdown 交接摘要" }),
    );
    await waitFor(() => expect(mocks.writeText).toHaveBeenCalledTimes(1));
    const markdown = mocks.writeText.mock.calls[0][0] as string;
    expect(markdown).toContain("# Thread Handoff：handoff:run-1:key-1");
    expect(markdown).toContain("补齐 429 退避");
    expect(markdown).toContain("agentterm/task-1");
    expect(markdown).toContain(
      "refs/agentterm/checkpoints/thread-1/loop-1 @ commit-diff",
    );
    expect(markdown).toContain("request_changes · 补充测试");
    expect(markdown).toContain("1. 不改变并发上限");
    expect(markdown).toContain("CODER → NEXT_THREAD");
    expect(await screen.findByText("已复制 Markdown 交接摘要")).toBeTruthy();
  });

  it("reports a copy failure without claiming the summary was copied", async () => {
    mocks.writeText.mockRejectedValue(new Error("clipboard denied"));
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: vi.fn().mockRejectedValue(new Error("browser denied")),
      },
      configurable: true,
    });
    render(<ThreadHandoffPanel runs={[{ id: "run-1", status: "RUNNING" }]} />);
    fireEvent.click(
      screen.getByRole("button", { name: "展开 Thread Handoff" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "复制 Markdown 交接摘要" }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain(
      "复制失败",
    );
    expect(screen.queryByText("已复制 Markdown 交接摘要")).toBeNull();
  });
});
