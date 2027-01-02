//! Bounded task metadata journal. No directories, project writes or raw CLI logs.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::document_preview::{
    BinaryPreview, binary_preview, extension, is_binary_extension, validate_media,
};
use crate::github_issue::github_issue_plan_task_id as github_issue_task_id;
use crate::journal;

mod diagnostic;
mod validation;

pub use diagnostic::{
    DiagnosticArtifactView, DiagnosticEvidenceClue, DiagnosticEvidenceGroup, DiagnosticReportInput,
    DiagnosticReportView, DiagnosticSourceIdentityView, derive_diagnostic_evidence_groups,
};
pub(crate) use diagnostic::{
    ReviewerDiagnosticInput, ReviewerDiagnosticReport, document_involves_diagnostics,
    reviewer_diagnostic_input,
};
#[cfg(test)]
pub(crate) use validation::team_review_input_sha256;
pub(crate) use validation::validate_manual_reconciliation_input;
pub use validation::validate_new_plan;
pub(crate) use validation::validate_source_identity;
use validation::{
    evidence_valid_document, evidence_valid_for_document as document_evidence_valid,
    team_chain_valid, validate_authorization, validate_document, validate_event,
    validate_external_receipt, validate_manual_reconciliation, validate_plan,
    validate_process_identity, validate_roots, validate_session_link,
};
pub(crate) use validation::{team_next_step, team_review_input_sha256_v2, validate_assignments};

const HEADER: &str = "AGENTTERM_TASK_DOCUMENT\t1\n";
const JOURNAL_LIMIT: u64 = 8 * 1024 * 1024;
const FILE_LIMIT: u64 = 1024 * 1024;
const RECORD_LIMIT: usize = 512 * 1024;
const MANUAL_END_RECORD_LIMIT: usize = RECORD_LIMIT + 16 * 1024;
const HISTORY_SCAN_LIMIT: usize = 4096;
const HISTORY_FILE_PREFIX: &str = "agentterm-task-";
pub const TEAMBITION_PLAN_TASK_PREFIX: &str = "teambition-plan:";
pub const GITHUB_ISSUE_PLAN_TASK_PREFIX: &str = "github-issue-plan:";

pub const EVIDENCE_CHECKER_VERSION: &str = "evidence-gate-v1";
pub const TEAM_EVIDENCE_CHECKER_VERSION: &str = "team-evidence-v1";
pub const MANUAL_VERIFIED_SUCCEEDED: &str = "MANUAL_VERIFIED_SUCCEEDED";
pub const MANUAL_VERIFIED_FAILED: &str = "MANUAL_VERIFIED_FAILED";

/// Text artifacts a task may reference. Everything here is validated as UTF-8
/// and bounded by `FILE_LIMIT`; binary formats stay out of scope.
const TEXT_ARTIFACT_EXTENSIONS: &[&str] = &[
    "sql", "md", "txt", "json", "csv", "tsv", "log", "yml", "yaml", "xml", "html", "htm", "toml",
    "ini", "conf", "sh", "ps1", "py", "js", "ts", "tsx", "rs",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub assignee: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskPlan {
    pub task_id: String,
    pub generation: u64,
    pub project_id: String,
    pub goal: String,
    pub owner: String,
    pub scope: String,
    pub output_dir: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeambitionSourceIdentity {
    pub board_task_id: String,
    pub source_system: String,
    pub source_organization_id: String,
    pub source_project_id: String,
    pub source_task_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitHubIssueSource {
    pub source_system: String,
    pub host: String,
    pub repository: String,
    pub issue_number: u64,
    pub issue_id: u64,
    pub node_id: String,
    pub state: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub html_url: String,
    pub created_at: String,
    pub updated_at: String,
    pub content_sha256: String,
}

/// Untagged serialization preserves the original Teambition source field order
/// and bytes exactly. The provider discriminator remains its `sourceSystem`
/// field, while each variant keeps strict unknown-field rejection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum TaskSourceIdentity {
    Teambition(TeambitionSourceIdentity),
    GitHub(GitHubIssueSource),
}

impl TaskSourceIdentity {
    pub fn source_system(&self) -> &str {
        match self {
            Self::Teambition(source) => &source.source_system,
            Self::GitHub(source) => &source.source_system,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Teambition(source) => &source.title,
            Self::GitHub(source) => &source.title,
        }
    }

    pub fn plan_task_id(&self) -> String {
        match self {
            Self::Teambition(source) => teambition_plan_task_id(&source.board_task_id),
            Self::GitHub(source) => github_issue_plan_task_id(&source.node_id),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AttemptState {
    Running,
    Reported,
    Blocked,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub executable: String,
    /// OS start token where the platform exposes one (for example Linux
    /// `/proc/<pid>/stat` starttime). PID alone is never a stop proof.
    #[serde(default)]
    pub start_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopEvidence {
    pub requested: bool,
    pub confirmed: bool,
    pub reason: String,
}

/// One ordered item of an automatic plan. All fields are bounded UTF-8 text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Assignment {
    pub title: String,
    pub assignee: String,
    pub acceptance: String,
}

/// Automatic relay metadata. Absent fields are optional on the wire so an
/// event without any of this data (for example an unknown result) serializes
/// as `team:{}`, while old logs without a `team` key keep their original bytes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct TeamRecord {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub assignments: Vec<Assignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttemptEvent {
    pub id: String,
    pub sequence: u64,
    pub attempt_id: String,
    pub step_id: String,
    pub state: AttemptState,
    pub summary: String,
    /// Added after the process is actually created. Missing on old documents
    /// means the launch boundary was never durably observed.
    #[serde(default)]
    pub process_identity: Option<ProcessIdentity>,
    /// Stop evidence is attached to the running start event when a stop was
    /// requested, and to the terminal event when the outcome is known.
    #[serde(default)]
    pub stop: Option<StopEvidence>,
    /// Present only on automatic relay events. Omitted when absent so documents
    /// written by older versions re-serialize to their original hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<TeamRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub relative_path: String,
    pub sha256: String,
    pub bytes: u64,
    pub version: u64,
    pub label: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReadonlyQueryEvidenceOrigin {
    Query,
    Refresh,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadonlyQueryEvidenceRegistration {
    pub artifact_id: String,
    pub origin: ReadonlyQueryEvidenceOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_artifact_id: Option<String>,
    pub job_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadonlyQueryRefreshCheck {
    pub parent_artifact_id: String,
    pub artifact_id: String,
    pub job_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticReportRecord {
    pub artifact_id: String,
    pub evidence_artifact_ids: Vec<String>,
    pub conclusion: String,
    pub limitations: Vec<String>,
    pub pending_items: Vec<String>,
    pub pending_review: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionLink {
    pub id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub project_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceGate {
    pub checker_version: String,
    pub plan_sha256: String,
    pub attempt_sha256: String,
    pub artifact_sha256: String,
    pub generated_at_ms: u64,
    pub worker_passed: bool,
    pub reviewer_passed: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ManualDecisionKind {
    ManualCompletion,
    ManualEnd,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualDecisionArtifact {
    pub artifact_id: String,
    pub relative_path: String,
    pub sha256: String,
    pub bytes: u64,
    pub version: u64,
    pub label: String,
}

impl ManualDecisionArtifact {
    pub(crate) fn from_artifact(artifact: &Artifact) -> Self {
        Self {
            artifact_id: artifact.id.clone(),
            relative_path: artifact.relative_path.clone(),
            sha256: artifact.sha256.clone(),
            bytes: artifact.bytes,
            version: artifact.version,
            label: artifact.label.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualDecisionArtifactBinding {
    pub prefix_len: u64,
    pub artifact_ids: Vec<String>,
    pub artifacts_sha256: String,
}

impl ManualDecisionArtifactBinding {
    pub(crate) fn from_artifacts(artifacts: &[Artifact]) -> Result<Self, String> {
        let artifact_ids = artifacts
            .iter()
            .map(|artifact| artifact.id.clone())
            .collect();
        let artifacts_sha256 = hash(&serde_json::to_vec(artifacts).map_err(io_error)?);
        Ok(Self {
            prefix_len: artifacts.len() as u64,
            artifact_ids,
            artifacts_sha256,
        })
    }

    pub(crate) fn prefix_matches_document(&self, document: &Document) -> bool {
        let Ok(prefix_len) = usize::try_from(self.prefix_len) else {
            return false;
        };
        if prefix_len != self.artifact_ids.len() || prefix_len > document.artifacts.len() {
            return false;
        }
        let prefix = &document.artifacts[..prefix_len];
        self.artifact_ids
            .iter()
            .zip(prefix)
            .all(|(artifact_id, artifact)| artifact_id == &artifact.id)
            && serde_json::to_vec(prefix)
                .is_ok_and(|encoded| hash(&encoded) == self.artifacts_sha256)
    }

    pub(crate) fn matches_document(&self, document: &Document) -> bool {
        usize::try_from(self.prefix_len).ok() == Some(document.artifacts.len())
            && self.prefix_matches_document(document)
    }

    pub(crate) fn restore_artifacts(
        &self,
        document: &Document,
    ) -> Option<Vec<ManualDecisionArtifact>> {
        if !self.prefix_matches_document(document) {
            return None;
        }
        let prefix_len = usize::try_from(self.prefix_len).ok()?;
        Some(
            document.artifacts[..prefix_len]
                .iter()
                .map(ManualDecisionArtifact::from_artifact)
                .collect(),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualReleaseDecision {
    pub decision_id: String,
    pub kind: ManualDecisionKind,
    pub task_id: String,
    pub generation: u64,
    pub project_id: String,
    pub document_revision: u64,
    pub ledger_revision: u64,
    pub decided_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceGate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_binding: Option<ManualDecisionArtifactBinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorizationRecord {
    pub authorization_id: String,
    pub idempotency_key: String,
    pub user: String,
    pub object: String,
    pub action: String,
    pub scope: String,
    pub artifact_binding_sha256: String,
    pub granted_at_ms: u64,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualReconciliation {
    pub result: String,
    pub basis: String,
    pub recorded_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalReceipt {
    pub receipt_id: String,
    pub operation_kind: String,
    pub external_system: String,
    pub external_object: String,
    pub action: String,
    pub authorization_id: String,
    pub idempotency_key: String,
    pub status: String,
    pub detail: String,
    pub artifact_binding_sha256: String,
    pub recorded_at_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub awaiting_result: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verified_execution: bool,
    /// Human reconciliation is separate from execution verification. Omit the
    /// field when absent so legacy document hashes remain unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_reconciliation: Option<ManualReconciliation>,
}

impl ExternalReceipt {
    pub fn is_unresolved(&self) -> bool {
        self.manual_reconciliation.is_none() && (self.awaiting_result || self.status == "UNKNOWN")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Document {
    pub revision: u64,
    pub plan: TaskPlan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TaskSourceIdentity>,
    pub events: Vec<AttemptEvent>,
    pub artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceGate>,
    #[serde(default)]
    pub session_link: Option<SessionLink>,
    /// Previous bindings are appended only after explicit recovery. Omit the
    /// empty field so hashes of documents written by older versions still match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_link_history: Vec<SessionLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authorizations: Vec<AuthorizationRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_receipts: Vec<ExternalReceipt>,
    /// Query evidence artifacts created by the native read-only query path.
    /// Empty on legacy documents so their hashed bytes remain unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readonly_query_evidence: Vec<ReadonlyQueryEvidenceRegistration>,
    /// Controlled refreshes of legacy unregistered query evidence. Empty on
    /// older documents so their hashed bytes remain unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readonly_query_refresh_checks: Vec<ReadonlyQueryRefreshCheck>,
    /// Reports derived from registered query evidence. Appended only by the
    /// native report command; empty on legacy documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostic_reports: Vec<DiagnosticReportRecord>,
    /// Explicit local release decisions. The field is omitted when empty so
    /// hashes of documents written by older versions remain unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual_decisions: Vec<ManualReleaseDecision>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManualDecisionIdentity<'a> {
    task_id: &'a str,
    generation: u64,
    project_id: &'a str,
    kind: ManualDecisionKind,
    document_revision: u64,
    ledger_revision: u64,
    decided_at_ms: u64,
    evidence: Option<&'a EvidenceGate>,
    artifact_binding: Option<&'a ManualDecisionArtifactBinding>,
}

fn manual_decision_id(decision: &ManualReleaseDecision) -> Result<String, String> {
    let identity = ManualDecisionIdentity {
        task_id: &decision.task_id,
        generation: decision.generation,
        project_id: &decision.project_id,
        kind: decision.kind,
        document_revision: decision.document_revision,
        ledger_revision: decision.ledger_revision,
        decided_at_ms: decision.decided_at_ms,
        evidence: decision.evidence.as_ref(),
        artifact_binding: decision.artifact_binding.as_ref(),
    };
    Ok(hash(&serde_json::to_vec(&identity).map_err(io_error)?))
}

impl ManualReleaseDecision {
    pub(crate) fn manual_completion(
        document: &Document,
        ledger_revision: u64,
        decided_at_ms: u64,
    ) -> Result<Self, String> {
        if !document_evidence_valid(document) {
            return Err("任务没有通过核验的完整独立证据，不能记录确认完成".into());
        }
        let evidence = document
            .evidence
            .clone()
            .ok_or_else(|| "任务文档未记录可绑定的独立证据".to_string())?;
        let artifact_binding = ManualDecisionArtifactBinding::from_artifacts(&document.artifacts)?;
        Self::new(
            document,
            ManualDecisionKind::ManualCompletion,
            ledger_revision,
            decided_at_ms,
            Some(evidence),
            Some(artifact_binding),
        )
    }

    pub(crate) fn manual_end(
        document: &Document,
        ledger_revision: u64,
        decided_at_ms: u64,
    ) -> Result<Self, String> {
        Self::new(
            document,
            ManualDecisionKind::ManualEnd,
            ledger_revision,
            decided_at_ms,
            None,
            None,
        )
    }

    fn new(
        document: &Document,
        kind: ManualDecisionKind,
        ledger_revision: u64,
        decided_at_ms: u64,
        evidence: Option<EvidenceGate>,
        artifact_binding: Option<ManualDecisionArtifactBinding>,
    ) -> Result<Self, String> {
        if document.revision == 0 || ledger_revision == 0 || decided_at_ms == 0 {
            return Err("人工决定的版本或时间无效".into());
        }
        let mut decision = Self {
            decision_id: String::new(),
            kind,
            task_id: document.plan.task_id.clone(),
            generation: document.plan.generation,
            project_id: document.plan.project_id.clone(),
            document_revision: document.revision,
            ledger_revision,
            decided_at_ms,
            evidence,
            artifact_binding,
        };
        decision.refresh_decision_id()?;
        Ok(decision)
    }

    pub(crate) fn refresh_decision_id(&mut self) -> Result<(), String> {
        self.decision_id = self.calculated_decision_id()?;
        Ok(())
    }

    pub(crate) fn calculated_decision_id(&self) -> Result<String, String> {
        manual_decision_id(self)
    }

    pub(crate) fn artifact_binding_matches(&self, document: &Document) -> bool {
        self.artifact_binding
            .as_ref()
            .is_some_and(|binding| binding.matches_document(document))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    document: Document,
    sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactPreview {
    pub id: String,
    pub sha256: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<BinaryPreview>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub can_refresh_query: bool,
}

#[derive(Clone)]
pub struct DocumentStore {
    path: PathBuf,
    guard: PathBuf,
    change_notifier: Option<SyncSender<()>>,
}

fn io_error(_: impl std::fmt::Display) -> String {
    "任务文档读写失败；保留占用，请重新核实".into()
}
fn invalid() -> String {
    "任务文档版本未知、记录损坏或不符合契约；请核实原件".into()
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

fn regular(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if !metadata.file_type().is_file() {
        return Err("只能读取普通文件，不能使用链接".into());
    }
    Ok(())
}

impl DocumentStore {
    /// Native binding only: storage location is derived from the fixed ledger
    /// directory, never a renderer-supplied storage path.
    pub fn at(directory: &Path, task_id: &str, generation: u64) -> Result<Self, String> {
        if !text(task_id, 1024) || generation == 0 || !directory.is_dir() {
            return Err(invalid());
        }
        let directory = directory.canonicalize().map_err(io_error)?;
        let name = format!(
            "agentterm-task-{}-{generation}.log",
            hash(task_id.as_bytes())
        );
        let path = directory.join(&name);
        let guard = directory.join(format!("{name}.lock"));
        Ok(Self {
            path,
            guard,
            change_notifier: None,
        })
    }

    /// Optional native change signal. Sending is best effort and never part
    /// of a document write's success contract.
    pub fn with_change_notifier(mut self, sender: SyncSender<()>) -> Self {
        self.change_notifier = Some(sender);
        self
    }

    fn notify_change(&self) {
        if let Some(sender) = &self.change_notifier {
            let _ = sender.try_send(());
        }
    }
    fn lock(&self, create: bool) -> Result<journal::JournalLock, String> {
        if self.guard.exists() || fs::symlink_metadata(&self.guard).is_ok() {
            regular(&self.guard)?;
        }
        journal::lock_with_retry(&self.guard, create)
            .map_err(|_| "任务文档正被其他操作占用，请重试".to_string())
    }
    fn open(&self) -> Result<File, String> {
        regular(&self.path)?;
        OpenOptions::new()
            .read(true)
            .append(true)
            .open(&self.path)
            .map_err(io_error)
    }
    pub fn exists(&self) -> bool {
        self.path.exists() || fs::symlink_metadata(&self.path).is_ok()
    }

    #[cfg(test)]
    pub(crate) fn path_for_test(&self) -> &Path {
        &self.path
    }

    pub fn create(&self, plan: TaskPlan) -> Result<Document, String> {
        self.create_with_source(plan, None)
    }

    pub fn create_with_source(
        &self,
        plan: TaskPlan,
        source: Option<TaskSourceIdentity>,
    ) -> Result<Document, String> {
        let (document, created) = self.create_with_source_without_notification(plan, source)?;
        if created {
            self.notify_change();
        }
        Ok(document)
    }

    /// Creates a task document without emitting the store's change notification.
    /// Callers holding an outer ledger lock must forward the returned `changed`
    /// flag only after that lock has been released.
    pub(crate) fn create_without_notification(
        &self,
        plan: TaskPlan,
    ) -> Result<(Document, bool), String> {
        self.create_with_source_without_notification(plan, None)
    }

    pub(crate) fn create_with_source_without_notification(
        &self,
        plan: TaskPlan,
        source: Option<TaskSourceIdentity>,
    ) -> Result<(Document, bool), String> {
        validate_plan(&plan)?;
        if let Some(source) = &source {
            validation::validate_source_identity(source)?;
            if plan.task_id != source.plan_task_id() {
                return Err("来源看板任务与本地任务计划不匹配".into());
            }
        }
        validate_roots(&plan)?;
        let (document, created) = {
            let _guard = self.lock(true)?;
            if self.exists() {
                let existing = read(&mut self.open()?)?;
                if existing.plan != plan || existing.source != source {
                    return Err("任务文档已经存在，不能覆盖原计划".into());
                }
                (existing, false)
            } else {
                let document = Document {
                    revision: 1,
                    plan,
                    source,
                    events: vec![],
                    artifacts: vec![],
                    evidence: None,
                    session_link: None,
                    session_link_history: Vec::new(),
                    authorizations: Vec::new(),
                    external_receipts: Vec::new(),
                    readonly_query_evidence: Vec::new(),
                    readonly_query_refresh_checks: Vec::new(),
                    diagnostic_reports: Vec::new(),
                    manual_decisions: Vec::new(),
                };
                let line = encoded_record(&document)?;
                let mut bytes = Vec::with_capacity(HEADER.len() + line.len());
                bytes.extend_from_slice(HEADER.as_bytes());
                bytes.extend_from_slice(&line);
                journal::install_new(&self.path, &bytes).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        "任务文档已经存在，不能覆盖原计划".into()
                    } else {
                        io_error(error)
                    }
                })?;
                (document, true)
            }
        };
        Ok((document, created))
    }
    pub fn snapshot(&self) -> Result<Document, String> {
        let _guard = self.lock(false)?;
        read(&mut self.open()?)
    }

    /// Reads one historical task log without creating or touching its lock.
    pub fn history_snapshot(&self) -> Result<Document, String> {
        regular(&self.path)?;
        let mut file = File::open(&self.path).map_err(io_error)?;
        read(&mut file)
    }

    /// Associates one real AgentTerm session with the task record. The link is
    /// write-once so a task cannot silently jump between unrelated sessions.
    pub fn associate_session(&self, link: SessionLink) -> Result<Document, String> {
        validate_session_link(&link)?;
        self.update(|document| match &document.session_link {
            Some(existing) if existing == &link => Ok(false),
            Some(_) => Err("任务已经关联其他会话，不能静默换绑".into()),
            None => {
                document.session_link = Some(link);
                document.evidence = None;
                Ok(true)
            }
        })
    }

    pub fn record_authorization(&self, record: AuthorizationRecord) -> Result<Document, String> {
        validate_authorization(&record)?;
        self.update(|document| {
            if let Some(existing) = document
                .authorizations
                .iter()
                .find(|item| item.idempotency_key == record.idempotency_key)
            {
                let same = existing.authorization_id == record.authorization_id
                    && existing.user == record.user
                    && existing.object == record.object
                    && existing.action == record.action
                    && existing.scope == record.scope
                    && existing.artifact_binding_sha256 == record.artifact_binding_sha256
                    && existing.expires_at_ms == record.expires_at_ms;
                return if same {
                    Ok(false)
                } else {
                    Err("授权幂等键已用于不同对象、动作、范围或产物版本".into())
                };
            }
            if document
                .authorizations
                .iter()
                .any(|item| item.authorization_id == record.authorization_id)
            {
                return Err("授权编号已存在但内容不同".into());
            }
            if document.authorizations.len() >= 32 {
                return Err("授权记录数量达到上限32".into());
            }
            document.authorizations.push(record);
            document.evidence = None;
            Ok(true)
        })
    }

    pub fn record_external_receipt(&self, receipt: ExternalReceipt) -> Result<Document, String> {
        let (document, changed) = self.record_external_receipt_without_notification(receipt)?;
        if changed {
            self.notify_change();
        }
        Ok(document)
    }

    pub(crate) fn record_external_receipt_without_notification(
        &self,
        receipt: ExternalReceipt,
    ) -> Result<(Document, bool), String> {
        validate_external_receipt(&receipt)?;
        self.update_with_change(|document| apply_external_receipt(document, receipt))
    }

    pub(crate) fn record_external_receipt_checked_without_notification(
        &self,
        expected_revision: u64,
        receipt: ExternalReceipt,
    ) -> Result<(Document, bool), String> {
        validate_external_receipt(&receipt)?;
        self.update_with_change(|document| {
            if document.revision != expected_revision {
                return Err("任务文档已变化，请重新核对后再登记回执".into());
            }
            apply_external_receipt(document, receipt)
        })
    }

    pub(crate) fn lock_for_release(&self) -> Result<journal::JournalLock, String> {
        self.lock(false)
    }

    pub(crate) fn snapshot_for_release(
        &self,
        _guard: &journal::JournalLock,
    ) -> Result<Document, String> {
        read(&mut self.open()?)
    }

    /// Persists one explicit local release decision while the caller holds the
    /// ledger lock and the returned document lock. Existing decisions are
    /// reused for old-parameter and refreshed-revision retries so a failed
    /// ledger commit cannot grow the journal or exhaust the bounded list.
    pub(crate) fn record_manual_release_decision_locked(
        &self,
        _guard: &journal::JournalLock,
        expected_document_revision: u64,
        kind: ManualDecisionKind,
        ledger_revision: u64,
        decided_at_ms: u64,
    ) -> Result<(Document, bool), String> {
        let mut file = self.open()?;
        let mut document = read(&mut file)?;
        let expected = match kind {
            ManualDecisionKind::ManualCompletion => {
                ManualReleaseDecision::manual_completion(&document, ledger_revision, decided_at_ms)?
            }
            ManualDecisionKind::ManualEnd => {
                ManualReleaseDecision::manual_end(&document, ledger_revision, decided_at_ms)?
            }
        };
        if let Some(existing) = document.manual_decisions.iter().rev().find(|existing| {
            existing.document_revision.checked_add(1) == Some(document.revision)
                && existing.kind == expected.kind
                && existing.task_id == expected.task_id
                && existing.generation == expected.generation
                && existing.project_id == expected.project_id
                && existing.ledger_revision == expected.ledger_revision
                && existing.evidence == expected.evidence
                && existing.artifact_binding == expected.artifact_binding
        }) {
            if expected_document_revision == existing.document_revision
                || expected_document_revision == document.revision
            {
                return Ok((document, false));
            }
            return Err("任务文档版本已变化，请重新核对后再确认".into());
        }
        if document.revision != expected_document_revision {
            return Err("任务文档版本已变化，请重新核对后再确认".into());
        }
        if kind == ManualDecisionKind::ManualCompletion && document.manual_decisions.len() >= 31 {
            return Err(
                "人工完成决定最多记录31条，需为人工结束预留最后一条，请先归档旧任务文档".into(),
            );
        }
        if document.manual_decisions.len() >= 32 {
            return Err("人工决定记录数量达到上限32，请先归档旧任务文档".into());
        }
        if encoded_record(&document).is_err() {
            return Err("任务文档已达到人工结束扩展容量，请先归档旧任务文档".into());
        }
        document.manual_decisions.push(expected);
        document.revision = document.revision.checked_add(1).ok_or_else(invalid)?;
        validate_document(&document)?;
        drop(file);
        let limit = if kind == ManualDecisionKind::ManualEnd {
            MANUAL_END_RECORD_LIMIT
        } else {
            RECORD_LIMIT
        };
        append_or_compact_with_limit(&self.path, &document, limit)?;
        Ok((document, true))
    }

    #[cfg(test)]
    pub(crate) fn reserve_external_receipt(
        &self,
        expected_revision: u64,
        receipt: ExternalReceipt,
    ) -> Result<(), String> {
        let (_, changed) =
            self.reserve_external_receipt_without_notification(expected_revision, receipt)?;
        if changed {
            self.notify_change();
        }
        Ok(())
    }

    pub(crate) fn reserve_external_receipt_without_notification(
        &self,
        expected_revision: u64,
        receipt: ExternalReceipt,
    ) -> Result<(Document, bool), String> {
        validate_external_receipt(&receipt)?;
        if receipt.manual_reconciliation.is_some() {
            return Err("人工核实记录只能通过专用入口登记".into());
        }
        if !receipt.awaiting_result {
            return Err("外部执行必须先登记待核实回执".into());
        }
        self.update_with_change(|document| {
            if document.revision != expected_revision
                || document.external_receipts.iter().any(|item| {
                    item.idempotency_key == receipt.idempotency_key
                        || (item.operation_kind == receipt.operation_kind
                            && item.external_system == receipt.external_system
                            && item.external_object == receipt.external_object
                            && item.action == receipt.action
                            && item.artifact_binding_sha256 == receipt.artifact_binding_sha256
                            && (item.status == "UNKNOWN"
                                || receipt.operation_kind == "knowledge_candidate"))
                })
            {
                return Err("外部操作已登记或任务文档已变更，请刷新回执后核实".into());
            }
            document.external_receipts.push(receipt);
            document.evidence = None;
            Ok(true)
        })
    }

    pub(crate) fn complete_external_receipt(
        &self,
        pending: &ExternalReceipt,
        status: &str,
        detail: String,
    ) -> Result<(), String> {
        self.update(|document| {
            let receipt = document
                .external_receipts
                .iter_mut()
                .find(|receipt| {
                    *receipt == pending
                        && receipt.awaiting_result
                        && receipt.manual_reconciliation.is_none()
                })
                .ok_or("执行回执已变化，请核实外部结果")?;
            receipt.status = status.into();
            receipt.detail = detail;
            receipt.awaiting_result = false;
            receipt.verified_execution = status == "SUCCEEDED";
            Ok(true)
        })?;
        Ok(())
    }

    /// Records an explicit human reconciliation under the document lock. The
    /// original receipt stays byte-for-byte unchanged; repeating the same
    /// result and basis is idempotent and does not refresh its timestamp.
    pub(crate) fn reconcile_external_receipt_without_notification(
        &self,
        expected_revision: u64,
        receipt_id: &str,
        result: &str,
        basis: &str,
        recorded_at_ms: u64,
    ) -> Result<(Document, bool), String> {
        if !text(receipt_id, 160) {
            return Err("回执编号无效".into());
        }
        validate_manual_reconciliation_input(result, basis)?;
        let reconciliation = ManualReconciliation {
            result: result.into(),
            basis: basis.into(),
            recorded_at_ms,
        };
        validate_manual_reconciliation(&reconciliation)?;
        self.update_with_change(|document| {
            if document.revision != expected_revision {
                return Err("任务文档已变化，请重新核对后再登记人工核实".into());
            }
            let receipt = document
                .external_receipts
                .iter_mut()
                .find(|receipt| receipt.receipt_id == receipt_id)
                .ok_or_else(|| "待核实的原外部回执不存在，请刷新".to_string())?;
            if let Some(existing) = &receipt.manual_reconciliation {
                if existing.result == result && existing.basis == basis {
                    return Ok(false);
                }
                return Err("该回执已有人工核实记录，拒绝覆盖或改写".into());
            }
            if !receipt.is_unresolved() {
                return Err("该回执已不是待核实状态，不能登记人工核实".into());
            }
            if recorded_at_ms < receipt.recorded_at_ms {
                return Err("人工核实时间早于原回执时间，拒绝登记".into());
            }
            receipt.manual_reconciliation = Some(reconciliation);
            document.evidence = None;
            Ok(true)
        })
    }

    fn update(
        &self,
        apply: impl FnOnce(&mut Document) -> Result<bool, String>,
    ) -> Result<Document, String> {
        let (document, changed) = self.update_with_change(apply)?;
        if changed {
            self.notify_change();
        }
        Ok(document)
    }

    fn update_with_change(
        &self,
        apply: impl FnOnce(&mut Document) -> Result<bool, String>,
    ) -> Result<(Document, bool), String> {
        let (document, changed) = {
            let _guard = self.lock(false)?;
            let mut file = self.open()?;
            let mut document = read(&mut file)?;
            if apply(&mut document)? {
                document.revision = document.revision.checked_add(1).ok_or_else(invalid)?;
                validate_document(&document)?;
                drop(file);
                append_or_compact(&self.path, &document)?;
                (document, true)
            } else {
                (document, false)
            }
        };
        Ok((document, changed))
    }
    /// Convenience wrapper for document-level tests. Recovery production paths
    /// use the deferred method below so notification waits for the outer lock.
    #[cfg(test)]
    pub(crate) fn reassociate_session(
        &self,
        expected_previous: &str,
        link: SessionLink,
    ) -> Result<Document, String> {
        let (document, changed) =
            self.reassociate_session_without_notification(expected_previous, link)?;
        if changed {
            self.notify_change();
        }
        Ok(document)
    }
    /// Reassociates a recovered task without emitting the store's change
    /// notification. The caller must forward the returned `changed` flag after
    /// releasing the outer ledger lock.
    pub(crate) fn reassociate_session_without_notification(
        &self,
        expected_previous: &str,
        link: SessionLink,
    ) -> Result<(Document, bool), String> {
        validate_session_link(&link)?;
        self.update_with_change(|document| {
            let previous = document
                .session_link
                .as_ref()
                .ok_or_else(|| "原会话关联不存在，请刷新".to_string())?;
            if previous == &link {
                return Ok(false);
            }
            if previous.id != expected_previous
                || link.project_path != document.plan.project_id
                || link.tool_id != previous.tool_id
                || document.session_link_history.len() >= 32
                || document
                    .session_link_history
                    .iter()
                    .any(|item| item.id == link.id)
            {
                return Err("原关联已变化、工具不一致或关联历史已达上限，请核实".into());
            }
            document.session_link_history.push(previous.clone());
            document.session_link = Some(link);
            document.evidence = None;
            Ok(true)
        })
    }
    /// Native scheduler only. Renderer commands cannot inject run/report events.
    pub fn record(&self, event: AttemptEvent) -> Result<Document, String> {
        self.update(|document| append_event(document, event))
    }

    /// Records the final reviewer result and its evidence under one document
    /// lock. A changed reviewer input or artifact file invalidates the pass and
    /// records an auditable unknown result instead, never a completion proof.
    pub(crate) fn record_team_review_result(
        &self,
        passed: AttemptEvent,
        rejected: AttemptEvent,
        review_start_sequence: u64,
    ) -> Result<(Document, bool), String> {
        if passed.step_id != "team-reviewer"
            || passed.state != AttemptState::Reported
            || rejected.step_id != "team-reviewer"
            || rejected.state != AttemptState::Unknown
            || passed.id != rejected.id
            || passed.attempt_id != rejected.attempt_id
            || passed.sequence != rejected.sequence
        {
            return Err(invalid());
        }
        let mut accepted = false;
        let document = self.update(|document| {
            if let Some(existing) = document.events.iter().find(|event| event.id == passed.id) {
                if existing != &passed && existing != &rejected {
                    let diagnostics = diagnostic::reviewer_diagnostic_input(document)?;
                    if !diagnostics.blockers.is_empty() {
                        let blocked =
                            reviewer_diagnostic_blocked_event(&passed, &diagnostics.blockers);
                        if existing == &blocked {
                            return Ok(false);
                        }
                    }
                    return Err("事件标识已存在但内容不同，拒绝覆盖".into());
                }
                accepted = existing == &passed
                    && document_evidence_valid(document)
                    && self.artifacts_verified(document);
                return Ok(false);
            }
            let start = document
                .events
                .iter()
                .find(|event| {
                    event.sequence == review_start_sequence
                        && event.attempt_id == passed.attempt_id
                        && event.step_id == "team-reviewer"
                        && event.state == AttemptState::Running
                })
                .ok_or_else(invalid)?;
            let team = start.team.as_ref().ok_or_else(invalid)?;
            let bound = team.input_sha256.as_deref().ok_or_else(invalid)?;
            let inputs_current = validation::team_review_input_matches(
                document,
                start.sequence,
                team.reply.as_deref(),
                bound,
            ) && self.artifacts_verified(document);
            if inputs_current {
                let diagnostics = diagnostic::reviewer_diagnostic_input(document)?;
                if !diagnostics.blockers.is_empty() {
                    let blocked = reviewer_diagnostic_blocked_event(&passed, &diagnostics.blockers);
                    if !append_event(document, blocked)? {
                        return Err("最终审查结果已存在，拒绝重复写入".into());
                    }
                    return Ok(true);
                }
                let mut candidate = document.clone();
                if !append_event(&mut candidate, passed.clone())? {
                    return Err("最终审查结果已存在，拒绝重复写入".into());
                }
                if team_chain_valid(&candidate) && self.artifacts_verified(&candidate) {
                    candidate.evidence = Some(evidence_gate(
                        &candidate,
                        TEAM_EVIDENCE_CHECKER_VERSION,
                        true,
                        true,
                    )?);
                    *document = candidate;
                    accepted = true;
                    return Ok(true);
                }
            }
            if !append_event(document, rejected)? {
                return Err("最终审查结果已存在，拒绝重复写入".into());
            }
            Ok(true)
        })?;
        Ok((document, accepted))
    }
    /// Fills the previously recorded start event after the OS accepted the
    /// child into its containment scope. A conflicting identity is rejected.
    pub fn record_process_identity(
        &self,
        event_id: &str,
        identity: ProcessIdentity,
    ) -> Result<Document, String> {
        validate_process_identity(&identity)?;
        self.update(|document| {
            let event = document
                .events
                .iter_mut()
                .find(|item| item.id == event_id)
                .ok_or_else(|| "启动事件不存在，不能写入进程身份".to_string())?;
            if event.state != AttemptState::Running {
                return Err("只有运行中的启动事件可以写入进程身份".into());
            }
            match &event.process_identity {
                Some(existing) if existing == &identity => Ok(false),
                Some(_) => Err("启动事件已有不同进程身份，拒绝覆盖".into()),
                None => {
                    event.process_identity = Some(identity);
                    document.evidence = None;
                    Ok(true)
                }
            }
        })
    }
    /// Records an explicit stop request before the native process is asked to
    /// stop. Repeating the same request is idempotent; changing its reason is
    /// rejected so the journal cannot rewrite the request history.
    pub fn record_stop_request(&self, event_id: &str, reason: &str) -> Result<Document, String> {
        if !text(reason, 240) {
            return Err("停止原因不能为空且不得超过240字节".into());
        }
        self.update(|document| {
            let event = document
                .events
                .iter_mut()
                .find(|item| item.id == event_id)
                .ok_or_else(|| "启动事件不存在，不能记录停止请求".to_string())?;
            if event.state != AttemptState::Running {
                return Err("只有运行中的启动事件可以记录停止请求".into());
            }
            match &event.stop {
                Some(existing)
                    if existing.requested && !existing.confirmed && existing.reason == reason =>
                {
                    Ok(false)
                }
                Some(_) => Err("启动事件已有不同停止请求，拒绝覆盖".into()),
                None => {
                    event.stop = Some(StopEvidence {
                        requested: true,
                        confirmed: false,
                        reason: reason.into(),
                    });
                    document.evidence = None;
                    Ok(true)
                }
            }
        })
    }
    pub fn reference(&self, relative_path: &str, label: &str) -> Result<Document, String> {
        if !text(label, 120) {
            return Err("请输入不超过120字节的产物名称".into());
        }
        self.update(|document| {
            let (path, bytes) = artifact_bytes(&document.plan, relative_path)?;
            let relative_path = path
                .strip_prefix(&document.plan.output_dir)
                .map_err(io_error)?
                .to_string_lossy()
                .replace('\\', "/");
            let digest = hash(&bytes);
            if document
                .artifacts
                .iter()
                .any(|item| item.relative_path == relative_path && item.sha256 == digest)
            {
                return Ok(false);
            }
            if document.artifacts.len() >= 32 {
                return Err("产物版本数量达到上限32".into());
            }
            let version = document
                .artifacts
                .iter()
                .filter(|item| item.relative_path == relative_path)
                .map(|item| item.version)
                .max()
                .unwrap_or(0)
                + 1;
            let id = hash(format!("{relative_path}\0{digest}").as_bytes());
            document.artifacts.push(Artifact {
                id,
                relative_path,
                sha256: digest,
                bytes: bytes.len() as u64,
                version,
                label: label.into(),
            });
            document.evidence = None;
            Ok(true)
        })
    }

    pub fn write_text_artifact(
        &self,
        relative_path: &str,
        label: &str,
        content: &str,
    ) -> Result<Document, String> {
        if content.len() as u64 > FILE_LIMIT || !text(content, FILE_LIMIT as usize) {
            return Err("本地草稿必须是不超过1MiB的UTF-8文本".into());
        }
        let document = self.snapshot()?;
        let root = validate_roots(&document.plan)?;
        if !safe_relative(relative_path) {
            return Err("草稿路径必须是产物目录内的相对路径".into());
        }
        let requested = root.join(relative_path);
        let parent = requested
            .parent()
            .ok_or_else(|| "草稿父目录无效".to_string())?
            .canonicalize()
            .map_err(|_| "草稿父目录必须已经存在".to_string())?;
        if !parent.starts_with(&root) {
            return Err("草稿路径超出产物目录".into());
        }
        if requested.exists() || fs::symlink_metadata(&requested).is_ok() {
            regular(&requested)?;
            if fs::read(&requested).map_err(io_error)? != content.as_bytes() {
                return Err("草稿文件已经存在且内容不同，拒绝覆盖".into());
            }
        } else {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&requested)
                .map_err(io_error)?;
            file.write_all(content.as_bytes()).map_err(io_error)?;
            file.sync_all().map_err(io_error)?;
        }
        self.reference(relative_path, label)
    }
    pub fn record_evidence(
        &self,
        checker_version: &str,
        worker_passed: bool,
        reviewer_passed: bool,
    ) -> Result<Document, String> {
        self.update(|document| {
            if checker_version == EVIDENCE_CHECKER_VERSION
                && document_involves_diagnostics(document)
            {
                return Err(
                    "任务已登记排障报告或查询证据，旧式受控执行证据不能作为通过依据；请使用“自动拆解并派发”完成最终审查"
                        .into(),
                );
            }
            document.evidence = Some(evidence_gate(
                document,
                checker_version,
                worker_passed,
                reviewer_passed,
            )?);
            Ok(true)
        })
    }

    pub fn evidence_valid(&self, checker_version: &str) -> bool {
        self.snapshot()
            .map(|document| self.evidence_valid_document(&document, checker_version))
            .unwrap_or(false)
    }

    pub fn evidence_valid_document(&self, document: &Document, checker_version: &str) -> bool {
        evidence_valid_document(document, checker_version) && self.artifacts_verified(document)
    }

    pub fn evidence_valid_for_document(&self, document: &Document) -> bool {
        document_evidence_valid(document) && self.artifacts_verified(document)
    }

    pub(crate) fn evidence_valid_for_document_with_artifacts(
        &self,
        document: &Document,
        artifacts_verified: bool,
    ) -> bool {
        document_evidence_valid(document) && artifacts_verified
    }

    pub(crate) fn artifacts_verified(&self, document: &Document) -> bool {
        let mut checked_paths = std::collections::HashSet::new();
        document.artifacts.iter().rev().all(|artifact| {
            if !checked_paths.insert(artifact.relative_path.as_str()) {
                return true;
            }
            artifact_bytes(&document.plan, &artifact.relative_path)
                .map(|(_, bytes)| hash(&bytes) == artifact.sha256)
                .unwrap_or(false)
        })
    }

    pub fn preview(&self, id: &str) -> Result<ArtifactPreview, String> {
        let document = self.snapshot()?;
        self.preview_document(&document, id, true)
    }

    /// Reuses an already verified history record and never offers a data-tool
    /// refresh from the read-only history surface.
    pub fn preview_history(
        &self,
        document: &Document,
        id: &str,
    ) -> Result<ArtifactPreview, String> {
        self.preview_document(document, id, false)
    }

    fn preview_document(
        &self,
        document: &Document,
        id: &str,
        allow_query_refresh: bool,
    ) -> Result<ArtifactPreview, String> {
        let artifact = document
            .artifacts
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| "产物引用不存在".to_string())?;
        let (path, bytes) = artifact_bytes(&document.plan, &artifact.relative_path)?;
        if hash(&bytes) != artifact.sha256 {
            return Err("文件内容已变化，当前内容不再属于此版本；请登记新版本".into());
        }
        let binary = binary_preview(&path, &bytes)?;
        let content = if binary.is_some() {
            String::new()
        } else {
            String::from_utf8(bytes).map_err(io_error)?
        };
        Ok(ArtifactPreview {
            id: id.into(),
            sha256: artifact.sha256.clone(),
            can_refresh_query: allow_query_refresh
                && crate::data_mcp::can_refresh_evidence(&artifact.relative_path, &content),
            content,
            binary,
        })
    }

    pub fn history_artifact_verified(&self, document: &Document, artifact: &Artifact) -> bool {
        artifact_bytes(&document.plan, &artifact.relative_path)
            .map(|(_, bytes)| hash(&bytes) == artifact.sha256)
            .unwrap_or(false)
    }
}

fn apply_external_receipt(
    document: &mut Document,
    receipt: ExternalReceipt,
) -> Result<bool, String> {
    if receipt.manual_reconciliation.is_some() {
        return Err("人工核实记录只能通过专用入口登记".into());
    }
    if let Some(existing) = document
        .external_receipts
        .iter()
        .find(|item| item.idempotency_key == receipt.idempotency_key)
    {
        let same = existing.receipt_id == receipt.receipt_id
            && existing.operation_kind == receipt.operation_kind
            && existing.external_system == receipt.external_system
            && existing.external_object == receipt.external_object
            && existing.action == receipt.action
            && existing.authorization_id == receipt.authorization_id
            && existing.status == receipt.status
            && existing.detail == receipt.detail
            && existing.awaiting_result == receipt.awaiting_result
            && existing.verified_execution == receipt.verified_execution
            && existing.artifact_binding_sha256 == receipt.artifact_binding_sha256;
        return if same {
            Ok(false)
        } else {
            Err("外部回执幂等键已用于不同内容，拒绝覆盖".into())
        };
    }
    let authorization = document
        .authorizations
        .iter()
        .find(|item| item.authorization_id == receipt.authorization_id)
        .ok_or_else(|| "外部回执引用的授权不存在".to_string())?;
    if authorization.object != receipt.external_object
        || authorization.action != receipt.action
        || authorization.artifact_binding_sha256 != receipt.artifact_binding_sha256
        || receipt.recorded_at_ms < authorization.granted_at_ms
        || authorization
            .expires_at_ms
            .is_some_and(|expires| receipt.recorded_at_ms > expires)
    {
        return Err("外部回执与具体对象、动作、产物版本或授权有效期不一致".into());
    }
    if document.external_receipts.len() >= 64 {
        return Err("外部回执数量达到上限64".into());
    }
    document.external_receipts.push(receipt);
    document.evidence = None;
    Ok(true)
}

impl Document {
    pub fn artifact_binding(&self, artifact_ids: &[String]) -> Result<String, String> {
        if artifact_ids.is_empty() || artifact_ids.len() > 32 {
            return Err("授权必须绑定至少一个、最多32个当前产物版本".into());
        }
        let mut bindings = artifact_ids
            .iter()
            .map(|id| {
                let artifact = self
                    .artifacts
                    .iter()
                    .find(|item| item.id == *id)
                    .ok_or_else(|| "授权绑定的产物版本不存在".to_string())?;
                let (_, bytes) = artifact_bytes(&self.plan, &artifact.relative_path)?;
                if hash(&bytes) != artifact.sha256 {
                    return Err("授权绑定的产物内容已变化，请先登记新版本".into());
                }
                Ok(format!("{}:{}", artifact.id, artifact.sha256))
            })
            .collect::<Result<Vec<_>, String>>()?;
        bindings.sort();
        bindings.dedup();
        if bindings.len() != artifact_ids.len() {
            return Err("授权绑定的产物版本不能重复".into());
        }
        Ok(hash(
            serde_json::to_string(&bindings)
                .map_err(io_error)?
                .as_bytes(),
        ))
    }

    pub fn evidence_valid(&self, checker_version: &str) -> bool {
        evidence_valid_document(self, checker_version)
    }
}

fn read(file: &mut File) -> Result<Document, String> {
    if file.metadata().map_err(io_error)?.len() > JOURNAL_LIMIT {
        return Err(invalid());
    }
    file.seek(SeekFrom::Start(0)).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(JOURNAL_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    let text = std::str::from_utf8(&bytes).map_err(io_error)?;
    if bytes.len() as u64 > JOURNAL_LIMIT || !text.starts_with(HEADER) || !text.ends_with('\n') {
        return Err(invalid());
    }
    let mut last: Option<Document> = None;
    let mut lines = text[HEADER.len()..].lines().peekable();
    while let Some(line) = lines.next() {
        let is_last = lines.peek().is_none();
        let record_len = line.len() + 1;
        let extended = record_len > RECORD_LIMIT;
        if record_len > MANUAL_END_RECORD_LIMIT || (extended && !is_last) {
            return Err(invalid());
        }
        let record: Record = serde_json::from_str(line).map_err(|_| invalid())?;
        validate_document(&record.document)?;
        let encoded = serde_json::to_vec(&record.document).map_err(io_error)?;
        if hash(&encoded) != record.sha256 {
            return Err(invalid());
        }
        if extended && !manual_end_extension_record(last.as_ref(), &record.document) {
            return Err(invalid());
        }
        if let Some(before) = &last {
            if record.document.revision != before.revision + 1
                || record.document.plan != before.plan
                || record.document.source != before.source
                || !session_link_history_preserved(before, &record.document)
                || !authorization_history_preserved(before, &record.document)
                || !receipt_history_preserved(before, &record.document)
                || !record
                    .document
                    .readonly_query_evidence
                    .starts_with(&before.readonly_query_evidence)
                || !record
                    .document
                    .readonly_query_refresh_checks
                    .starts_with(&before.readonly_query_refresh_checks)
                || !record
                    .document
                    .diagnostic_reports
                    .starts_with(&before.diagnostic_reports)
                || !manual_decision_history_preserved(before, &record.document)
                || !before.events.iter().all(|old| {
                    record
                        .document
                        .events
                        .iter()
                        .any(|current| event_history_preserved(old, current))
                })
                || !record.document.artifacts.starts_with(&before.artifacts)
            {
                return Err(invalid());
            }
        } else if record.document.revision == 0
            || (record.document.revision == 1
                && (!record.document.events.is_empty()
                    || !record.document.artifacts.is_empty()
                    || record.document.session_link.is_some()
                    || !record.document.session_link_history.is_empty()
                    || !record.document.readonly_query_evidence.is_empty()
                    || !record.document.readonly_query_refresh_checks.is_empty()
                    || !record.document.diagnostic_reports.is_empty()
                    || !record.document.manual_decisions.is_empty()))
        {
            return Err(invalid());
        }
        last = Some(record.document);
    }
    last.ok_or_else(invalid)
}

fn history_file_parts(name: &str) -> Option<(String, u64)> {
    let rest = name.strip_prefix(HISTORY_FILE_PREFIX)?;
    let base = rest.strip_suffix(".log")?;
    let (digest, generation_text) = base.rsplit_once('-')?;
    let digest_valid = digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let generation = generation_text.parse::<u64>().ok()?;
    if !digest_valid || generation == 0 || generation.to_string() != generation_text {
        return None;
    }
    Some((digest.to_owned(), generation))
}

pub fn valid_history_file_name(name: &str) -> bool {
    history_file_parts(name).is_some()
}

pub fn teambition_plan_task_id(board_task_id: &str) -> String {
    let digest = hash(format!("teambition-plan\0{board_task_id}").as_bytes());
    format!("{TEAMBITION_PLAN_TASK_PREFIX}{digest}")
}

pub fn is_teambition_plan_task_id(task_id: &str) -> bool {
    task_id
        .strip_prefix(TEAMBITION_PLAN_TASK_PREFIX)
        .is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

pub fn github_issue_plan_task_id(node_id: &str) -> String {
    github_issue_task_id(node_id)
}

pub fn is_github_issue_plan_task_id(task_id: &str) -> bool {
    task_id
        .strip_prefix(GITHUB_ISSUE_PLAN_TASK_PREFIX)
        .is_some_and(valid_source_digest)
}

pub fn is_sourced_plan_task_id(task_id: &str) -> bool {
    is_teambition_plan_task_id(task_id) || is_github_issue_plan_task_id(task_id)
}

fn valid_source_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn modified_millis(metadata: &fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct HistoryCandidate {
    pub file_name: String,
    pub modified_at_ms: u64,
    generation: u64,
    digest: String,
    path: PathBuf,
}

impl HistoryCandidate {
    pub fn read(&self) -> Result<Document, String> {
        let metadata = fs::symlink_metadata(&self.path).map_err(io_error)?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err("历史任务日志必须是普通文件".into());
        }
        let mut file = File::open(&self.path).map_err(io_error)?;
        let document = read(&mut file)?;
        if document.plan.generation != self.generation
            || hash(document.plan.task_id.as_bytes()) != self.digest
        {
            return Err(invalid());
        }
        Ok(document)
    }
}

/// Scans only metadata for canonical task-document log names in the fixed
/// ledger directory. Lock, compaction and archive companions are filtered.
pub fn history_candidates(directory: &Path) -> Result<Vec<HistoryCandidate>, String> {
    if !directory.is_dir() {
        return Err(invalid());
    }
    let directory = directory.canonicalize().map_err(io_error)?;
    let entries = fs::read_dir(&directory).map_err(io_error)?;
    let mut candidates = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= HISTORY_SCAN_LIMIT {
            return Err(invalid());
        }
        let entry = entry.map_err(io_error)?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some((digest, generation)) = history_file_parts(name) else {
            continue;
        };
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        candidates.push(HistoryCandidate {
            file_name: name.to_owned(),
            modified_at_ms: modified_millis(&metadata),
            generation,
            digest,
            path,
        });
    }
    candidates.sort_by(|left, right| {
        right
            .modified_at_ms
            .cmp(&left.modified_at_ms)
            .then_with(|| left.file_name.cmp(&right.file_name))
    });
    Ok(candidates)
}

fn session_link_history_preserved(old: &Document, current: &Document) -> bool {
    if old.session_link == current.session_link {
        return old.session_link_history == current.session_link_history;
    }
    match (&old.session_link, &current.session_link) {
        (None, Some(_)) => old.session_link_history == current.session_link_history,
        (Some(before), Some(after)) => {
            current.session_link_history.len() == old.session_link_history.len() + 1
                && current
                    .session_link_history
                    .starts_with(&old.session_link_history)
                && current.session_link_history.last() == Some(before)
                && before.tool_id == after.tool_id
                && before.id != after.id
        }
        _ => false,
    }
}
fn event_history_preserved(old: &AttemptEvent, current: &AttemptEvent) -> bool {
    if old == current {
        return true;
    }
    if old.id != current.id
        || old.sequence != current.sequence
        || old.attempt_id != current.attempt_id
        || old.step_id != current.step_id
        || old.state != current.state
        || old.summary != current.summary
        || old.team != current.team
        || old.state != AttemptState::Running
    {
        return false;
    }
    let identity_added = old.process_identity.is_none() && current.process_identity.is_some();
    let identity_preserved = old.process_identity == current.process_identity || identity_added;
    let stop_added = old.stop.is_none()
        && current
            .stop
            .as_ref()
            .is_some_and(|stop| stop.requested && !stop.confirmed);
    let stop_preserved = old.stop == current.stop || stop_added;
    identity_preserved && stop_preserved && (identity_added || stop_added)
}
fn authorization_history_preserved(old: &Document, current: &Document) -> bool {
    current.authorizations.starts_with(&old.authorizations)
}
fn manual_decision_history_preserved(old: &Document, current: &Document) -> bool {
    let old_len = old.manual_decisions.len();
    let current_len = current.manual_decisions.len();
    if current_len == old_len {
        return current.manual_decisions == old.manual_decisions;
    }
    let Some(expected_len) = old_len.checked_add(1) else {
        return false;
    };
    let Some(next_revision) = old.revision.checked_add(1) else {
        return false;
    };
    if current_len != expected_len {
        return false;
    }
    let decision = &current.manual_decisions[old_len];
    if decision.document_revision != old.revision {
        return false;
    }
    let valid_decision = match decision.kind {
        ManualDecisionKind::ManualCompletion => {
            decision.evidence == old.evidence
                && document_evidence_valid(old)
                && decision.artifact_binding
                    == ManualDecisionArtifactBinding::from_artifacts(&old.artifacts).ok()
        }
        ManualDecisionKind::ManualEnd => {
            decision.evidence.is_none() && decision.artifact_binding.is_none()
        }
    };
    if !valid_decision {
        return false;
    }
    let mut expected = old.clone();
    expected.revision = next_revision;
    expected.manual_decisions.push(decision.clone());
    expected == *current
}

fn manual_end_extension_record(before: Option<&Document>, current: &Document) -> bool {
    let Some(decision) = current.manual_decisions.last() else {
        return false;
    };
    if decision.kind != ManualDecisionKind::ManualEnd {
        return false;
    }
    match before {
        Some(before) => {
            before.revision.checked_add(1) == Some(current.revision)
                && before.manual_decisions.len().checked_add(1)
                    == Some(current.manual_decisions.len())
                && decision.document_revision == before.revision
        }
        None => decision.document_revision.checked_add(1) == Some(current.revision),
    }
}
fn receipt_history_preserved(old: &Document, current: &Document) -> bool {
    current.external_receipts.len() >= old.external_receipts.len()
        && old
            .external_receipts
            .iter()
            .zip(&current.external_receipts)
            .all(|(before, after)| {
                if before == after {
                    return true;
                }
                if before.is_unresolved() && after.manual_reconciliation.is_some() {
                    let mut reconciled = before.clone();
                    reconciled.manual_reconciliation = after.manual_reconciliation.clone();
                    if reconciled == *after {
                        return true;
                    }
                }
                if !before.awaiting_result
                    || after.awaiting_result
                    || before.manual_reconciliation.is_some()
                    || after.manual_reconciliation.is_some()
                {
                    return false;
                }
                let mut completed = before.clone();
                completed.awaiting_result = false;
                completed.verified_execution = after.verified_execution;
                completed.status.clone_from(&after.status);
                completed.detail.clone_from(&after.detail);
                completed == *after
            })
}
fn append_event(document: &mut Document, event: AttemptEvent) -> Result<bool, String> {
    validate_event(&event, &document.plan)?;
    if let Some(existing) = document.events.iter().find(|item| item.id == event.id) {
        if existing == &event {
            return Ok(false);
        }
        return Err("事件标识已存在但内容不同，拒绝覆盖".into());
    }
    if document.events.len() >= 128
        || document
            .events
            .iter()
            .any(|item| item.sequence == event.sequence)
    {
        return Err("事件序号冲突或已达到数量上限".into());
    }
    document.events.push(event);
    document.events.sort_by_key(|item| item.sequence);
    document.evidence = None;
    Ok(true)
}
fn evidence_gate(
    document: &Document,
    checker_version: &str,
    worker_passed: bool,
    reviewer_passed: bool,
) -> Result<EvidenceGate, String> {
    if !text(checker_version, 120) || !worker_passed || !reviewer_passed {
        return Err("证据闸门必须包含通过的执行与验收结果".into());
    }
    let encoded_plan = serde_json::to_vec(&document.plan).map_err(io_error)?;
    let attempt_payload = document
        .events
        .iter()
        .map(|event| serde_json::to_vec(event).map_err(io_error))
        .collect::<Result<Vec<_>, _>>()?;
    let artifact_payload = document
        .artifacts
        .iter()
        .map(|artifact| serde_json::to_vec(artifact).map_err(io_error))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(EvidenceGate {
        checker_version: checker_version.into(),
        plan_sha256: hash(&encoded_plan),
        attempt_sha256: hash(&serde_json::to_vec(&attempt_payload).map_err(io_error)?),
        artifact_sha256: hash(&serde_json::to_vec(&artifact_payload).map_err(io_error)?),
        generated_at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        worker_passed,
        reviewer_passed,
    })
}

fn reviewer_diagnostic_blocked_event(passed: &AttemptEvent, blockers: &[String]) -> AttemptEvent {
    let mut blocked = passed.clone();
    blocked.state = AttemptState::Blocked;
    blocked.summary = diagnostic_review_blocker_summary(blockers);
    blocked
}

fn diagnostic_review_blocker_summary(blockers: &[String]) -> String {
    const LIMIT: usize = 2048;
    let prefix = "后端诊断材料门禁未通过，不能记为通过：";
    let suffix = "。请按阻塞原因续查原作业、核对原回执或补证，生成包含当前相关证据且待核实为空的新排障报告，再回复当前最终审查重试。";
    let mut middle = String::new();
    for blocker in blockers {
        let blocker = agentterm_core::automation::redact_sensitive_text(blocker);
        let separator = if middle.is_empty() { "" } else { "；" };
        let summary_len =
            prefix.len() + middle.len() + separator.len() + blocker.len() + suffix.len();
        if summary_len <= LIMIT {
            middle.push_str(separator);
            middle.push_str(&blocker);
            continue;
        }
        if middle.is_empty() {
            let available = LIMIT.saturating_sub(prefix.len() + suffix.len()).max(3);
            let mut clipped = String::new();
            for character in blocker.chars() {
                if clipped.len() + character.len_utf8() > available - 1 {
                    break;
                }
                clipped.push(character);
            }
            clipped.push('…');
            middle = clipped;
        }
        break;
    }
    format!("{prefix}{middle}{suffix}")
}

fn encoded_record(document: &Document) -> Result<Vec<u8>, String> {
    encoded_record_with_limit(document, RECORD_LIMIT)
}

fn encoded_record_with_limit(document: &Document, limit: usize) -> Result<Vec<u8>, String> {
    let encoded = serde_json::to_vec(document).map_err(io_error)?;
    let record = Record {
        document: document.clone(),
        sha256: hash(&encoded),
    };
    let mut line = serde_json::to_vec(&record).map_err(io_error)?;
    line.push(b'\n');
    if line.len() > limit {
        return Err("任务文档容量已满，请人工归档".into());
    }
    Ok(line)
}

fn append_or_compact(path: &Path, document: &Document) -> Result<(), String> {
    append_or_compact_with_limit(path, document, RECORD_LIMIT)
}

fn append_or_compact_with_limit(
    path: &Path,
    document: &Document,
    limit: usize,
) -> Result<(), String> {
    let line = encoded_record_with_limit(document, limit)?;
    let existing_len = path.metadata().map_err(io_error)?.len();
    if existing_len.saturating_add(line.len() as u64) > JOURNAL_LIMIT {
        let mut compacted = Vec::with_capacity(HEADER.len() + line.len());
        compacted.extend_from_slice(HEADER.as_bytes());
        compacted.extend_from_slice(&line);
        journal::replace_and_archive(path, &compacted).map_err(io_error)?;
    } else {
        journal::append(path, &line, false).map_err(io_error)?;
    }
    Ok(())
}
fn safe_relative(raw: &str) -> bool {
    text(raw, 4096)
        && !raw.contains('\\')
        && !raw.contains(':')
        && Path::new(raw)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
fn artifact_bytes(plan: &TaskPlan, relative: &str) -> Result<(PathBuf, Vec<u8>), String> {
    let root = validate_roots(plan)?;
    if !safe_relative(relative) {
        return Err("只接受产物目录内的相对文件路径".into());
    }
    let path = crate::project_files::resolve(&root, relative)?;
    regular(&path)?;
    let extension = extension(&path);
    let binary = is_binary_extension(&extension);
    if (!binary && !TEXT_ARTIFACT_EXTENSIONS.contains(&extension.as_str()))
        || path
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with('.'))
    {
        return Err("仅支持文本、PNG、JPEG、GIF、WebP 和 PDF 产物".into());
    }
    let file = File::open(&path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file()
        || file.metadata().map_err(io_error)?.len() > FILE_LIMIT
    {
        return Err("产物须为不超过 1 MiB 的普通文件".into());
    }
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err("产物须为不超过 1 MiB 的普通文件".into());
    }
    if binary {
        validate_media(&extension, &bytes)?;
    } else if std::str::from_utf8(&bytes).is_err() {
        return Err("文本产物必须使用 UTF-8 编码".into());
    }
    if crate::project_files::resolve(&root, relative)? != path {
        return Err("产物位置已变化，请重新选择".into());
    }
    Ok((path, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn fixture() -> (DocumentStore, TaskPlan) {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let id = format!(
            "document-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let plan = TaskPlan {
            task_id: id.clone(),
            generation: 1,
            project_id: root.to_string_lossy().into_owned(),
            goal: "核对草稿".into(),
            owner: "owner".into(),
            scope: "local only".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行者".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收者".into(),
                },
            ],
        };
        (DocumentStore::at(&root, &id, 1).unwrap(), plan)
    }
    fn event(end: bool) -> AttemptEvent {
        AttemptEvent {
            id: format!("1:2:0:{}", if end { "result" } else { "start" }),
            sequence: if end { 5 } else { 4 },
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: if end {
                AttemptState::Reported
            } else {
                AttemptState::Running
            },
            summary: "证据说明".into(),
            process_identity: None,
            stop: None,
            team: None,
        }
    }
    #[test]
    fn plan_survives_reopen_and_cannot_be_overwritten() {
        let (store, plan) = fixture();
        assert!(!store.exists());
        assert!(store.snapshot().is_err());
        let created = store.create(plan.clone()).unwrap();
        let reopened = DocumentStore::at(store.path.parent().unwrap(), &plan.task_id, 1).unwrap();
        assert_eq!(reopened.snapshot().unwrap(), created);
        assert_eq!(store.create(plan.clone()).unwrap(), created);
        let mut changed = plan;
        changed.goal = "different".into();
        assert!(store.create(changed).is_err());
        assert_eq!(store.snapshot().unwrap(), created);
    }

    #[test]
    fn change_notifier_tracks_real_create_and_update_only() {
        let (store, plan) = fixture();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let store = store.with_change_notifier(sender);

        assert!(store.snapshot().is_err());
        assert!(receiver.try_recv().is_err());
        store.create(plan.clone()).unwrap();
        assert!(receiver.try_recv().is_ok());
        store.create(plan.clone()).unwrap();
        store.snapshot().unwrap();
        assert!(receiver.try_recv().is_err());

        let mut conflicting = plan;
        conflicting.goal = "different".into();
        assert!(store.create(conflicting).is_err());
        assert!(receiver.try_recv().is_err());

        store.record(event(false)).unwrap();
        assert!(receiver.try_recv().is_ok());
        let duplicate = store.record(event(false)).unwrap();
        assert_eq!(duplicate.revision, 2);
        assert!(receiver.try_recv().is_err());
        let reported = store.record(event(true)).unwrap();
        assert_eq!(reported.revision, 3);
        assert!(receiver.try_recv().is_ok());

        let mut conflict = event(true);
        conflict.summary = "different".into();
        assert!(store.record(conflict).is_err());
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn deferred_document_writes_return_changes_without_notifying() {
        let (store, plan) = fixture();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let store = store.with_change_notifier(sender.clone());

        let (_, created) = store.create_without_notification(plan.clone()).unwrap();
        assert!(created);
        assert!(receiver.try_recv().is_err());
        let (_, duplicate) = store.create_without_notification(plan.clone()).unwrap();
        assert!(!duplicate);
        assert!(receiver.try_recv().is_err());

        let first = SessionLink {
            id: "session-first".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: plan.project_id.clone(),
        };
        store.associate_session(first.clone()).unwrap();
        assert!(receiver.try_recv().is_ok());
        let second = SessionLink {
            id: "session-second".into(),
            ..first.clone()
        };
        let (updated, changed) = store
            .reassociate_session_without_notification(&first.id, second.clone())
            .unwrap();
        assert!(changed);
        assert_eq!(updated.session_link, Some(second.clone()));
        assert!(receiver.try_recv().is_err());
        let (_, duplicate) = store
            .reassociate_session_without_notification(&first.id, second.clone())
            .unwrap();
        assert!(!duplicate);
        assert!(receiver.try_recv().is_err());

        let third = SessionLink {
            id: "session-third".into(),
            ..second.clone()
        };
        assert!(
            store
                .reassociate_session_without_notification("stale-id", third)
                .is_err()
        );
        assert!(receiver.try_recv().is_err());

        sender.try_send(()).unwrap();
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn change_notifier_does_not_affect_writes_after_receiver_drop() {
        let (store, plan) = fixture();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        drop(receiver);
        let store = store.with_change_notifier(sender);
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
    }

    #[test]
    fn local_text_artifact_is_created_idempotently_and_referenced() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let first = store
            .write_text_artifact("draft.sql", "草稿 SQL", "SELECT 1;\n")
            .unwrap();
        assert_eq!(first.artifacts.len(), 1);
        let second = store
            .write_text_artifact("draft.sql", "草稿 SQL", "SELECT 1;\n")
            .unwrap();
        assert_eq!(second.artifacts.len(), 1);
        assert!(
            store
                .write_text_artifact("draft.sql", "草稿 SQL", "SELECT 2;\n")
                .is_err()
        );
    }

    #[test]
    fn authorization_and_external_receipt_are_bound_and_idempotent() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let path = Path::new(&plan.output_dir).join("authorization.md");
        fs::write(&path, "审计材料").unwrap();
        let document = store.reference("authorization.md", "审计材料").unwrap();
        let artifact = &document.artifacts[0];
        let binding = hash(
            serde_json::to_string(&vec![format!("{}:{}", artifact.id, artifact.sha256)])
                .unwrap()
                .as_bytes(),
        );
        let authorization = AuthorizationRecord {
            authorization_id: "auth-1".into(),
            idempotency_key: "auth-key-1".into(),
            user: "user@example".into(),
            object: "giikin.target_node".into(),
            action: "cutover".into(),
            scope: "2026-01-01/2026-01-02".into(),
            artifact_binding_sha256: binding.clone(),
            granted_at_ms: 10,
            expires_at_ms: Some(100),
        };
        let saved = store.record_authorization(authorization.clone()).unwrap();
        assert_eq!(store.record_authorization(authorization).unwrap(), saved);
        let mut retried_authorization = saved.authorizations[0].clone();
        retried_authorization.granted_at_ms = 99;
        assert_eq!(
            store.record_authorization(retried_authorization).unwrap(),
            saved
        );
        let receipt = ExternalReceipt {
            receipt_id: "receipt-1".into(),
            operation_kind: "teambition_status_update".into(),
            external_system: "dataworks".into(),
            external_object: "giikin.target_node".into(),
            action: "cutover".into(),
            authorization_id: "auth-1".into(),
            idempotency_key: "receipt-key-1".into(),
            status: "SUCCEEDED".into(),
            detail: "已回读实例".into(),
            artifact_binding_sha256: binding,
            recorded_at_ms: 20,
            awaiting_result: false,
            verified_execution: false,
            manual_reconciliation: None,
        };
        let completed = store.record_external_receipt(receipt.clone()).unwrap();
        assert_eq!(store.record_external_receipt(receipt).unwrap(), completed);
        let mut retried_receipt = completed.external_receipts[0].clone();
        retried_receipt.recorded_at_ms = 99;
        assert_eq!(
            store.record_external_receipt(retried_receipt).unwrap(),
            completed
        );
        let mut changed = completed.external_receipts[0].clone();
        changed.status = "FAILED".into();
        assert!(store.record_external_receipt(changed).is_err());
    }

    #[test]
    fn reserved_external_operation_survives_reopen_and_cannot_be_replayed() {
        let (store, plan) = fixture();
        let binding = "b".repeat(64);
        store.create(plan).unwrap();
        let document = store
            .record_authorization(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "authorization-1".into(),
                user: "operator".into(),
                object: "project1".into(),
                action: "teambition_create".into(),
                scope: "one task".into(),
                artifact_binding_sha256: binding.clone(),
                granted_at_ms: 10,
                expires_at_ms: Some(30),
            })
            .unwrap();
        let pending = ExternalReceipt {
            receipt_id: "receipt-1".into(),
            operation_kind: "teambition_create".into(),
            external_system: "teambition".into(),
            external_object: "project1".into(),
            action: "teambition_create".into(),
            authorization_id: "auth-1".into(),
            idempotency_key: "request-1".into(),
            status: "UNKNOWN".into(),
            detail: "waiting".into(),
            artifact_binding_sha256: binding,
            recorded_at_ms: 20,
            awaiting_result: true,
            verified_execution: false,
            manual_reconciliation: None,
        };
        let mut expired = pending.clone();
        expired.recorded_at_ms = 31;
        assert!(
            store
                .reserve_external_receipt(document.revision, expired)
                .is_err()
        );
        store
            .reserve_external_receipt(document.revision, pending.clone())
            .unwrap();
        let saved = store.snapshot().unwrap();
        assert_eq!(saved.external_receipts, std::slice::from_ref(&pending));
        let mut duplicate = pending.clone();
        duplicate.receipt_id = "receipt-2".into();
        duplicate.idempotency_key = "request-2".into();
        assert!(
            store
                .reserve_external_receipt(saved.revision, duplicate)
                .is_err()
        );
        store
            .complete_external_receipt(&pending, "SUCCEEDED", "provider receipt".into())
            .unwrap();
        let complete = store.snapshot().unwrap();
        assert!(complete.external_receipts[0].verified_execution);
        assert!(!complete.external_receipts[0].awaiting_result);
        assert!(
            store
                .complete_external_receipt(&pending, "SUCCEEDED", "retry".into())
                .is_err()
        );
    }

    #[test]
    fn manual_reconciliation_preserves_original_receipt_and_is_append_only() {
        let (store, plan) = fixture();
        let binding = "b".repeat(64);
        store.create(plan).unwrap();
        store
            .record_authorization(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "authorization-1".into(),
                user: "operator".into(),
                object: "project1".into(),
                action: "teambition_create".into(),
                scope: "one task".into(),
                artifact_binding_sha256: binding.clone(),
                granted_at_ms: 10,
                expires_at_ms: None,
            })
            .unwrap();
        let before = store
            .record_external_receipt(ExternalReceipt {
                receipt_id: "receipt-1".into(),
                operation_kind: "teambition_create".into(),
                external_system: "teambition".into(),
                external_object: "project1".into(),
                action: "teambition_create".into(),
                authorization_id: "auth-1".into(),
                idempotency_key: "request-1".into(),
                status: "UNKNOWN".into(),
                detail: "等待人工核对外部结果".into(),
                artifact_binding_sha256: binding,
                recorded_at_ms: 20,
                awaiting_result: false,
                verified_execution: false,
                manual_reconciliation: None,
            })
            .unwrap();
        assert!(
            serde_json::to_value(&before.external_receipts[0])
                .unwrap()
                .get("manualReconciliation")
                .is_none()
        );
        let (after, changed) = store
            .reconcile_external_receipt_without_notification(
                before.revision,
                "receipt-1",
                MANUAL_VERIFIED_SUCCEEDED,
                "已人工核对外部对象上的最终状态",
                30,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(after.revision, before.revision + 1);
        assert!(receipt_history_preserved(&before, &after));
        let mut expected = before.external_receipts[0].clone();
        expected.manual_reconciliation = after.external_receipts[0].manual_reconciliation.clone();
        assert_eq!(after.external_receipts[0], expected);
        assert_eq!(after.external_receipts[0].status, "UNKNOWN");
        assert!(!after.external_receipts[0].awaiting_result);
        assert!(!after.external_receipts[0].verified_execution);
        assert!(!after.external_receipts[0].is_unresolved());

        let (retried, changed) = store
            .reconcile_external_receipt_without_notification(
                after.revision,
                "receipt-1",
                MANUAL_VERIFIED_SUCCEEDED,
                "已人工核对外部对象上的最终状态",
                999,
            )
            .unwrap();
        assert!(!changed);
        assert_eq!(retried, after);
        assert!(
            store
                .reconcile_external_receipt_without_notification(
                    after.revision,
                    "receipt-1",
                    MANUAL_VERIFIED_FAILED,
                    "已人工核对外部对象上的最终状态",
                    31,
                )
                .is_err()
        );
        assert!(
            store
                .reconcile_external_receipt_without_notification(
                    after.revision,
                    "receipt-1",
                    MANUAL_VERIFIED_SUCCEEDED,
                    "不同的人工核实依据",
                    31,
                )
                .is_err()
        );
        assert_eq!(store.snapshot().unwrap(), after);

        let mut removed = after.clone();
        removed.external_receipts[0].manual_reconciliation = None;
        assert!(!receipt_history_preserved(&after, &removed));
        let mut rewritten = after.clone();
        rewritten.external_receipts[0]
            .manual_reconciliation
            .as_mut()
            .unwrap()
            .result = MANUAL_VERIFIED_FAILED.into();
        assert!(!receipt_history_preserved(&after, &rewritten));
        assert_eq!(
            store.snapshot().unwrap().external_receipts[0].manual_reconciliation,
            expected.manual_reconciliation
        );
    }

    #[test]
    fn manual_reconciliation_rejects_conflicting_original_receipt_state() {
        assert!(validate_manual_reconciliation_input("SUCCEEDED", "人工核对").is_err());
        assert!(
            validate_manual_reconciliation_input(MANUAL_VERIFIED_SUCCEEDED, "含控制字符\u{1}")
                .is_err()
        );
        assert!(
            validate_manual_reconciliation_input(MANUAL_VERIFIED_SUCCEEDED, &"a".repeat(4097))
                .is_err()
        );
        let (store, plan) = fixture();
        let binding = "c".repeat(64);
        store.create(plan).unwrap();
        store
            .record_authorization(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "authorization-1".into(),
                user: "operator".into(),
                object: "project1".into(),
                action: "teambition_create".into(),
                scope: "one task".into(),
                artifact_binding_sha256: binding.clone(),
                granted_at_ms: 10,
                expires_at_ms: None,
            })
            .unwrap();
        let before = store
            .record_external_receipt(ExternalReceipt {
                receipt_id: "receipt-1".into(),
                operation_kind: "teambition_create".into(),
                external_system: "teambition".into(),
                external_object: "project1".into(),
                action: "teambition_create".into(),
                authorization_id: "auth-1".into(),
                idempotency_key: "request-1".into(),
                status: "UNKNOWN".into(),
                detail: "等待人工核对外部结果".into(),
                artifact_binding_sha256: binding,
                recorded_at_ms: 20,
                awaiting_result: false,
                verified_execution: false,
                manual_reconciliation: None,
            })
            .unwrap();
        let (after, _) = store
            .reconcile_external_receipt_without_notification(
                before.revision,
                "receipt-1",
                MANUAL_VERIFIED_SUCCEEDED,
                "已人工核对成功",
                30,
            )
            .unwrap();

        let mut succeeded = after.external_receipts[0].clone();
        succeeded.status = "SUCCEEDED".into();
        assert!(validate_external_receipt(&succeeded).is_err());
        let mut verified = after.external_receipts[0].clone();
        verified.verified_execution = true;
        assert!(validate_external_receipt(&verified).is_err());

        let mut non_unresolved = before.clone();
        non_unresolved.external_receipts[0].status = "SUCCEEDED".into();
        let mut added_to_success = non_unresolved.clone();
        added_to_success.external_receipts[0].manual_reconciliation =
            after.external_receipts[0].manual_reconciliation.clone();
        assert!(!receipt_history_preserved(
            &non_unresolved,
            &added_to_success
        ));
    }

    #[test]
    fn reconciled_unknown_receipt_still_rejects_same_request_registration() {
        let (store, plan) = fixture();
        let binding = "e".repeat(64);
        store.create(plan).unwrap();
        let authorized = store
            .record_authorization(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "authorization-1".into(),
                user: "operator".into(),
                object: "project1".into(),
                action: "teambition_create".into(),
                scope: "one task".into(),
                artifact_binding_sha256: binding.clone(),
                granted_at_ms: 10,
                expires_at_ms: None,
            })
            .unwrap();
        let pending = ExternalReceipt {
            receipt_id: "receipt-1".into(),
            operation_kind: "teambition_create".into(),
            external_system: "teambition".into(),
            external_object: "project1".into(),
            action: "teambition_create".into(),
            authorization_id: "auth-1".into(),
            idempotency_key: "request-1".into(),
            status: "UNKNOWN".into(),
            detail: "等待人工核对外部结果".into(),
            artifact_binding_sha256: binding,
            recorded_at_ms: 20,
            awaiting_result: true,
            verified_execution: false,
            manual_reconciliation: None,
        };
        store
            .reserve_external_receipt(authorized.revision, pending.clone())
            .unwrap();
        let reserved = store.snapshot().unwrap();
        let (reconciled, changed) = store
            .reconcile_external_receipt_without_notification(
                reserved.revision,
                "receipt-1",
                MANUAL_VERIFIED_SUCCEEDED,
                "人工核对外部成功",
                30,
            )
            .unwrap();
        assert!(changed);
        assert!(reconciled.external_receipts[0].awaiting_result);
        assert!(
            store
                .reserve_external_receipt(reconciled.revision, pending)
                .is_err()
        );
        assert_eq!(store.snapshot().unwrap(), reconciled);
    }

    #[test]
    fn session_link_is_write_once_and_survives_reopen() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let link = SessionLink {
            id: "session-1".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: plan.project_id.clone(),
        };
        let linked = store.associate_session(link.clone()).unwrap();
        assert_eq!(linked.session_link, Some(link.clone()));
        assert_eq!(store.associate_session(link).unwrap(), linked);
        let different = SessionLink {
            id: "session-2".into(),
            ..linked.session_link.clone().unwrap()
        };
        assert!(store.associate_session(different).is_err());
        assert_eq!(store.snapshot().unwrap().session_link, linked.session_link);
    }

    #[test]
    fn explicit_reassociation_keeps_history_and_rejects_conflicts() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let first = SessionLink {
            id: "session-first".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: plan.project_id.clone(),
        };
        store.associate_session(first.clone()).unwrap();
        let second = SessionLink {
            id: "session-second".into(),
            ..first.clone()
        };
        assert!(store.associate_session(second.clone()).is_err());
        assert!(
            store
                .reassociate_session("stale-id", second.clone())
                .is_err()
        );
        assert!(
            store
                .reassociate_session(
                    &first.id,
                    SessionLink {
                        tool_id: "codex".into(),
                        ..second.clone()
                    }
                )
                .is_err()
        );
        let updated = store
            .reassociate_session(&first.id, second.clone())
            .unwrap();
        assert_eq!(updated.session_link_history, vec![first.clone()]);
        assert_eq!(updated.session_link, Some(second.clone()));
        assert_eq!(store.snapshot().unwrap(), updated);
        assert_eq!(
            store
                .reassociate_session(&first.id, second.clone())
                .unwrap(),
            updated
        );
        assert!(store.reassociate_session(&second.id, first).is_err());
        // A hash-valid history rewrite must still fail the append contract.
        let mut rewritten = updated.clone();
        rewritten.session_link_history.clear();
        assert!(!session_link_history_preserved(&updated, &rewritten));
    }
    #[test]
    fn evidence_is_bound_to_attempts_and_artifacts_and_expires_on_change() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let evidence_path = Path::new(&plan.output_dir).join("evidence.md");
        std::fs::write(&evidence_path, "original").unwrap();
        store.reference("evidence.md", "证据文件").unwrap();
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        let evidenced = store
            .record_evidence("evidence-gate-v1", true, true)
            .unwrap();
        assert!(evidenced.evidence.is_some());
        assert!(evidenced.evidence_valid("evidence-gate-v1"));
        assert!(!evidenced.evidence_valid("evidence-gate-v2"));
        std::fs::write(&evidence_path, "changed").unwrap();
        assert!(!store.evidence_valid("evidence-gate-v1"));
    }

    #[test]
    fn manual_release_decisions_preserve_evidence_and_reuse_completed_attempts() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let name = format!("{}-manual-decision.md", plan.task_id);
        let evidence_path = Path::new(&plan.output_dir).join(&name);
        std::fs::write(&evidence_path, "evidence").unwrap();
        store.reference(&name, "人工决定绑定文件").unwrap();
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        let evidenced = store
            .record_evidence("evidence-gate-v1", true, true)
            .unwrap();
        assert!(store.evidence_valid_for_document(&evidenced));

        let guard = store.lock_for_release().unwrap();
        let (recorded, changed) = store
            .record_manual_release_decision_locked(
                &guard,
                evidenced.revision,
                ManualDecisionKind::ManualCompletion,
                3,
                100,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(recorded.revision, evidenced.revision + 1);
        assert_eq!(recorded.manual_decisions.len(), 1);
        assert_eq!(recorded.evidence, evidenced.evidence);
        assert_eq!(recorded.events, evidenced.events);
        assert_eq!(recorded.artifacts, evidenced.artifacts);
        assert!(store.evidence_valid_for_document(&recorded));
        let decision = &recorded.manual_decisions[0];
        assert_eq!(decision.kind, ManualDecisionKind::ManualCompletion);
        assert_eq!(decision.document_revision, evidenced.revision);
        assert_eq!(decision.ledger_revision, 3);
        assert_eq!(decision.evidence, evidenced.evidence);
        assert!(decision.artifact_binding_matches(&recorded));
        assert_eq!(
            decision
                .artifact_binding
                .as_ref()
                .and_then(|binding| binding.restore_artifacts(&recorded))
                .unwrap(),
            recorded
                .artifacts
                .iter()
                .map(ManualDecisionArtifact::from_artifact)
                .collect::<Vec<_>>()
        );

        let mut legacy_shape = recorded.clone();
        legacy_shape.manual_decisions.clear();
        assert!(store.evidence_valid_for_document(&legacy_shape));
        assert!(
            serde_json::to_value(&legacy_shape)
                .unwrap()
                .get("manualDecisions")
                .is_none()
        );

        let (old_retry, old_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                evidenced.revision,
                ManualDecisionKind::ManualCompletion,
                3,
                200,
            )
            .unwrap();
        assert!(!old_changed);
        assert_eq!(old_retry, recorded);
        let (new_retry, new_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                recorded.revision,
                ManualDecisionKind::ManualCompletion,
                3,
                300,
            )
            .unwrap();
        assert!(!new_changed);
        assert_eq!(new_retry, recorded);

        let mut expected_revision = recorded.revision;
        for ledger_revision in 4..=34 {
            let (next, changed) = store
                .record_manual_release_decision_locked(
                    &guard,
                    expected_revision,
                    ManualDecisionKind::ManualEnd,
                    ledger_revision,
                    1_000 + ledger_revision,
                )
                .unwrap();
            assert!(changed);
            expected_revision = next.revision;
        }
        let capped = store.snapshot_for_release(&guard).unwrap();
        assert_eq!(capped.manual_decisions.len(), 32);
        let (capped_old, capped_old_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                expected_revision - 1,
                ManualDecisionKind::ManualEnd,
                34,
                2_000,
            )
            .unwrap();
        assert!(!capped_old_changed);
        assert_eq!(capped_old, capped);
        let (capped_new, capped_new_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                expected_revision,
                ManualDecisionKind::ManualEnd,
                34,
                2_001,
            )
            .unwrap();
        assert!(!capped_new_changed);
        assert_eq!(capped_new, capped);
        assert!(
            store
                .record_manual_release_decision_locked(
                    &guard,
                    expected_revision,
                    ManualDecisionKind::ManualEnd,
                    35,
                    2_002,
                )
                .is_err()
        );
        drop(guard);

        let reopened = store.snapshot().unwrap();
        assert_eq!(reopened.manual_decisions.len(), 32);
        assert!(store.evidence_valid_for_document(&reopened));
    }

    fn write_document_records(path: &Path, documents: &[Document]) {
        let mut bytes = HEADER.as_bytes().to_vec();
        for document in documents {
            let encoded = serde_json::to_vec(document).unwrap();
            let record = Record {
                document: document.clone(),
                sha256: hash(&encoded),
            };
            bytes.extend_from_slice(&serde_json::to_vec(&record).unwrap());
            bytes.push(b'\n');
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn manual_decision_append_binds_exact_snapshot_and_compacted_history_is_independent() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        for name in ["manual-a.md", "manual-b.md"] {
            let path = Path::new(&plan.output_dir).join(name);
            fs::write(&path, name).unwrap();
            store.reference(name, name).unwrap();
        }
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        let before = store
            .record_evidence("evidence-gate-v1", true, true)
            .unwrap();
        assert_eq!(before.artifacts.len(), 2);

        let decision = ManualReleaseDecision::manual_completion(&before, 5, 100).unwrap();
        let mut after = before.clone();
        after.revision += 1;
        after.manual_decisions.push(decision);
        write_document_records(&store.path, &[before.clone(), after.clone()]);
        assert_eq!(store.snapshot().unwrap(), after);

        let mut wrong_revision = after.clone();
        let forged = &mut wrong_revision.manual_decisions[0];
        forged.document_revision = before.revision - 1;
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[before.clone(), wrong_revision]);
        assert!(store.snapshot().is_err());

        let mut forged_evidence = after.clone();
        let forged = &mut forged_evidence.manual_decisions[0];
        forged.evidence = Some(EvidenceGate {
            checker_version: "evidence-gate-v1".into(),
            plan_sha256: "f".repeat(64),
            attempt_sha256: "e".repeat(64),
            artifact_sha256: "d".repeat(64),
            generated_at_ms: 1,
            worker_passed: true,
            reviewer_passed: true,
        });
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[before.clone(), forged_evidence]);
        assert!(store.snapshot().is_err());

        let mut partial_binding = after.clone();
        let forged = &mut partial_binding.manual_decisions[0];
        forged.artifact_binding =
            Some(ManualDecisionArtifactBinding::from_artifacts(&before.artifacts[..1]).unwrap());
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[before.clone(), partial_binding]);
        assert!(store.snapshot().is_err());

        let mut changed_other_field = after.clone();
        let relative_path = "later.md".to_string();
        let sha256 = "1".repeat(64);
        changed_other_field.artifacts.push(Artifact {
            id: hash(format!("{relative_path}\0{sha256}").as_bytes()),
            relative_path: relative_path.clone(),
            sha256: sha256.clone(),
            bytes: 1,
            version: 1,
            label: "later".into(),
        });
        write_document_records(&store.path, &[before.clone(), changed_other_field]);
        assert!(store.snapshot().is_err());

        let mut cleared_evidence = after.clone();
        cleared_evidence.evidence = None;
        write_document_records(&store.path, &[before.clone(), cleared_evidence]);
        assert!(store.snapshot().is_err());

        let mut appended = after.clone();
        appended.revision += 1;
        appended.artifacts.push(Artifact {
            id: hash(format!("{relative_path}\0{sha256}").as_bytes()),
            relative_path,
            sha256,
            bytes: 1,
            version: 1,
            label: "later".into(),
        });
        write_document_records(
            &store.path,
            &[before.clone(), after.clone(), appended.clone()],
        );
        assert_eq!(store.snapshot().unwrap(), appended);
        assert!(!appended.manual_decisions[0].artifact_binding_matches(&appended));
        assert_eq!(
            appended.manual_decisions[0]
                .artifact_binding
                .as_ref()
                .unwrap()
                .restore_artifacts(&appended)
                .unwrap()
                .len(),
            2
        );

        let end = ManualReleaseDecision::manual_end(&appended, 6, 200).unwrap();
        let mut compacted = appended;
        compacted.revision += 1;
        compacted.manual_decisions.push(end);
        write_document_records(&store.path, &[compacted.clone()]);
        assert_eq!(store.snapshot().unwrap(), compacted);

        let mut reordered = compacted.clone();
        reordered.manual_decisions.swap(0, 1);
        write_document_records(&store.path, &[reordered]);
        assert!(store.snapshot().is_err());

        let mut tampered_binding = compacted.clone();
        let forged = &mut tampered_binding.manual_decisions[0];
        forged.artifact_binding.as_mut().unwrap().artifacts_sha256 = "0".repeat(64);
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[tampered_binding]);
        assert!(store.snapshot().is_err());

        let mut tampered_plan = compacted.clone();
        let forged = &mut tampered_plan.manual_decisions[0];
        forged.evidence.as_mut().unwrap().plan_sha256 = "9".repeat(64);
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[tampered_plan]);
        assert!(store.snapshot().is_err());

        let mut tampered_artifact = compacted.clone();
        let forged = &mut tampered_artifact.manual_decisions[0];
        forged.evidence.as_mut().unwrap().artifact_sha256 = "8".repeat(64);
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[tampered_artifact]);
        assert!(store.snapshot().is_err());

        let mut invalid_checker = compacted.clone();
        let forged = &mut invalid_checker.manual_decisions[0];
        forged.evidence.as_mut().unwrap().checker_version = "manual-fake-v1".into();
        forged.refresh_decision_id().unwrap();
        write_document_records(&store.path, &[invalid_checker]);
        assert!(store.snapshot().is_err());

        let mut bad_evidence = before.clone();
        bad_evidence.evidence = Some(EvidenceGate {
            checker_version: "evidence-gate-v1".into(),
            plan_sha256: "1".repeat(64),
            attempt_sha256: "2".repeat(64),
            artifact_sha256: "3".repeat(64),
            generated_at_ms: 1,
            worker_passed: true,
            reviewer_passed: true,
        });
        assert!(ManualReleaseDecision::manual_completion(&bad_evidence, 5, 100).is_err());

        let mut invalid_before = before.clone();
        invalid_before.evidence.as_mut().unwrap().artifact_sha256 = "0".repeat(64);
        let mut invalid_after = invalid_before.clone();
        invalid_after.revision += 1;
        let mut invalid_decision = after.manual_decisions[0].clone();
        invalid_decision.evidence = invalid_before.evidence.clone();
        invalid_decision.refresh_decision_id().unwrap();
        invalid_after.manual_decisions.push(invalid_decision);
        write_document_records(&store.path, &[invalid_before, invalid_after]);
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn full_document_accepts_one_bounded_manual_end_record() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let mut document = store.snapshot().unwrap();
        document.artifacts = (0..32)
            .map(|index| {
                let relative_path = format!("{index:02}/{}", "x".repeat(3800));
                let sha256 = format!("{index:064x}");
                Artifact {
                    id: hash(format!("{relative_path}\0{sha256}").as_bytes()),
                    relative_path,
                    sha256,
                    bytes: 1,
                    version: 1,
                    label: format!("artifact-{index}"),
                }
            })
            .collect();
        let target = RECORD_LIMIT - 4096;
        let mut revision = 2_u64;
        loop {
            let current_len = encoded_record_with_limit(&document, RECORD_LIMIT)
                .unwrap()
                .len();
            let remaining = target.saturating_sub(current_len);
            if remaining < 512 {
                break;
            }
            let summary_len = remaining.saturating_sub(300).min(3500);
            let attempt_id = format!("1:{revision}:0");
            document.events.push(AttemptEvent {
                id: format!("{attempt_id}:result"),
                sequence: revision * 2 + 1,
                attempt_id,
                step_id: "worker".into(),
                state: AttemptState::Reported,
                summary: "x".repeat(summary_len),
                process_identity: None,
                stop: None,
                team: None,
            });
            revision += 1;
        }
        document.revision = 2;
        let base_len = encoded_record_with_limit(&document, RECORD_LIMIT)
            .unwrap()
            .len();
        let decision = ManualReleaseDecision::manual_end(&document, 1, 100).unwrap();
        let mut sample = document.clone();
        sample.revision += 1;
        sample.manual_decisions.push(decision);
        let end_delta = encoded_record_with_limit(&sample, MANUAL_END_RECORD_LIMIT)
            .unwrap()
            .len()
            - base_len;
        assert!(end_delta > 0 && end_delta < 16 * 1024);
        let desired_before = RECORD_LIMIT - (end_delta / 2).max(32);
        let extra = desired_before.saturating_sub(base_len);
        let last_summary_len = document.events.last().unwrap().summary.len();
        assert!(extra > 0 && last_summary_len + extra <= 8192);
        document
            .events
            .last_mut()
            .unwrap()
            .summary
            .push_str(&"x".repeat(extra));
        let before_len = encoded_record(&document).unwrap().len();
        assert_eq!(before_len, desired_before);
        assert!(before_len > RECORD_LIMIT - 4096);
        validate_document(&document).unwrap();
        write_document_records(&store.path, &[document.clone()]);
        assert_eq!(store.snapshot().unwrap(), document);

        let guard = store.lock_for_release().unwrap();
        let (ended, changed) = store
            .record_manual_release_decision_locked(
                &guard,
                document.revision,
                ManualDecisionKind::ManualEnd,
                1,
                100,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(ended.manual_decisions.len(), 1);
        let ended_len = encoded_record_with_limit(&ended, MANUAL_END_RECORD_LIMIT)
            .unwrap()
            .len();
        assert!(ended_len > RECORD_LIMIT);
        assert!(ended_len <= MANUAL_END_RECORD_LIMIT);
        assert_eq!(store.snapshot_for_release(&guard).unwrap(), ended);

        let (old_retry, old_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                document.revision,
                ManualDecisionKind::ManualEnd,
                1,
                999,
            )
            .unwrap();
        assert!(!old_changed);
        assert_eq!(old_retry, ended);
        let (new_retry, new_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                ended.revision,
                ManualDecisionKind::ManualEnd,
                1,
                1_000,
            )
            .unwrap();
        assert!(!new_changed);
        assert_eq!(new_retry, ended);
        drop(guard);
        assert_eq!(store.snapshot().unwrap(), ended);

        let mut oversized = document.clone();
        oversized.revision += 1;
        let attempt_id = format!("1:{revision}:0");
        oversized.events.push(AttemptEvent {
            id: format!("{attempt_id}:result"),
            sequence: revision * 2 + 1,
            attempt_id,
            step_id: "worker".into(),
            state: AttemptState::Reported,
            summary: "y".repeat(1024),
            process_identity: None,
            stop: None,
            team: None,
        });
        validate_document(&oversized).unwrap();
        let oversized_len = encoded_record_with_limit(&oversized, MANUAL_END_RECORD_LIMIT)
            .unwrap()
            .len();
        assert!(oversized_len > RECORD_LIMIT && oversized_len <= MANUAL_END_RECORD_LIMIT);
        write_document_records(&store.path, &[oversized]);
        assert!(store.snapshot().is_err());

        let mut stale_end = ended.clone();
        stale_end.revision += 1;
        let attempt_id = format!("1:{revision}:0");
        stale_end.events.push(AttemptEvent {
            id: format!("{attempt_id}:result"),
            sequence: revision * 2 + 1,
            attempt_id,
            step_id: "worker".into(),
            state: AttemptState::Reported,
            summary: "z".repeat(512),
            process_identity: None,
            stop: None,
            team: None,
        });
        validate_document(&stale_end).unwrap();
        let stale_end_len = encoded_record_with_limit(&stale_end, MANUAL_END_RECORD_LIMIT)
            .unwrap()
            .len();
        assert!(stale_end_len > RECORD_LIMIT && stale_end_len <= MANUAL_END_RECORD_LIMIT);
        write_document_records(&store.path, &[stale_end]);
        assert!(store.snapshot().is_err());

        let next_end = ManualReleaseDecision::manual_end(&ended, 2, 200).unwrap();
        let mut second_end = ended.clone();
        second_end.revision += 1;
        second_end.manual_decisions.push(next_end);
        validate_document(&second_end).unwrap();
        write_document_records(&store.path, &[ended, second_end]);
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn manual_completion_reserves_last_decision_slot_for_manual_end() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let name = format!("{}-completion-limit.md", plan.task_id);
        let evidence_path = Path::new(&plan.output_dir).join(&name);
        fs::write(&evidence_path, "evidence").unwrap();
        store.reference(&name, "人工完成边界").unwrap();
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        store
            .record_evidence("evidence-gate-v1", true, true)
            .unwrap();

        let guard = store.lock_for_release().unwrap();
        let mut document = store.snapshot_for_release(&guard).unwrap();
        for ledger_revision in 1..=31 {
            let (next, changed) = store
                .record_manual_release_decision_locked(
                    &guard,
                    document.revision,
                    ManualDecisionKind::ManualCompletion,
                    ledger_revision,
                    100 + ledger_revision,
                )
                .unwrap();
            assert!(changed);
            document = next;
        }
        assert_eq!(document.manual_decisions.len(), 31);
        let error = store
            .record_manual_release_decision_locked(
                &guard,
                document.revision,
                ManualDecisionKind::ManualCompletion,
                32,
                132,
            )
            .unwrap_err();
        assert!(error.contains("31"), "{error}");
        assert_eq!(store.snapshot_for_release(&guard).unwrap(), document);

        let (ended, changed) = store
            .record_manual_release_decision_locked(
                &guard,
                document.revision,
                ManualDecisionKind::ManualEnd,
                32,
                133,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(ended.manual_decisions.len(), 32);
        assert_eq!(
            ended.manual_decisions.last().unwrap().kind,
            ManualDecisionKind::ManualEnd
        );
        let (retry, retry_changed) = store
            .record_manual_release_decision_locked(
                &guard,
                document.revision,
                ManualDecisionKind::ManualEnd,
                32,
                999,
            )
            .unwrap();
        assert!(!retry_changed);
        assert_eq!(retry, ended);
        drop(guard);

        let mut forbidden = document;
        let decision = ManualReleaseDecision::manual_completion(&forbidden, 32, 134).unwrap();
        forbidden.revision += 1;
        forbidden.manual_decisions.push(decision);
        write_document_records(&store.path, &[forbidden]);
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn duplicate_and_out_of_order_events_are_idempotent() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(true)).unwrap();
        let current = store.record(event(false)).unwrap();
        assert_eq!(current.events, vec![event(false), event(true)]);
        assert_eq!(store.record(event(true)).unwrap(), current);
        let mut conflict = event(true);
        conflict.summary = "changed".into();
        assert!(store.record(conflict).is_err());
        let mut wrong = event(true);
        wrong.attempt_id = "2:2:0".into();
        assert!(store.record(wrong).is_err());
    }

    #[test]
    fn process_identity_is_bound_to_running_event_and_cannot_be_replaced() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
        let identity = ProcessIdentity {
            pid: 42,
            executable: "C:/agent.exe".into(),
            start_token: Some("start-1".into()),
        };
        validate_process_identity(&identity).unwrap();
        let saved = store
            .record_process_identity("1:2:0:start", identity.clone())
            .unwrap();
        validate_document(&saved).unwrap();
        assert_eq!(saved.events[0].process_identity, Some(identity.clone()));
        assert_eq!(
            store
                .record_process_identity("1:2:0:start", identity.clone())
                .unwrap(),
            saved
        );
        let mut replacement = identity;
        replacement.pid = 43;
        assert!(
            store
                .record_process_identity("1:2:0:start", replacement)
                .is_err()
        );
    }

    #[test]
    fn stop_request_is_persisted_before_stop_and_is_idempotent() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
        let saved = store
            .record_stop_request("1:2:0:start", "用户请求停止")
            .unwrap();
        assert_eq!(
            saved.events[0].stop,
            Some(StopEvidence {
                requested: true,
                confirmed: false,
                reason: "用户请求停止".into(),
            })
        );
        assert_eq!(
            store
                .record_stop_request("1:2:0:start", "用户请求停止")
                .unwrap(),
            saved
        );
        assert!(
            store
                .record_stop_request("1:2:0:start", "另一原因")
                .is_err()
        );
    }
    #[test]
    fn artifact_hash_is_verified_and_new_version_preserves_old_reference() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let name = format!("{}.sql", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(b"select 1;").unwrap();
        drop(file);
        let first = store.reference(&name, "SQL").unwrap();
        assert_eq!(store.reference(&name, "SQL").unwrap(), first);
        let artifact = &first.artifacts[0];
        assert_eq!(artifact.sha256, hash(b"select 1;"));
        assert_eq!(store.preview(&artifact.id).unwrap().content, "select 1;");
        fs::write(&path, b"select 2;").unwrap();
        assert!(
            store
                .preview(&artifact.id)
                .unwrap_err()
                .contains("内容已变化")
        );
        let second = store.reference(&name, "SQL").unwrap();
        assert_eq!(second.artifacts.len(), 2);
        assert_eq!(second.artifacts[1].version, 2);
        assert_eq!(second.artifacts[0], *artifact);
    }
    #[test]
    fn pdf_preview_reads_only_the_registered_version() {
        let (store, plan) = fixture();
        let name = format!("{}.pdf", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&name);
        let original = b"%PDF-1.7\n% synthetic version\n";
        fs::write(&path, original).unwrap();
        store.create(plan).unwrap();
        let document = store.reference(&name, "交付报告").unwrap();
        let artifact = &document.artifacts[0];
        let preview = store.preview(&artifact.id).unwrap();
        assert_eq!(preview.sha256, hash(original));
        assert!(matches!(preview.binary, Some(BinaryPreview::Pdf { .. })));
        fs::write(&path, b"%PDF-1.7\n% changed version\n").unwrap();
        assert!(store.preview(&artifact.id).is_err());
    }

    #[test]
    fn outside_missing_binary_or_oversized_artifacts_are_rejected() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        for path in [
            "../outside.sql",
            "/outside.sql",
            "C:/outside.sql",
            "missing.sql",
            "..\\outside.sql",
        ] {
            assert!(store.reference(path, "SQL").is_err());
        }
        let name = format!("{}.txt", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&name);
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(store.reference(&name, "binary").is_err());
        fs::write(&path, vec![b'x'; FILE_LIMIT as usize + 1]).unwrap();
        assert!(store.reference(&name, "big").is_err());
        assert_eq!(store.snapshot().unwrap().revision, 1);
    }

    #[test]
    fn csv_and_source_artifacts_are_accepted() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        for (name, body) in [
            ("report.csv", "a,b\n1,2\n"),
            ("query.SQL", "select 1;\n"),
            ("notes.md", "# 说明\n"),
        ] {
            let path = Path::new(&plan.output_dir).join(name);
            fs::write(&path, body).unwrap();
            store.reference(name, name).unwrap();
        }
        assert_eq!(store.snapshot().unwrap().artifacts.len(), 3);
    }
    #[cfg(unix)]
    #[test]
    fn symlink_artifact_is_rejected() {
        use std::os::unix::fs::symlink;
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let target = store.path.clone();
        let name = format!("{}.sql", plan.task_id);
        symlink(target, Path::new(&plan.output_dir).join(&name)).unwrap();
        assert!(store.reference(&name, "link").is_err());
    }
    #[test]
    fn missing_parent_is_never_created() {
        let path = std::env::temp_dir().join(format!("missing-task-doc-{}", std::process::id()));
        assert!(DocumentStore::at(&path, "task", 1).is_err());
        assert!(!path.exists());
    }
    #[test]
    fn truncated_or_unknown_schema_is_not_repaired() {
        for content in [
            b"AGENTTERM_TASK_DOCUMENT\t99\n".as_slice(),
            b"AGENTTERM_TASK_DOCUMENT\t1\n{\"partial\"",
        ] {
            let (store, plan) = fixture();
            store.create(plan.clone()).unwrap();
            fs::write(&store.path, content).unwrap();
            assert!(store.snapshot().is_err());
            assert!(store.create(plan).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), content);
        }
    }
    #[test]
    fn damaged_checksum_fails_closed() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let text = fs::read_to_string(&store.path)
            .unwrap()
            .replace("核对草稿", "改变草稿");
        fs::write(&store.path, text).unwrap();
        assert!(store.snapshot().is_err());
    }
    pub(super) fn history_directory() -> PathBuf {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let directory = root.join(format!(
            "task-history-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        directory
    }

    fn history_plan(root: &Path, task_id: &str, generation: u64) -> TaskPlan {
        TaskPlan {
            task_id: task_id.into(),
            generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: "回看历史任务".into(),
            owner: "owner".into(),
            scope: "local only".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行者".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收者".into(),
                },
            ],
        }
    }

    #[test]
    fn history_scan_is_stable_and_ignores_locks_and_archives() {
        let directory = history_directory();
        let first = DocumentStore::at(&directory, "task-a", 1).unwrap();
        first.create(history_plan(&directory, "task-a", 1)).unwrap();
        let second = DocumentStore::at(&directory, "task-a", 2).unwrap();
        second
            .create(history_plan(&directory, "task-a", 2))
            .unwrap();
        let other = DocumentStore::at(&directory, "task-b", 3).unwrap();
        other.create(history_plan(&directory, "task-b", 3)).unwrap();
        fs::copy(
            first.path_for_test(),
            crate::journal::companion(first.path_for_test(), ".archive-test"),
        )
        .unwrap();
        fs::write(
            directory.join("agentterm-task-unrecognized.log"),
            b"ignored",
        )
        .unwrap();
        fs::write(directory.join("agentterm-task-unrecognized"), b"ignored").unwrap();

        let candidates = history_candidates(&directory).unwrap();
        assert_eq!(candidates.len(), 3);
        assert!(candidates.windows(2).all(|pair| {
            pair[0].modified_at_ms > pair[1].modified_at_ms
                || (pair[0].modified_at_ms == pair[1].modified_at_ms
                    && pair[0].file_name <= pair[1].file_name)
        }));
        let mut identities = candidates
            .iter()
            .map(|candidate| {
                let document = candidate.read().unwrap();
                (document.plan.task_id, document.plan.generation)
            })
            .collect::<Vec<_>>();
        identities.sort();
        assert_eq!(
            identities,
            vec![
                ("task-a".to_string(), 1),
                ("task-a".to_string(), 2),
                ("task-b".to_string(), 3),
            ]
        );
        assert!(first.guard.exists());
    }

    #[test]
    fn history_candidates_separate_unreadable_logs_without_repairing_sources() {
        let directory = history_directory();
        let good = DocumentStore::at(&directory, "good-task", 1).unwrap();
        good.create(history_plan(&directory, "good-task", 1))
            .unwrap();
        let damaged = DocumentStore::at(&directory, "damaged", 1).unwrap();
        damaged
            .create(history_plan(&directory, "damaged", 1))
            .unwrap();
        let damaged_bytes = fs::read_to_string(damaged.path_for_test())
            .unwrap()
            .replace("回看历史任务", "改写历史任务");
        fs::write(damaged.path_for_test(), &damaged_bytes).unwrap();
        let original = DocumentStore::at(&directory, "task-a", 1).unwrap();
        original
            .create(history_plan(&directory, "task-a", 1))
            .unwrap();
        let renamed = DocumentStore::at(&directory, "task-b", 1).unwrap();
        fs::copy(original.path_for_test(), renamed.path_for_test()).unwrap();

        let candidates = history_candidates(&directory).unwrap();
        assert_eq!(candidates.len(), 4);
        let mut identities = Vec::new();
        let mut unreadable = 0;
        for candidate in &candidates {
            match candidate.read() {
                Ok(document) => {
                    identities.push((document.plan.task_id, document.plan.generation));
                }
                Err(_) => unreadable += 1,
            }
        }
        identities.sort();
        assert_eq!(
            identities,
            vec![("good-task".to_string(), 1), ("task-a".to_string(), 1)]
        );
        assert_eq!(unreadable, 2);
        assert_eq!(
            fs::read_to_string(damaged.path_for_test()).unwrap(),
            damaged_bytes
        );
    }

    #[cfg(unix)]
    #[test]
    fn history_candidates_reject_task_log_symlink_without_failing_scan() {
        use std::os::unix::fs::symlink;
        let directory = history_directory();
        let source_directory = directory.join("source");
        fs::create_dir(&source_directory).unwrap();
        let source = DocumentStore::at(&source_directory, "source-task", 1).unwrap();
        source
            .create(history_plan(&source_directory, "source-task", 1))
            .unwrap();
        let linked = DocumentStore::at(&directory, "linked-task", 1).unwrap();
        symlink(source.path_for_test(), linked.path_for_test()).unwrap();
        let candidates = history_candidates(&directory).unwrap();
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].read().is_err());
        assert!(
            fs::symlink_metadata(linked.path_for_test())
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn history_reads_legacy_optional_fields_without_a_lock_file() {
        let directory = history_directory();
        let store = DocumentStore::at(&directory, "legacy-task", 1).unwrap();
        let plan = history_plan(&directory, "legacy-task", 1);
        let plan_json = serde_json::to_string(&plan).unwrap();
        let legacy_event = "{\"id\":\"1:2:0:start\",\"sequence\":4,\"attemptId\":\"1:2:0\",\"stepId\":\"worker\",\"state\":\"running\",\"summary\":\"旧记录缺少团队字段\",\"processIdentity\":null,\"stop\":null}";
        let legacy_document = format!(
            "{{\"revision\":2,\"plan\":{plan_json},\"events\":[{legacy_event}],\"artifacts\":[],\"sessionLink\":null}}"
        );
        let record_line = |document: &str| {
            format!(
                "{{\"document\":{document},\"sha256\":\"{}\"}}\n",
                hash(document.as_bytes())
            )
        };
        let first_document = format!(
            "{{\"revision\":1,\"plan\":{plan_json},\"events\":[],\"artifacts\":[],\"sessionLink\":null}}"
        );
        let mut bytes = HEADER.as_bytes().to_vec();
        bytes.extend_from_slice(record_line(&first_document).as_bytes());
        bytes.extend_from_slice(record_line(&legacy_document).as_bytes());
        fs::write(store.path_for_test(), bytes).unwrap();
        assert!(!store.guard.exists());

        let candidates = history_candidates(&directory).unwrap();
        assert_eq!(candidates.len(), 1);
        let document = candidates[0].read().unwrap();
        assert_eq!(document.revision, 2);
        assert_eq!(document.events[0].team, None);
        assert_eq!(document, store.history_snapshot().unwrap());
    }
    #[test]
    fn occupied_guard_prevents_read_or_write() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let guard = store.lock(false).unwrap();
        assert!(store.snapshot().is_err());
        assert!(store.record(event(false)).is_err());
        drop(guard);
        assert_eq!(store.snapshot().unwrap().revision, 1);
    }

    #[test]
    fn short_lock_contention_is_retried_without_entering_recovery() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let worker = store.clone();
        let holder = std::thread::spawn(move || {
            let _guard = worker.lock(false).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
        });
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert_eq!(store.snapshot().unwrap().revision, 1);
        holder.join().unwrap();
    }
    #[test]
    fn document_unlock_does_not_wait_for_duplicated_handles() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let guard = store.lock(false).unwrap();
        let duplicate = guard.duplicate().unwrap();
        drop(guard);
        assert_eq!(store.snapshot().unwrap().revision, 1);
        drop(duplicate);
    }

    #[test]
    fn append_compaction_retains_current_revision_and_previous_journal() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let mut document = store.snapshot().unwrap();
        document.artifacts = (0..32)
            .map(|index| {
                let relative_path = format!("{index}/{}", "x".repeat(3900));
                Artifact {
                    id: hash(format!("{relative_path}\0{}", "0".repeat(64)).as_bytes()),
                    relative_path,
                    sha256: "0".repeat(64),
                    bytes: 1,
                    version: 1,
                    label: format!("artifact-{index}"),
                }
            })
            .collect();
        let mut decision = Some(ManualReleaseDecision::manual_end(&document, 7, 100).unwrap());
        let mut bytes = HEADER.as_bytes().to_vec();
        for revision in 2..=58 {
            if revision == 2 {
                document.manual_decisions.push(decision.take().unwrap());
            }
            document.revision = revision;
            validate_document(&document).unwrap();
            bytes.extend_from_slice(&encoded_record(&document).unwrap());
        }
        fs::write(&store.path, bytes).unwrap();

        let link = SessionLink {
            id: "compaction-session".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: document.plan.project_id.clone(),
        };
        let updated = store.associate_session(link).unwrap();
        assert_eq!(updated.artifacts.len(), 32);
        assert_eq!(updated.manual_decisions.len(), 1);
        assert_eq!(
            updated.manual_decisions[0].kind,
            ManualDecisionKind::ManualEnd
        );
        assert!(fs::metadata(&store.path).unwrap().len() <= JOURNAL_LIMIT);
        assert!(
            fs::read_dir(store.path.parent().unwrap())
                .unwrap()
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().contains(".archive-"))
        );
    }

    fn assignment(title: &str) -> Assignment {
        Assignment {
            title: title.into(),
            assignee: "执行者".into(),
            acceptance: "可核对的交付结果".into(),
        }
    }
    fn session_hash() -> String {
        "0123456789abcdef".repeat(4)
    }
    fn team_role(step: &str) -> &'static str {
        match step {
            "planner" => "2",
            "agent-1" => "3",
            "agent-2" => "4",
            "agent-3" => "5",
            "agent-4" => "6",
            "team-reviewer" => "7",
            _ => panic!("unknown team step"),
        }
    }
    fn team_event(
        revision: u64,
        step: &str,
        state: AttemptState,
        team: TeamRecord,
    ) -> AttemptEvent {
        let end = state != AttemptState::Running;
        let attempt_id = format!("1:{revision}:{}", team_role(step));
        AttemptEvent {
            id: format!("{attempt_id}:{}", if end { "result" } else { "start" }),
            sequence: revision * 2 + u64::from(end),
            attempt_id,
            step_id: step.into(),
            state,
            summary: "团队回报摘要".into(),
            process_identity: None,
            stop: None,
            team: Some(team),
        }
    }
    fn hash_record() -> TeamRecord {
        TeamRecord {
            assignments: Vec::new(),
            reply: None,
            session_hash: Some(session_hash()),
            input_sha256: None,
        }
    }
    fn reply_record(reply: &str) -> TeamRecord {
        TeamRecord {
            assignments: Vec::new(),
            reply: Some(reply.into()),
            session_hash: None,
            input_sha256: None,
        }
    }
    fn team_result_event(
        revision: u64,
        step: &str,
        state: AttemptState,
        team: TeamRecord,
    ) -> AttemptEvent {
        let mut event = team_event(revision, step, state, team);
        event.stop = Some(StopEvidence {
            requested: false,
            confirmed: true,
            reason: "进程正常退出".into(),
        });
        event
    }
    fn record_team_prefix(store: &DocumentStore) -> (Document, u64) {
        store
            .record(team_event(
                2,
                "planner",
                AttemptState::Running,
                TeamRecord::default(),
            ))
            .unwrap();
        store
            .record(team_result_event(
                2,
                "planner",
                AttemptState::Reported,
                TeamRecord {
                    assignments: vec![assignment("唯一分工")],
                    session_hash: Some(session_hash()),
                    ..Default::default()
                },
            ))
            .unwrap();
        store
            .record(team_event(
                3,
                "agent-1",
                AttemptState::Running,
                TeamRecord::default(),
            ))
            .unwrap();
        store
            .record(team_result_event(
                3,
                "agent-1",
                AttemptState::Reported,
                TeamRecord {
                    session_hash: Some("1".repeat(64)),
                    ..Default::default()
                },
            ))
            .unwrap();
        (store.snapshot().unwrap(), 8)
    }
    fn record_complete_team_document(store: &DocumentStore) -> Document {
        let (prefix, start_sequence) = record_team_prefix(store);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        let (document, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(accepted);
        document
    }

    #[test]
    fn assignments_enforce_counts_utf8_byte_limits_text_and_unique_titles() {
        assert!(validate_assignments(&[assignment("分工一")]).is_ok());
        assert!(
            validate_assignments(&[
                assignment("分工一"),
                assignment("分工二"),
                assignment("分工三"),
                assignment("分工四"),
            ])
            .is_ok()
        );
        assert!(validate_assignments(&[]).is_err());
        let five: Vec<Assignment> = (0..5)
            .map(|index| assignment(&format!("分工{index}")))
            .collect();
        assert!(validate_assignments(&five).is_err());

        let mut blank = assignment("a");
        blank.title = " \n\t ".into();
        assert!(validate_assignments(&[blank]).is_err());
        let mut control = assignment("a");
        control.acceptance = "核对\u{0007}结果".into();
        assert!(validate_assignments(&[control]).is_err());
        let mut multiline = assignment("a");
        multiline.acceptance = "第一行\n\t第二行".into();
        assert!(validate_assignments(&[multiline]).is_ok());

        // 240/120/480 UTF-8 bytes are inclusive; multibyte text counts by bytes.
        let mut boundary = assignment(&"中".repeat(80));
        boundary.assignee = "负".repeat(40);
        boundary.acceptance = "验".repeat(160);
        assert!(validate_assignments(&[boundary]).is_ok());
        assert!(validate_assignments(&[assignment(&"中".repeat(81))]).is_err());
        let mut long_assignee = assignment("分工");
        long_assignee.assignee = "a".repeat(121);
        assert!(validate_assignments(&[long_assignee]).is_err());
        let mut long_acceptance = assignment("分工");
        long_acceptance.acceptance = "a".repeat(481);
        assert!(validate_assignments(&[long_acceptance]).is_err());
        assert!(validate_assignments(&[assignment("同一标题"), assignment("同一标题")]).is_err());
    }

    #[test]
    fn team_record_json_is_camel_case_optional_and_strict() {
        let empty = TeamRecord::default();
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
        assert_eq!(serde_json::from_str::<TeamRecord>("{}").unwrap(), empty);
        let full = TeamRecord {
            assignments: vec![assignment("分工一")],
            reply: Some("请继续".into()),
            session_hash: Some(session_hash()),
            input_sha256: Some(session_hash()),
        };
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!(json["assignments"][0]["title"].as_str(), Some("分工一"));
        assert_eq!(json["assignments"][0]["assignee"].as_str(), Some("执行者"));
        assert_eq!(
            json["assignments"][0]["acceptance"].as_str(),
            Some("可核对的交付结果")
        );
        assert_eq!(json["sessionHash"].as_str(), Some(session_hash().as_str()));
        assert_eq!(json["reply"].as_str(), Some("请继续"));
        assert_eq!(json["inputSha256"].as_str(), Some(session_hash().as_str()));
        assert!(json.get("session_hash").is_none());
        assert!(json.get("input_sha256").is_none());
        assert_eq!(serde_json::from_value::<TeamRecord>(json).unwrap(), full);
        assert!(serde_json::from_str::<TeamRecord>(r#"{"unknown":1}"#).is_err());

        let start = team_event(2, "planner", AttemptState::Running, empty);
        let value = serde_json::to_value(&start).unwrap();
        assert_eq!(value["team"], serde_json::json!({}));
        let unknown = team_event(2, "planner", AttemptState::Unknown, TeamRecord::default());
        let value = serde_json::to_value(&unknown).unwrap();
        assert_eq!(value["state"].as_str(), Some("unknown"));
        assert_eq!(value["team"], serde_json::json!({}));
        // Legacy events omit the new field entirely.
        assert!(
            serde_json::to_value(event(false))
                .unwrap()
                .get("team")
                .is_none()
        );
        assert!(
            serde_json::to_value(event(true))
                .unwrap()
                .get("team")
                .is_none()
        );
    }

    #[test]
    fn team_events_bind_role_state_text_and_report_fields() {
        let (_, plan) = fixture();
        validate_event(
            &team_event(2, "planner", AttemptState::Running, TeamRecord::default()),
            &plan,
        )
        .unwrap();
        validate_event(
            &team_event(
                3,
                "planner",
                AttemptState::Running,
                reply_record("请先核对现有草稿"),
            ),
            &plan,
        )
        .unwrap();
        let planned = team_event(
            2,
            "planner",
            AttemptState::Reported,
            TeamRecord {
                assignments: vec![assignment("分工一"), assignment("分工二")],
                reply: None,
                session_hash: Some(session_hash()),
                input_sha256: None,
            },
        );
        validate_event(&planned, &plan).unwrap();
        validate_event(
            &team_event(2, "team-reviewer", AttemptState::Failed, hash_record()),
            &plan,
        )
        .unwrap();
        validate_event(
            &team_event(2, "team-reviewer", AttemptState::Reported, hash_record()),
            &plan,
        )
        .unwrap();
        for step in ["agent-1", "agent-2", "agent-3", "agent-4"] {
            validate_event(
                &team_event(2, step, AttemptState::Reported, hash_record()),
                &plan,
            )
            .unwrap();
            validate_event(
                &team_event(2, step, AttemptState::Blocked, hash_record()),
                &plan,
            )
            .unwrap();
        }
        validate_event(
            &team_event(2, "planner", AttemptState::Blocked, hash_record()),
            &plan,
        )
        .unwrap();
        validate_event(
            &team_event(2, "planner", AttemptState::Unknown, TeamRecord::default()),
            &plan,
        )
        .unwrap();

        // Step and attempt role segment must match; team presence is exclusive.
        for step in [
            "planner",
            "agent-1",
            "agent-2",
            "agent-3",
            "agent-4",
            "team-reviewer",
        ] {
            let mut wrong = team_event(2, step, AttemptState::Running, TeamRecord::default());
            let wrong_role = if team_role(step) == "7" { "2" } else { "7" };
            wrong.attempt_id = format!("1:2:{wrong_role}");
            wrong.id = format!("1:2:{wrong_role}:start");
            assert!(validate_event(&wrong, &plan).is_err());
        }
        let mut wrong_step = team_event(2, "planner", AttemptState::Running, TeamRecord::default());
        wrong_step.step_id = "agent-5".into();
        assert!(validate_event(&wrong_step, &plan).is_err());
        let mut legacy_with_team = event(true);
        legacy_with_team.team = Some(TeamRecord::default());
        assert!(validate_event(&legacy_with_team, &plan).is_err());
        let mut team_without_record = planned.clone();
        team_without_record.team = None;
        assert!(validate_event(&team_without_record, &plan).is_err());

        // Automatic summaries are limited to 2048 UTF-8 bytes; legacy keeps 8192.
        let mut summary = team_event(2, "team-reviewer", AttemptState::Reported, hash_record());
        summary.summary = "汇".repeat(683);
        assert_eq!(summary.summary.len(), 2049);
        assert!(validate_event(&summary, &plan).is_err());
        summary.summary = "a".repeat(2048);
        validate_event(&summary, &plan).unwrap();
        let mut legacy_summary = event(true);
        legacy_summary.summary = "a".repeat(2049);
        validate_event(&legacy_summary, &plan).unwrap();
        legacy_summary.summary = "a".repeat(8193);
        assert!(validate_event(&legacy_summary, &plan).is_err());

        // Every parsed report has a lowercase 64-character session digest.
        let missing_hash = team_event(2, "agent-1", AttemptState::Reported, TeamRecord::default());
        assert!(validate_event(&missing_hash, &plan).is_err());
        for bad in [
            "A".repeat(64),
            "a".repeat(63),
            "a".repeat(65),
            format!("{}g", "a".repeat(63)),
            String::new(),
        ] {
            let mut bad_hash = hash_record();
            bad_hash.session_hash = Some(bad);
            let event = team_event(2, "agent-1", AttemptState::Reported, bad_hash);
            assert!(validate_event(&event, &plan).is_err());
        }
        for state in [AttemptState::Blocked, AttemptState::Failed] {
            let step = if state == AttemptState::Failed {
                "team-reviewer"
            } else {
                "agent-1"
            };
            assert!(
                validate_event(&team_event(2, step, state, TeamRecord::default()), &plan).is_err()
            );
            validate_event(&team_event(2, step, state, hash_record()), &plan).unwrap();
        }
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Failed, hash_record()),
                &plan
            )
            .is_err()
        );
        assert!(
            validate_event(
                &team_event(2, "agent-2", AttemptState::Failed, hash_record()),
                &plan
            )
            .is_err()
        );

        // Unknown results carry team:{} with none of the report data.
        for team in [
            TeamRecord {
                assignments: vec![assignment("分工")],
                ..Default::default()
            },
            TeamRecord {
                session_hash: Some(session_hash()),
                ..Default::default()
            },
            reply_record("用户续接"),
        ] {
            assert!(
                validate_event(
                    &team_event(2, "planner", AttemptState::Unknown, team),
                    &plan
                )
                .is_err()
            );
        }

        // A reply belongs only to a continuation start and is bounded.
        for bad in [
            " ".to_string(),
            "回\u{0007}\n".to_string(),
            "a".repeat(1025),
            "回".repeat(342),
        ] {
            assert!(
                validate_event(
                    &team_event(3, "agent-1", AttemptState::Running, reply_record(&bad)),
                    &plan
                )
                .is_err()
            );
        }
        assert!(
            validate_event(
                &team_event(
                    3,
                    "agent-1",
                    AttemptState::Running,
                    reply_record(&"回".repeat(341))
                ),
                &plan
            )
            .is_ok()
        );
        let reply_1024 = format!("{}a", "回".repeat(341));
        assert_eq!(reply_1024.len(), 1024);
        validate_event(
            &team_event(
                3,
                "agent-1",
                AttemptState::Running,
                reply_record(&reply_1024),
            ),
            &plan,
        )
        .unwrap();
        for state in [
            AttemptState::Reported,
            AttemptState::Blocked,
            AttemptState::Failed,
        ] {
            let step = if state == AttemptState::Failed {
                "team-reviewer"
            } else {
                "agent-1"
            };
            let mut team = hash_record();
            team.reply = Some("迟到的答复".into());
            assert!(validate_event(&team_event(2, step, state, team), &plan).is_err());
        }
        let mut reply_with_hash = reply_record("继续");
        reply_with_hash.session_hash = Some(session_hash());
        assert!(
            validate_event(
                &team_event(3, "agent-1", AttemptState::Running, reply_with_hash),
                &plan
            )
            .is_err()
        );
        let mut reply_with_plan = reply_record("继续");
        reply_with_plan.assignments = vec![assignment("分工")];
        assert!(
            validate_event(
                &team_event(3, "agent-1", AttemptState::Running, reply_with_plan),
                &plan
            )
            .is_err()
        );
        let start_with_hash = TeamRecord {
            session_hash: Some(session_hash()),
            ..Default::default()
        };
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Running, start_with_hash),
                &plan
            )
            .is_err()
        );
        let start_with_plan = TeamRecord {
            assignments: vec![assignment("分工")],
            ..Default::default()
        };
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Running, start_with_plan),
                &plan
            )
            .is_err()
        );

        // Assignments appear only on a reported planner result.
        for (step, state) in [
            ("planner", AttemptState::Blocked),
            ("team-reviewer", AttemptState::Reported),
            ("agent-1", AttemptState::Reported),
        ] {
            let mut team = hash_record();
            team.assignments = vec![assignment("分工一")];
            assert!(validate_event(&team_event(2, step, state, team), &plan).is_err());
        }
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Reported, hash_record()),
                &plan
            )
            .is_err()
        );
        let mut duplicate_plan = hash_record();
        duplicate_plan.assignments = vec![assignment("重复"), assignment("重复")];
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Reported, duplicate_plan),
                &plan
            )
            .is_err()
        );
        let mut five_plan = hash_record();
        five_plan.assignments = (0..5)
            .map(|index| assignment(&format!("分工{index}")))
            .collect();
        assert!(
            validate_event(
                &team_event(2, "planner", AttemptState::Reported, five_plan),
                &plan
            )
            .is_err()
        );
    }

    #[test]
    fn team_events_persist_idempotently_and_attach_process_evidence() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let start = team_event(2, "planner", AttemptState::Running, TeamRecord::default());
        let saved = store.record(start.clone()).unwrap();
        assert_eq!(saved.events.len(), 1);
        assert_eq!(store.record(start.clone()).unwrap(), saved);
        let mut conflict = start;
        conflict.team = Some(reply_record("伪造续接"));
        assert!(store.record(conflict).is_err());
        assert_eq!(store.snapshot().unwrap(), saved);

        // Process identity and stop evidence may attach to a team start while
        // its team metadata stays byte-for-byte unchanged.
        let identified = store
            .record_process_identity(
                "1:2:2:start",
                ProcessIdentity {
                    pid: 7,
                    executable: "claude".into(),
                    start_token: Some("token-1".into()),
                },
            )
            .unwrap();
        assert_eq!(
            identified.events[0].process_identity.as_ref().unwrap().pid,
            7
        );
        assert_eq!(identified.events[0].team, saved.events[0].team);
        let stopped = store
            .record_stop_request("1:2:2:start", "用户请求停止")
            .unwrap();
        assert_eq!(stopped.events[0].team, saved.events[0].team);
        assert_eq!(store.snapshot().unwrap(), stopped);

        let team = TeamRecord {
            assignments: vec![assignment("分工二"), assignment("分工一")],
            reply: None,
            session_hash: Some(session_hash()),
            input_sha256: None,
        };
        let reported = team_event(2, "planner", AttemptState::Reported, team.clone());
        let saved = store.record(reported).unwrap();
        let stored = saved
            .events
            .iter()
            .find(|event| event.id == "1:2:2:result")
            .unwrap();
        assert_eq!(stored.team.as_ref(), Some(&team));
        assert_eq!(store.snapshot().unwrap(), saved);
    }

    #[test]
    fn complete_team_review_records_team_evidence_idempotently_and_rejects_conflicts() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let document = record_complete_team_document(&store);
        assert!(team_chain_valid(&document));
        assert_eq!(
            document
                .evidence
                .as_ref()
                .map(|evidence| evidence.checker_version.as_str()),
            Some(TEAM_EVIDENCE_CHECKER_VERSION)
        );
        assert!(store.evidence_valid_for_document(&document));

        let passed = document.events.last().unwrap().clone();
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        let (again, accepted) = store
            .record_team_review_result(passed.clone(), rejected.clone(), 8)
            .unwrap();
        assert!(accepted);
        assert_eq!(again, document);

        let mut conflict = passed.clone();
        conflict.summary = "冲突的审查结论".into();
        let mut rejected_conflict = conflict.clone();
        rejected_conflict.state = AttemptState::Unknown;
        rejected_conflict.team = Some(TeamRecord::default());
        assert!(
            store
                .record_team_review_result(conflict, rejected_conflict, 8)
                .is_err()
        );
        assert_eq!(store.snapshot().unwrap(), document);
    }

    #[test]
    fn legacy_two_role_documents_keep_the_legacy_evidence_checker() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        let legacy = store
            .record_evidence(EVIDENCE_CHECKER_VERSION, true, true)
            .unwrap();
        assert_eq!(
            legacy.evidence.as_ref().unwrap().checker_version,
            EVIDENCE_CHECKER_VERSION
        );
        assert!(store.evidence_valid_for_document(&legacy));
        assert!(!team_chain_valid(&legacy));

        let wrong_checker = store
            .record_evidence(TEAM_EVIDENCE_CHECKER_VERSION, true, true)
            .unwrap();
        assert!(!store.evidence_valid_for_document(&wrong_checker));
    }

    #[test]
    fn team_review_digest_covers_plan_events_artifacts_and_reply() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        store.record(event(false)).unwrap();
        let name = format!("{}-digest.sql", plan.task_id);
        let document = store
            .write_text_artifact(&name, "摘要产物", "SELECT 1;")
            .unwrap();
        let base = team_review_input_sha256(&document, 100, None).unwrap();

        let mut changed_plan = document.clone();
        changed_plan.plan.goal.push_str("（变更）");
        assert_ne!(
            team_review_input_sha256(&changed_plan, 100, None).unwrap(),
            base
        );

        let mut changed_event = document.clone();
        changed_event.events[0].summary.push_str("（变更）");
        assert_ne!(
            team_review_input_sha256(&changed_event, 100, None).unwrap(),
            base
        );

        let mut changed_artifact = document.clone();
        changed_artifact.artifacts[0].label.push_str("（变更）");
        assert_ne!(
            team_review_input_sha256(&changed_artifact, 100, None).unwrap(),
            base
        );

        assert_ne!(
            team_review_input_sha256(&document, 100, Some("补充答复")).unwrap(),
            base
        );
    }

    #[test]
    fn team_review_digest_v2_binds_authorizations_query_and_diagnostic_records() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let document = store.snapshot().unwrap();
        let base = team_review_input_sha256_v2(&document, 100, None).unwrap();

        let mut changed_authorization = document.clone();
        changed_authorization
            .authorizations
            .push(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "key-1".into(),
                user: "operator".into(),
                object: "target".into(),
                action: "read".into(),
                scope: "one task".into(),
                artifact_binding_sha256: "a".repeat(64),
                granted_at_ms: 1,
                expires_at_ms: None,
            });
        assert_ne!(
            team_review_input_sha256_v2(&changed_authorization, 100, None).unwrap(),
            base
        );

        let mut changed_query = document.clone();
        changed_query
            .readonly_query_evidence
            .push(ReadonlyQueryEvidenceRegistration {
                artifact_id: "b".repeat(64),
                origin: ReadonlyQueryEvidenceOrigin::Query,
                parent_artifact_id: None,
                job_code: "job-1".into(),
            });
        assert_ne!(
            team_review_input_sha256_v2(&changed_query, 100, None).unwrap(),
            base
        );

        let mut changed_refresh = document.clone();
        changed_refresh
            .readonly_query_refresh_checks
            .push(ReadonlyQueryRefreshCheck {
                parent_artifact_id: "d".repeat(64),
                artifact_id: "e".repeat(64),
                job_code: "job-1".into(),
            });
        assert_ne!(
            team_review_input_sha256_v2(&changed_refresh, 100, None).unwrap(),
            base
        );

        let mut changed_report = document.clone();
        changed_report
            .diagnostic_reports
            .push(DiagnosticReportRecord {
                artifact_id: "c".repeat(64),
                evidence_artifact_ids: vec!["b".repeat(64)],
                conclusion: "人工结论".into(),
                limitations: Vec::new(),
                pending_items: Vec::new(),
                pending_review: true,
            });
        assert_ne!(
            team_review_input_sha256_v2(&changed_report, 100, None).unwrap(),
            base
        );
    }

    #[test]
    fn diagnostic_document_requires_v2_team_review_digest() {
        use crate::data_mcp::QueryEvidence;

        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let legacy_team_pass = record_complete_team_document(&store);
        assert!(store.evidence_valid_for_document(&legacy_team_pass));

        let running = QueryEvidence {
            queried_at: "2026-12-30T08:00:00Z".into(),
            engine: "maxcompute".into(),
            scope: "dwd.table dt=20261230".into(),
            sql_sha256: "a".repeat(64),
            job_code: Some("job-1".into()),
            status: "RUNNING".into(),
            total_rows: None,
            total_chars: None,
            result_sha256: None,
            error: None,
        };
        let (with_query, changed) = store
            .record_query_evidence_without_notification(legacy_team_pass.revision, &running, None)
            .unwrap();
        assert!(changed);
        assert!(document_involves_diagnostics(&with_query));
        assert_eq!(store.snapshot().unwrap(), with_query);
        assert!(!team_chain_valid(&with_query));
        assert!(!store.evidence_valid_for_document(&with_query));
    }

    #[test]
    fn team_review_rejects_authorization_added_during_review_without_writing_evidence() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let (prefix, start_sequence) = record_team_prefix(&store);
        let bound = team_review_input_sha256_v2(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        store
            .record_authorization(AuthorizationRecord {
                authorization_id: "auth-1".into(),
                idempotency_key: "key-1".into(),
                user: "operator".into(),
                object: "target".into(),
                action: "read".into(),
                scope: "one task".into(),
                artifact_binding_sha256: "a".repeat(64),
                granted_at_ms: 1,
                expires_at_ms: None,
            })
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());

        let (document, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        let last = document.events.last().unwrap();
        assert_eq!(last.step_id, "team-reviewer");
        assert_eq!(last.state, AttemptState::Unknown);
        assert!(document.evidence.is_none());
        assert!(!store.evidence_valid_for_document(&document));
    }

    #[test]
    fn reviewer_pass_is_forced_to_blocked_until_a_new_complete_report_is_recorded() {
        use crate::data_mcp::QueryEvidence;

        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let running = QueryEvidence {
            queried_at: "2026-12-30T08:00:00Z".into(),
            engine: "maxcompute".into(),
            scope: "dwd.table dt=20261230".into(),
            sql_sha256: "a".repeat(64),
            job_code: Some("job-1".into()),
            status: "RUNNING".into(),
            total_rows: None,
            total_chars: None,
            result_sha256: None,
            error: None,
        };
        let (with_query, _) = store
            .record_query_evidence_without_notification(1, &running, None)
            .unwrap();
        let running_id = with_query.readonly_query_evidence[0].artifact_id.clone();
        let (prefix, start_sequence) = record_team_prefix(&store);
        let bound = team_review_input_sha256_v2(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        let (blocked_document, accepted) = store
            .record_team_review_result(passed.clone(), rejected.clone(), start_sequence)
            .unwrap();
        assert!(!accepted);
        let blocked = blocked_document.events.last().unwrap();
        assert_eq!(blocked.state, AttemptState::Blocked);
        assert!(blocked.summary.contains("后端诊断材料门禁未通过"));
        assert!(blocked_document.evidence.is_none());

        let (again, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        assert_eq!(again, blocked_document);

        let success = QueryEvidence {
            status: "SUCCESS".into(),
            total_rows: Some(3),
            total_chars: Some(30),
            result_sha256: Some("b".repeat(64)),
            ..running
        };
        let (with_success, _) = store
            .record_query_evidence_without_notification(
                blocked_document.revision,
                &success,
                Some(&running_id),
            )
            .unwrap();
        let success_id = with_success.readonly_query_evidence[1].artifact_id.clone();
        let input = DiagnosticReportInput {
            evidence_artifact_ids: vec![running_id, success_id],
            conclusion: "查询已成功并核对当前范围".into(),
            limitations: Vec::new(),
            pending_items: Vec::new(),
        };
        let (with_report, changed) = store
            .write_diagnostic_report_without_notification(
                with_success.revision,
                &with_success.plan.task_id,
                with_success.plan.generation,
                &with_success.plan.project_id,
                &input,
            )
            .unwrap();
        assert!(changed);
        assert_eq!(
            team_next_step(&with_report, Some("已补充完整排障报告")).unwrap(),
            "team-reviewer"
        );

        let retry_reply = "已补充完整排障报告";
        let retry_bound = team_review_input_sha256_v2(&with_report, 10, Some(retry_reply)).unwrap();
        store
            .record(team_event(
                5,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    reply: Some(retry_reply.into()),
                    input_sha256: Some(retry_bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let retry_passed = team_result_event(
            5,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("3".repeat(64)),
                ..Default::default()
            },
        );
        let mut retry_rejected = retry_passed.clone();
        retry_rejected.state = AttemptState::Unknown;
        retry_rejected.team = Some(TeamRecord::default());
        let (completed, accepted) = store
            .record_team_review_result(retry_passed, retry_rejected, 10)
            .unwrap();
        assert!(accepted);
        assert!(completed.evidence.is_some());
        assert!(store.evidence_valid_for_document(&completed));

        let guard = store.lock_for_release().unwrap();
        let (with_decision, changed) = store
            .record_manual_release_decision_locked(
                &guard,
                completed.revision,
                ManualDecisionKind::ManualCompletion,
                10,
                100,
            )
            .unwrap();
        drop(guard);
        assert!(changed);
        assert_eq!(with_decision.manual_decisions.len(), 1);
        assert_eq!(
            with_decision.manual_decisions[0].kind,
            ManualDecisionKind::ManualCompletion
        );
        assert!(with_decision.manual_decisions[0].artifact_binding_matches(&with_decision));
        assert!(store.evidence_valid_for_document(&with_decision));
        assert_eq!(store.snapshot().unwrap(), with_decision);
    }

    #[test]
    fn team_chain_rejects_missing_ordered_session_stop_and_late_events() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let valid = record_complete_team_document(&store);
        assert!(team_chain_valid(&valid));

        let mut missing_start = valid.clone();
        missing_start.events.remove(0);
        assert!(!team_chain_valid(&missing_start));

        let mut missing_agent = valid.clone();
        missing_agent.events.drain(2..4);
        assert!(!team_chain_valid(&missing_agent));

        let mut out_of_order = valid.clone();
        out_of_order.events.swap(2, 3);
        assert!(!team_chain_valid(&out_of_order));

        let mut duplicate_session = valid.clone();
        duplicate_session.events[3]
            .team
            .as_mut()
            .unwrap()
            .session_hash = Some(session_hash());
        assert!(!team_chain_valid(&duplicate_session));

        let mut unconfirmed_exit = valid.clone();
        unconfirmed_exit.events[3].stop.as_mut().unwrap().confirmed = false;
        assert!(!team_chain_valid(&unconfirmed_exit));

        let mut requested_stop = valid.clone();
        requested_stop.events[4].stop = Some(StopEvidence {
            requested: true,
            confirmed: false,
            reason: "用户请求停止".into(),
        });
        assert!(!team_chain_valid(&requested_stop));

        let mut missing_input = valid.clone();
        missing_input.events[4].team.as_mut().unwrap().input_sha256 = None;
        assert!(!team_chain_valid(&missing_input));

        let mut changed_prefix = valid.clone();
        changed_prefix.events[0].summary.push_str("（变更）");
        assert!(!team_chain_valid(&changed_prefix));

        let mut mixed = valid.clone();
        mixed.events.insert(0, event(false));
        assert!(!team_chain_valid(&mixed));

        let mut late = valid.clone();
        late.events.push(team_event(
            5,
            "planner",
            AttemptState::Running,
            TeamRecord::default(),
        ));
        late.events.push(team_result_event(
            5,
            "planner",
            AttemptState::Reported,
            TeamRecord {
                assignments: vec![assignment("迟到分工")],
                session_hash: Some("3".repeat(64)),
                ..Default::default()
            },
        ));
        assert!(!team_chain_valid(&late));
    }

    #[test]
    fn team_chain_rejects_a_blocked_round_with_stop_requested() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let first = format!("{}-blocked.txt", plan.task_id);
        store
            .write_text_artifact(&first, "阻塞产物", "content")
            .unwrap();
        let blocked_start = team_event(2, "planner", AttemptState::Running, TeamRecord::default());
        let mut document = store.snapshot().unwrap();
        document.events.push(blocked_start);
        document.events.push(team_result_event(
            2,
            "planner",
            AttemptState::Blocked,
            TeamRecord {
                session_hash: Some(session_hash()),
                ..Default::default()
            },
        ));
        document.events.push(team_event(
            3,
            "planner",
            AttemptState::Running,
            reply_record("继续"),
        ));
        document.events.push(team_result_event(
            3,
            "planner",
            AttemptState::Reported,
            TeamRecord {
                assignments: vec![assignment("唯一分工")],
                session_hash: Some("1".repeat(64)),
                ..Default::default()
            },
        ));
        document.events.push(team_event(
            4,
            "agent-1",
            AttemptState::Running,
            TeamRecord::default(),
        ));
        document.events.push(team_result_event(
            4,
            "agent-1",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        ));
        let bound = team_review_input_sha256(&document, 10, None).unwrap();
        document.events.push(team_event(
            5,
            "team-reviewer",
            AttemptState::Running,
            TeamRecord {
                input_sha256: Some(bound),
                ..Default::default()
            },
        ));
        document.events.push(team_result_event(
            5,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("3".repeat(64)),
                ..Default::default()
            },
        ));
        assert!(team_chain_valid(&document));

        document.events[0].stop = Some(StopEvidence {
            requested: true,
            confirmed: false,
            reason: "用户曾请求停止".into(),
        });
        let rebound = team_review_input_sha256(&document, 10, None).unwrap();
        document.events[6].team.as_mut().unwrap().input_sha256 = Some(rebound);
        assert!(!team_chain_valid(&document));
    }

    #[test]
    fn team_review_rejects_changed_artifact_manifest_without_writing_evidence() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let original = format!("{}-review.txt", plan.task_id);
        store
            .write_text_artifact(&original, "审查产物", "original")
            .unwrap();
        let (prefix, start_sequence) = record_team_prefix(&store);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());

        store
            .write_text_artifact(
                &format!("{}-appended.txt", plan.task_id),
                "追加产物",
                "late",
            )
            .unwrap();
        let (document, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        let last = document.events.last().unwrap();
        assert_eq!(last.step_id, "team-reviewer");
        assert_eq!(last.state, AttemptState::Unknown);
        assert!(document.evidence.is_none());
        assert!(!store.evidence_valid_for_document(&document));
    }

    #[test]
    fn team_review_rejects_real_file_change_without_writing_evidence() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let original = format!("{}-file.txt", plan.task_id);
        let document = store
            .write_text_artifact(&original, "审查产物", "original")
            .unwrap();
        let (prefix, start_sequence) = record_team_prefix(&store);
        assert_eq!(prefix.artifacts.len(), 1);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());

        fs::write(
            Path::new(&document.plan.output_dir).join(&original),
            "changed",
        )
        .unwrap();
        let (updated, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        let last = updated.events.last().unwrap();
        assert_eq!(last.step_id, "team-reviewer");
        assert_eq!(last.state, AttemptState::Unknown);
        assert!(updated.evidence.is_none());
        assert!(!store.evidence_valid_for_document(&updated));
    }

    #[test]
    fn team_review_accepts_latest_registered_version_of_a_changed_path() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let original = format!("{}-versioned.txt", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&original);
        fs::write(&path, "version one").unwrap();
        store.reference(&original, "第一版").unwrap();
        fs::write(&path, "version two").unwrap();
        let document = store.reference(&original, "第二版").unwrap();
        assert_eq!(document.artifacts.len(), 2);
        assert_eq!(document.artifacts[0].version, 1);
        assert_eq!(document.artifacts[1].version, 2);
        assert!(store.artifacts_verified(&document));

        let (prefix, start_sequence) = record_team_prefix(&store);
        assert_eq!(prefix.artifacts.len(), 2);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        let (completed, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(accepted);
        assert!(store.evidence_valid_for_document(&completed));

        fs::write(&path, "unregistered version three").unwrap();
        assert!(!store.artifacts_verified(&completed));
        assert!(!store.evidence_valid_for_document(&completed));
    }

    #[test]
    fn team_review_rejects_unregistered_version_three_without_writing_evidence() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let original = format!("{}-versioned-review.txt", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&original);
        fs::write(&path, "version one").unwrap();
        store.reference(&original, "第一版").unwrap();
        fs::write(&path, "version two").unwrap();
        let document = store.reference(&original, "第二版").unwrap();
        assert_eq!(document.artifacts.len(), 2);
        let (prefix, start_sequence) = record_team_prefix(&store);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        fs::write(&path, "unregistered version three").unwrap();
        let (updated, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        assert_eq!(updated.events.last().unwrap().state, AttemptState::Unknown);
        assert!(updated.evidence.is_none());
        assert!(!store.evidence_valid_for_document(&updated));
    }

    #[test]
    fn team_review_rejects_an_unrelated_path_change_during_review() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let first = format!("{}-first.txt", plan.task_id);
        let second = format!("{}-second.txt", plan.task_id);
        store
            .write_text_artifact(&first, "第一产物", "first")
            .unwrap();
        store
            .write_text_artifact(&second, "第二产物", "before")
            .unwrap();
        let (prefix, start_sequence) = record_team_prefix(&store);
        let bound = team_review_input_sha256(&prefix, start_sequence, None).unwrap();
        store
            .record(team_event(
                4,
                "team-reviewer",
                AttemptState::Running,
                TeamRecord {
                    input_sha256: Some(bound),
                    ..Default::default()
                },
            ))
            .unwrap();
        let passed = team_result_event(
            4,
            "team-reviewer",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("2".repeat(64)),
                ..Default::default()
            },
        );
        let mut rejected = passed.clone();
        rejected.state = AttemptState::Unknown;
        rejected.team = Some(TeamRecord::default());
        fs::write(Path::new(&plan.output_dir).join(&second), "after").unwrap();
        let (updated, accepted) = store
            .record_team_review_result(passed, rejected, start_sequence)
            .unwrap();
        assert!(!accepted);
        assert_eq!(updated.events.last().unwrap().state, AttemptState::Unknown);
        assert!(updated.evidence.is_none());
        assert!(!store.evidence_valid_for_document(&updated));
    }

    #[test]
    fn hash_valid_rewrite_of_running_team_metadata_is_rejected() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let start = team_event(
            2,
            "planner",
            AttemptState::Running,
            reply_record("第一轮答复"),
        );
        let saved = store.record(start).unwrap();
        let mut rewritten = saved.clone();
        rewritten.revision += 1;
        rewritten.events[0].team = Some(reply_record("被改写的答复"));
        validate_document(&rewritten).unwrap();
        let line = encoded_record(&rewritten).unwrap();
        let mut file = OpenOptions::new().append(true).open(&store.path).unwrap();
        file.write_all(&line).unwrap();
        assert!(store.snapshot().is_err());
        assert_eq!(
            fs::read_to_string(&store.path)
                .unwrap()
                .matches("被改写的答复")
                .count(),
            1
        );
    }

    #[test]
    fn all_steps_share_four_reply_rounds_in_persisted_history() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let mut revision = 2_u64;
        let mut replies = 0;
        for (step, reply) in [
            ("agent-1", "第一轮答复"),
            ("agent-2", "第二轮答复"),
            ("planner", "第三轮答复"),
            ("team-reviewer", "第四轮答复"),
        ] {
            store
                .record(team_event(
                    revision,
                    step,
                    AttemptState::Blocked,
                    hash_record(),
                ))
                .unwrap();
            revision += 1;
            let start = team_event(revision, step, AttemptState::Running, reply_record(reply));
            let saved = store.record(start.clone()).unwrap();
            assert_eq!(store.record(start).unwrap(), saved);
            replies += 1;
            revision += 1;
        }
        assert_eq!(replies, 4);
        let replied = |events: &[AttemptEvent]| -> usize {
            events
                .iter()
                .filter(|event| event.team.as_ref().is_some_and(|team| team.reply.is_some()))
                .count()
        };
        let snapshot = store.snapshot().unwrap();
        assert_eq!(replied(&snapshot.events), 4);
        assert_eq!(
            snapshot.events[0].team.as_ref().unwrap().session_hash,
            Some(session_hash())
        );
        assert_eq!(
            snapshot.events[1].team.as_ref().unwrap().reply.as_deref(),
            Some("第一轮答复")
        );

        // The fifth reply is rejected even for a different step; the journal
        // stays at the last valid revision.
        store
            .record(team_event(
                revision,
                "agent-3",
                AttemptState::Blocked,
                hash_record(),
            ))
            .unwrap();
        revision += 1;
        let fifth = team_event(
            revision,
            "agent-3",
            AttemptState::Running,
            reply_record("第五轮答复"),
        );
        assert!(store.record(fifth).is_err());
        let current = store.snapshot().unwrap();
        assert_eq!(replied(&current.events), 4);
        assert_eq!(current.revision, snapshot.revision + 1);
    }

    #[test]
    fn legacy_journal_without_team_verifies_and_stays_serialization_compatible() {
        let (store, plan) = fixture();
        let plan_json = serde_json::to_string(&plan).unwrap();
        let legacy_event = "{\"id\":\"1:2:0:start\",\"sequence\":4,\"attemptId\":\"1:2:0\",\"stepId\":\"worker\",\"state\":\"running\",\"summary\":\"已记录执行意图，等待进程结果\",\"processIdentity\":null,\"stop\":null}".to_string();
        let legacy_document = format!(
            "{{\"revision\":2,\"plan\":{plan_json},\"events\":[{legacy_event}],\"artifacts\":[],\"sessionLink\":null}}"
        );
        assert!(!legacy_document.contains("\"team\""));
        let record_line = |document: &str| -> String {
            format!(
                "{{\"document\":{document},\"sha256\":\"{}\"}}\n",
                hash(document.as_bytes())
            )
        };
        let first_document = format!(
            "{{\"revision\":1,\"plan\":{plan_json},\"events\":[],\"artifacts\":[],\"sessionLink\":null}}"
        );
        let mut bytes = HEADER.as_bytes().to_vec();
        bytes.extend_from_slice(record_line(&first_document).as_bytes());
        bytes.extend_from_slice(record_line(&legacy_document).as_bytes());
        // The production create path creates the companion guard before any
        // snapshot; this fixture writes the legacy journal directly.
        fs::File::create(&store.guard).unwrap();
        fs::write(&store.path, bytes).unwrap();

        let snapshot = store.snapshot().unwrap();
        assert_eq!(snapshot.revision, 2);
        assert_eq!(snapshot.events.len(), 1);
        assert_eq!(snapshot.events[0].team, None);
        assert_eq!(snapshot.source, None);
        assert_eq!(snapshot.events[0].step_id, "worker");
        assert_eq!(serde_json::to_string(&snapshot).unwrap(), legacy_document);

        // New team events append after the legacy lines; reopening keeps both.
        let start = team_event(10, "planner", AttemptState::Running, TeamRecord::default());
        let saved = store.record(start).unwrap();
        assert_eq!(saved.events.len(), 2);
        assert_eq!(saved.events[0].team, None);
        assert_eq!(saved.events[1].team, Some(TeamRecord::default()));
        assert_eq!(store.snapshot().unwrap(), saved);
        let text = fs::read_to_string(&store.path).unwrap();
        assert_eq!(
            text.lines()
                .filter(|line| line.contains("\"team\""))
                .count(),
            1
        );
    }

    #[test]
    fn real_teambition_source_fixture_roundtrips_without_reordering_or_hash_change() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let task_id = teambition_plan_task_id("board-task-1");
        let store = DocumentStore::at(&root, &task_id, 1).unwrap();
        let plan = TaskPlan {
            task_id,
            generation: 1,
            project_id: root.to_string_lossy().into_owned(),
            goal: "核对来源任务".into(),
            owner: "owner".into(),
            scope: "local only".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行者".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收者".into(),
                },
            ],
        };
        let plan_json = serde_json::to_string(&plan).unwrap();
        // Captured from the persisted Teambition sourced-document path before
        // the GitHub source variant was introduced. Field order is contractual.
        let source_json = concat!(
            r#"{"boardTaskId":"board-task-1","sourceSystem":"teambition","#,
            r#""sourceOrganizationId":"org1","sourceProjectId":"project1","#,
            r#""sourceTaskId":"task1","title":"排查昨日订单下降","#,
            r#""description":"来源原文，仅作为只读资料"}"#
        );
        let document_json = format!(
            r#"{{"revision":1,"plan":{plan_json},"source":{source_json},"events":[],"artifacts":[],"sessionLink":null}}"#
        );
        let original_source_hash = hash(source_json.as_bytes());
        let record_line = format!(
            "{{\"document\":{document_json},\"sha256\":\"{}\"}}\n",
            hash(document_json.as_bytes())
        );
        let mut bytes = HEADER.as_bytes().to_vec();
        bytes.extend_from_slice(record_line.as_bytes());
        fs::File::create(&store.guard).unwrap();
        fs::write(&store.path, bytes).unwrap();

        let loaded = store.snapshot().unwrap();
        let source = loaded.source.as_ref().unwrap();
        let serialized_source = serde_json::to_string(source).unwrap();
        assert_eq!(serialized_source, source_json);
        assert_eq!(hash(serialized_source.as_bytes()), original_source_hash);
        let serialized_document = serde_json::to_string(&loaded).unwrap();
        assert_eq!(serialized_document, document_json);
        assert_eq!(
            hash(serialized_document.as_bytes()),
            hash(document_json.as_bytes())
        );
        assert!(matches!(source, TaskSourceIdentity::Teambition(_)));
    }

    #[test]
    fn sourced_document_keeps_source_immutable_against_overwrite_and_tampering() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let board_task_id = format!(
            "board-source-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let task_id = teambition_plan_task_id(&board_task_id);
        let store = DocumentStore::at(&root, &task_id, 1).unwrap();
        let plan = TaskPlan {
            task_id: task_id.clone(),
            generation: 1,
            project_id: root.to_string_lossy().into_owned(),
            goal: "核对来源任务".into(),
            owner: "owner".into(),
            scope: "local only".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行者".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收者".into(),
                },
            ],
        };
        let source = TaskSourceIdentity::Teambition(TeambitionSourceIdentity {
            board_task_id: board_task_id.clone(),
            source_system: "teambition".into(),
            source_organization_id: "org1".into(),
            source_project_id: "project1".into(),
            source_task_id: "task1".into(),
            title: "排查来源任务".into(),
            description: Some("只读来源原文".into()),
        });
        let created = store
            .create_with_source(plan.clone(), Some(source.clone()))
            .unwrap();
        assert_eq!(created.source, Some(source.clone()));
        assert!(
            serde_json::to_string(&created)
                .unwrap()
                .contains("\"source\"")
        );

        let mut changed_plan = plan.clone();
        changed_plan.goal = "另一目标".into();
        assert!(
            store
                .create_with_source(changed_plan, Some(source.clone()))
                .is_err()
        );
        let mut changed_source = source.clone();
        if let TaskSourceIdentity::Teambition(changed_source) = &mut changed_source {
            changed_source.title = "被替换的标题".into();
        }
        assert!(
            store
                .create_with_source(plan.clone(), Some(changed_source))
                .is_err()
        );
        assert!(store.create_with_source(plan.clone(), None).is_err());
        assert_eq!(
            store
                .create_with_source(plan.clone(), Some(source.clone()))
                .unwrap(),
            created
        );

        let mut tampered = created.clone();
        tampered.revision = 2;
        if let Some(TaskSourceIdentity::Teambition(source)) = tampered.source.as_mut() {
            source.title = "被篡改的标题".into();
        }
        let mut file = OpenOptions::new().append(true).open(&store.path).unwrap();
        file.write_all(&encoded_record(&tampered).unwrap()).unwrap();
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn first_create_ignores_leftover_temp_and_never_overwrites_existing_logs() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = root.join(format!("document-install-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let (_shared, plan) = fixture();
        let store = DocumentStore::at(&directory, &plan.task_id, 1).unwrap();
        let leftover = directory.join(".journal-new-leftover.tmp");
        fs::write(&leftover, b"partial first document").unwrap();
        let created = store.create(plan.clone()).unwrap();
        assert_eq!(created.revision, 1);
        assert_eq!(store.snapshot().unwrap(), created);
        let journal_temps: Vec<String> = fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".journal-new-"))
            .collect();
        assert_eq!(
            journal_temps,
            vec![leftover.file_name().unwrap().to_string_lossy().into_owned()]
        );
        assert_eq!(fs::read(&leftover).unwrap(), b"partial first document");

        let other_directory = root.join(format!(
            "document-install-other-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&other_directory).unwrap();
        let (_shared_other, other_plan) = fixture();
        let other_store = DocumentStore::at(&other_directory, &other_plan.task_id, 1).unwrap();
        fs::write(&other_store.path, b"corrupted formal document").unwrap();
        assert!(other_store.create(other_plan).is_err());
        assert_eq!(
            fs::read(&other_store.path).unwrap(),
            b"corrupted formal document"
        );
    }
}
