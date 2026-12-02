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
import LocalChatWorkspace from "./LocalChatWorkspace";
import type { AcpSnapshot } from "./acp/types";
import type { SessionExit } from "./terminal/types";
import type { ActiveSession } from "./terminal/useLauncher";

type Listener = (event: { payload: AcpSnapshot | SessionExit }) => void;
const bridge = vi.hoisted(() => ({
  invoke:
    vi.fn<
      (
        command: string,
        args: { sessionId: string; text?: string },
      ) => Promise<unknown>
    >(),
  listen: vi.fn<(event: string, listener: Listener) => Promise<() => void>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: bridge.listen }));

function session(id: string, label: string, toolId = "dsh"): ActiveSession {
  return {
    info: { id, toolId, toolName: toolId, projectPath: "fixture/project" },
    label,
    titleSource: "manual",
    running: true,
    statusUnknown: false,
    exitReason: null,
    closeError: null,
  };
}
function snapshot(
  version: number,
  changes: Partial<AcpSnapshot> = {},
): AcpSnapshot {
  return {
    phase: "ready",
    busy: false,
    cliSessionId: "fixture-cli",
    messages: [],
    toolCalls: [],
    version,
    ...changes,
  };
}
function reply(version: number, text: string): AcpSnapshot {
  return snapshot(version, {
    messages: [{ id: "stream", role: "assistant", text }],
  });
}
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const alpha = session("a", "甲会话");
const beta = session("b", "乙会话");
const pty = session("p", "终端会话", "codex");
const listeners = new Map<string, Listener>();
const read = vi.fn<(id: string) => Promise<AcpSnapshot>>();
const prompt = vi.fn<(id: string, text: string) => Promise<void>>();
beforeEach(() => {
  vi.resetAllMocks();
  listeners.clear();
  read.mockImplementation(async () => snapshot(1));
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "acp_snapshot") return read(args.sessionId);
    if (command === "acp_send_prompt" && args.text !== undefined)
      return prompt(args.sessionId, args.text);
    throw new Error(`Unexpected command ${command}`);
  });
  bridge.listen.mockImplementation(async (event, listener) => {
    listeners.set(event, listener);
    return () => {
      if (listeners.get(event) === listener) listeners.delete(event);
    };
  });
});
afterEach(cleanup);

function mount(sessions: ActiveSession[] = [alpha, beta]) {
  const props = { sessions, onOpenSession: vi.fn(), onNewSession: vi.fn() };
  const view = render(<LocalChatWorkspace {...props} />);
  return { ...view, props };
}
function emit(event: string, payload: AcpSnapshot | SessionExit) {
  const listener = listeners.get(event);
  if (!listener) throw new Error(`No subscriber for ${event}`);
  act(() => listener({ payload }));
}
function editor() {
  return screen.getByRole<HTMLTextAreaElement>("textbox", { name: "消息" });
}
function typeDraft(text: string) {
  fireEvent.change(editor(), { target: { value: text } });
}
function sendButton() {
  return screen.getByRole<HTMLButtonElement>("button", { name: "发送" });
}
function selectSession(name: RegExp) {
  fireEvent.click(screen.getByRole("button", { name }));
}

it("subscribes before the read and never replaces a newer stream, busy state or exit with an older snapshot", async () => {
  const initial = deferred<AcpSnapshot>();
  read.mockReturnValueOnce(initial.promise);
  mount();
  await waitFor(() => expect(read).toHaveBeenCalledWith("a"));
  expect(bridge.listen.mock.calls.map(([name]) => name)).toEqual([
    "session-exit-a",
    "acp-state-a",
  ]);
  expect(bridge.listen.mock.invocationCallOrder[1]).toBeLessThan(
    read.mock.invocationCallOrder[0],
  );
  typeDraft("下一条");
  expect(sendButton().disabled).toBe(true);
  emit("acp-state-a", { ...reply(8, "最新片段"), busy: true });
  emit("acp-state-a", reply(7, "迟到片段"));
  await act(async () => initial.resolve(reply(1, "旧快照")));
  expect(screen.getByRole("log").textContent).toContain("最新片段");
  expect(screen.queryByText(/旧快照|迟到片段/)).toBeNull();
  expect(sendButton().disabled).toBe(true);
  emit("session-exit-a", { id: "b", reason: "其他进程退出" });
  emit("acp-state-a", reply(9, "整条消息"));
  expect(sendButton().disabled).toBe(false);
  emit("session-exit-a", { id: "a", reason: "进程已关闭" });
  emit("acp-state-a", reply(10, "最后片段"));
  expect(screen.getByText("进程已关闭")).toBeTruthy();
  expect(sendButton().disabled).toBe(true);
  expect(prompt).not.toHaveBeenCalled();
});

it("ignores callbacks from a retired subscription even after selecting the same session again", async () => {
  const old = deferred<AcpSnapshot>();
  read
    .mockReturnValueOnce(old.promise)
    .mockResolvedValueOnce(reply(2, "乙的消息"))
    .mockResolvedValueOnce(reply(3, "甲的新连接"));
  mount();
  await waitFor(() => expect(read).toHaveBeenCalledWith("a"));
  const retired = listeners.get("acp-state-a")!;
  selectSession(/乙会话/);
  await screen.findByText("乙的消息");
  selectSession(/甲会话/);
  await screen.findByText("甲的新连接");
  await act(async () => {
    retired({ payload: reply(99, "旧订阅") });
    old.resolve(reply(98, "旧读数"));
  });
  expect(screen.getByRole("log").textContent).toContain("甲的新连接");
  expect(screen.queryByText(/旧订阅|旧读数|乙的消息/)).toBeNull();
});

it("keeps the chat selection and drafts when hidden, releasing listeners and reading again on return", async () => {
  read.mockImplementation(async (id) => reply(1, `${id} 的记录`));
  const { props, rerender } = mount();
  await screen.findByText("a 的记录");
  typeDraft("甲草稿");
  selectSession(/乙会话/);
  await screen.findByText("b 的记录");
  typeDraft("乙草稿");
  rerender(<LocalChatWorkspace {...props} visible={false} />);
  expect(screen.queryByRole("region", { name: "聊天工作区" })).toBeNull();
  expect(listeners.size).toBe(0);
  rerender(
    <LocalChatWorkspace {...props} sessions={[beta, alpha]} visible={false} />,
  );
  expect(read.mock.calls).toEqual([["a"], ["b"]]);
  read.mockResolvedValueOnce(reply(5, "隐藏期间的新消息"));
  rerender(<LocalChatWorkspace {...props} visible />);
  await screen.findByText("隐藏期间的新消息");
  expect(screen.getByRole("heading", { name: "乙会话" })).toBeTruthy();
  expect(editor().value).toBe("乙草稿");
  selectSession(/甲会话/);
  await screen.findByText("a 的记录");
  expect(editor().value).toBe("甲草稿");
});

it("clears only the submitted draft after the void acknowledgement and hydrates missed events", async () => {
  const receipt = deferred<void>();
  const updated = deferred<AcpSnapshot>();
  read.mockResolvedValueOnce(snapshot(1)).mockReturnValueOnce(updated.promise);
  prompt.mockReturnValueOnce(receipt.promise);
  mount();
  await screen.findByText("暂无消息");
  typeDraft("  原文  ");
  const form = editor().closest("form")!;
  act(() => {
    fireEvent.submit(form);
    fireEvent.submit(form);
  });
  expect(bridge.invoke).toHaveBeenCalledWith("acp_send_prompt", {
    sessionId: "a",
    text: "原文",
  });
  expect(prompt).toHaveBeenCalledTimes(1);
  expect(editor().value).toBe("  原文  ");
  expect(screen.queryByRole("log")).toBeNull();
  await act(async () => receipt.resolve());
  expect(editor().value).toBe("");
  expect(read).toHaveBeenCalledTimes(2);
  typeDraft("下一条");
  expect(sendButton().disabled).toBe(true);
  expect(screen.queryByRole("log")).toBeNull();
  await act(async () =>
    updated.resolve(
      snapshot(2, {
        busy: true,
        messages: [{ id: "m1", role: "user", text: "原文" }],
      }),
    ),
  );
  expect(screen.getByRole("log").textContent).toContain("你原文");
  expect(screen.getByText("正在等待本轮回复…")).toBeTruthy();
  expect(sendButton().disabled).toBe(true);
});

it("waits for a post-send version when a reopened conversation's first snapshot is delayed", async () => {
  const receipt = deferred<void>();
  const oldRead = deferred<AcpSnapshot>();
  const postSendRead = deferred<AcpSnapshot>();
  read
    .mockResolvedValueOnce(reply(2, "原始记录"))
    .mockResolvedValueOnce(snapshot(1))
    .mockReturnValueOnce(oldRead.promise)
    .mockReturnValueOnce(postSendRead.promise);
  prompt.mockReturnValueOnce(receipt.promise);
  mount();
  await screen.findByText("原始记录");
  typeDraft("本轮消息");
  fireEvent.click(sendButton());
  selectSession(/乙会话/);
  await screen.findByText("暂无消息");
  selectSession(/甲会话/);
  await waitFor(() => expect(read.mock.calls).toEqual([["a"], ["b"], ["a"]]));
  await act(async () => receipt.resolve());
  typeDraft("下轮消息");
  await act(async () => oldRead.resolve(reply(2, "过时记录")));
  expect(sendButton().disabled).toBe(true);
  expect(screen.queryByText("过时记录")).toBeNull();
  emit("acp-state-a", snapshot(3, { busy: true }));
  await act(async () => postSendRead.reject(new Error("迟到的读取错误")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(sendButton().disabled).toBe(true);
  emit("acp-state-a", reply(4, "本轮结束"));
  expect(sendButton().disabled).toBe(false);
  expect(prompt.mock.calls).toEqual([["a", "本轮消息"]]);
});

it("discards a retired session's draft and late failure when the launcher removes it", async () => {
  const receipt = deferred<void>();
  prompt.mockReturnValueOnce(receipt.promise);
  const { props, rerender } = mount();
  await screen.findByText("暂无消息");
  typeDraft("已关闭会话的草稿");
  fireEvent.click(sendButton());
  rerender(<LocalChatWorkspace {...props} sessions={[beta]} />);
  await screen.findByText("暂无消息");
  await act(async () => receipt.reject(new Error("已关闭")));
  expect(screen.queryByRole("alert")).toBeNull();
  rerender(<LocalChatWorkspace {...props} />);
  selectSession(/甲会话/);
  await screen.findByText("暂无消息");
  expect(editor().value).toBe("");
  expect(screen.queryByRole("alert")).toBeNull();
});

it("preserves later edits, including identical text, when a send resolves on a different chat", async () => {
  const receipt = deferred<void>();
  prompt.mockReturnValueOnce(receipt.promise);
  const { props, rerender } = mount();
  await screen.findByText("暂无消息");
  typeDraft("保留");
  fireEvent.click(sendButton());
  typeDraft("另起草稿");
  typeDraft("保留");
  selectSession(/乙会话/);
  await screen.findByText("暂无消息");
  typeDraft("乙独立草稿");
  await act(async () => receipt.resolve());
  expect(editor().value).toBe("乙独立草稿");
  expect(read.mock.calls).toEqual([["a"], ["b"]]);
  rerender(<LocalChatWorkspace {...props} sessions={[beta, alpha]} />);
  expect(screen.getByRole("heading", { name: "乙会话" })).toBeTruthy();
  selectSession(/甲会话/);
  await screen.findByText("暂无消息");
  expect(editor().value).toBe("保留");
  expect(sendButton().disabled).toBe(false);
});

it("retries the actual rejected text only on its originating session and preserves a newer draft", async () => {
  const failed = deferred<void>();
  const retry = deferred<void>();
  prompt.mockReturnValueOnce(failed.promise).mockReturnValueOnce(retry.promise);
  mount();
  await screen.findByText("暂无消息");
  typeDraft("甲原文");
  fireEvent.click(sendButton());
  typeDraft("甲下一条");
  selectSession(/乙会话/);
  await screen.findByText("暂无消息");
  await act(async () => failed.reject(new Error("通道拒绝")));
  expect(screen.queryByRole("alert")).toBeNull();
  selectSession(/甲会话/);
  const button = await screen.findByRole<HTMLButtonElement>("button", {
    name: "重试",
  });
  await waitFor(() => expect(button.disabled).toBe(false));
  expect(screen.getByRole("alert").textContent).toContain("通道拒绝");
  expect(screen.getByRole("alert").textContent).toContain("甲原文");
  expect(editor().value).toBe("甲下一条");
  fireEvent.click(button);
  expect(prompt.mock.calls).toEqual([
    ["a", "甲原文"],
    ["a", "甲原文"],
  ]);
  emit("acp-state-a", reply(5, "收到甲原文"));
  await act(async () => retry.resolve());
  expect(editor().value).toBe("甲下一条");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(read).toHaveBeenCalledTimes(3);
});

it("sends a native permission request to its original terminal and blocks prompts until resolved", async () => {
  const { props } = mount();
  await screen.findByText("暂无消息");
  typeDraft("等待处理");
  emit(
    "acp-state-a",
    snapshot(2, {
      busy: true,
      pendingPermission: {
        requestId: "req",
        title: "读取文件",
        options: [{ optionId: "allow", name: "允许", kind: "allow_once" }],
      },
    }),
  );
  expect(screen.getByText("读取文件")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
  expect(sendButton().disabled).toBe(true);
  fireEvent.submit(editor().closest("form")!);
  selectSession(/在终端处理权限/);
  expect(props.onOpenSession.mock.calls).toEqual([["a"]]);
  expect(bridge.invoke.mock.calls.map(([cmd]) => cmd)).toEqual([
    "acp_snapshot",
  ]);
  emit("acp-state-a", snapshot(3));
  expect(screen.queryByText("等待权限确认")).toBeNull();
  expect(sendButton().disabled).toBe(false);
});

it("opens PTY and new sessions through the shell callbacks without any ACP traffic", () => {
  const { props, rerender } = mount([pty]);
  selectSession(/打开原终端/);
  selectSession(/新建会话/);
  expect(props.onOpenSession.mock.calls).toEqual([["p"]]);
  expect(props.onNewSession).toHaveBeenCalledOnce();
  expect(screen.queryByRole("textbox")).toBeNull();
  rerender(
    <LocalChatWorkspace sessions={[]} onOpenSession={props.onOpenSession} />,
  );
  expect(screen.getByText("暂无会话")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "新建会话" })).toBeNull();
  expect(bridge.listen).not.toHaveBeenCalled();
  expect(bridge.invoke).not.toHaveBeenCalled();
});

it("recovers a failed snapshot read without sending the draft and releases late listener handles", async () => {
  read
    .mockRejectedValueOnce(new Error("快照不可用"))
    .mockResolvedValueOnce(reply(4, "已恢复的记录"));
  const { props, rerender } = mount();
  await screen.findByText("快照不可用");
  typeDraft("保留输入");
  fireEvent.submit(editor().closest("form")!);
  selectSession(/重新连接/);
  await screen.findByText("已恢复的记录");
  expect(editor().value).toBe("保留输入");
  expect(sendButton().disabled).toBe(false);
  const delayed = deferred<() => void>();
  const stop = vi.fn();
  bridge.listen.mockReturnValueOnce(delayed.promise);
  selectSession(/乙会话/);
  await waitFor(() =>
    expect(bridge.listen).toHaveBeenCalledWith(
      "session-exit-b",
      expect.any(Function),
    ),
  );
  rerender(<LocalChatWorkspace {...props} visible={false} />);
  await act(async () => delayed.resolve(stop));
  expect(stop).toHaveBeenCalledOnce();
  expect(read.mock.calls).toEqual([["a"], ["a"]]);
  expect(prompt).not.toHaveBeenCalled();
});

it.each([
  {
    label: "still connecting",
    data: snapshot(1, { phase: "connecting" }),
    session: alpha,
  },
  {
    label: "missing CLI identity",
    data: snapshot(1, { cliSessionId: null }),
    session: alpha,
  },
  {
    label: "unknown launcher state",
    data: snapshot(1),
    session: { ...alpha, statusUnknown: true },
  },
  {
    label: "finished session",
    data: reply(1, "历史正文"),
    session: { ...alpha, running: false },
  },
  {
    label: "failed ACP phase",
    data: snapshot(1, { phase: "error", error: "握手失败" }),
    session: alpha,
  },
])("gates sends for $label", async ({ data, session }) => {
  read.mockResolvedValueOnce(data);
  mount([session]);
  await act(async () => {});
  typeDraft("暂存");
  expect(sendButton().disabled).toBe(true);
  fireEvent.submit(editor().closest("form")!);
  if (data.messages.length) expect(screen.getByText("历史正文")).toBeTruthy();
  if (data.error)
    expect(screen.getByRole("alert").textContent).toContain(data.error);
  expect(prompt).not.toHaveBeenCalled();
});
