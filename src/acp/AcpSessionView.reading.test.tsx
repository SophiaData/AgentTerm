// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AcpSessionView from "./AcpSessionView";
import AcpRichText from "./AcpRichText";
import type { AcpSnapshot, AcpToolCall } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  writeText: vi.fn(),
  listeners: new Map<string, (event: { payload: AcpSnapshot }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  writeText: mocks.writeText,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (
      channel: string,
      handler: (event: { payload: AcpSnapshot }) => void,
    ) => {
      mocks.listeners.set(channel, handler);
      return () => {
        mocks.listeners.delete(channel);
      };
    },
  ),
}));

const props = {
  session: {
    id: "reading-1",
    toolId: "dsh",
    toolName: "DSH",
    projectPath: "E:\\synthetic",
  },
  visible: true,
  focused: true,
  focusRequest: 0,
  running: true,
  busy: false,
  onExit: vi.fn(),
  onConnection: vi.fn(),
};
function snapshot(toolCalls: AcpToolCall[] = []): AcpSnapshot {
  return {
    phase: "ready",
    busy: true,
    activeTurnId: 1,
    version: 1,
    messages: [],
    toolCalls,
  };
}
async function mount(value: AcpSnapshot) {
  mocks.invoke.mockImplementation(async (command: string) =>
    command === "acp_snapshot" ? value : undefined,
  );
  const view = render(<AcpSessionView {...props} />);
  await waitFor(() =>
    expect(mocks.listeners.has("acp-state-reading-1")).toBe(true),
  );
  await waitFor(() =>
    expect(
      screen
        .getByLabelText("发送消息给 DeepSeek Harness")
        .hasAttribute("disabled"),
    ).toBe(false),
  );
  return view;
}
function update(value: AcpSnapshot, sessionId = "reading-1") {
  act(() => {
    mocks.listeners.get(`acp-state-${sessionId}`)?.({ payload: value });
  });
}
async function toggle(card: HTMLDetailsElement, open: boolean) {
  fireEvent.click(card.querySelector("summary")!);
  await waitFor(() => expect(card.open).toBe(open));
}
beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.writeText.mockResolvedValue(undefined);
});
afterEach(() => {
  cleanup();
});

describe("ACP message reading", () => {
  it("starts running tools and diffs compact while preserving the full result", async () => {
    const detail = "已读取中文文件。" + "结果内容 ".repeat(100);
    await mount(
      snapshot([
        { id: "read", title: "读取文件", status: "in_progress", detail },
        {
          id: "edit",
          title: "更新文件",
          status: "completed",
          input: '{"old_string":"旧行","new_string":"新行"}',
        },
      ]),
    );
    const cards =
      document.querySelectorAll<HTMLDetailsElement>(".acp-tool-card");
    expect(Array.from(cards, (card) => card.open)).toEqual([false, false]);
    const preview = cards[0].querySelector(".acp-tool-preview")!;
    expect(preview.textContent).toContain("已读取中文文件");
    expect(preview.textContent!.length).toBeLessThan(180);
    expect(cards[0].querySelector("pre")!.textContent).toBe(detail);
  });

  it("keeps an explicit expansion and collapse through streaming and status changes", async () => {
    const base = snapshot([
      { id: "read", title: "读取", status: "in_progress", detail: "第一段" },
    ]);
    await mount(base);
    const card = document.querySelector<HTMLDetailsElement>(".acp-tool-card")!;
    if (!card.open) await toggle(card, true);
    update({
      ...base,
      version: 2,
      toolCalls: [
        { ...base.toolCalls[0], status: "completed", detail: "完整结果" },
      ],
    });
    expect(card.open).toBe(true);
    await toggle(card, false);
    update({
      ...base,
      version: 3,
      toolCalls: [
        { ...base.toolCalls[0], status: "failed", detail: "无法读取：不存在" },
      ],
    });
    expect(card.open).toBe(false);
    expect(card.querySelector("summary")!.textContent).toContain(
      "无法读取：不存在",
    );
  });

  it.each(["failed", "error"])(
    "shows %s details even while the card is collapsed",
    async (status) => {
      await mount(
        snapshot([
          {
            id: "failed",
            title: "检查",
            status,
            detail: "Error: fixture missing",
          },
        ]),
      );
      const card =
        document.querySelector<HTMLDetailsElement>(".acp-tool-card")!;
      expect(card.querySelector("summary")!.textContent).toContain(
        "Error: fixture missing",
      );
      expect(card.querySelector("summary")!.textContent).toContain("失败");
      expect(card.open).toBe(false);
      await toggle(card, true);
      expect(card.querySelector("pre")!.textContent).toBe(
        "Error: fixture missing",
      );
    },
  );

  it("keeps thought expansion after the assistant begins its reply", async () => {
    const base = {
      ...snapshot(),
      messages: [
        { id: "thought", role: "thought" as const, text: "思考第一段" },
      ],
    };
    await mount(base);
    const card =
      document.querySelector<HTMLDetailsElement>(".acp-thought-card")!;
    if (!card.open) await toggle(card, true);
    update({
      ...base,
      version: 2,
      messages: [
        ...base.messages,
        { id: "reply", role: "assistant", text: "回答" },
      ],
    });
    expect(card.open).toBe(true);
    await toggle(card, false);
    update({
      ...base,
      version: 3,
      messages: [{ ...base.messages[0], text: "思考第二段" }],
    });
    expect(card.open).toBe(false);
  });

  it("does not carry another session's expansion for reused tool IDs", async () => {
    const value = snapshot([
      { id: "same", title: "相同工具", status: "completed", detail: "结果" },
    ]);
    const view = await mount(value);
    await toggle(
      document.querySelector<HTMLDetailsElement>(".acp-tool-card")!,
      true,
    );
    view.rerender(
      <AcpSessionView
        {...props}
        session={{ ...props.session, id: "reading-2" }}
      />,
    );
    await waitFor(() =>
      expect(mocks.listeners.has("acp-state-reading-2")).toBe(true),
    );
    await screen.findByText("相同工具");
    expect(
      document.querySelector<HTMLDetailsElement>(".acp-tool-card")!.open,
    ).toBe(false);
  });

  it("copies raw tool input and output, including patch whitespace and CRLF", async () => {
    const input = ' {"path":"中文 文件.ts", "tab":"\\t"}\r\n';
    const detail =
      "--- a/中文 文件.ts\r\n+++ b/中文 文件.ts\r\n@@ -1 +1 @@\r\n-\t旧  \r\n+\t新  \r\n";
    await mount(
      snapshot([
        { id: "patch", title: "更新", status: "completed", input, detail },
      ]),
    );
    const card = document.querySelector<HTMLDetailsElement>(".acp-tool-card")!;
    if (!card.open) await toggle(card, true);
    fireEvent.click(within(card).getByRole("button", { name: "复制输入" }));
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenLastCalledWith(input),
    );
    fireEvent.click(within(card).getByRole("button", { name: "复制输出" }));
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenLastCalledWith(detail),
    );
    expect(card.querySelectorAll(".acp-diff-line").length).toBeGreaterThan(0);
  });

  it("renders output as text and keeps an absent failure reason explicit", async () => {
    await mount(
      snapshot([
        {
          id: "text",
          title: "读取",
          status: "completed",
          detail: '<img src=x onerror="alert(1)">',
        },
        { id: "empty", title: "失败工具", status: "failed" },
      ]),
    );
    expect(document.querySelector(".acp-feed img")).toBeNull();
    const cards = document.querySelectorAll(".acp-tool-card");
    expect(cards[1].querySelector("summary")!.textContent).toContain(
      "未提供失败详情",
    );
  });

  it("keeps reading position while tool output grows and follows only after returning to bottom", async () => {
    const value = snapshot([
      { id: "stream", title: "输出", status: "in_progress", detail: "第一段" },
    ]);
    await mount(value);
    const feed = document.querySelector<HTMLDivElement>(".acp-feed")!;
    Object.defineProperty(feed, "scrollHeight", {
      value: 1000,
      configurable: true,
    });
    Object.defineProperty(feed, "clientHeight", {
      value: 200,
      configurable: true,
    });
    feed.scrollTop = 100;
    fireEvent.scroll(feed);
    update({
      ...value,
      version: 2,
      toolCalls: [{ ...value.toolCalls[0], detail: "后续结果".repeat(300) }],
    });
    expect(feed.scrollTop).toBe(100);
    fireEvent.click(screen.getByRole("button", { name: "回到底部" }));
    expect(feed.scrollTop).toBe(1000);
  });

  it.each(["ts", "diff"])(
    "copies %s code fences without normalizing CRLF, tabs or trailing spaces",
    async (lang) => {
      const code =
        lang === "diff"
          ? "-\t旧  \r\n+\t新  \r\n"
          : "\tconst 中文 = 1;  \r\n\r\n";
      render(
        <AcpRichText text={`说明\r\n\`\`\`${lang}\r\n${code}\`\`\`\r\n`} />,
      );
      fireEvent.click(screen.getByRole("button", { name: "复制" }));
      await waitFor(() => expect(mocks.writeText).toHaveBeenCalledWith(code));
    },
  );

  it("copies the current unfinished code without including prose or another fence", async () => {
    const view = render(
      <AcpRichText
        text={"前文\n```txt\n第一块\n```\n中间\n```ts\n\tpartial"}
      />,
    );
    fireEvent.click(screen.getAllByRole("button", { name: "复制" })[1]);
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenLastCalledWith("\tpartial"),
    );
    view.rerender(
      <AcpRichText
        text={
          "前文\n```txt\n第一块\n```\n中间\n```ts\n\tpartial();  \n```\n后文"
        }
      />,
    );
    fireEvent.click(
      document.querySelectorAll<HTMLButtonElement>(
        ".acp-code-header button",
      )[1],
    );
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenLastCalledWith("\tpartial();  \n"),
    );
    fireEvent.click(
      document.querySelectorAll<HTMLButtonElement>(
        ".acp-code-header button",
      )[0],
    );
    await waitFor(() =>
      expect(mocks.writeText).toHaveBeenLastCalledWith("第一块\n"),
    );
  });

  it("highlights fenced TypeScript tokens while keeping the code text", () => {
    const view = render(
      <AcpRichText
        text={'```ts\nconst answer = 42; // note\nconst label = "ok";\n```'}
      />,
    );
    expect(view.container.querySelector(".acp-tok-keyword")?.textContent).toBe(
      "const",
    );
    expect(view.container.querySelector(".acp-tok-number")?.textContent).toBe(
      "42",
    );
    expect(view.container.querySelector(".acp-tok-string")?.textContent).toBe(
      '"ok"',
    );
    expect(view.container.querySelector(".acp-tok-comment")?.textContent).toBe(
      "// note",
    );
    expect(
      view.container.querySelector(".acp-code-pre")?.textContent,
    ).toContain("answer = 42");
  });

  it("windows a long conversation from the first frame and moves the window on scroll", async () => {
    const originalClientHeight = Object.getOwnPropertyDescriptor(
      HTMLElement.prototype,
      "clientHeight",
    );
    const originalRect = HTMLElement.prototype.getBoundingClientRect;
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.classList?.contains("acp-feed") ? 300 : 0;
      },
    });
    HTMLElement.prototype.getBoundingClientRect = function rect(
      this: HTMLElement,
    ) {
      const height = this.classList?.contains("acp-message") ? 40 : 0;
      return {
        x: 0,
        y: 0,
        top: 0,
        left: 0,
        right: 0,
        bottom: height,
        width: 0,
        height,
        toJSON: () => ({}),
      } as DOMRect;
    };
    try {
      const messages = Array.from({ length: 120 }, (_, index) => ({
        id: `row-${index}`,
        role: index % 2 === 0 ? ("user" as const) : ("assistant" as const),
        text: `row-${index}`,
      }));
      mocks.invoke.mockImplementation(async (command: string) =>
        command === "acp_snapshot"
          ? {
              ...snapshot([
                { id: "tool-1", title: "检查", status: "completed" },
              ]),
              messages: [
                { id: "thought-1", role: "thought", text: "保留思考" },
                ...messages,
              ],
              timeline: [
                { kind: "tool", id: "tool-1" },
                { kind: "message", id: "thought-1" },
                ...messages.map(({ id }) => ({ kind: "message", id })),
              ],
              version: 1,
            }
          : undefined,
      );
      render(<AcpSessionView {...props} />);
      await waitFor(() =>
        expect(mocks.listeners.has("acp-state-reading-1")).toBe(true),
      );
      const feed = document.querySelector(".acp-feed") as HTMLDivElement;
      await waitFor(() =>
        expect(feed.querySelectorAll(".acp-message").length).toBeGreaterThan(0),
      );
      // The first frame after layout is already windowed: never all 120 rows.
      expect(feed.querySelectorAll(".acp-message").length).toBeLessThan(40);
      expect(feed.querySelector(".acp-feed-spacer")).toBeTruthy();
      expect(feed.textContent).toContain("row-0");
      expect(feed.textContent).not.toContain("row-119");
      for (const card of feed.querySelectorAll<HTMLDetailsElement>("details")) {
        card.open = true;
        fireEvent(card, new Event("toggle"));
      }
      expect(feed.querySelectorAll("details[open]")).toHaveLength(2);

      // Give the scroll handler a measurable distance from the bottom in jsdom.
      Object.defineProperty(feed, "scrollHeight", { value: 8_000 });
      feed.scrollTop = 2000;
      fireEvent.scroll(feed);
      await waitFor(() => expect(feed.textContent).not.toContain("row-0"));
      const texts = Array.from(
        feed.querySelectorAll(".acp-message-body"),
        (node) => node.textContent ?? "",
      );
      expect(feed.querySelectorAll(".acp-message").length).toBeLessThan(40);
      expect(texts).not.toContain("row-0");
      expect(
        texts.some((text) =>
          /^row-(2[0-9]|[3-9][0-9]|1[0-9][0-9])$/.test(text),
        ),
      ).toBe(true);
      expect(feed.querySelectorAll("details")).toHaveLength(0);
      feed.scrollTop = 0;
      fireEvent.scroll(feed);
      await waitFor(() =>
        expect(feed.querySelectorAll("details[open]")).toHaveLength(2),
      );
    } finally {
      if (originalClientHeight) {
        Object.defineProperty(
          HTMLElement.prototype,
          "clientHeight",
          originalClientHeight,
        );
      } else {
        Reflect.deleteProperty(HTMLElement.prototype, "clientHeight");
      }
      HTMLElement.prototype.getBoundingClientRect = originalRect;
    }
  });

  function watchFeedGeometry(initialHeight: number) {
    const observers = new Map<Element, ResizeObserverCallback>();
    class Observer {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe(target: Element) {
        observers.set(target, this.callback);
      }
      unobserve(target: Element) {
        observers.delete(target);
      }
      disconnect() {
        for (const [target, callback] of observers) {
          if (callback === this.callback) observers.delete(target);
        }
      }
    }
    let height = initialHeight;
    const heightMock = vi
      .spyOn(Element.prototype, "clientHeight", "get")
      .mockImplementation(function (this: Element) {
        return this.classList.contains("acp-feed") ? height : 0;
      });
    vi.stubGlobal("ResizeObserver", Observer);
    return {
      setHeight(next: number) {
        height = next;
      },
      resize(target: Element) {
        act(() =>
          observers.get(target)?.(
            [{ target } as ResizeObserverEntry],
            {} as ResizeObserver,
          ),
        );
      },
      dispose() {
        heightMock.mockRestore();
        vi.unstubAllGlobals();
      },
    };
  }

  function longHistory(count: number, version: number): AcpSnapshot {
    return {
      ...snapshot([
        {
          id: "details",
          title: "历史工具",
          status: "completed",
          detail: "完整结果",
        },
      ]),
      version,
      messages: Array.from({ length: count }, (_, index) => ({
        id: `history-${index}`,
        role: "user",
        text: `历史条目 ${index}`,
      })),
      timeline: [
        { kind: "tool", id: "details" },
        ...Array.from({ length: count }, (_, index) => ({
          kind: "message" as const,
          id: `history-${index}`,
        })),
      ],
    };
  }

  it("keeps the virtual feed bounded and restores reading position after a hidden zero-height layout", async () => {
    const geometry = watchFeedGeometry(300);
    try {
      const view = await mount(longHistory(120, 1));
      const feed = view.container.querySelector<HTMLDivElement>(".acp-feed")!;
      Object.defineProperty(feed, "scrollHeight", { value: 8400 });
      const onSnapshot = vi.fn();
      const tool = () =>
        feed.querySelector<HTMLDetailsElement>(".acp-tool-card");
      await toggle(tool()!, true);
      feed.scrollTop = 100;
      fireEvent.scroll(feed);
      expect(screen.getByRole("button", { name: "回到底部" })).toBeTruthy();
      view.rerender(
        <AcpSessionView {...props} visible={false} onSnapshot={onSnapshot} />,
      );
      geometry.setHeight(0);
      feed.scrollTop = 0;
      geometry.resize(feed);
      update(longHistory(125, 2));
      expect(onSnapshot).toHaveBeenCalledWith(
        expect.objectContaining({ version: 2 }),
      );
      expect(feed.querySelectorAll(".acp-message").length).toBeLessThan(40);

      view.rerender(
        <AcpSessionView {...props} visible onSnapshot={onSnapshot} />,
      );
      expect(feed.scrollTop).toBe(0);
      geometry.setHeight(300);
      geometry.resize(feed);
      await waitFor(() => expect(feed.scrollTop).toBe(100));
      expect(tool()?.open).toBe(true);
      expect(screen.getByRole("button", { name: "回到底部" })).toBeTruthy();
    } finally {
      cleanup();
      geometry.dispose();
    }
  });

  it("keeps a never-measured background history bounded and follows the latest output on reveal", async () => {
    const geometry = watchFeedGeometry(0);
    try {
      const onSnapshot = vi.fn();
      mocks.invoke.mockImplementation(async (command: string) =>
        command === "acp_snapshot" ? longHistory(120, 1) : undefined,
      );
      const view = render(
        <AcpSessionView {...props} visible={false} onSnapshot={onSnapshot} />,
      );
      const feed = view.container.querySelector<HTMLDivElement>(".acp-feed")!;
      const count = () => feed.querySelectorAll(".acp-message").length;
      await waitFor(() => expect(onSnapshot).toHaveBeenCalledTimes(1));
      expect(feed.querySelector(".acp-feed-spacer")).toBeTruthy();
      expect(count()).toBeLessThan(40);
      update(longHistory(125, 2));
      expect(onSnapshot).toHaveBeenCalledTimes(2);
      expect(count()).toBeLessThan(40);

      Object.defineProperty(feed, "scrollHeight", { value: 125 * 70 + 56 });
      geometry.setHeight(300);
      view.rerender(
        <AcpSessionView {...props} visible onSnapshot={onSnapshot} />,
      );
      await waitFor(() => expect(feed.textContent).toContain("历史条目 124"));
      expect(screen.queryByRole("button", { name: "回到底部" })).toBeNull();
      expect(count()).toBeLessThan(40);
    } finally {
      cleanup();
      geometry.dispose();
    }
  });

  it("keeps the window stable when the observer reports a different content box", async () => {
    const observed = new Map<Element, ResizeObserverCallback>();
    class Observer {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe(node: Element) {
        observed.set(node, this.callback);
      }
      unobserve(node: Element) {
        observed.delete(node);
      }
      disconnect() {
        observed.clear();
      }
    }
    const originalClientHeight = Object.getOwnPropertyDescriptor(
      HTMLElement.prototype,
      "clientHeight",
    );
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.classList.contains("acp-feed") ? 300 : 0;
      },
    });
    const rect = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockImplementation(function (this: HTMLElement) {
        return { height: 40 } as DOMRect;
      });
    vi.stubGlobal("ResizeObserver", Observer);
    try {
      const view = await mount({
        ...snapshot(),
        messages: Array.from({ length: 120 }, (_, index) => ({
          id: String(index),
          role: "user",
          text: `第 ${index} 条`,
        })),
      });
      const feed = view.container.querySelector(".acp-feed")!;
      const first = feed.querySelector(".acp-message")!;
      const before = feed.querySelectorAll(".acp-message").length;
      const observer = observed.get(first);
      expect(observer).toBeDefined();
      act(() => {
        observer?.(
          [
            {
              target: first,
              contentRect: { height: 400 },
            } as ResizeObserverEntry,
          ],
          {} as ResizeObserver,
        );
      });
      expect(feed.querySelectorAll(".acp-message")).toHaveLength(before);
    } finally {
      vi.unstubAllGlobals();
      rect.mockRestore();
      if (originalClientHeight)
        Object.defineProperty(
          HTMLElement.prototype,
          "clientHeight",
          originalClientHeight,
        );
      else Reflect.deleteProperty(HTMLElement.prototype, "clientHeight");
    }
  });

  it("colours comments only where the fenced language supports them", () => {
    const view = render(
      <>
        <AcpRichText text={"```css\n.button { color: #fff; }\n```"} />
        <AcpRichText text={"```js\nclass A { #field = 1; } // note\n```"} />
        <AcpRichText
          text={"```rust\n#[derive(Debug)]\nstruct A; // note\n```"}
        />
        <AcpRichText text={"```python\nx = 1  # note\n```"} />
      </>,
    );
    const blocks = Array.from(view.container.querySelectorAll(".acp-code-pre"));
    expect(blocks).toHaveLength(4);
    expect(blocks[0].querySelector(".acp-tok-comment")).toBeNull();
    expect(blocks[0].textContent).toContain("#fff");
    expect(blocks[1].querySelector(".acp-tok-comment")?.textContent).toBe(
      "// note",
    );
    expect(blocks[1].textContent).toContain("#field");
    expect(blocks[2].querySelector(".acp-tok-comment")?.textContent).toBe(
      "// note",
    );
    expect(blocks[2].textContent).toContain("#[derive(Debug)]");
    expect(blocks[3].querySelector(".acp-tok-comment")?.textContent).toBe(
      "# note",
    );
  });
});
