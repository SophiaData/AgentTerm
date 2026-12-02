// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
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
