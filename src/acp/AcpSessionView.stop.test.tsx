// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import AcpSessionView from "./AcpSessionView";
import type { AcpSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, (event: { payload: AcpSnapshot }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (
      name: string,
      callback: (event: { payload: AcpSnapshot }) => void,
    ) => {
      mocks.listeners.set(name, callback);
      return () => {
        mocks.listeners.delete(name);
      };
    },
  ),
}));
const props = {
  session: {
    id: "stop-a",
    toolId: "dsh",
    toolName: "DeepSeek Harness",
    projectPath: "E:\\Synthetic",
  },
  visible: true,
  focused: true,
  focusRequest: 0,
  running: true,
  busy: false,
  onExit: vi.fn(),
  onConnection: vi.fn(),
};
const active = {
  phase: "ready",
  busy: true,
  activeTurnId: 10,
  messages: [],
  toolCalls: [],
  version: 1,
} satisfies AcpSnapshot;
function input() {
  return screen.getByRole("textbox", { name: "发送消息给 DeepSeek Harness" });
}
function cancelCalls() {
  return mocks.invoke.mock.calls.filter(([cmd]) => cmd === "acp_cancel_turn");
}
function emit(next: AcpSnapshot, id = "stop-a") {
  act(() => {
    mocks.listeners.get(`acp-state-${id}`)?.({ payload: next });
  });
}
async function mount(next: AcpSnapshot = active) {
  mocks.invoke.mockImplementation(async (cmd: string) =>
    cmd === "acp_snapshot" ? next : undefined,
  );
  const view = render(<AcpSessionView {...props} />);
  await screen.findByRole("button", { name: "停止本轮" });
  return view;
}
beforeEach(() => {
  vi.resetAllMocks();
  mocks.listeners.clear();
});

it("a late successful receipt cannot restore an old turn or its timeout", async () => {
  await mount();
  let resolve!: (value: AcpSnapshot) => void;
  mocks.invoke.mockImplementation(
    () =>
      new Promise<AcpSnapshot>((yes) => {
        resolve = yes;
      }),
  );
  vi.useFakeTimers();
  const requestedAt = Date.now();
  fireEvent.keyDown(input(), { key: "Escape" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  emit({ ...active, activeTurnId: 11, version: 5 });
  await act(async () => {
    resolve({ ...active, cancelRequestedAtMs: requestedAt, version: 2 });
    await vi.advanceTimersByTimeAsync(11_000);
  });
  expect(screen.getByRole("button", { name: "停止本轮" })).toBeTruthy();
  expect(screen.getByRole("status").textContent).not.toContain("尚未确认停止");
});

it("a prior session's cancellation receipt does not change the selected session with the same turn ID", async () => {
  const view = await mount();
  let reject!: (value: Error) => void;
  mocks.invoke.mockImplementation((cmd: string) =>
    cmd === "acp_cancel_turn"
      ? new Promise((_, no) => {
          reject = no;
        })
      : Promise.resolve(active),
  );
  fireEvent.keyDown(input(), { key: "Escape" });
  await waitFor(() => expect(cancelCalls()).toHaveLength(1));
  view.rerender(
    <AcpSessionView {...props} session={{ ...props.session, id: "stop-b" }} />,
  );
  await screen.findByRole("button", { name: "停止本轮" });
  await act(async () => {
    reject(new Error("session-a-late-error"));
  });
  expect(screen.queryByText("session-a-late-error")).toBeNull();
  expect(screen.getByRole("button", { name: "停止本轮" })).toBeTruthy();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("sends one cancellation for Escape and coalesces button and slash stop until the turn ends", async () => {
  await mount();
  fireEvent.keyDown(input(), { key: "Escape" });
  await waitFor(() => expect(cancelCalls()).toHaveLength(1));
  expect(cancelCalls()[0][1]).toEqual({ sessionId: "stop-a", turnId: 10 });
  expect(
    (screen.getByRole("button", { name: "正在停止…" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  fireEvent.keyDown(input(), { key: "Escape" });
  fireEvent.change(input(), { target: { value: "/stop" } });
  fireEvent.keyDown(input(), { key: "Enter" });
  await act(async () => {});
  expect(cancelCalls()).toHaveLength(1);
  emit({ ...active, busy: false, activeTurnId: null, version: 2 });
  expect(screen.queryByRole("button", { name: "正在停止…" })).toBeNull();
  fireEvent.change(input(), { target: { value: "next" } });
  expect(
    (screen.getByRole("button", { name: "发送" }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
});

it("Escape dismisses command suggestions without cancelling the turn", async () => {
  await mount();
  fireEvent.change(input(), { target: { value: "/" } });
  expect(screen.getByRole("listbox")).toBeTruthy();
  fireEvent.keyDown(input(), { key: "Escape" });
  await act(async () => {});
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(cancelCalls()).toHaveLength(0);
});

it("bounds the cancellation wait without releasing busy or resending, including a pending IPC receipt", async () => {
  await mount();
  mocks.invoke.mockImplementation(() => new Promise(() => {}));
  vi.useFakeTimers();
  fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10_000);
  });
  expect(screen.getByRole("status").textContent).toContain("尚未确认停止");
  expect(
    (screen.getByRole("button", { name: "等待停止确认" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  fireEvent.change(input(), { target: { value: "keep my draft" } });
  fireEvent.keyDown(input(), { key: "Enter" });
  fireEvent.keyDown(input(), { key: "Escape" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(30_000);
  });
  expect(cancelCalls()).toHaveLength(1);
  expect(
    mocks.invoke.mock.calls.filter(([cmd]) => cmd === "acp_send_prompt"),
  ).toHaveLength(0);
  expect((input() as HTMLTextAreaElement).value).toBe("keep my draft");
});

it("restores pending cancellation from the native snapshot and waits for its terminal state", async () => {
  mocks.invoke.mockResolvedValue({
    ...active,
    cancelRequestedAtMs: Date.now() - 11_000,
  });
  render(<AcpSessionView {...props} />);
  await screen.findByRole("button", { name: "等待停止确认" });
  fireEvent.keyDown(input(), { key: "Escape" });
  expect(cancelCalls()).toHaveLength(0);
  emit({
    ...active,
    busy: false,
    activeTurnId: null,
    phase: "exited",
    version: 2,
  });
  expect(screen.getByRole("status").textContent).toContain("会话已结束");
  expect(screen.queryByRole("button", { name: "等待停止确认" })).toBeNull();
});

it("ignores a late cancellation failure and timer after a newer turn has started", async () => {
  await mount();
  let reject!: (error: Error) => void;
  mocks.invoke.mockImplementation((cmd: string) =>
    cmd === "acp_cancel_turn"
      ? new Promise((_, no) => {
          reject = no;
        })
      : Promise.resolve(),
  );
  fireEvent.keyDown(input(), { key: "Escape" });
  await waitFor(() => expect(cancelCalls()).toHaveLength(1));
  emit({ ...active, activeTurnId: 11, version: 3 });
  await act(async () => {
    reject(new Error("old turn error"));
  });
  expect(screen.queryByText("old turn error")).toBeNull();
  expect(screen.getByRole("button", { name: "停止本轮" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
  await waitFor(() => expect(cancelCalls()).toHaveLength(2));
  expect(cancelCalls()[1][1]).toEqual({ sessionId: "stop-a", turnId: 11 });
});

it("a known rejected cancellation keeps the draft and allows an explicit retry", async () => {
  await mount();
  mocks.invoke.mockRejectedValueOnce(new Error("ACP 请求队列已满，请稍后再试"));
  fireEvent.change(input(), { target: { value: "draft" } });
  fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
  await screen.findByText("ACP 请求队列已满，请稍后再试");
  expect((input() as HTMLTextAreaElement).value).toBe("draft");
  mocks.invoke.mockResolvedValue(undefined);
  fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
  await waitFor(() => expect(cancelCalls()).toHaveLength(2));
  expect(screen.getByRole("status").textContent).toContain("正在停止");
});

it("highlights permission waiting and prevents approval after cancellation is requested", async () => {
  const next = {
    ...active,
    pendingPermission: {
      requestId: "p1",
      title: "读取合成文件",
      options: [{ optionId: "allow", name: "允许一次", kind: "allow_once" }],
    },
  };
  await mount(next);
  expect(screen.getByRole("status").textContent).toContain("等待你的确认");
  fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
  await waitFor(() => expect(cancelCalls()).toHaveLength(1));
  expect(
    (
      screen.getByRole("button", {
        name: "允许一次 · 单次允许",
      }) as HTMLButtonElement
    )
      .disabled,
  ).toBe(true);
  expect(screen.getByRole("status").textContent).toContain("正在停止");
});

it("does not cancel an unidentifiable turn in a legacy snapshot", async () => {
  await mount({ ...active, activeTurnId: undefined });
  fireEvent.keyDown(input(), { key: "Escape" });
  await screen.findByText(/无法确认当前轮次/);
  expect(cancelCalls()).toHaveLength(0);
});
