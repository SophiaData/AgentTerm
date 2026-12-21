//! Public relay data contract: tickets, plans, reports, outcomes and errors.

use super::cli::Cli;
use crate::task_ledger::Snapshot;
use crate::task_process::ProcessError;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

pub(super) const TEXT_LIMIT: usize = 8 * 1024;

/// This ticket is minted from an already-reserved, backend-owned task.
/// Native callers must use the fixed application ledger and backend owner.
pub struct Ticket {
    pub task_id: String,
    pub owner_id: String,
    pub generation: u64,
    pub revision: u64,
}

pub struct Plan {
    /// Canonical registered project path; must match the ledger's project ID.
    pub project_dir: PathBuf,
    pub goal: String,
    pub worker: Cli,
    pub reviewer: Cli,
    pub timeout: Duration,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Worker,
    Reviewer,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Ready,
    Blocked,
    Pass,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub version: u32,
    pub task_id: String,
    pub generation: u64,
    pub dispatch_id: String,
    pub role: Role,
    pub status: ReportStatus,
    pub summary: String,
}

#[derive(Deserialize)]
pub(crate) struct Envelope {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) subtype: String,
    pub(crate) is_error: bool,
    pub(crate) result: String,
    pub(crate) session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayError {
    InvalidPlan,
    CliUnavailable,
    NativeBinaryRequired,
    Stale,
    RecoveryNotSafe(String),
    Ledger(String),
    Process(ProcessError),
    UnverifiedReport,
    ReusedSession,
    Document(String),
}

#[derive(Debug)]
pub struct Outcome {
    pub worker: Option<Report>,
    pub reviewer: Option<Report>,
    /// None means both reports arrived, NOT that the task passed acceptance.
    pub issue: Option<RelayError>,
    pub snapshot: Snapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum RecoveryObservation {
    /// The start event exists, but the process identity was never durably seen.
    LaunchUncertain,
    Exited,
    Alive,
    Reused,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct AttemptRecovery {
    pub attempt_id: String,
    pub step_id: String,
    pub observation: RecoveryObservation,
}
