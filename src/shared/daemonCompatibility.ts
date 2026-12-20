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

export const EXPECTED_DAEMON_PROTOCOL_VERSION = 1;

/**
 * Behaviour-level features this client relies on. They are advertised in the
 * `capabilities` RPC and in `/healthz` (see agentterm_core::protocol).
 */
export const REQUIRED_DAEMON_FEATURES = [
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
