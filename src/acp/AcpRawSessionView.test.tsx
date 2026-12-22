// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import AcpRawSessionView from "./AcpRawSessionView";
import { createAcpSnapshotFeed } from "./snapshotFeed";
import type { AcpSnapshot } from "./types";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function snapshot(
  version: number,
  phase: AcpSnapshot["phase"] = "ready",
): AcpSnapshot {
  return {
    phase,
    busy: false,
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
});
