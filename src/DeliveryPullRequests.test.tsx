// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import DeliveryPullRequests from "./DeliveryPullRequests";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => {
  cleanup();
  invoke.mockReset();
});

const source = { scope: "fixture-scope", taskId: "task-a", issue: 7 };
const head = "a".repeat(40);
const pull = {
  id: "p1",
  number: 2,
  title: "关联变更",
  state: "OPEN",
  headRefOid: head,
  repository: { nameWithOwner: "owner/repo" },
};
const snapshot = {
  ...source,
  checkedAt: "2026-12-02T02:00:00Z",
  pulls: [pull],
  section: null,
};
const row = {
  id: "r1",
  label: "这是一条历史评审",
  state: "APPROVED",
  at: null,
  commit: "b".repeat(40),
};

it("loads on expansion and shows the actual review revision and the empty checks state", async () => {
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockResolvedValueOnce({
      ...snapshot,
      section: { id: pull.id, head, tab: "reviews", rows: [row] },
    })
    .mockResolvedValueOnce({
      ...snapshot,
      section: { id: pull.id, head, tab: "checks", rows: [] },
    })
    .mockResolvedValueOnce(undefined);
  render(<DeliveryPullRequests {...source} />);
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  fireEvent.click(await screen.findByRole("button", { name: "评审" }));
  expect(await screen.findByText(/历史提交/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "检查" }));
  expect(await screen.findByText("暂无检查记录。")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "owner/repo #2" }));
  expect(invoke).toHaveBeenLastCalledWith("open_delivery_pull_request", {
    ...source,
    id: pull.id,
    head,
  });
});

it("clears stale results after a head change and refuses a check from a different commit", async () => {
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockResolvedValueOnce({
      ...snapshot,
      section: { id: pull.id, head, tab: "checks", rows: [row] },
    })
    .mockResolvedValueOnce({ ...snapshot, pulls: [] });
  render(<DeliveryPullRequests {...source} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  fireEvent.click(await screen.findByRole("button", { name: "检查" }));
  expect((await screen.findByRole("alert")).textContent).toMatch(/所选提交/);
  expect(screen.queryByText(row.label)).toBeNull();
  expect(screen.queryByRole("button", { name: "owner/repo #2" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "刷新关联 PR" }));
  expect(await screen.findByText("此 Issue 暂无关联 PR。")).toBeTruthy();
});

it("retains the verified list after a network error and retries the selected PR and tab", async () => {
  const selection = { id: pull.id, head, tab: "reviews" };
  const reviews = { ...snapshot, section: { ...selection, rows: [row] } };
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockResolvedValueOnce(reviews)
    .mockRejectedValueOnce({ kind: "read", message: "GitHub 查询超时" })
    .mockResolvedValueOnce(reviews);
  render(<DeliveryPullRequests {...source} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  fireEvent.click(await screen.findByRole("button", { name: "评审" }));
  await screen.findByText(row.label);
  fireEvent.click(screen.getByRole("button", { name: "评审" }));
  expect((await screen.findByRole("alert")).textContent).toBe(
    "GitHub 查询超时",
  );
  expect(screen.getByRole("button", { name: "owner/repo #2" })).toBeTruthy();
  expect(screen.getByText(/上次核对/)).toBeTruthy();
  expect(screen.queryByText(row.label)).toBeNull();
  expect(screen.queryByText("暂无评审记录。")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "重试评审" }));
  await screen.findByText(row.label);
  expect(invoke).toHaveBeenLastCalledWith("delivery_pull_requests", {
    ...source,
    selection,
  });
});

it("keeps a source PR actionable after one oversized comment and a failed open", async () => {
  const message =
    "单条记录的 GitHub 回包超过 256 KiB，本次读取未完成。请打开原 PR 查看完整记录。";
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockRejectedValueOnce({ kind: "outputLimit", message })
    .mockRejectedValueOnce({ kind: "read", message: "打开 PR 失败" })
    .mockResolvedValueOnce(undefined);
  render(<DeliveryPullRequests {...source} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  fireEvent.click(await screen.findByRole("button", { name: "评论" }));
  expect((await screen.findByRole("alert")).textContent).toBe(message);
  expect(screen.queryByText("暂无评论记录。")).toBeNull();
  const open = screen.getByRole("button", { name: "owner/repo #2" });
  fireEvent.click(open);
  await screen.findByText("打开 PR 失败");
  fireEvent.click(open);
  await screen.findByText(message);
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  expect(invoke).toHaveBeenLastCalledWith("open_delivery_pull_request", {
    ...source,
    id: pull.id,
    head,
  });
  expect(screen.getByRole("button", { name: "重试评论" })).toBeTruthy();
  expect(screen.queryByText("暂无评论记录。")).toBeNull();
});

it("retains the list when reopening fails and refreshes it without a stale empty state", async () => {
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockRejectedValueOnce("暂时离线")
    .mockResolvedValueOnce({ ...snapshot, pulls: [] })
    .mockRejectedValueOnce("再次离线");
  render(<DeliveryPullRequests {...source} />);
  const toggle = screen.getByRole("button", { name: "关联 PR" });
  fireEvent.click(toggle);
  await screen.findByText(pull.title);
  fireEvent.click(toggle);
  fireEvent.click(toggle);
  await screen.findByText("暂时离线");
  expect(screen.getByText(pull.title)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "刷新关联 PR" }));
  await screen.findByText("此 Issue 暂无关联 PR。");
  fireEvent.click(screen.getByRole("button", { name: "刷新关联 PR" }));
  await screen.findByText("再次离线");
  expect(screen.queryByText("此 Issue 暂无关联 PR。")).toBeNull();
});

it.each(["检查", "owner/repo #2"])(
  "invalidates the cached head when %s returns a native stale receipt",
  async (button) => {
    const newHead = "c".repeat(40);
    invoke
      .mockResolvedValueOnce(snapshot)
      .mockRejectedValueOnce({ kind: "stale", message: "关联 PR 或提交已变化" })
      .mockResolvedValueOnce({
        ...snapshot,
        pulls: [{ ...pull, headRefOid: newHead }],
      });
    render(<DeliveryPullRequests {...source} />);
    fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
    fireEvent.click(await screen.findByRole("button", { name: button }));
    await screen.findByRole("alert");
    expect(screen.queryByText(pull.title)).toBeNull();
    expect(screen.queryByRole("button", { name: "重试检查" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "刷新关联 PR" }));
    await screen.findByTitle(newHead);
    expect(invoke).toHaveBeenLastCalledWith("delivery_pull_requests", {
      ...source,
      selection: null,
    });
  },
);

it("ignores a late stale error from the previous task while the new task's PR list is open", async () => {
  let fail!: (reason: unknown) => void;
  const next = { ...source, taskId: "task-b", issue: 10 };
  invoke
    .mockResolvedValueOnce(snapshot)
    .mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          fail = reject;
        }),
    )
    .mockResolvedValueOnce({
      ...snapshot,
      ...next,
      pulls: [{ ...pull, title: "任务 B 的 PR" }],
    });
  const view = render(<DeliveryPullRequests {...source} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  fireEvent.click(await screen.findByRole("button", { name: "评论" }));
  view.rerender(<DeliveryPullRequests {...next} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  await screen.findByText("任务 B 的 PR");
  await act(async () =>
    fail({ kind: "stale", message: "任务 A 的提交已变化" }),
  );
  expect(screen.getByText("任务 B 的 PR")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText(pull.title)).toBeNull();
});

it("discards the old task's delayed receipt after navigating to a different issue", async () => {
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(
    () =>
      new Promise((r) => {
        resolve = r;
      }),
  );
  const view = render(<DeliveryPullRequests {...source} />);
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  const next = { ...source, taskId: "task-b", issue: 10 };
  view.rerender(<DeliveryPullRequests {...next} />);
  invoke.mockResolvedValueOnce({ ...snapshot, ...next, pulls: [] });
  fireEvent.click(screen.getByRole("button", { name: "关联 PR" }));
  await screen.findByText("此 Issue 暂无关联 PR。");
  await act(async () => resolve(snapshot));
  expect(screen.queryByText(pull.title)).toBeNull();
  expect(screen.getByText("此 Issue 暂无关联 PR。")).toBeTruthy();
});
