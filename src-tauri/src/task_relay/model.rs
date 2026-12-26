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

impl Envelope {
    pub(crate) fn decode(cli: Cli, bytes: &[u8]) -> Result<Self, RelayError> {
        if bytes.len() > crate::task_process::OUTPUT_LIMIT {
            return Err(RelayError::UnverifiedReport);
        }
        let envelope = match cli {
            Cli::Claude => {
                serde_json::from_slice(bytes).map_err(|_| RelayError::UnverifiedReport)?
            }
            Cli::Codex => Self::decode_codex(bytes)?,
        };
        if envelope.kind != "result"
            || envelope.subtype != "success"
            || envelope.is_error
            || envelope.session_id.trim().is_empty()
            || envelope.session_id.len() > 256
            || envelope.session_id.chars().any(char::is_control)
        {
            return Err(RelayError::UnverifiedReport);
        }
        Ok(envelope)
    }

    fn decode_codex(bytes: &[u8]) -> Result<Self, RelayError> {
        let invalid = || RelayError::UnverifiedReport;
        let stream = std::str::from_utf8(bytes).map_err(|_| invalid())?;
        let mut session_id = None;
        let mut started = false;
        let mut completed = false;
        let mut result = None;
        for line in stream.lines().filter(|line| !line.trim().is_empty()) {
            if completed {
                return Err(invalid());
            }
            let event: serde_json::Value = serde_json::from_str(line).map_err(|_| invalid())?;
            match event["type"].as_str() {
                Some("thread.started") if session_id.is_none() && !started => {
                    session_id = Some(event["thread_id"].as_str().ok_or_else(invalid)?.to_owned());
                }
                Some("turn.started") if session_id.is_some() && !started => started = true,
                Some("item.completed") if started => {
                    let item = &event["item"];
                    if item["type"].as_str() == Some("agent_message") {
                        result = Some(item["text"].as_str().ok_or_else(invalid)?.to_owned());
                    }
                }
                Some("item.started" | "item.updated") if started => {}
                Some("turn.completed") if started && result.is_some() => completed = true,
                _ => return Err(invalid()),
            }
        }
        if !completed {
            return Err(invalid());
        }
        Ok(Self {
            kind: "result".into(),
            subtype: "success".into(),
            is_error: false,
            result: result.ok_or_else(invalid)?,
            session_id: session_id.ok_or_else(invalid)?,
        })
    }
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
