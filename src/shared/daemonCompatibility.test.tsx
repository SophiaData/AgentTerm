// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  REQUIRED_DAEMON_FEATURES,
  daemonCompatibilityIssues,
} from "./daemonCompatibility";
import { useDaemonCompatibilityIssues } from "./useDaemonCompatibilityIssues";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));

function Probe() {
  const issues = useDaemonCompatibilityIssues();
  return <div data-testid="issues">{issues.join("|")}</div>;
}

const compatible = {
  connected: true,
  daemonId: "daemon-1",
  protocolVersion: 1,
  features: [...REQUIRED_DAEMON_FEATURES],
};

beforeEach(() => {
  mocks.invoke.mockReset();
});
afterEach(cleanup);

describe("daemon compatibility issues", () => {
  it("stays silent when the daemon is offline or the status is unknown", () => {
    expect(daemonCompatibilityIssues(null)).toEqual([]);
    expect(daemonCompatibilityIssues(undefined)).toEqual([]);
    expect(daemonCompatibilityIssues({ connected: false })).toEqual([]);
    expect(daemonCompatibilityIssues({})).toEqual([]);
  });

  it("accepts the current protocol version with every required feature", () => {
    expect(daemonCompatibilityIssues(compatible)).toEqual([]);
  });

  it("reports a daemon that omits the protocol version and the new features", () => {
    const issues = daemonCompatibilityIssues({ connected: true });
    expect(issues).toHaveLength(2);
    expect(issues[0]).toContain("未上报协议版本");
    expect(issues[1]).toContain("bot_comms.list.runFilters");
    expect(issues[1]).toContain("workflow.retainedLeases");
  });

  it("names only the missing features when the version matches", () => {
    const issues = daemonCompatibilityIssues({
      ...compatible,
      features: ["bot_comms.list.runFilters", "bot_comms.list.worktreeScope"],
    });
    expect(issues).toHaveLength(1);
    expect(issues[0]).toContain("workflow.retainedLeases");
    expect(issues[0]).not.toContain("bot_comms.list.runFilters");
  });

  it("reports a protocol version mismatch even when features are advertised", () => {
    const issues = daemonCompatibilityIssues({
      ...compatible,
      protocolVersion: 2,
    });
    expect(issues).toHaveLength(1);
    expect(issues[0]).toContain("协议版本 2");
  });
});

describe("useDaemonCompatibilityIssues", () => {
  it("shows nothing while the daemon reports the expected capabilities", async () => {
    mocks.invoke.mockResolvedValue(compatible);
    render(<Probe />);
    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("daemon_status"),
    );
    expect(screen.getByTestId("issues").textContent).toBe("");
  });

  it("surfaces the issue list from daemon_status", async () => {
    mocks.invoke.mockResolvedValue({ connected: true, protocolVersion: 1 });
    render(<Probe />);
    await waitFor(() =>
      expect(screen.getByTestId("issues").textContent).toContain(
        "bot_comms.list.runFilters",
      ),
    );
  });

  it("stays silent when daemon_status is rejected or unavailable", async () => {
    mocks.invoke.mockRejectedValue(new Error("command not found"));
    render(<Probe />);
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalled());
    expect(screen.getByTestId("issues").textContent).toBe("");
  });
});
