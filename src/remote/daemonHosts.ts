import { invoke } from "@tauri-apps/api/core";
import type { RemoteHost } from "./HostRegistry";

type RpcResult<T> = { kind: string; value: T };

export async function listHosts(): Promise<RemoteHost[]> {
  const result = await invoke<RpcResult<RemoteHost[]>>("daemon_rpc", {
    method: "host/list",
    params: {},
  });
  if (result.kind !== "Hosts" || !Array.isArray(result.value)) {
    throw new Error("daemon Host 响应格式无效");
  }
  return result.value;
}

export async function registerHost(host: RemoteHost): Promise<void> {
  await invoke("daemon_rpc", { method: "host/register", params: host });
  await connectHost(host.id);
}

export async function connectHost(id: string): Promise<void> {
  await invoke("daemon_rpc", {
    method: "host/connect",
    params: { id },
  });
}

export async function forgetHost(id: string): Promise<void> {
  await invoke("daemon_rpc", { method: "host/forget", params: { id } });
}

export async function revokePairing(): Promise<void> {
  await invoke("daemon_rpc", { method: "mobile/pairingRevoke", params: {} });
}

export async function createRemotePairing(): Promise<string> {
  const result = await invoke<RpcResult<string>>("daemon_rpc", {
    method: "remote/pairingCreate",
    params: {},
  });
  if (result.kind !== "RemotePairing" || typeof result.value !== "string") {
    throw new Error("远程 runtime 配对响应格式无效");
  }
  return result.value;
}

export async function revokeRemotePairing(): Promise<void> {
  await invoke("daemon_rpc", { method: "remote/pairingRevoke", params: {} });
}
