//! Recovery assessment and ledger phase coordination for a dispatched attempt.

use crate::task_document::{AttemptState, Document, DocumentStore};
use crate::task_ledger::{Ledger, LedgerError, Phase, Snapshot};
use crate::task_process::{self, ProcessControl, ProcessObservation};
use std::path::PathBuf;
use std::time::Duration;

use super::model::{AttemptRecovery, Outcome, Plan, RecoveryObservation, RelayError, Ticket};
use super::runner::{run_recorded_with_control_with_binaries, validate_plan};

const LOCK_RETRIES: usize = 8;
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(20);

fn retry_ledger<T>(
    mut operation: impl FnMut() -> Result<T, LedgerError>,
    mut retryable: impl FnMut(&LedgerError) -> bool,
    mut on_retry: impl FnMut(),
) -> Result<T, LedgerError> {
    for attempt in 0..=LOCK_RETRIES {
        let result = operation();
        let should_retry = match &result {
            Err(error) if attempt < LOCK_RETRIES => retryable(error),
            _ => false,
        };
        if should_retry {
            on_retry();
            std::thread::sleep(LOCK_RETRY_DELAY);
            continue;
        }
        return result;
    }
    unreachable!("bounded ledger retry loop always returns")
}

fn retry_lock_unavailable<T>(
    operation: impl FnMut() -> Result<T, LedgerError>,
    on_lock_unavailable: impl FnMut(),
) -> Result<T, LedgerError> {
    retry_ledger(
        operation,
        |error| matches!(error, LedgerError::LockUnavailable),
        on_lock_unavailable,
    )
}

/// Read-only assessment for a restarted coordinator. It does not mutate the
/// document or ledger and never treats a probe result as permission to retry.
pub(crate) fn assess_recovery(document: &Document) -> Vec<AttemptRecovery> {
    document
        .events
        .iter()
        .filter(|event| event.state == AttemptState::Running)
        .map(|event| AttemptRecovery {
            attempt_id: event.attempt_id.clone(),
            step_id: event.step_id.clone(),
            observation: match event.process_identity.as_ref() {
                None => RecoveryObservation::LaunchUncertain,
                Some(identity) => match task_process::observe_process(identity) {
                    ProcessObservation::Exited => RecoveryObservation::Exited,
                    ProcessObservation::Alive => RecoveryObservation::Alive,
                    ProcessObservation::Reused => RecoveryObservation::Reused,
                    ProcessObservation::Unknown => RecoveryObservation::Unknown,
                },
            },
        })
        .collect()
}

/// Explicit continuation entry point. The caller represents the human
/// confirmation step; the backend re-probes immediately before the ledger CAS
/// and only continues when every unfinished prior attempt is definitely gone.
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn resume_recorded_after_recovery(
    ledger: &Ledger,
    task_id: &str,
    generation: u64,
    expected_revision: u64,
    new_owner: &str,
    plan: &Plan,
    store: &DocumentStore,
    control: ProcessControl,
) -> Result<Outcome, RelayError> {
    validate_plan(plan)?;
    let binaries = [plan.worker.resolve()?, plan.reviewer.resolve()?];
    resume_recorded_after_recovery_with_binaries(
        ledger,
        task_id,
        generation,
        expected_revision,
        new_owner,
        plan,
        store,
        &binaries,
        control,
    )
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(super) fn resume_recorded_after_recovery_with_binaries(
    ledger: &Ledger,
    task_id: &str,
    generation: u64,
    expected_revision: u64,
    new_owner: &str,
    plan: &Plan,
    store: &DocumentStore,
    binaries: &[PathBuf; 2],
    control: ProcessControl,
) -> Result<Outcome, RelayError> {
    let cwd = plan
        .project_dir
        .canonicalize()
        .map_err(|_| RelayError::InvalidPlan)?;
    let project_id = cwd.to_string_lossy().into_owned();
    let snapshot = ledger
        .active_snapshot_exact(&project_id, task_id, generation)
        .map_err(|error| match error {
            LedgerError::Stale => RelayError::Stale,
            other => ledger_error(other),
        })?;
    let active = snapshot.active.as_ref().ok_or(RelayError::Stale)?;
    if snapshot.generation != generation
        || snapshot.revision != expected_revision
        || active.task_id != task_id
        || active.phase != Phase::RecoveryRequired
        || active.project_id != project_id
    {
        return Err(RelayError::Stale);
    }
    let document = store.snapshot().map_err(RelayError::Document)?;
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != cwd.to_string_lossy()
        || document.plan.goal != plan.goal
    {
        return Err(RelayError::InvalidPlan);
    }
    let assessment = assess_recovery(&document);
    if assessment.is_empty()
        || assessment
            .iter()
            .any(|item| item.observation != RecoveryObservation::Exited)
    {
        return Err(RelayError::RecoveryNotSafe(format!(
            "旧尝试仍需核实：{assessment:?}"
        )));
    }
    let resumed = ledger
        .resume_after_recovery_exact(
            &project_id,
            new_owner,
            task_id,
            generation,
            expected_revision,
        )
        .map_err(ledger_error)?;
    let ticket = Ticket {
        task_id: task_id.into(),
        project_id,
        owner_id: new_owner.into(),
        generation,
        revision: resumed.revision,
    };
    run_recorded_with_control_with_binaries(ledger, &ticket, plan, store, binaries, control)
}

pub(super) fn phase(
    ledger: &Ledger,
    ticket: &Ticket,
    current: &Snapshot,
    next: Phase,
) -> Result<Snapshot, RelayError> {
    phase_with_lock_retry(ledger, ticket, current, next, || {})
}

#[cfg(test)]
pub(super) fn phase_with_retry_observer(
    ledger: &Ledger,
    ticket: &Ticket,
    current: &Snapshot,
    next: Phase,
    on_lock_unavailable: impl FnMut(),
) -> Result<Snapshot, RelayError> {
    phase_with_lock_retry(ledger, ticket, current, next, on_lock_unavailable)
}

fn phase_with_lock_retry(
    ledger: &Ledger,
    ticket: &Ticket,
    current: &Snapshot,
    next: Phase,
    on_lock_unavailable: impl FnMut(),
) -> Result<Snapshot, RelayError> {
    let active = current.active.as_ref().ok_or(RelayError::Stale)?;
    if current.generation != ticket.generation
        || active.task_id != ticket.task_id
        || active.project_id != ticket.project_id
        || active.owner_id != ticket.owner_id
    {
        return Err(RelayError::Stale);
    }
    let expected_phase = active.phase;
    retry_lock_unavailable(
        || {
            ledger.advance_phase_exact(
                &ticket.project_id,
                &ticket.owner_id,
                &ticket.task_id,
                ticket.generation,
                expected_phase,
                next,
            )
        },
        on_lock_unavailable,
    )
    .map_err(ledger_error)
}

pub(super) fn phase_from_current(
    ledger: &Ledger,
    ticket: &Ticket,
    next: Phase,
) -> Result<Snapshot, RelayError> {
    let current = active_snapshot_for_ticket(ledger, ticket)?;
    let active = current.active.as_ref().ok_or(RelayError::Stale)?;
    if current.generation != ticket.generation
        || active.task_id != ticket.task_id
        || active.project_id != ticket.project_id
        || active.owner_id != ticket.owner_id
    {
        return Err(RelayError::Stale);
    }
    phase(ledger, ticket, &current, next)
}

pub(super) enum FailureRecoveryMode {
    /// The synchronous owner still holds this task's dispatch lease.
    ActiveDispatch,
    /// A later cleanup may run after a new same-task dispatch has started.
    #[cfg(test)]
    DelayedCleanup { last: Snapshot },
}

pub(super) fn recover_after_failure(
    ledger: &Ledger,
    ticket: &Ticket,
    mode: FailureRecoveryMode,
) -> Result<(), crate::task_ledger::LedgerError> {
    use crate::task_ledger::LedgerError;
    retry_ledger(
        || {
            let current = match ledger.active_snapshot_exact(
                &ticket.project_id,
                &ticket.task_id,
                ticket.generation,
            ) {
                Ok(snapshot) => snapshot,
                Err(LedgerError::Stale) => return Ok(()),
                Err(error) => return Err(error),
            };
            let Some(active) = &current.active else {
                return Ok(());
            };
            if active.project_id != ticket.project_id
                || active.task_id != ticket.task_id
                || active.owner_id != ticket.owner_id
                || !matches!(
                    active.phase,
                    Phase::Running | Phase::Verifying | Phase::Pausing
                )
            {
                return Ok(());
            }
            match &mode {
                FailureRecoveryMode::ActiveDispatch => {
                    match ledger.advance_phase_exact(
                        &ticket.project_id,
                        &ticket.owner_id,
                        &ticket.task_id,
                        ticket.generation,
                        active.phase,
                        Phase::RecoveryRequired,
                    ) {
                        Ok(_) | Err(LedgerError::RecoveryRequired) => Ok(()),
                        Err(error) => Err(error),
                    }
                }
                #[cfg(test)]
                FailureRecoveryMode::DelayedCleanup { last } => {
                    // Only our last state or one intervening stop/handoff
                    // belongs to this dispatch. Recovery followed by a new
                    // dispatch advances further; an old failure must never
                    // overwrite that new attempt.
                    let next_revision = last.revision.checked_add(1) == Some(current.revision);
                    if current != *last
                        && !(next_revision
                            && matches!(active.phase, Phase::Pausing | Phase::Verifying))
                    {
                        return Ok(());
                    }
                    ledger
                        .set_phase_exact(
                            &ticket.project_id,
                            &ticket.owner_id,
                            &ticket.task_id,
                            ticket.generation,
                            current.revision,
                            Phase::RecoveryRequired,
                        )
                        .map(|_| ())
                }
            }
        },
        |error| matches!(error, LedgerError::LockUnavailable | LedgerError::Stale),
        || {},
    )
}

pub(super) fn active_snapshot_for_ticket(
    ledger: &Ledger,
    ticket: &Ticket,
) -> Result<Snapshot, RelayError> {
    active_snapshot_for_ticket_with_retry(ledger, ticket, || {})
}

#[cfg(test)]
pub(super) fn active_snapshot_for_ticket_with_retry_observer(
    ledger: &Ledger,
    ticket: &Ticket,
    on_lock_unavailable: impl FnMut(),
) -> Result<Snapshot, RelayError> {
    active_snapshot_for_ticket_with_retry(ledger, ticket, on_lock_unavailable)
}

fn active_snapshot_for_ticket_with_retry(
    ledger: &Ledger,
    ticket: &Ticket,
    on_lock_unavailable: impl FnMut(),
) -> Result<Snapshot, RelayError> {
    retry_lock_unavailable(
        || ledger.active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation),
        on_lock_unavailable,
    )
    .map_err(|error| match error {
        LedgerError::Stale => RelayError::Stale,
        other => ledger_error(other),
    })
}

pub(super) fn ledger_error(error: crate::task_ledger::LedgerError) -> RelayError {
    RelayError::Ledger(error.to_string())
}
