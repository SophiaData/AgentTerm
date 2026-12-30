//! Team relay: planner, ordered agent steps and final reviewer over a durable
//! team document, including bounded reply rounds.

use crate::task_document::{AttemptEvent, AttemptState, Document, DocumentStore, StopEvidence};
use crate::task_ledger::{Ledger, Phase};
use crate::task_process::{self, ProcessControl, ProcessSpec};
use std::path::PathBuf;
use std::time::Duration;

use super::model::{Plan, RelayError, ReportStatus, Ticket};
use super::protocol::stop_evidence;
use super::recovery::{ledger_error, phase, phase_from_current, recover_after_failure};
use super::runner::{ensure_stop_request, validate_plan};

/// Runs the automatic planner → ordered agents → final reviewer flow. Each
/// step gets a fresh bounded CLI process and a durable start/result pair.
/// Reports are proposals only; blocked, failed and unknown outcomes keep the
/// main-task reservation for manual follow-up.
pub(crate) fn run_team_recorded_with_control(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    store: &DocumentStore,
    control: ProcessControl,
    reply: Option<String>,
) -> Result<(), RelayError> {
    validate_plan(plan)?;
    let binary = plan.worker.resolve()?;
    let execute = |spec, timeout, event_id: &str| {
        let mut identity_error = None;
        let output = task_process::run_with_start_control(
            spec,
            timeout,
            control.clone(),
            |identity| match store.record_process_identity(event_id, identity) {
                Ok(_) => true,
                Err(error) => {
                    identity_error = Some(RelayError::Document(error));
                    false
                }
            },
            || ensure_stop_request(store, event_id),
        );
        if let Some(error) = identity_error {
            Err(error)
        } else {
            output.map_err(RelayError::Process)
        }
    };
    let result = run_team_with_binary(ledger, ticket, plan, store, binary, reply, execute);
    finish_failed_team_run(ledger, ticket, result)
}

/// Keeps the original team failure when the ledger snapshot needed for recovery
/// is unavailable; only a warning is logged in that case.
pub(super) fn finish_failed_team_run(
    ledger: &Ledger,
    ticket: &Ticket,
    result: Result<(), RelayError>,
) -> Result<(), RelayError> {
    if result.is_err() {
        match ledger.snapshot() {
            Ok(current) => {
                if let Err(error) = recover_after_failure(ledger, ticket, &current) {
                    eprintln!("AgentTerm team recovery failed: {error}");
                }
            }
            Err(error) => eprintln!(
                "AgentTerm team recovery skipped after ledger snapshot failure: {:?}",
                ledger_error(error)
            ),
        }
    }
    result
}

/// Reports a failed team step start; a failed ledger snapshot must not replace
/// the original document error.
pub(super) fn recover_failed_team_start(
    ledger: &Ledger,
    ticket: &Ticket,
    error: String,
) -> RelayError {
    match ledger.snapshot() {
        Ok(latest) => {
            if phase(ledger, ticket, &latest, Phase::RecoveryRequired).is_err() {
                eprintln!("AgentTerm team start failed to record recovery phase");
            }
        }
        Err(snapshot_error) => eprintln!(
            "AgentTerm team start recovery skipped after ledger snapshot failure: {:?}",
            ledger_error(snapshot_error)
        ),
    }
    RelayError::Document(error)
}

fn team_role_number(step_id: &str) -> Option<&'static str> {
    match step_id {
        "planner" => Some("2"),
        "agent-1" => Some("3"),
        "agent-2" => Some("4"),
        "agent-3" => Some("5"),
        "agent-4" => Some("6"),
        "team-reviewer" => Some("7"),
        _ => None,
    }
}

pub(crate) fn team_role_number_for_command(step_id: &str) -> Result<&'static str, String> {
    team_role_number(step_id).ok_or_else(|| "团队步骤名称无效".into())
}

pub(super) fn team_next_step(
    document: &Document,
    reply: Option<&str>,
) -> Result<String, RelayError> {
    let latest = document
        .events
        .iter()
        .filter(|event| event.team.is_some())
        .max_by_key(|event| event.sequence);
    let Some(latest) = latest else {
        if reply.is_some() || !document.events.is_empty() {
            return Err(RelayError::InvalidPlan);
        }
        return Ok("planner".into());
    };
    if document.events.iter().any(|event| event.team.is_none()) {
        return Err(RelayError::InvalidPlan);
    }
    let replies = document
        .events
        .iter()
        .filter(|event| event.team.as_ref().is_some_and(|team| team.reply.is_some()))
        .count();
    if reply.is_some() && replies >= 4 {
        return Err(RelayError::InvalidPlan);
    }
    match latest.state {
        AttemptState::Blocked => {
            if reply.is_none() {
                return Err(RelayError::InvalidPlan);
            }
            Ok(latest.step_id.clone())
        }
        AttemptState::Reported => {
            // A user reply answers the latest blocked attempt only. It must not
            // be carried into the next step as an unprompted Q&A round.
            if reply.is_some() {
                return Err(RelayError::InvalidPlan);
            }
            if latest.step_id == "planner" {
                let count = latest
                    .team
                    .as_ref()
                    .map_or(0, |team| team.assignments.len());
                if count == 0 {
                    return Err(RelayError::InvalidPlan);
                }
                return Ok("agent-1".into());
            }
            if let Some(index) = latest
                .step_id
                .strip_prefix("agent-")
                .and_then(|value| value.parse::<usize>().ok())
            {
                let count = document
                    .events
                    .iter()
                    .find(|event| {
                        event.step_id == "planner" && event.state == AttemptState::Reported
                    })
                    .and_then(|event| event.team.as_ref())
                    .map_or(0, |team| team.assignments.len());
                if index < count {
                    return Ok(format!("agent-{}", index + 1));
                }
                return Ok("team-reviewer".into());
            }
            Err(RelayError::InvalidPlan)
        }
        AttemptState::Failed | AttemptState::Unknown | AttemptState::Running => {
            Err(RelayError::InvalidPlan)
        }
    }
}

pub(crate) fn team_next_step_for_command(
    document: &Document,
    reply: Option<&str>,
) -> Result<String, String> {
    team_next_step(document, reply).map_err(|error| format!("团队步骤状态不允许继续：{error:?}"))
}

pub(super) fn run_team_with_binary(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    store: &DocumentStore,
    binary: PathBuf,
    initial_reply: Option<String>,
    mut execute: impl FnMut(ProcessSpec, Duration, &str) -> Result<Vec<u8>, RelayError>,
) -> Result<(), RelayError> {
    let before = ledger.snapshot().map_err(ledger_error)?;
    let active = before.active.as_ref().ok_or(RelayError::Stale)?;
    let cwd = plan
        .project_dir
        .canonicalize()
        .map_err(|_| RelayError::InvalidPlan)?;
    if before.generation != ticket.generation
        || before.revision != ticket.revision
        || active.task_id != ticket.task_id
        || active.owner_id != ticket.owner_id
        || !matches!(
            active.phase,
            Phase::Reserved | Phase::RecoveredReserved | Phase::WaitingInput
        )
        || active.project_id != cwd.to_string_lossy()
    {
        return Err(RelayError::Stale);
    }
    let mut current = before;
    let mut reply = initial_reply;
    let mut seen_hashes = std::collections::HashSet::new();
    for event in store.snapshot().map_err(RelayError::Document)?.events {
        if let Some(hash) = event.team.and_then(|team| team.session_hash) {
            seen_hashes.insert(hash);
        }
    }
    loop {
        let document = store.snapshot().map_err(RelayError::Document)?;
        let step = team_next_step(&document, reply.as_deref())?;
        current = phase(
            ledger,
            ticket,
            &current,
            if step == "team-reviewer" {
                Phase::Verifying
            } else {
                Phase::Running
            },
        )?;
        let role = team_role_number(&step).ok_or(RelayError::InvalidPlan)?;
        let dispatch = format!("{}:{}:{}", ticket.generation, current.revision, role);
        let prompt =
            crate::task_team::prompt(ticket, &document, &step, &dispatch, reply.as_deref())?;
        let event_sequence = current
            .revision
            .checked_mul(2)
            .ok_or(RelayError::InvalidPlan)?;
        let start_event = AttemptEvent {
            id: format!("{dispatch}:start"),
            sequence: event_sequence,
            attempt_id: dispatch.clone(),
            step_id: step.clone(),
            state: AttemptState::Running,
            summary: "已记录团队步骤执行意图，等待进程结果".into(),
            process_identity: None,
            stop: None,
            team: Some(crate::task_document::TeamRecord {
                assignments: Vec::new(),
                reply: reply.clone(),
                session_hash: None,
            }),
        };
        if let Err(error) = store.record(start_event) {
            return Err(recover_failed_team_start(ledger, ticket, error));
        }
        let event_id = format!("{dispatch}:start");
        let output = execute(
            plan.worker.spec(&binary, &cwd, prompt),
            plan.timeout,
            &event_id,
        );
        let parsed = output.and_then(|bytes| {
            crate::task_team::parse(plan.worker, &bytes, ticket, &step, &dispatch)
        });
        let (status, summary, assignments, session_hash) = match parsed {
            Ok(parsed) if seen_hashes.insert(parsed.3.clone()) => parsed,
            Ok(_) => {
                let error = RelayError::ReusedSession;
                let _ = phase_from_current(ledger, ticket, Phase::RecoveryRequired)?;
                store
                    .record(AttemptEvent {
                        id: format!("{dispatch}:result"),
                        sequence: event_sequence + 1,
                        attempt_id: dispatch,
                        step_id: step.clone(),
                        state: AttemptState::Unknown,
                        summary: "团队会话身份重复，结果待核实".into(),
                        process_identity: None,
                        stop: Some(stop_evidence(&error)),
                        team: Some(Default::default()),
                    })
                    .map_err(RelayError::Document)?;
                return Ok(());
            }
            Err(error) => {
                let snapshot = ledger.snapshot().map_err(ledger_error)?;
                let _ = phase(ledger, ticket, &snapshot, Phase::RecoveryRequired)?;
                store
                    .record(AttemptEvent {
                        id: format!("{dispatch}:result"),
                        sequence: event_sequence + 1,
                        attempt_id: dispatch,
                        step_id: step.clone(),
                        state: AttemptState::Unknown,
                        summary: format!("团队结果待核实：{error:?}"),
                        process_identity: None,
                        stop: Some(stop_evidence(&error)),
                        team: Some(Default::default()),
                    })
                    .map_err(RelayError::Document)?;
                return Ok(());
            }
        };
        let state = match status {
            ReportStatus::Blocked => AttemptState::Blocked,
            ReportStatus::Fail => AttemptState::Failed,
            ReportStatus::Ready | ReportStatus::Pass => AttemptState::Reported,
        };
        let result_event = AttemptEvent {
            id: format!("{dispatch}:result"),
            sequence: event_sequence + 1,
            attempt_id: dispatch,
            step_id: step.clone(),
            state,
            summary,
            process_identity: None,
            stop: Some(StopEvidence {
                requested: false,
                confirmed: true,
                reason: "进程正常退出，隔离范围已清空".into(),
            }),
            team: Some(crate::task_document::TeamRecord {
                assignments: if step == "planner" && state == AttemptState::Reported {
                    assignments
                } else {
                    Vec::new()
                },
                reply: None,
                session_hash: Some(session_hash),
            }),
        };
        store.record(result_event).map_err(RelayError::Document)?;
        reply = None;
        let latest = ledger.snapshot().map_err(ledger_error)?;
        if latest
            .active
            .as_ref()
            .is_some_and(|task| task.phase == Phase::Pausing)
        {
            let _ = phase(ledger, ticket, &latest, Phase::RecoveryRequired)?;
            return Ok(());
        }
        if matches!(state, AttemptState::Blocked | AttemptState::Failed) || step == "team-reviewer"
        {
            let _ = phase(ledger, ticket, &latest, Phase::WaitingInput)?;
            return Ok(());
        }
        current = latest;
    }
}
