use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AcpPhase {
    Connecting,
    Ready,
    Exited,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpMessage {
    pub id: String,
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpToolCall {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpUsage {
    pub used: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpTimelineEntry {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpPermissionOption {
    pub option_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpPermissionAction {
    AllowOnce,
    RejectOnce,
    AllowAlways,
    RejectAlways,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpPermissionRequest {
    pub request_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub options: Vec<AcpPermissionOption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpPermissionDetails {
    pub(crate) project_path: String,
    pub(crate) cli_session_id: Option<String>,
    pub(crate) permission_generation: u64,
    pub(crate) request_id: String,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) tool_call_id: Option<String>,
    pub(crate) option_id: Option<String>,
    pub(crate) option_name: Option<String>,
    pub(crate) action: AcpPermissionAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpConfigChoice {
    pub value: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpConfigOption {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub current_value: String,
    pub choices: Vec<AcpConfigChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpCommandSpec {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpImageInput {
    pub mime_type: String,
    pub data: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpSnapshot {
    pub phase: AcpPhase,
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_turn_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_requested_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_reason: Option<String>,
    pub messages: Vec<AcpMessage>,
    pub tool_calls: Vec<AcpToolCall>,
    #[serde(default)]
    pub timeline: Vec<AcpTimelineEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<AcpUsage>,
    #[serde(default)]
    pub available_commands: Vec<AcpCommandSpec>,
    #[serde(default)]
    pub config_options: Vec<AcpConfigOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_permission: Option<AcpPermissionRequest>,
    pub version: u64,
}

#[cfg(test)]
impl AcpSnapshot {
    /// Minimal snapshot for state-machine and coalescer unit tests.
    pub(crate) fn for_test(phase: AcpPhase, busy: bool) -> Self {
        Self {
            phase,
            busy,
            active_turn_id: None,
            cancel_requested_at_ms: None,
            cli_session_id: None,
            error: None,
            exit_reason: None,
            messages: Vec::new(),
            tool_calls: Vec::new(),
            timeline: Vec::new(),
            usage: None,
            available_commands: Vec::new(),
            config_options: Vec::new(),
            pending_permission: None,
            version: 0,
        }
    }

    pub(crate) fn with_permission(mut self, request_id: &str) -> Self {
        self.pending_permission = Some(AcpPermissionRequest {
            request_id: request_id.to_string(),
            title: "permission".to_string(),
            description: None,
            tool_call_id: None,
            options: Vec::new(),
        });
        self
    }

    pub(crate) fn with_version(mut self, version: u64) -> Self {
        self.version = version;
        self
    }
}
