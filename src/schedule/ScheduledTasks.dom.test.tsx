// @vitest-environment jsdom

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import ScheduledTasks from "./ScheduledTasks";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn<(name: string, callback: () => void) => Promise<() => void>>(
    async () => () => undefined,
  ),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

afterEach(() => {
  cleanup();
  invoke.mockReset();
  listen.mockClear();
});

const task = {
  id: "task-1",
  name: "每日进展",
  projectPath: "E:\\AgentTerm",
  toolId: "codex",
  model: null,
  prompt: "汇总进展",
  intervalMinutes: 1440,
  schedule: { kind: "daily", hour: 9, minute: 0 },
  timeoutMinutes: 20,
  enabled: false,
  approvalPending: true,
  nextRunAtMs: Date.now() + 60_000,
  runs: [],
  sourceSessionId: "session-1",
};

describe("ScheduledTasks interactions", () => {
  it("requires explicit enable for an Agent-created task", async () => {
    invoke
      .mockResolvedValueOnce([[task], null])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce([[task], null]);
    const user = userEvent.setup();
    render(<ScheduledTasks onClose={vi.fn()} onNotice={vi.fn()} />);

    expect(await screen.findByText("待确认")).toBeTruthy();
    // A pending draft must not be runnable from the panel either; the backend
    // rejects it as well, so both layers agree.
    expect(
      (screen.getByRole("button", { name: "立即运行" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    await user.click(screen.getByRole("button", { name: "确认启用" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("set_scheduled_task_enabled", {
        id: "task-1",
        enabled: true,
      }),
    );
  });

  it("asks before permanently deleting a task", async () => {
    invoke
      .mockResolvedValueOnce([
        [{ ...task, enabled: true, approvalPending: false }],
        null,
      ])
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce([
        [{ ...task, enabled: true, approvalPending: false }],
        null,
      ]);
    const user = userEvent.setup();
    render(<ScheduledTasks onClose={vi.fn()} onNotice={vi.fn()} />);

    await user.click(await screen.findByRole("button", { name: "删除" }));
    expect(invoke).not.toHaveBeenCalledWith("remove_scheduled_task", {
      id: "task-1",
    });
    expect(screen.getByRole("alert").textContent).toContain("永久删除");
    await user.click(screen.getByRole("button", { name: "确认删除" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("remove_scheduled_task", {
        id: "task-1",
      }),
    );
  });

  it("reports refresh failure separately after a successful command", async () => {
    invoke
      .mockResolvedValueOnce([
        [{ ...task, enabled: true, approvalPending: false }],
        null,
      ])
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error("disk busy"));
    const user = userEvent.setup();
    render(<ScheduledTasks onClose={vi.fn()} onNotice={vi.fn()} />);

    await user.click(await screen.findByRole("button", { name: "暂停" }));
    expect(
      await screen.findByText(/操作已成功，但无法刷新任务列表/),
    ).toBeTruthy();
    expect(screen.queryByText(/定时任务操作失败/)).toBeNull();
  });

  it("offers a stop action while a run is in flight", async () => {
    invoke
      .mockResolvedValueOnce([
        [{ ...task, enabled: true, approvalPending: false }],
        task.id,
      ])
      .mockResolvedValueOnce(true)
      .mockResolvedValueOnce([
        [{ ...task, enabled: true, approvalPending: false }],
        null,
      ]);
    const user = userEvent.setup();
    render(<ScheduledTasks onClose={vi.fn()} onNotice={vi.fn()} />);

    expect(await screen.findByText("正在运行…")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "停止运行" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("cancel_scheduled_task", {
        id: task.id,
      }),
    );
  });

  it("does not report a stop when the displayed task already ended", async () => {
    invoke
      .mockResolvedValueOnce([[task], task.id])
      .mockResolvedValueOnce(false)
      .mockResolvedValueOnce([[task], null]);
    const onNotice = vi.fn();
    const user = userEvent.setup();
    render(<ScheduledTasks onClose={vi.fn()} onNotice={onNotice} />);

    await user.click(await screen.findByRole("button", { name: "停止运行" }));
    expect(screen.queryByText("正在运行…")).toBeNull();
    expect(onNotice).not.toHaveBeenCalled();
  });

  it("ignores an obsolete load failure after a newer successful refresh", async () => {
    let rejectOld!: (error: Error) => void;
    const old = new Promise<never>((_resolve, reject) => {
      rejectOld = reject;
    });
    const onNotice = vi.fn();
    invoke.mockReturnValueOnce(old);
    render(<ScheduledTasks onClose={vi.fn()} onNotice={onNotice} />);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("scheduled_tasks_snapshot");
      expect(listen).toHaveBeenCalled();
    });

    invoke.mockResolvedValueOnce([[task], null]);
    listen.mock.calls[0][1]();
    expect(await screen.findByText(task.name)).toBeTruthy();
    await act(async () => rejectOld(new Error("obsolete error")));
    expect(screen.queryByText("obsolete error")).toBeNull();
  });

  it("shows immutable Playbook binding and run provenance without editing it", async () => {
    const binding = {
      playbookId: "pb-1",
      version: 2,
      revision: 4,
      parameters: { project: "数据仓库" },
      parametersSha256: "a".repeat(64),
      templateSha256: "b".repeat(64),
      promptSha256: "c".repeat(64),
    };
    const traced = {
      ...task,
      enabled: true,
      approvalPending: false,
      prompt: "汇总 数据仓库 的发布状态",
      playbook: binding,
      runs: [
        {
          startedAtMs: 10,
          finishedAtMs: 20,
          status: "成功",
          exitCode: 0,
          output: "done",
          playbook: {
            ...binding,
            prompt: "汇总 数据仓库 的发布状态",
          },
        },
      ],
    };
    invoke.mockResolvedValueOnce([[traced], null]);
    render(<ScheduledTasks onClose={vi.fn()} onNotice={vi.fn()} />);

    expect(
      (await screen.findAllByText(/Playbook pb-1 · v2 · r4/)).length,
    ).toBeGreaterThanOrEqual(2);
    expect(
      screen.getByText(/参数摘要 aaaaaaaaaaaa · 指令摘要 cccccccccccc/),
    ).toBeTruthy();
    expect(
      screen.getAllByText("汇总 数据仓库 的发布状态").length,
    ).toBeGreaterThanOrEqual(2);
  });
});
