//! Single dispatch runner: reserve-to-running CAS, sequential worker/reviewer
//! execution with durable events and bounded failure recovery.

use crate::task_document::{AttemptEvent, AttemptState, DocumentStore, StopEvidence};
use crate::task_ledger::{Ledger, Phase};
use crate::task_process::{self, ProcessControl, ProcessError, ProcessSpec};
use std::path::PathBuf;
use std::time::Duration;

use super::model::{Outcome, Plan, RelayError, ReportStatus, Role, TEXT_LIMIT, Ticket};
use super::protocol::{parse, prompt, stop_evidence};
use super::recovery::{
    FailureRecoveryMode, active_snapshot_for_ticket, phase, phase_from_current,
    recover_after_failure,
};

/// Executes at most two fresh processes, sequentially. Nothing is retried or
/// released. Use run_recorded when durable workbench progress is required.
/// Not exposed over IPC: this backend slice does not grant CLI/production access.
pub fn run(ledger: &Ledger, ticket: &Ticket, plan: &Plan) -> Result<Outcome, RelayError> {
    validate_plan(plan)?;
    let binaries = [plan.worker.resolve()?, plan.reviewer.resolve()?];
    run_with(ledger, ticket, plan, &binaries, task_process::run)
}

/// Persists bounded progress/reports for the workbench. Native-only: no new
/// renderer launch command or production permission is introduced.
pub fn run_recorded(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    store: &DocumentStore,
) -> Result<Outcome, RelayError> {
    run_recorded_with_control(ledger, ticket, plan, store, ProcessControl::new())
}

/// Native coordinator entry point for a bounded stop request. The caller must
/// persist `DocumentStore::record_stop_request` before calling
/// `ProcessControl::request_stop`; this function only observes the control
/// token and records the resulting stop evidence.
pub(crate) fn run_recorded_with_control(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    store: &DocumentStore,
    control: ProcessControl,
) -> Result<Outcome, RelayError> {
    validate_plan(plan)?;
    let binaries = [plan.worker.resolve()?, plan.reviewer.resolve()?];
    run_recorded_with_control_with_binaries(ledger, ticket, plan, store, &binaries, control)
}

pub(super) fn run_recorded_with_control_with_binaries(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    store: &DocumentStore,
    binaries: &[PathBuf; 2],
    control: ProcessControl,
) -> Result<Outcome, RelayError> {
    let document = store.snapshot().map_err(RelayError::Document)?;
    let cwd = plan
        .project_dir
        .canonicalize()
        .map_err(|_| RelayError::InvalidPlan)?;
    if document.plan.task_id != ticket.task_id
        || document.plan.generation != ticket.generation
        || document.plan.project_id != cwd.to_string_lossy()
        || document.plan.goal != plan.goal
    {
        return Err(RelayError::InvalidPlan);
    }
    let outcome = run_observed_with_start(
        ledger,
        ticket,
        plan,
        binaries,
        |spec, timeout, event_id| {
            let mut identity_error = None;
            let result = task_process::run_with_start_control(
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
                result.map_err(RelayError::Process)
            }
        },
        |event| {
            store
                .record(event)
                .map(|_| ())
                .map_err(RelayError::Document)
        },
    )?;
    const CHECKER_VERSION: &str = "evidence-gate-v1";
    if outcome
        .worker
        .as_ref()
        .is_some_and(|report| report.status == ReportStatus::Ready)
        && outcome
            .reviewer
            .as_ref()
            .is_some_and(|report| report.status == ReportStatus::Pass)
    {
        store
            .record_evidence(CHECKER_VERSION, true, true)
            .map_err(RelayError::Document)?;
    }
    Ok(outcome)
}

pub(super) fn validate_plan(plan: &Plan) -> Result<(), RelayError> {
    if plan.goal.trim().is_empty()
        || plan.goal.len() > TEXT_LIMIT
        || plan.goal.contains('\0')
        || plan.timeout.is_zero()
        || plan.timeout > Duration::from_secs(300)
        || !plan.project_dir.is_dir()
    {
        return Err(RelayError::InvalidPlan);
    }
    Ok(())
}

pub(super) fn ensure_stop_request(store: &DocumentStore, event_id: &str) -> bool {
    // The UI already persisted the user's reason before setting ProcessControl.
    // Preserve it instead of trying to replace it with the relay's fallback.
    match store.snapshot() {
        Ok(document) => {
            if let Some(stop) = document
                .events
                .iter()
                .find(|event| event.id == event_id && event.state == AttemptState::Running)
                .and_then(|event| event.stop.as_ref())
            {
                return stop.requested && !stop.confirmed;
            }
            store.record_stop_request(event_id, "受管停止请求").is_ok()
        }
        Err(_) => false,
    }
}

pub(super) fn run_with(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    binaries: &[PathBuf; 2],
    execute: impl FnMut(ProcessSpec, Duration) -> Result<Vec<u8>, ProcessError>,
) -> Result<Outcome, RelayError> {
    run_observed(ledger, ticket, plan, binaries, execute, |_| Ok(()))
}

pub(super) fn run_observed(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    binaries: &[PathBuf; 2],
    mut execute: impl FnMut(ProcessSpec, Duration) -> Result<Vec<u8>, ProcessError>,
    record: impl FnMut(AttemptEvent) -> Result<(), RelayError>,
) -> Result<Outcome, RelayError> {
    run_observed_with_start(
        ledger,
        ticket,
        plan,
        binaries,
        |spec, timeout, _| execute(spec, timeout).map_err(RelayError::Process),
        record,
    )
}

pub(super) fn run_observed_with_start(
    ledger: &Ledger,
    ticket: &Ticket,
    plan: &Plan,
    binaries: &[PathBuf; 2],
    mut execute: impl FnMut(ProcessSpec, Duration, &str) -> Result<Vec<u8>, RelayError>,
    mut record: impl FnMut(AttemptEvent) -> Result<(), RelayError>,
) -> Result<Outcome, RelayError> {
    validate_plan(plan)?;
    let cwd = plan
        .project_dir
        .canonicalize()
        .map_err(|_| RelayError::InvalidPlan)?;
    let before = active_snapshot_for_ticket(ledger, ticket)?;
    let active = before.active.as_ref().ok_or(RelayError::Stale)?;
    if before.generation != ticket.generation
        || active.task_id != ticket.task_id
        || active.owner_id != ticket.owner_id
        || !active.phase.is_reserved()
        || active.project_id != cwd.to_string_lossy()
    {
        return Err(RelayError::Stale);
    }
    // CAS with fsync wins this exact dispatch slot BEFORE any subprocess exists.
    let running = phase(ledger, ticket, &before, Phase::Running)?;
    let mut outcome = Outcome {
        worker: None,
        reviewer: None,
        issue: None,
        snapshot: running,
    };
    let result = (|| {
        let mut worker_session = None;
        for (index, role) in [Role::Worker, Role::Reviewer].into_iter().enumerate() {
            if role == Role::Reviewer {
                outcome.snapshot = phase(ledger, ticket, &outcome.snapshot, Phase::Verifying)?;
            }
            let dispatch = format!(
                "{}:{}:{index}",
                ticket.generation, outcome.snapshot.revision
            );
            let event_sequence = outcome
                .snapshot
                .revision
                .checked_mul(2)
                .ok_or(RelayError::InvalidPlan)?;
            let step = if role == Role::Worker {
                "worker"
            } else {
                "reviewer"
            };
            let start = AttemptEvent {
                id: format!("{dispatch}:start"),
                sequence: event_sequence,
                attempt_id: dispatch.clone(),
                step_id: step.into(),
                state: AttemptState::Running,
                summary: "已记录执行意图，等待进程结果".into(),
                process_identity: None,
                stop: None,
                team: None,
            };
            if let Err(error) = record(start) {
                phase(ledger, ticket, &outcome.snapshot, Phase::RecoveryRequired)?;
                return Err(error);
            }
            let prompt = prompt(ticket, plan, role, &dispatch, outcome.worker.as_ref())?;
            let cli = if role == Role::Worker {
                plan.worker
            } else {
                plan.reviewer
            };
            let result = execute(
                cli.spec(&binaries[index], &cwd, prompt),
                plan.timeout,
                &format!("{dispatch}:start"),
            )
            .and_then(|bytes| parse(cli, &bytes, ticket, role, &dispatch));
            let (report, session) = match result {
                Ok(result) => result,
                Err(error) => {
                    outcome.snapshot = phase_from_current(ledger, ticket, Phase::RecoveryRequired)?;
                    record(AttemptEvent {
                        id: format!("{dispatch}:result"),
                        sequence: event_sequence + 1,
                        attempt_id: dispatch,
                        step_id: step.into(),
                        state: AttemptState::Unknown,
                        summary: format!("结果待核实：{error:?}"),
                        process_identity: None,
                        stop: Some(stop_evidence(&error)),
                        team: None,
                    })?;
                    outcome.issue = Some(error);
                    return Ok(());
                }
            };
            if worker_session.as_ref() == Some(&session) {
                outcome.snapshot = phase_from_current(ledger, ticket, Phase::RecoveryRequired)?;
                record(AttemptEvent {
                    id: format!("{dispatch}:result"),
                    sequence: event_sequence + 1,
                    attempt_id: dispatch,
                    step_id: step.into(),
                    state: AttemptState::Unknown,
                    summary: "审查复用了执行会话，不能作为独立验收".into(),
                    process_identity: None,
                    stop: Some(StopEvidence {
                        requested: false,
                        confirmed: false,
                        reason: "执行会话身份与审查会话相同，停止状态需核实".into(),
                    }),
                    team: None,
                })?;
                outcome.issue = Some(RelayError::ReusedSession);
                return Ok(());
            }
            let blocked = report.status == ReportStatus::Blocked;
            let event = AttemptEvent {
                id: format!("{dispatch}:result"),
                sequence: event_sequence + 1,
                attempt_id: dispatch,
                step_id: step.into(),
                state: match report.status {
                    ReportStatus::Blocked => AttemptState::Blocked,
                    ReportStatus::Fail => AttemptState::Failed,
                    _ => AttemptState::Reported,
                },
                summary: report.summary.clone(),
                process_identity: None,
                stop: Some(StopEvidence {
                    requested: false,
                    confirmed: true,
                    reason: "进程正常退出，隔离范围已清空".into(),
                }),
                team: None,
            };
            if let Err(error) = record(event) {
                phase_from_current(ledger, ticket, Phase::RecoveryRequired)?;
                return Err(error);
            }
            match role {
                Role::Worker => {
                    outcome.worker = Some(report);
                    worker_session = Some(session);
                }
                Role::Reviewer => outcome.reviewer = Some(report),
            }
            if blocked {
                break;
            }
        }
        outcome.snapshot = phase(ledger, ticket, &outcome.snapshot, Phase::WaitingInput)?;
        Ok(())
    })();
    // Preserve the dispatch error even if recording the recovery phase fails.
    // The owning relay thread still holds its per-task dispatch lease here.
    if result.is_err()
        && let Err(error) =
            recover_after_failure(ledger, ticket, FailureRecoveryMode::ActiveDispatch)
    {
        eprintln!("AgentTerm relay recovery failed: {error}");
    }
    result.map(|()| outcome)
}
