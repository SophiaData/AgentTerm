// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import MobileApprovalView, { type MobileApproval } from "./MobileApprovalView";

const approval: MobileApproval = {
  requestId: "approval-1",
  sessionId: "session-1",
  prompt: "允许 CLI 读取工作区文件？",
  options: [{ id: "allow", label: "允许" }],
  revision: 7,
};

describe("MobileApprovalView", () => {
  afterEach(cleanup);
  it("refreshes daemon approvals and sends the same allow/deny semantics", async () => {
    const listApprovals = vi
      .fn<() => Promise<MobileApproval[]>>()
      .mockResolvedValueOnce([approval])
      .mockResolvedValueOnce([]);
    const respondApproval = vi.fn(async () => undefined);
    render(
      <MobileApprovalView transport={{ listApprovals, respondApproval }} />,
    );
    expect(await screen.findByText(approval.prompt)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /允许/ }));
    await waitFor(() =>
      expect(respondApproval).toHaveBeenCalledWith(approval, "allow"),
    );
    await waitFor(() => expect(screen.queryByText(approval.prompt)).toBeNull());
  });

  it("requires explicit refresh after an uncertain response", async () => {
    const listApprovals = vi.fn(async () => [approval]);
    const respondApproval = vi.fn(async () => {
      throw new Error("connection lost");
    });
    const listener = vi.fn<() => void>();
    let notify = () => {};
    const subscribe = (onChange: () => void) => {
      notify = onChange;
      return listener;
    };
    render(
      <MobileApprovalView
        transport={{ listApprovals, respondApproval, subscribe }}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "允许" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
    notify();
    expect(listApprovals).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    expect(await screen.findByRole("button", { name: "允许" })).toBeTruthy();
    expect(respondApproval).toHaveBeenCalledTimes(1);
  });
});
