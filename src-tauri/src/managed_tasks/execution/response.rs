use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

use super::verdict::{CheckStatus, aggregate};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Identity {
    pub run_id: String,
    pub task_id: String,
    pub generation: u64,
    pub plan_revision: u32,
    pub plan_digest: String,
    pub candidate_digest: String,
    pub contract_revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Assertion {
    pub criterion_id: String,
    pub status: CheckStatus,
    pub observed: Value,
    pub expected: Value,
    pub evidence_refs: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Response {
    pub schema_version: u32,
    pub identity: Identity,
    pub check_id: String,
    pub assertions: Vec<Assertion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Checked {
    pub status: CheckStatus,
    pub assertions: Vec<Assertion>,
}

pub(super) fn validate(
    raw: &[u8],
    identity: &Identity,
    check_id: &str,
    criteria: &[String],
    exit_code: i32,
) -> Result<Checked, String> {
    let response: Response =
        serde_json::from_slice(raw).map_err(|e| format!("无法解析响应：{e}"))?;
    if response.schema_version != 1 {
        return Err(format!(
            "不支持的 schemaVersion：{}",
            response.schema_version
        ));
    }
    if response.identity != *identity {
        return Err("响应身份与预期委托不一致".to_string());
    }
    if response.check_id != check_id {
        return Err(format!("checkId 不匹配：{}", response.check_id));
    }
    if criteria.is_empty() {
        return Err("criteria 不能为空".to_string());
    }
    let expected: BTreeSet<&str> = criteria.iter().map(String::as_str).collect();
    if expected.len() != criteria.len() {
        return Err("criteria 存在重复项".to_string());
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for assertion in &response.assertions {
        if !seen.insert(assertion.criterion_id.as_str()) {
            return Err(format!("断言重复：{}", assertion.criterion_id));
        }
        if !expected.contains(assertion.criterion_id.as_str()) {
            return Err(format!("未知断言：{}", assertion.criterion_id));
        }
    }
    if seen.len() != expected.len() {
        return Err("断言未覆盖全部 criteria".to_string());
    }
    for assertion in &response.assertions {
        if assertion.observed.is_null() || assertion.expected.is_null() {
            return Err(format!(
                "断言 {} 的 observed/expected 不能为 null",
                assertion.criterion_id
            ));
        }
        if assertion.evidence_refs.is_empty() {
            return Err(format!("断言 {} 缺少证据引用", assertion.criterion_id));
        }
        for evidence in &assertion.evidence_refs {
            if !crate::task_acceptance::relative_path(evidence) {
                return Err(format!("证据引用非法：{evidence}"));
            }
        }
    }
    let statuses: Vec<_> = response
        .assertions
        .iter()
        .map(|assertion| assertion.status)
        .collect();
    let status = aggregate(exit_code, &statuses);
    Ok(Checked {
        status,
        assertions: response.assertions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn identity(candidate: &str) -> Identity {
        Identity {
            run_id: "run-1".into(),
            task_id: "task-1".into(),
            generation: 1,
            plan_revision: 2,
            plan_digest: "plan-digest".into(),
            candidate_digest: candidate.into(),
            contract_revision: 3,
        }
    }

    fn assertion(criterion: &str, status: CheckStatus) -> Assertion {
        Assertion {
            criterion_id: criterion.into(),
            status,
            observed: json!({ "passed": false }),
            expected: json!({ "passed": true }),
            evidence_refs: vec!["evidence/run.txt".into()],
            message: "mismatch".into(),
        }
    }

    fn raw(identity: Identity, assertions: Vec<Assertion>) -> Vec<u8> {
        serde_json::to_vec(&Response {
            schema_version: 1,
            identity,
            check_id: "check-1".into(),
            assertions,
        })
        .unwrap()
    }

    #[test]
    fn failed_assertion_with_zero_exit_is_failed_and_identity_must_match() {
        let expected = identity("candidate-a");
        let criteria = vec!["criterion-1".to_string()];
        let bytes = raw(
            expected.clone(),
            vec![assertion("criterion-1", CheckStatus::Failed)],
        );
        let checked = validate(&bytes, &expected, "check-1", &criteria, 0).unwrap();
        assert!(matches!(checked.status, CheckStatus::Failed));

        let wrong = raw(
            identity("candidate-b"),
            vec![assertion("criterion-1", CheckStatus::Failed)],
        );
        assert!(validate(&wrong, &expected, "check-1", &criteria, 0).is_err());
    }

    #[test]
    fn missing_or_duplicate_assertions_are_rejected() {
        let expected = identity("candidate-a");
        let criteria = vec!["criterion-1".to_string()];
        let missing = raw(expected.clone(), Vec::new());
        assert!(validate(&missing, &expected, "check-1", &criteria, 0).is_err());

        let duplicated = raw(
            expected.clone(),
            vec![
                assertion("criterion-1", CheckStatus::Passed),
                assertion("criterion-1", CheckStatus::Passed),
            ],
        );
        assert!(validate(&duplicated, &expected, "check-1", &criteria, 0).is_err());
    }

    #[test]
    fn misspelled_evidence_field_and_unknown_status_cannot_bypass_validation() {
        let expected = identity("candidate-a");
        let criteria = vec!["criterion-1".to_string()];
        let original = raw(
            expected.clone(),
            vec![assertion("criterion-1", CheckStatus::Passed)],
        );
        let mut value: Value = serde_json::from_slice(&original).unwrap();
        value["assertions"][0]
            .as_object_mut()
            .unwrap()
            .remove("evidenceRefs");
        value["assertions"][0]["evidenceRef"] = json!(["evidence/run.txt"]);
        assert!(
            validate(
                &serde_json::to_vec(&value).unwrap(),
                &expected,
                "check-1",
                &criteria,
                0
            )
            .is_err()
        );
        let mut value: Value = serde_json::from_slice(&original).unwrap();
        value["assertions"][0]["status"] = json!("skipped");
        assert!(
            validate(
                &serde_json::to_vec(&value).unwrap(),
                &expected,
                "check-1",
                &criteria,
                0
            )
            .is_err()
        );
    }
}
