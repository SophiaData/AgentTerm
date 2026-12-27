import { invoke } from "@tauri-apps/api/core";
import type {
  ControlPlaneTransport,
  MobileApproval,
  MobileStatus,
} from "./MobileApprovalView";

type RpcResult<T> = { kind: string; value: T };

export function createDaemonTransport(): ControlPlaneTransport {
  const inTauri =
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);
  const fragment =
    typeof window === "undefined"
      ? new URLSearchParams()
      : new URLSearchParams(window.location.hash.replace(/^#/, ""));
  const browserEndpoint = fragment.get("endpoint");
  const browserToken = fragment.get("token");
  if (!inTauri && (!browserEndpoint || !browserToken)) {
    throw new Error("移动端配对链接缺少控制面地址或配对凭据");
  }
  if (!inTauri && !/^https?:\/\/[^/]+$/.test(browserEndpoint ?? "")) {
    throw new Error("移动端配对地址无效");
  }
  if (!inTauri) {
    const endpoint = new URL(browserEndpoint!);
    const local = ["127.0.0.1", "localhost", "[::1]"].includes(
      endpoint.hostname,
    );
    if (
      endpoint.username ||
      endpoint.password ||
      endpoint.search ||
      endpoint.hash ||
      (endpoint.protocol !== "https:" && !local)
    ) {
      throw new Error("跨设备审批需要 HTTPS 加密连接");
    }
  }
  const rpc = async (method: string, params: Record<string, unknown> = {}) => {
    if (inTauri) {
      return invoke<RpcResult<unknown>>("daemon_rpc", { method, params });
    }
    const response = await fetch(`${browserEndpoint}/rpc`, {
      method: "POST",
      redirect: "error",
      signal: AbortSignal.timeout(8000),
      headers: {
        Authorization: `Bearer ${browserToken}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: crypto.randomUUID(),
        method,
        params,
      }),
    });
    if (!response.ok)
      throw new Error(`控制面请求失败：HTTP ${response.status}`);
    const payload = (await response.json()) as {
      error?: { message?: string };
      result?: RpcResult<unknown>;
    };
    if (payload.error)
      throw new Error(payload.error.message ?? "控制面请求失败");
    if (!payload.result) throw new Error("控制面响应缺少 result");
    return payload.result;
  };
  const subscribe = (onChange: () => void) => {
    const timer = window.setInterval(onChange, 1000);
    return () => window.clearInterval(timer);
  };
  return {
    async readStatus() {
      const result = await rpc("mobile/status");
      if (result.kind !== "MobileStatus" || !result.value) {
        throw new Error("daemon 移动状态响应格式无效");
      }
      const value = result.value as {
        paired: boolean;
        pending_approvals: number;
        revision: number;
      };
      return {
        paired: value.paired,
        pendingApprovals: value.pending_approvals,
        revision: value.revision,
      } satisfies MobileStatus;
    },
    async listApprovals() {
      const result = await rpc("acp/permissionList");
      if (result.kind !== "Approvals" || !Array.isArray(result.value)) {
        throw new Error("daemon 审批响应格式无效");
      }
      return result.value as MobileApproval[];
    },
    async respondApproval(approval, optionId) {
      await rpc("acp/permissionRespond", {
        sessionId: approval.sessionId,
        requestId: approval.requestId,
        optionId,
        expectedRevision: approval.revision,
      });
    },
    subscribe: inTauri ? undefined : subscribe,
  };
}
