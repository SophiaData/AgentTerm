// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AcpSessionView from "./AcpSessionView";
import type { AcpSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (channel: string, handler: (event: { payload: unknown }) => void) => {
      mocks.listeners.set(channel, handler);
      return () => {
        mocks.listeners.delete(channel);
      };
    },
  ),
}));

const props = {
  session: {
    id: "acp-alpha",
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
const ready = (overrides: Partial<AcpSnapshot> = {}): AcpSnapshot => ({
  phase: "ready",
  busy: false,
  cliSessionId: "sess_alpha",
  messages: [],
  toolCalls: [],
  version: 2,
  ...overrides,
});
const emit = (channel: string, payload: unknown) =>
  act(() => {
    mocks.listeners.get(channel)?.({ payload });
  });

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("ACP recovery and bounded history", () => {
  it("bounds an unresponsive read and ignores its late result after retry", async () => {
    let resolveOld!: (value: AcpSnapshot) => void;
    mocks.invoke
      .mockRejectedValueOnce(new Error("首次读取失败"))
      .mockImplementationOnce(
        () =>
          new Promise<AcpSnapshot>((resolve) => {
            resolveOld = resolve;
          }),
      )
      .mockResolvedValue(
        ready({
          version: 6,
          messages: [{ id: "new", role: "assistant", text: "重读后的内容" }],
        }),
      );
    render(<AcpSessionView {...props} />);
    const retry = await screen.findByRole("button", { name: "重新读取会话" });
    vi.useFakeTimers();
    fireEvent.click(retry);
    fireEvent.click(retry);
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(screen.getByText(/读取会话超时/)).toBeTruthy();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "重新读取会话" }));
    });
    expect(screen.getByText("重读后的内容")).toBeTruthy();
    await act(async () => {
      resolveOld(
        ready({
          version: 99,
          messages: [{ id: "old", role: "assistant", text: "超时旧内容" }],
        }),
      );
    });
    expect(screen.queryByText("超时旧内容")).toBeNull();
    expect(
      mocks.invoke.mock.calls.every(([command]) => command === "acp_snapshot"),
    ).toBe(true);
  });

  it("keeps a draft and manual reading position at the retained history limit", async () => {
    const messages: AcpSnapshot["messages"] = Array.from(
      { length: 400 },
      (_, i) => ({
        id: `m${i}`,
        role: "assistant",
        text: `合成消息 ${i}`,
      }),
    );
    const snapshot = ready({ messages });
    mocks.invoke.mockResolvedValue(snapshot);
    const view = render(<AcpSessionView {...props} />);
    await screen.findByText("合成消息 399");
    const input = screen.getByRole("textbox", {
      name: "发送消息给 DeepSeek Harness",
    });
    fireEvent.change(input, { target: { value: "未发送草稿" } });
    const feed = view.container.querySelector(".acp-feed") as HTMLDivElement;
    Object.defineProperties(feed, {
      scrollHeight: { value: 40000, configurable: true },
      clientHeight: { value: 500, configurable: true },
    });
    feed.scrollTop = 200;
    fireEvent.scroll(feed);
    emit(
      "acp-state-acp-alpha",
      ready({
        version: 3,
        messages: [
          ...messages.slice(1),
          { id: "m400", role: "assistant", text: "合成消息 400" },
        ],
        historyRetention: {
          messageLimit: 400,
          toolCallLimit: 200,
          droppedMessages: 1,
          droppedToolCalls: 0,
          textTruncated: false,
        },
      }),
    );
    expect(screen.queryByText("合成消息 0")).toBeNull();
    expect(screen.getByText("合成消息 400")).toBeTruthy();
    expect((input as HTMLTextAreaElement).value).toBe("未发送草稿");
    expect(feed.scrollTop).toBe(200);
    expect(screen.getByRole("button", { name: "回到底部" })).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "发送" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
  });
  it.each(["error", "exited"] as const)(
    "does not claim connected after %s with an empty feed",
    async (phase) => {
      mocks.invoke.mockResolvedValue(
        ready({ phase, error: phase === "error" ? "无法恢复原会话" : null }),
      );
      render(<AcpSessionView {...props} />);
      await waitFor(() =>
        expect(props.onConnection).toHaveBeenCalledWith(
          "acp-alpha",
          phase,
          phase === "error" ? "无法恢复原会话" : null,
        ),
      );
      expect(screen.queryByText(/已通过原生 ACP 协议连接/)).toBeNull();
      expect(
        (screen.getByRole("button", { name: "发送" }) as HTMLButtonElement)
          .disabled,
      ).toBe(true);
      if (phase === "error")
        expect(screen.getByText(/先结束此会话/)).toBeTruthy();
    },
  );

  it("shows ended rather than connecting when the process has already exited", async () => {
    mocks.invoke.mockResolvedValue(ready({ phase: "connecting" }));
    render(<AcpSessionView {...props} running={false} />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalled());
    expect(screen.getByText(/ACP 会话已结束/)).toBeTruthy();
    expect(screen.queryByText(/正在初始化/)).toBeNull();
  });

  it("retries a failed snapshot read without starting a second process", async () => {
    mocks.invoke
      .mockRejectedValueOnce(new Error("状态读取暂时失败"))
      .mockResolvedValue(ready());
    render(<AcpSessionView {...props} />);
    const retry = await screen.findByRole("button", { name: "重新读取会话" });
    expect(screen.queryByText(/ACP 已就绪/)).toBeNull();
    fireEvent.click(retry);
    await screen.findByText(/ACP 已就绪/);
    expect(screen.queryByText("状态读取暂时失败")).toBeNull();
    expect(mocks.invoke.mock.calls.map(([command]) => command)).toEqual([
      "acp_snapshot",
      "acp_snapshot",
    ]);
  });

  it("keeps existing output when a retry fails again", async () => {
    mocks.invoke.mockRejectedValue(new Error("读取失败"));
    render(<AcpSessionView {...props} />);
    await waitFor(() =>
      expect(props.onConnection).toHaveBeenCalledWith(
        "acp-alpha",
        "error",
        "读取失败",
      ),
    );
    emit(
      "acp-state-acp-alpha",
      ready({ messages: [{ id: "m1", role: "assistant", text: "已有输出" }] }),
    );
    // The initial read error remains actionable; retry only refreshes this handle.
    fireEvent.click(
      await screen.findByRole("button", { name: "重新读取会话" }),
    );
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
    expect(screen.getByText("已有输出")).toBeTruthy();
  });

  it("does not become ready from a delayed snapshot after an exit event", async () => {
    let resolve!: (value: AcpSnapshot) => void;
    mocks.invoke.mockImplementation(
      () =>
        new Promise<AcpSnapshot>((done) => {
          resolve = done;
        }),
    );
    render(<AcpSessionView {...props} />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalled());
    emit("session-exit-acp-alpha", { reason: "exit 1" });
    await act(async () => {
      resolve(ready());
    });
    expect(screen.queryByText(/ACP 已就绪/)).toBeNull();
    expect(screen.getByText(/ACP 会话已结束/)).toBeTruthy();
    expect(props.onExit).toHaveBeenCalledWith("acp-alpha", "exit 1");
  });

  it("remounts the existing handle and keeps newer live output over an old read", async () => {
    mocks.invoke.mockResolvedValue(
      ready({
        messages: [{ id: "m1", role: "assistant", text: "原会话输出" }],
      }),
    );
    const first = render(<AcpSessionView {...props} />);
    await screen.findByText("原会话输出");
    first.unmount();
    let resolve!: (value: AcpSnapshot) => void;
    mocks.invoke.mockImplementation(
      () =>
        new Promise<AcpSnapshot>((done) => {
          resolve = done;
        }),
    );
    render(<AcpSessionView {...props} />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
    emit(
      "acp-state-acp-alpha",
      ready({
        version: 5,
        messages: [{ id: "m2", role: "assistant", text: "较新的输出" }],
      }),
    );
    await act(async () => {
      resolve(ready());
    });
    expect(screen.getByText("较新的输出")).toBeTruthy();
    expect(
      mocks.invoke.mock.calls.map(([command, args]) => [
        command,
        args.sessionId,
      ]),
    ).toEqual([
      ["acp_snapshot", "acp-alpha"],
      ["acp_snapshot", "acp-alpha"],
    ]);
  });

  it("isolates delayed reads when switching between two handles", async () => {
    let resolveAlpha!: (value: AcpSnapshot) => void;
    mocks.invoke.mockImplementation(
      (_command: string, args: { sessionId: string }) =>
        args.sessionId === "acp-alpha"
          ? new Promise<AcpSnapshot>((done) => {
              resolveAlpha = done;
            })
          : Promise.resolve(
              ready({
                cliSessionId: "sess_beta",
                messages: [{ id: "beta", role: "assistant", text: "BETA" }],
              }),
            ),
    );
    const view = render(<AcpSessionView {...props} />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
    view.rerender(
      <AcpSessionView
        {...props}
        session={{ ...props.session, id: "acp-beta" }}
      />,
    );
    await screen.findByText("BETA");
    await act(async () => {
      resolveAlpha(
        ready({
          messages: [{ id: "alpha", role: "assistant", text: "ALPHA" }],
        }),
      );
    });
    expect(screen.queryByText("ALPHA")).toBeNull();
    expect(screen.getByText("BETA")).toBeTruthy();
  });

  it("shows the retained range after history or individual text is trimmed", async () => {
    mocks.invoke.mockResolvedValue(
      ready({
        historyRetention: {
          messageLimit: 400,
          toolCallLimit: 200,
          droppedMessages: 25,
          droppedToolCalls: 3,
          textTruncated: true,
        },
      }),
    );
    render(<AcpSessionView {...props} />);
    const note = await screen.findByLabelText("对话显示范围");
    expect(note.textContent).toContain("400");
    expect(note.textContent).toContain("200");
    expect(note.textContent).toContain("25 条消息");
    expect(note.textContent).toContain("3 个工具记录");
    expect(note.textContent).toContain("过长内容");
  });

  it.each(["messages", "tools"])(
    "shows the exact %s limit before the first eviction",
    async (kind) => {
      const snapshot = ready({
        messages:
          kind === "messages"
            ? Array.from({ length: 400 }, (_, i) => ({
                id: `m${i}`,
                role: "assistant" as const,
                text: `消息${i}`,
              }))
            : [],
        toolCalls:
          kind === "tools"
            ? Array.from({ length: 200 }, (_, i) => ({
                id: `t${i}`,
                title: `工具${i}`,
                status: "completed",
              }))
            : [],
        historyRetention: {
          messageLimit: 400,
          toolCallLimit: 200,
          droppedMessages: 0,
          droppedToolCalls: 0,
          textTruncated: false,
        },
      });
      mocks.invoke.mockResolvedValue(snapshot);
      render(<AcpSessionView {...props} />);
      const note = await screen.findByLabelText("对话显示范围");
      expect(note.textContent).toContain("400 条消息");
      expect(note.textContent).toContain("200 个工具记录");
      expect(note.textContent).toContain("已省略 0 条消息、0 个工具记录");
    },
  );

  it("accepts older snapshots without retention metadata", async () => {
    mocks.invoke.mockResolvedValue(ready());
    render(<AcpSessionView {...props} />);
    await screen.findByText(/ACP 已就绪/);
    expect(screen.queryByLabelText("对话显示范围")).toBeNull();
  });
});
