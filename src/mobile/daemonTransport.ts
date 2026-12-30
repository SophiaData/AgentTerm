import { invoke } from "@tauri-apps/api/core";
import {
  ControlPlaneError,
  type ControlPlaneTransport,
  type MobileApproval,
  type MobileStatus,
} from "./MobileApprovalView";

type RpcResult = { kind: string; value: unknown };

class RpcRejectedError extends Error {
  constructor() {
    super("rpc-rejected");
    this.name = "RpcRejectedError";
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function isNonNegativeSafeInteger(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 0
  );
}

function isPositiveSafeInteger(value: unknown): value is number {
  return (
    typeof value === "number" && Number.isSafeInteger(value) && value > 0
  );
}

function asRpcResult(value: unknown): RpcResult {
  if (
    !isRecord(value) ||
    typeof value.kind !== "string" ||
    !("value" in value)
  ) {
    throw new ControlPlaneError("invalid-response");
  }
  return { kind: value.kind, value: value.value };
}

function parseStatus(value: unknown): MobileStatus {
  const result = asRpcResult(value);
  if (result.kind !== "MobileStatus" || !isRecord(result.value)) {
    throw new ControlPlaneError("invalid-response");
  }
  const { paired, pending_approvals, revision } = result.value;
  if (
    typeof paired !== "boolean" ||
    !isNonNegativeSafeInteger(pending_approvals) ||
    !isNonNegativeSafeInteger(revision)
  ) {
    throw new ControlPlaneError("invalid-response");
  }
  return {
    paired,
    pendingApprovals: pending_approvals,
    revision,
  };
}

function parseApproval(value: unknown): MobileApproval {
  if (!isRecord(value)) {
    throw new ControlPlaneError("invalid-response");
  }
  const { requestId, sessionId, prompt, options, revision } = value;
  if (
    !isNonEmptyString(requestId) ||
    !isNonEmptyString(sessionId) ||
    !isNonEmptyString(prompt) ||
    !Array.isArray(options) ||
    !isPositiveSafeInteger(revision)
  ) {
    throw new ControlPlaneError("invalid-response");
  }
  const parsedOptions = options.map((option) => {
    if (
      !isRecord(option) ||
      !isNonEmptyString(option.id) ||
      !isNonEmptyString(option.label)
    ) {
      throw new ControlPlaneError("invalid-response");
    }
    return { id: option.id, label: option.label };
  });
  return {
    requestId,
    sessionId,
    prompt,
    options: parsedOptions,
    revision,
  };
}

function parseApprovals(value: unknown): MobileApproval[] {
  const result = asRpcResult(value);
  if (result.kind !== "Approvals" || !Array.isArray(result.value)) {
    throw new ControlPlaneError("invalid-response");
  }
  const requestIds = new Set<string>();
  return result.value.map((approval) => {
    const parsed = parseApproval(approval);
    if (requestIds.has(parsed.requestId)) {
      throw new ControlPlaneError("invalid-response");
    }
    requestIds.add(parsed.requestId);
    return parsed;
  });
}

function matchesApprovalReceipt(
  value: unknown,
  approval: MobileApproval,
  optionId: string | null,
): boolean {
  if (
    !isRecord(value) ||
    value.kind !== "Approval" ||
    !isRecord(value.value)
  ) {
    return false;
  }
  const receipt = value.value;
  return (
    receipt.requestId === approval.requestId &&
    receipt.sessionId === approval.sessionId &&
    receipt.optionId === optionId &&
    isPositiveSafeInteger(receipt.revision)
  );
}

function failureFromRead(reason: unknown): ControlPlaneError {
  if (
    reason instanceof ControlPlaneError &&
    (reason.code === "pairing-unavailable" ||
      reason.code === "invalid-response")
  ) {
    return reason;
  }
  return new ControlPlaneError("connection-unknown");
}

export function createDaemonTransport(): ControlPlaneTransport {
  const inTauri =
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);
  let browserEndpoint = "";
  let browserToken = "";
  if (!inTauri) {
    const fragment =
      typeof window === "undefined"
        ? new URLSearchParams()
        : new URLSearchParams(window.location.hash.replace(/^#/, ""));
    const rawEndpoint = fragment.get("endpoint");
    const rawToken = fragment.get("token");
    if (!rawEndpoint || !rawToken) {
      throw new ControlPlaneError("pairing-link-invalid");
    }
    if (!/^https?:\/\/[^/]+$/.test(rawEndpoint)) {
      throw new ControlPlaneError("pairing-link-invalid");
    }
    let endpoint: URL;
    try {
      endpoint = new URL(rawEndpoint);
    } catch {
      throw new ControlPlaneError("pairing-link-invalid");
    }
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
      throw new ControlPlaneError("pairing-link-invalid");
    }
    browserEndpoint = endpoint.origin;
    browserToken = rawToken;
  }
  const rpc = async (
    method: string,
    params: Record<string, unknown> = {},
  ): Promise<unknown> => {
    if (inTauri) {
      try {
        return await invoke<unknown>("daemon_rpc", { method, params });
      } catch {
        throw new ControlPlaneError("connection-unknown");
      }
    }
    const requestId = crypto.randomUUID();
    let response: Response;
    try {
      response = await fetch(`${browserEndpoint}/rpc`, {
        method: "POST",
        redirect: "error",
        signal: AbortSignal.timeout(8000),
        headers: {
          Authorization: `Bearer ${browserToken}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: requestId,
          method,
          params,
        }),
      });
    } catch {
      throw new ControlPlaneError("connection-unknown");
    }
    if (response.status === 401) {
      throw new ControlPlaneError("pairing-unavailable");
    }
    if (!response.ok) {
      throw new ControlPlaneError("connection-unknown");
    }
    let payload: unknown;
    try {
      payload = await response.json();
    } catch {
      throw new ControlPlaneError("invalid-response");
    }
    if (
      !isRecord(payload) ||
      payload.jsonrpc !== "2.0" ||
      payload.id !== requestId
    ) {
      throw new ControlPlaneError("invalid-response");
    }
    const hasResult = "result" in payload;
    const hasError = "error" in payload;
    if (hasResult === hasError) {
      throw new ControlPlaneError("invalid-response");
    }
    if (hasError) {
      const error = payload.error;
      if (
        !isRecord(error) ||
        !isNonEmptyString(error.code) ||
        typeof error.message !== "string" ||
        typeof error.retryable !== "boolean"
      ) {
        throw new ControlPlaneError("invalid-response");
      }
      if (error.code === "PAIRING_REQUIRED") {
        throw new ControlPlaneError("pairing-unavailable");
      }
      throw new RpcRejectedError();
    }
    return payload.result;
  };
  const subscribe = (onChange: () => void) => {
    const timer = window.setInterval(onChange, 1000);
    return () => window.clearInterval(timer);
  };
  return {
    async readStatus() {
      try {
        return parseStatus(await rpc("mobile/status"));
      } catch (reason) {
        throw failureFromRead(reason);
      }
    },
    async listApprovals() {
      try {
        return parseApprovals(await rpc("acp/permissionList"));
      } catch (reason) {
        throw failureFromRead(reason);
      }
    },
    async respondApproval(approval, optionId) {
      if (
        !isNonEmptyString(approval.requestId) ||
        !isNonEmptyString(approval.sessionId) ||
        !isPositiveSafeInteger(approval.revision) ||
        (optionId !== null && !isNonEmptyString(optionId))
      ) {
        throw new ControlPlaneError("approval-not-submitted");
      }
      let result: unknown;
      try {
        result = await rpc("acp/permissionRespond", {
          sessionId: approval.sessionId,
          requestId: approval.requestId,
          optionId,
          expectedRevision: approval.revision,
        });
      } catch (reason) {
        if (
          reason instanceof ControlPlaneError &&
          reason.code === "pairing-unavailable"
        ) {
          throw reason;
        }
        if (reason instanceof RpcRejectedError) {
          throw new ControlPlaneError("approval-not-submitted");
        }
        throw new ControlPlaneError("approval-uncertain");
      }
      if (!matchesApprovalReceipt(result, approval, optionId)) {
        throw new ControlPlaneError("approval-uncertain");
      }
    },
    subscribe: inTauri ? undefined : subscribe,
  };
}
