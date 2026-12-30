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
import AcpComposer from "./AcpComposer";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

class ControlledReader {
  static readers: ControlledReader[] = [];
  result: string | null = null;
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  abort = vi.fn(() => this.onabort?.());
  readAsDataURL() {
    ControlledReader.readers.push(this);
  }
  succeed() {
    this.result = "data:image/png;base64,AQID";
    this.onload?.();
  }
  fail() {
    this.onerror?.();
  }
}

function props() {
  return {
    sessionId: "one",
    phase: "ready" as const,
    running: true,
    busy: false,
    modelBusy: false,
    visible: true,
    focused: true,
    focusRequest: 0,
    availableCommands: [],
    lastAssistantText: null,
    onSendPrompt: vi.fn().mockResolvedValue(true),
    onCancelTurn: vi.fn().mockResolvedValue(undefined),
    onFocusConfig: vi.fn(),
    onActionError: vi.fn(),
  };
}
function input() {
  return screen.getByLabelText(
    "发送消息给 DeepSeek Harness",
  ) as HTMLTextAreaElement;
}
function type(text: string) {
  fireEvent.change(input(), {
    target: { value: text, selectionStart: text.length },
  });
}
function upload(...names: string[]) {
  fireEvent.change(screen.getByLabelText("上传图片附件"), {
    target: {
      files: names.map(
        (name) => new File(["image"], name, { type: "image/png" }),
      ),
    },
  });
}
async function complete(index: number, fail = false) {
  await act(async () => {
    if (fail) ControlledReader.readers[index].fail();
    else ControlledReader.readers[index].succeed();
  });
}
beforeEach(() => {
  vi.clearAllMocks();
  ControlledReader.readers = [];
  vi.stubGlobal("FileReader", ControlledReader);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("DSH composer input and attachments", () => {
  it.each(["paste", "drop"])(
    "supports %s images through the same reading and send checks",
    async (kind) => {
      const p = props();
      render(<AcpComposer {...p} />);
      const file = new File(["image"], "clipboard.png", { type: "image/png" });
      if (kind === "paste")
        fireEvent.paste(input(), {
          clipboardData: {
            items: [{ kind: "file", type: "image/png", getAsFile: () => file }],
          },
        });
      else
        fireEvent.drop(input().closest("form")!, {
          dataTransfer: { files: [file] },
        });
      expect(
        (screen.getByRole("button", { name: "发送" }) as HTMLButtonElement)
          .disabled,
      ).toBe(true);
      await complete(0);
      fireEvent.click(screen.getByRole("button", { name: "发送" }));
      await waitFor(() =>
        expect(p.onSendPrompt).toHaveBeenCalledWith("", [
          { name: "clipboard.png", mimeType: "image/png", data: "AQID" },
        ]),
      );
    },
  );

  it("rejects unsupported and oversized files before reading", () => {
    const p = props();
    render(<AcpComposer {...p} />);
    const file = new File(["image"], "large.png", { type: "image/png" });
    Object.defineProperty(file, "size", { value: 6 * 1024 * 1024 + 1 });
    fireEvent.change(screen.getByLabelText("上传图片附件"), {
      target: {
        files: [new File(["text"], "note.txt", { type: "text/plain" }), file],
      },
    });
    expect(ControlledReader.readers).toHaveLength(0);
    expect(p.onActionError).toHaveBeenCalledWith(
      "仅支持 PNG、JPEG、WebP 或 GIF 图片附件",
    );
    expect(p.onActionError).toHaveBeenCalledWith("单张图片大小不能超过 6 MB");
  });

  it("retains the draft and loading image when the same session tab is hidden and shown", async () => {
    const p = props();
    const view = render(<AcpComposer {...p} />);
    type("本会话草稿");
    upload("own.png");
    view.rerender(<AcpComposer {...p} visible={false} focused={false} />);
    await complete(0);
    view.rerender(<AcpComposer {...p} />);
    expect(input().value).toBe("本会话草稿");
    expect(screen.getByAltText("own.png")).toBeTruthy();
  });

  it("keeps draft and images when the send callback rejects unexpectedly", async () => {
    const p = props();
    p.onSendPrompt.mockRejectedValueOnce(new Error("send rejected"));
    render(<AcpComposer {...p} />);
    type("保留");
    upload("keep.png");
    await complete(0);
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() =>
      expect(p.onActionError).toHaveBeenCalledWith("send rejected"),
    );
    expect(input().value).toBe("保留");
    expect(screen.getByAltText("keep.png")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => expect(input().value).toBe(""));
  });

  it("shows reading state and waits for the selected image before sending", async () => {
    const p = props();
    render(<AcpComposer {...p} />);
    type("检查截图");
    upload("slow.png");
    expect(screen.getByText("正在读取图片（1）…")).toBeTruthy();
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(p.onSendPrompt).not.toHaveBeenCalled();
    await complete(0);
    expect(screen.queryByText("正在读取图片（1）…")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() =>
      expect(p.onSendPrompt).toHaveBeenCalledWith("检查截图", [
        { name: "slow.png", mimeType: "image/png", data: "AQID" },
      ]),
    );
  });

  it.each([false, true])(
    "ignores old image success/error after changing session (error=%s)",
    async (fail) => {
      const p = props();
      const view = render(<AcpComposer {...p} />);
      upload("old.png");
      // A callback can already be queued when abort is requested.
      ControlledReader.readers[0].abort.mockImplementation(() => undefined);
      view.rerender(<AcpComposer {...p} sessionId="two" />);
      type("新会话草稿");
      p.onActionError.mockClear();
      await complete(0, fail);
      expect(screen.queryByLabelText("待发送图片")).toBeNull();
      expect(p.onActionError).not.toHaveBeenCalled();
      expect(input().value).toBe("新会话草稿");
    },
  );

  it("clear aborts pending reads and old callbacks cannot resurrect attachments", async () => {
    const p = props();
    render(<AcpComposer {...p} />);
    upload("old.png");
    type("/clear");
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(ControlledReader.readers[0].abort).toHaveBeenCalledOnce();
    upload("new.png");
    await complete(0);
    await complete(1);
    expect(screen.queryByLabelText("移除 old.png")).toBeNull();
    expect(screen.getByLabelText("移除 new.png")).toBeTruthy();
  });

  it("removing a loading image frees a slot without later attaching it", async () => {
    render(<AcpComposer {...props()} />);
    upload("removed.png");
    fireEvent.click(screen.getByLabelText("移除 removed.png"));
    expect(ControlledReader.readers[0].abort).toHaveBeenCalledOnce();
    await complete(0);
    expect(screen.queryByLabelText("待发送图片")).toBeNull();
  });

  it("reserves all four slots across overlapping upload events without silently dropping images", async () => {
    const p = props();
    render(<AcpComposer {...p} />);
    upload("one.png");
    upload("two.png");
    upload("three.png");
    upload("four.png");
    upload("five.png");
    expect(ControlledReader.readers).toHaveLength(4);
    expect(p.onActionError).toHaveBeenLastCalledWith("单次最多附带 4 张图片");
    for (const index of [3, 1, 2, 0]) await complete(index);
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => expect(p.onSendPrompt).toHaveBeenCalledOnce());
    expect(
      p.onSendPrompt.mock.calls[0][1].map(
        (image: { name: string }) => image.name,
      ),
    ).toEqual(["one.png", "two.png", "three.png", "four.png"]);
  });

  it("reports a read error, releases its slot and retains the draft", async () => {
    const p = props();
    render(<AcpComposer {...p} />);
    type("保留草稿");
    upload("broken.png");
    await complete(0, true);
    expect(p.onActionError).toHaveBeenLastCalledWith("读取图片文件失败");
    expect(input().value).toBe("保留草稿");
    expect(screen.queryByLabelText("待发送图片")).toBeNull();
    expect(
      (screen.getByRole("button", { name: "发送" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
  });

  it("unmount aborts readers and suppresses stale errors", async () => {
    const p = props();
    const view = render(<AcpComposer {...p} />);
    upload("old.png");
    view.unmount();
    p.onActionError.mockClear();
    expect(ControlledReader.readers[0].abort).toHaveBeenCalledOnce();
    await complete(0, true);
    expect(p.onActionError).not.toHaveBeenCalled();
  });

  it("keeps draft and images on failed send and clears them after a successful retry", async () => {
    const p = props();
    p.onSendPrompt.mockResolvedValueOnce(false);
    render(<AcpComposer {...p} />);
    type("保留文字和图");
    upload("keep.png");
    await complete(0);
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => expect(p.onSendPrompt).toHaveBeenCalledOnce());
    expect(input().value).toBe("保留文字和图");
    expect(screen.getByLabelText("移除 keep.png")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "发送" }));
    await waitFor(() => expect(input().value).toBe(""));
    expect(screen.queryByLabelText("待发送图片")).toBeNull();
  });

  it("does not treat IME confirmation with keyCode 229 as send or slash selection", () => {
    const p = props();
    render(<AcpComposer {...p} />);
    type("中文输入");
    fireEvent.keyDown(input(), {
      key: "Enter",
      keyCode: 229,
      isComposing: false,
    });
    expect(p.onSendPrompt).not.toHaveBeenCalled();
    type("/clear");
    fireEvent.keyDown(input(), {
      key: "Enter",
      keyCode: 229,
      isComposing: false,
    });
    expect(input().value).toBe("/clear");
  });

  it("leaves IME candidate keys to the input method and prevents parent Esc cancellation", () => {
    const p = props();
    const parent = vi.fn();
    render(
      <div onKeyDown={parent}>
        <AcpComposer {...p} modelBusy />
      </div>,
    );
    type("/clear");
    fireEvent.compositionStart(input());
    fireEvent.keyDown(input(), { key: "Enter", isComposing: false });
    expect(input().value).toBe("/clear");
    fireEvent.keyDown(input(), { key: "Escape", isComposing: true });
    expect(parent).not.toHaveBeenCalled();
    expect(p.onCancelTurn).not.toHaveBeenCalled();
    fireEvent.compositionEnd(input());
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("");
  });

  it("preserves multiline Shift+Enter and sends once on ordinary Enter", async () => {
    const p = props();
    render(<AcpComposer {...p} />);
    type("第一行\n第二行");
    fireEvent.keyDown(input(), { key: "Enter", shiftKey: true });
    expect(p.onSendPrompt).not.toHaveBeenCalled();
    fireEvent.keyDown(input(), { key: "Enter" });
    fireEvent.keyDown(input(), { key: "Enter" });
    await waitFor(() => expect(p.onSendPrompt).toHaveBeenCalledTimes(1));
    expect(p.onSendPrompt).toHaveBeenCalledWith("第一行\n第二行", []);
  });

  it("inserts the complete Chinese path with spaces and sends it unchanged as text", async () => {
    const p = props();
    invoke.mockResolvedValue(["设计 文档/接口 约定.md"]);
    render(<AcpComposer {...p} />);
    type("请看 @设计");
    await screen.findByRole("listbox", { name: "引用项目文件" });
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("请看 @设计 文档/接口 约定.md ");
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() =>
      expect(p.onSendPrompt).toHaveBeenCalledWith(
        "请看 @设计 文档/接口 约定.md",
        [],
      ),
    );
  });

  it("adds a file-panel reference to the current draft without sending", () => {
    const p = props();
    const complete = vi.fn();
    render(
      <AcpComposer
        {...p}
        fileReference={{
          sessionId: "one",
          projectPath: "E:\\项目",
          relativePath: "docs/报告.md",
          complete,
        }}
      />,
    );
    expect(input().value).toBe("@docs/报告.md ");
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(p.onSendPrompt).not.toHaveBeenCalled();
  });

  it("keeps a file-panel reference while ACP is connecting", () => {
    const p = props();
    const complete = vi.fn();
    const fileReference = {
      sessionId: p.sessionId,
      projectPath: "E:/项目",
      relativePath: "docs/报告.md",
      complete,
    };
    const view = render(
      <AcpComposer {...p} phase="connecting" fileReference={fileReference} />,
    );
    expect(input().value).toBe("");
    expect(complete).not.toHaveBeenCalled();
    view.rerender(<AcpComposer {...p} fileReference={fileReference} />);
    expect(input().value).toBe("@docs/报告.md ");
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    view.rerender(
      <AcpComposer {...p} focused={false} fileReference={fileReference} />,
    );
    view.rerender(<AcpComposer {...p} fileReference={fileReference} />);
    expect(input().value).toBe("@docs/报告.md ");
    expect(complete).toHaveBeenCalledTimes(1);
  });

  it("appends a manual handoff to the existing draft once without sending", async () => {
    const p = { ...props(), projectPath: "E:\\项目" };
    const complete = vi.fn();
    const request = {
      id: "manual-1",
      sourceSessionId: "source",
      sourceProjectPath: "E:\\项目",
      targetSessionId: "one",
      targetProjectPath: "e:/项目",
      text: "【手动会话任务交接】\n请核对后发送",
      validate: vi.fn(() => true),
      complete,
    };
    const view = render(<AcpComposer {...p} />);
    type("目标原有草稿");

    view.rerender(<AcpComposer {...p} handoffDraft={request} />);
    await waitFor(() =>
      expect(input().value).toBe(
        "目标原有草稿\n\n【手动会话任务交接】\n请核对后发送",
      ),
    );
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(p.onSendPrompt).not.toHaveBeenCalled();

    view.rerender(<AcpComposer {...p} handoffDraft={request} />);
    expect(input().value).toBe(
      "目标原有草稿\n\n【手动会话任务交接】\n请核对后发送",
    );
    expect(complete).toHaveBeenCalledTimes(1);
  });

  it("waits for ACP readiness before inserting a manual handoff draft", async () => {
    const p = { ...props(), projectPath: "E:\\项目" };
    const complete = vi.fn();
    const request = {
      id: "manual-2",
      sourceSessionId: "source",
      sourceProjectPath: "E:\\项目",
      targetSessionId: "one",
      targetProjectPath: "E:\\项目",
      text: "待放入草稿",
      complete,
    };
    const view = render(
      <AcpComposer {...p} phase="connecting" handoffDraft={request} />,
    );
    expect(complete).not.toHaveBeenCalled();

    view.rerender(
      <AcpComposer {...p} phase="ready" handoffDraft={request} />,
    );
    await waitFor(() => expect(input().value).toBe("待放入草稿"));
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(p.onSendPrompt).not.toHaveBeenCalled();
  });

  it.each(["mismatched-target", "rejected-validation"] as const)(
    "completes a manual handoff as failed for %s",
    (reason) => {
      const p = { ...props(), projectPath: "E:\\项目" };
      const complete = vi.fn();
      const request = {
        id: `manual-${reason}`,
        sourceSessionId: "source",
        sourceProjectPath: "E:\\项目",
        targetSessionId:
          reason === "mismatched-target" ? "another-session" : "one",
        targetProjectPath: "E:\\项目",
        text: "不能放入",
        validate: vi.fn(() => reason !== "rejected-validation"),
        complete,
      };
      render(<AcpComposer {...p} handoffDraft={request} />);

      expect(input().value).toBe("");
      expect(complete).toHaveBeenCalledExactlyOnceWith(false);
      expect(p.onSendPrompt).not.toHaveBeenCalled();
    },
  );

  it("navigates slash suggestions with arrow keys and runs the highlighted command", async () => {
    const p = { ...props(), modelBusy: true };
    render(<AcpComposer {...p} />);
    type("/");
    await screen.findByRole("listbox", { name: "斜杠命令补全" });
    expect(screen.getAllByRole("option")[0].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "ArrowUp" });
    expect(screen.getAllByRole("option")[3].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    expect(screen.getAllByRole("option")[0].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    const highlighted = screen.getAllByRole("option")[1];
    expect(highlighted.getAttribute("aria-selected")).toBe("true");
    expect(highlighted.textContent).toContain("/stop");
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("");
    expect(screen.queryByRole("listbox", { name: "斜杠命令补全" })).toBeNull();
    expect(p.onCancelTurn).toHaveBeenCalledTimes(1);
    expect(p.onFocusConfig).not.toHaveBeenCalled();
    expect(p.onActionError).not.toHaveBeenCalled();
    expect(p.onSendPrompt).not.toHaveBeenCalled();
  });

  it("moves through project-file matches with arrow keys and inserts the highlighted path", async () => {
    const p = props();
    invoke.mockResolvedValue(["a.ts", "b.ts", "c.ts"]);
    render(<AcpComposer {...p} />);
    type("请看 @");
    await screen.findByRole("listbox", { name: "引用项目文件" });
    expect(invoke).toHaveBeenCalledWith("acp_search_project_files", {
      sessionId: "one",
      query: "",
    });
    expect(screen.getAllByRole("option")[0].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    expect(screen.getAllByRole("option")[2].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "ArrowUp" });
    expect(screen.getAllByRole("option")[1].getAttribute("aria-selected")).toBe(
      "true",
    );
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(input().value).toBe("请看 @b.ts ");
    expect(screen.queryByRole("listbox", { name: "引用项目文件" })).toBeNull();
    expect(p.onSendPrompt).not.toHaveBeenCalled();
  });

  it("blocks a duplicate submit while a send is pending and re-enables after it settles", async () => {
    const p = props();
    let resolveSend!: (ok: boolean) => void;
    p.onSendPrompt.mockImplementation(
      () =>
        new Promise<boolean>((resolve) => {
          resolveSend = resolve;
        }),
    );
    render(<AcpComposer {...p} />);
    type("只发一次");
    const button = screen.getByRole("button", {
      name: "发送",
    }) as HTMLButtonElement;
    expect(button.disabled).toBe(false);
    fireEvent.click(button);
    fireEvent.submit(input().closest("form")!);
    await waitFor(() => expect(p.onSendPrompt).toHaveBeenCalledTimes(1));
    const pending = screen.getByRole("button", {
      name: "发送中…",
    }) as HTMLButtonElement;
    expect(pending.disabled).toBe(true);
    fireEvent.click(pending);
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(p.onSendPrompt).toHaveBeenCalledTimes(1);
    await act(async () => {
      resolveSend(true);
    });
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "发送" })).toBeTruthy(),
    );
    expect(input().value).toBe("");
    const restored = screen.getByRole("button", {
      name: "发送",
    }) as HTMLButtonElement;
    expect(restored.disabled).toBe(true);
    type("第二条");
    const next = screen.getByRole("button", {
      name: "发送",
    }) as HTMLButtonElement;
    expect(next.disabled).toBe(false);
    fireEvent.click(next);
    await waitFor(() => expect(p.onSendPrompt).toHaveBeenCalledTimes(2));
    expect(p.onSendPrompt).toHaveBeenNthCalledWith(2, "第二条", []);
  });
});
