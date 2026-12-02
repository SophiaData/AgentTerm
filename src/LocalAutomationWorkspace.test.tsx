// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import LocalAutomationWorkspace from "./LocalAutomationWorkspace";
import type { ScheduledTask } from "./schedule/types";

const { invoke, listen } = vi.hoisted(() => ({
  invoke:
    vi.fn<
      (command: string, args?: Record<string, unknown>) => Promise<unknown>
    >(),
  listen: vi.fn<(event: string, callback: () => void) => Promise<() => void>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

const snapshotCommand = "scheduled_tasks_snapshot";
const task: ScheduledTask = {
  id: "summary",
  name: "日汇总",
  projectPath: "示例项目",
  toolId: "codex",
  model: null,
  prompt: "汇总本日记录",
  enabled: true,
  schedule: { kind: "daily", hour: 9, minute: 0 },
  nextRunAtMs: Date.UTC(2026, 11, 2, 9),
  timeoutMinutes: 5,
  runs: [],
};
const pending = { ...task, approvalPending: true, enabled: false };
const paused = { ...task, enabled: false };
type Snapshot = [ScheduledTask[], string | null];

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function detail() {
  return within(screen.getByRole("complementary", { name: "详情" }));
}

async function selectTask() {
  fireEvent.click(await screen.findByRole("button", { name: /日汇总/ }));
}

beforeEach(() => {
  listen.mockResolvedValue(() => undefined);
});
afterEach(() => {
  cleanup();
  invoke.mockReset();
  listen.mockReset();
  vi.useRealTimers();
});

it("uses the atomic snapshot and existing manager; approval, pause and re-enable call the native command", async () => {
  invoke
    .mockResolvedValueOnce([[pending], null])
    .mockResolvedValueOnce(task)
    .mockResolvedValueOnce([[task], null])
    .mockResolvedValueOnce(paused)
    .mockResolvedValueOnce([[paused], null])
    .mockResolvedValueOnce(task)
    .mockResolvedValueOnce([[task], null]);
  const manage = vi.fn();
  render(<LocalAutomationWorkspace onManageSchedules={manage} />);
  await selectTask();
  fireEvent.click(screen.getByRole("button", { name: "管理定时任务" }));
  expect(manage).toHaveBeenCalledOnce();
  fireEvent.click(detail().getByRole("button", { name: "立即运行" }));
  expect(invoke.mock.calls).toEqual([[snapshotCommand]]);
  fireEvent.click(detail().getByRole("button", { name: "确认启用" }));
  fireEvent.click(await detail().findByRole("button", { name: "暂停" }));
  fireEvent.click(await detail().findByRole("button", { name: "启用" }));
  expect(await detail().findByRole("button", { name: "暂停" })).toBeTruthy();
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: true }],
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: false }],
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: true }],
    [snapshotCommand],
  ]);
});

it("runs an approved paused task once and shows only the result later recorded by Rust", async () => {
  const receipt = {
    status: "失败",
    output: "未取得进程退出码",
    exitCode: null,
    startedAtMs: 1_000_000,
    finishedAtMs: 1_002_000,
  };
  const command = deferred<ScheduledTask>();
  invoke
    .mockResolvedValueOnce([[paused], null])
    .mockReturnValueOnce(command.promise)
    .mockResolvedValueOnce([[paused], task.id])
    .mockResolvedValueOnce(true)
    .mockResolvedValueOnce([[paused], task.id])
    .mockResolvedValueOnce([[{ ...paused, runs: [receipt] }], null]);
  render(<LocalAutomationWorkspace onManageSchedules={vi.fn()} />);
  await selectTask();
  const run = detail().getByRole("button", { name: "立即运行" });
  act(() => {
    fireEvent.click(run);
    fireEvent.click(run);
  });
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["run_scheduled_task_now", { id: task.id }],
  ]);
  expect(detail().getByText("暂无回执")).toBeTruthy();
  await act(async () => command.resolve(paused));
  expect(detail().getByText("已暂停")).toBeTruthy();
  expect(detail().getByText("运行中")).toBeTruthy();
  expect(detail().getByText("暂无回执")).toBeTruthy();
  await act(async () => {
    fireEvent.click(detail().getByRole("button", { name: "停止运行" }));
  });
  expect(invoke).toHaveBeenCalledWith("cancel_scheduled_task", { id: task.id });
  expect(screen.getByRole("status").textContent).toContain("已请求停止");
  expect(detail().getByText("运行中")).toBeTruthy();
  expect(listen.mock.calls[0][0]).toBe("scheduled-tasks-changed");
  await act(async () => listen.mock.calls[0][1]());
  expect(detail().queryByRole("button", { name: "停止运行" })).toBeNull();
  expect(
    detail().getByText("最近回执").nextElementSibling?.textContent,
  ).toContain("失败");
  const log = detail().getByRole("region", { name: "运行日志" });
  expect(log.querySelector("pre")?.textContent).toBe(receipt.output);
  expect(screen.queryByText("成功")).toBeNull();
});

it("handles a lost stop race without claiming cancellation", async () => {
  invoke
    .mockResolvedValueOnce([[task], task.id])
    .mockResolvedValueOnce(false)
    .mockResolvedValueOnce([[task], null]);
  render(<LocalAutomationWorkspace onManageSchedules={vi.fn()} />);
  await selectTask();
  fireEvent.click(detail().getByRole("button", { name: "停止运行" }));
  expect(await screen.findByText(/当前已无此运行/)).toBeTruthy();
  expect(detail().queryByRole("button", { name: "停止运行" })).toBeNull();
  expect(screen.queryByText(/已请求停止/)).toBeNull();
});

it("preserves backend approval rejection and reconciles the task before another operation", async () => {
  invoke
    .mockResolvedValueOnce([[task], null])
    .mockRejectedValueOnce(new Error("任务尚未确认启用"))
    .mockResolvedValueOnce([[pending], null]);
  render(<LocalAutomationWorkspace onManageSchedules={vi.fn()} />);
  await selectTask();
  fireEvent.click(detail().getByRole("button", { name: "立即运行" }));
  expect((await screen.findByRole("alert")).textContent).toContain(
    "任务尚未确认启用",
  );
  expect(await detail().findByText("待审批")).toBeTruthy();
  fireEvent.click(detail().getByRole("button", { name: "立即运行" }));
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["run_scheduled_task_now", { id: task.id }],
    [snapshotCommand],
  ]);
});

it("retries only the failed read after a successful mutation", async () => {
  invoke
    .mockRejectedValueOnce(new Error("初次读取失败"))
    .mockResolvedValueOnce([[task], null])
    .mockResolvedValueOnce(paused)
    .mockRejectedValueOnce(new Error("磁盘忙"))
    .mockResolvedValueOnce([[paused], null]);
  render(<LocalAutomationWorkspace onManageSchedules={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新加载" }));
  await selectTask();
  fireEvent.click(detail().getByRole("button", { name: "暂停" }));
  expect((await screen.findByRole("alert")).textContent).toContain("磁盘忙");
  expect(screen.getByRole("status").textContent).toContain("已暂停调度");
  expect(screen.queryByText(/操作失败/)).toBeNull();
  expect(screen.queryByRole("button", { name: "立即运行" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "重新加载" }));
  expect(await screen.findByRole("button", { name: "启用" })).toBeTruthy();
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: false }],
    [snapshotCommand],
    [snapshotCommand],
  ]);
});

it("sends remove only after confirming the named task, then reads the list again", async () => {
  invoke
    .mockResolvedValueOnce([[task], null])
    .mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce([[], null]);
  render(<LocalAutomationWorkspace onManageSchedules={vi.fn()} />);
  await selectTask();
  fireEvent.click(detail().getByRole("button", { name: "删除" }));
  fireEvent.click(detail().getByRole("button", { name: "取消" }));
  expect(invoke.mock.calls).toEqual([[snapshotCommand]]);
  fireEvent.click(detail().getByRole("button", { name: "删除" }));
  fireEvent.click(detail().getByRole("button", { name: "确认删除" }));
  expect(await screen.findByText("还没有自动化任务")).toBeTruthy();
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["remove_scheduled_task", { id: task.id }],
    [snapshotCommand],
  ]);
});

it("stops reads and subscriptions while hidden, reconciles on return, and discards stale events and reads", async () => {
  vi.useFakeTimers();
  const oldRead = deferred<Snapshot>();
  const nextRead = deferred<Snapshot>();
  const detached = vi.fn();
  listen.mockResolvedValueOnce(detached);
  invoke
    .mockResolvedValueOnce([[task], null])
    .mockReturnValueOnce(oldRead.promise)
    .mockReturnValueOnce(nextRead.promise)
    .mockResolvedValueOnce([[paused], null]);
  const manage = vi.fn();
  const view = render(
    <LocalAutomationWorkspace visible={false} onManageSchedules={manage} />,
  );
  await act(async () => vi.advanceTimersByTimeAsync(10000));
  expect(invoke).not.toHaveBeenCalled();
  expect(listen).not.toHaveBeenCalled();
  await act(async () =>
    view.rerender(
      <LocalAutomationWorkspace visible onManageSchedules={manage} />,
    ),
  );
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "汇总" },
  });
  fireEvent.click(screen.getByRole("button", { name: /日汇总/ }));
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(invoke).toHaveBeenCalledTimes(2);
  const oldEvent = listen.mock.calls[0][1];
  view.rerender(
    <LocalAutomationWorkspace visible={false} onManageSchedules={manage} />,
  );
  expect(detached).toHaveBeenCalledOnce();
  expect(screen.queryByRole("region", { name: "自动化工作区" })).toBeNull();
  oldEvent();
  await act(async () => vi.advanceTimersByTimeAsync(20000));
  expect(invoke).toHaveBeenCalledTimes(2);

  view.rerender(
    <LocalAutomationWorkspace visible onManageSchedules={manage} />,
  );
  expect(listen).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("status").textContent).toContain("正在读取");
  expect(screen.queryByRole("button", { name: "暂停" })).toBeNull();
  await act(async () => nextRead.resolve([[paused], task.id]));
  expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe(
    "汇总",
  );
  expect(detail().getByText("运行中")).toBeTruthy();
  await act(async () => oldRead.reject(new Error("过期快照")));
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(detail().queryByText("运行中")).toBeNull();
  expect(invoke.mock.calls).toEqual(
    Array.from({ length: 4 }, () => [snapshotCommand]),
  );
});

it("detaches a late subscription and reconciles a command completed while hidden on the next visit", async () => {
  const command = deferred<ScheduledTask>();
  const oldSubscription = deferred<() => void>();
  const detached = vi.fn();
  listen.mockReturnValueOnce(oldSubscription.promise);
  invoke
    .mockResolvedValueOnce([[task], null])
    .mockReturnValueOnce(command.promise)
    .mockResolvedValueOnce([[paused], null]);
  const manage = vi.fn();
  const view = render(<LocalAutomationWorkspace onManageSchedules={manage} />);
  await selectTask();
  fireEvent.click(detail().getByRole("button", { name: "暂停" }));
  view.rerender(
    <LocalAutomationWorkspace visible={false} onManageSchedules={manage} />,
  );
  await act(async () => {
    oldSubscription.resolve(detached);
    command.resolve(paused);
  });
  expect(detached).toHaveBeenCalledOnce();
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: false }],
  ]);
  view.rerender(
    <LocalAutomationWorkspace visible onManageSchedules={manage} />,
  );
  expect(await screen.findByRole("button", { name: "启用" })).toBeTruthy();
  expect(invoke.mock.calls.at(-1)).toEqual([snapshotCommand]);
});

it("unlocks against the current visit even when an older post-command snapshot is still pending", async () => {
  const oldRefresh = deferred<Snapshot>();
  invoke
    .mockResolvedValueOnce([[task], null])
    .mockResolvedValueOnce(paused)
    .mockReturnValueOnce(oldRefresh.promise)
    .mockResolvedValueOnce([[paused], null])
    .mockResolvedValueOnce(task)
    .mockResolvedValueOnce([[task], null]);
  const manage = vi.fn();
  const view = render(<LocalAutomationWorkspace onManageSchedules={manage} />);
  await selectTask();
  await act(async () => {
    fireEvent.click(detail().getByRole("button", { name: "暂停" }));
  });
  view.rerender(
    <LocalAutomationWorkspace visible={false} onManageSchedules={manage} />,
  );
  view.rerender(
    <LocalAutomationWorkspace visible onManageSchedules={manage} />,
  );
  const enable = await screen.findByRole("button", { name: "启用" });
  fireEvent.click(enable);
  expect(await detail().findByRole("button", { name: "暂停" })).toBeTruthy();
  await act(async () => oldRefresh.resolve([[paused], null]));
  expect(detail().getByText("已启用")).toBeTruthy();
  expect(invoke.mock.calls).toEqual([
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: false }],
    [snapshotCommand],
    [snapshotCommand],
    ["set_scheduled_task_enabled", { id: task.id, enabled: true }],
    [snapshotCommand],
  ]);
});
