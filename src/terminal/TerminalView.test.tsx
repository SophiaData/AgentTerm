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
import { getThemePreset } from "../theme";
import { invoke } from "@tauri-apps/api/core";
import TerminalView from "./TerminalView";
import { connectSession } from "./sessionTransport";

const mocks = vi.hoisted(() => ({
  readText: vi.fn(async () => "合成粘贴文本\n第二行"),
  writeText: vi.fn<(text: string) => Promise<void>>(async () => {}),
  initOptions: null as null | Record<string, unknown>,
  terminal: {
    options: { disableStdin: true } as {
      disableStdin: boolean;
      theme?: unknown;
    },
    rows: 24,
    cols: 80,
    getSelection: vi.fn(() => "合成选中文字"),
    paste: vi.fn(),
    focus: vi.fn(),
    write: vi.fn(),
    open: vi.fn(),
    loadAddon: vi.fn(),
    dispose: vi.fn(),
    scrollToBottom: vi.fn(),
    scrollLines: vi.fn(),
    refresh: vi.fn(),
    buffer: { active: { viewportY: 12, baseY: 20 } },
    onScroll: vi.fn<(cb: () => void) => { dispose: () => void }>(() => ({
      dispose: vi.fn(),
    })),
    onData: vi.fn<(cb: (text: string) => void) => { dispose: () => void }>(
      () => ({ dispose: vi.fn() }),
    ),
    attachCustomKeyEventHandler: vi.fn(),
    unicode: { activeVersion: "6" },
  },
}));

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    constructor(opts?: Record<string, unknown>) {
      mocks.initOptions = opts ?? null;
      return mocks.terminal;
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit() {}
  },
}));
const addonMocks = vi.hoisted(() => ({
  findNext: vi.fn(() => true),
  findPrevious: vi.fn(() => true),
  clearDecorations: vi.fn(),
  webglDisposed: vi.fn(),
  contextLossDispose: vi.fn(),
  onContextLoss: vi.fn(),
  searchAvailable: true,
  linksHandler: null as ((event: MouseEvent, uri: string) => void) | null,
}));
vi.mock("@xterm/addon-search", () => ({
  SearchAddon: class {
    constructor() {
      if (!addonMocks.searchAvailable) throw new Error("search unavailable");
    }
    findNext = addonMocks.findNext;
    findPrevious = addonMocks.findPrevious;
    clearDecorations = addonMocks.clearDecorations;
  },
}));
vi.mock("@xterm/addon-webgl", () => ({
  WebglAddon: class {
    onContextLoss = (listener: () => void) => {
      addonMocks.onContextLoss(listener);
      return { dispose: addonMocks.contextLossDispose };
    };
    dispose = addonMocks.webglDisposed;
  },
}));
vi.mock("@xterm/addon-unicode11", () => ({ Unicode11Addon: class {} }));
vi.mock("@xterm/addon-web-links", () => ({
  WebLinksAddon: class {
    constructor(handler?: (event: MouseEvent, uri: string) => void) {
      addonMocks.linksHandler = handler ?? null;
    }
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  readText: mocks.readText,
  writeText: mocks.writeText,
}));
vi.mock("./sessionTransport", () => ({ connectSession: vi.fn() }));

const props = {
  session: {
    id: "test",
    toolId: "codex",
    toolName: "Codex",
    projectPath: "test-project",
  },
  visible: true,
  focused: true,
  focusRequest: 0,
  running: true,
  busy: false,
  onExit: vi.fn(),
  onConnection: vi.fn(),
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.initOptions = null;
  mocks.terminal.options = { disableStdin: true };
  mocks.terminal.unicode = { activeVersion: "6" };
  addonMocks.findNext.mockReturnValue(true);
  addonMocks.findPrevious.mockReturnValue(true);
  addonMocks.searchAvailable = true;
  addonMocks.linksHandler = null;
  mocks.terminal.buffer = { active: { viewportY: 20, baseY: 20 } };
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.stubGlobal(
    "requestAnimationFrame",
    vi.fn(() => 0),
  );
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  vi.mocked(connectSession).mockImplementation((_id, _bridge, callbacks) => {
    callbacks.phase("ready", null);
    return { send: vi.fn(), dispose: vi.fn(), ready: Promise.resolve() };
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("terminal clipboard wiring", () => {
  it("pastes a quoted file into the matching ready terminal only", async () => {
    const session = { ...props.session, projectPath: "E:\\项目" };
    const complete = vi.fn();
    const reference = {
      sessionId: session.id,
      projectPath: session.projectPath,
      relativePath: "docs/验收 报告.md",
      complete,
    };
    const view = render(
      <TerminalView {...props} session={session} fileReference={reference} />,
    );
    await waitFor(() => expect(complete).toHaveBeenCalledExactlyOnceWith(true));
    expect(mocks.terminal.paste).toHaveBeenCalledExactlyOnceWith(
      ' "E:\\项目\\docs\\验收 报告.md" ',
    );
    const rejected = vi.fn();
    view.rerender(
      <TerminalView
        {...props}
        session={session}
        fileReference={{ ...reference, sessionId: "other", complete: rejected }}
      />,
    );
    expect(rejected).toHaveBeenCalledExactlyOnceWith(false);
    expect(mocks.terminal.paste).toHaveBeenCalledTimes(1);
  });

  const sendKey = (
    handler: (event: KeyboardEvent) => boolean,
    key: string,
    init: KeyboardEventInit = {},
  ) =>
    handler(
      new KeyboardEvent("keydown", {
        key,
        cancelable: true,
        ...init,
      }),
    );

  it("connects the xterm key handler to native clipboard without redundant toolbar buttons", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    expect(screen.queryByRole("button", { name: "简洁模式" })).toBeNull();
    expect(screen.queryByRole("button", { name: "复制" })).toBeNull();
    expect(screen.queryByRole("button", { name: "粘贴" })).toBeNull();
    expect(screen.queryByRole("button", { name: "输入终端" })).toBeNull();
    expect(screen.queryByRole("button", { name: "回到底部" })).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();

    expect(mocks.readText).not.toHaveBeenCalled();
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    expect(sendKey(handler, "c", { ctrlKey: true })).toBe(false);
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenCalledExactlyOnceWith("合成选中文字"),
    );
    expect(sendKey(handler, "v", { ctrlKey: true })).toBe(false);
    await waitFor(() =>
      expect(mocks.terminal.paste).toHaveBeenCalledExactlyOnceWith(
        "合成粘贴文本\n第二行",
      ),
    );
  });

  it.each([false, true])(
    "cancels a pending paste when focus leaves the terminal, even after returning: %s",
    async (returnBeforeClipboardResolves) => {
      let finishRead!: (text: string) => void;
      mocks.readText.mockImplementationOnce(
        () => new Promise<string>((resolve) => (finishRead = resolve)),
      );
      const { container } = render(
        <>
          <TerminalView {...props} />
          <input aria-label="会话名称" />
        </>,
      );
      await waitFor(() =>
        expect(
          mocks.terminal.attachCustomKeyEventHandler,
        ).toHaveBeenCalledOnce(),
      );
      const terminalInput = document.createElement("textarea");
      container.querySelector(".terminal-host")!.appendChild(terminalInput);
      terminalInput.focus();
      const handler = mocks.terminal.attachCustomKeyEventHandler.mock
        .calls[0][0] as (event: KeyboardEvent) => boolean;
      sendKey(handler, "v", { ctrlKey: true });
      expect(mocks.readText).toHaveBeenCalledOnce();

      const nameInput = screen.getByRole("textbox", { name: "会话名称" });
      act(() => {
        nameInput.focus();
        if (returnBeforeClipboardResolves) terminalInput.focus();
      });
      mocks.terminal.focus.mockClear();
      await act(async () => finishRead("不可延迟发送的旧输入"));

      expect(mocks.terminal.paste).not.toHaveBeenCalled();
      expect(mocks.terminal.focus).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(
        returnBeforeClipboardResolves ? terminalInput : nameInput,
      );
      expect(connectSession).toHaveBeenCalledOnce();

      terminalInput.focus();
      mocks.readText.mockResolvedValueOnce("重新聚焦后主动粘贴");
      sendKey(handler, "v", { ctrlKey: true });
      await waitFor(() =>
        expect(mocks.terminal.paste).toHaveBeenCalledExactlyOnceWith(
          "重新聚焦后主动粘贴",
        ),
      );
    },
  );

  it("keeps copy available after exit while ignoring paste", async () => {
    vi.mocked(connectSession).mockImplementation((_id, _bridge, callbacks) => {
      callbacks.phase("exited", null);
      return { send: vi.fn(), dispose: vi.fn(), ready: Promise.resolve() };
    });
    render(<TerminalView {...props} running={false} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    expect(sendKey(handler, "v", { ctrlKey: true })).toBe(false);
    expect(sendKey(handler, "c", { ctrlKey: true })).toBe(false);
    await waitFor(() => expect(mocks.writeText).toHaveBeenCalledOnce());
    expect(mocks.readText).not.toHaveBeenCalled();
  });

  it("allows dismissing a paste failure alert manually", async () => {
    mocks.readText.mockRejectedValueOnce(new Error("no text"));
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    sendKey(handler, "v", { ctrlKey: true });
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("粘贴失败");
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("clears a paste failure alert when typing into the terminal", async () => {
    mocks.readText.mockRejectedValueOnce(new Error("no text"));
    render(<TerminalView {...props} />);
    await waitFor(() => expect(mocks.terminal.onData).toHaveBeenCalledOnce());
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    sendKey(handler, "v", { ctrlKey: true });
    await screen.findByRole("alert");
    const onDataHandler = mocks.terminal.onData.mock.calls[0][0] as (
      text: string,
    ) => void;
    act(() => {
      onDataHandler("ls\r");
    });
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("auto-dismisses a clipboard failure alert after 6 seconds", async () => {
    vi.useFakeTimers();
    try {
      mocks.readText.mockRejectedValueOnce(new Error("no text"));
      render(<TerminalView {...props} />);
      await act(async () => {
        await Promise.resolve();
      });
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce();
      const handler = mocks.terminal.attachCustomKeyEventHandler.mock
        .calls[0][0] as (event: KeyboardEvent) => boolean;
      await act(async () => {
        sendKey(handler, "v", { ctrlKey: true });
        await Promise.resolve();
      });
      expect(screen.getByRole("alert").textContent).toContain("粘贴失败");
      act(() => {
        vi.advanceTimersByTime(6000);
      });
      expect(screen.queryByRole("alert")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("applies initial theme and updates terminal options live without reconnecting", async () => {
    const { rerender } = render(<TerminalView {...props} themeId="nord" />);
    await waitFor(() => expect(connectSession).toHaveBeenCalledOnce());
    expect(mocks.initOptions?.theme).toEqual(getThemePreset("nord").terminal);

    rerender(<TerminalView {...props} themeId="light" />);
    await waitFor(() =>
      expect(mocks.terminal.options.theme).toEqual(
        getThemePreset("light").terminal,
      ),
    );
    expect(connectSession).toHaveBeenCalledOnce();
  });

  it("restores input focus after a tab becomes visible and cancels stale requests", async () => {
    const frames = new Map<number, FrameRequestCallback>();
    let nextId = 0;
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      frames.set(++nextId, cb);
      return nextId;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
    const { rerender } = render(
      <TerminalView {...props} visible={false} focused={false} />,
    );
    await waitFor(() => expect(connectSession).toHaveBeenCalledOnce());
    frames.clear();
    rerender(<TerminalView {...props} focusRequest={1} />);
    expect(mocks.terminal.focus).not.toHaveBeenCalled();
    for (const cb of [...frames.values()]) cb(0);
    expect(mocks.terminal.focus).toHaveBeenCalledOnce();
    frames.clear();
    rerender(<TerminalView {...props} focusRequest={2} />);
    rerender(
      <TerminalView
        {...props}
        focused={false}
        visible={false}
        focusRequest={3}
      />,
    );
    for (const cb of [...frames.values()]) cb(0);
    expect(mocks.terminal.focus).toHaveBeenCalledOnce();
  });

  it("scrolls to bottom with xterm native APIs without DOM hacks or refresh", async () => {
    const rafQueue: FrameRequestCallback[] = [];
    vi.stubGlobal(
      "requestAnimationFrame",
      vi.fn((cb: FrameRequestCallback) => {
        rafQueue.push(cb);
        return rafQueue.length;
      }),
    );
    const flushRaf = () => {
      let guard = 0;
      while (rafQueue.length > 0 && guard < 10) {
        guard += 1;
        const batch = rafQueue.splice(0, rafQueue.length);
        for (const cb of batch) cb(0);
      }
    };

    mocks.terminal.buffer = { active: { viewportY: 5, baseY: 18 } };
    const { container, rerender } = render(
      <TerminalView {...props} visible={false} />,
    );
    await waitFor(() => expect(mocks.terminal.onScroll).toHaveBeenCalledOnce());
    flushRaf();

    const host = container.querySelector(".terminal-host")!;
    const viewport = document.createElement("div");
    viewport.className = "xterm-viewport";
    Object.defineProperty(viewport, "scrollHeight", {
      value: 480,
      configurable: true,
    });
    viewport.scrollTop = 40;
    host.appendChild(viewport);

    fireEvent.click(screen.getByRole("button", { name: "回到底部" }));
    expect(mocks.terminal.scrollToBottom).toHaveBeenCalled();
    expect(mocks.terminal.scrollLines).not.toHaveBeenCalled();
    expect(mocks.terminal.refresh).not.toHaveBeenCalled();
    expect(viewport.scrollTop).toBe(40);
    expect(screen.queryByRole("button", { name: "回到底部" })).toBeNull();

    mocks.terminal.scrollToBottom.mockClear();
    mocks.terminal.buffer = { active: { viewportY: 5, baseY: 18 } };
    viewport.scrollTop = 10;

    rerender(<TerminalView {...props} visible={true} />);
    await waitFor(() => expect(rafQueue.length).toBeGreaterThan(0));
    flushRaf();

    expect(mocks.terminal.scrollToBottom).toHaveBeenCalled();
    expect(mocks.terminal.refresh).not.toHaveBeenCalled();
    expect(mocks.terminal.scrollLines).not.toHaveBeenCalled();
    expect(viewport.scrollTop).toBe(10);
  });

  it("loads the unicode, web-links, search and webgl addons", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() => expect(connectSession).toHaveBeenCalledOnce());
    // fit + unicode11 + web-links + search + webgl
    expect(mocks.terminal.loadAddon).toHaveBeenCalledTimes(5);
    expect(mocks.terminal.unicode.activeVersion).toBe("11");
  });

  it("coalesces terminal output into one xterm write per animation frame", async () => {
    const rafQueue: FrameRequestCallback[] = [];
    vi.stubGlobal(
      "requestAnimationFrame",
      vi.fn((cb: FrameRequestCallback) => {
        rafQueue.push(cb);
        return rafQueue.length;
      }),
    );
    const flushRaf = () => {
      let guard = 0;
      while (rafQueue.length > 0 && guard < 10) {
        guard += 1;
        const batch = rafQueue.splice(0, rafQueue.length);
        for (const cb of batch) cb(0);
      }
    };
    render(<TerminalView {...props} />);
    await waitFor(() => expect(connectSession).toHaveBeenCalledOnce());
    const callbacks = vi.mocked(connectSession).mock.calls[0][2] as unknown as {
      output: (text: string) => void;
    };
    act(() => {
      callbacks.output("hello ");
      callbacks.output("world");
    });
    expect(mocks.terminal.write).not.toHaveBeenCalled();
    act(() => flushRaf());
    expect(mocks.terminal.write).toHaveBeenCalledOnce();
    expect(mocks.terminal.write.mock.calls[0][0]).toBe("hello world");
    act(() => callbacks.output("!"));
    act(() => flushRaf());
    expect(mocks.terminal.write).toHaveBeenCalledTimes(2);
    expect(mocks.terminal.write.mock.calls[1][0]).toBe("!");
  });

  it("opens terminal search with Ctrl+F and drives next, previous and Esc", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    expect(sendKey(handler, "f", { ctrlKey: true, cancelable: true })).toBe(
      false,
    );
    const input = await screen.findByRole("textbox", {
      name: "在终端中搜索",
    });
    fireEvent.change(input, { target: { value: "needle" } });
    expect(addonMocks.findNext).toHaveBeenLastCalledWith("needle");
    fireEvent.keyDown(input, { key: "Enter" });
    expect(addonMocks.findNext).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(addonMocks.findPrevious).toHaveBeenLastCalledWith("needle");
    fireEvent.click(screen.getByRole("button", { name: "下一个匹配" }));
    expect(addonMocks.findNext).toHaveBeenCalledTimes(3);
    fireEvent.click(screen.getByRole("button", { name: "上一个匹配" }));
    expect(addonMocks.findPrevious).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "在终端中搜索" })).toBeNull();
    expect(addonMocks.clearDecorations).toHaveBeenCalled();
  });

  it("opens hyperlinks only through the validated external-link command", async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    render(<TerminalView {...props} />);
    await waitFor(() => expect(addonMocks.linksHandler).not.toBeNull());
    const event = { preventDefault: vi.fn() } as unknown as MouseEvent;
    addonMocks.linksHandler?.(event, "https://example.com/docs");
    expect(event.preventDefault).toHaveBeenCalled();
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("open_external_link", {
      url: "https://example.com/docs",
    });
  });

  it("keeps the search bar closed when the search addon is unavailable", async () => {
    addonMocks.searchAvailable = false;
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    expect(sendKey(handler, "f", { ctrlKey: true })).toBe(true);
    expect(screen.queryByRole("textbox", { name: "在终端中搜索" })).toBeNull();
  });

  it("ignores Ctrl+F while an IME composition is active", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    expect(sendKey(handler, "f", { ctrlKey: true, isComposing: true })).toBe(
      true,
    );
    expect(screen.queryByRole("textbox", { name: "在终端中搜索" })).toBeNull();
    expect(sendKey(handler, "f", { ctrlKey: true })).toBe(false);
    expect(
      await screen.findByRole("textbox", { name: "在终端中搜索" }),
    ).toBeTruthy();
  });

  it("ignores Enter and Escape in the search box while composing", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const handler = mocks.terminal.attachCustomKeyEventHandler.mock
      .calls[0][0] as (event: KeyboardEvent) => boolean;
    sendKey(handler, "f", { ctrlKey: true });
    const input = await screen.findByRole("textbox", {
      name: "在终端中搜索",
    });
    fireEvent.change(input, { target: { value: "needle" } });
    expect(addonMocks.findNext).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });
    expect(addonMocks.findNext).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(input, { key: "Escape", isComposing: true });
    expect(
      screen.queryByRole("textbox", { name: "在终端中搜索" }),
    ).not.toBeNull();
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "在终端中搜索" })).toBeNull();
  });

  it("rejects empty and oversized dropped files before reading them", async () => {
    const { container } = render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const frame = container.querySelector(".terminal-frame") as HTMLElement;
    const empty = new File([], "empty.txt");
    const big = new File(["x"], "big.bin");
    Object.defineProperty(big, "size", { value: 64 * 1024 * 1024 + 1 });
    const readBig = vi.fn(async () => new ArrayBuffer(1));
    Object.defineProperty(big, "arrayBuffer", { value: readBig });
    fireEvent.drop(frame, { dataTransfer: { files: [empty, big] } });
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("2 个文件未能保存");
    expect(readBig).not.toHaveBeenCalled();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith(
      "save_terminal_dropped_file",
      expect.anything(),
    );
  });

  it("reports how many dropped files could not be processed as a status notice", async () => {
    vi.mocked(invoke).mockResolvedValueOnce("C:\\tmp\\small.txt");
    const { container } = render(<TerminalView {...props} />);
    await waitFor(() =>
      expect(mocks.terminal.attachCustomKeyEventHandler).toHaveBeenCalledOnce(),
    );
    const frame = container.querySelector(".terminal-frame") as HTMLElement;
    const small = new File(["abc"], "small.txt");
    Object.defineProperty(small, "arrayBuffer", {
      value: vi.fn(async () => new ArrayBuffer(3)),
    });
    const big = new File(["x"], "big.bin");
    Object.defineProperty(big, "size", { value: 64 * 1024 * 1024 + 1 });
    fireEvent.drop(frame, { dataTransfer: { files: [small, big] } });
    const notice = await screen.findByText(/1 个文件未能处理/);
    expect(notice.closest('[role="status"]')).not.toBeNull();
    expect(mocks.terminal.paste).toHaveBeenCalledWith('"C:\\tmp\\small.txt"');
  });

  it("disposes the webgl addon when its drawing context is lost", async () => {
    render(<TerminalView {...props} />);
    await waitFor(() => expect(addonMocks.onContextLoss).toHaveBeenCalled());
    const listener = addonMocks.onContextLoss.mock.calls[0][0] as () => void;
    act(() => listener());
    expect(addonMocks.webglDisposed).toHaveBeenCalledOnce();
  });

  it("flushes buffered output immediately while the document is hidden", async () => {
    let output: ((text: string) => void) | null = null;
    vi.mocked(connectSession).mockImplementation((_id, _bridge, callbacks) => {
      callbacks.phase("ready", null);
      output = callbacks.output;
      return { send: vi.fn(), dispose: vi.fn(), ready: Promise.resolve() };
    });
    const original = Object.getOwnPropertyDescriptor(
      document,
      "visibilityState",
    );
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    try {
      render(<TerminalView {...props} />);
      await waitFor(() => expect(output).not.toBeNull());
      act(() => output?.("hidden-output"));
      expect(mocks.terminal.write).toHaveBeenCalledWith(
        "hidden-output",
        expect.any(Function),
      );
    } finally {
      if (original)
        Object.defineProperty(document, "visibilityState", original);
      else {
        delete (document as unknown as Record<string, unknown>).visibilityState;
      }
    }
  });

  it("shows a reattached tail status and escalates replay gaps to an alert", async () => {
    vi.mocked(connectSession).mockImplementationOnce(
      (_id, _bridge, callbacks) => {
        callbacks.reattach?.({
          reattached: true,
          replayGap: false,
          reattachNotice: "已重新附着并恢复新终端尾部画面",
        });
        callbacks.phase("ready", null);
        return { send: vi.fn(), dispose: vi.fn(), ready: Promise.resolve() };
      },
    );
    const view = render(
      <TerminalView
        {...props}
        session={{ ...props.session, reattached: true }}
      />,
    );
    const status = await screen.findByRole("status");
    expect(status.textContent).toContain("新终端尾部画面");

    vi.mocked(connectSession).mockImplementationOnce(
      (_id, _bridge, callbacks) => {
        callbacks.reattach?.({
          reattached: true,
          replayGap: true,
          reattachNotice: "回放窗口已裁剪，非连续 epoch，前缀丢失",
        });
        callbacks.phase("ready", null);
        return { send: vi.fn(), dispose: vi.fn(), ready: Promise.resolve() };
      },
    );
    view.rerender(
      <TerminalView
        {...props}
        session={{ ...props.session, id: "gap" }}
      />,
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("前缀丢失");
  });

  it("shows unknown daemon recovery as needing verification without faking a run", async () => {
    render(
      <TerminalView
        {...props}
        session={{
          ...props.session,
          reattached: false,
          daemonFailureReason: "daemon 会话缺失，未伪造退出",
          reattachNotice: "无法确认后台会话，终端状态需人工核实",
        }}
      />,
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("人工核实");
    expect(screen.queryByText("进程已结束")).toBeNull();
  });
});
