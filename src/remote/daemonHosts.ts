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
  await invoke("daemon_rpc", {
    method: "host/connect",
    params: { id: host.id },
  });
}
