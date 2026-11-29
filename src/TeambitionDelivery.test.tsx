// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TeambitionDelivery from "./TeambitionDelivery";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

const id = "012345678901234567890123";
const sha = "a".repeat(40);
const planVersion = "b".repeat(64);

function view(stage: string, hold: string | null = null) {
  const active = {
    id,
    planVersion,
    task: {
      source: {
        title: "联测 A",
        note: "合成工单",
        url: "https://www.teambition.com/",
      },
      eligible: true,
      registration: {
        state: "linked",
        issue: { number: 7, closed: true, url: "https://github.com/" },
      },
      flow: {
        stage,
        revision: 9,
        head: sha,
        projectId: "fixture",
        item: null,
        hold,
        disposition: null,
        plan: {
          interfaceContract: "UTF-8",
          items: [],
          acceptance: ["进行验收"],
        },
        attempts: [],
      },
    },
  };
  return {
    supported: true,
    enabled: true,
    paused: false,
    lastScanSlot: 498_000,
    error: null,
    active,
    entries: [
      {
        id: "second",
        planVersion: null,
        task: {
          ...active.task,
          source: { ...active.task.source, title: "联测 B" },
          flow: null,
        },
      },
    ],
  };
}

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("shows the queued task and sends only the displayed plan version for confirmation", async () => {
  listen.mockResolvedValue(() => {});
  invoke.mockImplementation((command) =>
    command === "delivery_view"
      ? Promise.resolve(view("planApproval"))
      : Promise.reject("本次人工操作已取消"),
  );
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  expect(await screen.findByText("联测 B · 排队")).toBeTruthy();
  expect(screen.queryByText("批准这个提交上线")).toBeNull();
  const confirm = screen.getByRole("button", { name: "确认这版方案" });
  fireEvent.click(confirm);
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("delivery_action", {
      request: {
        id,
        revision: 9,
        target: planVersion,
        action: "confirmPlan",
        detail: "",
      },
    }),
  );
  expect((await screen.findByRole("alert")).textContent).toContain(
    "本次人工操作已取消",
  );
  expect(screen.getByText("等待确认开工方案")).toBeTruthy();
});

it("requests approval for the exact tested SHA and hides approvals on hold", async () => {
  listen.mockResolvedValue(() => {});
  let current = view("releaseApproval");
  invoke.mockImplementation((command) => {
    if (command === "delivery_view") return Promise.resolve(current);
    if (command === "reveal_delivery_worktree") return Promise.resolve();
    current = view("releaseApproval", "旧执行待核实");
    return Promise.resolve(current);
  });
  render(<TeambitionDelivery projects={[]} onChooseProject={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "打开交付目录" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("reveal_delivery_worktree", {
      id,
      commit: sha,
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "批准这个提交上线" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("delivery_action", {
      request: {
        id,
        revision: 9,
        target: sha,
        action: "approveRelease",
        detail: "",
      },
    }),
  );
  expect(await screen.findByText("旧执行待核实")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "批准这个提交上线" })).toBeNull();
});
