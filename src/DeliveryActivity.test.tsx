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
import {
  DeliveryRunDialog,
  type DeliveryAttempt,
  attemptKey,
} from "./DeliveryActivity";

const { invoke } = vi.hoisted(() => ({
  invoke:
    vi.fn<(command: string, args: { request: Request }) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const stamp = "2026-12-01T01:02:03Z";
const scope = "a".repeat(64);
const taskId = "a".repeat(24);
const base = "b".repeat(40);
const hash = "c".repeat(64);
const attempt: DeliveryAttempt = {
  step: "unit",
  number: 2,
  timestamp: stamp,
  base,
  runner: "本地测试",
  outcome: "passed",
  summary: "本轮结束",
  acceptance: [],
  exitCode: 0,
  commit: null,
  outputDigest: null,
};
type Request = {
  scope: string;
  taskId: string;
  step: string;
  number: number;
  timestamp: string;
  base: string;
};
type EventLine = {
  sequence: number;
  at: string | null;
  event: Record<string, unknown>;
};
const log = (request: Request, events: EventLine[], tools = "observed") => ({
  request,
  trace: {
    schema: 1,
    identity: { request, generation: 7, contract: hash },
    planVersion: null,
    tools,
    omittedTools: 0,
    events,
  },
});
const event = (
  sequence: number,
  kind: string,
  fields: Record<string, unknown>,
  at: string | null = stamp,
): EventLine => ({ sequence, at, event: { kind, ...fields } });
const rows = [
  event(1, "started", { pid: 72 }),
  event(2, "tool", { tool: "mcp", phase: "started" }, null),
  event(3, "exit", { code: 0, elapsedMs: 350, outputDigest: hash }),
  event(4, "artifact", { artifact: "testReceipt", digest: hash, count: null }),
];
function props(a: DeliveryAttempt = attempt) {
  return {
    title: "示例任务",
    attempts: [a],
    selectedKey: attemptKey(a),
    onSelect: vi.fn(),
    onClose: vi.fn(),
    traceContext: { scope, taskId },
  };
}
const timeline = () =>
  within(screen.getByRole("region", { name: "本轮执行轨迹" }));
beforeEach(() => {
  invoke.mockReset();
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("按原始版本读取进程、工具、退出和产物，工具搜索只影响本轮事件", async () => {
  invoke.mockImplementation(async (_, args) => log(args.request, rows));
  render(<DeliveryRunDialog {...props()} />);
  await screen.findByText("进程已创建 · PID 72");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("delivery_run_trace", {
    request: { scope, taskId, step: "unit", number: 2, timestamp: stamp, base },
  });
  const panel = timeline();
  expect(panel.getAllByRole("listitem")).toHaveLength(4);
  expect(panel.getByText("350 ms")).toBeTruthy();
  expect(panel.getByText("费用").nextElementSibling?.textContent).toBe("未知");
  expect(
    panel.getByText("MCP 工具 · 开始").closest("li")?.querySelector("time"),
  ).toBeNull();
  expect(panel.getByText("进程退出 · 退出码 0")).toBeTruthy();
  expect(panel.getByText("测试回执")).toBeTruthy();
  fireEvent.change(panel.getByRole("searchbox"), {
    target: { value: "mcp 开始" },
  });
  expect(panel.getAllByRole("listitem")).toHaveLength(1);
  fireEvent.change(panel.getByRole("searchbox"), {
    target: { value: "未命中" },
  });
  expect(panel.getByText("没有匹配的轨迹事件。")).toBeTruthy();
});

it("旧记录显示缺口和未知费用，保留原有凭证", async () => {
  invoke.mockImplementation(async (_, args) => ({
    request: args.request,
    trace: null,
  }));
  const ui = render(<DeliveryRunDialog {...props()} />);
  await screen.findByText("本轮缺少已保存的执行轨迹。");
  expect(timeline().getByText("进程耗时").nextElementSibling?.textContent).toBe(
    "未知",
  );
  expect(screen.getByText("退出码 0")).toBeTruthy();
  invoke.mockClear();
  ui.rerender(
    <DeliveryRunDialog {...props({ ...attempt, base: undefined })} />,
  );
  expect(invoke).not.toHaveBeenCalled();
  expect(screen.getByText("本轮缺少已保存的执行轨迹。")).toBeTruthy();
});

it("读取失败保留同轮已见事件，能重试，损坏序号不会伪造空态", async () => {
  invoke.mockImplementation(async (_, args) =>
    log(args.request, rows, "partial"),
  );
  render(<DeliveryRunDialog {...props()} />);
  await screen.findByText("进程已创建 · PID 72");
  expect(timeline().getByText("工具事件不完整。")).toBeTruthy();
  invoke.mockImplementation(async (_, args) =>
    log(args.request, [event(3, "started", { pid: 7 })]),
  );
  await act(async () =>
    fireEvent.click(timeline().getByRole("button", { name: "刷新轨迹" })),
  );
  expect(timeline().getByRole("alert").textContent).toContain("损坏");
  expect(timeline().getAllByRole("listitem")).toHaveLength(4);
  invoke.mockRejectedValue(new Error("本机轨迹不可读"));
  await act(async () =>
    fireEvent.click(timeline().getByRole("button", { name: "刷新轨迹" })),
  );
  expect(timeline().getByRole("alert").textContent).toContain("不可读");
  invoke.mockImplementation(async (_, args) =>
    log(args.request, [
      event(1, "exit", { code: 1, elapsedMs: 350, outputDigest: hash }),
    ]),
  );
  await act(async () =>
    fireEvent.click(timeline().getByRole("button", { name: "刷新轨迹" })),
  );
  expect(timeline().getByRole("alert").textContent).toContain("不一致");
  expect(timeline().queryByText("进程退出 · 退出码 1")).toBeNull();
  invoke.mockImplementation(async (_, args) => ({
    request: args.request,
    trace: null,
  }));
  await act(async () =>
    fireEvent.click(timeline().getByRole("button", { name: "刷新轨迹" })),
  );
  expect(timeline().getByRole("alert").textContent).toContain("保留");
  expect(timeline().getAllByRole("listitem")).toHaveLength(4);
  invoke.mockImplementation(async (_, args) => log(args.request, rows));
  await act(async () =>
    fireEvent.click(timeline().getByRole("button", { name: "刷新轨迹" })),
  );
  expect(timeline().queryByRole("alert")).toBeNull();
});

it("进程错误和未知退出码独立于真实退出时间", async () => {
  invoke.mockImplementation(async (_, args) =>
    log(
      args.request,
      [event(1, "processError", { reason: "timeout" })],
      "unavailable",
    ),
  );
  render(
    <DeliveryRunDialog
      {...props({ ...attempt, exitCode: -1, outcome: "failed" })}
    />,
  );
  await screen.findByText("进程回执 · 执行超时");
  expect(screen.getByText("退出码 未知")).toBeTruthy();
  expect(timeline().getByText("进程回执 · 执行超时")).toBeTruthy();
  expect(timeline().getByText("尚无进程退出时间回执。")).toBeTruthy();
  expect(timeline().getByText("此执行方式未取得工具事件。")).toBeTruthy();
});

it("切换轮次或来源后丢弃迟到回执，拒绝带其他基线的返回值", async () => {
  let finish!: (v: unknown) => void;
  let first: Request | undefined;
  invoke.mockImplementation(async (_, args) => {
    if (args.request.number === 2) {
      first = args.request;
      return new Promise<unknown>((resolve) => {
        finish = resolve;
      });
    }
    return log(args.request, [event(1, "started", { pid: 33 })]);
  });
  const ui = render(<DeliveryRunDialog {...props()} />);
  const next = props({ ...attempt, number: 3, base: "d".repeat(40) });
  ui.rerender(<DeliveryRunDialog {...next} />);
  await screen.findByText("进程已创建 · PID 33");
  await act(async () => finish(log(first!, rows)));
  expect(timeline().queryByText("进程已创建 · PID 72")).toBeNull();
  invoke.mockImplementation(async (_, args) =>
    log({ ...args.request, base }, rows),
  );
  ui.rerender(
    <DeliveryRunDialog
      {...next}
      traceContext={{ scope: "e".repeat(64), taskId }}
    />,
  );
  await screen.findByRole("alert");
  expect(timeline().getByRole("alert").textContent).toContain("另一轮");
  expect(timeline().queryByRole("listitem")).toBeNull();
});

it("运行中断线会保留原 PID，恢复后追加该轮退出回执，终态停止轮询", async () => {
  vi.useFakeTimers();
  const start = event(1, "started", { pid: 55 });
  let online = true;
  let finished = false;
  invoke.mockImplementation(async (_, args) => {
    if (!online) throw new Error("本地连接中断");
    const events = finished
      ? [
          start,
          event(2, "exit", { code: 0, elapsedMs: 7300, outputDigest: hash }),
        ]
      : [start];
    return log(args.request, events, "unavailable");
  });
  const ui = render(
    <DeliveryRunDialog
      {...props({ ...attempt, outcome: "running", exitCode: null })}
    />,
  );
  await act(async () => {});
  online = false;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  expect(timeline().getByRole("alert").textContent).toContain("连接中断");
  expect(timeline().getByText("进程已创建 · PID 55")).toBeTruthy();
  expect(timeline().queryByText("进程退出 · 退出码 0")).toBeNull();
  online = true;
  finished = true;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  expect(timeline().queryByRole("alert")).toBeNull();
  expect(timeline().getByText("进程退出 · 退出码 0")).toBeTruthy();
  expect(timeline().getByText("7300 ms")).toBeTruthy();
  ui.rerender(<DeliveryRunDialog {...props()} />);
  await act(async () => {});
  const calls = invoke.mock.calls.length;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(12_000);
  });
  expect(invoke).toHaveBeenCalledTimes(calls);
});

it("打开运行中详情时刷新，关闭后停止，未捕获的费用和时长保持未知", async () => {
  vi.useFakeTimers();
  invoke.mockImplementation(async (_, args) =>
    log(args.request, [event(1, "started", { pid: 42 })], "awaitingOutput"),
  );
  const ui = render(
    <DeliveryRunDialog
      {...props({ ...attempt, outcome: "running", exitCode: null })}
    />,
  );
  await act(async () => {});
  expect(timeline().getByText("等待 CLI 输出回执。")).toBeTruthy();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  expect(invoke).toHaveBeenCalledTimes(2);
  ui.unmount();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(6000);
  });
  expect(invoke).toHaveBeenCalledTimes(2);
});
