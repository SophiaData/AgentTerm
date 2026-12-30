// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import MobileApprovalView, {
  type MobileApproval,
  type MobileStatus,
} from "./MobileApprovalView";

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
    const readStatus = vi.fn<() => Promise<MobileStatus>>().mockResolvedValue({
      paired: true,
      pendingApprovals: 1,
      revision: 7,
    });
    render(
      <MobileApprovalView
        transport={{ listApprovals, respondApproval, readStatus }}
      />,
    );
    expect(await screen.findByText(approval.prompt)).toBeTruthy();
    expect(screen.getByLabelText("连接状态").textContent).toContain("修订 7");
    fireEvent.click(screen.getByRole("button", { name: /允许/ }));
    await waitFor(() =>
      expect(respondApproval).toHaveBeenCalledWith(approval, "allow"),
    );
    await waitFor(() => expect(screen.queryByText(approval.prompt)).toBeNull());
    expect(screen.getByText("审批已提交，待处理列表已刷新。")).toBeTruthy();
    expect(readStatus).toHaveBeenCalledTimes(2);
  });

  it("stops automatic refresh when the connection state is unknown", async () => {
    const listApprovals = vi.fn(async () => [approval]);
    const readStatus = vi
      .fn<() => Promise<MobileStatus>>()
      .mockResolvedValueOnce({ paired: true, pendingApprovals: 1, revision: 7 })
      .mockRejectedValueOnce(new Error("connection lost"))
      .mockResolvedValue({ paired: true, pendingApprovals: 1, revision: 8 });
    const notify = vi.fn<() => void>();
    let onChange = () => {};
    const subscribe = (callback: () => void) => {
      onChange = callback;
      return notify;
    };
    render(
      <MobileApprovalView
        transport={{
          listApprovals,
          respondApproval: vi.fn(),
          readStatus,
          subscribe,
        }}
      />,
    );
    expect(await screen.findByText(approval.prompt)).toBeTruthy();
    onChange();
    expect((await screen.findByRole("alert")).textContent).toContain(
      "连接状态未知",
    );
    expect(screen.getByRole("alert").textContent).not.toContain(
      "connection lost",
    );
    expect(screen.queryByLabelText("连接状态")).toBeNull();
    expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
    onChange();
    expect(readStatus).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button", { name: "核对连接" }));
    expect(await screen.findByText(approval.prompt)).toBeTruthy();
    expect(readStatus).toHaveBeenCalledTimes(3);
    onChange();
    await Promise.resolve();
    expect(readStatus).toHaveBeenCalledTimes(3);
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
    expect((await screen.findByRole("alert")).textContent).toContain(
      "审批结果待核实",
    );
    expect(screen.getByRole("alert").textContent).not.toContain(
      "connection lost",
    );
    expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
    notify();
    await Promise.resolve();
    expect(listApprovals).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "核对连接" }));
    expect(await screen.findByRole("button", { name: "允许" })).toBeTruthy();
    expect(respondApproval).toHaveBeenCalledTimes(1);
  });
});
