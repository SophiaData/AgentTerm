// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import {
  LocalTaskHistoryDetail,
  useLocalTaskHistory,
  type LocalHistoryItem,
} from "./LocalTaskHistory";
import type { TaskDocument } from "./workbenchState";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const task: LocalHistoryItem = {
  taskId: "old-task",
  generation: 4,
  projectId: "project",
  title: "原任务",
  owner: "本人",
};
const doc: TaskDocument = {
  revision: 2,
  plan: {
    ...task,
    goal: task.title,
    scope: "只核对草稿",
    outputDir: "E:/fixture",
    steps: [
      { id: "worker", title: "执行", assignee: "Codex" },
      { id: "reviewer", title: "复核", assignee: "Claude" },
    ],
  },
  events: [
    {
      id: "event",
      sequence: 1,
      attemptId: "run-1",
      stepId: "worker",
      state: "failed",
      summary: "原执行失败的原因",
    },
  ],
  artifacts: [
    {
      id: "artifact",
      relativePath: "result.md",
      sha256: "a".repeat(64),
      bytes: 6,
      version: 1,
      label: "核对报告",
    },
  ],
};
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.resetAllMocks();
});

it("reads original results and artifacts without exposing write or execution commands", async () => {
  invoke.mockImplementation(async (command) =>
    command === "local_task_history_document"
      ? doc
      : { id: "artifact", sha256: "a".repeat(64), content: "原报告内容" },
  );
  render(<LocalTaskHistoryDetail task={task} projectName="示例项目" />);
  expect(await screen.findByText("原执行失败的原因")).toBeTruthy();
  expect(screen.getByText("示例项目")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /派发|恢复|结束占用|审批/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "查看内容" }));
  expect(await screen.findByText("原报告内容")).toBeTruthy();
  expect(invoke.mock.calls).toEqual([
    ["local_task_history_document", { taskId: "old-task", generation: 4 }],
    [
      "preview_history_artifact",
      { taskId: "old-task", generation: 4, artifactId: "artifact" },
    ],
  ]);
  expect(
    within(
      screen.getByRole("complementary", { name: "本地历史任务属性" }),
    ).getByText("已结束占用"),
  ).toBeTruthy();
});

it("rejects document identity and artifact digest mismatches", async () => {
  invoke.mockResolvedValue({ ...doc, plan: { ...doc.plan, generation: 5 } });
  render(<LocalTaskHistoryDetail task={task} />);
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    expect.stringContaining("身份不匹配"),
  );
  expect(screen.queryByText("原执行失败的原因")).toBeNull();
  invoke.mockResolvedValue(doc);
  fireEvent.click(screen.getByRole("button", { name: "重新读取历史记录" }));
  await screen.findByText("原执行失败的原因");
  invoke.mockResolvedValue({
    id: "artifact",
    sha256: "b".repeat(64),
    content: "不能展示的新版本",
  });
  fireEvent.click(screen.getByRole("button", { name: "查看内容" }));
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    expect.stringContaining("版本与历史记录不一致"),
  );
  expect(screen.queryByText("不能展示的新版本")).toBeNull();
});

it("ignores late document and artifact responses when switching tasks", async () => {
  const old = deferred<TaskDocument>();
  const other = {
    ...task,
    taskId: "new-task",
    generation: 5,
    title: "另一任务",
  };
  const otherDoc = {
    ...doc,
    plan: { ...doc.plan, ...other, goal: other.title },
    events: [],
  };
  invoke.mockImplementation((_command, args) =>
    args.taskId === "old-task" ? old.promise : Promise.resolve(otherDoc),
  );
  const page = render(<LocalTaskHistoryDetail task={task} />);
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
  page.rerender(<LocalTaskHistoryDetail task={other} />);
  await waitFor(() =>
    expect(screen.queryByText("正在读取历史记录…")).toBeNull(),
  );
  await act(async () => old.resolve(doc));
  expect(screen.queryByText("原执行失败的原因")).toBeNull();
  const preview = deferred<unknown>();
  invoke.mockReturnValue(preview.promise);
  fireEvent.click(screen.getByRole("button", { name: "查看内容" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(3));
  invoke.mockResolvedValue(doc);
  page.rerender(<LocalTaskHistoryDetail task={task} />);
  await screen.findByText("原执行失败的原因");
  await act(async () =>
    preview.resolve({
      id: "artifact",
      sha256: "a".repeat(64),
      content: "另一任务的文件",
    }),
  );
  expect(screen.queryByText("另一任务的文件")).toBeNull();
});

it("retains previous pages and cursor on failure and retries without duplicate rows", async () => {
  invoke.mockResolvedValueOnce({ items: [task], before: 4, unreadable: 1 });
  const hook = renderHook(() => useLocalTaskHistory(true, 0));
  await waitFor(() => expect(hook.result.current.items).toEqual([task]));
  invoke.mockRejectedValueOnce(new Error("暂时离线"));
  await act(() => hook.result.current.more());
  expect(hook.result.current.error).toContain("暂时离线");
  expect(hook.result.current.items).toEqual([task]);
  expect(hook.result.current.before).toBe(4);
  const older = { ...task, taskId: "older", generation: 2 };
  invoke.mockResolvedValueOnce({ items: [older], before: null, unreadable: 0 });
  await act(() => hook.result.current.more());
  expect(hook.result.current.items).toEqual([task, older]);
  expect(hook.result.current.unreadable).toBe(1);
  expect(invoke.mock.calls.slice(1)).toEqual([
    ["local_task_history", { before: 4 }],
    ["local_task_history", { before: 4 }],
  ]);
});

it("discards late pages after an authoritative refresh", async () => {
  invoke.mockResolvedValueOnce({ items: [task], before: 4, unreadable: 0 });
  const hook = renderHook(
    ({ revision }) => useLocalTaskHistory(true, revision),
    { initialProps: { revision: 0 } },
  );
  await waitFor(() => expect(hook.result.current.items).toHaveLength(1));
  const more = deferred<unknown>();
  invoke.mockReturnValueOnce(more.promise);
  let pending!: Promise<void>;
  act(() => {
    pending = hook.result.current.more();
  });
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  const refreshed = { ...task, title: "刷新后的记录" };
  invoke.mockResolvedValueOnce({
    items: [refreshed],
    before: null,
    unreadable: 0,
  });
  hook.rerender({ revision: 1 });
  await waitFor(() => expect(hook.result.current.items).toEqual([refreshed]));
  await act(async () => {
    more.resolve({
      items: [{ ...task, generation: 2 }],
      before: null,
      unreadable: 0,
    });
    await pending;
  });
  expect(hook.result.current.items).toEqual([refreshed]);
});

it("rejects invalid rows and a non-advancing history cursor", async () => {
  invoke.mockResolvedValueOnce({ items: [task], before: 4, unreadable: 0 });
  const hook = renderHook(() => useLocalTaskHistory(true, 0));
  await waitFor(() => expect(hook.result.current.items).toHaveLength(1));
  invoke.mockResolvedValueOnce({ items: [], before: 4, unreadable: 0 });
  await act(() => hook.result.current.more());
  expect(hook.result.current.error).toContain("有效记录");
  invoke.mockResolvedValueOnce({
    items: [{ ...task, taskId: "teambition-source" }],
    before: null,
    unreadable: 0,
  });
  await act(() => hook.result.current.refresh());
  expect(hook.result.current.items).toEqual([task]);
  expect(hook.result.current.error).toContain("有效记录");
});

it("bounds waiting and ignores a timed-out response after retry", async () => {
  vi.useFakeTimers();
  const pending = deferred<unknown>();
  invoke.mockReturnValueOnce(pending.promise);
  const hook = renderHook(() => useLocalTaskHistory(true, 0));
  await act(() => vi.advanceTimersByTimeAsync(10_001));
  expect(hook.result.current.busy).toBe(false);
  expect(hook.result.current.error).toContain("超时");
  invoke.mockResolvedValueOnce({ items: [task], before: null, unreadable: 0 });
  await act(() => hook.result.current.refresh());
  await act(async () =>
    pending.resolve({ items: [], before: null, unreadable: 0 }),
  );
  expect(hook.result.current.items).toEqual([task]);
});
