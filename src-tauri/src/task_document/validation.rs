//! Validation rules for task documents: plans, attempts, team events,
//! process identities, session links, evidence digests and artifact records.
//!
//! Extracted verbatim from `task_document.rs`; the parent keeps the document
//! types, store operations and journal encoding.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::diagnostic::document_involves_diagnostics;
use super::{
    Artifact, Assignment, AttemptEvent, AttemptState, AuthorizationRecord, DiagnosticReportRecord,
    Document, EVIDENCE_CHECKER_VERSION, EvidenceGate, ExternalReceipt, FILE_LIMIT,
    MANUAL_VERIFIED_FAILED, MANUAL_VERIFIED_SUCCEEDED, ManualDecisionKind, ManualReconciliation,
    ManualReleaseDecision, ProcessIdentity, ReadonlyQueryEvidenceOrigin,
    ReadonlyQueryEvidenceRegistration, ReadonlyQueryRefreshCheck, SessionLink,
    TEAM_EVIDENCE_CHECKER_VERSION, TaskPlan, TaskSourceIdentity, hash, invalid, io_error,
    safe_relative, text,
};

fn valid_sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn is_team_step(step_id: &str) -> bool {
    matches!(
        step_id,
        "planner" | "agent-1" | "agent-2" | "agent-3" | "agent-4" | "team-reviewer"
    )
}

fn is_team_document(document: &Document) -> bool {
    document
        .events
        .iter()
        .any(|event| event.team.is_some() || is_team_step(&event.step_id))
}

fn valid_evidence_gate(evidence: &EvidenceGate) -> bool {
    text(&evidence.checker_version, 120)
        && evidence.generated_at_ms > 0
        && evidence.worker_passed
        && evidence.reviewer_passed
        && [
            &evidence.plan_sha256,
            &evidence.attempt_sha256,
            &evidence.artifact_sha256,
        ]
        .iter()
        .all(|value| valid_sha(value))
}

fn manual_completion_checker_allowed(evidence: &EvidenceGate, document: &Document) -> bool {
    if evidence.checker_version == EVIDENCE_CHECKER_VERSION {
        true
    } else if evidence.checker_version == TEAM_EVIDENCE_CHECKER_VERSION {
        is_team_document(document)
    } else {
        false
    }
}

fn evidence_matches_plan_and_artifact_prefix(
    evidence: &EvidenceGate,
    document: &Document,
    prefix_len: u64,
) -> bool {
    let Ok(prefix_len) = usize::try_from(prefix_len) else {
        return false;
    };
    let Some(artifacts) = document.artifacts.get(..prefix_len) else {
        return false;
    };
    let Ok(plan) = serde_json::to_vec(&document.plan) else {
        return false;
    };
    // Match evidence_gate and evidence_valid_document: each artifact is
    // serialized to bytes before the vector itself is hashed.
    let Ok(artifacts) = artifacts
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let Ok(artifacts) = serde_json::to_vec(&artifacts) else {
        return false;
    };
    evidence.plan_sha256 == hash(&plan) && evidence.artifact_sha256 == hash(&artifacts)
}

#[derive(Serialize)]
struct TeamReviewInput<'a> {
    plan: &'a TaskPlan,
    events: Vec<&'a AttemptEvent>,
    artifacts: &'a [Artifact],
    reply: Option<&'a str>,
}

#[derive(Serialize)]
struct TeamReviewInputV2<'a> {
    version: u32,
    plan: &'a TaskPlan,
    source: &'a Option<TaskSourceIdentity>,
    events: Vec<&'a AttemptEvent>,
    artifacts: &'a [Artifact],
    authorizations: &'a [AuthorizationRecord],
    external_receipts: &'a [ExternalReceipt],
    readonly_query_evidence: &'a [ReadonlyQueryEvidenceRegistration],
    #[serde(skip_serializing_if = "Option::is_none")]
    readonly_query_refresh_checks: Option<&'a [ReadonlyQueryRefreshCheck]>,
    diagnostic_reports: &'a [DiagnosticReportRecord],
    reply: Option<&'a str>,
}

/// Canonical digest of everything the final reviewer is allowed to rely on:
/// immutable plan, complete prior event prefix, registered artifact manifest
/// and the optional reply that started this review attempt.
pub(crate) fn team_review_input_sha256(
    document: &Document,
    before_sequence: u64,
    reply: Option<&str>,
) -> Result<String, String> {
    let events = document
        .events
        .iter()
        .filter(|event| event.sequence < before_sequence)
        .collect();
    let input = TeamReviewInput {
        plan: &document.plan,
        events,
        artifacts: &document.artifacts,
        reply,
    };
    Ok(hash(&serde_json::to_vec(&input).map_err(io_error)?))
}

pub(crate) fn team_review_input_sha256_v2(
    document: &Document,
    before_sequence: u64,
    reply: Option<&str>,
) -> Result<String, String> {
    let events = document
        .events
        .iter()
        .filter(|event| event.sequence < before_sequence)
        .collect();
    let input = TeamReviewInputV2 {
        version: 2,
        plan: &document.plan,
        source: &document.source,
        events,
        artifacts: &document.artifacts,
        authorizations: &document.authorizations,
        external_receipts: &document.external_receipts,
        readonly_query_evidence: &document.readonly_query_evidence,
        readonly_query_refresh_checks: (!document.readonly_query_refresh_checks.is_empty())
            .then_some(document.readonly_query_refresh_checks.as_slice()),
        diagnostic_reports: &document.diagnostic_reports,
        reply,
    };
    Ok(hash(&serde_json::to_vec(&input).map_err(io_error)?))
}

pub(super) fn team_review_input_matches(
    document: &Document,
    before_sequence: u64,
    reply: Option<&str>,
    bound: &str,
) -> bool {
    if document_involves_diagnostics(document) {
        return team_review_input_sha256_v2(document, before_sequence, reply)
            .is_ok_and(|current| current == bound);
    }
    team_review_input_sha256_v2(document, before_sequence, reply)
        .is_ok_and(|current| current == bound)
        || team_review_input_sha256(document, before_sequence, reply)
            .is_ok_and(|current| current == bound)
}

pub(super) fn validate_authorization(record: &AuthorizationRecord) -> Result<(), String> {
    if !text(&record.authorization_id, 160)
        || !text(&record.idempotency_key, 240)
        || !text(&record.user, 240)
        || !text(&record.object, 4096)
        || !text(&record.action, 240)
        || !text(&record.scope, 4096)
        || !valid_sha(&record.artifact_binding_sha256)
        || record.granted_at_ms == 0
        || record
            .expires_at_ms
            .is_some_and(|value| value <= record.granted_at_ms)
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn validate_external_receipt(receipt: &ExternalReceipt) -> Result<(), String> {
    if !text(&receipt.receipt_id, 160)
        || !text(&receipt.operation_kind, 120)
        || !text(&receipt.external_system, 240)
        || !text(&receipt.external_object, 4096)
        || !text(&receipt.action, 240)
        || !text(&receipt.authorization_id, 160)
        || !text(&receipt.idempotency_key, 240)
        || !matches!(
            receipt.operation_kind.as_str(),
            "teambition_create" | "teambition_status_update" | "knowledge_candidate"
        )
        || !matches!(receipt.status.as_str(), "SUCCEEDED" | "FAILED" | "UNKNOWN")
        || (receipt.awaiting_result && receipt.status != "UNKNOWN")
        || (receipt.verified_execution && receipt.status != "SUCCEEDED")
        || !text(&receipt.detail, 4096)
        || !valid_sha(&receipt.artifact_binding_sha256)
        || receipt.recorded_at_ms == 0
    {
        return Err(invalid());
    }
    if let Some(manual_reconciliation) = &receipt.manual_reconciliation {
        validate_manual_reconciliation(manual_reconciliation)?;
        if receipt.status != "UNKNOWN"
            || receipt.verified_execution
            || manual_reconciliation.recorded_at_ms < receipt.recorded_at_ms
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(crate) fn validate_manual_reconciliation_input(
    result: &str,
    basis: &str,
) -> Result<(), String> {
    if !matches!(result, MANUAL_VERIFIED_SUCCEEDED | MANUAL_VERIFIED_FAILED) {
        return Err("人工核实结论无效，只接受明确的人工成功或失败结论".into());
    }
    if !text(basis, 4096) {
        return Err("人工核实依据必须非空、不超过4096字节且不含禁止控制字符".into());
    }
    Ok(())
}

pub(super) fn validate_manual_reconciliation(
    reconciliation: &ManualReconciliation,
) -> Result<(), String> {
    if validate_manual_reconciliation_input(&reconciliation.result, &reconciliation.basis).is_err()
        || reconciliation.recorded_at_ms == 0
    {
        return Err(invalid());
    }
    Ok(())
}

fn validate_query_registration(
    registration: &ReadonlyQueryEvidenceRegistration,
    document: &Document,
    prior: &std::collections::HashMap<&str, &ReadonlyQueryEvidenceRegistration>,
) -> Result<(), String> {
    if !valid_sha(&registration.artifact_id)
        || !crate::data_mcp::valid_job_code(&registration.job_code)
    {
        return Err(invalid());
    }
    let artifact = document
        .artifacts
        .iter()
        .find(|artifact| artifact.id == registration.artifact_id)
        .ok_or_else(invalid)?;
    if artifact.relative_path != format!("agentterm-readonly-query-{}.json", artifact.sha256) {
        return Err(invalid());
    }
    match (
        registration.origin,
        registration.parent_artifact_id.as_deref(),
    ) {
        (ReadonlyQueryEvidenceOrigin::Query, None) => Ok(()),
        (ReadonlyQueryEvidenceOrigin::Refresh, Some(parent_id)) => {
            let parent = prior.get(parent_id).ok_or_else(invalid)?;
            if parent.job_code != registration.job_code {
                return Err(invalid());
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}

fn validate_query_refresh_check(
    check: &ReadonlyQueryRefreshCheck,
    document: &Document,
    artifact_positions: &std::collections::HashMap<&str, usize>,
    registrations: &std::collections::HashMap<&str, &ReadonlyQueryEvidenceRegistration>,
) -> Result<(), String> {
    if !valid_sha(&check.parent_artifact_id)
        || !valid_sha(&check.artifact_id)
        || check.parent_artifact_id == check.artifact_id
        || !crate::data_mcp::valid_job_code(&check.job_code)
        || registrations.contains_key(check.parent_artifact_id.as_str())
        || registrations.contains_key(check.artifact_id.as_str())
    {
        return Err(invalid());
    }
    let parent_position = *artifact_positions
        .get(check.parent_artifact_id.as_str())
        .ok_or_else(invalid)?;
    let artifact_position = *artifact_positions
        .get(check.artifact_id.as_str())
        .ok_or_else(invalid)?;
    if parent_position >= artifact_position {
        return Err(invalid());
    }
    for artifact_id in [&check.parent_artifact_id, &check.artifact_id] {
        let artifact = document
            .artifacts
            .iter()
            .find(|artifact| artifact.id == *artifact_id)
            .ok_or_else(invalid)?;
        if artifact.relative_path != format!("agentterm-readonly-query-{}.json", artifact.sha256) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn validate_diagnostic_report_record(
    record: &DiagnosticReportRecord,
    document: &Document,
) -> Result<(), String> {
    if !valid_sha(&record.artifact_id)
        || !record.pending_review
        || !text(&record.conclusion, 4096)
        || record.limitations.len() > 16
        || record.pending_items.len() > 16
        || record.evidence_artifact_ids.is_empty()
        || record.evidence_artifact_ids.len() > 16
        || !record
            .evidence_artifact_ids
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    {
        return Err(invalid());
    }
    for item in record.limitations.iter().chain(record.pending_items.iter()) {
        if !text(item, 1024) {
            return Err(invalid());
        }
    }
    let artifact = document
        .artifacts
        .iter()
        .find(|artifact| artifact.id == record.artifact_id)
        .ok_or_else(invalid)?;
    if artifact.relative_path != format!("agentterm-diagnostic-report-{}.md", artifact.sha256) {
        return Err(invalid());
    }
    for evidence_id in &record.evidence_artifact_ids {
        let evidence = document
            .artifacts
            .iter()
            .find(|artifact| artifact.id == *evidence_id)
            .ok_or_else(invalid)?;
        if evidence.relative_path != format!("agentterm-readonly-query-{}.json", evidence.sha256) {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn evidence_valid_document(document: &Document, checker_version: &str) -> bool {
    if checker_version == EVIDENCE_CHECKER_VERSION && document_involves_diagnostics(document) {
        return false;
    }
    let Some(evidence) = &document.evidence else {
        return false;
    };
    if evidence.checker_version != checker_version
        || evidence.generated_at_ms == 0
        || !evidence.worker_passed
        || !evidence.reviewer_passed
    {
        return false;
    }
    let Ok(plan) = serde_json::to_vec(&document.plan) else {
        return false;
    };
    let Ok(attempts) = document
        .events
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let Ok(artifacts) = document
        .artifacts
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    evidence.plan_sha256 == hash(&plan)
        && evidence.attempt_sha256 == hash(&serde_json::to_vec(&attempts).unwrap_or_default())
        && evidence.artifact_sha256 == hash(&serde_json::to_vec(&artifacts).unwrap_or_default())
}

pub(super) fn evidence_valid_for_document(document: &Document) -> bool {
    let team = is_team_document(document);
    let checker_version = if team {
        TEAM_EVIDENCE_CHECKER_VERSION
    } else {
        EVIDENCE_CHECKER_VERSION
    };
    evidence_valid_document(document, checker_version) && (!team || team_chain_valid(document))
}

pub fn validate_new_plan(plan: &TaskPlan) -> Result<(), String> {
    validate_plan(plan)?;
    validate_roots(plan)?;
    Ok(())
}

pub(crate) fn validate_source_identity(source: &TaskSourceIdentity) -> Result<(), String> {
    match source {
        TaskSourceIdentity::Teambition(source) => {
            let valid_segment = |value: &str| {
                !value.is_empty()
                    && value.len() <= 80
                    && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
            };
            if !text(&source.board_task_id, 1024)
                || source.source_system != "teambition"
                || !valid_segment(&source.source_organization_id)
                || !valid_segment(&source.source_project_id)
                || !valid_segment(&source.source_task_id)
                || !text(&source.title, 8192)
                || source.description.as_ref().is_some_and(|description| {
                    description.is_empty()
                        || description.len() > 64 * 1024
                        || description.contains('\0')
                })
            {
                return Err("来源任务身份无效或超出范围".into());
            }
            if serde_json::to_vec(source).map_err(|_| invalid())?.len() > 128 * 1024 {
                return Err("来源任务资料序列化后超出 128 KiB 上限".into());
            }
        }
        TaskSourceIdentity::GitHub(source) => {
            crate::github_issue::validate_issue_source(source)?;
        }
    }
    Ok(())
}

pub(super) fn validate_plan(plan: &TaskPlan) -> Result<(), String> {
    if !text(&plan.task_id, 1024)
        || plan.generation == 0
        || !text(&plan.project_id, 4096)
        || !text(&plan.goal, 8192)
        || !text(&plan.owner, 120)
        || !text(&plan.scope, 4096)
        || !text(&plan.output_dir, 4096)
        || plan.steps.len() != 2
        || plan.steps[0].id != "worker"
        || plan.steps[1].id != "reviewer"
        || plan
            .steps
            .iter()
            .any(|step| !text(&step.title, 240) || !text(&step.assignee, 120))
    {
        return Err(invalid());
    }
    Ok(())
}
pub(super) fn validate_roots(plan: &TaskPlan) -> Result<PathBuf, String> {
    let project = Path::new(&plan.project_id);
    let output = Path::new(&plan.output_dir);
    if !project.is_absolute()
        || !output.is_absolute()
        || !project.is_dir()
        || !output.is_dir()
        || project.canonicalize().map_err(io_error)? != project
        || output.canonicalize().map_err(io_error)? != output
        || !output.starts_with(project)
    {
        return Err("产物目录须是项目内已存在且未改变的真实目录".into());
    }
    Ok(output.to_path_buf())
}
/// Automatic assignments are ordered and bounded: 1-4 items, each with
/// non-blank bounded text, and titles must be unique within the list.
pub(crate) fn validate_assignments(items: &[Assignment]) -> Result<(), String> {
    if items.is_empty() || items.len() > 4 {
        return Err("分工数量必须为1至4项".into());
    }
    let mut titles = std::collections::HashSet::new();
    for item in items {
        if !text(&item.title, 240) || !text(&item.assignee, 120) || !text(&item.acceptance, 480) {
            return Err("分工标题、负责人和验收条件须非空、不超限且不含控制字符".into());
        }
        if !titles.insert(item.title.as_str()) {
            return Err("分工标题不能重复".into());
        }
    }
    Ok(())
}

/// Maps each step to its stable attempt role segment. Legacy controlled
/// relay roles are `0`/`1`; automatic roles are `2` through `7`.
fn role_for_step(step_id: &str) -> Option<(&'static str, bool)> {
    match step_id {
        "worker" => Some(("0", false)),
        "reviewer" => Some(("1", false)),
        "planner" => Some(("2", true)),
        "agent-1" => Some(("3", true)),
        "agent-2" => Some(("4", true)),
        "agent-3" => Some(("5", true)),
        "agent-4" => Some(("6", true)),
        "team-reviewer" => Some(("7", true)),
        _ => None,
    }
}

fn valid_session_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn validate_team_event(event: &AttemptEvent) -> Result<(), String> {
    let team = event.team.as_ref().ok_or_else(invalid)?;
    let start = event.state == AttemptState::Running;
    let planner = event.step_id == "planner";
    let reviewer = event.step_id == "team-reviewer";
    // A user reply belongs only to a continuation start, never to a result.
    if let Some(reply) = &team.reply
        && (!start || !text(reply, 1024))
    {
        return Err(invalid());
    }
    if let Some(input_sha256) = &team.input_sha256
        && (!start || !reviewer || !valid_sha(input_sha256))
    {
        return Err(invalid());
    }
    match event.state {
        AttemptState::Running => {
            if team.session_hash.is_some() || !team.assignments.is_empty() {
                return Err(invalid());
            }
        }
        AttemptState::Unknown => {
            if team.session_hash.is_some()
                || !team.assignments.is_empty()
                || team.input_sha256.is_some()
            {
                return Err(invalid());
            }
        }
        AttemptState::Reported | AttemptState::Blocked | AttemptState::Failed => {
            // Every parsed report carries the session digest for duplicate
            // detection; the original session identifier is never journaled.
            if (event.state == AttemptState::Failed && !reviewer)
                || !team.session_hash.as_deref().is_some_and(valid_session_hash)
                || team.input_sha256.is_some()
            {
                return Err(invalid());
            }
            if planner && event.state == AttemptState::Reported {
                validate_assignments(&team.assignments)?;
            } else if !team.assignments.is_empty() {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

#[derive(Debug)]
struct TeamProgress {
    last_step: Option<String>,
    last_state: Option<AttemptState>,
    next_step: Option<String>,
    complete: bool,
}

fn validate_team_prefix(document: &Document) -> Result<TeamProgress, String> {
    if document.events.is_empty() {
        return Ok(TeamProgress {
            last_step: None,
            last_state: None,
            next_step: Some("planner".into()),
            complete: false,
        });
    }
    if document
        .events
        .iter()
        .any(|event| event.team.is_none() || !is_team_step(&event.step_id))
    {
        return Err(invalid());
    }
    let mut seen_attempts = std::collections::HashSet::new();
    let mut seen_sessions = std::collections::HashSet::new();
    let mut expected = "planner".to_string();
    let mut agent_count: Option<usize> = None;
    let mut waiting_reply_for: Option<String> = None;
    let mut reply_rounds = 0_usize;
    let mut last_step = None;
    let mut last_state = None;
    let mut complete = false;
    let mut index = 0_usize;
    while index < document.events.len() {
        let start = &document.events[index];
        let result = document.events.get(index + 1).ok_or_else(invalid)?;
        validate_event(start, &document.plan)?;
        validate_event(result, &document.plan)?;
        if start.state != AttemptState::Running
            || result.step_id != start.step_id
            || result.attempt_id != start.attempt_id
            || result.sequence != start.sequence.checked_add(1).ok_or_else(invalid)?
            || result.state == AttemptState::Running
            || !seen_attempts.insert(start.attempt_id.as_str())
        {
            return Err(invalid());
        }
        let start_team = start.team.as_ref().ok_or_else(invalid)?;
        let result_team = result.team.as_ref().ok_or_else(invalid)?;
        if start.step_id != expected {
            return Err(invalid());
        }
        if let Some(blocked_step) = waiting_reply_for.take() {
            if start.step_id != blocked_step || start_team.reply.is_none() {
                return Err(invalid());
            }
        } else if start_team.reply.is_some() {
            return Err(invalid());
        }
        if start_team.reply.is_some() {
            reply_rounds += 1;
            if reply_rounds > 4 {
                return Err(invalid());
            }
        }
        if start.stop.as_ref().is_some_and(|stop| stop.requested)
            && matches!(result.state, AttemptState::Reported | AttemptState::Blocked)
        {
            return Err(invalid());
        }
        match result.state {
            AttemptState::Running => return Err(invalid()),
            AttemptState::Unknown => {
                if result_team.session_hash.is_some() || result_team.input_sha256.is_some() {
                    return Err(invalid());
                }
            }
            AttemptState::Reported | AttemptState::Blocked | AttemptState::Failed => {
                let Some(session) = result_team.session_hash.as_deref() else {
                    return Err(invalid());
                };
                if !valid_session_hash(session) || !seen_sessions.insert(session) {
                    return Err(invalid());
                }
                if !result.stop.as_ref().is_some_and(|stop| stop.confirmed) {
                    return Err(invalid());
                }
            }
        }
        if result.state == AttemptState::Failed && start.step_id != "team-reviewer" {
            return Err(invalid());
        }
        last_step = Some(start.step_id.clone());
        last_state = Some(result.state);
        match result.state {
            AttemptState::Blocked => {
                waiting_reply_for = Some(start.step_id.clone());
            }
            AttemptState::Reported => match start.step_id.as_str() {
                "planner" => {
                    validate_assignments(&result_team.assignments)?;
                    agent_count = Some(result_team.assignments.len());
                    expected = "agent-1".into();
                }
                step if step.starts_with("agent-") => {
                    let Some(count) = agent_count else {
                        return Err(invalid());
                    };
                    let index = step
                        .strip_prefix("agent-")
                        .and_then(|value| value.parse::<usize>().ok())
                        .ok_or_else(invalid)?;
                    if index == 0 || index > count {
                        return Err(invalid());
                    }
                    expected = if index == count {
                        "team-reviewer".into()
                    } else {
                        format!("agent-{}", index + 1)
                    };
                }
                "team-reviewer" => {
                    if agent_count.is_none() {
                        return Err(invalid());
                    }
                    complete = true;
                }
                _ => return Err(invalid()),
            },
            AttemptState::Failed | AttemptState::Unknown => {
                if index + 2 != document.events.len() {
                    return Err(invalid());
                }
                expected.clear();
            }
            AttemptState::Running => {}
        }
        if complete && index + 2 != document.events.len() {
            return Err(invalid());
        }
        index += 2;
    }
    Ok(TeamProgress {
        last_step,
        last_state,
        next_step: if complete { None } else { Some(expected) },
        complete,
    })
}

pub(crate) fn team_next_step(document: &Document, reply: Option<&str>) -> Result<String, String> {
    let progress = validate_team_prefix(document)?;
    let reply_rounds = document
        .events
        .iter()
        .filter(|event| event.team.as_ref().is_some_and(|team| team.reply.is_some()))
        .count();
    if reply.is_some() && reply_rounds >= 4 {
        return Err(invalid());
    }
    match (progress.last_state, reply) {
        (None, None) => Ok("planner".into()),
        (None, Some(_)) => Err(invalid()),
        (Some(AttemptState::Blocked), Some(_)) => {
            if progress.complete {
                return Err(invalid());
            }
            progress.last_step.ok_or_else(invalid)
        }
        (Some(AttemptState::Blocked), None) => Err(invalid()),
        (Some(AttemptState::Reported), None) => {
            if progress.complete {
                Err(invalid())
            } else {
                progress.next_step.ok_or_else(invalid)
            }
        }
        (Some(AttemptState::Reported), Some(_)) => Err(invalid()),
        _ => Err(invalid()),
    }
}

pub(super) fn team_chain_valid(document: &Document) -> bool {
    let Ok(progress) = validate_team_prefix(document) else {
        return false;
    };
    if !progress.complete || document.events.len() < 2 {
        return false;
    }
    let start = &document.events[document.events.len() - 2];
    let result = &document.events[document.events.len() - 1];
    if start.step_id != "team-reviewer"
        || start.state != AttemptState::Running
        || result.step_id != "team-reviewer"
        || result.state != AttemptState::Reported
    {
        return false;
    }
    let Some(team) = start.team.as_ref() else {
        return false;
    };
    let Some(bound) = team.input_sha256.as_deref() else {
        return false;
    };
    if !valid_sha(bound) {
        return false;
    }
    team_review_input_matches(document, start.sequence, team.reply.as_deref(), bound)
}

pub(super) fn validate_event(event: &AttemptEvent, plan: &TaskPlan) -> Result<(), String> {
    let parts: Vec<&str> = event.attempt_id.split(':').collect();
    let Some((role, automatic)) = role_for_step(&event.step_id) else {
        return Err(invalid());
    };
    if parts.len() != 3
        || parts[0].parse::<u64>().ok() != Some(plan.generation)
        || !text(&event.summary, if automatic { 2048 } else { 8192 })
    {
        return Err(invalid());
    }
    let revision = parts[1].parse::<u64>().map_err(|_| invalid())?;
    let end = event.state != AttemptState::Running;
    let sequence = revision
        .checked_mul(2)
        .and_then(|v| v.checked_add(u64::from(end)))
        .ok_or_else(invalid)?;
    let id = format!(
        "{}:{}",
        event.attempt_id,
        if end { "result" } else { "start" }
    );
    if revision == 0 || parts[2] != role || event.sequence != sequence || event.id != id {
        return Err(invalid());
    }
    if automatic {
        validate_team_event(event)?;
    } else if event.team.is_some() {
        return Err(invalid());
    }
    if let Some(identity) = &event.process_identity {
        if event.state != AttemptState::Running {
            return Err(invalid());
        }
        validate_process_identity(identity)?;
    }
    if let Some(stop) = &event.stop
        && (!text(&stop.reason, 240)
            || (event.state == AttemptState::Running && (!stop.requested || stop.confirmed))
            || (stop.confirmed && !end))
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn validate_process_identity(identity: &ProcessIdentity) -> Result<(), String> {
    if identity.pid == 0
        || !text(&identity.executable, 4096)
        || identity
            .start_token
            .as_deref()
            .is_some_and(|value| !text(value, 256))
    {
        return Err(invalid());
    }
    Ok(())
}
pub(super) fn validate_session_link(link: &SessionLink) -> Result<(), String> {
    if !text(&link.id, 256)
        || !text(&link.tool_id, 120)
        || !text(&link.tool_name, 240)
        || !text(&link.project_path, 4096)
    {
        return Err(invalid());
    }
    let path = Path::new(&link.project_path);
    if !path.is_absolute() || !path.is_dir() || path.canonicalize().map_err(io_error)? != path {
        return Err("会话项目路径必须是已存在的真实目录".into());
    }
    Ok(())
}
pub(super) fn validate_document(document: &Document) -> Result<(), String> {
    validate_plan(&document.plan)?;
    if let Some(source) = &document.source {
        validate_source_identity(source)?;
        if document.plan.task_id != source.plan_task_id() {
            return Err(invalid());
        }
    }
    if document.revision == 0
        || document.events.len() > 128
        || document.artifacts.len() > 32
        || document.authorizations.len() > 32
        || document.external_receipts.len() > 64
        || document.session_link_history.len() > 32
        || document.readonly_query_evidence.len() > 32
        || document.readonly_query_refresh_checks.len() > 32
        || document.diagnostic_reports.len() > 32
        || document.manual_decisions.len() > 32
        || (document.manual_decisions.len() == 32
            && !document
                .manual_decisions
                .last()
                .is_some_and(|decision| decision.kind == ManualDecisionKind::ManualEnd))
    {
        return Err(invalid());
    }
    if let Some(evidence) = &document.evidence
        && !valid_evidence_gate(evidence)
    {
        return Err(invalid());
    }
    if let Some(link) = &document.session_link {
        validate_session_link(link)?;
        if link.project_path != document.plan.project_id {
            return Err(invalid());
        }
    }
    let mut session_ids = std::collections::HashSet::new();
    for link in document
        .session_link_history
        .iter()
        .chain(document.session_link.iter())
    {
        validate_session_link(link)?;
        if link.project_path != document.plan.project_id || !session_ids.insert(&link.id) {
            return Err(invalid());
        }
    }
    let mut previous = 0;
    let mut reply_rounds = 0;
    for event in &document.events {
        validate_event(event, &document.plan)?;
        if event.sequence <= previous {
            return Err(invalid());
        }
        previous = event.sequence;
        // All steps of one task share a single budget of four user replies.
        if event.team.as_ref().is_some_and(|team| team.reply.is_some()) {
            reply_rounds += 1;
            if reply_rounds > 4 {
                return Err(invalid());
            }
        }
    }
    let mut ids = std::collections::HashSet::new();
    let mut artifact_positions = std::collections::HashMap::new();
    let mut versions = std::collections::HashMap::new();
    for (index, artifact) in document.artifacts.iter().enumerate() {
        let next = versions.entry(&artifact.relative_path).or_insert(0_u64);
        *next += 1;
        if !safe_relative(&artifact.relative_path)
            || !text(&artifact.label, 120)
            || artifact.sha256.len() != 64
            || !artifact
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || artifact.id
                != hash(format!("{}\0{}", artifact.relative_path, artifact.sha256).as_bytes())
            || artifact.version != *next
            || artifact.bytes > FILE_LIMIT
            || !ids.insert(&artifact.id)
        {
            return Err(invalid());
        }
        artifact_positions.insert(artifact.id.as_str(), index);
    }
    let mut authorization_ids = std::collections::HashSet::new();
    let mut authorization_keys = std::collections::HashSet::new();
    for authorization in &document.authorizations {
        validate_authorization(authorization)?;
        if !authorization_ids.insert(&authorization.authorization_id)
            || !authorization_keys.insert(&authorization.idempotency_key)
        {
            return Err(invalid());
        }
    }
    let mut receipt_ids = std::collections::HashSet::new();
    let mut receipt_keys = std::collections::HashSet::new();
    for receipt in &document.external_receipts {
        validate_external_receipt(receipt)?;
        if !receipt_ids.insert(&receipt.receipt_id)
            || !receipt_keys.insert(&receipt.idempotency_key)
        {
            return Err(invalid());
        }
        let authorization = document
            .authorizations
            .iter()
            .find(|item| item.authorization_id == receipt.authorization_id)
            .ok_or_else(invalid)?;
        if authorization.object != receipt.external_object
            || authorization.action != receipt.action
            || authorization.artifact_binding_sha256 != receipt.artifact_binding_sha256
            || receipt.recorded_at_ms < authorization.granted_at_ms
            || authorization
                .expires_at_ms
                .is_some_and(|expires| receipt.recorded_at_ms > expires)
        {
            return Err(invalid());
        }
    }
    let mut registrations = std::collections::HashMap::new();
    for registration in &document.readonly_query_evidence {
        validate_query_registration(registration, document, &registrations)?;
        if registrations
            .insert(registration.artifact_id.as_str(), registration)
            .is_some()
        {
            return Err(invalid());
        }
    }
    let mut refresh_pairs = std::collections::HashSet::new();
    for refresh in &document.readonly_query_refresh_checks {
        validate_query_refresh_check(refresh, document, &artifact_positions, &registrations)?;
        if !refresh_pairs.insert((
            refresh.parent_artifact_id.as_str(),
            refresh.artifact_id.as_str(),
        )) {
            return Err(invalid());
        }
    }
    let mut report_ids = std::collections::HashSet::new();
    for report in &document.diagnostic_reports {
        validate_diagnostic_report_record(report, document)?;
        if !report_ids.insert(&report.artifact_id) {
            return Err(invalid());
        }
    }
    let mut decision_ids = std::collections::HashSet::new();
    let mut previous_decision_revision = 0;
    for decision in &document.manual_decisions {
        if decision.document_revision <= previous_decision_revision {
            return Err(invalid());
        }
        previous_decision_revision = decision.document_revision;
        validate_manual_release_decision(decision, document)?;
        if !decision_ids.insert(&decision.decision_id) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn validate_manual_release_decision(
    decision: &ManualReleaseDecision,
    document: &Document,
) -> Result<(), String> {
    if decision.task_id != document.plan.task_id
        || decision.generation != document.plan.generation
        || decision.project_id != document.plan.project_id
        || decision.document_revision == 0
        || decision.document_revision >= document.revision
        || decision.ledger_revision == 0
        || decision.decided_at_ms == 0
    {
        return Err(invalid());
    }
    if decision.decision_id != decision.calculated_decision_id().map_err(|_| invalid())? {
        return Err(invalid());
    }
    match decision.kind {
        ManualDecisionKind::ManualCompletion => {
            let Some(evidence) = decision.evidence.as_ref() else {
                return Err(invalid());
            };
            let Some(binding) = decision.artifact_binding.as_ref() else {
                return Err(invalid());
            };
            if !valid_evidence_gate(evidence)
                || !manual_completion_checker_allowed(evidence, document)
                || !binding.prefix_matches_document(document)
                || !evidence_matches_plan_and_artifact_prefix(
                    evidence,
                    document,
                    binding.prefix_len,
                )
            {
                return Err(invalid());
            }
        }
        ManualDecisionKind::ManualEnd => {
            if decision.evidence.is_some() || decision.artifact_binding.is_some() {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
