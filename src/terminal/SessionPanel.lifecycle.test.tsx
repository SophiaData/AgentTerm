// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AcpSnapshot } from "../acp/types";
import SessionPanel from "./SessionPanel";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  handlers: new Map<string, Set<(event: { payload: unknown }) => void>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (channel: string, handler: (event: { payload: unknown }) => void) => {
      const handlers = mocks.handlers.get(channel) ?? new Set();
      mocks.handlers.set(channel, handlers);
      handlers.add(handler);
      return () => {
        handlers.delete(handler);
      };
    },
  ),
}));

function snapshot(version: number): AcpSnapshot {
  return {
    phase: "ready",
    busy: false,
    version,
    messages: [{ id: "m", role: "assistant", text: `快照-${version}` }],
    toolCalls: [],
  };
}

afterEach(() => {
  cleanup();
  mocks.handlers.clear();
  vi.clearAllMocks();
});

describe("ACP session ownership", () => {
  it("keeps one subscription and restores the latest raw log and its draft", async () => {
    const first = snapshot(1);
    mocks.invoke.mockImplementation(async (command) =>
      command === "acp_snapshot" ? first : undefined,
    );
    const props = {
      session: {
        id: "acp-owner",
        toolId: "dsh",
        toolName: "DeepSeek Harness",
        projectPath: "E:\\synthetic",
      },
      label: "ACP 会话",
      visible: true,
      focused: true,
      focusRequest: 0,
      running: true,
      statusUnknown: false,
      exitReason: null,
      busy: false,
      onClose: vi.fn(),
      onExit: vi.fn(),
      onConnection: vi.fn(),
      onRename: vi.fn(async (title: string) => ({ ok: true as const, title })),
      onPromptLine: vi.fn(),
      onOutputActivity: vi.fn(),
      onViewMode: vi.fn(),
    };
    const view = render(<SessionPanel {...props} viewMode="chat" />);
    await screen.findByText("快照-1");
    props.onConnection.mockClear();

    view.rerender(<SessionPanel {...props} viewMode="terminal" />);
    const output = () =>
      view.container.querySelector(".acp-raw-output")?.textContent;
    expect(output()).toContain("快照-1");
    const input = screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(input, { target: { value: "日志草稿" } });
    view.rerender(<SessionPanel {...props} viewMode="chat" />);
    expect(output()).toBe("");

    const handlers = mocks.handlers.get("acp-state-acp-owner")!;
    expect(handlers.size).toBe(1);
    act(() => {
      for (const handle of handlers) handle({ payload: snapshot(2) });
    });
    expect(props.onConnection).toHaveBeenCalledTimes(1);
    expect(props.onOutputActivity).toHaveBeenCalledTimes(1);
    expect(output()).toBe("");

    view.rerender(<SessionPanel {...props} viewMode="terminal" />);
    expect(output()).toContain("快照-2");
    expect(screen.getByRole("textbox")).toBe(input);
    expect(input.value).toBe("日志草稿");
    expect(
      mocks.invoke.mock.calls.filter(([command]) => command === "acp_snapshot"),
    ).toHaveLength(1);
    await waitFor(() =>
      expect(mocks.handlers.get("session-exit-acp-owner")?.size).toBe(1),
    );
  });
});
