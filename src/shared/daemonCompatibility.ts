/**
 * The daemon's `/healthz` response, as forwarded by Tauri `daemon_status`.
 * Older daemons only report `status`/`daemonId`, so the version fields are
 * optional. The desktop shell must degrade gracefully (and say so) instead of
 * silently sending read filters the daemon does not implement.
 */
export type DaemonHealthSnapshot = {
  connected?: boolean;
  daemonId?: string | null;
  protocolVersion?: number | null;
  features?: readonly string[] | null;
};

/**
 * The full Tauri `daemon_status` IPC payload (see src-tauri/src/daemon_client.rs
 * `DaemonStatus`): the compatibility subset plus the connection address and
 * error. `DaemonHealthSnapshot` stays the minimal shape the banner needs so an
 * older or partial payload still type-checks.
 */
export type DaemonStatus = {
  connected: boolean;
  address: string;
  daemonId: string | null;
  error: string | null;
  protocolVersion: number | null;
  features: string[];
};

/** `GET /healthz` body as written by the daemon (legacy daemons omit version fields). */
export type DaemonHealthz = {
  status: string;
  daemonId: string;
  protocolVersion?: number;
  features?: string[];
};

/** Value of the daemon's `capabilities` RPC. */
export type DaemonCapabilities = {
  protocolVersion: number;
  daemonId: string;
  schemaVersion: number;
  features: string[];
  maxRpcBytes: number;
  maxEventBytes: number;
  maxConnections: number;
};

/** JSON-RPC error envelope (`protocol::RpcError`). */
export type DaemonRpcError = {
  code: string;
  message: string;
  retryable: boolean;
};

/**
 * Error codes shared with `agentterm_core::protocol` / `agenttermd` RPC
 * responses. `ERR_STALE_LEASE` is the code `workflow.pause` checks before its
 * expired-lease retry; clients that surface a failed pause should not guess.
 */
export const ERR_STALE_LEASE = "ERR_STALE_LEASE";
export const WORKER_TERMINATION_FAILED = "WORKER_TERMINATION_FAILED";
export const LIMIT_EXCEEDED = "LIMIT_EXCEEDED";

export const EXPECTED_DAEMON_PROTOCOL_VERSION = 1;

/**
 * Behaviour-level features this client relies on. They are advertised in the
 * `capabilities` RPC and in `/healthz` (see agentterm_core::protocol).
 */
export const REQUIRED_DAEMON_FEATURES = [
  "mobile/status",
  "bot_comms.list.runFilters",
  "bot_comms.list.worktreeScope",
  "workflow.retainedLeases",
] as const;

export function sameCompatibilityIssues(
  left: readonly string[],
  right: readonly string[],
): boolean {
  return (
    left.length === right.length &&
    left.every((value, index) => value === right[index])
  );
}

export function daemonCompatibilityIssues(
  health: DaemonHealthSnapshot | null | undefined,
): string[] {
  // No usable report, or the daemon is offline: the existing offline banner
  // owns that state, so do not claim a version mismatch we cannot know.
  if (!health || health.connected !== true) return [];
  const issues: string[] = [];
  const version = health.protocolVersion;
  if (typeof version !== "number") {
    issues.push(
      `当前 agenttermd 未上报协议版本（客户端要求 ${EXPECTED_DAEMON_PROTOCOL_VERSION}），可能早于本客户端；请升级并重启 agenttermd。`,
    );
  } else if (version !== EXPECTED_DAEMON_PROTOCOL_VERSION) {
    issues.push(
      `agenttermd 协议版本 ${version} 与客户端要求 ${EXPECTED_DAEMON_PROTOCOL_VERSION} 不一致；请升级或回退到相互匹配的版本。`,
    );
  }
  const features = Array.isArray(health.features) ? health.features : [];
  const missing = REQUIRED_DAEMON_FEATURES.filter(
    (name) => !features.includes(name),
  );
  if (missing.length > 0) {
    issues.push(
      `当前 agenttermd 未声明能力：${missing.join("、")}；工作流运行筛选与保留租约恢复可能不可用，请升级并重启 agenttermd。`,
    );
  }
  return issues;
}
