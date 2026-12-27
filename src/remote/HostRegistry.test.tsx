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
    const connect = vi.fn(async () => undefined);
    const forget = vi.fn(async () => undefined);
    const createPairing = vi.fn(async () => "fixture-link");
    const revokePairing = vi.fn(async () => undefined);
    const createRemotePairing = vi.fn(async () => "remote-token");
    const revokeRemotePairing = vi.fn(async () => undefined);
    render(
      <HostRegistry
        list={list}
        register={register}
        connect={connect}
        forget={forget}
        createPairing={createPairing}
        revokePairing={revokePairing}
        createRemotePairing={createRemotePairing}
        revokeRemotePairing={revokeRemotePairing}
      />,
    );
    expect(await screen.findByRole("button", { name: "连接" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "连接" }));
    await waitFor(() => expect(connect).toHaveBeenCalledWith(host.id));
    expect(register).not.toHaveBeenCalled();
    expect(createPairing).not.toHaveBeenCalled();
    await screen.findByText("Host 连接已核实");
    fireEvent.click(screen.getByRole("button", { name: "创建移动审批配对" }));
    expect(await screen.findByText("fixture-link")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "撤销移动审批配对" }));
    await waitFor(() => expect(revokePairing).toHaveBeenCalledOnce());
    await waitFor(() => expect(screen.queryByText("fixture-link")).toBeNull());
    fireEvent.click(
      screen.getByRole("button", { name: "创建远程 runtime 配对" }),
    );
    expect(await screen.findByText("remote-token")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "撤销远程 runtime 配对" }),
    );
    await waitFor(() => expect(revokeRemotePairing).toHaveBeenCalledOnce());
    await waitFor(() => expect(screen.queryByText("remote-token")).toBeNull());
  });
});
