import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import {
  EXPECTED_DAEMON_PROTOCOL_VERSION,
  REQUIRED_DAEMON_FEATURES,
  daemonCompatibilityIssues,
  type DaemonHealthSnapshot,
} from "./daemonCompatibility";
import type {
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

type Healthz = {
  status: string;
  daemonId: string;
  protocolVersion?: number;
  features?: string[];
};
type Capabilities = {
  protocolVersion: number;
  daemonId: string;
  schemaVersion: number;
  features: string[];
  maxRpcBytes: number;
  maxEventBytes: number;
  maxConnections: number;
};
type DaemonStatus = {
  connected: boolean;
  address: string;
  daemonId: string | null;
  error: string | null;
  protocolVersion: number | null;
  features: string[];
};
type RpcErrorGolden = { code: string; message: string; retryable: boolean };

describe("shared golden daemon contract", () => {
  it("pins the client compatibility constants to the golden healthz and capabilities payloads", () => {
    const healthz = golden<Healthz>("healthz.json");
    const capabilities = golden<Capabilities>("capabilities.json");
    const daemonStatus = golden<DaemonStatus>("daemon-status.json");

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
    expect(REQUIRED_DAEMON_FEATURES).toEqual([
      "bot_comms.list.runFilters",
      "bot_comms.list.worktreeScope",
      "workflow.retainedLeases",
    ]);
    expect(capabilities.schemaVersion).toBe(2);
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
    const legacy = golden<Healthz>("healthz-legacy.json");
    const legacyStatus = golden<DaemonStatus>("daemon-status-legacy.json");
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

    expect(Object.keys(run).sort()).toEqual([
      "consecutiveNonzeroExits",
      "currentLoop",
      "currentTurns",
      "decisionRepairAttempts",
      "id",
      "issueId",
      "lastDiffSha",
      "maxLoops",
      "maxTurns",
      "maxWallSecs",
      "noopDiffCount",
      "pauseReason",
      "startedAt",
      "status",
      "taskId",
      "updatedAt",
      "worktreeId",
    ]);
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

    expect(Object.keys(lease).sort()).toEqual([
      "acquiredAt",
      "childPid",
      "childStartTs",
      "daemonInstanceId",
      "expiresAt",
      "heartbeatAt",
      "issueId",
      "leaseEpoch",
      "ownerRole",
      "runId",
      "worktreeId",
    ]);
    const ownerRole: WorktreeLease["ownerRole"] = lease.ownerRole;
    expect(["CODER", "REVIEWER_SNAPSHOT", "HUMAN"]).toContain(ownerRole);
    expect(typeof lease.leaseEpoch).toBe("number");

    expect(Object.keys(snapshot).sort()).toEqual([
      "comms",
      "leases",
      "policies",
      "revision",
      "runs",
      "runsTruncated",
      "seq",
    ]);
    expect(snapshot.runs).toHaveLength(1);
    expect(snapshot.runs[0]).toEqual(run);
    expect(snapshot.leases).toHaveLength(1);
    expect(snapshot.leases?.[0]).toEqual(lease);
    expect(snapshot.runsTruncated).toBe(false);
    expect(snapshot.comms[0].runId).toBe(run.id);
    expect(snapshot.comms[0].payloadJson).toContain("golden");
  });

  it("accepts all six bot comms filters and tolerates an unknown future field", () => {
    const query = golden<BotCommsQuery>("bot-comms-query.json");
    const future = golden<BotCommsQuery & { futureFilter?: unknown }>(
      "bot-comms-query-future.json",
    );
    expect(Object.keys(query).sort()).toEqual([
      "issueId",
      "limit",
      "runId",
      "runLimit",
      "runStatus",
      "worktreeId",
    ]);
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
    const stale = golden<RpcErrorGolden>("rpc-error-stale-lease.json");
    const terminated = golden<RpcErrorGolden>(
      "rpc-error-worker-termination-failed.json",
    );
    const limited = golden<RpcErrorGolden>("rpc-error-limit-exceeded.json");
    expect(stale).toMatchObject({
      code: "ERR_STALE_LEASE",
      retryable: false,
    });
    expect(terminated).toMatchObject({
      code: "WORKER_TERMINATION_FAILED",
      retryable: true,
    });
    expect(limited).toMatchObject({
      code: "LIMIT_EXCEEDED",
      retryable: false,
    });
    for (const error of [stale, terminated, limited]) {
      expect(Object.keys(error).sort()).toEqual([
        "code",
        "message",
        "retryable",
      ]);
      expect(error.message.length).toBeGreaterThan(0);
    }
  });
});
