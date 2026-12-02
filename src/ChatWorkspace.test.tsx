// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import ChatWorkspace, { type ChatSession } from "./ChatWorkspace";
import type { AcpMessage } from "./acp/types";

afterEach(cleanup);

const sessions: ChatSession[] = [
  { id: "s1", title: "修复登录", subtitle: "AgentTerm" },
  { id: "s2", title: "重构结账流程" },
];

const messages: AcpMessage[] = [
  { id: "m1", role: "user", text: "帮我看下登录为什么失败" },
  { id: "m2", role: "assistant", text: "日志显示是 token 过期。" },
];

function renderWorkspace(
  overrides: Partial<Parameters<typeof ChatWorkspace>[0]> = {},
) {
  const props = {
    sessions,
    messages,
    draft: "",
    sending: false,
    error: null,
    selectedSessionId: "s1",
    onDraftChange: vi.fn(),
    onSend: vi.fn(),
    onSelectSession: vi.fn(),
    onRetry: vi.fn(),
    ...overrides,
  };
  render(<ChatWorkspace {...props} />);
  return props;
}

it("renders the real message timeline for the selected session", () => {
  renderWorkspace();
  expect(screen.getByRole("heading", { name: "聊天" })).toBeTruthy();
  const timeline = screen.getByRole("log", { name: "消息时间线" });
  expect(timeline.textContent).toContain("帮我看下登录为什么失败");
  expect(timeline.textContent).toContain("日志显示是 token 过期。");
  expect(timeline.textContent).toContain("你");
  expect(timeline.textContent).toContain("助手");
});

it("keeps the caller's draft and reports changes, does not fabricate text", () => {
  const { onDraftChange } = renderWorkspace({ draft: "草稿未发" });
  const input = screen.getByRole("textbox") as HTMLTextAreaElement;
  // Draft is controlled by the caller: the value is exactly what was passed.
  expect(input.value).toBe("草稿未发");
  fireEvent.change(input, { target: { value: "新的内容" } });
  expect(onDraftChange).toHaveBeenCalledWith("新的内容");
});

it("sends the draft on Enter and calls onSend when draft is non-empty", () => {
  const { onSend } = renderWorkspace({ draft: "你好" });
  const input = screen.getByRole("textbox");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSend).toHaveBeenCalledTimes(1);
});

it("does not send an empty/whitespace draft and disables the send button", () => {
  const { onSend } = renderWorkspace({ draft: "   " });
  const button = screen.getByRole("button", {
    name: "发送",
  }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
  expect(onSend).not.toHaveBeenCalled();
});

it("shows a send error and retries through onRetry, never faking success", () => {
  const { onRetry } = renderWorkspace({ error: "网络错误" });
  const alert = screen.getByRole("alert");
  expect(alert.textContent).toContain("发送失败");
  expect(alert.textContent).toContain("网络错误");
  // No fabricated assistant reply appears just because a send failed.
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(onRetry).toHaveBeenCalledTimes(1);
});

it("disables the send button and shows 发送中 while sending", () => {
  renderWorkspace({ draft: "等待回复", sending: true });
  const button = screen.getByRole("button", {
    name: "发送中…",
  }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(screen.getByRole("status").textContent).toContain("正在发送");
});

it("renders the empty state when a session has no messages", () => {
  renderWorkspace({ messages: [] });
  expect(screen.getByText("暂无消息")).toBeTruthy();
  expect(screen.queryByRole("log", { name: "消息时间线" })).toBeNull();
});

it("prompts to select a session when none is selected", () => {
  renderWorkspace({ selectedSessionId: null, messages: [] });
  expect(screen.getByText("请选择左侧会话")).toBeTruthy();
  const input = screen.getByRole("textbox") as HTMLTextAreaElement;
  expect(input.disabled).toBe(true);
});

it("switches sessions through onSelectSession", () => {
  const { onSelectSession } = renderWorkspace();
  fireEvent.click(screen.getByRole("button", { name: /重构结账流程/ }));
  expect(onSelectSession).toHaveBeenCalledWith("s2");
});

it("shows an empty session list explicitly", () => {
  renderWorkspace({ sessions: [], selectedSessionId: null, messages: [] });
  expect(screen.getByText("暂无会话")).toBeTruthy();
});

it("leaves IME confirmation, Shift+Enter and repeated keydowns in the editor", () => {
  const { onSend } = renderWorkspace({ draft: "正在输入" });
  const editor = screen.getByRole("textbox");
  for (const keys of [
    { isComposing: true },
    { keyCode: 229 },
    { shiftKey: true },
    { repeat: true },
  ]) {
    fireEvent.keyDown(editor, { key: "Enter", ...keys });
  }
  expect(onSend).not.toHaveBeenCalled();
});

it("interleaves actual tool records with messages and omits missing timeline references", () => {
  renderWorkspace({
    toolCalls: [
      {
        id: "m1",
        title: "读取清单",
        status: "completed",
        input: "list",
        detail: "共三项",
      },
      { id: "loading", title: "读取摘要", status: "in_progress" },
    ],
    timeline: [
      { kind: "message", id: "m1" },
      { kind: "tool", id: "m1" },
      { kind: "tool", id: "missing" },
      { kind: "tool", id: "m1" },
      { kind: "message", id: "m2" },
    ],
  });
  const rows = within(screen.getByRole("log")).getAllByRole("listitem");
  expect(rows).toHaveLength(4);
  expect(rows[0].textContent).toContain(messages[0].text);
  expect(rows[1].textContent).toContain("读取清单已完成");
  fireEvent.click(within(rows[1]).getByText("读取清单"));
  expect(rows[1].querySelector("details")?.open).toBe(true);
  expect(within(rows[1]).getByText("共三项")).toBeTruthy();
  expect(rows[2].textContent).toContain(messages[1].text);
  expect(rows[3].textContent).toContain("读取摘要执行中");
  expect(rows[3].querySelector("details")).toBeNull();
});
