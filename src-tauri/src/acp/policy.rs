use crate::acp::AcpPermissionRequest;
use crate::journal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const POLICY_STORE_SCHEMA: u32 = 1;
const POLICY_STORE_BYTES: u64 = 1024 * 1024;
const MAX_POLICIES: usize = 64;
const MAX_AUDITS: usize = 64;
const MAX_IDENTIFIER_CHARS: usize = 256;
const MAX_PROJECT_PATH_CHARS: usize = 4096;
const MAX_RELATIVE_PATH_CHARS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpApprovalToolKind {
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpApprovalOptionKind {
    AllowOnce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AcpApprovalTargetScopeKind {
    SingleProjectFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcpApprovalTargetScope {
    pub kind: AcpApprovalTargetScopeKind,
    pub relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcpApprovalPolicy {
    pub policy_id: String,
    pub policy_revision: u64,
    pub project_path: String,
    pub session_id: String,
    pub cli_session_id: String,
    pub tool_kind: AcpApprovalToolKind,
    pub target_scope: AcpApprovalTargetScope,
    pub option_kind: AcpApprovalOptionKind,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcpApprovalPolicyInput {
    pub project_path: String,
    pub session_id: String,
    pub cli_session_id: String,
    pub tool_kind: AcpApprovalToolKind,
    pub target_scope: AcpApprovalTargetScope,
    pub option_kind: AcpApprovalOptionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpObservedPermissionOptionKind {
    AllowOnce,
    RejectOnce,
    AllowAlways,
    RejectAlways,
    Unsupported,
}

impl AcpObservedPermissionOptionKind {
    pub(crate) fn from_wire(kind: Option<&str>) -> Self {
        match kind {
            Some("allow_once") => Self::AllowOnce,
            Some("reject_once") => Self::RejectOnce,
            Some("allow_always") => Self::AllowAlways,
            Some("reject_always") => Self::RejectAlways,
            _ => Self::Unsupported,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpObservedPermissionOption {
    pub option_id: String,
    pub kind: AcpObservedPermissionOptionKind,
}

/// Strictly structured facts available to policy evaluation. Display text,
/// option names, terminal output and formatted rawInput are deliberately
/// absent. The current ACP permission request carries no trusted structured
/// tool kind or target scope, so `from_request` leaves both unavailable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpPermissionObservation {
    pub project_path: String,
    pub cli_session_id: Option<String>,
    pub permission_generation: u64,
    pub request_id: String,
    pub tool_call_id: Option<String>,
    pub options: Vec<AcpObservedPermissionOption>,
    pub trusted_tool_kind: Option<AcpApprovalToolKind>,
    pub trusted_target_scope: Option<AcpApprovalTargetScope>,
}

impl AcpPermissionObservation {
    pub(crate) fn from_request(
        project_path: &str,
        cli_session_id: Option<String>,
        permission_generation: u64,
        request: &AcpPermissionRequest,
    ) -> Self {
        Self {
            project_path: project_path.to_string(),
            cli_session_id,
            permission_generation,
            request_id: request.request_id.clone(),
            tool_call_id: request.tool_call_id.clone(),
            options: request
                .options
                .iter()
                .map(|option| AcpObservedPermissionOption {
                    option_id: option.option_id.clone(),
                    kind: AcpObservedPermissionOptionKind::from_wire(option.kind.as_deref()),
                })
                .collect(),
            // The verified ACP permission request currently has no structured
            // tool kind or target scope. Never infer these from title,
            // description, tool-call display fields, terminal output or
            // formatted rawInput.
            trusted_tool_kind: None,
            trusted_target_scope: None,
        }
    }

    fn fingerprint(&self, session_id: &str) -> Result<String, String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ObservationFingerprint<'a> {
            session_id: &'a str,
            project_path: &'a str,
            cli_session_id: Option<&'a str>,
            permission_generation: u64,
            request_id: &'a str,
            tool_call_id: Option<&'a str>,
            options: &'a [AcpObservedPermissionOption],
            trusted_tool_kind: Option<AcpApprovalToolKind>,
            trusted_target_scope: Option<&'a AcpApprovalTargetScope>,
        }
        digest(&ObservationFingerprint {
            session_id,
            project_path: &self.project_path,
            cli_session_id: self.cli_session_id.as_deref(),
            permission_generation: self.permission_generation,
            request_id: &self.request_id,
            tool_call_id: self.tool_call_id.as_deref(),
            options: &self.options,
            trusted_tool_kind: self.trusted_tool_kind,
            trusted_target_scope: self.trusted_target_scope.as_ref(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AcpApprovalShadowFailureReason {
    MissingOptionIdentities,
    InvalidOptionIdentities,
    UnsupportedOptionKind,
    PermanentOptionPresent,
    NoAllowOnceOption,
    AmbiguousAllowOnce,
    MissingTrustedStructuredScope,
    NoMatchingPolicy,
    AmbiguousPolicies,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum AcpApprovalShadowDecision {
    ShadowDisabled,
    FailedClosed {
        reason: AcpApprovalShadowFailureReason,
    },
    WouldAllowOnceShadowOnly {
        #[serde(rename = "policyId")]
        policy_id: String,
        #[serde(rename = "policyFingerprint")]
        policy_fingerprint: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcpApprovalShadowAudit {
    pub audit_id: String,
    pub evaluated_at_ms: u64,
    pub policy_revision: u64,
    pub session_id: String,
    pub project_path: String,
    pub cli_session_id: Option<String>,
    pub permission_generation: u64,
    pub request_id: String,
    pub tool_call_id: Option<String>,
    pub request_fingerprint: String,
    pub decision: AcpApprovalShadowDecision,
    pub auto_response_sent: bool,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpPolicyShadowSnapshot {
    pub revision: u64,
    pub shadow_enabled: bool,
    pub policies: Vec<AcpApprovalPolicy>,
    pub audits: Vec<AcpApprovalShadowAudit>,
    pub automatic_response_supported: bool,
    pub trusted_scope_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PolicyStoreRecord {
    schema: u32,
    revision: u64,
    shadow_enabled: bool,
    policies: Vec<AcpApprovalPolicy>,
    audits: Vec<AcpApprovalShadowAudit>,
    sha256: String,
}

#[derive(Debug, Clone, Default)]
struct PolicyState {
    revision: u64,
    shadow_enabled: bool,
    policies: Vec<AcpApprovalPolicy>,
    audits: Vec<AcpApprovalShadowAudit>,
}

impl PolicyState {
    fn snapshot(&self) -> AcpPolicyShadowSnapshot {
        AcpPolicyShadowSnapshot {
            revision: self.revision,
            shadow_enabled: self.shadow_enabled,
            policies: self.policies.clone(),
            audits: self.audits.clone(),
            automatic_response_supported: false,
            // Current ACP permission requests do not carry verified
            // structured tool kind or target scope.
            trusted_scope_available: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct AcpPolicyStore {
    path: Arc<Mutex<Option<PathBuf>>>,
}

impl AcpPolicyStore {
    pub fn configure(&self, path: PathBuf) -> Result<(), String> {
        let parent = path
            .parent()
            .filter(|parent| parent.is_dir())
            .ok_or_else(|| "审批策略存储父目录必须已经存在".to_string())?;
        let parent = parent
            .canonicalize()
            .map_err(|_| "无法读取审批策略存储目录".to_string())?;
        let name = path
            .file_name()
            .ok_or_else(|| "审批策略存储路径无效".to_string())?;
        let resolved = parent.join(name);
        journal::regular_or_missing(&resolved)
            .map_err(|_| "审批策略存储必须是普通文件".to_string())?;
        let mut slot = self
            .path
            .lock()
            .map_err(|_| "审批策略存储暂时不可用".to_string())?;
        if slot.is_some() {
            return Err("审批策略存储已经配置，不能切换".to_string());
        }
        *slot = Some(resolved);
        Ok(())
    }

    pub fn snapshot(&self) -> Result<AcpPolicyShadowSnapshot, String> {
        let path = self.path()?;
        let _lock = lock_store(&path)?;
        Ok(read_existing(&path)?.snapshot())
    }

    pub fn set_shadow_enabled(
        &self,
        expected_revision: u64,
        enabled: bool,
    ) -> Result<AcpPolicyShadowSnapshot, String> {
        let path = self.path()?;
        let _lock = lock_store(&path)?;
        let mut state = read_existing(&path)?;
        require_revision(&state, expected_revision)?;
        state.shadow_enabled = enabled;
        advance_revision(&mut state)?;
        persist_locked(&path, &state)?;
        Ok(state.snapshot())
    }

    pub fn add_policy(
        &self,
        expected_revision: u64,
        input: AcpApprovalPolicyInput,
    ) -> Result<AcpPolicyShadowSnapshot, String> {
        let path = self.path()?;
        let _lock = lock_store(&path)?;
        let mut state = read_existing(&path)?;
        require_revision(&state, expected_revision)?;
        if state.policies.len() >= MAX_POLICIES {
            return Err("审批策略数量超过上限".to_string());
        }
        let next_revision = state
            .revision
            .checked_add(1)
            .ok_or_else(|| "审批策略 revision 已耗尽".to_string())?;
        let normalized = normalize_policy_input(input)?;
        let mut policy = AcpApprovalPolicy {
            policy_id: crate::sessions::new_uuid_v4()?,
            policy_revision: next_revision,
            project_path: normalized.project_path,
            session_id: normalized.session_id,
            cli_session_id: normalized.cli_session_id,
            tool_kind: normalized.tool_kind,
            target_scope: normalized.target_scope,
            option_kind: normalized.option_kind,
            fingerprint: String::new(),
        };
        policy.fingerprint = policy_fingerprint(&policy)?;
        state.policies.push(policy);
        state.revision = next_revision;
        persist_locked(&path, &state)?;
        Ok(state.snapshot())
    }

    pub fn remove_policy(
        &self,
        expected_revision: u64,
        policy_id: &str,
    ) -> Result<AcpPolicyShadowSnapshot, String> {
        let path = self.path()?;
        let _lock = lock_store(&path)?;
        let mut state = read_existing(&path)?;
        require_revision(&state, expected_revision)?;
        let before = state.policies.len();
        state
            .policies
            .retain(|policy| policy.policy_id != policy_id);
        if state.policies.len() == before {
            return Err("审批策略不存在".to_string());
        }
        advance_revision(&mut state)?;
        persist_locked(&path, &state)?;
        Ok(state.snapshot())
    }

    /// Record a shadow decision without sending any response. The return type
    /// is an audit only; this module has no access to `AcpWriter`.
    pub(crate) fn record_shadow(
        &self,
        session_id: &str,
        observation: &AcpPermissionObservation,
    ) -> Result<AcpApprovalShadowAudit, String> {
        let path = self.path()?;
        let _lock = lock_store(&path)?;
        let mut state = read_existing(&path)?;
        let policy_revision = state.revision;
        let decision = evaluate_shadow_decision(
            state.shadow_enabled,
            session_id,
            observation,
            &state.policies,
        );
        let mut audit = AcpApprovalShadowAudit {
            audit_id: crate::sessions::new_uuid_v4()?,
            evaluated_at_ms: current_time_ms(),
            policy_revision,
            session_id: session_id.to_string(),
            project_path: observation.project_path.clone(),
            cli_session_id: observation.cli_session_id.clone(),
            permission_generation: observation.permission_generation,
            request_id: observation.request_id.clone(),
            tool_call_id: observation.tool_call_id.clone(),
            request_fingerprint: observation.fingerprint(session_id)?,
            decision,
            auto_response_sent: false,
            fingerprint: String::new(),
        };
        audit.fingerprint = audit_fingerprint(&audit)?;
        state.audits.push(audit.clone());
        if state.audits.len() > MAX_AUDITS {
            let remove = state.audits.len() - MAX_AUDITS;
            state.audits.drain(..remove);
        }
        advance_revision(&mut state)?;
        persist_locked(&path, &state)?;
        Ok(audit)
    }

    fn path(&self) -> Result<PathBuf, String> {
        self.path
            .lock()
            .map_err(|_| "审批策略存储暂时不可用".to_string())?
            .clone()
            .ok_or_else(|| "审批策略存储尚未配置".to_string())
    }
}

fn evaluate_shadow_decision(
    shadow_enabled: bool,
    session_id: &str,
    observation: &AcpPermissionObservation,
    policies: &[AcpApprovalPolicy],
) -> AcpApprovalShadowDecision {
    if !shadow_enabled {
        return AcpApprovalShadowDecision::ShadowDisabled;
    }
    if observation.options.is_empty() {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::MissingOptionIdentities,
        };
    }
    let mut seen = std::collections::HashSet::new();
    if observation
        .options
        .iter()
        .any(|option| option.option_id.trim().is_empty() || !seen.insert(option.option_id.as_str()))
    {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::InvalidOptionIdentities,
        };
    }
    if observation.options.iter().any(|option| {
        matches!(
            option.kind,
            AcpObservedPermissionOptionKind::AllowAlways
                | AcpObservedPermissionOptionKind::RejectAlways
        )
    }) {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::PermanentOptionPresent,
        };
    }
    if observation
        .options
        .iter()
        .any(|option| option.kind == AcpObservedPermissionOptionKind::Unsupported)
    {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::UnsupportedOptionKind,
        };
    }
    let allow_once = observation
        .options
        .iter()
        .filter(|option| option.kind == AcpObservedPermissionOptionKind::AllowOnce)
        .count();
    if allow_once == 0 {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::NoAllowOnceOption,
        };
    }
    if allow_once > 1 {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::AmbiguousAllowOnce,
        };
    }
    let (Some(tool_kind), Some(target_scope)) = (
        observation.trusted_tool_kind,
        observation.trusted_target_scope.as_ref(),
    ) else {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::MissingTrustedStructuredScope,
        };
    };
    let Some(cli_session_id) = observation.cli_session_id.as_deref() else {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::MissingTrustedStructuredScope,
        };
    };
    let mut matches = policies.iter().filter(|policy| {
        policy.project_path == observation.project_path
            && policy.session_id == session_id
            && policy.cli_session_id == cli_session_id
            && policy.tool_kind == tool_kind
            && policy.target_scope == *target_scope
            && policy.option_kind == AcpApprovalOptionKind::AllowOnce
    });
    let Some(policy) = matches.next() else {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::NoMatchingPolicy,
        };
    };
    if matches.next().is_some() {
        return AcpApprovalShadowDecision::FailedClosed {
            reason: AcpApprovalShadowFailureReason::AmbiguousPolicies,
        };
    }
    AcpApprovalShadowDecision::WouldAllowOnceShadowOnly {
        policy_id: policy.policy_id.clone(),
        policy_fingerprint: policy.fingerprint.clone(),
    }
}

struct NormalizedPolicyInput {
    project_path: String,
    session_id: String,
    cli_session_id: String,
    tool_kind: AcpApprovalToolKind,
    target_scope: AcpApprovalTargetScope,
    option_kind: AcpApprovalOptionKind,
}

fn normalize_policy_input(input: AcpApprovalPolicyInput) -> Result<NormalizedPolicyInput, String> {
    let raw_project_path = input.project_path.trim();
    validate_bounded_text(raw_project_path, "项目路径", MAX_PROJECT_PATH_CHARS)?;
    let project_dir = Path::new(raw_project_path);
    if !project_dir.is_dir() {
        return Err("审批策略项目目录必须存在".to_string());
    }
    let canonical_project = project_dir
        .canonicalize()
        .map_err(|_| "无法核对审批策略项目目录".to_string())?;
    let project_path = crate::sessions::strip_windows_verbatim(&canonical_project)
        .display()
        .to_string();
    let session_id = input.session_id.trim();
    let cli_session_id = input.cli_session_id.trim();
    validate_identifier(session_id, "应用会话 ID")?;
    validate_identifier(cli_session_id, "CLI 会话 ID")?;
    if input.tool_kind != AcpApprovalToolKind::Read {
        return Err("当前只接受只读审批策略".to_string());
    }
    if input.option_kind != AcpApprovalOptionKind::AllowOnce {
        return Err("审批策略只接受单次允许，不能持久授权".to_string());
    }
    if input.target_scope.kind != AcpApprovalTargetScopeKind::SingleProjectFile {
        return Err("审批策略只接受项目内单文件范围".to_string());
    }
    let relative_path =
        normalize_relative_file(&canonical_project, &input.target_scope.relative_path)?;
    Ok(NormalizedPolicyInput {
        project_path,
        session_id: session_id.to_string(),
        cli_session_id: cli_session_id.to_string(),
        tool_kind: input.tool_kind,
        target_scope: AcpApprovalTargetScope {
            kind: AcpApprovalTargetScopeKind::SingleProjectFile,
            relative_path,
        },
        option_kind: input.option_kind,
    })
}

fn normalize_relative_file(canonical_project: &Path, raw: &str) -> Result<String, String> {
    let text = raw.trim().replace('\\', "/");
    validate_bounded_text(&text, "范围文件路径", MAX_RELATIVE_PATH_CHARS)?;
    if text.starts_with('/') || text.contains(':') {
        return Err("范围文件必须使用项目内相对路径".to_string());
    }
    let parts: Vec<&str> = text.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("范围文件不能包含空段、当前目录或上级目录".to_string());
    }
    let mut current = canonical_project.to_path_buf();
    for part in &parts {
        current.push(part);
        let metadata = std::fs::symlink_metadata(&current)
            .map_err(|_| "审批策略的精确目标文件必须存在".to_string())?;
        if is_symlink_or_reparse_point(&metadata) {
            return Err("审批策略的目标路径不能包含符号链接或重解析点".to_string());
        }
    }
    let canonical_file = current
        .canonicalize()
        .map_err(|_| "审批策略的精确目标文件必须存在".to_string())?;
    if !canonical_file.is_file() || !canonical_file.starts_with(canonical_project) {
        return Err("审批策略的精确目标文件必须位于项目目录内".to_string());
    }
    Ok(parts.join("/"))
}

fn is_symlink_or_reparse_point(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    let is_reparse = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let is_reparse = false;
    metadata.file_type().is_symlink() || is_reparse
}

fn validate_identifier(value: &str, label: &str) -> Result<(), String> {
    validate_bounded_text(value, label, MAX_IDENTIFIER_CHARS)
}

fn validate_bounded_text(value: &str, label: &str, max_chars: usize) -> Result<(), String> {
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(format!("{label}无效"));
    }
    Ok(())
}

fn require_revision(state: &PolicyState, expected: u64) -> Result<(), String> {
    if state.revision != expected {
        return Err("审批策略 revision 已变化，请重新读取后再操作".to_string());
    }
    Ok(())
}

fn advance_revision(state: &mut PolicyState) -> Result<(), String> {
    state.revision = state
        .revision
        .checked_add(1)
        .ok_or_else(|| "审批策略 revision 已耗尽".to_string())?;
    Ok(())
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

fn lock_store(path: &Path) -> Result<journal::JournalLock, String> {
    journal::lock_with_retry(&journal::companion(path, ".lock"), true)
        .map_err(|_| "审批策略存储正被另一操作使用，请重试".to_string())
}

fn read_existing(path: &Path) -> Result<PolicyState, String> {
    if !journal::regular_or_missing(path).map_err(|_| "审批策略存储必须是普通文件".to_string())?
    {
        return Ok(PolicyState::default());
    }
    let bytes = journal::read_bytes(path, POLICY_STORE_BYTES)
        .map_err(|_| "审批策略存储无法读取".to_string())?;
    if bytes.is_empty() {
        return Err("审批策略存储校验失败".to_string());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "审批策略存储不是有效文本".to_string())?;
    if !bytes.ends_with(b"\n") {
        return Err("审批策略存储校验失败".to_string());
    }
    let mut previous = None;
    let mut state = PolicyState::default();
    for line in text.lines() {
        let record: PolicyStoreRecord =
            serde_json::from_str(line).map_err(|_| "审批策略存储校验失败".to_string())?;
        if record.schema != POLICY_STORE_SCHEMA
            || !journal::revision_follows(previous, record.revision)
            || record.sha256 != record_fingerprint(&record)?
            || record.policies.len() > MAX_POLICIES
            || record.audits.len() > MAX_AUDITS
            || record.audits.iter().any(|audit| audit.auto_response_sent)
        {
            return Err("审批策略存储校验失败".to_string());
        }
        let mut policy_ids = std::collections::HashSet::new();
        for policy in &record.policies {
            if policy.policy_revision == 0
                || policy.policy_revision > record.revision
                || !policy_ids.insert(policy.policy_id.as_str())
                || policy.fingerprint != policy_fingerprint(policy)?
            {
                return Err("审批策略存储校验失败".to_string());
            }
        }
        let mut audit_ids = std::collections::HashSet::new();
        for audit in &record.audits {
            if audit.policy_revision > record.revision
                || !audit_ids.insert(audit.audit_id.as_str())
                || audit.fingerprint != audit_fingerprint(audit)?
            {
                return Err("审批策略存储校验失败".to_string());
            }
        }
        previous = Some(record.revision);
        state = PolicyState {
            revision: record.revision,
            shadow_enabled: record.shadow_enabled,
            policies: record.policies,
            audits: record.audits,
        };
    }
    Ok(state)
}

fn persist_locked(path: &Path, state: &PolicyState) -> Result<(), String> {
    let mut record = PolicyStoreRecord {
        schema: POLICY_STORE_SCHEMA,
        revision: state.revision,
        shadow_enabled: state.shadow_enabled,
        policies: state.policies.clone(),
        audits: state.audits.clone(),
        sha256: String::new(),
    };
    record.sha256 = record_fingerprint(&record)?;
    let mut line = serde_json::to_vec(&record).map_err(|_| "审批策略存储无法编码".to_string())?;
    line.push(b'\n');
    if line.len() as u64 > POLICY_STORE_BYTES {
        return Err("审批策略与审计内容超过 1 MiB，请先清理旧策略".to_string());
    }
    let exists =
        journal::regular_or_missing(path).map_err(|_| "审批策略存储必须是普通文件".to_string())?;
    let existing_len = if exists {
        path.metadata()
            .map_err(|_| "审批策略存储无法读取元数据".to_string())?
            .len()
    } else {
        0
    };
    if existing_len.saturating_add(line.len() as u64) > POLICY_STORE_BYTES {
        journal::replace_and_archive(path, &line)
            .map_err(|_| "审批策略存储无法压缩保存".to_string())?;
        Ok(())
    } else {
        journal::append(path, &line, !exists).map_err(|_| "审批策略存储无法保存".to_string())
    }
}

fn policy_fingerprint(policy: &AcpApprovalPolicy) -> Result<String, String> {
    let mut copy = policy.clone();
    copy.fingerprint.clear();
    digest(&copy)
}

fn audit_fingerprint(audit: &AcpApprovalShadowAudit) -> Result<String, String> {
    let mut copy = audit.clone();
    copy.fingerprint.clear();
    digest(&copy)
}

fn record_fingerprint(record: &PolicyStoreRecord) -> Result<String, String> {
    let mut copy = record.clone();
    copy.sha256.clear();
    digest(&copy)
}

fn digest<T: Serialize>(value: &T) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "审批策略指纹无法计算".to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(label: &str) -> (AcpPolicyStore, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "agentterm-acp-policy-{label}-{}-{}.json",
            std::process::id(),
            current_time_ms()
        ));
        let store = AcpPolicyStore::default();
        store.configure(root.clone()).unwrap();
        (store, root)
    }

    fn observation(
        options: Vec<(&str, AcpObservedPermissionOptionKind)>,
    ) -> AcpPermissionObservation {
        AcpPermissionObservation {
            project_path: "/project".into(),
            cli_session_id: Some("cli-1".into()),
            permission_generation: 1,
            request_id: "req-1".into(),
            tool_call_id: Some("call-1".into()),
            options: options
                .into_iter()
                .map(|(option_id, kind)| AcpObservedPermissionOption {
                    option_id: option_id.into(),
                    kind,
                })
                .collect(),
            trusted_tool_kind: None,
            trusted_target_scope: None,
        }
    }

    fn policy_input(project_path: String, relative_path: &str) -> AcpApprovalPolicyInput {
        AcpApprovalPolicyInput {
            project_path,
            session_id: "app-1".into(),
            cli_session_id: "cli-1".into(),
            tool_kind: AcpApprovalToolKind::Read,
            target_scope: AcpApprovalTargetScope {
                kind: AcpApprovalTargetScopeKind::SingleProjectFile,
                relative_path: relative_path.into(),
            },
            option_kind: AcpApprovalOptionKind::AllowOnce,
        }
    }

    fn policy_test_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "agentterm-acp-policy-path-{label}-{}-{}",
            std::process::id(),
            current_time_ms()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), b"ok").unwrap();
        root
    }

    #[test]
    fn policy_input_normalizes_equivalent_project_paths_and_accepts_regular_file() {
        let root = policy_test_root("normalize");
        let canonical = root.canonicalize().unwrap();
        let canonical_text = crate::sessions::strip_windows_verbatim(&canonical)
            .display()
            .to_string();
        let equivalent = if cfg!(windows) {
            format!(r"\\?\{}", root.display())
        } else {
            root.join(".").display().to_string()
        };
        let first = normalize_policy_input(policy_input(root.display().to_string(), "src/main.rs"))
            .unwrap();
        let second = normalize_policy_input(policy_input(equivalent, "src/main.rs")).unwrap();
        assert_eq!(first.project_path, canonical_text);
        assert_eq!(second.project_path, canonical_text);
        assert_eq!(first.target_scope.relative_path, "src/main.rs");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_relative_link_or_reparse_point_fails_closed() {
        let root = policy_test_root("link");
        let real = root.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("main.rs"), b"ok").unwrap();
        let link = root.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        {
            let link_arg = link.display().to_string();
            let real_arg = real.display().to_string();
            let status = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J", &link_arg, &real_arg])
                .status()
                .unwrap();
            assert!(status.success(), "failed to create Windows test junction");
        }
        #[cfg(any(unix, windows))]
        {
            let input = policy_input(root.display().to_string(), "link/main.rs");
            assert!(normalize_policy_input(input).is_err());
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&link);
        #[cfg(windows)]
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn defaults_to_disabled_shadow_only_and_persists_revisioned_updates() {
        let (store, path) = store("defaults");
        let initial = store.snapshot().unwrap();
        assert_eq!(initial.revision, 0);
        assert!(!initial.shadow_enabled);
        assert!(!initial.automatic_response_supported);
        assert!(!initial.trusted_scope_available);
        let updated = store.set_shadow_enabled(0, true).unwrap();
        assert_eq!(updated.revision, 1);
        assert!(updated.shadow_enabled);
        let reopened = AcpPolicyStore::default();
        reopened.configure(path.clone()).unwrap();
        assert!(reopened.snapshot().unwrap().shadow_enabled);
        std::fs::remove_file(journal::companion(&path, ".lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn stale_revision_fails_closed_without_writing() {
        let (store, path) = store("revision");
        store.set_shadow_enabled(0, true).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(store.set_shadow_enabled(0, false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_file(journal::companion(&path, ".lock"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn corrupted_or_tampered_store_fails_closed() {
        let (store, path) = store("corrupt");
        store.set_shadow_enabled(0, true).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(store.snapshot().is_err());
        assert!(
            store
                .record_shadow(
                    "app-1",
                    &observation(vec![("allow", AcpObservedPermissionOptionKind::AllowOnce)]),
                )
                .is_err()
        );
        let _ = std::fs::remove_file(journal::companion(&path, ".lock"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn existing_empty_store_fails_closed_without_writing() {
        let (store, path) = store("empty");
        std::fs::write(&path, b"").unwrap();
        assert!(store.snapshot().is_err());
        assert!(store.set_shadow_enabled(0, true).is_err());
        assert!(std::fs::read(&path).unwrap().is_empty());
        let _ = std::fs::remove_file(journal::companion(&path, ".lock"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn digest_mismatch_fails_closed_without_overwriting() {
        let (store, path) = store("digest");
        store.set_shadow_enabled(0, true).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&original).unwrap();
        value["shadowEnabled"] = serde_json::Value::Bool(false);
        let mut tampered = serde_json::to_vec(&value).unwrap();
        tampered.push(b'\n');
        std::fs::write(&path, &tampered).unwrap();
        assert!(store.snapshot().is_err());
        assert!(store.set_shadow_enabled(1, false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), tampered);
        let _ = std::fs::remove_file(journal::companion(&path, ".lock"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn request_without_trusted_scope_and_any_permanent_option_fail_closed() {
        let mut policy = AcpApprovalPolicy {
            policy_id: "policy-1".into(),
            policy_revision: 1,
            project_path: "/project".into(),
            session_id: "app-1".into(),
            cli_session_id: "cli-1".into(),
            tool_kind: AcpApprovalToolKind::Read,
            target_scope: AcpApprovalTargetScope {
                kind: AcpApprovalTargetScopeKind::SingleProjectFile,
                relative_path: "src/main.rs".into(),
            },
            option_kind: AcpApprovalOptionKind::AllowOnce,
            fingerprint: String::new(),
        };
        policy.fingerprint = policy_fingerprint(&policy).unwrap();
        let policies = vec![policy];
        assert_eq!(
            evaluate_shadow_decision(
                true,
                "app-1",
                &observation(vec![("allow", AcpObservedPermissionOptionKind::AllowOnce)]),
                &policies,
            ),
            AcpApprovalShadowDecision::FailedClosed {
                reason: AcpApprovalShadowFailureReason::MissingTrustedStructuredScope,
            },
        );
        assert_eq!(
            evaluate_shadow_decision(
                true,
                "app-1",
                &observation(vec![
                    ("allow", AcpObservedPermissionOptionKind::AllowOnce),
                    ("always", AcpObservedPermissionOptionKind::AllowAlways),
                ]),
                &policies,
            ),
            AcpApprovalShadowDecision::FailedClosed {
                reason: AcpApprovalShadowFailureReason::PermanentOptionPresent,
            },
        );
        assert_eq!(
            evaluate_shadow_decision(
                true,
                "app-1",
                &observation(vec![
                    ("allow-a", AcpObservedPermissionOptionKind::AllowOnce),
                    ("allow-b", AcpObservedPermissionOptionKind::AllowOnce),
                ]),
                &policies,
            ),
            AcpApprovalShadowDecision::FailedClosed {
                reason: AcpApprovalShadowFailureReason::AmbiguousAllowOnce,
            },
        );
    }

    #[test]
    fn matching_policy_is_shadow_only_and_ambiguous_policies_fail_closed() {
        let scope = AcpApprovalTargetScope {
            kind: AcpApprovalTargetScopeKind::SingleProjectFile,
            relative_path: "src/main.rs".into(),
        };
        let mut first = AcpApprovalPolicy {
            policy_id: "policy-1".into(),
            policy_revision: 1,
            project_path: "/project".into(),
            session_id: "app-1".into(),
            cli_session_id: "cli-1".into(),
            tool_kind: AcpApprovalToolKind::Read,
            target_scope: scope.clone(),
            option_kind: AcpApprovalOptionKind::AllowOnce,
            fingerprint: String::new(),
        };
        first.fingerprint = policy_fingerprint(&first).unwrap();
        let mut facts = observation(vec![("allow", AcpObservedPermissionOptionKind::AllowOnce)]);
        facts.trusted_tool_kind = Some(AcpApprovalToolKind::Read);
        facts.trusted_target_scope = Some(scope);
        assert!(matches!(
            evaluate_shadow_decision(true, "app-1", &facts, &[first.clone()]),
            AcpApprovalShadowDecision::WouldAllowOnceShadowOnly { .. }
        ));
        let mut second = first.clone();
        second.policy_id = "policy-2".into();
        second.fingerprint = policy_fingerprint(&second).unwrap();
        assert_eq!(
            evaluate_shadow_decision(true, "app-1", &facts, &[first, second]),
            AcpApprovalShadowDecision::FailedClosed {
                reason: AcpApprovalShadowFailureReason::AmbiguousPolicies,
            },
        );
    }

    #[test]
    fn audit_never_marks_auto_response_sent_and_ignores_display_text_changes() {
        let (store, path) = store("audit");
        store.set_shadow_enabled(0, true).unwrap();
        let first = store
            .record_shadow(
                "app-1",
                &observation(vec![("allow", AcpObservedPermissionOptionKind::AllowOnce)]),
            )
            .unwrap();
        let second = store
            .record_shadow(
                "app-1",
                &observation(vec![("allow", AcpObservedPermissionOptionKind::AllowOnce)]),
            )
            .unwrap();
        assert!(!first.auto_response_sent);
        assert!(!second.auto_response_sent);
        assert_eq!(first.request_fingerprint, second.request_fingerprint);
        assert_ne!(first.audit_id, second.audit_id);
        let snapshot = store.snapshot().unwrap();
        assert_eq!(snapshot.audits.len(), 2);
        assert!(!snapshot.automatic_response_supported);
        let _ = std::fs::remove_file(journal::companion(&path, ".lock"));
        std::fs::remove_file(path).unwrap();
    }
}
