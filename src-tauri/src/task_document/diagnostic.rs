//! Native provenance for read-only query evidence and bounded diagnostic report delivery.

use super::{
    Artifact, DiagnosticReportRecord, Document, DocumentStore, FILE_LIMIT,
    ReadonlyQueryEvidenceOrigin, ReadonlyQueryEvidenceRegistration, ReadonlyQueryRefreshCheck,
    TaskSourceIdentity, append_or_compact, artifact_bytes, hash, io_error, read, regular,
    safe_relative, text, validate_document, validate_roots,
};
use crate::data_mcp::{
    EVIDENCE_PREFIX, QueryEvidence, evidence_json, evidence_markdown, parse_query_evidence,
    parse_refreshable_query_evidence,
};
use crate::journal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;

const MAX_REPORT_EVIDENCE: usize = 16;
const MAX_CONCLUSION_BYTES: usize = 4096;
const MAX_LIST_ITEMS: usize = 16;
const MAX_LIST_ITEM_BYTES: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticReportInput {
    pub evidence_artifact_ids: Vec<String>,
    pub conclusion: String,
    pub limitations: Vec<String>,
    pub pending_items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticSourceIdentityView {
    pub board_task_id: String,
    pub source_system: String,
    pub source_organization_id: String,
    pub source_project_id: String,
    pub source_task_id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticArtifactView {
    pub artifact_id: String,
    pub relative_path: String,
    pub sha256: String,
    pub bytes: u64,
    pub version: u64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEvidenceClue {
    pub evidence_artifact_id: String,
    pub relative_path: String,
    pub version: u64,
    pub sha256: String,
    pub status: String,
    pub total_rows: Option<u64>,
    pub total_chars: Option<u64>,
    pub result_sha256: Option<String>,
    pub error: Option<String>,
    pub source_verified: bool,
    pub source_origin: Option<ReadonlyQueryEvidenceOrigin>,
    pub parent_artifact_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEvidenceGroup {
    pub queried_at: String,
    pub engine: String,
    pub scope: String,
    pub sql_sha256: String,
    pub job_code: String,
    pub status: String,
    pub verified: bool,
    pub source_verified: bool,
    pub total_rows: Option<u64>,
    pub total_chars: Option<u64>,
    pub result_sha256: Option<String>,
    pub error: Option<String>,
    pub clues: Vec<DiagnosticEvidenceClue>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticReportView {
    pub task_id: String,
    pub generation: u64,
    pub project_id: String,
    pub goal: String,
    pub scope: String,
    pub output_dir: String,
    pub source: Option<DiagnosticSourceIdentityView>,
    pub report_artifact: DiagnosticArtifactView,
    pub conclusion: String,
    pub limitations: Vec<String>,
    pub pending_items: Vec<String>,
    pub pending_review: bool,
    pub evidence_groups: Vec<DiagnosticEvidenceGroup>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReviewerDiagnosticReport {
    pub report_index: usize,
    pub artifact: DiagnosticArtifactView,
    pub conclusion: String,
    pub limitations: Vec<String>,
    pub pending_items: Vec<String>,
    pub pending_review: bool,
    pub evidence_groups: Vec<DiagnosticEvidenceGroup>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReviewerDiagnosticInput {
    pub required: bool,
    pub reports: Vec<ReviewerDiagnosticReport>,
    pub blockers: Vec<String>,
}

#[derive(Clone)]
struct QueryEvidenceFact {
    artifact_id: String,
    relative_path: String,
    artifact_order: usize,
    registration: Option<ReadonlyQueryEvidenceRegistration>,
    native_root_artifact_id: Option<String>,
    refresh_parent_artifact_ids: Vec<String>,
    evidence: QueryEvidence,
}

#[derive(Clone)]
struct QueryEvidenceIssue {
    artifact_id: String,
    relative_path: String,
    artifact_order: usize,
    job_code: Option<String>,
    scope: Option<String>,
    sql_sha256: Option<String>,
    status: Option<String>,
    native: bool,
    native_root_artifact_id: Option<String>,
    reason: String,
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn canonical_query_evidence_path(relative_path: &str) -> bool {
    relative_path
        .strip_prefix(EVIDENCE_PREFIX)
        .and_then(|value| value.strip_suffix(".json"))
        .is_some_and(valid_sha256)
}

pub(crate) fn document_involves_diagnostics(document: &Document) -> bool {
    !document.diagnostic_reports.is_empty()
        || !document.readonly_query_evidence.is_empty()
        || !document.readonly_query_refresh_checks.is_empty()
        || document
            .artifacts
            .iter()
            .any(|artifact| canonical_query_evidence_path(&artifact.relative_path))
}

fn short_sql_sha256(value: &str) -> &str {
    value.get(..12).unwrap_or(value)
}

fn diagnostic_report_view(
    document: &Document,
    record: &DiagnosticReportRecord,
) -> Result<DiagnosticReportView, String> {
    let report_artifact = document
        .artifacts
        .iter()
        .find(|artifact| artifact.id == record.artifact_id)
        .ok_or_else(|| "排障报告产物登记缺失".to_string())?;
    let groups = derive_diagnostic_evidence_groups(document, &record.evidence_artifact_ids)?;
    let expected_markdown = report_markdown(document, record, &groups);
    let actual = verify_registered_artifact(document, report_artifact)?;
    if actual != expected_markdown.as_bytes() {
        return Err("排障报告文件已变化或引用的证据已失效，请重新生成".into());
    }
    Ok(DiagnosticReportView {
        task_id: document.plan.task_id.clone(),
        generation: document.plan.generation,
        project_id: document.plan.project_id.clone(),
        goal: document.plan.goal.clone(),
        scope: document.plan.scope.clone(),
        output_dir: document.plan.output_dir.clone(),
        source: document.source.as_ref().map(source_identity_view),
        report_artifact: artifact_view(report_artifact),
        conclusion: record.conclusion.clone(),
        limitations: record.limitations.clone(),
        pending_items: record.pending_items.clone(),
        pending_review: true,
        evidence_groups: groups,
    })
}

fn receipt_text(value: &serde_json::Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .filter(|item| !item.trim().is_empty() && item.len() <= 512)
        .map(str::to_owned)
}

fn query_evidence_issue(
    artifact: &Artifact,
    artifact_order: usize,
    registration: Option<&ReadonlyQueryEvidenceRegistration>,
    native_root_artifact_id: Option<String>,
    content: Option<&str>,
    reason: String,
) -> QueryEvidenceIssue {
    let value = content.and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
    let job_code = value
        .as_ref()
        .and_then(|item| receipt_text(item, "jobCode"))
        .filter(|item| crate::data_mcp::valid_job_code(item))
        .or_else(|| registration.map(|item| item.job_code.clone()));
    QueryEvidenceIssue {
        artifact_id: artifact.id.clone(),
        relative_path: artifact.relative_path.clone(),
        artifact_order,
        job_code,
        scope: value.as_ref().and_then(|item| receipt_text(item, "scope")),
        sql_sha256: value
            .as_ref()
            .and_then(|item| receipt_text(item, "sqlSha256"))
            .map(|item| item.to_ascii_lowercase())
            .filter(|item| valid_sha256(item)),
        status: value.as_ref().and_then(|item| receipt_text(item, "status")),
        native: registration.is_some(),
        native_root_artifact_id,
        reason,
    }
}

fn load_query_evidence_facts(
    document: &Document,
) -> (Vec<QueryEvidenceFact>, Vec<QueryEvidenceIssue>) {
    let registrations: HashMap<&str, &ReadonlyQueryEvidenceRegistration> = document
        .readonly_query_evidence
        .iter()
        .map(|registration| (registration.artifact_id.as_str(), registration))
        .collect();
    let mut refresh_parents: HashMap<&str, Vec<String>> = HashMap::new();
    for check in &document.readonly_query_refresh_checks {
        refresh_parents
            .entry(check.artifact_id.as_str())
            .or_default()
            .push(check.parent_artifact_id.clone());
    }
    let mut seen = HashSet::new();
    let mut facts = Vec::new();
    let mut issues = Vec::new();
    for (artifact_order, artifact) in document.artifacts.iter().enumerate() {
        if !canonical_query_evidence_path(&artifact.relative_path)
            || !seen.insert(artifact.id.as_str())
        {
            continue;
        }
        let registration = registrations.get(artifact.id.as_str()).copied();
        let native_root_artifact_id = registration.and_then(|_| {
            native_query_root_id(&document.readonly_query_evidence, &artifact.id).map(str::to_owned)
        });
        let refresh_parent_artifact_ids = refresh_parents
            .get(artifact.id.as_str())
            .cloned()
            .unwrap_or_default();
        let bytes = match verify_registered_artifact(document, artifact) {
            Ok(bytes) => bytes,
            Err(error) => {
                issues.push(query_evidence_issue(
                    artifact,
                    artifact_order,
                    registration,
                    native_root_artifact_id,
                    None,
                    error,
                ));
                continue;
            }
        };
        let content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(_) => {
                issues.push(query_evidence_issue(
                    artifact,
                    artifact_order,
                    registration,
                    native_root_artifact_id,
                    None,
                    "查询证据不是有效 UTF-8".into(),
                ));
                continue;
            }
        };
        match parse_query_evidence(&artifact.relative_path, &content) {
            Ok(evidence) => {
                if let Some(registration) = registration
                    && registration.job_code != evidence.job_code.as_deref().unwrap_or_default()
                {
                    issues.push(query_evidence_issue(
                        artifact,
                        artifact_order,
                        Some(registration),
                        native_root_artifact_id,
                        Some(content.as_str()),
                        "原生查询来源登记与证据作业号不一致".into(),
                    ));
                    continue;
                }
                if document.readonly_query_refresh_checks.iter().any(|check| {
                    check.artifact_id == artifact.id
                        && check.job_code != evidence.job_code.as_deref().unwrap_or_default()
                }) {
                    issues.push(query_evidence_issue(
                        artifact,
                        artifact_order,
                        registration,
                        native_root_artifact_id,
                        Some(content.as_str()),
                        "受控续查关系与证据作业号不一致".into(),
                    ));
                    continue;
                }
                facts.push(QueryEvidenceFact {
                    artifact_id: artifact.id.clone(),
                    relative_path: artifact.relative_path.clone(),
                    artifact_order,
                    registration: registration.cloned(),
                    native_root_artifact_id,
                    refresh_parent_artifact_ids,
                    evidence,
                });
            }
            Err(error) => issues.push(query_evidence_issue(
                artifact,
                artifact_order,
                registration,
                native_root_artifact_id,
                Some(content.as_str()),
                format!("查询证据无法严格核实：{error}"),
            )),
        }
    }
    (facts, issues)
}

fn query_issue_blocker(
    prefix: &str,
    job_code: &str,
    sql_sha256: &str,
    issue: &str,
    action: &str,
) -> String {
    format!(
        "{prefix}查询作业 {}（SQL 摘要 {}）{issue}；{action}",
        job_code,
        short_sql_sha256(sql_sha256)
    )
}

fn is_pending_or_unknown(status: &str) -> bool {
    matches!(status, "RUNNING" | "ERROR" | "UNKNOWN")
}

fn is_confirmed_failure(status: &str) -> bool {
    matches!(status, "FAILED" | "CANCELLED" | "NOT_FOUND")
}

fn report_covers_fact(report_groups: &[DiagnosticEvidenceGroup], fact: &QueryEvidenceFact) -> bool {
    let Some(job_code) = fact.evidence.job_code.as_deref() else {
        return false;
    };
    report_groups.iter().any(|group| {
        group.verified
            && group.scope == fact.evidence.scope
            && group.sql_sha256 == fact.evidence.sql_sha256
            && group.job_code == job_code
            && group.total_rows == fact.evidence.total_rows
            && group.total_chars == fact.evidence.total_chars
            && group.result_sha256 == fact.evidence.result_sha256
            && group
                .clues
                .iter()
                .any(|clue| clue.evidence_artifact_id == fact.artifact_id)
    })
}

fn later_covered_native_success<'a>(
    facts: &[&'a QueryEvidenceFact],
    latest_groups: Option<&[DiagnosticEvidenceGroup]>,
    scope: Option<&str>,
    sql_sha256: Option<&str>,
    after_order: usize,
) -> Option<&'a QueryEvidenceFact> {
    let groups = latest_groups?;
    facts
        .iter()
        .copied()
        .filter(|fact| {
            fact.registration.is_some()
                && fact.evidence.status == "SUCCESS"
                && fact.artifact_order > after_order
                && scope.is_none_or(|value| fact.evidence.scope == value)
                && sql_sha256.is_none_or(|value| fact.evidence.sql_sha256 == value)
        })
        .filter(|fact| report_covers_fact(groups, fact))
        .max_by_key(|fact| fact.artifact_order)
}

fn covered_native_success_after(
    facts: &[&QueryEvidenceFact],
    latest_groups: Option<&[DiagnosticEvidenceGroup]>,
    scope: Option<&str>,
    sql_sha256: Option<&str>,
    after_order: usize,
) -> bool {
    later_covered_native_success(facts, latest_groups, scope, sql_sha256, after_order).is_some()
}

fn covered_success_after_issue(
    facts: &[&QueryEvidenceFact],
    latest_groups: Option<&[DiagnosticEvidenceGroup]>,
    issue: &QueryEvidenceIssue,
    require_same_sql: bool,
) -> bool {
    let Some(scope) = issue.scope.as_deref() else {
        return false;
    };
    let sql_sha256 = if require_same_sql {
        let Some(sql_sha256) = issue.sql_sha256.as_deref() else {
            return false;
        };
        Some(sql_sha256)
    } else {
        None
    };
    covered_native_success_after(
        facts,
        latest_groups,
        Some(scope),
        sql_sha256,
        issue.artifact_order,
    )
}

fn later_confirmed_same_job<'a>(
    facts: &[&'a QueryEvidenceFact],
    source_root_artifact_id: Option<&str>,
    after_artifact_id: &str,
    job_code: &str,
    after_order: usize,
    scope: Option<&str>,
    sql_sha256: Option<&str>,
) -> Option<&'a QueryEvidenceFact> {
    let mut controlled_descendants = HashSet::new();
    if source_root_artifact_id.is_none() {
        controlled_descendants.insert(after_artifact_id);
        loop {
            let previous = controlled_descendants.len();
            for fact in facts {
                if fact
                    .refresh_parent_artifact_ids
                    .iter()
                    .any(|parent| controlled_descendants.contains(parent.as_str()))
                {
                    controlled_descendants.insert(fact.artifact_id.as_str());
                }
            }
            if controlled_descendants.len() == previous {
                break;
            }
        }
    }
    facts
        .iter()
        .copied()
        .filter(|fact| {
            let confirmed = match source_root_artifact_id {
                Some(root) => fact.native_root_artifact_id.as_deref() == Some(root),
                None => controlled_descendants.contains(fact.artifact_id.as_str()),
            };
            confirmed
                && fact.evidence.job_code.as_deref() == Some(job_code)
                && fact.artifact_order > after_order
                && scope.is_none_or(|value| fact.evidence.scope == value)
                && sql_sha256.is_none_or(|value| fact.evidence.sql_sha256 == value)
        })
        .max_by_key(|fact| fact.artifact_order)
}

fn collect_query_blockers(
    facts: &[QueryEvidenceFact],
    issues: &[QueryEvidenceIssue],
    latest_groups: Option<&[DiagnosticEvidenceGroup]>,
) -> Vec<String> {
    let mut blockers = std::collections::BTreeSet::new();
    let mut ordered: Vec<&QueryEvidenceFact> = facts.iter().collect();
    ordered.sort_by_key(|fact| fact.artifact_order);
    let mut scope_groups: BTreeMap<(String, String), Vec<&QueryEvidenceFact>> = BTreeMap::new();
    for fact in &ordered {
        scope_groups
            .entry((
                fact.evidence.scope.clone(),
                fact.evidence.sql_sha256.clone(),
            ))
            .or_default()
            .push(*fact);
    }

    for ((_, sql_sha256), group) in &scope_groups {
        let native_facts: Vec<&QueryEvidenceFact> = group
            .iter()
            .copied()
            .filter(|fact| fact.registration.is_some())
            .collect();
        let unverified_facts: Vec<&QueryEvidenceFact> = group
            .iter()
            .copied()
            .filter(|fact| fact.registration.is_none())
            .collect();
        let native_successes: Vec<&QueryEvidenceFact> = native_facts
            .iter()
            .copied()
            .filter(|fact| fact.evidence.status == "SUCCESS")
            .collect();
        let latest_native_success = native_successes
            .iter()
            .copied()
            .max_by_key(|fact| fact.artifact_order);
        let latest_covered = latest_native_success.is_some_and(|fact| {
            latest_groups.is_some_and(|groups| report_covers_fact(groups, fact))
        });

        let mut jobs: BTreeMap<&str, Vec<&QueryEvidenceFact>> = BTreeMap::new();
        let mut lineages: BTreeMap<(&str, &str), Vec<&QueryEvidenceFact>> = BTreeMap::new();
        for fact in &native_facts {
            if let Some(job_code) = fact.evidence.job_code.as_deref() {
                let root = fact
                    .native_root_artifact_id
                    .as_deref()
                    .unwrap_or(fact.artifact_id.as_str());
                jobs.entry(job_code).or_default().push(*fact);
                lineages.entry((job_code, root)).or_default().push(*fact);
            } else if fact.evidence.status == "REJECTED" {
                let resolved = later_covered_native_success(
                    &ordered,
                    latest_groups,
                    Some(fact.evidence.scope.as_str()),
                    None,
                    fact.artifact_order,
                )
                .is_some();
                if !resolved {
                    blockers.insert(query_issue_blocker(
                        "原生提交前回执",
                        "无有效作业号",
                        sql_sha256,
                        "已被拒绝，尚未形成可核实查询事实",
                        "请修正查询限制后重新发起有效只读查询，并生成包含原生成功证据的新报告",
                    ));
                }
            } else if fact.evidence.status == "SUCCESS" {
                blockers.insert(query_issue_blocker(
                    "原生查询回执",
                    "无有效作业号",
                    sql_sha256,
                    "成功结果缺少有效作业号，不能作为已核实查询事实",
                    "请重新取得包含有效作业号和完整结果的原生查询证据，并生成新报告",
                ));
            } else {
                let status = fact.evidence.status.as_str();
                if is_pending_or_unknown(status) || status == "REJECTED" {
                    let resolved = later_covered_native_success(
                        &ordered,
                        latest_groups,
                        Some(fact.evidence.scope.as_str()),
                        None,
                        fact.artifact_order,
                    )
                    .is_some();
                    if !resolved {
                        blockers.insert(query_issue_blocker(
                            "原生查询回执",
                            "无有效作业号",
                            sql_sha256,
                            &format!("状态为 {}，不能作为已核实查询事实", status),
                            "请先核对原回执；确认无未决作业后，再以原生只读查询重新取证并生成新报告",
                        ));
                    }
                }
            }
        }
        for (job_code, job_facts) in &jobs {
            let Some(latest) = job_facts.last().copied() else {
                continue;
            };
            let successes: Vec<&QueryEvidenceFact> = job_facts
                .iter()
                .copied()
                .filter(|fact| fact.evidence.status == "SUCCESS")
                .collect();
            let first_result = successes.first().map(|fact| {
                (
                    fact.evidence.total_rows,
                    fact.evidence.total_chars,
                    fact.evidence.result_sha256.as_deref(),
                )
            });
            let conflicting = first_result.is_some_and(|first| {
                successes.iter().any(|fact| {
                    (
                        fact.evidence.total_rows,
                        fact.evidence.total_chars,
                        fact.evidence.result_sha256.as_deref(),
                    ) != first
                })
            });
            if conflicting && !is_pending_or_unknown(latest.evidence.status.as_str()) {
                let newest_conflict = successes
                    .iter()
                    .map(|fact| fact.artifact_order)
                    .max()
                    .unwrap_or_default();
                let replaced = native_successes
                    .iter()
                    .copied()
                    .filter(|fact| fact.artifact_order > newest_conflict)
                    .max_by_key(|fact| fact.artifact_order)
                    .is_some_and(|fact| {
                        latest_groups.is_some_and(|groups| report_covers_fact(groups, fact))
                    });
                if !replaced {
                    blockers.insert(query_issue_blocker(
                        "",
                        job_code,
                        sql_sha256,
                        "同一原生作业存在成功结果冲突",
                        "请重新执行同一查询，并以较新的原生成功证据生成新报告",
                    ));
                }
            }
        }
        for ((job_code, _), job_facts) in lineages {
            let Some(latest) = job_facts.last().copied() else {
                continue;
            };
            match latest.evidence.status.as_str() {
                "RUNNING" | "ERROR" | "UNKNOWN" => {
                    blockers.insert(query_issue_blocker(
                        "原生查询",
                        job_code,
                        sql_sha256,
                        &format!("状态为 {}，尚未获得明确终态", latest.evidence.status),
                        &format!(
                            "请按原作业号 {} 续查并生成包含同源同作业终态的新报告，不要直接发起新作业",
                            job_code
                        ),
                    ));
                }
                status if is_confirmed_failure(status) => {
                    if !covered_native_success_after(
                        &ordered,
                        latest_groups,
                        Some(latest.evidence.scope.as_str()),
                        Some(sql_sha256),
                        latest.artifact_order,
                    ) {
                        blockers.insert(query_issue_blocker(
                            "原生查询",
                            job_code,
                            sql_sha256,
                            &format!(
                                "已确认终止（{}），但缺少之后的原生成功补证",
                                latest.evidence.status
                            ),
                            "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                        ));
                    }
                }
                "REJECTED" => {
                    if !covered_native_success_after(
                        &ordered,
                        latest_groups,
                        Some(latest.evidence.scope.as_str()),
                        None,
                        latest.artifact_order,
                    ) {
                        blockers.insert(query_issue_blocker(
                            "原生提交前回执",
                            job_code,
                            sql_sha256,
                            "已被拒绝，未形成有效作业",
                            "请修正查询限制后重新发起有效只读查询，并生成包含原生成功证据的新报告",
                        ));
                    }
                }
                _ => {}
            }
        }

        if let Some(latest_success) = latest_native_success
            && !latest_covered
        {
            blockers.insert(query_issue_blocker(
                "当前有效",
                latest_success
                    .evidence
                    .job_code
                    .as_deref()
                    .unwrap_or_default(),
                sql_sha256,
                "原生成功证据尚未被最新排障报告覆盖",
                &format!(
                    "请生成包含该原生成功证据（{}）且待核实为空的新报告",
                    latest_success.relative_path
                ),
            ));
        }

        if let Some(unverified_success) = unverified_facts
            .iter()
            .copied()
            .filter(|fact| fact.evidence.status == "SUCCESS")
            .max_by_key(|fact| fact.artifact_order)
        {
            let superseded = latest_native_success.is_some_and(|native| {
                native.artifact_order > unverified_success.artifact_order
                    && latest_groups.is_some_and(|groups| report_covers_fact(groups, native))
            });
            if !superseded {
                blockers.insert(query_issue_blocker(
                    "来源尚未核实的",
                    unverified_success
                        .evidence
                        .job_code
                        .as_deref()
                        .unwrap_or_default(),
                    sql_sha256,
                    "成功证据，不能作为通过依据",
                    &format!(
                        "请用原生只读查询重新取证并生成包含已核实成功证据的新报告（{}）",
                        unverified_success.relative_path
                    ),
                ));
            }
        }
        for fact in unverified_facts
            .iter()
            .copied()
            .filter(|fact| fact.evidence.status != "SUCCESS")
        {
            let known_job = fact.evidence.job_code.as_deref();
            let status = fact.evidence.status.as_str();
            if is_pending_or_unknown(status)
                && let Some(job_code) = known_job
            {
                let terminal = later_confirmed_same_job(
                    &ordered,
                    None,
                    &fact.artifact_id,
                    job_code,
                    fact.artifact_order,
                    Some(fact.evidence.scope.as_str()),
                    Some(fact.evidence.sql_sha256.as_str()),
                );
                if let Some(terminal) = terminal {
                    match terminal.evidence.status.as_str() {
                        "SUCCESS" => {
                            if covered_native_success_after(
                                &ordered,
                                latest_groups,
                                Some(fact.evidence.scope.as_str()),
                                Some(sql_sha256.as_str()),
                                terminal.artifact_order,
                            ) {
                                continue;
                            }
                            blockers.insert(query_issue_blocker(
                                "存在来源未核实的",
                                job_code,
                                sql_sha256,
                                "查询回执，同源同作业已确认成功，但旧证据仍缺少之后的原生成功补证",
                                "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                            ));
                            continue;
                        }
                        status if is_confirmed_failure(status) => {
                            if covered_native_success_after(
                                &ordered,
                                latest_groups,
                                Some(fact.evidence.scope.as_str()),
                                Some(sql_sha256.as_str()),
                                terminal.artifact_order,
                            ) {
                                continue;
                            }
                            blockers.insert(query_issue_blocker(
                                "存在来源未核实的",
                                job_code,
                                sql_sha256,
                                &format!(
                                    "查询回执，同源同作业已确认终止（{status}），但缺少之后的原生成功补证"
                                ),
                                "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                            ));
                            continue;
                        }
                        _ => {}
                    }
                }
                blockers.insert(query_issue_blocker(
                    "存在来源未核实的",
                    job_code,
                    sql_sha256,
                    &format!("查询回执（{status}），尚无可核实的同源同作业终态"),
                    &format!(
                        "请按原作业号 {job_code} 续查或核实，取得同源同作业终态后生成新报告，不要直接发起新作业"
                    ),
                ));
                continue;
            }
            let require_same_sql = status != "REJECTED"
                && (known_job.is_some() || !fact.evidence.sql_sha256.is_empty());
            let superseded = covered_native_success_after(
                &ordered,
                latest_groups,
                Some(fact.evidence.scope.as_str()),
                require_same_sql.then_some(sql_sha256.as_str()),
                fact.artifact_order,
            );
            if !superseded {
                let action = if known_job.is_some() {
                    "该证据没有原生来源；请按原作业号续查或核实，并通过原生只读查询重新取证后生成新报告"
                } else {
                    "该证据没有原生来源和有效作业号；请先核对原回执，确认无未决作业后再用原生只读查询重新取证并生成新报告"
                };
                blockers.insert(query_issue_blocker(
                    "存在来源未核实或不完整的",
                    known_job.unwrap_or("无有效作业号"),
                    sql_sha256,
                    &format!("查询证据（{}），不能作为通过依据", fact.evidence.status),
                    action,
                ));
            }
        }
    }

    for issue in issues {
        let issue_scope = issue.scope.as_deref();
        let issue_sql = issue.sql_sha256.as_deref();
        let issue_status = issue.status.as_deref().unwrap_or("UNKNOWN");
        let known_job = issue.job_code.as_deref();

        if let Some(job_code) = known_job
            && is_pending_or_unknown(issue_status)
        {
            let terminal = later_confirmed_same_job(
                &ordered,
                issue.native_root_artifact_id.as_deref(),
                &issue.artifact_id,
                job_code,
                issue.artifact_order,
                issue_scope,
                issue_sql,
            );
            if let Some(fact) = terminal {
                match fact.evidence.status.as_str() {
                    "SUCCESS" => {
                        if issue.native {
                            if latest_groups.is_some_and(|groups| report_covers_fact(groups, fact))
                            {
                                continue;
                            }
                        } else {
                            let resolved =
                                issue_scope.zip(issue_sql).is_some_and(|(scope, sql)| {
                                    covered_native_success_after(
                                        &ordered,
                                        latest_groups,
                                        Some(scope),
                                        Some(sql),
                                        fact.artifact_order,
                                    )
                                });
                            if resolved {
                                continue;
                            }
                            blockers.insert(query_issue_blocker(
                                "来源未核实的查询回执",
                                job_code,
                                issue_sql.unwrap_or(""),
                                "同源同作业已确认成功，但仍缺少之后的原生成功补证",
                                "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                            ));
                            continue;
                        }
                        blockers.insert(query_issue_blocker(
                            "原生查询回执",
                            job_code,
                            issue_sql.unwrap_or(""),
                            "的同源同作业终态尚未被最新排障报告覆盖",
                            "请生成包含该同源同作业终态证据的新报告",
                        ));
                        continue;
                    }
                    status if is_confirmed_failure(status) => {
                        let resolved = issue_scope.zip(issue_sql).is_some_and(|(scope, sql)| {
                            covered_native_success_after(
                                &ordered,
                                latest_groups,
                                Some(scope),
                                Some(sql),
                                fact.artifact_order,
                            )
                        });
                        if resolved {
                            continue;
                        }
                        blockers.insert(query_issue_blocker(
                            if issue.native {
                                "原生查询"
                            } else {
                                "来源未核实的查询"
                            },
                            job_code,
                            issue_sql.unwrap_or(""),
                            &format!("已确认终止（{}），但缺少之后的原生成功补证", status),
                            "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                        ));
                        continue;
                    }
                    status if is_pending_or_unknown(status) => {
                        blockers.insert(query_issue_blocker(
                            if issue.native {
                                "原生查询"
                            } else {
                                "来源未核实的查询"
                            },
                            job_code,
                            issue_sql.unwrap_or(""),
                            &format!("状态为 {}，尚未获得明确终态", status),
                            &format!(
                                "请按原作业号 {} 续查并生成包含同源同作业终态的新报告，不要直接发起新作业",
                                job_code
                            ),
                        ));
                        continue;
                    }
                    _ => {}
                }
            }
            let action = if issue.native {
                format!(
                    "请按原作业号 {job_code} 续查并生成包含同源同作业终态的新报告，不要直接发起新作业"
                )
            } else {
                format!(
                    "该回执没有原生来源；请按原作业号 {job_code} 续查或核实，取得同源同作业终态后生成新报告，不要直接发起新作业"
                )
            };
            blockers.insert(query_issue_blocker(
                if issue.native {
                    "原生查询回执"
                } else {
                    "来源未核实的查询回执"
                },
                job_code,
                issue_sql.unwrap_or(""),
                &format!("状态为 {}，尚未获得明确终态", issue_status),
                &action,
            ));
            continue;
        }

        if issue.native
            && let Some(job_code) = known_job
            && is_confirmed_failure(issue_status)
        {
            if covered_success_after_issue(&ordered, latest_groups, issue, true) {
                continue;
            }
            blockers.insert(query_issue_blocker(
                "原生查询",
                job_code,
                issue_sql.unwrap_or(""),
                &format!("已确认终止（{}），但缺少之后的原生成功补证", issue_status),
                "请重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
            ));
            continue;
        }

        if issue.native && known_job.is_none() && is_confirmed_failure(issue_status) {
            if covered_success_after_issue(&ordered, latest_groups, issue, true) {
                continue;
            }
            blockers.insert(format!(
                "查询回执无法作为已核实查询事实（{}，状态 {}，无有效作业号）：{}。请核对原回执；确认无未决作业后重新执行同范围同 SQL 的原生只读查询，并生成包含后续成功证据的新报告",
                issue.relative_path, issue_status, issue.reason
            ));
            continue;
        }

        if issue.native && known_job.is_none() && issue_status == "REJECTED" {
            if covered_success_after_issue(&ordered, latest_groups, issue, false) {
                continue;
            }
            blockers.insert(format!(
                "原生提交前回执已被拒绝，未形成可核实作业（{}）：{}。请修正查询限制后重新发起有效只读查询并生成新报告",
                issue.relative_path, issue.reason
            ));
            continue;
        }

        let require_same_sql =
            known_job.is_some() || (issue_status != "REJECTED" && issue_sql.is_some());
        if covered_success_after_issue(&ordered, latest_groups, issue, require_same_sql) {
            continue;
        }
        let job_label = known_job.unwrap_or("无有效作业号");
        let action = if issue.native {
            if known_job.is_some() {
                "请按原作业号核对或续查；确认无未决作业后，再用原生只读查询重新取证并生成新报告"
            } else {
                "请先核对原回执；确认无未决作业后，再用原生只读查询重新取证并生成新报告"
            }
        } else if known_job.is_some() {
            "该回执没有原生来源；请按原作业号续查或核实，并通过原生只读查询重新取证后生成新报告"
        } else {
            "该回执没有原生来源和有效作业号；请先核对原回执，确认无未决作业后再用原生只读查询重新取证并生成新报告"
        };
        blockers.insert(format!(
            "查询回执无法作为已核实查询事实（{}，状态 {}，作业 {}）：{}{}",
            issue.relative_path, issue_status, job_label, issue.reason, action
        ));
    }
    blockers.into_iter().collect()
}

fn bounded_reviewer_blockers(mut blockers: Vec<String>) -> Vec<String> {
    const MAX_BLOCKERS: usize = 12;
    if blockers.len() > MAX_BLOCKERS {
        let remaining = blockers.len() - MAX_BLOCKERS + 1;
        blockers.truncate(MAX_BLOCKERS - 1);
        blockers.push(format!("另有 {remaining} 项查询证据问题需补证"));
    }
    blockers
}

pub(crate) fn reviewer_diagnostic_input(
    document: &Document,
) -> Result<ReviewerDiagnosticInput, String> {
    let required = document_involves_diagnostics(document);
    if !required {
        return Ok(ReviewerDiagnosticInput {
            required: false,
            reports: Vec::new(),
            blockers: Vec::new(),
        });
    }

    let mut reports = Vec::with_capacity(document.diagnostic_reports.len());
    for (report_index, record) in document.diagnostic_reports.iter().enumerate() {
        let view = diagnostic_report_view(document, record)?;
        reports.push(ReviewerDiagnosticReport {
            report_index,
            artifact: view.report_artifact,
            conclusion: view.conclusion,
            limitations: view.limitations,
            pending_items: view.pending_items,
            pending_review: view.pending_review,
            evidence_groups: view.evidence_groups,
        });
    }

    let (facts, issues) = load_query_evidence_facts(document);
    let mut blockers = std::collections::BTreeSet::new();
    if reports.is_empty() {
        blockers.insert(
            "存在查询证据但尚未生成排障报告；请先生成包含当前相关事实的排障报告".to_string(),
        );
    } else if let Some(latest) = reports.last()
        && !latest.pending_items.is_empty()
    {
        blockers.insert(format!(
            "最新排障报告仍有 {} 项待核实；请补证后生成待核实为空的新报告",
            latest.pending_items.len()
        ));
    }
    let latest_groups = reports
        .last()
        .map(|report| report.evidence_groups.as_slice());
    blockers.extend(collect_query_blockers(&facts, &issues, latest_groups));
    let blockers = bounded_reviewer_blockers(blockers.into_iter().collect());

    Ok(ReviewerDiagnosticInput {
        required: true,
        reports,
        blockers,
    })
}

fn validate_text_list(items: &[String], label: &str) -> Result<(), String> {
    if items.len() > MAX_LIST_ITEMS {
        return Err(format!("{label}最多允许{MAX_LIST_ITEMS}项"));
    }
    for item in items {
        if !text(item, MAX_LIST_ITEM_BYTES) {
            return Err(format!(
                "{label}每项必须非空、不超过{MAX_LIST_ITEM_BYTES}字节且不含禁止控制字符"
            ));
        }
    }
    Ok(())
}

fn validate_report_input(input: &DiagnosticReportInput) -> Result<(), String> {
    if input.evidence_artifact_ids.is_empty()
        || input.evidence_artifact_ids.len() > MAX_REPORT_EVIDENCE
    {
        return Err(format!("请选择1至{MAX_REPORT_EVIDENCE}条查询证据"));
    }
    let mut seen = HashSet::new();
    for artifact_id in &input.evidence_artifact_ids {
        if !valid_sha256(artifact_id) || !seen.insert(artifact_id.as_str()) {
            return Err("查询证据 ID 无效或重复".into());
        }
    }
    if !text(&input.conclusion, MAX_CONCLUSION_BYTES) {
        return Err(format!(
            "人工排查结论必须非空、不超过{MAX_CONCLUSION_BYTES}字节且不含禁止控制字符"
        ));
    }
    validate_text_list(&input.limitations, "限制")?;
    validate_text_list(&input.pending_items, "待核实事项")?;
    Ok(())
}

fn source_identity_view(source: &TaskSourceIdentity) -> DiagnosticSourceIdentityView {
    match source {
        TaskSourceIdentity::Teambition(source) => DiagnosticSourceIdentityView {
            board_task_id: source.board_task_id.clone(),
            source_system: source.source_system.clone(),
            source_organization_id: source.source_organization_id.clone(),
            source_project_id: source.source_project_id.clone(),
            source_task_id: source.source_task_id.clone(),
            title: source.title.clone(),
        },
        TaskSourceIdentity::GitHub(source) => {
            let (owner, repository) = source
                .repository
                .split_once('/')
                .unwrap_or(("", source.repository.as_str()));
            DiagnosticSourceIdentityView {
                board_task_id: format!("{}#{}", source.repository, source.issue_number),
                source_system: source.source_system.clone(),
                source_organization_id: owner.to_string(),
                source_project_id: repository.to_string(),
                source_task_id: source.issue_number.to_string(),
                title: source.title.clone(),
            }
        }
    }
}

fn artifact_view(artifact: &Artifact) -> DiagnosticArtifactView {
    DiagnosticArtifactView {
        artifact_id: artifact.id.clone(),
        relative_path: artifact.relative_path.clone(),
        sha256: artifact.sha256.clone(),
        bytes: artifact.bytes,
        version: artifact.version,
        label: artifact.label.clone(),
    }
}

fn normalized_evidence_ids(
    document: &Document,
    evidence_artifact_ids: &[String],
) -> Result<Vec<String>, String> {
    if evidence_artifact_ids.is_empty() || evidence_artifact_ids.len() > MAX_REPORT_EVIDENCE {
        return Err(format!("请选择1至{MAX_REPORT_EVIDENCE}条查询证据"));
    }
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(evidence_artifact_ids.len());
    for artifact_id in evidence_artifact_ids {
        if !valid_sha256(artifact_id) || !seen.insert(artifact_id.as_str()) {
            return Err("查询证据 ID 无效或重复".into());
        }
        if !document
            .artifacts
            .iter()
            .any(|artifact| artifact.id == *artifact_id)
        {
            return Err("查询证据不属于当前任务".into());
        }
        normalized.push(artifact_id.clone());
    }
    normalized.sort();
    Ok(normalized)
}

/// Shared factual derivation for diagnostic reports and the future independent
/// reviewer role. It verifies registered artifact versions, actual file hashes,
/// canonical JSON file names, strict fields, and merges the same query by time,
/// scope, SQL hash, and job code while keeping every verification clue.
pub fn derive_diagnostic_evidence_groups(
    document: &Document,
    evidence_artifact_ids: &[String],
) -> Result<Vec<DiagnosticEvidenceGroup>, String> {
    let normalized_ids = normalized_evidence_ids(document, evidence_artifact_ids)?;
    let selected: HashSet<&str> = normalized_ids.iter().map(String::as_str).collect();
    let registrations: HashMap<&str, &ReadonlyQueryEvidenceRegistration> = document
        .readonly_query_evidence
        .iter()
        .map(|registration| (registration.artifact_id.as_str(), registration))
        .collect();
    let mut clues = Vec::with_capacity(normalized_ids.len());
    for artifact in &document.artifacts {
        if !selected.contains(artifact.id.as_str()) {
            continue;
        }
        let expected_path = format!("agentterm-readonly-query-{}.json", artifact.sha256);
        if artifact.relative_path != expected_path {
            return Err("证据不是规范命名的只读查询 JSON 产物".into());
        }
        let (_, bytes) = artifact_bytes(&document.plan, &artifact.relative_path)?;
        if hash(&bytes) != artifact.sha256 {
            return Err("查询证据文件已变化，当前登记版本已失效".into());
        }
        let content = String::from_utf8(bytes).map_err(io_error)?;
        let evidence = parse_query_evidence(&artifact.relative_path, &content)
            .map_err(|error| format!("查询证据无效：{error}"))?;
        let registration = registrations.get(artifact.id.as_str()).copied();
        if let Some(registration) = registration
            && registration.job_code != evidence.job_code.as_deref().unwrap_or_default()
        {
            return Err("原生查询来源登记与证据作业号不一致".into());
        }
        let clue = DiagnosticEvidenceClue {
            evidence_artifact_id: artifact.id.clone(),
            relative_path: artifact.relative_path.clone(),
            version: artifact.version,
            sha256: artifact.sha256.clone(),
            status: evidence.status.clone(),
            total_rows: evidence.total_rows,
            total_chars: evidence.total_chars,
            result_sha256: evidence.result_sha256.clone(),
            error: evidence.error.clone(),
            source_verified: registration.is_some(),
            source_origin: registration.map(|item| item.origin),
            parent_artifact_id: registration.and_then(|item| item.parent_artifact_id.clone()),
        };
        clues.push((evidence, clue));
    }
    if clues.len() != normalized_ids.len() {
        return Err("查询证据不属于当前任务或登记版本不完整".into());
    }
    let mut groups: BTreeMap<(String, String, String, String), Vec<DiagnosticEvidenceClue>> =
        BTreeMap::new();
    for (evidence, clue) in clues {
        let job_code = evidence
            .job_code
            .clone()
            .ok_or_else(|| "查询证据缺少有效作业号".to_string())?;
        groups
            .entry((
                evidence.queried_at,
                evidence.scope,
                evidence.sql_sha256,
                job_code,
            ))
            .or_default()
            .push(clue);
    }
    let mut result = Vec::with_capacity(groups.len());
    for ((queried_at, scope, sql_sha256, job_code), group_clues) in groups {
        let successes: Vec<&DiagnosticEvidenceClue> = group_clues
            .iter()
            .filter(|clue| clue.status == "SUCCESS")
            .collect();
        let representative = if successes.is_empty() {
            group_clues
                .last()
                .ok_or_else(|| "查询证据分组为空".to_string())?
        } else {
            let first = successes[0];
            if successes.iter().any(|clue| {
                clue.total_rows != first.total_rows
                    || clue.total_chars != first.total_chars
                    || clue.result_sha256 != first.result_sha256
            }) {
                return Err("同一查询的成功证据字段冲突，拒绝合并".into());
            }
            successes
                .iter()
                .rev()
                .find(|clue| clue.source_verified)
                .copied()
                .unwrap_or_else(|| successes.last().copied().unwrap_or(first))
        };
        let status = representative.status.clone();
        let source_verified = representative.source_verified;
        let total_rows = representative.total_rows;
        let total_chars = representative.total_chars;
        let result_sha256 = representative.result_sha256.clone();
        let error = representative.error.clone();
        result.push(DiagnosticEvidenceGroup {
            queried_at,
            engine: "maxcompute".into(),
            scope,
            sql_sha256,
            job_code,
            verified: status == "SUCCESS" && source_verified,
            status,
            source_verified,
            total_rows,
            total_chars,
            result_sha256,
            error,
            clues: group_clues,
        });
    }
    Ok(result)
}

fn quote_block(value: &str) -> String {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .lines()
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn inline_text(value: &str) -> String {
    value.replace(['\r', '\n', '\t'], " ").trim().to_string()
}

fn push_quoted_list(output: &mut String, items: &[String], empty_text: &str) {
    if items.is_empty() {
        output.push_str(empty_text);
        output.push('\n');
        return;
    }
    for (index, item) in items.iter().enumerate() {
        output.push_str(&format!("{}. 人工记录：\n", index + 1));
        let normalized = item.replace("\r\n", "\n").replace('\r', "\n");
        for line in normalized.lines() {
            if line.is_empty() {
                output.push_str("   >\n");
            } else {
                output.push_str(&format!("   > {line}\n"));
            }
        }
    }
}

fn verification_label(group: &DiagnosticEvidenceGroup) -> &'static str {
    if group.verified {
        "已核实（原生查询来源、SUCCESS 且行数/字符数/结果哈希完整）"
    } else if group.status == "SUCCESS" {
        "未核实（缺少原生查询来源登记，可能为旧证据或手工登记）"
    } else {
        "未核实（查询尚未成功，不能描述为核实结论）"
    }
}

fn clue_source_label(clue: &DiagnosticEvidenceClue) -> &'static str {
    match (clue.source_verified, clue.source_origin) {
        (true, Some(ReadonlyQueryEvidenceOrigin::Query)) => "原生查询创建",
        (true, Some(ReadonlyQueryEvidenceOrigin::Refresh)) => "原生查询续查",
        _ => "来源未核实（旧证据或手工登记）",
    }
}

fn report_markdown(
    document: &Document,
    record: &DiagnosticReportRecord,
    groups: &[DiagnosticEvidenceGroup],
) -> String {
    let mut output = String::new();
    output.push_str("# 只读异常排查报告\n\n");
    output.push_str(&format!("- 任务 ID：`{}`\n", document.plan.task_id));
    output.push_str(&format!("- 代次：{}\n", document.plan.generation));
    output.push_str(&format!(
        "- 本地目标：{}\n",
        inline_text(&document.plan.goal)
    ));
    output.push_str(&format!(
        "- 本地工作范围：{}\n",
        inline_text(&document.plan.scope)
    ));
    output.push_str(&format!(
        "- 交付目录：{}\n",
        inline_text(&document.plan.output_dir)
    ));
    output.push_str("- 报告固定标记：待复核（人工判断与查询事实分开）\n\n");

    output.push_str("## 来源任务身份\n\n");
    if let Some(source) = &document.source {
        match source {
            TaskSourceIdentity::Teambition(source) => {
                output.push_str(&format!("- 看板任务：`{}`\n", source.board_task_id));
                output.push_str(&format!("- 来源系统：{}\n", source.source_system));
                output.push_str(&format!(
                    "- 结构化来源身份：`{}/{}/{}`\n",
                    source.source_organization_id,
                    source.source_project_id,
                    source.source_task_id
                ));
                output.push_str(&format!("- 原标题：{}\n", inline_text(&source.title)));
            }
            TaskSourceIdentity::GitHub(source) => {
                output.push_str(&format!(
                    "- GitHub Issue：`{}#{}`\n",
                    source.repository, source.issue_number
                ));
                output.push_str(&format!("- 来源系统：{}\n", source.source_system));
                output.push_str(&format!("- 规范地址：`{}`\n", source.html_url));
                output.push_str(&format!("- 节点标识：`{}`\n", source.node_id));
                output.push_str(&format!(
                    "- 内容摘要：`{}`\n",
                    source.content_sha256
                ));
            }
        }
        output.push_str("- 来源原文：未复制到本报告\n\n");
    } else {
        output.push_str("- 无外部来源任务身份\n\n");
    }

    output.push_str("## 人工排查结论（非系统核实结论）\n\n");
    output.push_str(&quote_block(&record.conclusion));
    output.push_str("\n\n- 性质：人工判断，不代表系统核实、独立验收、任务完成或外部回写。\n\n");

    output.push_str("## 限制\n\n");
    push_quoted_list(&mut output, &record.limitations, "- 未填写人工限制。");
    output.push('\n');
    output.push_str("## 待核实事项\n\n");
    push_quoted_list(
        &mut output,
        &record.pending_items,
        "- 未填写人工待核实事项。",
    );
    output.push('\n');
    output.push_str("## 待复核标记\n\n");
    output.push_str("- 待复核：是（后端固定派生，不能通过表单设为已复核）\n\n");

    output.push_str("## 查询事实\n\n");
    for (index, group) in groups.iter().enumerate() {
        output.push_str(&format!("### 查询组 {}\n\n", index + 1));
        output.push_str(&format!("- 查询时间：{}\n", group.queried_at));
        output.push_str(&format!("- 数据引擎：{}\n", group.engine));
        output.push_str(&format!("- 查询范围：{}\n", group.scope));
        output.push_str(&format!("- SQL SHA-256：`{}`\n", group.sql_sha256));
        output.push_str(&format!("- 作业号：`{}`\n", group.job_code));
        output.push_str(&format!("- 合并状态：{}\n", group.status));
        output.push_str(&format!("- 核实状态：{}\n", verification_label(group)));
        output.push_str(&format!(
            "- 结果行数：{}\n",
            group
                .total_rows
                .map_or_else(|| "未返回".to_string(), |value| value.to_string())
        ));
        output.push_str(&format!(
            "- 结果字符数：{}\n",
            group
                .total_chars
                .map_or_else(|| "未返回".to_string(), |value| value.to_string())
        ));
        output.push_str(&format!(
            "- 结果 SHA-256：{}\n",
            group
                .result_sha256
                .as_deref()
                .map_or_else(|| "未返回".to_string(), |value| format!("`{value}`"))
        ));
        output.push_str(&format!(
            "- 错误：{}\n",
            group
                .error
                .as_deref()
                .map_or_else(|| "无".to_string(), inline_text)
        ));
        output.push_str("- 查证线索：\n");
        for clue in &group.clues {
            output.push_str(&format!(
                "  - 证据 `{}` · `{}` · v{} · SHA-256 `{}` · 状态 `{}` · {}\n",
                clue.evidence_artifact_id,
                clue.relative_path,
                clue.version,
                clue.sha256,
                clue.status,
                clue_source_label(clue)
            ));
        }
        output.push('\n');
    }
    output.push_str("## 执行边界\n\n");
    output.push_str("- 本报告不会自动完成任务、解锁占用、回写外部系统或重发查询。\n");
    output
}

fn install_exact_file(
    root: &std::path::Path,
    relative_path: &str,
    content: &[u8],
) -> Result<(), String> {
    if !safe_relative(relative_path) || relative_path.contains('/') {
        return Err("产物路径必须是交付目录内的规范文件名".into());
    }
    if content.len() as u64 > FILE_LIMIT {
        return Err("产物必须不超过 1 MiB".into());
    }
    let path = root.join(relative_path);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
                return Err("目标路径不是普通文件，拒绝使用链接或特殊文件".into());
            }
            if metadata.len() > FILE_LIMIT {
                return Err("同名文件超过 1 MiB，拒绝覆盖".into());
            }
            let existing = fs::read(&path).map_err(io_error)?;
            if existing != content {
                return Err("同名文件已经存在且内容不同，拒绝覆盖".into());
            }
            return Ok(());
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(error)),
    }
    match journal::install_new(&path, content) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            regular(&path)?;
            let existing = fs::read(&path).map_err(io_error)?;
            if existing == content {
                Ok(())
            } else {
                Err("同名文件已经存在且内容不同，拒绝覆盖".into())
            }
        }
        Err(error) => Err(io_error(error)),
    }
}

fn next_artifact(
    document: &Document,
    relative_path: &str,
    label: &str,
    content: &[u8],
) -> Artifact {
    let sha256 = hash(content);
    let version = document
        .artifacts
        .iter()
        .filter(|artifact| artifact.relative_path == relative_path)
        .map(|artifact| artifact.version)
        .max()
        .unwrap_or(0)
        + 1;
    Artifact {
        id: hash(format!("{relative_path}\0{sha256}").as_bytes()),
        relative_path: relative_path.into(),
        sha256,
        bytes: content.len() as u64,
        version,
        label: label.into(),
    }
}

fn verify_registered_artifact(document: &Document, artifact: &Artifact) -> Result<Vec<u8>, String> {
    let (_, bytes) = artifact_bytes(&document.plan, &artifact.relative_path)?;
    if hash(&bytes) != artifact.sha256 {
        return Err("产物文件已变化，当前登记版本失效".into());
    }
    Ok(bytes)
}

fn native_query_root_id<'a>(
    registrations: &'a [ReadonlyQueryEvidenceRegistration],
    artifact_id: &'a str,
) -> Option<&'a str> {
    let mut current = artifact_id;
    let mut visited = HashSet::new();
    for _ in 0..=registrations.len() {
        if !visited.insert(current) {
            return None;
        }
        let registration = registrations
            .iter()
            .find(|registration| registration.artifact_id == current)?;
        match (
            registration.origin,
            registration.parent_artifact_id.as_deref(),
        ) {
            (ReadonlyQueryEvidenceOrigin::Query, None) => return Some(current),
            (ReadonlyQueryEvidenceOrigin::Refresh, Some(parent_id)) => current = parent_id,
            _ => return None,
        }
    }
    None
}

impl DocumentStore {
    fn write_query_evidence_without_notification(
        &self,
        expected_revision: Option<u64>,
        expected_identity: Option<(&str, u64, &str)>,
        evidence: &QueryEvidence,
        parent_artifact_id: Option<&str>,
        register_source: bool,
    ) -> Result<(Document, bool), String> {
        let json_content = evidence_json(evidence)?;
        let content_digest = hash(json_content.as_bytes());
        let json_path = format!("{EVIDENCE_PREFIX}{content_digest}.json");
        let parsed = parse_query_evidence(&json_path, &json_content)?;
        let job_code = parsed
            .job_code
            .clone()
            .ok_or_else(|| "查询证据缺少有效作业号".to_string())?;
        let markdown_content = evidence_markdown(evidence);
        let markdown_path = format!("{EVIDENCE_PREFIX}{content_digest}.md");
        let json_bytes = json_content.as_bytes();
        let markdown_bytes = markdown_content.as_bytes();
        let json_sha256 = hash(json_bytes);
        let json_id = hash(format!("{json_path}\0{json_sha256}").as_bytes());

        let _guard = self.lock(false)?;
        let mut file = self.open()?;
        let document = read(&mut file)?;
        if let Some(expected_revision) = expected_revision
            && document.revision != expected_revision
        {
            return Err("任务文档已变化，请刷新后再登记查询证据".into());
        }
        if let Some((task_id, generation, project_id)) = expected_identity
            && (document.plan.task_id != task_id
                || document.plan.generation != generation
                || document.plan.project_id != project_id)
        {
            return Err("任务计划与当前账本不匹配，不能登记查询证据".into());
        }
        let mut parent_key = None;
        if let Some(parent_id) = parent_artifact_id {
            let parent_artifact = document
                .artifacts
                .iter()
                .find(|artifact| artifact.id == parent_id)
                .ok_or_else(|| "续查的原查询证据不存在或不属于当前任务".to_string())?;
            if register_source {
                let parent_registration = document
                    .readonly_query_evidence
                    .iter()
                    .find(|registration| registration.artifact_id == parent_id)
                    .ok_or_else(|| "原查询证据没有原生来源登记，不能追认来源".to_string())?;
                if parent_registration.job_code != job_code {
                    return Err("续查证据的作业号与原查询不一致".into());
                }
            } else if document
                .readonly_query_evidence
                .iter()
                .any(|registration| registration.artifact_id == parent_id)
            {
                return Err("原查询证据已有原生来源登记，不能记为旧来源续查".into());
            }
            let parent_bytes = verify_registered_artifact(&document, parent_artifact)?;
            let parent_content = String::from_utf8(parent_bytes).map_err(io_error)?;
            let parent_evidence =
                parse_refreshable_query_evidence(&parent_artifact.relative_path, &parent_content)
                    .map_err(|error| format!("原查询证据无效：{error}"))?;
            if !matches!(parent_evidence.status.as_str(), "RUNNING" | "ERROR")
                || parent_evidence.job_code.as_deref() != Some(job_code.as_str())
                || parent_evidence.queried_at != parsed.queried_at
                || parent_evidence.scope != parsed.scope
                || parent_evidence.sql_sha256 != parsed.sql_sha256
            {
                return Err("只有同一查询的运行中或异常原生证据可以续查".into());
            }
            parent_key = Some(parent_id);
        } else if !register_source {
            return Err("旧来源续查缺少原证据标识".into());
        }

        let existing_json = document
            .artifacts
            .iter()
            .find(|artifact| artifact.id == json_id);
        if let Some(existing_json) = existing_json {
            let registration = document
                .readonly_query_evidence
                .iter()
                .find(|registration| registration.artifact_id == json_id);
            if !register_source {
                verify_registered_artifact(&document, existing_json)?;
                let parent_id = parent_key.ok_or_else(|| "旧来源续查缺少原证据标识".to_string())?;
                if json_id == parent_id || registration.is_some() {
                    return Ok((document, false));
                }
                if document.readonly_query_refresh_checks.iter().any(|check| {
                    check.parent_artifact_id == parent_id
                        && check.artifact_id == json_id
                        && check.job_code == job_code
                }) {
                    return Ok((document, false));
                }
                let parent_position = document
                    .artifacts
                    .iter()
                    .position(|artifact| artifact.id == parent_id)
                    .ok_or_else(|| "续查的原查询证据不存在或不属于当前任务".to_string())?;
                let existing_position = document
                    .artifacts
                    .iter()
                    .position(|artifact| artifact.id == json_id)
                    .ok_or_else(|| "续查证据产物不存在或不属于当前任务".to_string())?;
                if existing_position <= parent_position {
                    return Ok((document, false));
                }
                let mut candidate = document.clone();
                candidate
                    .readonly_query_refresh_checks
                    .push(ReadonlyQueryRefreshCheck {
                        parent_artifact_id: parent_id.to_string(),
                        artifact_id: json_id,
                        job_code,
                    });
                candidate.revision = candidate
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| "任务文档版本溢出".to_string())?;
                validate_document(&candidate)?;
                drop(file);
                append_or_compact(&self.path, &candidate)?;
                return Ok((candidate, true));
            }
            if let Some(parent_id) = parent_key {
                if json_id == parent_id {
                    verify_registered_artifact(&document, existing_json)?;
                    return Ok((document, false));
                }
                if registration.is_some_and(|item| {
                    item.origin == ReadonlyQueryEvidenceOrigin::Refresh
                        && item.parent_artifact_id.as_deref() == Some(parent_id)
                        && item.job_code == job_code
                }) {
                    verify_registered_artifact(&document, existing_json)?;
                    return Ok((document, false));
                }
                let parent_root =
                    native_query_root_id(&document.readonly_query_evidence, parent_id);
                let existing_root =
                    native_query_root_id(&document.readonly_query_evidence, &json_id);
                if registration.is_some_and(|item| item.job_code == job_code)
                    && parent_root.is_some()
                    && parent_root == existing_root
                {
                    verify_registered_artifact(&document, existing_json)?;
                    return Ok((document, false));
                }
                return Err("该查询证据已有其他来源或续查链路，拒绝覆盖".into());
            }
            if registration.is_some_and(|item| {
                item.origin == ReadonlyQueryEvidenceOrigin::Query
                    && item.parent_artifact_id.is_none()
                    && item.job_code == job_code
            }) {
                verify_registered_artifact(&document, existing_json)?;
                return Ok((document, false));
            }
            if registration.is_some() {
                return Err("该查询证据已有不同的原生来源登记".into());
            }
            return Err("该查询证据 JSON 已由普通产物登记，不能追认原生查询来源".into());
        }

        let existing_markdown = document.artifacts.iter().find(|artifact| {
            artifact.relative_path == markdown_path && artifact.sha256 == hash(markdown_bytes)
        });
        if let Some(existing_markdown) = existing_markdown {
            verify_registered_artifact(&document, existing_markdown)?;
        }
        let new_artifact_count = usize::from(existing_markdown.is_none()) + 1;
        if document.artifacts.len() + new_artifact_count > 32 {
            return Err("产物版本数量达到上限32".into());
        }
        let root = validate_roots(&document.plan)?;
        let mut candidate = document.clone();
        if existing_markdown.is_none() {
            candidate.artifacts.push(next_artifact(
                &document,
                &markdown_path,
                "只读数据查询证据",
                markdown_bytes,
            ));
        }
        candidate.artifacts.push(next_artifact(
            &document,
            &json_path,
            "只读数据查询证据 JSON",
            json_bytes,
        ));
        if register_source {
            candidate
                .readonly_query_evidence
                .push(ReadonlyQueryEvidenceRegistration {
                    artifact_id: json_id,
                    origin: if parent_key.is_some() {
                        ReadonlyQueryEvidenceOrigin::Refresh
                    } else {
                        ReadonlyQueryEvidenceOrigin::Query
                    },
                    parent_artifact_id: parent_key.map(str::to_owned),
                    job_code,
                });
        } else {
            let parent_id = parent_key.ok_or_else(|| "旧来源续查缺少原证据标识".to_string())?;
            candidate
                .readonly_query_refresh_checks
                .push(ReadonlyQueryRefreshCheck {
                    parent_artifact_id: parent_id.to_string(),
                    artifact_id: json_id,
                    job_code,
                });
        }
        candidate.revision = candidate
            .revision
            .checked_add(1)
            .ok_or_else(|| "任务文档版本溢出".to_string())?;
        validate_document(&candidate)?;
        if existing_markdown.is_none() {
            install_exact_file(&root, &markdown_path, markdown_bytes)?;
        }
        install_exact_file(&root, &json_path, json_bytes)?;
        drop(file);
        append_or_compact(&self.path, &candidate)?;
        Ok((candidate, true))
    }

    pub(crate) fn record_query_evidence_without_notification(
        &self,
        expected_revision: u64,
        evidence: &QueryEvidence,
        parent_artifact_id: Option<&str>,
    ) -> Result<(Document, bool), String> {
        self.write_query_evidence_without_notification(
            Some(expected_revision),
            None,
            evidence,
            parent_artifact_id,
            true,
        )
    }

    pub(crate) fn append_query_evidence_without_notification(
        &self,
        task_id: &str,
        generation: u64,
        project_id: &str,
        evidence: &QueryEvidence,
        parent_artifact_id: Option<&str>,
    ) -> Result<(Document, bool), String> {
        self.write_query_evidence_without_notification(
            None,
            Some((task_id, generation, project_id)),
            evidence,
            parent_artifact_id,
            true,
        )
    }

    pub(crate) fn append_unregistered_query_evidence_without_notification(
        &self,
        task_id: &str,
        generation: u64,
        project_id: &str,
        evidence: &QueryEvidence,
        parent_artifact_id: &str,
    ) -> Result<(Document, bool), String> {
        self.write_query_evidence_without_notification(
            None,
            Some((task_id, generation, project_id)),
            evidence,
            Some(parent_artifact_id),
            false,
        )
    }

    pub fn record_query_evidence(
        &self,
        expected_revision: u64,
        evidence: &QueryEvidence,
        parent_artifact_id: Option<&str>,
    ) -> Result<Document, String> {
        let (document, changed) = self.record_query_evidence_without_notification(
            expected_revision,
            evidence,
            parent_artifact_id,
        )?;
        if changed {
            self.notify_change();
        }
        Ok(document)
    }

    pub(crate) fn write_diagnostic_report_without_notification(
        &self,
        expected_revision: u64,
        task_id: &str,
        generation: u64,
        project_id: &str,
        input: &DiagnosticReportInput,
    ) -> Result<(Document, bool), String> {
        validate_report_input(input)?;
        let _guard = self.lock(false)?;
        let mut file = self.open()?;
        let document = read(&mut file)?;
        if document.revision != expected_revision {
            return Err("任务文档已变化，请刷新后再生成排障报告".into());
        }
        if document.plan.task_id != task_id
            || document.plan.generation != generation
            || document.plan.project_id != project_id
        {
            return Err("任务计划与当前账本不匹配，不能生成排障报告".into());
        }
        let evidence_ids = normalized_evidence_ids(&document, &input.evidence_artifact_ids)?;
        let groups = derive_diagnostic_evidence_groups(&document, &evidence_ids)?;
        let mut record = DiagnosticReportRecord {
            artifact_id: String::new(),
            evidence_artifact_ids: evidence_ids.clone(),
            conclusion: input.conclusion.clone(),
            limitations: input.limitations.clone(),
            pending_items: input.pending_items.clone(),
            pending_review: true,
        };
        let draft_markdown = report_markdown(&document, &record, &groups);
        let digest = hash(draft_markdown.as_bytes());
        let relative_path = format!("agentterm-diagnostic-report-{digest}.md");
        let artifact = next_artifact(
            &document,
            &relative_path,
            "统一排障报告",
            draft_markdown.as_bytes(),
        );
        record.artifact_id = artifact.id.clone();

        if let Some(existing) = document
            .diagnostic_reports
            .iter()
            .find(|existing| existing.artifact_id == artifact.id)
        {
            if existing != &record {
                return Err("同一报告文件对应不同的报告记录，拒绝覆盖".into());
            }
            let report_artifact = document
                .artifacts
                .iter()
                .find(|item| item.id == artifact.id)
                .ok_or_else(|| "报告产物登记缺失".to_string())?;
            let existing_bytes = verify_registered_artifact(&document, report_artifact)?;
            if existing_bytes != draft_markdown.as_bytes() {
                return Err("报告文件内容已变化，拒绝幂等覆盖".into());
            }
            return Ok((document, false));
        }
        if document.artifacts.iter().any(|item| item.id == artifact.id) {
            return Err("同名报告文件已由普通产物登记，不能追认排障报告记录".into());
        }
        if document.artifacts.len() >= 32 {
            return Err("产物版本数量达到上限32".into());
        }
        let root = validate_roots(&document.plan)?;
        let mut candidate = document.clone();
        candidate.artifacts.push(artifact);
        candidate.diagnostic_reports.push(record);
        candidate.revision = candidate
            .revision
            .checked_add(1)
            .ok_or_else(|| "任务文档版本溢出".to_string())?;
        validate_document(&candidate)?;
        install_exact_file(&root, &relative_path, draft_markdown.as_bytes())?;
        drop(file);
        append_or_compact(&self.path, &candidate)?;
        Ok((candidate, true))
    }

    pub fn read_diagnostic_report(
        &self,
        expected_revision: u64,
        task_id: &str,
        generation: u64,
        artifact_id: &str,
    ) -> Result<DiagnosticReportView, String> {
        let _guard = self.lock(false)?;
        let mut file = self.open()?;
        let document = read(&mut file)?;
        if document.revision != expected_revision {
            return Err("任务文档版本已变化，请重新读取排障报告".into());
        }
        if document.plan.task_id != task_id || document.plan.generation != generation {
            return Err("任务身份与报告所属任务不一致".into());
        }
        let record = document
            .diagnostic_reports
            .iter()
            .find(|record| record.artifact_id == artifact_id)
            .cloned()
            .ok_or_else(|| "排障报告不存在或不属于当前任务".to_string())?;
        diagnostic_report_view(&document, &record)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::history_directory;
    use super::*;
    use crate::task_document::{Step, TaskPlan};

    fn plan(directory: &std::path::Path, task_id: &str) -> TaskPlan {
        TaskPlan {
            task_id: task_id.into(),
            generation: 1,
            project_id: directory.to_string_lossy().into_owned(),
            goal: "核对查询证据".into(),
            owner: "owner".into(),
            scope: "只读本地查询结果".into(),
            output_dir: directory.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行 Agent".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收 Agent".into(),
                },
            ],
        }
    }

    fn evidence(status: &str) -> QueryEvidence {
        let success = status == "SUCCESS";
        QueryEvidence {
            queried_at: "2026-12-30T08:00:00Z".into(),
            engine: "maxcompute".into(),
            scope: "dwd.table dt=20261230".into(),
            sql_sha256: "a".repeat(64),
            job_code: Some("job-1".into()),
            status: status.into(),
            total_rows: success.then_some(3),
            total_chars: success.then_some(120),
            result_sha256: success.then(|| "b".repeat(64)),
            error: (status != "SUCCESS" && status != "RUNNING").then(|| "查询失败".into()),
        }
    }

    fn query_evidence(
        status: &str,
        queried_at: &str,
        scope: &str,
        sql_sha256: &str,
        job_code: &str,
        rows: u64,
    ) -> QueryEvidence {
        let success = status == "SUCCESS";
        QueryEvidence {
            queried_at: queried_at.into(),
            engine: "maxcompute".into(),
            scope: scope.into(),
            sql_sha256: sql_sha256.into(),
            job_code: Some(job_code.into()),
            status: status.into(),
            total_rows: success.then_some(rows),
            total_chars: success.then_some(rows * 10),
            result_sha256: success.then(|| format!("{:064x}", rows)),
            error: (status != "SUCCESS" && status != "RUNNING").then(|| "查询失败".into()),
        }
    }

    fn evidence_path(evidence: &QueryEvidence) -> String {
        let content = evidence_json(evidence).unwrap();
        format!("agentterm-readonly-query-{}.json", hash(content.as_bytes()))
    }

    #[test]
    fn report_input_cannot_override_pending_review() {
        let raw = r#"{
            "evidenceArtifactIds": ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"],
            "conclusion": "人工结论",
            "limitations": [],
            "pendingItems": [],
            "pendingReview": false
        }"#;
        assert!(serde_json::from_str::<DiagnosticReportInput>(raw).is_err());
    }

    #[test]
    fn strict_query_evidence_rejects_incomplete_success_and_name_mismatch() {
        let complete = evidence("SUCCESS");
        let content = evidence_json(&complete).unwrap();
        let path = format!("agentterm-readonly-query-{}.json", hash(content.as_bytes()));
        assert_eq!(parse_query_evidence(&path, &content).unwrap(), complete);

        let mut missing = serde_json::from_str::<serde_json::Value>(&content).unwrap();
        missing["totalRows"] = serde_json::Value::Null;
        let missing_content = serde_json::to_string_pretty(&missing).unwrap();
        let missing_path = format!(
            "agentterm-readonly-query-{}.json",
            hash(missing_content.as_bytes())
        );
        assert!(parse_query_evidence(&missing_path, &missing_content).is_err());

        assert!(parse_query_evidence("other.json", &content).is_err());

        let mut uppercase = complete.clone();
        uppercase.sql_sha256 = "A".repeat(64);
        let uppercase_content = evidence_json(&uppercase).unwrap();
        let uppercase_path = format!(
            "agentterm-readonly-query-{}.json",
            hash(uppercase_content.as_bytes())
        );
        let normalized = parse_query_evidence(&uppercase_path, &uppercase_content).unwrap();
        assert_eq!(normalized.sql_sha256, "a".repeat(64));

        let mut invalid_hash = complete.clone();
        invalid_hash.result_sha256 = Some("xyz".into());
        let invalid_hash_content = evidence_json(&invalid_hash).unwrap();
        let invalid_hash_path = format!(
            "agentterm-readonly-query-{}.json",
            hash(invalid_hash_content.as_bytes())
        );
        assert!(parse_query_evidence(&invalid_hash_path, &invalid_hash_content).is_err());

        let mut extra = serde_json::from_str::<serde_json::Value>(&content).unwrap();
        extra["unexpected"] = serde_json::Value::Bool(true);
        let extra_content = serde_json::to_string_pretty(&extra).unwrap();
        let extra_path = format!(
            "agentterm-readonly-query-{}.json",
            hash(extra_content.as_bytes())
        );
        assert!(parse_query_evidence(&extra_path, &extra_content).is_err());
    }

    #[test]
    fn merges_running_to_success_and_keeps_all_native_verification_clues() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-merge", 1).expect("create diagnostic store");
        let (document, _) = store
            .create_without_notification(plan(&directory, "task-merge"))
            .unwrap();
        let running = evidence("RUNNING");
        let (document, changed) = store
            .record_query_evidence_without_notification(document.revision, &running, None)
            .unwrap();
        assert!(changed);
        let running_id = document.readonly_query_evidence[0].artifact_id.clone();
        let success = evidence("SUCCESS");
        let (document, changed) = store
            .record_query_evidence_without_notification(
                document.revision,
                &success,
                Some(&running_id),
            )
            .unwrap();
        assert!(changed);
        assert_eq!(document.artifacts.len(), 4);
        assert_eq!(document.readonly_query_evidence.len(), 2);
        let success_id = document.readonly_query_evidence[1].artifact_id.clone();
        let ids = [success_id.clone(), running_id.clone()];
        let groups = derive_diagnostic_evidence_groups(&document, &ids).unwrap();
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.status, "SUCCESS");
        assert!(group.verified);
        assert!(group.source_verified);
        assert_eq!(group.total_rows, Some(3));
        assert_eq!(group.clues.len(), 2);
        assert_eq!(group.clues[0].status, "RUNNING");
        assert_eq!(
            group.clues[0].source_origin,
            Some(ReadonlyQueryEvidenceOrigin::Query)
        );
        assert_eq!(group.clues[1].status, "SUCCESS");
        assert_eq!(
            group.clues[1].source_origin,
            Some(ReadonlyQueryEvidenceOrigin::Refresh)
        );
        assert_eq!(
            group.clues[1].parent_artifact_id.as_deref(),
            Some(running_id.as_str())
        );

        let success_artifact = document
            .artifacts
            .iter()
            .find(|artifact| artifact.id == success_id)
            .unwrap();
        fs::write(directory.join(&success_artifact.relative_path), "tampered").unwrap();
        assert!(derive_diagnostic_evidence_groups(&document, &[success_id]).is_err());
    }

    #[test]
    fn legacy_or_manual_json_is_reported_unverified_and_cannot_be_washed_by_refresh() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-legacy", 1).expect("create diagnostic store");
        store
            .create_without_notification(plan(&directory, "task-legacy"))
            .unwrap();
        let running = evidence("RUNNING");
        let json = evidence_json(&running).unwrap();
        let path = evidence_path(&running);
        let document = store
            .write_text_artifact(&path, "手工同名的 JSON", &json)
            .unwrap();
        let artifact_id = document.artifacts[0].id.clone();
        let preview = store.preview(&artifact_id).unwrap();
        assert!(preview.can_refresh_query);
        let groups =
            derive_diagnostic_evidence_groups(&document, std::slice::from_ref(&artifact_id))
                .unwrap();
        assert_eq!(groups.len(), 1);
        assert!(!groups[0].verified);
        assert!(!groups[0].source_verified);
        assert!(groups[0].clues[0].source_origin.is_none());
        assert!(
            store
                .record_query_evidence_without_notification(
                    document.revision,
                    &evidence("SUCCESS"),
                    Some(&artifact_id),
                )
                .is_err()
        );
        let (after_legacy_poll, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-legacy",
                1,
                &document.plan.project_id,
                &evidence("SUCCESS"),
                &artifact_id,
            )
            .unwrap();
        assert!(changed);
        assert!(after_legacy_poll.readonly_query_evidence.is_empty());
        let refreshed_id = after_legacy_poll
            .artifacts
            .iter()
            .find(|artifact| {
                artifact.id != artifact_id && artifact.relative_path.ends_with(".json")
            })
            .unwrap()
            .id
            .clone();
        let groups = derive_diagnostic_evidence_groups(
            &after_legacy_poll,
            &[artifact_id.clone(), refreshed_id],
        )
        .unwrap();
        assert_eq!(groups.len(), 1);
        assert!(!groups[0].verified);
        assert!(!groups[0].source_verified);
        assert!(groups[0].clues.iter().all(|clue| !clue.source_verified));
    }

    #[test]
    fn same_native_lineage_replay_is_idempotent_and_foreign_links_are_rejected() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-lineage", 1).expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-lineage"))
            .unwrap();

        let mut first = evidence("RUNNING");
        first.error = Some("首次等待查询完成".into());
        let (next, changed) = store
            .record_query_evidence_without_notification(document.revision, &first, None)
            .unwrap();
        assert!(changed);
        document = next;
        let first_id = document.readonly_query_evidence[0].artifact_id.clone();

        let mut second = evidence("RUNNING");
        second.error = Some("第二次轮询仍在运行".into());
        let (next, changed) = store
            .record_query_evidence_without_notification(document.revision, &second, Some(&first_id))
            .unwrap();
        assert!(changed);
        document = next;
        let second_id = document.readonly_query_evidence[1].artifact_id.clone();

        let completed = evidence("SUCCESS");
        let (next, changed) = store
            .record_query_evidence_without_notification(
                document.revision,
                &completed,
                Some(&second_id),
            )
            .unwrap();
        assert!(changed);
        document = next;
        let completed_revision = document.revision;
        let original_registrations = document.readonly_query_evidence.clone();
        assert_eq!(original_registrations.len(), 3);
        assert_eq!(
            original_registrations[2].parent_artifact_id.as_deref(),
            Some(second_id.as_str())
        );

        for parent_id in [first_id.as_str(), second_id.as_str()] {
            let (same, changed) = store
                .record_query_evidence_without_notification(
                    completed_revision,
                    &completed,
                    Some(parent_id),
                )
                .unwrap();
            assert!(!changed);
            assert_eq!(same.revision, completed_revision);
            assert_eq!(same.readonly_query_evidence, original_registrations);
        }

        // A fresh native root with the same query key and job cannot adopt an
        // existing completion that already belongs to another root.
        let mut foreign_root = evidence("RUNNING");
        foreign_root.error = Some("另一个原生起点".into());
        let (next, changed) = store
            .record_query_evidence_without_notification(document.revision, &foreign_root, None)
            .unwrap();
        assert!(changed);
        document = next;
        let foreign_id = document.readonly_query_evidence[3].artifact_id.clone();
        let before_foreign_refresh = document.revision;
        let error = store
            .record_query_evidence_without_notification(
                document.revision,
                &completed,
                Some(&foreign_id),
            )
            .unwrap_err();
        assert!(error.contains("其他来源或续查链路"));
        let unchanged = store.snapshot().unwrap();
        assert_eq!(unchanged.revision, before_foreign_refresh);
        assert_eq!(
            unchanged.readonly_query_evidence,
            document.readonly_query_evidence
        );

        let mut other_job = completed.clone();
        other_job.job_code = Some("job-2".into());
        let error = store
            .record_query_evidence_without_notification(
                document.revision,
                &other_job,
                Some(&first_id),
            )
            .unwrap_err();
        assert!(error.contains("作业号与原查询不一致"));
        assert_eq!(store.snapshot().unwrap().revision, before_foreign_refresh);
    }

    #[test]
    fn legacy_error_without_reason_can_refresh_but_report_strict_parse_rejects_it() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-old-error", 1).expect("create diagnostic store");
        store
            .create_without_notification(plan(&directory, "task-old-error"))
            .unwrap();
        let mut legacy = evidence("ERROR");
        legacy.error = None;
        let legacy_json = evidence_json(&legacy).unwrap();
        let legacy_path = evidence_path(&legacy);
        let document = store
            .write_text_artifact(&legacy_path, "旧版异常证据", &legacy_json)
            .unwrap();
        let legacy_id = document.artifacts[0].id.clone();
        assert!(store.preview(&legacy_id).unwrap().can_refresh_query);
        assert!(
            derive_diagnostic_evidence_groups(&document, std::slice::from_ref(&legacy_id)).is_err()
        );

        let completed = evidence("SUCCESS");
        let (after, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-old-error",
                1,
                &document.plan.project_id,
                &completed,
                &legacy_id,
            )
            .unwrap();
        assert!(changed);
        assert!(after.readonly_query_evidence.is_empty());
        let refreshed_id = after
            .artifacts
            .iter()
            .find(|artifact| artifact.id != legacy_id && artifact.relative_path.ends_with(".json"))
            .unwrap()
            .id
            .clone();
        assert!(
            derive_diagnostic_evidence_groups(&after, &[legacy_id, refreshed_id.clone()]).is_err()
        );
        let groups = derive_diagnostic_evidence_groups(&after, &[refreshed_id]).unwrap();
        assert_eq!(groups.len(), 1);
        assert!(!groups[0].verified);
        assert!(!groups[0].source_verified);
    }

    #[test]
    fn report_generation_is_atomic_idempotent_bounded_and_fails_closed_on_invalid_inputs() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-report", 1).expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-report"))
            .unwrap();
        let running = evidence("RUNNING");
        let (next, changed) = store
            .record_query_evidence_without_notification(document.revision, &running, None)
            .unwrap();
        assert!(changed);
        document = next;
        let running_id = document.readonly_query_evidence[0].artifact_id.clone();
        let success = evidence("SUCCESS");
        let (next, changed) = store
            .record_query_evidence_without_notification(
                document.revision,
                &success,
                Some(&running_id),
            )
            .unwrap();
        assert!(changed);
        document = next;
        let success_id = document.readonly_query_evidence[1].artifact_id.clone();
        let input = DiagnosticReportInput {
            evidence_artifact_ids: vec![running_id.clone(), success_id.clone()],
            conclusion: "查询结果为 3 行，但业务影响仍需人工确认".into(),
            limitations: vec!["未核对下游派生表".into()],
            pending_items: vec!["复核业务口径".into()],
        };
        let groups =
            derive_diagnostic_evidence_groups(&document, &input.evidence_artifact_ids).unwrap();
        let draft_record = DiagnosticReportRecord {
            artifact_id: String::new(),
            evidence_artifact_ids: {
                let mut ids = input.evidence_artifact_ids.clone();
                ids.sort();
                ids
            },
            conclusion: input.conclusion.clone(),
            limitations: input.limitations.clone(),
            pending_items: input.pending_items.clone(),
            pending_review: true,
        };
        let markdown = report_markdown(&document, &draft_record, &groups);
        assert!(markdown.contains("待复核：是"));
        let report_path = format!(
            "agentterm-diagnostic-report-{}.md",
            hash(markdown.as_bytes())
        );
        // Simulate a crash leaving only an identical report file behind: a
        // bounded retry reuses it without clobbering user content.
        fs::write(directory.join(&report_path), &markdown).unwrap();
        let (generated, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-report",
                1,
                &document.plan.project_id,
                &input,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(generated.diagnostic_reports.len(), 1);
        assert!(generated.diagnostic_reports[0].pending_review);
        assert!(
            generated.diagnostic_reports[0]
                .conclusion
                .contains("人工确认")
        );
        let report_id = generated.diagnostic_reports[0].artifact_id.clone();
        assert_eq!(
            fs::read(directory.join(&report_path)).unwrap(),
            markdown.as_bytes()
        );
        let report = store
            .read_diagnostic_report(generated.revision, "task-report", 1, &report_id)
            .unwrap();
        assert!(report.pending_review);
        assert_eq!(report.evidence_groups.len(), 1);
        assert!(report.evidence_groups[0].verified);

        let (same, changed) = store
            .write_diagnostic_report_without_notification(
                generated.revision,
                "task-report",
                1,
                &generated.plan.project_id,
                &input,
            )
            .unwrap();
        assert!(!changed);
        assert_eq!(same.revision, generated.revision);
        assert!(
            store
                .read_diagnostic_report(generated.revision - 1, "task-report", 1, &report_id)
                .is_err()
        );
        assert!(
            store
                .write_diagnostic_report_without_notification(
                    generated.revision,
                    "other-task",
                    1,
                    &generated.plan.project_id,
                    &input,
                )
                .is_err()
        );

        let mut invalid = input.clone();
        invalid.evidence_artifact_ids.push("not-a-hash".into());
        assert!(
            store
                .write_diagnostic_report_without_notification(
                    generated.revision,
                    "task-report",
                    1,
                    &generated.plan.project_id,
                    &invalid,
                )
                .is_err()
        );

        let report_artifact = generated
            .artifacts
            .iter()
            .find(|artifact| artifact.id == report_id)
            .unwrap();
        fs::write(directory.join(&report_artifact.relative_path), "# 被改写").unwrap();
        assert!(
            store
                .read_diagnostic_report(generated.revision, "task-report", 1, &report_id)
                .is_err()
        );
        assert!(reviewer_diagnostic_input(&generated).is_err());
    }

    #[test]
    fn reviewer_gate_requires_a_report_for_queries_and_blocks_unclosed_pending_items() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-review-open", 1).expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-open"))
            .unwrap();
        let running = evidence("RUNNING");
        let (next, changed) = store
            .record_query_evidence_without_notification(document.revision, &running, None)
            .unwrap();
        assert!(changed);
        document = next;
        let running_id = document.readonly_query_evidence[0].artifact_id.clone();

        let without_report = reviewer_diagnostic_input(&document).unwrap();
        assert!(without_report.required);
        assert!(without_report.reports.is_empty());
        assert!(
            without_report
                .blockers
                .iter()
                .any(|blocker| blocker.contains("尚未生成排障报告"))
        );

        let pending_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![running_id.clone()],
            conclusion: "查询尚未完成".into(),
            limitations: Vec::new(),
            pending_items: vec!["等待查询成功".into()],
        };
        let (next, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-open",
                1,
                &document.plan.project_id,
                &pending_input,
            )
            .unwrap();
        assert!(changed);
        document = next;
        let pending_review = reviewer_diagnostic_input(&document).unwrap();
        assert_eq!(pending_review.reports.len(), 1);
        assert!(
            pending_review
                .blockers
                .iter()
                .any(|blocker| blocker.contains("待核实"))
        );
        assert!(
            pending_review
                .blockers
                .iter()
                .any(|blocker| blocker.contains("RUNNING"))
        );

        let success = evidence("SUCCESS");
        let (next, changed) = store
            .record_query_evidence_without_notification(
                document.revision,
                &success,
                Some(&running_id),
            )
            .unwrap();
        assert!(changed);
        document = next;
        let success_id = document.readonly_query_evidence[1].artifact_id.clone();
        let complete_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![running_id, success_id],
            conclusion: "查询成功并已核对限制".into(),
            limitations: vec!["仅覆盖当前分区".into()],
            pending_items: Vec::new(),
        };
        let (complete, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-open",
                1,
                &document.plan.project_id,
                &complete_input,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&complete).unwrap();
        assert_eq!(ready.reports.len(), 2);
        assert_eq!(ready.reports.last().unwrap().report_index, 1);
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_blocks_partial_report_bypass_of_failed_query_until_retry_succeeds() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-failed", 1)
            .expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-failed"))
            .unwrap();
        let failed = query_evidence(
            "FAILED",
            "2026-12-30T08:00:00Z",
            "failed.scope",
            &"c".repeat(64),
            "job-fail",
            0,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &failed, None)
            .unwrap();
        document = next;
        let unrelated = query_evidence(
            "SUCCESS",
            "2026-12-30T08:05:00Z",
            "other.scope",
            &"d".repeat(64),
            "job-other",
            1,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &unrelated, None)
            .unwrap();
        document = next;
        let unrelated_id = document.readonly_query_evidence[1].artifact_id.clone();
        let partial_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![unrelated_id.clone()],
            conclusion: "仅完成另一范围的查询".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (partial, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-failed",
                1,
                &document.plan.project_id,
                &partial_input,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&partial).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("job-fail") && blocker.contains("FAILED"))
        );

        let retried = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "failed.scope",
            &"c".repeat(64),
            "job-retry",
            2,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(partial.revision, &retried, None)
            .unwrap();
        let retried_id = next
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let replacement_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![retried_id, unrelated_id],
            conclusion: "失败查询已按同范围同 SQL 重跑成功".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (replacement, changed) = store
            .write_diagnostic_report_without_notification(
                next.revision,
                "task-review-failed",
                1,
                &next.plan.project_id,
                &replacement_input,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&replacement).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_blocks_same_group_conflict_until_newer_verified_success_replaces_it() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-conflict", 1)
            .expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-conflict"))
            .unwrap();
        let first = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "conflict.scope",
            &"e".repeat(64),
            "job-conflict",
            3,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &first, None)
            .unwrap();
        document = next;
        let second = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "conflict.scope",
            &"e".repeat(64),
            "job-conflict",
            4,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &second, None)
            .unwrap();
        document = next;
        let first_id = document.readonly_query_evidence[0].artifact_id.clone();
        let partial_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![first_id],
            conclusion: "只引用同组的一条旧成功结果".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (partial, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-conflict",
                1,
                &document.plan.project_id,
                &partial_input,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&partial).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("成功结果冲突"))
        );

        let newer = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "conflict.scope",
            &"e".repeat(64),
            "job-conflict-new",
            5,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(partial.revision, &newer, None)
            .unwrap();
        let newer_id = next
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let replacement_input = DiagnosticReportInput {
            evidence_artifact_ids: vec![newer_id],
            conclusion: "已用较新的原生成功结果替代冲突组".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (replacement, changed) = store
            .write_diagnostic_report_without_notification(
                next.revision,
                "task-review-conflict",
                1,
                &next.plan.project_id,
                &replacement_input,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&replacement).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_blocks_legacy_source_but_allows_native_replacement_report() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-legacy", 1)
            .expect("create diagnostic store");
        store
            .create_without_notification(plan(&directory, "task-review-legacy"))
            .unwrap();
        let legacy = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "legacy.scope",
            &"f".repeat(64),
            "legacy-job",
            2,
        );
        let json = evidence_json(&legacy).unwrap();
        let path = evidence_path(&legacy);
        let document = store
            .write_text_artifact(&path, "手工查询证据", &json)
            .unwrap();
        let legacy_id = document.artifacts.last().unwrap().id.clone();
        let legacy_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![legacy_id],
            conclusion: "仅依赖手工证据".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_legacy, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-legacy",
                1,
                &document.plan.project_id,
                &legacy_report,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&with_legacy).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("来源尚未核实"))
        );

        let native = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "legacy.scope",
            &"f".repeat(64),
            "native-job",
            2,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(with_legacy.revision, &native, None)
            .unwrap();
        let native_id = next
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let native_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![native_id],
            conclusion: "已用原生只读查询重新取证".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (ready_document, changed) = store
            .write_diagnostic_report_without_notification(
                next.revision,
                "task-review-legacy",
                1,
                &next.plan.project_id,
                &native_report,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&ready_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_requires_latest_native_success_for_every_scope_and_sql() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-cover", 1).unwrap();
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-cover"))
            .unwrap();
        let first = query_evidence(
            "SUCCESS",
            "2026-12-30T10:00:00Z",
            "cover.scope",
            &"1".repeat(64),
            "job-a",
            1,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &first, None)
            .unwrap();
        document = next;
        let first_id = document.readonly_query_evidence[0].artifact_id.clone();
        let newer_same_sql = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "cover.scope",
            &"1".repeat(64),
            "job-b",
            2,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &newer_same_sql, None)
            .unwrap();
        document = next;
        let newer_id = document.readonly_query_evidence[1].artifact_id.clone();
        let other_scope = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "other.scope",
            &"1".repeat(64),
            "job-c",
            3,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &other_scope, None)
            .unwrap();
        document = next;
        let other_id = document.readonly_query_evidence[2].artifact_id.clone();

        let partial = DiagnosticReportInput {
            evidence_artifact_ids: vec![first_id],
            conclusion: "只引用同组较早成功结果".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (partial_document, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-cover",
                1,
                &document.plan.project_id,
                &partial,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&partial_document).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("job-b"))
        );
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("job-c"))
        );

        let complete = DiagnosticReportInput {
            evidence_artifact_ids: vec![newer_id, other_id],
            conclusion: "覆盖各范围最新原生成功结果".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (complete_document, changed) = store
            .write_diagnostic_report_without_notification(
                partial_document.revision,
                "task-review-cover",
                1,
                &partial_document.plan.project_id,
                &complete,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&complete_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_requires_same_native_job_terminal_for_running_query() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-running-job", 1).unwrap();
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-running-job"))
            .unwrap();
        let running = query_evidence(
            "RUNNING",
            "2026-12-30T08:00:00Z",
            "running.scope",
            &"2".repeat(64),
            "job-running",
            0,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &running, None)
            .unwrap();
        document = next;
        let running_id = document.readonly_query_evidence[0].artifact_id.clone();
        let other_success = query_evidence(
            "SUCCESS",
            "2026-12-30T08:05:00Z",
            "running.scope",
            &"2".repeat(64),
            "job-other",
            2,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &other_success, None)
            .unwrap();
        document = next;
        let other_id = document.readonly_query_evidence[1].artifact_id.clone();
        let partial = DiagnosticReportInput {
            evidence_artifact_ids: vec![running_id.clone(), other_id.clone()],
            conclusion: "另一个作业已成功".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (partial_document, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-running-job",
                1,
                &document.plan.project_id,
                &partial,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&partial_document).unwrap();
        let blocker = blocked
            .blockers
            .iter()
            .find(|blocker| blocker.contains("job-running"))
            .expect("running job blocker");
        assert!(blocker.contains("按原作业号 job-running 续查"), "{blocker}");
        assert!(!blocker.contains("重跑"), "{blocker}");

        let forged_root = query_evidence(
            "SUCCESS",
            "2026-12-30T08:06:00Z",
            "running.scope",
            &"2".repeat(64),
            "job-running",
            3,
        );
        let (with_forged_root, _) = store
            .record_query_evidence_without_notification(
                partial_document.revision,
                &forged_root,
                None,
            )
            .unwrap();
        let forged_root_id = with_forged_root
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let forged_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![forged_root_id, other_id.clone()],
            conclusion: "同作业号的新根链路不能替代原作业续查".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_forged_report, _) = store
            .write_diagnostic_report_without_notification(
                with_forged_root.revision,
                "task-review-running-job",
                1,
                &with_forged_root.plan.project_id,
                &forged_report,
            )
            .unwrap();
        let forged_blocked = reviewer_diagnostic_input(&with_forged_report).unwrap();
        assert!(
            forged_blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("job-running") && blocker.contains("续查"))
        );

        let completed_running = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "running.scope",
            &"2".repeat(64),
            "job-running",
            3,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(
                with_forged_report.revision,
                &completed_running,
                Some(&running_id),
            )
            .unwrap();
        let completed_id = next
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let complete = DiagnosticReportInput {
            evidence_artifact_ids: vec![completed_id, other_id],
            conclusion: "原作业已按作业号取得终态".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (complete_document, changed) = store
            .write_diagnostic_report_without_notification(
                next.revision,
                "task-review-running-job",
                1,
                &next.plan.project_id,
                &complete,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&complete_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_uses_registration_order_for_failed_query_replacement() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-future-time", 1).unwrap();
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-review-future-time"))
            .unwrap();
        let failed = query_evidence(
            "FAILED",
            "2026-12-31T23:59:59Z",
            "retry.scope",
            &"3".repeat(64),
            "job-failed",
            0,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &failed, None)
            .unwrap();
        document = next;
        let failed_id = document.readonly_query_evidence[0].artifact_id.clone();
        let retry = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "retry.scope",
            &"3".repeat(64),
            "job-retry",
            3,
        );
        let (next, _) = store
            .record_query_evidence_without_notification(document.revision, &retry, None)
            .unwrap();
        document = next;
        let retry_id = document.readonly_query_evidence[1].artifact_id.clone();
        let partial = DiagnosticReportInput {
            evidence_artifact_ids: vec![failed_id],
            conclusion: "仅记录失败回执".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (partial_document, changed) = store
            .write_diagnostic_report_without_notification(
                document.revision,
                "task-review-future-time",
                1,
                &document.plan.project_id,
                &partial,
            )
            .unwrap();
        assert!(changed);
        let blocked = reviewer_diagnostic_input(&partial_document).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("job-failed") && blocker.contains("FAILED"))
        );

        let complete = DiagnosticReportInput {
            evidence_artifact_ids: vec![retry_id],
            conclusion: "登记顺序在后的原生成功结果已补证".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (complete_document, changed) = store
            .write_diagnostic_report_without_notification(
                partial_document.revision,
                "task-review-future-time",
                1,
                &partial_document.plan.project_id,
                &complete,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&complete_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_requires_controlled_refresh_and_native_success_for_legacy_error() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-old-error", 1).unwrap();
        store
            .create_without_notification(plan(&directory, "task-review-old-error"))
            .unwrap();
        let mut legacy = query_evidence(
            "ERROR",
            "2026-12-30T08:00:00Z",
            "legacy-error.scope",
            &"4".repeat(64),
            "legacy-job",
            0,
        );
        legacy.error = None;
        let document = store
            .write_text_artifact(
                &evidence_path(&legacy),
                "旧版异常证据",
                &evidence_json(&legacy).unwrap(),
            )
            .unwrap();
        let legacy_id = document.artifacts[0].id.clone();
        let blocked = reviewer_diagnostic_input(&document).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("legacy-job") && blocker.contains("续查"))
        );

        let replacement = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "legacy-error.scope",
            &"4".repeat(64),
            "native-replace",
            2,
        );
        let (with_replacement, _) = store
            .record_query_evidence_without_notification(document.revision, &replacement, None)
            .unwrap();
        let replacement_id = with_replacement
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let report = DiagnosticReportInput {
            evidence_artifact_ids: vec![replacement_id],
            conclusion: "另一个作业已成功，但旧未决作业仍需按原作业号续查".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_report, changed) = store
            .write_diagnostic_report_without_notification(
                with_replacement.revision,
                "task-review-old-error",
                1,
                &with_replacement.plan.project_id,
                &report,
            )
            .unwrap();
        assert!(changed);
        let still_blocked = reviewer_diagnostic_input(&with_report).unwrap();
        assert!(
            still_blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("legacy-job") && blocker.contains("按原作业号"))
        );

        let forged_root = query_evidence(
            "SUCCESS",
            "2026-12-30T10:00:00Z",
            "legacy-error.scope",
            &"4".repeat(64),
            "legacy-job",
            9,
        );
        let (with_forged_root, _) = store
            .record_query_evidence_without_notification(with_report.revision, &forged_root, None)
            .unwrap();
        let forged_root_id = with_forged_root
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let forged_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![forged_root_id],
            conclusion: "尝试用同作业号的新原生根链路覆盖旧证据".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_forged_report, _) = store
            .write_diagnostic_report_without_notification(
                with_forged_root.revision,
                "task-review-old-error",
                1,
                &with_forged_root.plan.project_id,
                &forged_report,
            )
            .unwrap();
        let forged_blocked = reviewer_diagnostic_input(&with_forged_report).unwrap();
        assert!(
            forged_blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("legacy-job") && blocker.contains("续查"))
        );

        let completed = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "legacy-error.scope",
            &"4".repeat(64),
            "legacy-job",
            3,
        );
        let (with_refresh, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-review-old-error",
                1,
                &with_forged_report.plan.project_id,
                &completed,
                &legacy_id,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(with_refresh.readonly_query_refresh_checks.len(), 1);
        let refresh_check = &with_refresh.readonly_query_refresh_checks[0];
        assert_eq!(refresh_check.parent_artifact_id, legacy_id);
        assert_eq!(refresh_check.job_code, "legacy-job");
        let refresh_id = with_refresh
            .artifacts
            .iter()
            .find(|artifact| artifact.relative_path == evidence_path(&completed))
            .unwrap()
            .id
            .clone();
        assert_eq!(refresh_check.artifact_id, refresh_id);
        assert!(
            with_refresh
                .readonly_query_evidence
                .iter()
                .all(|registration| registration.artifact_id != refresh_id)
        );

        let (retried, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-review-old-error",
                1,
                &with_refresh.plan.project_id,
                &completed,
                &legacy_id,
            )
            .unwrap();
        assert!(!changed);
        assert_eq!(retried.revision, with_refresh.revision);
        assert_eq!(
            retried.readonly_query_refresh_checks,
            with_refresh.readonly_query_refresh_checks
        );

        let refresh_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![refresh_id],
            conclusion: "受控续查已确认原作业终态为成功".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_refresh_report, changed) = store
            .write_diagnostic_report_without_notification(
                with_refresh.revision,
                "task-review-old-error",
                1,
                &with_refresh.plan.project_id,
                &refresh_report,
            )
            .unwrap();
        assert!(changed);
        let still_needs_native = reviewer_diagnostic_input(&with_refresh_report).unwrap();
        assert!(still_needs_native.blockers.iter().any(|blocker| {
            blocker.contains("同源同作业已确认成功") && blocker.contains("原生成功补证")
        }));

        let native_after = query_evidence(
            "SUCCESS",
            "2026-12-30T11:00:00Z",
            "legacy-error.scope",
            &"4".repeat(64),
            "native-after",
            4,
        );
        let (with_native, _) = store
            .record_query_evidence_without_notification(
                with_refresh_report.revision,
                &native_after,
                None,
            )
            .unwrap();
        let uncovered_native = reviewer_diagnostic_input(&with_native).unwrap();
        assert!(
            uncovered_native
                .blockers
                .iter()
                .any(|blocker| blocker.contains("尚未被最新排障报告覆盖"))
        );
        let native_id = with_native
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let final_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![native_id],
            conclusion: "旧作业终态已核实，且后续原生成功证据已覆盖".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (ready_document, changed) = store
            .write_diagnostic_report_without_notification(
                with_native.revision,
                "task-review-old-error",
                1,
                &with_native.plan.project_id,
                &final_report,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&ready_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_requires_controlled_refresh_chain_and_native_success_for_legacy_running() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "task-review-unregistered-running", 1).unwrap();
        store
            .create_without_notification(plan(&directory, "task-review-unregistered-running"))
            .unwrap();
        let running = query_evidence(
            "RUNNING",
            "2026-12-30T08:00:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "manual-job",
            0,
        );
        let document = store
            .write_text_artifact(
                &evidence_path(&running),
                "手工运行中证据",
                &evidence_json(&running).unwrap(),
            )
            .unwrap();
        let running_id = document.artifacts[0].id.clone();
        let other_job = query_evidence(
            "SUCCESS",
            "2026-12-30T08:05:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "other-job",
            1,
        );
        let (with_other, _) = store
            .record_query_evidence_without_notification(document.revision, &other_job, None)
            .unwrap();
        let other_id = with_other
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let other_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![other_id],
            conclusion: "其他作业成功不能解除原未决作业".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_other_report, _) = store
            .write_diagnostic_report_without_notification(
                with_other.revision,
                "task-review-unregistered-running",
                1,
                &with_other.plan.project_id,
                &other_report,
            )
            .unwrap();
        let blocked = reviewer_diagnostic_input(&with_other_report).unwrap();
        assert!(
            blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("manual-job") && blocker.contains("按原作业号"))
        );

        let manual_same_job = query_evidence(
            "SUCCESS",
            "2026-12-30T08:06:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "manual-job",
            9,
        );
        let with_manual_success = store
            .write_text_artifact(
                &evidence_path(&manual_same_job),
                "手工伪造同作业成功",
                &evidence_json(&manual_same_job).unwrap(),
            )
            .unwrap();
        let manual_success_id = with_manual_success.artifacts.last().unwrap().id.clone();
        let manual_success_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![manual_success_id],
            conclusion: "手工同作业成功不能证明原作业终态".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_manual_report, _) = store
            .write_diagnostic_report_without_notification(
                with_manual_success.revision,
                "task-review-unregistered-running",
                1,
                &with_manual_success.plan.project_id,
                &manual_success_report,
            )
            .unwrap();
        let manual_blocked = reviewer_diagnostic_input(&with_manual_report).unwrap();
        assert!(
            manual_blocked
                .blockers
                .iter()
                .any(|blocker| blocker.contains("manual-job") && blocker.contains("尚无可核实"))
        );

        let mut still_running = query_evidence(
            "RUNNING",
            "2026-12-30T08:00:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "manual-job",
            0,
        );
        still_running.error = Some("作业仍在运行，可以继续刷新查询结果".into());
        let (with_still_running, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-review-unregistered-running",
                1,
                &with_manual_report.plan.project_id,
                &still_running,
                &running_id,
            )
            .unwrap();
        assert!(changed);
        let still_running_id = with_still_running
            .artifacts
            .iter()
            .find(|artifact| artifact.relative_path == evidence_path(&still_running))
            .unwrap()
            .id
            .clone();

        let completed = query_evidence(
            "SUCCESS",
            "2026-12-30T08:00:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "manual-job",
            2,
        );
        let (with_refresh, changed) = store
            .append_unregistered_query_evidence_without_notification(
                "task-review-unregistered-running",
                1,
                &with_still_running.plan.project_id,
                &completed,
                &still_running_id,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(with_refresh.readonly_query_refresh_checks.len(), 2);
        let completed_id = with_refresh
            .artifacts
            .iter()
            .find(|artifact| artifact.relative_path == evidence_path(&completed))
            .unwrap()
            .id
            .clone();
        let refresh_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![completed_id.clone()],
            conclusion: "连续受控续查已确认原作业成功终态".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_refresh_report, _) = store
            .write_diagnostic_report_without_notification(
                with_refresh.revision,
                "task-review-unregistered-running",
                1,
                &with_refresh.plan.project_id,
                &refresh_report,
            )
            .unwrap();
        let still_needs_native = reviewer_diagnostic_input(&with_refresh_report).unwrap();
        assert!(still_needs_native.blockers.iter().any(|blocker| {
            blocker.contains("同源同作业已确认成功") && blocker.contains("原生成功补证")
        }));

        let native_after = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "manual-running.scope",
            &"8".repeat(64),
            "native-after",
            3,
        );
        let (with_native, _) = store
            .record_query_evidence_without_notification(
                with_refresh_report.revision,
                &native_after,
                None,
            )
            .unwrap();
        let native_id = with_native
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let final_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![native_id],
            conclusion: "连续续查取得终态，并已完成后续原生成功补证".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (ready_document, _) = store
            .write_diagnostic_report_without_notification(
                with_native.revision,
                "task-review-unregistered-running",
                1,
                &with_native.plan.project_id,
                &final_report,
            )
            .unwrap();
        let ready = reviewer_diagnostic_input(&ready_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn reviewer_gate_handles_unsubmitted_receipts_without_invalid_plan() {
        let directory = history_directory();
        let rejected_store = DocumentStore::at(&directory, "task-review-rejected", 1).unwrap();
        rejected_store
            .create_without_notification(plan(&directory, "task-review-rejected"))
            .unwrap();
        let mut rejected = query_evidence(
            "REJECTED",
            "2026-12-30T08:00:00Z",
            "rejected.scope",
            &"5".repeat(64),
            "ignored-job",
            0,
        );
        rejected.job_code = None;
        let rejected_document = rejected_store
            .write_text_artifact(
                &evidence_path(&rejected),
                "提交前拒绝回执",
                &evidence_json(&rejected).unwrap(),
            )
            .unwrap();
        let blocked = reviewer_diagnostic_input(&rejected_document).unwrap();
        let blocker = blocked
            .blockers
            .iter()
            .find(|blocker| blocker.contains("无有效作业号"))
            .expect("invalid receipt blocker");
        assert!(blocker.contains("核对原回执"), "{blocker}");
        assert!(!blocker.contains("重跑"), "{blocker}");

        let valid = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "rejected.scope",
            &"6".repeat(64),
            "valid-job",
            1,
        );
        let (with_valid, _) = rejected_store
            .record_query_evidence_without_notification(rejected_document.revision, &valid, None)
            .unwrap();
        let valid_id = with_valid
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let report = DiagnosticReportInput {
            evidence_artifact_ids: vec![valid_id],
            conclusion: "已重新发起并通过原生查询取证".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (ready_document, changed) = rejected_store
            .write_diagnostic_report_without_notification(
                with_valid.revision,
                "task-review-rejected",
                1,
                &with_valid.plan.project_id,
                &report,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&ready_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);

        let no_job_store = DocumentStore::at(&directory, "task-review-no-job-error", 1).unwrap();
        no_job_store
            .create_without_notification(plan(&directory, "task-review-no-job-error"))
            .unwrap();
        let mut no_job_error = query_evidence(
            "ERROR",
            "2026-12-30T08:00:00Z",
            "no-job-error.scope",
            &"7".repeat(64),
            "placeholder-job",
            0,
        );
        no_job_error.job_code = None;
        no_job_error.error = Some("查询异常".into());
        let no_job_document = no_job_store
            .write_text_artifact(
                &evidence_path(&no_job_error),
                "无作业号异常回执",
                &evidence_json(&no_job_error).unwrap(),
            )
            .unwrap();
        let blocked = reviewer_diagnostic_input(&no_job_document).unwrap();
        let blocker = blocked
            .blockers
            .iter()
            .find(|blocker| blocker.contains("无有效作业号"))
            .expect("no-job error blocker");
        assert!(blocker.contains("核对原回执"), "{blocker}");
        assert!(!blocker.contains("重跑"), "{blocker}");

        let no_job_recovery = query_evidence(
            "SUCCESS",
            "2026-12-30T09:00:00Z",
            "no-job-error.scope",
            &"7".repeat(64),
            "native-no-job-recovery",
            1,
        );
        let (with_recovery, _) = no_job_store
            .record_query_evidence_without_notification(
                no_job_document.revision,
                &no_job_recovery,
                None,
            )
            .unwrap();
        let recovery_id = with_recovery
            .readonly_query_evidence
            .last()
            .unwrap()
            .artifact_id
            .clone();
        let recovery_report = DiagnosticReportInput {
            evidence_artifact_ids: vec![recovery_id],
            conclusion: "核对原回执并重新取得原生成功证据".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (ready_document, changed) = no_job_store
            .write_diagnostic_report_without_notification(
                with_recovery.revision,
                "task-review-no-job-error",
                1,
                &with_recovery.plan.project_id,
                &recovery_report,
            )
            .unwrap();
        assert!(changed);
        let ready = reviewer_diagnostic_input(&ready_document).unwrap();
        assert!(ready.blockers.is_empty(), "{:?}", ready.blockers);
    }

    #[test]
    fn evidence_budget_is_checked_before_installing_orphan_files() {
        let directory = history_directory();
        let store =
            DocumentStore::at(&directory, "task-limit", 1).expect("create diagnostic store");
        let (mut document, _) = store
            .create_without_notification(plan(&directory, "task-limit"))
            .unwrap();
        for index in 0..32 {
            document = store
                .write_text_artifact(&format!("note-{index}.txt"), "说明", "内容")
                .unwrap();
            assert_eq!(document.artifacts.len(), index + 1);
        }
        let running = evidence("RUNNING");
        let json_path = evidence_path(&running);
        let markdown_path = format!(
            "agentterm-readonly-query-{}.md",
            hash(evidence_json(&running).unwrap().as_bytes())
        );
        let result =
            store.record_query_evidence_without_notification(document.revision, &running, None);
        assert!(result.is_err());
        assert!(!directory.join(json_path).exists());
        assert!(!directory.join(markdown_path).exists());
        assert_eq!(store.snapshot().unwrap().revision, document.revision);
    }
}
