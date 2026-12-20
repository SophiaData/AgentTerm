//! Shared golden JSON fixtures (`contracts/golden/*.json`) are the wire
//! contract between the Rust daemon/core and the TypeScript client. These
//! tests pin the Rust side to those exact files: every fixture must
//! deserialize into the real type without loss, reserialize to the identical
//! JSON, and the protocol constants must match what the fixtures advertise.
//! The TypeScript side reads the same files in
//! `src/shared/daemonGoldenContract.test.ts`.

use agentterm_core::automation::{
    BotCommDeliveryStatus, BotCommEdgeType, BotCommsQuery, BotCommsSnapshot, LeaseOwnerRole,
    WorkflowRun, WorkflowRunStatus, WorktreeLease,
};
use agentterm_core::model::Capabilities;
use agentterm_core::protocol::{self, RpcError};
use serde_json::Value;

const CAPABILITIES: &str = include_str!("../../../contracts/golden/capabilities.json");
const HEALTHZ: &str = include_str!("../../../contracts/golden/healthz.json");
const HEALTHZ_LEGACY: &str = include_str!("../../../contracts/golden/healthz-legacy.json");
const BOT_COMMS_QUERY: &str = include_str!("../../../contracts/golden/bot-comms-query.json");
const BOT_COMMS_QUERY_FUTURE: &str =
    include_str!("../../../contracts/golden/bot-comms-query-future.json");
const BOT_COMMS_SNAPSHOT: &str = include_str!("../../../contracts/golden/bot-comms-snapshot.json");
const WORKFLOW_RUN: &str = include_str!("../../../contracts/golden/workflow-run.json");
const WORKTREE_LEASE: &str = include_str!("../../../contracts/golden/worktree-lease.json");
const RPC_ERROR_STALE_LEASE: &str =
    include_str!("../../../contracts/golden/rpc-error-stale-lease.json");
const RPC_ERROR_WORKER_TERMINATION_FAILED: &str =
    include_str!("../../../contracts/golden/rpc-error-worker-termination-failed.json");
const RPC_ERROR_LIMIT_EXCEEDED: &str =
    include_str!("../../../contracts/golden/rpc-error-limit-exceeded.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("golden fixture is valid JSON")
}

#[test]
fn capabilities_golden_matches_the_protocol_constants_and_round_trips() {
    let golden = json(CAPABILITIES);
    let capabilities: Capabilities =
        serde_json::from_str(CAPABILITIES).expect("capabilities golden parses");
    assert_eq!(capabilities.protocol_version, protocol::PROTOCOL_VERSION);
    assert_eq!(capabilities.daemon_id, "daemon-golden");
    assert_eq!(capabilities.schema_version, 2);
    for feature in [
        protocol::FEATURE_BOT_COMMS_RUN_FILTERS,
        protocol::FEATURE_BOT_COMMS_WORKTREE_SCOPE,
        protocol::FEATURE_WORKFLOW_RETAINED_LEASES,
    ] {
        assert!(
            capabilities.features.iter().any(|item| item == feature),
            "capabilities golden must advertise {feature}"
        );
    }
    assert_eq!(serde_json::to_value(&capabilities).unwrap(), golden);
}

#[test]
fn healthz_golden_matches_the_protocol_constants_and_legacy_shape_is_tolerated() {
    let capabilities = json(CAPABILITIES);
    let healthz = json(HEALTHZ);
    assert_eq!(healthz["status"], "ok");
    assert_eq!(healthz["daemonId"], "daemon-golden");
    assert_eq!(healthz["protocolVersion"], protocol::PROTOCOL_VERSION);
    let features = healthz["features"].as_array().expect("features array");
    for feature in [
        protocol::FEATURE_BOT_COMMS_RUN_FILTERS,
        protocol::FEATURE_BOT_COMMS_WORKTREE_SCOPE,
        protocol::FEATURE_WORKFLOW_RETAINED_LEASES,
    ] {
        assert!(
            features.iter().any(|item| item.as_str() == Some(feature)),
            "healthz golden must advertise {feature}"
        );
    }
    assert_eq!(
        healthz["features"], capabilities["features"],
        "healthz and capabilities must advertise the same feature list"
    );

    let legacy = json(HEALTHZ_LEGACY);
    assert_eq!(legacy["status"], "ok");
    assert_eq!(legacy["daemonId"], "daemon-golden");
    assert!(
        legacy.get("protocolVersion").is_none(),
        "legacy healthz must omit protocolVersion"
    );
    assert!(
        legacy.get("features").is_none(),
        "legacy healthz must omit features"
    );
}

#[test]
fn bot_comms_query_golden_covers_all_six_filters_and_tolerates_unknown_fields() {
    let query: BotCommsQuery = serde_json::from_str(BOT_COMMS_QUERY).expect("query golden parses");
    assert_eq!(query.run_id.as_deref(), Some("run-golden"));
    assert_eq!(query.issue_id.as_deref(), Some("issue-golden"));
    assert_eq!(query.limit, Some(50));
    assert_eq!(query.run_status, Some(WorkflowRunStatus::Paused));
    assert_eq!(query.run_limit, Some(20));
    assert_eq!(query.worktree_id.as_deref(), Some("worktree-golden"));
    let query_golden = json(BOT_COMMS_QUERY);
    assert_eq!(
        query_golden.as_object().expect("query object").len(),
        6,
        "the golden query must carry exactly the six optional filters"
    );
    assert_eq!(serde_json::to_value(&query).unwrap(), query_golden);

    let future: BotCommsQuery = serde_json::from_str(BOT_COMMS_QUERY_FUTURE)
        .expect("unknown query fields must stay forward compatible");
    assert_eq!(
        future, query,
        "known filters must survive the unknown future fields"
    );
    assert!(json(BOT_COMMS_QUERY_FUTURE).get("futureFilter").is_some());
    assert_eq!(
        serde_json::to_value(&future).unwrap(),
        query_golden,
        "unknown fields are ignored, not echoed back"
    );
}

#[test]
fn bot_comms_snapshot_golden_round_trips_runs_leases_and_truncation_flag() {
    let golden = json(BOT_COMMS_SNAPSHOT);
    let snapshot: BotCommsSnapshot =
        serde_json::from_str(BOT_COMMS_SNAPSHOT).expect("snapshot golden parses");
    assert_eq!(snapshot.revision, 42);
    assert_eq!(snapshot.seq, 7);
    assert!(!snapshot.runs_truncated);
    assert_eq!(snapshot.comms.len(), 1);
    assert_eq!(snapshot.comms[0].edge_type, BotCommEdgeType::Handoff);
    assert_eq!(
        snapshot.comms[0].delivery_status,
        BotCommDeliveryStatus::Delivered
    );
    assert_eq!(snapshot.comms[0].delivered_at, Some(1700000002000));
    assert_eq!(snapshot.policies.len(), 1);
    assert!(snapshot.policies[0].allowed);
    assert_eq!(snapshot.runs.len(), 1);
    assert_eq!(snapshot.runs[0].id, "run-golden");
    assert_eq!(snapshot.leases.len(), 1);
    assert_eq!(snapshot.leases[0].lease_epoch, 3);
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), golden);
}

#[test]
fn workflow_run_and_worktree_lease_goldens_round_trip() {
    let run: WorkflowRun = serde_json::from_str(WORKFLOW_RUN).expect("workflow run golden parses");
    assert_eq!(run.id, "run-golden");
    assert_eq!(run.status, WorkflowRunStatus::Running);
    assert_eq!(run.worktree_id.as_deref(), Some("worktree-golden"));
    assert!(run.last_diff_sha.is_none());
    assert!(run.pause_reason.is_none());
    assert_eq!(run.decision_repair_attempts, 0);
    assert_eq!(serde_json::to_value(&run).unwrap(), json(WORKFLOW_RUN));

    let lease: WorktreeLease =
        serde_json::from_str(WORKTREE_LEASE).expect("worktree lease golden parses");
    assert_eq!(lease.owner_role, LeaseOwnerRole::Coder);
    assert_eq!(lease.run_id, "run-golden");
    assert_eq!(lease.daemon_instance_id, "daemon-golden");
    assert_eq!(lease.child_pid, Some(4242));
    assert_eq!(lease.expires_at, 1700000030000);
    assert_eq!(serde_json::to_value(&lease).unwrap(), json(WORKTREE_LEASE));
}

#[test]
fn rpc_error_goldens_round_trip_and_codes_match_the_protocol_constants() {
    for (fixture, code, retryable) in [
        (RPC_ERROR_STALE_LEASE, protocol::ERR_STALE_LEASE, false),
        (
            RPC_ERROR_WORKER_TERMINATION_FAILED,
            protocol::ERR_WORKER_TERMINATION_FAILED,
            true,
        ),
        (
            RPC_ERROR_LIMIT_EXCEEDED,
            protocol::ERR_LIMIT_EXCEEDED,
            false,
        ),
    ] {
        let error: RpcError = serde_json::from_str(fixture).expect("rpc error golden parses");
        assert_eq!(error.code, code);
        assert_eq!(error.retryable, retryable);
        assert!(!error.message.is_empty());
        assert_eq!(serde_json::to_value(&error).unwrap(), json(fixture));
    }
    // The fixture codes themselves equal the shared protocol constants, so a
    // constant rename without a fixture update fails both sides.
    let stale: RpcError = serde_json::from_str(RPC_ERROR_STALE_LEASE).unwrap();
    assert_eq!(stale.code, protocol::ERR_STALE_LEASE);
    let terminated: RpcError = serde_json::from_str(RPC_ERROR_WORKER_TERMINATION_FAILED).unwrap();
    assert_eq!(terminated.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    let limited: RpcError = serde_json::from_str(RPC_ERROR_LIMIT_EXCEEDED).unwrap();
    assert_eq!(limited.code, protocol::ERR_LIMIT_EXCEEDED);
}
