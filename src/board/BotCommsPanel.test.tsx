// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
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
  unlisten: vi.fn(),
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
  seq: 10,
  comms: [initialComm],
  policies: [],
  runs: [],
};

let appendedHandler:
  ((event: { payload: BotCommsAppendedEvent }) => void) | null = null;

function appended(
  seq: number,
  comm: BotComm,
  revision = seq,
): BotCommsAppendedEvent {
  return { revision, seq, resync: false, comm };
}

beforeEach(() => {
  vi.clearAllMocks();
  appendedHandler = null;
  mocks.invoke.mockResolvedValue(snapshot);
  mocks.listen.mockImplementation(
    async (_name: string, handler: typeof appendedHandler) => {
      appendedHandler = handler;
      return mocks.unlisten;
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
      payload: appended(11, {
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
      }),
    });

    expect(await screen.findByText("REVIEWER_SNAPSHOT → CODER")).toBeTruthy();
    expect(screen.getByText("BLOCKED_POLICY")).toBeTruthy();
    expect(screen.getByText("Loop 2")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
  });

  it("deduplicates comm ids and sorts by time then comm id", async () => {
    render(<BotCommsPanel />);
    expect(await screen.findByText("CODER → REVIEWER_SNAPSHOT")).toBeTruthy();

    const commZ: BotComm = {
      ...initialComm,
      commId: "comm-z",
      fromActor: "Z_ACTOR",
      toActor: "CODER",
      createdAt: 3_000,
      payloadJson: JSON.stringify({ kind: "comm-z" }),
    };
    const commA: BotComm = {
      ...commZ,
      commId: "comm-a",
      fromActor: "A_ACTOR",
      payloadJson: JSON.stringify({ kind: "comm-a" }),
    };
    appendedHandler?.({ payload: appended(11, commZ) });
    appendedHandler?.({ payload: appended(12, { ...commZ, loopIndex: 3 }) });
    appendedHandler?.({ payload: appended(13, commA) });

    await waitFor(() => expect(screen.getByText("comm-a")).toBeTruthy());
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    expect(
      screen
        .getAllByRole("listitem")
        .map((item) => item.querySelector("p")?.textContent),
    ).toEqual(["comm-z", "comm-a", "review_request"]);
  });

  it("buffers increments until the initial snapshot arrives", async () => {
    let resolveLoad: (value: BotCommsSnapshot) => void = () => undefined;
    mocks.invoke.mockReturnValueOnce(
      new Promise<BotCommsSnapshot>((resolve) => {
        resolveLoad = resolve;
      }),
    );
    render(<BotCommsPanel />);

    await waitFor(() => expect(appendedHandler).not.toBeNull());
    appendedHandler?.({
      payload: appended(11, {
        ...initialComm,
        commId: "comm-buffered",
        fromActor: "BUFFERED_ACTOR",
        toActor: "CODER",
      }),
    });
    await act(async () => {
      resolveLoad(snapshot);
      await Promise.resolve();
    });

    expect(await screen.findByText("BUFFERED_ACTOR → CODER")).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
  });

  it("reloads after a sequence gap", async () => {
    mocks.invoke
      .mockResolvedValueOnce(snapshot)
      .mockResolvedValueOnce({ ...snapshot, seq: 12 });
    render(<BotCommsPanel />);
    expect(await screen.findByText("CODER → REVIEWER_SNAPSHOT")).toBeTruthy();

    appendedHandler?.({
      payload: appended(
        12,
        { ...initialComm, commId: "comm-gap", fromActor: "GAP_ACTOR" },
        3,
      ),
    });

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
  });

  it("resets the sequence baseline on resync", async () => {
    mocks.invoke
      .mockResolvedValueOnce(snapshot)
      .mockResolvedValueOnce({ ...snapshot, revision: 4, seq: 20 });
    render(<BotCommsPanel />);
    expect(await screen.findByText("CODER → REVIEWER_SNAPSHOT")).toBeTruthy();

    appendedHandler?.({
      payload: { revision: 4, seq: null, resync: true, comm: null },
    });
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledTimes(2));
    appendedHandler?.({
      payload: appended(
        21,
        {
          ...initialComm,
          commId: "comm-after-resync",
          fromActor: "AFTER_RESYNC",
        },
        5,
      ),
    });
    expect(
      await screen.findByText("AFTER_RESYNC → REVIEWER_SNAPSHOT"),
    ).toBeTruthy();
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
  });

  it("renders invalid timestamps safely and keeps loading after unsubscribe", async () => {
    mocks.invoke.mockResolvedValueOnce({
      ...snapshot,
      comms: [{ ...initialComm, createdAt: Number.NaN }],
    });
    const view = render(<BotCommsPanel />);
    expect(await screen.findByText("CODER → REVIEWER_SNAPSHOT")).toBeTruthy();
    expect(screen.getByText("时间未知")).toBeTruthy();
    expect(screen.queryByText("Invalid Date")).toBeNull();
    view.unmount();
    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
  });

  it("shows an error when loading fails", async () => {
    mocks.invoke.mockRejectedValueOnce(new Error("daemon offline"));
    render(<BotCommsPanel />);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "daemon offline",
    );
    expect(screen.queryByRole("status")).toBeNull();
  });
});
