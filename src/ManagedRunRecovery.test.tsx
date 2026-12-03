// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, expect, it, vi } from "vitest";
import ManagedRunRecovery, { type RecoveryStatus } from "./ManagedRunRecovery";

afterEach(cleanup);

type Observation = RecoveryStatus["assessment"]["items"][number]["observation"];

function mount(
  overrides: Partial<ComponentProps<typeof ManagedRunRecovery>> = {},
) {
  const props = {
    status: null as RecoveryStatus | null,
    busy: false,
    error: "",
    onInspect: vi.fn(),
    onRecover: vi.fn(),
    ...overrides,
  };
  return { ...render(<ManagedRunRecovery {...props} />), props };
}

function item(observation: Observation) {
  return {
    itemId: "item-1",
    dispatchId: "dispatch-1",
    observation,
    terminalExit: observation === "exited",
  };
}

const exited = (): RecoveryStatus => ({
  assessment: { allTerminal: true, items: [item("exited")] },
  recoverable: true,
  reason: null,
});

const blocked = (observation: Observation, reason: string): RecoveryStatus => ({
  assessment: { allTerminal: false, items: [item(observation)] },
  recoverable: false,
  reason,
});

it("does not call callbacks on mount and shows only inspect for a null status", () => {
  const { props } = mount();
  expect(props.onInspect).not.toHaveBeenCalled();
  expect(props.onRecover).not.toHaveBeenCalled();

  const buttons = screen.getAllByRole("button");
  expect(buttons).toHaveLength(1);
  expect(buttons[0].textContent).toBe("重新核对执行进程");
});

it("shows the reason and no recovery action for live, missing, or unknown processes", () => {
  const { rerender, props } = mount();
  const cases = [
    ["alive", "进程仍在运行"],
    ["missingIdentity", "缺少进程标识"],
    ["unknown", "无法确认进程状态"],
  ] as const;

  for (const [observation, reason] of cases) {
    rerender(
      <ManagedRunRecovery {...props} status={blocked(observation, reason)} />,
    );
    expect(screen.getByText(reason)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "接回原任务" })).toBeNull();
  }
});

it("recovers an exited terminal task once and removes the stale control on rerender", () => {
  const { props, rerender } = mount({ status: exited() });

  fireEvent.click(screen.getByRole("button", { name: "接回原任务" }));
  expect(props.onRecover).toHaveBeenCalledTimes(1);

  rerender(
    <ManagedRunRecovery
      {...props}
      status={blocked("unknown", "无法确认进程状态")}
    />,
  );
  expect(screen.queryByRole("button", { name: "接回原任务" })).toBeNull();
  expect(props.onRecover).toHaveBeenCalledTimes(1);
});

it("disables inspect and recover while busy and shows the error as an alert", () => {
  const error = "连接执行节点失败";
  mount({ status: exited(), busy: true, error });

  const inspect = screen.getByRole("button", {
    name: "重新核对执行进程",
  }) as HTMLButtonElement;
  const recover = screen.getByRole("button", {
    name: "接回原任务",
  }) as HTMLButtonElement;

  expect(inspect.disabled).toBe(true);
  expect(recover.disabled).toBe(true);
  expect(screen.getByRole("alert").textContent).toContain(error);
});
