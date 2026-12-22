// @vitest-environment jsdom
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AcpRawSessionView from "./AcpRawSessionView";
import type { AcpSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listeners: new Map<string, (event: { payload: AcpSnapshot }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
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

function snapshot(version: number): AcpSnapshot {
  return {
    phase: "ready",
    busy: false,
    version,
    messages: [
      { id: `m-${version}`, role: "assistant", text: `marker-${version}` },
    ],
    toolCalls: [],
  };
}

function props(visible: boolean) {
  return {
    session: {
      id: "raw-1",
      toolId: "dsh",
      toolName: "DSH",
      projectPath: "E:\\synthetic",
    },
    visible,
    focused: true,
    running: true,
    busy: false,
    onConnection: vi.fn(),
    onExit: vi.fn(),
    onOutputActivity: vi.fn(),
    onUserInput: vi.fn(),
  };
}

const rawText = () =>
  document.querySelector(".acp-raw-output")?.textContent ?? "";

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.invoke.mockImplementation(async (command: string) =>
    command === "acp_snapshot" ? snapshot(1) : undefined,
  );
});
afterEach(cleanup);

describe("AcpRawSessionView", () => {
  it("does not publish snapshot updates while hidden, then flushes the newest one once shown", async () => {
    const view = render(<AcpRawSessionView {...props(true)} />);
    await waitFor(() =>
      expect(mocks.listeners.has("acp-state-raw-1")).toBe(true),
    );
    await waitFor(() => expect(rawText()).toContain("marker-1"));

    view.rerender(<AcpRawSessionView {...props(false)} />);
    act(() => {
      mocks.listeners.get("acp-state-raw-1")?.({ payload: snapshot(2) });
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 180));
    });
    // The hidden pane must keep its last painted JSON and skip setSnapshot.
    expect(rawText()).toContain("marker-1");
    expect(rawText()).not.toContain("marker-2");

    act(() => {
      mocks.listeners.get("acp-state-raw-1")?.({ payload: snapshot(3) });
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 180));
    });
    expect(rawText()).not.toContain("marker-3");

    view.rerender(<AcpRawSessionView {...props(true)} />);
    await waitFor(() => expect(rawText()).toContain("marker-3"));
    expect(rawText()).toContain('"version": 3');
  });
});
