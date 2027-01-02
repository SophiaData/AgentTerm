use crate::task_document::{
    AttemptState, Document, EvidenceGate, ManualDecisionArtifact, ManualDecisionKind,
    TaskSourceIdentity,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTaskView {
    pub task_id: String,
    pub project_id: String,
    pub generation: u64,
    pub phase: String,
    pub recovery_required: bool,
    pub dispatch_active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLedgerView {
    pub revision: u64,
    pub generation: u64,
    pub capacity: u8,
    pub active_count: usize,
    pub queue_count: usize,
    pub active: Option<ActiveTaskView>,
    pub active_tasks: Vec<ActiveTaskView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskHistoryCursor {
    pub modified_at_ms: u64,
    pub file_name: String,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TaskHistoryEvidenceState {
    NotRecorded,
    Recorded,
    Unverified,
    Verified,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryItemView {
    pub task_id: String,
    pub generation: u64,
    pub revision: u64,
    pub project_id: String,
    pub goal: String,
    pub owner: String,
    pub scope: String,
    pub modified_at_ms: u64,
    pub latest_event_state: Option<AttemptState>,
    pub event_count: usize,
    pub artifact_count: usize,
    pub evidence_state: TaskHistoryEvidenceState,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryPageView {
    pub items: Vec<TaskHistoryItemView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<TaskHistoryCursor>,
    pub total: usize,
    pub unreadable_count: usize,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TaskHistoryArtifactState {
    Verified,
    Unverified,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryArtifactView {
    pub artifact_id: String,
    pub state: TaskHistoryArtifactState,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TaskHistoryManualDecisionState {
    NotRecorded,
    ManualCompletionVerified,
    ManualEndOnly,
    ArtifactsInvalidated,
    EvidenceInvalidated,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryManualDecisionView {
    pub decision_id: String,
    pub kind: ManualDecisionKind,
    pub task_id: String,
    pub generation: u64,
    pub project_id: String,
    pub document_revision: u64,
    pub ledger_revision: u64,
    pub decided_at_ms: u64,
    pub evidence: Option<EvidenceGate>,
    pub artifacts: Vec<ManualDecisionArtifact>,
    pub state: TaskHistoryManualDecisionState,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryDetailView {
    pub document: Document,
    pub evidence_state: TaskHistoryEvidenceState,
    pub artifacts: Vec<TaskHistoryArtifactView>,
    pub manual_decision_state: TaskHistoryManualDecisionState,
    pub manual_decisions: Vec<TaskHistoryManualDecisionView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItemView {
    pub position: usize,
    pub state: &'static str,
    pub task_id: String,
    pub project_id: String,
    pub request_id: String,
    pub request_source_session_id: Option<String>,
    pub owner: Option<String>,
    pub summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkbenchView {
    pub ledger: TaskLedgerView,
    pub selected_task_id: Option<String>,
    pub document: Option<Document>,
    pub recovery: Option<RecoveryView>,
    pub dispatch_active: bool,
    pub queue: Vec<QueueItemView>,
    pub evidence_valid: bool,
    pub all_processes_exited: bool,
    pub external_receipt_reconciliation: Vec<ExternalReceiptReconciliationView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalReceiptReconciliationView {
    pub receipt_id: String,
    pub eligible: bool,
    pub blocker: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    pub attempts: Vec<RecoveryAttemptView>,
    pub all_exited: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryAttemptView {
    pub attempt_id: String,
    pub step_id: String,
    pub observation: String,
    pub safe_to_resume: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanInput {
    pub project_id: String,
    pub goal: String,
    pub owner: String,
    pub scope: String,
    /// Existing directory relative to the registered project, "." allowed.
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubIssuePreview {
    pub reference: String,
    pub task_id: String,
    pub content_sha256: String,
    pub source: TaskSourceIdentity,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataWorkflowPackInput {
    pub kind: String,
    pub modeling: Option<super::modeling::ModelingInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorizationInput {
    pub authorization_id: String,
    pub idempotency_key: String,
    pub user: String,
    pub object: String,
    pub action: String,
    pub scope: String,
    pub artifact_ids: Vec<String>,
    pub expires_at_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalReceiptInput {
    pub receipt_id: String,
    pub operation_kind: String,
    pub external_system: String,
    pub external_object: String,
    pub action: String,
    pub authorization_id: String,
    pub idempotency_key: String,
    pub status: String,
    pub detail: String,
    pub artifact_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalReceiptReconciliationInput {
    pub receipt_id: String,
    pub result: String,
    pub basis: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalOperationInput {
    pub operation_kind: String,
    pub external_system: String,
    pub external_object: String,
    pub action: String,
    pub authorization_id: String,
    pub idempotency_key: String,
    pub artifact_ids: Vec<String>,
    pub content: Option<String>,
    pub note: Option<String>,
    pub status_name: Option<String>,
}
