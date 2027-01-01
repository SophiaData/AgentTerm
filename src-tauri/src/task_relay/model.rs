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
    pub project_id: String,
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
        match cli {
            Cli::Claude => {
                if bytes.len() > crate::task_process::OUTPUT_LIMIT {
                    return Err(RelayError::UnverifiedReport);
                }
                let envelope: Self =
                    serde_json::from_slice(bytes).map_err(|_| RelayError::UnverifiedReport)?;
                if envelope.kind != "result"
                    || envelope.subtype != "success"
                    || envelope.is_error
                    || !valid_session_id(&envelope.session_id)
                {
                    return Err(RelayError::UnverifiedReport);
                }
                Ok(envelope)
            }
            Cli::Codex => Self::decode_codex(bytes),
        }
    }

    fn decode_codex(bytes: &[u8]) -> Result<Self, RelayError> {
        let mut progress = CodexEnvelopeProgress::default();
        if bytes.len() > crate::task_process::OUTPUT_LIMIT {
            return Err(progress.error(CodexEnvelopeStage::Oversized));
        }
        let stream = std::str::from_utf8(bytes)
            .map_err(|_| progress.error(CodexEnvelopeStage::InvalidUtf8))?;
        let mut session_id = None;
        let mut started = false;
        let mut completed = false;
        let mut result = None;
        for line in stream.lines().filter(|line| !line.trim().is_empty()) {
            progress.events += 1;
            if completed {
                progress.trailing += 1;
                return Err(progress.error(CodexEnvelopeStage::TrailingEvent));
            }
            let event: serde_json::Value = serde_json::from_str(line)
                .map_err(|_| progress.error(CodexEnvelopeStage::MalformedJson))?;
            match event["type"].as_str() {
                Some("thread.started") if session_id.is_none() && !started => {
                    let thread_id = event["thread_id"]
                        .as_str()
                        .ok_or_else(|| progress.error(CodexEnvelopeStage::InvalidThreadId))?;
                    if !valid_session_id(thread_id) {
                        return Err(progress.error(CodexEnvelopeStage::InvalidThreadId));
                    }
                    session_id = Some(thread_id.to_owned());
                }
                Some("turn.started") if session_id.is_some() && !started => started = true,
                Some("item.completed") if started => {
                    let item = &event["item"];
                    if item["type"].as_str() == Some("agent_message") {
                        progress.messages += 1;
                        let text = item["text"]
                            .as_str()
                            .ok_or_else(|| progress.error(CodexEnvelopeStage::InvalidItem))?;
                        result = Some(text.to_owned());
                    } else if is_codex_warning_item(&event) {
                        progress.warnings += 1;
                    }
                }
                Some("item.completed")
                    if session_id.is_some() && !started && is_codex_warning_item(&event) =>
                {
                    progress.warnings += 1;
                }
                Some("item.completed") if session_id.is_some() => {
                    if event["item"]["type"].as_str() == Some("agent_message") {
                        progress.messages += 1;
                    }
                    return Err(progress.error(CodexEnvelopeStage::UnexpectedEvent));
                }
                Some("item.started" | "item.updated") if started => {}
                Some("turn.completed") if started && result.is_some() => completed = true,
                _ => return Err(progress.error(CodexEnvelopeStage::UnexpectedEvent)),
            }
        }
        if session_id.is_none() {
            return Err(progress.error(CodexEnvelopeStage::MissingThread));
        }
        if !started {
            return Err(progress.error(CodexEnvelopeStage::MissingTurn));
        }
        if result.is_none() {
            return Err(progress.error(CodexEnvelopeStage::MissingResult));
        }
        if !completed {
            return Err(progress.error(CodexEnvelopeStage::MissingCompletion));
        }
        Ok(Self {
            kind: "result".into(),
            subtype: "success".into(),
            is_error: false,
            result: result.expect("checked result"),
            session_id: session_id.expect("checked session"),
        })
    }
}

fn valid_session_id(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn is_codex_warning_item(event: &serde_json::Value) -> bool {
    event["item"]["type"].as_str() == Some("error")
        && event["item"]["severity"].as_str() == Some("warning")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexEnvelopeStage {
    Oversized,
    InvalidUtf8,
    MalformedJson,
    MissingThread,
    InvalidThreadId,
    UnexpectedEvent,
    InvalidItem,
    MissingTurn,
    MissingResult,
    MissingCompletion,
    TrailingEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodexEnvelopeDiagnostic {
    pub stage: CodexEnvelopeStage,
    pub events: usize,
    pub warnings: usize,
    pub messages: usize,
    pub trailing: usize,
}

#[derive(Default)]
struct CodexEnvelopeProgress {
    events: usize,
    warnings: usize,
    messages: usize,
    trailing: usize,
}

impl CodexEnvelopeProgress {
    fn error(&self, stage: CodexEnvelopeStage) -> RelayError {
        RelayError::UnverifiedCodexEnvelope(CodexEnvelopeDiagnostic {
            stage,
            events: self.events,
            warnings: self.warnings,
            messages: self.messages,
            trailing: self.trailing,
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
    UnverifiedCodexEnvelope(CodexEnvelopeDiagnostic),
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
