//! Daemon-side golden contract check: the capabilities payload must be
//! exactly the shared golden fixture (same fields, same feature order, same
//! limits), so the TypeScript client contract test reads the same bytes.
//! The HTTP `/healthz` vs `capabilities` agreement is additionally asserted
//! against a real subprocess in `daemon_process_e2e.rs`.

use agentterm_core::model::Capabilities;
use serde_json::Value;

const CAPABILITIES: &str = include_str!("../../../contracts/golden/capabilities.json");

#[test]
fn daemon_capabilities_match_the_shared_golden_fixture() {
    let capabilities = agenttermd::rpc::capabilities("daemon-golden".to_string());
    let expected: Capabilities = serde_json::from_str(CAPABILITIES).unwrap();
    assert_eq!(capabilities, expected);
    assert_eq!(
        serde_json::to_value(&capabilities).unwrap(),
        serde_json::from_str::<Value>(CAPABILITIES).unwrap()
    );
}
