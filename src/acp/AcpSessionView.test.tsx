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
import type {
  AcpPermissionOption,
  AcpPolicyShadowSnapshot,
  AcpSnapshot,
} from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
}));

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

const baseProps = {
  session: {
    id: "acp-session-1",
    toolId: "dsh",
    toolName: "DeepSeek Harness",
    projectPath: "E:\\AgentTerm",
  },
  visible: true,
  focused: true,
  focusRequest: 0,
  running: true,
  busy: false,
  onExit: vi.fn(),
  onConnection: vi.fn(),
  onPromptLine: vi.fn(),
  onOutputActivity: vi.fn(),
  onUserInput: vi.fn(),
};

function permissionSnapshot(options: AcpPermissionOption[]): AcpSnapshot {
  return {
    phase: "ready",
    busy: true,
    cliSessionId: "sess_permission",
    messages: [],
    toolCalls: [],
    pendingPermission: {
      requestId: "perm-1",
      title: "允许执行命令？",
      description: "只处理当前待批请求",
      options,
    },
    version: 1,
  };
}

function mockSnapshot(snapshot: AcpSnapshot) {
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === "acp_snapshot") return snapshot;
    return undefined;
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
});

afterEach(() => {
  cleanup();
});

describe("AcpSessionView", () => {
  it.each([false, true])(
    "ignores old send receipts after changing session (failed=%s)",
    async (failed) => {
      let failSend!: (error: Error) => void;
      let finishSend!: () => void;
      const receipt = new Promise<void>((resolve, reject) => {
        finishSend = resolve;
        failSend = reject;
      });
      mocks.invoke.mockImplementation((command: string) => {
        if (command === "acp_snapshot")
          return Promise.resolve({
            phase: "ready",
            busy: false,
            messages: [],
            toolCalls: [],
            version: 1,
          });
        if (command === "acp_send_prompt") return receipt;
        return Promise.resolve();
      });
      const view = render(<AcpSessionView {...baseProps} />);
      const input = screen.getByLabelText(
        "发送消息给 DeepSeek Harness",
      ) as HTMLTextAreaElement;
      await waitFor(() => expect(input.disabled).toBe(false));
      fireEvent.change(input, { target: { value: "旧会话请求" } });
      fireEvent.keyDown(input, { key: "Enter" });
      await waitFor(() =>
        expect(mocks.invoke).toHaveBeenCalledWith("acp_send_prompt", {
          sessionId: "acp-session-1",
          text: "旧会话请求",
        }),
      );
      view.rerender(
        <AcpSessionView
          {...baseProps}
          session={{ ...baseProps.session, id: "acp-session-2" }}
        />,
      );
      await waitFor(() => expect(input.disabled).toBe(false));
      fireEvent.change(input, { target: { value: "新会话草稿" } });
      const feed = document.querySelector(".acp-feed") as HTMLDivElement;
      Object.defineProperty(feed, "scrollHeight", {
        value: 500,
        configurable: true,
      });
      Object.defineProperty(feed, "clientHeight", {
        value: 200,
        configurable: true,
      });
      feed.scrollTop = 100;
      fireEvent.scroll(feed);
      await act(async () => {
        if (failed) failSend(new Error("old session rejected"));
        else finishSend();
        await receipt.catch(() => undefined);
      });
      expect(screen.queryByText("old session rejected")).toBeNull();
      expect(input.value).toBe("新会话草稿");
      expect(feed.scrollTop).toBe(100);
    },
  );

  it("preserves edits and newly attached images while a send receipt is pending", async () => {
    let finishSend!: () => void;
    const receipt = new Promise<void>((resolve) => {
      finishSend = resolve;
    });
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "acp_snapshot")
        return Promise.resolve({
          phase: "ready",
          busy: false,
          cliSessionId: "sess_draft",
          messages: [],
          toolCalls: [],
          version: 1,
        });
      if (command === "acp_send_prompt") return receipt;
      return Promise.resolve();
    });
    render(<AcpSessionView {...baseProps} />);
    const input = screen.getByLabelText(
      "发送消息给 DeepSeek Harness",
    ) as HTMLTextAreaElement;
    await waitFor(() => expect(input.disabled).toBe(false));
    const upload = screen.getByLabelText("上传图片附件");
    const firstImage = new File(
      [new Uint8Array([137, 80, 78, 71])],
      "first.png",
      { type: "image/png" },
    );
    fireEvent.change(upload, { target: { files: [firstImage] } });
    await screen.findByAltText("first.png");
    fireEvent.change(input, { target: { value: "第一条请求" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "acp_send_prompt",
        expect.objectContaining({ text: "第一条请求" }),
      ),
    );
    fireEvent.change(input, { target: { value: "发送期间编辑的下一条请求" } });
    const nextImage = new File(
      [new Uint8Array([137, 80, 78, 71])],
      "next.png",
      { type: "image/png" },
    );
    fireEvent.change(upload, { target: { files: [nextImage] } });
    await screen.findByAltText("next.png");
    await act(async () => {
      finishSend();
      await receipt;
    });
    expect(input.value).toBe("发送期间编辑的下一条请求");
    expect(screen.queryByLabelText("移除 first.png")).toBeNull();
    expect(screen.getByLabelText("移除 next.png")).toBeTruthy();
  });

  it("keeps a failed send draft and clears only an unchanged successful submission", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot")
        return {
          phase: "ready",
          busy: false,
          cliSessionId: "sess_retry",
          messages: [],
          toolCalls: [],
          version: 1,
        };
      if (command === "acp_send_prompt") throw new Error("queue full");
    });
    render(<AcpSessionView {...baseProps} />);
    const input = screen.getByLabelText(
      "发送消息给 DeepSeek Harness",
    ) as HTMLTextAreaElement;
    await waitFor(() => expect(input.disabled).toBe(false));
    fireEvent.change(input, { target: { value: "保留重试内容" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await screen.findByText("queue full");
    expect(input.value).toBe("保留重试内容");
    mocks.invoke.mockResolvedValue(undefined);
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => expect(input.value).toBe(""));
  });

  it("loads snapshot, streams updates, sends prompt, handles permission, and cancels turn", async () => {
    const readySnapshot: AcpSnapshot = {
      phase: "ready",
      busy: false,
      cliSessionId: "sess_123",
      messages: [],
      toolCalls: [],
      configOptions: [
        {
          id: "model",
          name: "Model",
          category: "model",
          currentValue: '["deepseek-official","deepseek-v4-flash"]',
          choices: [
            {
              value: '["deepseek-official","deepseek-v4-flash"]',
              name: "deepseek-v4-flash",
              group: "DeepSeek",
            },
            {
              value: '["magpie","dsh-fe/deepseek-v4-flash"]',
              name: "DeepSeek V4 Flash · dsh-fe",
              group: "Magpie",
            },
          ],
        },
      ],
      version: 2,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot") return readySnapshot;
      return undefined;
    });

    render(<AcpSessionView {...baseProps} />);
    await waitFor(() =>
      expect(baseProps.onConnection).toHaveBeenCalledWith(
        "acp-session-1",
        "ready",
        null,
      ),
    );

    const modelSelect = screen.getByLabelText("Model") as HTMLSelectElement;
    expect(modelSelect.querySelector('optgroup[label="Magpie"]')).toBeTruthy();
    expect(modelSelect.disabled).toBe(false);
    fireEvent.change(modelSelect, {
      target: { value: '["magpie","dsh-fe/deepseek-v4-flash"]' },
    });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_set_config_option", {
        sessionId: "acp-session-1",
        configId: "model",
        value: '["magpie","dsh-fe/deepseek-v4-flash"]',
      }),
    );

    const input = screen.getByLabelText("发送消息给 DeepSeek Harness");
    fireEvent.change(input, { target: { value: "检查构建脚本" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_send_prompt", {
        sessionId: "acp-session-1",
        text: "检查构建脚本",
      }),
    );
    expect(baseProps.onUserInput).toHaveBeenCalledWith("acp-session-1");
    expect(baseProps.onPromptLine).toHaveBeenCalledWith(
      "acp-session-1",
      "检查构建脚本",
    );

    const emitState = mocks.listeners.get("acp-state-acp-session-1");
    expect(emitState).toBeTruthy();

    act(() => {
      emitState?.({
        payload: {
          phase: "ready",
          busy: true,
          cliSessionId: "sess_123",
          activeTurnId: 10,
          messages: [
            { id: "m1", role: "user", text: "检查构建脚本" },
            { id: "m2", role: "assistant", text: "正在查看 package.json…" },
          ],
          toolCalls: [
            {
              id: "call-1",
              title: "读取 package.json",
              status: "in_progress",
              detail: null,
            },
          ],
          pendingPermission: {
            requestId: "7",
            title: "允许运行 pnpm check？",
            description: "执行全量校验命令",
            options: [
              { optionId: "allow-once", name: "允许一次", kind: "allow_once" },
              { optionId: "reject-once", name: "拒绝", kind: "reject_once" },
            ],
          },
          version: 3,
        } satisfies AcpSnapshot,
      });
    });

    expect(screen.getByText("正在查看 package.json…")).toBeTruthy();
    expect(screen.getByText("读取 package.json")).toBeTruthy();
    expect(
      screen.getByRole("region", { name: "权限确认" }).textContent,
    ).toContain("允许运行 pnpm check？");
    expect(baseProps.onOutputActivity).toHaveBeenCalledWith(
      "acp-session-1",
      "acp-update",
    );

    fireEvent.click(
      screen.getByRole("button", { name: "允许一次 · 单次允许" }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_respond_permission", {
        sessionId: "acp-session-1",
        requestId: "7",
        optionId: "allow-once",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "停止本轮" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_cancel_turn", {
        sessionId: "acp-session-1",
        turnId: 10,
      }),
    );

    const feed = document.querySelector(".acp-feed") as HTMLDivElement;
    Object.defineProperty(feed, "scrollHeight", {
      value: 500,
      configurable: true,
    });
    Object.defineProperty(feed, "clientHeight", {
      value: 200,
      configurable: true,
    });
    feed.scrollTop = 100;
    fireEvent.scroll(feed);
    fireEvent.click(screen.getByRole("button", { name: "回到底部" }));
    expect(feed.scrollTop).toBe(500);
  });

  it("pauses auto-scroll when scrolled up and disables config selects while busy", async () => {
    const readySnapshot: AcpSnapshot = {
      phase: "ready",
      busy: false,
      cliSessionId: "sess_scroll",
      messages: [{ id: "m1", role: "user", text: "第一句" }],
      toolCalls: [],
      configOptions: [
        {
          id: "model",
          name: "Model",
          category: "model",
          currentValue: '["magpie","dsh-fe/deepseek-v4-flash"]',
          choices: [
            {
              value: '["magpie","dsh-fe/deepseek-v4-flash"]',
              name: "DeepSeek V4 Flash · dsh-fe",
              group: "Magpie",
            },
          ],
        },
      ],
      version: 1,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot") return readySnapshot;
      return undefined;
    });

    render(<AcpSessionView {...baseProps} />);
    const modelSelect = (await screen.findByLabelText(
      "Model",
    )) as HTMLSelectElement;
    expect(modelSelect.disabled).toBe(false);

    const feed = document.querySelector(".acp-feed") as HTMLDivElement;
    Object.defineProperty(feed, "scrollHeight", {
      value: 500,
      configurable: true,
    });
    Object.defineProperty(feed, "clientHeight", {
      value: 200,
      configurable: true,
    });
    feed.scrollTop = 100;
    fireEvent.scroll(feed);

    const emitState = mocks.listeners.get("acp-state-acp-session-1");
    expect(emitState).toBeTruthy();
    act(() => {
      emitState?.({
        payload: {
          ...readySnapshot,
          busy: true,
          messages: [
            ...readySnapshot.messages,
            { id: "m2", role: "assistant", text: "流式输出中" },
          ],
          version: 2,
        },
      });
    });

    expect(modelSelect.disabled).toBe(true);
    expect(feed.scrollTop).toBe(100);

    fireEvent.click(screen.getByRole("button", { name: "回到底部" }));
    expect(feed.scrollTop).toBe(500);

    act(() => {
      emitState?.({
        payload: {
          ...readySnapshot,
          busy: false,
          messages: [
            ...readySnapshot.messages,
            { id: "m2", role: "assistant", text: "流式输出完成" },
          ],
          version: 3,
        },
      });
    });
    expect(modelSelect.disabled).toBe(false);
    expect(feed.scrollTop).toBe(500);
  });

  it("renders TUI timeline, thought stream, tool input/output, markdown code, usage, Esc cancel, and prompt history", async () => {
    const richSnapshot: AcpSnapshot = {
      phase: "ready",
      busy: false,
      cliSessionId: "sess_tui",
      messages: [
        { id: "m1", role: "user", text: "第一条命令" },
        { id: "m2", role: "thought", text: "分析仓库结构" },
        {
          id: "m3",
          role: "assistant",
          text: "结果如下：\r\n```ts\r\nconst ok = true;\r\n```\r\n详见 `index.ts`",
        },
      ],
      toolCalls: [
        {
          id: "call-1",
          title: "read_file",
          status: "completed",
          input: '{"path":"index.ts"}',
          detail: "export const ok = true;",
        },
      ],
      timeline: [
        { kind: "message", id: "m1" },
        { kind: "message", id: "m2" },
        { kind: "tool", id: "call-1" },
        { kind: "message", id: "m3" },
      ],
      usage: { used: 12400, size: 1000000 },
      version: 1,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot") return richSnapshot;
      return undefined;
    });

    render(<AcpSessionView {...baseProps} />);
    await waitFor(() =>
      expect(screen.getByLabelText("上下文占用").textContent).toBe(
        "上下文 12.4k / 1000k (1%)",
      ),
    );

    const feed = document.querySelector(".acp-feed") as HTMLDivElement;
    const childClasses = Array.from(feed.children).map((el) => el.className);
    expect(childClasses).toEqual([
      "acp-message is-user",
      "acp-thought-card",
      "acp-tool-card",
      "acp-message is-assistant",
    ]);
    expect(document.querySelector(".acp-code-pre")?.textContent).toContain(
      "const ok = true;",
    );
    expect(screen.getByText('{"path":"index.ts"}')).toBeTruthy();
    expect(screen.getByText("export const ok = true;")).toBeTruthy();

    const input = screen.getByLabelText(
      "发送消息给 DeepSeek Harness",
    ) as HTMLTextAreaElement;
    fireEvent.change(input, { target: { value: "检查版本" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_send_prompt", {
        sessionId: "acp-session-1",
        text: "检查版本",
      }),
    );

    // ArrowUp recalls sent prompt when input cursor is at 0
    input.setSelectionRange(0, 0);
    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(input.value).toBe("检查版本");

    // ArrowDown returns to empty draft
    input.setSelectionRange(input.value.length, input.value.length);
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(input.value).toBe("");

    // Escape cancels active busy turn
    const emitState = mocks.listeners.get("acp-state-acp-session-1");
    act(() => {
      emitState?.({
        payload: {
          ...richSnapshot,
          busy: true,
          activeTurnId: 11,
          version: 2,
        },
      });
    });
    fireEvent.keyDown(input, { key: "Escape" });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_cancel_turn", {
        sessionId: "acp-session-1",
        turnId: 11,
      }),
    );
  });

  it("supports slash commands, @ file mentions, image attachments, and tool diff views", async () => {
    const devSnapshot: AcpSnapshot = {
      phase: "ready",
      busy: false,
      cliSessionId: "sess_dev",
      messages: [
        {
          id: "m1",
          role: "assistant",
          text: "补丁示例：\n```diff\n- oldLine\n+ newLine\n```",
        },
      ],
      toolCalls: [
        {
          id: "call-edit",
          title: "edit_file",
          status: "completed",
          input: JSON.stringify({
            file_path: "src/App.tsx",
            old_string: "const a = 1;",
            new_string: "const a = 2;",
          }),
          detail: "updated",
        },
      ],
      timeline: [
        { kind: "tool", id: "call-edit" },
        { kind: "message", id: "m1" },
      ],
      availableCommands: [
        { name: "review", description: "审查当前改动", inputHint: "[path]" },
      ],
      version: 1,
    };
    mocks.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "acp_snapshot") return devSnapshot;
        if (command === "acp_search_project_files") {
          expect(args?.query).toBe("app");
          return ["src/App.tsx", "src/App.test.tsx"];
        }
        return undefined;
      },
    );

    render(<AcpSessionView {...baseProps} />);
    await screen.findByText("- const a = 1;");
    expect(screen.getByText("+ const a = 2;")).toBeTruthy();
    expect(screen.getByText("- oldLine")).toBeTruthy();
    expect(screen.getByText("+ newLine")).toBeTruthy();

    const input = screen.getByLabelText(
      "发送消息给 DeepSeek Harness",
    ) as HTMLTextAreaElement;

    // Slash command popup renders built-in + server commands and inserts /review
    fireEvent.change(input, {
      target: { value: "/rev", selectionStart: 4 },
    });
    expect(screen.getByRole("listbox", { name: "斜杠命令补全" })).toBeTruthy();
    expect(screen.getByText("/review")).toBeTruthy();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(input.value).toBe("/review ");

    // @ file mention searches project files and inserts @src/App.tsx
    fireEvent.change(input, {
      target: { value: "请检查 @app", selectionStart: 8 },
    });
    const filePopup = await screen.findByRole("listbox", {
      name: "引用项目文件",
    });
    expect(filePopup.textContent).toContain("@src/App.tsx");
    fireEvent.keyDown(input, { key: "Enter" });
    expect(input.value).toBe("请检查 @src/App.tsx ");

    // Upload image attachment via file input and send prompt with images
    const fileInput = screen.getByLabelText("上传图片附件") as HTMLInputElement;
    const pngBytes = new Uint8Array([137, 80, 78, 71]);
    const file = new File([pngBytes], "screen.png", { type: "image/png" });
    fireEvent.change(fileInput, { target: { files: [file] } });
    await screen.findByAltText("screen.png");

    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_send_prompt", {
        sessionId: "acp-session-1",
        text: "请检查 @src/App.tsx",
        images: [
          expect.objectContaining({
            mimeType: "image/png",
            name: "screen.png",
          }),
        ],
      }),
    );
  });

  it("renders markdown tables, checkboxes, safe links, tool tags, unlocked draft while busy, and Alt+Y approval", async () => {
    const tableSnapshot: AcpSnapshot = {
      phase: "ready",
      busy: true,
      cliSessionId: "sess_table",
      messages: [
        {
          id: "m1",
          role: "assistant",
          text: [
            "| 模块 | 状态 |",
            "| :--- | -: |",
            "| `acp` | **已就绪** |",
            "",
            "- [x] 完成表格渲染",
            "",
            "参考 [Wiki](https://en.wikipedia.org/wiki/Foo_(bar)) 与 ~~旧逻辑~~",
          ].join("\n"),
        },
      ],
      toolCalls: [
        {
          id: "call-read",
          title: "读取配置",
          kind: "read",
          status: "completed",
          input: JSON.stringify({ file_path: "src/acp/AcpSessionView.tsx" }),
          detail: "ok",
        },
        {
          id: "call-web",
          title: "web_search",
          status: "completed",
          input: JSON.stringify({ query: "claude ui" }),
          detail: "ok",
        },
      ],
      timeline: [
        { kind: "tool", id: "call-read" },
        { kind: "tool", id: "call-web" },
        { kind: "message", id: "m1" },
      ],
      pendingPermission: {
        requestId: "99",
        title: "允许写入外部目录？",
        options: [
          { optionId: "allow-once", name: "允许一次", kind: "allow_once" },
          { optionId: "reject-once", name: "拒绝", kind: "reject_once" },
        ],
      },
      version: 1,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot") return tableSnapshot;
      return undefined;
    });

    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("table");
    expect(screen.getByRole("columnheader", { name: "模块" })).toBeTruthy();
    expect(screen.getByRole("cell", { name: "已就绪" })).toBeTruthy();
    const wikiLink = screen.getByRole("link", { name: "Wiki" });
    expect(wikiLink.getAttribute("href")).toBe(
      "https://en.wikipedia.org/wiki/Foo_(bar)",
    );
    expect(wikiLink.getAttribute("rel")).toBe("noopener noreferrer");
    expect(screen.getByRole("checkbox", { checked: true })).toBeTruthy();
    expect(screen.getByText("旧逻辑")).toBeTruthy();
    expect(screen.getByText("src/acp/AcpSessionView.tsx")).toBeTruthy();
    expect(screen.getByText("联网")).toBeTruthy();

    // Draft remains editable while model is busy, and IME Enter does not submit
    const input = screen.getByLabelText(
      "发送消息给 DeepSeek Harness",
    ) as HTMLTextAreaElement;
    expect(input.disabled).toBe(false);
    fireEvent.change(input, { target: { value: "下一条待发草稿" } });
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "acp_send_prompt",
      expect.anything(),
    );
    expect(input.value).toBe("下一条待发草稿");

    // Alt+Y sends the verified one-time action rather than a display label or raw ID
    fireEvent.keyDown(window, { code: "KeyY", key: "y", altKey: true });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "acp_respond_permission_action",
        {
          sessionId: "acp-session-1",
          requestId: "99",
          action: "allow_once",
        },
      ),
    );
  });

  it("sends verified one-time actions even when always options appear first", async () => {
    const snapshot = permissionSnapshot([
      {
        optionId: "allow-always",
        name: "允许一次",
        kind: "allow_always",
      },
      { optionId: "allow-once", name: "允许一次", kind: "allow_once" },
      {
        optionId: "reject-always",
        name: "拒绝一次",
        kind: "reject_always",
      },
      { optionId: "reject-once", name: "拒绝", kind: "reject_once" },
    ]);
    mockSnapshot(snapshot);
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    fireEvent.keyDown(window, { code: "KeyY", key: "y", altKey: true });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "acp_respond_permission_action",
        {
          sessionId: "acp-session-1",
          requestId: "perm-1",
          action: "allow_once",
        },
      ),
    );
  });

  it.each([
    {
      label: "always-only",
      options: [
        {
          optionId: "allow-always",
          name: "允许一次",
          kind: "allow_always" as const,
        },
      ],
    },
    {
      label: "missing kind",
      options: [{ optionId: "missing-kind", name: "允许一次" }],
    },
    {
      label: "unknown kind",
      options: [
        { optionId: "unknown-kind", name: "允许一次", kind: "mystery" },
      ],
    },
    {
      label: "empty ID",
      options: [{ optionId: " ", name: "允许一次", kind: "allow_once" }],
    },
    {
      label: "duplicate ID",
      options: [
        { optionId: "duplicate", name: "允许一次", kind: "allow_once" },
        { optionId: "duplicate", name: "拒绝", kind: "reject_once" },
      ],
    },
    {
      label: "multiple allow_once",
      options: [
        { optionId: "allow-a", name: "允许一次", kind: "allow_once" },
        { optionId: "allow-b", name: "也允许一次", kind: "allow_once" },
      ],
    },
  ])("Alt+Y never expands approval for $label", async ({ options }) => {
    mockSnapshot(permissionSnapshot(options as AcpPermissionOption[]));
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    fireEvent.keyDown(window, { code: "KeyY", key: "y", altKey: true });
    await screen.findByText(/当前没有唯一明确的单次允许选项/);
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "acp_respond_permission",
      expect.anything(),
    );
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "acp_respond_permission_action",
      expect.anything(),
    );
  });

  it("Alt+N sends only the verified reject_once action", async () => {
    mockSnapshot(
      permissionSnapshot([
        {
          optionId: "reject-always",
          name: "拒绝一次",
          kind: "reject_always",
        },
        { optionId: "reject-once", name: "拒绝", kind: "reject_once" },
      ]),
    );
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    fireEvent.keyDown(window, { code: "KeyN", key: "n", altKey: true });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "acp_respond_permission_action",
        {
          sessionId: "acp-session-1",
          requestId: "perm-1",
          action: "reject_once",
        },
      ),
    );
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "acp_respond_permission",
      expect.anything(),
    );
  });

  it("Alt+N delegates missing or ambiguous reject_once to verified cancellation", async () => {
    mockSnapshot(
      permissionSnapshot([
        { optionId: "missing-kind", name: "拒绝" },
        { optionId: "unknown-kind", name: "拒绝", kind: "mystery" },
      ]),
    );
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    fireEvent.keyDown(window, { code: "KeyN", key: "n", altKey: true });
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith(
        "acp_respond_permission_action",
        {
          sessionId: "acp-session-1",
          requestId: "perm-1",
          action: "reject_once",
        },
      ),
    );
  });

  it("labels permanent options with CLI-managed scope and sends them to the backend confirmation path", async () => {
    mockSnapshot(
      permissionSnapshot([
        {
          optionId: "allow-always",
          name: "允许一次",
          kind: "allow_always",
        },
        {
          optionId: "reject-always",
          name: "拒绝一次",
          kind: "reject_always",
        },
      ]),
    );
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    const allowButton = screen.getByRole("button", {
      name: "允许一次 · 持续允许（范围由 CLI 管理）",
    });
    expect(
      screen.getByRole("button", {
        name: "拒绝一次 · 持续拒绝（范围由 CLI 管理）",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("region", { name: "权限确认" }).textContent,
    ).not.toContain("本会话");
    fireEvent.click(allowButton);

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_respond_permission", {
        sessionId: "acp-session-1",
        requestId: "perm-1",
        optionId: "allow-always",
      }),
    );
    await waitFor(() =>
      expect((allowButton as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "拒绝一次 · 持续拒绝（范围由 CLI 管理）",
      }),
    );
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_respond_permission", {
        sessionId: "acp-session-1",
        requestId: "perm-1",
        optionId: "reject-always",
      }),
    );
  });

  it("disables unknown or ambiguous options while keeping cancel available", async () => {
    mockSnapshot(
      permissionSnapshot([
        { optionId: "duplicate", name: "允许一次", kind: "allow_once" },
        { optionId: "duplicate", name: "拒绝", kind: "reject_once" },
        { optionId: "unknown", name: "未知", kind: "mystery" },
        { optionId: "missing", name: "缺少类型" },
      ]),
    );
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    expect(
      (
        screen.getByRole("button", {
          name: "允许一次 · 单次允许",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      (
        screen.getByRole("button", {
          name: "未知（不支持的范围）",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      (
        screen.getByRole("button", {
          name: "缺少类型（不支持的范围）",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      screen.getByRole("region", { name: "权限确认" }).textContent,
    ).toContain("权限选项编号缺失或重复");

    const cancel = screen.getByRole("button", {
      name: "取消本次",
    }) as HTMLButtonElement;
    expect(cancel.disabled).toBe(false);
    fireEvent.click(cancel);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_respond_permission", {
        sessionId: "acp-session-1",
        requestId: "perm-1",
        optionId: null,
      }),
    );
  });

  it("keeps a misleading option name visibly labeled with its structured action", async () => {
    mockSnapshot(
      permissionSnapshot([
        {
          optionId: "allow-once",
          name: "拒绝",
          kind: "allow_once",
        },
        {
          optionId: "allow-always",
          name: "拒绝",
          kind: "allow_always",
        },
      ]),
    );
    render(<AcpSessionView {...baseProps} />);
    await screen.findByRole("region", { name: "权限确认" });

    const once = screen.getByRole("button", {
      name: "拒绝 · 单次允许",
    });
    expect(
      screen.getByRole("button", {
        name: "拒绝 · 持续允许（范围由 CLI 管理）",
      }),
    ).toBeTruthy();
    fireEvent.click(once);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("acp_respond_permission", {
        sessionId: "acp-session-1",
        requestId: "perm-1",
        optionId: "allow-once",
      }),
    );
  });

  it("shows default-off fail-closed policy shadow state without sending an automatic response", async () => {
    const snapshot = permissionSnapshot([
      { optionId: "allow-once", name: "允许一次", kind: "allow_once" },
      { optionId: "reject-once", name: "拒绝", kind: "reject_once" },
    ]);
    const policySnapshot: AcpPolicyShadowSnapshot = {
      revision: 3,
      shadowEnabled: false,
      policies: [
        {
          policyId: "policy-1",
          policyRevision: 1,
          projectPath: baseProps.session.projectPath,
          sessionId: baseProps.session.id,
          cliSessionId: "sess_permission",
          toolKind: "read",
          targetScope: {
            kind: "singleProjectFile",
            relativePath: "src/main.rs",
          },
          optionKind: "allow_once",
          fingerprint: "a".repeat(64),
        },
      ],
      audits: [
        {
          auditId: "audit-1",
          evaluatedAtMs: 1_800_000_000_000,
          policyRevision: 3,
          sessionId: baseProps.session.id,
          projectPath: baseProps.session.projectPath,
          cliSessionId: "sess_permission",
          permissionGeneration: 1,
          requestId: "perm-1",
          toolCallId: null,
          requestFingerprint: "b".repeat(64),
          decision: { kind: "shadowDisabled" },
          autoResponseSent: false,
          fingerprint: "c".repeat(64),
        },
      ],
      automaticResponseSupported: false,
      trustedScopeAvailable: false,
    };
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "acp_snapshot") return snapshot;
      if (command === "acp_policy_shadow_snapshot") return policySnapshot;
      return undefined;
    });

    render(<AcpSessionView {...baseProps} />);
    const region = await screen.findByRole("region", { name: "权限确认" });
    await waitFor(() => {
      expect(region.textContent).toContain(
        "默认关闭，当前不会发送任何自动批准或拒绝。",
      );
      expect(region.textContent).toContain(
        "当前 ACP 请求缺少可信结构化范围，匹配统一失败关闭。",
      );
      expect(region.textContent).toContain("策略 1 条 · revision 3");
      expect(region.textContent).toContain("最新对应影子审计：影子模式关闭");
      expect(region.textContent).toContain("autoResponseSent=false");
    });
    const automaticResponses = mocks.invoke.mock.calls.filter(
      ([command]) =>
        command === "acp_respond_permission" ||
        command === "acp_respond_permission_action",
    );
    expect(automaticResponses).toHaveLength(0);
  });
});
