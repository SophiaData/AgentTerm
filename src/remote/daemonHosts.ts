import { invoke } from "@tauri-apps/api/core";
import type { RemoteHost } from "./HostRegistry";

type RpcResult<T> = { kind: string; value: T };

export type RemoteTask = {
  taskId: string;
  worktreeId: string;
  baseSha: string;
  runId: string;
  status: string;
};

export type RemotePreview = {
  task: RemoteTask;
  dispatch: {
    initialInstruction?: string;
    verificationArgv: string[];
    coderCli: string | null;
    reviewerCli: string | null;
    budgets: Record<string, number>;
  };
};

export async function previewTask(): Promise<RemotePreview> {
  const reply = await invoke<RpcResult<RemotePreview>>("daemon_rpc", {
    method: "remote/preview",
    params: {},
  });
  if (reply.kind !== "RemotePreview" || !reply.value?.task?.runId) {
    throw new Error("无法核实队首任务");
  }
  return reply.value;
}

export async function remoteTask(
  method: "remote/authorize" | "host/taskStatus" | "host/taskStart",
  params: Record<string, string>,
): Promise<RemoteTask> {
  const reply = await invoke<RpcResult<RemoteTask>>("daemon_rpc", {
    method,
    params,
  });
  const task = reply.value;
  if (
    reply.kind !== "RemoteTask" ||
    !task ||
    !task.taskId ||
    !task.worktreeId ||
    !task.baseSha ||
    !task.runId ||
    !task.status
  ) {
    throw new Error("无法确认远程任务状态");
  }
  return task;
}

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
