//! Native-only sequential relay. No frontend dispatch command is enabled yet:
//! real CLI permission profiles and desktop interaction still need acceptance.
//! Reports are untrusted proposals, never production approval or task completion.
//!
//! The relay is split by responsibility: `model` (wire/record contract), `cli`
//! (adapter resolution and process specs), `protocol` (prompt and report
//! validation), `recovery` (recovery assessment and ledger phases), `team`
//! (planner/agent/reviewer flow) and `runner` (single-dispatch execution).

mod cli;
mod model;
mod protocol;
mod recovery;
mod runner;
mod team;

#[cfg(test)]
mod tests;

pub use cli::Cli;
pub(crate) use model::Envelope;
pub use model::{
    AttemptRecovery, Outcome, Plan, RecoveryObservation, RelayError, Report, ReportStatus, Role,
    Ticket,
};
#[allow(unused_imports)]
pub(crate) use recovery::{assess_recovery, resume_recorded_after_recovery};
pub(crate) use runner::run_recorded_with_control;
pub use runner::{run, run_recorded};
pub(crate) use team::{
    run_team_recorded_with_control, team_next_step_for_command, team_role_number_for_command,
};

#[cfg(test)]
use crate::task_process;
