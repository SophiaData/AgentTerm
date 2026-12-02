// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import AutomationWorkspace from "./AutomationWorkspace";
import type { ScheduledTask } from "./schedule/types";

afterEach(cleanup);

const daily: ScheduledTask = {
  id: "daily",
  name: "每日订单核对",
  projectPath: "示例项目",
  toolId: "codex",
  model: null,
  prompt: "核对订单数量",
  schedule: { kind: "daily", hour: 6, minute: 5 },
  timeoutMinutes: 20,
  enabled: true,
  nextRunAtMs: Date.UTC(2026, 11, 2, 6, 5),
  runs: [],
};
const paused: ScheduledTask = {
  ...daily,
  id: "archive",
  name: "周期归档",
  projectPath: "归档项目",
  enabled: false,
  schedule: null,
  intervalMinutes: 120,
};
const pending: ScheduledTask = {
  ...daily,
  id: "draft",
  name: "汇总草稿",
  enabled: false,
  approvalPending: true,
};

function workspace(
  tasks: ScheduledTask[],
  overrides: Partial<Parameters<typeof AutomationWorkspace>[0]> = {},
) {
  const onAction = vi.fn();
  const onRetry = vi.fn();
  const onManageSchedules = vi.fn();
  render(
    <AutomationWorkspace
      tasks={tasks}
      runningId={null}
      loading={false}
      loadError={null}
      feedback={null}
      busy={false}
      onAction={onAction}
      onRetry={onRetry}
      onManageSchedules={onManageSchedules}
      {...overrides}
    />,
  );
  return { onAction, onRetry, onManageSchedules };
}

function select(name: string) {
  fireEvent.click(screen.getByRole("button", { name: new RegExp(name) }));
  return within(screen.getByRole("complementary", { name: "详情" }));
}

it("shows schedule state and current execution independently, including a manual run of a paused task", () => {
  workspace([daily, paused, pending], { runningId: paused.id });
  const row = screen.getByRole("button", { name: /周期归档/ });
  expect(row.textContent).toContain("已暂停");
  expect(row.textContent).toContain("运行中");
  expect(row.textContent).toContain("每 2 小时");
  const overview = within(screen.getByRole("region", { name: "按状态筛选" }));
  for (const name of ["已启用", "已暂停", "待审批", "运行中"]) {
    expect(
      overview.getByRole("button", { name: new RegExp(name) }).textContent,
    ).toBe(name + "1");
  }
  const active = select("每日订单核对");
  expect(active.getByText("每天 06:05")).toBeTruthy();
  expect(
    (active.getByRole("button", { name: "立即运行" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  expect(active.getByText("暂无回执")).toBeTruthy();
  expect(
    active.getByText("下次运行").nextElementSibling?.querySelector("time")
      ?.dateTime,
  ).toBe(new Date(daily.nextRunAtMs).toISOString());

  const detail = select("周期归档");
  expect(detail.getByText("未排期")).toBeTruthy();
  expect(detail.getByRole("button", { name: "启用" })).toBeTruthy();
  expect(detail.getByRole("button", { name: "停止运行" })).toBeTruthy();
  expect(
    (detail.getByRole("button", { name: "删除" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
});

it("shows the pending instruction and requires explicit approval before running", () => {
  const { onAction } = workspace([pending]);
  const detail = select(pending.name);
  expect(detail.getByText(pending.prompt).closest("details")?.open).toBe(true);
  expect(detail.getByText("未排期")).toBeTruthy();
  fireEvent.click(detail.getByRole("button", { name: "立即运行" }));
  expect(onAction).not.toHaveBeenCalled();
  fireEvent.click(detail.getByRole("button", { name: "确认启用" }));
  expect(onAction.mock.calls).toEqual([[pending, "enable"]]);
});

it("shows persisted statuses, timestamps, exit codes and full multiline output for each receipt", () => {
  const start = Date.UTC(2026, 10, 30, 6);
  const recent = {
    startedAtMs: start + 10000,
    finishedAtMs: start + 14000,
    status: "失败",
    exitCode: null,
    output: "连接中断\n任务已被停止",
  };
  const previous = {
    startedAtMs: start,
    finishedAtMs: start + 3000,
    status: "成功",
    exitCode: 0,
    output: "全部一致",
  };
  const legacy = {
    ...previous,
    startedAtMs: start - 3000,
    finishedAtMs: start - 1000,
    status: "待核实",
    output: "",
  };
  workspace([{ ...daily, runs: [recent, previous, legacy] }]);
  const detail = select(daily.name);
  const receipt = detail.getByText("最近回执").nextElementSibling!;
  expect(receipt.textContent).toContain("失败");
  expect(receipt.querySelector("time")?.dateTime).toBe(
    new Date(recent.finishedAtMs).toISOString(),
  );
  const logs = detail.getByRole("region", { name: "运行日志" });
  const log = Array.from(logs.querySelectorAll("details"));
  expect(
    log.map(
      (item) => item.querySelector("summary .automation-outcome")?.textContent,
    ),
  ).toEqual(["失败", "成功", "待核实"]);
  fireEvent.click(log[0].querySelector("summary")!);
  expect(log[0].open).toBe(true);
  expect(log[0].querySelector("pre")?.textContent).toBe(recent.output);
  expect(
    within(log[0]).getByText("退出码").nextElementSibling?.textContent,
  ).toBe("未记录");
  expect(
    within(log[0]).getByText("开始").nextElementSibling?.querySelector("time")
      ?.dateTime,
  ).toBe(new Date(recent.startedAtMs).toISOString());
  expect(
    within(log[1]).getByText("退出码").nextElementSibling?.textContent,
  ).toBe("0");
  expect(log[2].querySelector("pre")?.textContent).toBe("无输出");
});

it("filters by text, state and project and clears details for a filtered-out selection", () => {
  workspace([daily, paused, pending]);
  select(daily.name);
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "2 小时" },
  });
  expect(screen.queryByRole("button", { name: /每日订单核对/ })).toBeNull();
  expect(
    screen.getByRole("list", { name: "归档项目 自动化列表" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "暂停" })).toBeNull();
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "" } });
  fireEvent.click(screen.getByRole("button", { name: /待审批\s*1/ }));
  expect(screen.queryByRole("button", { name: /周期归档/ })).toBeNull();
  expect(screen.getByRole("button", { name: /汇总草稿/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /归档项目\s*1/ }));
  expect(screen.queryByRole("button", { name: /汇总草稿/ })).toBeNull();
  expect(screen.getByRole("button", { name: /周期归档/ })).toBeTruthy();
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "xyz" } });
  expect(screen.getByText("没有匹配的自动化")).toBeTruthy();
});

it("binds destructive confirmation to the selected task and lets the user cancel", () => {
  const { onAction } = workspace([daily, paused]);
  let detail = select(daily.name);
  fireEvent.click(detail.getByRole("button", { name: "删除" }));
  expect(detail.getByRole("alert").textContent).toContain(daily.name);
  fireEvent.click(detail.getByRole("button", { name: "取消" }));
  expect(detail.queryByRole("button", { name: "确认删除" })).toBeNull();
  fireEvent.click(detail.getByRole("button", { name: "删除" }));
  detail = select(paused.name);
  expect(detail.queryByRole("button", { name: "确认删除" })).toBeNull();
  expect(onAction).not.toHaveBeenCalled();
  fireEvent.click(detail.getByRole("button", { name: "删除" }));
  fireEvent.click(detail.getByRole("button", { name: "确认删除" }));
  expect(onAction.mock.calls).toEqual([[paused, "remove"]]);
});

it("offers the existing manager in the empty state and a read-only retry on load failure", () => {
  const empty = workspace([]);
  expect(screen.getByText("还没有自动化任务")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "管理定时任务" }));
  expect(empty.onManageSchedules).toHaveBeenCalledOnce();
  cleanup();

  const failed = workspace([daily], { loadError: "存储不可用" });
  const alert = within(screen.getByRole("alert"));
  expect(alert.getByText("存储不可用")).toBeTruthy();
  expect(screen.queryByText("还没有自动化任务")).toBeNull();
  expect(screen.queryByRole("button", { name: /每日订单核对/ })).toBeNull();
  fireEvent.click(alert.getByRole("button", { name: "重新加载" }));
  expect(failed.onRetry).toHaveBeenCalledOnce();
  expect(failed.onAction).not.toHaveBeenCalled();
});
