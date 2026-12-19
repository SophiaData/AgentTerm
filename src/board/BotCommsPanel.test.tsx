// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import BotCommsPanel from "./BotCommsPanel";
import type {
  BotComm,
  BotCommsAppendedEvent,
  BotCommsSnapshot,
} from "./botCommsTypes";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

const initialComm: BotComm = {
  commId: "comm-1",
  runId: "run-1",
  issueId: "issue-1",
  fromActor: "CODER",
  toActor: "REVIEWER_SNAPSHOT",
  edgeType: "review_loop",
  loopIndex: 1,
  deliveryStatus: "DELIVERED",
  idempotencyKey: "key-1",
  payloadJson: JSON.stringify({ kind: "review_request", diffSha: "abc" }),
  createdAt: 1_000,
  deliveredAt: 1_000,
};

const snapshot: BotCommsSnapshot = {
  revision: 2,
  comms: [initialComm],
  policies: [],
  runs: [],
};

let appendedHandler:
  ((event: { payload: BotCommsAppendedEvent }) => void) | null = null;

beforeEach(() => {
  vi.clearAllMocks();
  appendedHandler = null;
  mocks.invoke.mockResolvedValue(snapshot);
  mocks.listen.mockImplementation(
    async (_name: string, handler: typeof appendedHandler) => {
      appendedHandler = handler;
      return () => undefined;
    },
  );
});

afterEach(() => cleanup());

describe("BotCommsPanel", () => {
  it("loads real comms and applies appended events incrementally", async () => {
    render(<BotCommsPanel />);
    expect(await screen.findByText("CODER → REVIEWER_SNAPSHOT")).toBeTruthy();
    expect(screen.getByText("Loop 1")).toBeTruthy();
    expect(screen.getByText("DELIVERED")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledWith("bot_comms_list", {
      query: { limit: 200 },
    });

    appendedHandler?.({
      payload: {
        revision: 3,
        seq: 4,
        resync: false,
        comm: {
          ...initialComm,
          commId: "comm-2",
          fromActor: "REVIEWER_SNAPSHOT",
          toActor: "CODER",
          loopIndex: 2,
          deliveryStatus: "BLOCKED_POLICY",
          payloadJson: JSON.stringify({
            kind: "request_changes",
            summary: "需要修改",
          }),
        },
      },
    });

    expect(await screen.findByText("REVIEWER_SNAPSHOT → CODER")).toBeTruthy();
    expect(screen.getByText("BLOCKED_POLICY")).toBeTruthy();
    expect(screen.getByText("Loop 2")).toBeTruthy();
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(1));
  });
});
