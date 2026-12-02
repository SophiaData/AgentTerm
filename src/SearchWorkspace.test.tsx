// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import SearchWorkspace, { type SearchResult } from "./SearchWorkspace";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
};
afterEach(cleanup);

const current: SearchResult = {
  id: "task:42",
  kind: "task",
  title: "订单核对",
  subtitle: "#42 · 排队",
  detail: "金额复核",
};
const archived: SearchResult = {
  id: "task:41",
  kind: "task",
  title: "旧订单",
  subtitle: "#41 · 已结束",
  detail: null,
  ended: true,
};
const project: SearchResult = {
  id: "project:dw",
  kind: "project",
  title: "订单项目",
  subtitle: "E:/dw",
  detail: null,
};
function mount(overrides: Partial<Parameters<typeof SearchWorkspace>[0]> = {}) {
  const onSelect = vi.fn(),
    onClose = vi.fn(),
    onRetry = vi.fn(),
    onMore = vi.fn();
  const view = render(
    <SearchWorkspace
      results={[archived, current, project]}
      loading={false}
      error={null}
      {...{ onSelect, onClose, onRetry, onMore }}
      {...overrides}
    />,
  );
  const input = screen.getByRole("combobox");
  return { onSelect, onClose, onRetry, onMore, input, view };
}

it("opens the correct record with arrows and Enter after filtering by note", () => {
  const { input, onSelect } = mount();
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: "金额" } });
  expect(screen.getAllByRole("option")).toHaveLength(1);
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  expect(onSelect).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelect).toHaveBeenCalledWith("task:42");
  fireEvent.change(input, { target: { value: "订单" } });
  fireEvent.keyDown(input, { key: "ArrowUp" });
  const chosen = screen.getByRole("option", { selected: true });
  expect(chosen.textContent).toContain("旧订单");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelect).toHaveBeenLastCalledWith("task:41");
});

it("keeps ended records last but puts an exact issue number or title in the ordinary task group", () => {
  const { input } = mount();
  expect(
    within(screen.getByRole("group", { name: "已结束" })).getByRole("option")
      .textContent,
  ).toContain("旧订单");
  for (const text of ["#41", "41", "旧订单"]) {
    fireEvent.change(input, { target: { value: text } });
    expect(screen.queryByRole("group", { name: "已结束" })).toBeNull();
    expect(
      within(screen.getByRole("group", { name: "任务" })).getByRole("option")
        .textContent,
    ).toContain("旧订单");
  }
});

it("discards stale keyboard selection when the results change", () => {
  const { input, onSelect, view, onClose } = mount();
  fireEvent.keyDown(input, { key: "ArrowDown" });
  view.rerender(
    <SearchWorkspace
      results={[project]}
      error={null}
      loading={false}
      onSelect={onSelect}
      onClose={onClose}
    />,
  );
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelect).toHaveBeenCalledWith("project:dw");
  fireEvent.change(input, { target: { value: "没有记录" } });
  expect(screen.getByRole("status").textContent).toContain("没有匹配");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelect).toHaveBeenCalledTimes(1);
});

it("offers retry for a failed data source and can still open an available project", () => {
  const { onRetry, onMore, onSelect } = mount({
    error: "任务暂时无法读取",
    results: [project],
  });
  expect(screen.getByRole("alert").textContent).toContain("任务暂时无法读取");
  fireEvent.click(screen.getByRole("button", { name: "重新读取" }));
  expect(onRetry).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "加载更早的任务" }));
  expect(onMore).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("option"));
  expect(onSelect).toHaveBeenCalledWith("project:dw");
});

it("returns focus to the exact opener on dismissal and disables paging while loading", () => {
  const { getByText } = render(<button>搜索入口</button>);
  const opener = getByText("搜索入口");
  opener.focus();
  const { input, onClose, view } = mount({ loading: true, results: [] });
  expect(screen.getByRole("status").textContent).toContain("正在读取");
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "加载更早的任务" })
      .disabled,
  ).toBe(true);
  fireEvent.keyDown(input, { key: "Escape" });
  expect(onClose).toHaveBeenCalledOnce();
  view.unmount();
  expect(document.activeElement).toBe(opener);
});
