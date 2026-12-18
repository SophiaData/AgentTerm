// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import HostRegistry, { type RemoteHost } from "./HostRegistry";

const host: RemoteHost = {
  id: "host-1",
  name: "开发机",
  address: "127.0.0.1:43100",
  transport: "loopback",
  enabled: true,
};

describe("HostRegistry", () => {
  it("lists and explicitly connects a registered host", async () => {
    const list = vi.fn(async () => [host]);
    const register = vi.fn(async () => undefined);
    render(<HostRegistry list={list} register={register} />);
    expect(await screen.findByText(host.name)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "连接" }));
    await waitFor(() => expect(register).toHaveBeenCalledWith(host));
  });
});
