import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  ERR_STALE_LEASE,
  EXPECTED_DAEMON_PROTOCOL_VERSION,
  LIMIT_EXCEEDED,
  REQUIRED_DAEMON_FEATURES,
  WORKER_TERMINATION_FAILED,
  daemonCompatibilityIssues,
  type DaemonCapabilities,
  type DaemonHealthSnapshot,
  type DaemonHealthz,
  type DaemonRpcError,
  type DaemonStatus,
} from "./daemonCompatibility";
import type {
  BotComm,
  BotCommPolicy,
  BotCommsQuery,
  BotCommsSnapshot,
  WorkflowRun,
  WorktreeLease,
} from "../board/botCommsTypes";

// One copy of the wire contract lives in contracts/golden/*.json and is read
// by both the Rust golden tests (crates/*/tests/golden_contracts.rs) and this
// TypeScript test, so the two sides cannot drift silently.
function goldenText(name: string): string {
  return readFileSync(
    fileURLToPath(new URL(`../../contracts/golden/${name}`, import.meta.url)),
    "utf8",
  );
}
function golden<T>(name: string): T {
  return JSON.parse(goldenText(name)) as T;
}

// Every expected key table below is typed against the production type it
// guards. Adding or removing a field on that type fails typecheck here until
// the runtime key assertion (and the shared golden fixture) is updated too.
const HEALTHZ_KEYS: Record<keyof DaemonHealthz, true> = {
  status: true,
  daemonId: true,
  protocolVersion: true,
  features: true,
};
const LEGACY_HEALTHZ_KEYS: Partial<Record<keyof DaemonHealthz, true>> = {
  status: true,
  daemonId: true,
};
const CAPABILITIES_KEYS: Record<keyof DaemonCapabilities, true> = {
  protocolVersion: true,
  daemonId: true,
  schemaVersion: true,
  features: true,
  maxRpcBytes: true,
  maxEventBytes: true,
  maxConnections: true,
};
const DAEMON_STATUS_KEYS: Record<keyof DaemonStatus, true> = {
  connected: true,
  address: true,
  daemonId: true,
  error: true,
  protocolVersion: true,
  features: true,
};
const RPC_ERROR_KEYS: Record<keyof DaemonRpcError, true> = {
  code: true,
  message: true,
  retryable: true,
};
const WORKFLOW_RUN_KEYS: Record<keyof WorkflowRun, true> = {
  id: true,
  issueId: true,
  taskId: true,
  worktreeId: true,
  status: true,
  currentLoop: true,
  maxLoops: true,
  currentTurns: true,
  maxTurns: true,
  maxWallSecs: true,
  startedAt: true,
  updatedAt: true,
  lastDiffSha: true,
  pauseReason: true,
  consecutiveNonzeroExits: true,
  noopDiffCount: true,
  decisionRepairAttempts: true,
};
const WORKTREE_LEASE_KEYS: Record<keyof WorktreeLease, true> = {
  worktreeId: true,
  issueId: true,
  runId: true,
  leaseEpoch: true,
  ownerRole: true,
  daemonInstanceId: true,
  childPid: true,
  childStartTs: true,
  acquiredAt: true,
  heartbeatAt: true,
  expiresAt: true,
};
const BOT_COMMS_SNAPSHOT_KEYS: Record<keyof BotCommsSnapshot, true> = {
  revision: true,
  seq: true,
  comms: true,
  policies: true,
  runs: true,
  runUsage: true,
  runsTruncated: true,
  leases: true,
};
const BOT_COMM_KEYS: Record<keyof BotComm, true> = {
  commId: true,
  runId: true,
  issueId: true,
  fromActor: true,
  toActor: true,
  edgeType: true,
  loopIndex: true,
  deliveryStatus: true,
  idempotencyKey: true,
  payloadJson: true,
  createdAt: true,
  deliveredAt: true,
};
const BOT_COMM_POLICY_KEYS: Record<keyof BotCommPolicy, true> = {
  fromRole: true,
  toRole: true,
  edgeType: true,
  allowed: true,
  updatedAt: true,
};
const BOT_COMMS_QUERY_KEYS: Record<keyof BotCommsQuery, true> = {
  runId: true,
  issueId: true,
  limit: true,
  runStatus: true,
  runLimit: true,
  worktreeId: true,
};

function expectGoldenKeys(value: object, keys: object): void {
  expect(Object.keys(value).sort()).toEqual(Object.keys(keys).sort());
}

describe("shared golden daemon contract", () => {
  it("pins the client compatibility constants to the golden healthz and capabilities payloads", () => {
    const healthz = golden<DaemonHealthz>("healthz.json");
    const capabilities = golden<DaemonCapabilities>("capabilities.json");
    const daemonStatus = golden<DaemonStatus>("daemon-status.json");

    expectGoldenKeys(healthz, HEALTHZ_KEYS);
    expectGoldenKeys(capabilities, CAPABILITIES_KEYS);
    expectGoldenKeys(daemonStatus, DAEMON_STATUS_KEYS);

    expect(healthz.protocolVersion).toBe(EXPECTED_DAEMON_PROTOCOL_VERSION);
    expect(capabilities.protocolVersion).toBe(EXPECTED_DAEMON_PROTOCOL_VERSION);
    expect(daemonStatus.protocolVersion).toBe(EXPECTED_DAEMON_PROTOCOL_VERSION);
    expect(healthz.features).toEqual(capabilities.features);
    expect(daemonStatus.features).toEqual(capabilities.features);
    for (const feature of REQUIRED_DAEMON_FEATURES) {
      expect(healthz.features).toContain(feature);
      expect(capabilities.features).toContain(feature);
      expect(daemonStatus.features).toContain(feature);
    }
    expect(capabilities.features).toContain("mobile/status");
    expect(REQUIRED_DAEMON_FEATURES).toEqual([
      "bot_comms.list.runFilters",
      "bot_comms.list.worktreeScope",
      "workflow.retainedLeases",
    ]);
    expect(capabilities.schemaVersion).toBe(6);
    expect(capabilities.features).toContain("board/taskImport");
    expect(capabilities.features).toContain("board/taskAssignment");
    expect(capabilities.features).toContain("workflow.parallel_dispatch");
    expect(capabilities.maxRpcBytes).toBe(256 * 1024);
    expect(capabilities.maxEventBytes).toBe(256 * 1024);
    expect(capabilities.maxConnections).toBe(16);
    expect(daemonStatus.connected).toBe(true);
    expect(daemonStatus.error).toBeNull();

    const currentHealth: DaemonHealthSnapshot = {
      connected: daemonStatus.connected,
      daemonId: daemonStatus.daemonId,
      protocolVersion: daemonStatus.protocolVersion,
      features: daemonStatus.features,
    };
    expect(daemonCompatibilityIssues(currentHealth)).toEqual([]);
  });

  it("keeps the legacy healthz shape compatible and explains what it is missing", () => {
    const legacy = golden<DaemonHealthz>("healthz-legacy.json");
    const legacyStatus = golden<DaemonStatus>("daemon-status-legacy.json");
    expectGoldenKeys(legacy, LEGACY_HEALTHZ_KEYS);
    expectGoldenKeys(legacyStatus, DAEMON_STATUS_KEYS);
    expect(legacy.protocolVersion).toBeUndefined();
    expect(legacy.features).toBeUndefined();
    expect(legacyStatus.protocolVersion).toBeNull();
    expect(legacyStatus.features).toEqual([]);

    const legacyHealth: DaemonHealthSnapshot = {
      connected: legacyStatus.connected,
      daemonId: legacy.daemonId,
      protocolVersion: legacyStatus.protocolVersion,
      features: legacyStatus.features,
    };
    const issues = daemonCompatibilityIssues(legacyHealth);
    expect(issues).toHaveLength(2);
    expect(issues[0]).toContain("未上报协议版本");
    expect(issues[1]).toContain("未声明能力");
    for (const feature of REQUIRED_DAEMON_FEATURES) {
      expect(issues[1]).toContain(feature);
    }
    // An offline snapshot is handled by the connection banner, never a version issue.
    expect(
      daemonCompatibilityIssues({ ...legacyHealth, connected: false }),
    ).toEqual([]);
    // A different protocol version is reported as a mismatch, not as missing.
    const mismatched = daemonCompatibilityIssues({
      connected: true,
      protocolVersion: EXPECTED_DAEMON_PROTOCOL_VERSION + 1,
      features: [...REQUIRED_DAEMON_FEATURES],
    });
    expect(mismatched).toHaveLength(1);
    expect(mismatched[0]).toContain("不一致");
  });

  it("aligns the workflow run, lease and bot comms snapshot types with the golden payloads", () => {
    const run = golden<WorkflowRun>("workflow-run.json");
    const lease = golden<WorktreeLease>("worktree-lease.json");
    const snapshot = golden<BotCommsSnapshot>("bot-comms-snapshot.json");

    expectGoldenKeys(run, WORKFLOW_RUN_KEYS);
    const status: WorkflowRun["status"] = run.status;
    expect([
      "QUEUED",
      "RUNNING",
      "WAITING_APPROVAL",
      "PAUSED",
      "INTERRUPTED",
      "DONE",
      "FAILED",
    ]).toContain(status);
    expect(run.lastDiffSha).toBeNull();
    expect(run.pauseReason).toBeNull();

    expectGoldenKeys(lease, WORKTREE_LEASE_KEYS);
    const ownerRole: WorktreeLease["ownerRole"] = lease.ownerRole;
    expect(["CODER", "REVIEWER_SNAPSHOT", "HUMAN"]).toContain(ownerRole);
    expect(typeof lease.leaseEpoch).toBe("number");

    expectGoldenKeys(snapshot, BOT_COMMS_SNAPSHOT_KEYS);
    expect(snapshot.runs).toHaveLength(1);
    expect(snapshot.runs[0]).toEqual(run);
    expect(snapshot.leases).toHaveLength(1);
    expect(snapshot.leases?.[0]).toEqual(lease);
    expect(snapshot.runsTruncated).toBe(false);
    expect(snapshot.runUsage?.[0]).toMatchObject({
      runId: run.id,
      inputTokens: 100,
      reportedAttempts: 1,
      missingAttempts: 1,
    });
    expect(snapshot.comms).toHaveLength(1);
    expectGoldenKeys(snapshot.comms[0], BOT_COMM_KEYS);
    expect(snapshot.comms[0].runId).toBe(run.id);
    expect(snapshot.comms[0].payloadJson).toContain("golden");
    expect(snapshot.policies).toHaveLength(1);
    expectGoldenKeys(snapshot.policies[0], BOT_COMM_POLICY_KEYS);
    expect(snapshot.policies[0].fromRole).toBe(lease.ownerRole);
    expect(snapshot.policies[0].allowed).toBe(true);
  });

  it("accepts all six bot comms filters and tolerates an unknown future field", () => {
    const query = golden<BotCommsQuery>("bot-comms-query.json");
    const future = golden<BotCommsQuery & { futureFilter?: unknown }>(
      "bot-comms-query-future.json",
    );
    expectGoldenKeys(query, BOT_COMMS_QUERY_KEYS);
    expect(query.runId).toBe("run-golden");
    expect(query.issueId).toBe("issue-golden");
    expect(query.limit).toBe(50);
    expect(query.runStatus).toBe("PAUSED");
    expect(query.runLimit).toBe(20);
    expect(query.worktreeId).toBe("worktree-golden");
    expect(future.futureFilter).toEqual({
      sort: "updatedAt",
      includeArchived: true,
    });
    const known = Object.fromEntries(
      Object.entries(future).filter(([key]) => key !== "futureFilter"),
    );
    expect(known).toEqual(query);
  });

  it("keeps the golden rpc error envelopes shaped as code/message/retryable", () => {
    const stale = golden<DaemonRpcError>("rpc-error-stale-lease.json");
    const terminated = golden<DaemonRpcError>(
      "rpc-error-worker-termination-failed.json",
    );
    const limited = golden<DaemonRpcError>("rpc-error-limit-exceeded.json");
    expect(stale).toMatchObject({
      code: ERR_STALE_LEASE,
      retryable: false,
    });
    expect(terminated).toMatchObject({
      code: WORKER_TERMINATION_FAILED,
      retryable: true,
    });
    expect(limited).toMatchObject({
      code: LIMIT_EXCEEDED,
      retryable: false,
    });
    for (const error of [stale, terminated, limited]) {
      expectGoldenKeys(error, RPC_ERROR_KEYS);
      expect(error.message.length).toBeGreaterThan(0);
    }
  });
});
