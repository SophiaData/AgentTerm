// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AutoWorkspace from "./AutoWorkspace";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.listen.mockResolvedValue(() => {});
  mocks.invoke.mockResolvedValue([]);
});
afterEach(() => cleanup());

describe("AutoWorkspace", () => {
  it("loads rules and exposes the dry-run safety path", async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "autopilot_list")
        return Promise.resolve([
          {
            id: "rule-1",
            name: "每日检查",
            projectId: "/project",
            schedule: { kind: "interval", minutes: 30 },
            prompt: "检查",
            maxLoops: 3,
            maxWallSecs: 1800,
            concurrencyLimit: 1,
            enabled: false,
            nextRunAtMs: Date.now(),
          },
        ]);
      if (command === "autopilot_dry_run")
        return Promise.resolve({ accepted: true, summary: "安全 dry-run" });
      return Promise.resolve([]);
    });
    render(
      <AutoWorkspace
        projects={[{ id: "/project", name: "项目", path: "/project" }]}
      />,
    );
    expect(await screen.findByText("每日检查")).toBeTruthy();
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Dry-Run" }));
    expect(await screen.findByText("安全 dry-run")).toBeTruthy();
    expect(mocks.listen).toHaveBeenCalledWith(
      "workflow:changed",
      expect.any(Function),
    );
  });

  it("keeps create disabled until a target prompt is supplied", () => {
    render(
      <AutoWorkspace
        projects={[{ id: "/project", name: "项目", path: "/project" }]}
      />,
    );
    expect(
      (screen.getByRole("button", { name: "创建规则" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });
});
