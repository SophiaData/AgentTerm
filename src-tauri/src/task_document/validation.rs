//! Validation rules for task documents: plans, attempts, team events,
//! process identities, session links, evidence digests and artifact records.
//!
//! Extracted verbatim from `task_document.rs`; the parent keeps the document
//! types, store operations and journal encoding.

use std::path::{Path, PathBuf};

use super::{
    Assignment, AttemptEvent, AttemptState, AuthorizationRecord, Document, ExternalReceipt,
    FILE_LIMIT, ProcessIdentity, SessionLink, TaskPlan, hash, invalid, io_error, safe_relative,
    text,
};

fn valid_sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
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
    Ok(())
}

pub(super) fn evidence_valid_document(document: &Document, checker_version: &str) -> bool {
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

pub fn validate_new_plan(plan: &TaskPlan) -> Result<(), String> {
    validate_plan(plan)?;
    validate_roots(plan)?;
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
    match event.state {
        AttemptState::Running => {
            if team.session_hash.is_some() || !team.assignments.is_empty() {
                return Err(invalid());
            }
        }
        AttemptState::Unknown => {
            if team.session_hash.is_some() || !team.assignments.is_empty() {
                return Err(invalid());
            }
        }
        AttemptState::Reported | AttemptState::Blocked | AttemptState::Failed => {
            // Every parsed report carries the session digest for duplicate
            // detection; the original session identifier is never journaled.
            if (event.state == AttemptState::Failed && !reviewer)
                || !team.session_hash.as_deref().is_some_and(valid_session_hash)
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
    if document.revision == 0
        || document.events.len() > 128
        || document.artifacts.len() > 32
        || document.authorizations.len() > 32
        || document.external_receipts.len() > 64
        || document.session_link_history.len() > 32
    {
        return Err(invalid());
    }
    if let Some(evidence) = &document.evidence
        && (!text(&evidence.checker_version, 120)
            || evidence.generated_at_ms == 0
            || !evidence.worker_passed
            || !evidence.reviewer_passed
            || ![
                &evidence.plan_sha256,
                &evidence.attempt_sha256,
                &evidence.artifact_sha256,
            ]
            .iter()
            .all(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            }))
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
    let mut versions = std::collections::HashMap::new();
    for artifact in &document.artifacts {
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
    Ok(())
}
