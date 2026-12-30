// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import AcpRawSessionView from "./AcpRawSessionView";
import { createAcpSnapshotFeed } from "./snapshotFeed";
import type { AcpSnapshot } from "./types";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function snapshot(
  version: number,
  phase: AcpSnapshot["phase"] = "ready",
  busy = false,
): AcpSnapshot {
  return {
    phase,
    busy,
    version,
    messages: [{ id: "m", role: "assistant", text: `v-${version}` }],
    toolCalls: [],
  };
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("AcpRawSessionView", () => {
  it("flushes the latest snapshot when shown and only serializes visible frames", () => {
    vi.useFakeTimers();
    const snapshotFeed = createAcpSnapshotFeed();
    const props = {
      session: {
        id: "raw-1",
        toolId: "dsh",
        toolName: "DSH",
        projectPath: "E:\\synthetic",
      },
      snapshotFeed,
      focused: true,
      running: true,
      busy: false,
    };
    const view = render(<AcpRawSessionView {...props} visible={false} />);
    const output = () =>
      view.container.querySelector(".acp-raw-output")?.textContent;
    const stringify = vi.spyOn(JSON, "stringify");
    const second = snapshot(2);
    act(() => {
      snapshotFeed.publish(snapshot(1));
      snapshotFeed.publish(second);
      vi.advanceTimersByTime(120);
    });
    expect(output()).toBe("");
    expect(stringify).not.toHaveBeenCalledWith(second, null, 2);

    view.rerender(<AcpRawSessionView {...props} visible />);
    expect(output()).toContain("v-2");
    expect(
      stringify.mock.calls.filter(([value]) => value === second),
    ).toHaveLength(1);

    act(() => {
      snapshotFeed.publish(snapshot(3));
      snapshotFeed.publish(snapshot(4));
      vi.advanceTimersByTime(119);
    });
    expect(output()).toContain("v-2");
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(output()).toContain("v-4");
    expect(output()).not.toContain("v-3");

    act(() => {
      snapshotFeed.publish(snapshot(5));
      snapshotFeed.publish(snapshot(6, "exited"));
    });
    expect(output()).toContain("v-6");
    expect(output()).toContain("exited");
  });

  it("appends a manual handoff to the existing Raw draft without sending", () => {
    vi.useFakeTimers();
    const snapshotFeed = createAcpSnapshotFeed();
    const complete = vi.fn();
    const props = {
      session: {
        id: "raw-handoff",
        toolId: "dsh",
        toolName: "DSH",
        projectPath: "E:\\synthetic",
      },
      snapshotFeed,
      focused: true,
      visible: true,
      running: true,
      busy: false,
    };
    const request = {
      id: "manual-raw-1",
      sourceSessionId: "source",
      sourceProjectPath: "e:/synthetic",
      targetSessionId: "raw-handoff",
      targetProjectPath: "E:\\synthetic",
      text: "原始协议会话交接",
      validate: vi.fn(() => true),
      complete,
    };
    const view = render(<AcpRawSessionView {...props} />);
    act(() => {
      snapshotFeed.publish(snapshot(1, "ready", true));
      vi.advanceTimersByTime(120);
    });
    const textarea = view.container.querySelector(
      "textarea",
    ) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "目标已有草稿" } });

    view.rerender(<AcpRawSessionView {...props} handoffDraft={request} />);

    expect(textarea.value).toBe("目标已有草稿\n\n原始协议会话交接");
    expect(textarea.disabled).toBe(false);
    expect(complete).toHaveBeenCalledExactlyOnceWith(true);
    expect(invoke).not.toHaveBeenCalled();
    expect(
      (
        view.container.querySelector(
          ".acp-raw-input button",
        ) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("completes a mismatched manual handoff as failed without changing the Raw draft", () => {
    const snapshotFeed = createAcpSnapshotFeed();
    act(() => snapshotFeed.publish(snapshot(1)));
    const complete = vi.fn();
    const view = render(
      <AcpRawSessionView
        session={{
          id: "raw-handoff",
          toolId: "dsh",
          toolName: "DSH",
          projectPath: "E:\\synthetic",
        }}
        snapshotFeed={snapshotFeed}
        visible
        focused
        running
        busy={false}
        handoffDraft={{
          id: "manual-raw-2",
          sourceSessionId: "source",
          sourceProjectPath: "E:\\synthetic",
          targetSessionId: "another-session",
          targetProjectPath: "E:\\synthetic",
          text: "不能放入",
          complete,
        }}
      />,
    );

    expect(
      (view.container.querySelector("textarea") as HTMLTextAreaElement).value,
    ).toBe("");
    expect(complete).toHaveBeenCalledExactlyOnceWith(false);
    expect(invoke).not.toHaveBeenCalled();
  });
});
