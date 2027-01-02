use serde::{Deserialize, Serialize};

use super::cli_history::normalize_comparable_path;
use super::external_discovery::{
    DiscoveryPlatform, ExternalSession, ExternalSessionDiscovery, SessionIdentifierKind,
    SessionSource,
};
use super::external_session_history::{
    ExternalSessionHistoryCollection, ExternalSessionHistoryProvider,
};
use crate::session_history::is_valid_cli_session_id;

/// Fixed, machine-readable preflight failures. Raw OS errors, paths, command
/// lines and metadata text are never serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalSessionResumeUnavailableReason {
    SelectionUnavailable,
    ProviderUnavailable,
    HistoryChanged,
    ProjectUnavailable,
    SessionStateUnavailable,
    AgentTermManaged,
    ExternalAlive,
    UnknownExternalIdentity,
    ExternalDiscoveryUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSessionResumePreflight {
    pub can_resume: bool,
    pub unavailable_reason: Option<ExternalSessionResumeUnavailableReason>,
    pub provider: Option<ExternalSessionHistoryProvider>,
    pub canonical_project_path: Option<String>,
    pub session_id: Option<String>,
    pub history_revision: Option<String>,
}

struct PreflightSelection<'a> {
    provider: &'a str,
    canonical_project_path: &'a str,
    session_id: &'a str,
    expected_history_revision: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreflightResolvedSelection {
    provider: ExternalSessionHistoryProvider,
    canonical_project_path: String,
    session_id: String,
    history_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreflightProjectRegistration {
    Registered { normalized_path: String },
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreflightLiveSession {
    provider: String,
    project_path: String,
    cli_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreflightUnfinishedSession {
    provider: String,
    project_path: String,
    cli_session_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PreflightManagedSessionState {
    live: Vec<PreflightLiveSession>,
    pending_cli_session_ids: Vec<String>,
    unfinished_history: Vec<PreflightUnfinishedSession>,
}

impl super::SessionManager {
    fn preflight_managed_sessions(&self) -> Result<PreflightManagedSessionState, String> {
        let history = {
            let guard = self
                .history
                .lock()
                .map_err(|_| "会话历史暂时不可用".to_string())?;
            guard
                .clone()
                .ok_or_else(|| "会话历史尚未配置".to_string())?
        };
        let mut pending_cli_session_ids = {
            let pending = self
                .starting
                .lock()
                .map_err(|_| "会话管理暂时不可用".to_string())?;
            pending
                .values()
                .filter_map(Clone::clone)
                .collect::<Vec<_>>()
        };
        pending_cli_session_ids.sort();

        let mut live = self
            .list_live()?
            .into_iter()
            .map(|session| PreflightLiveSession {
                provider: session.tool_id,
                project_path: session.project_path,
                cli_session_id: session.cli_session_id,
            })
            .collect::<Vec<_>>();
        live.sort_by(|left, right| {
            left.provider
                .cmp(&right.provider)
                .then_with(|| left.project_path.cmp(&right.project_path))
                .then_with(|| left.cli_session_id.cmp(&right.cli_session_id))
        });

        let mut unfinished_history = history
            .list()?
            .into_iter()
            .filter(|record| record.ended_at_ms.is_none())
            .map(|record| PreflightUnfinishedSession {
                provider: record.tool_id,
                project_path: record.project_path,
                cli_session_id: record.cli_session_id,
            })
            .collect::<Vec<_>>();
        unfinished_history.sort_by(|left, right| {
            left.provider
                .cmp(&right.provider)
                .then_with(|| left.project_path.cmp(&right.project_path))
                .then_with(|| left.cli_session_id.cmp(&right.cli_session_id))
        });

        Ok(PreflightManagedSessionState {
            live,
            pending_cli_session_ids,
            unfinished_history,
        })
    }
}

pub(super) fn run_external_session_resume_preflight(
    state: &super::SessionManager,
    projects: &crate::projects::ProjectStore,
    provider: String,
    canonical_project_path: String,
    session_id: String,
    expected_history_revision: String,
) -> ExternalSessionResumePreflight {
    let history = super::external_session_history::list_external_session_history(projects);
    let selection = PreflightSelection {
        provider: &provider,
        canonical_project_path: &canonical_project_path,
        session_id: &session_id,
        expected_history_revision: &expected_history_revision,
    };
    run_external_session_resume_preflight_with_access(
        &selection,
        &history,
        |canonical_project_path| registered_preflight_project(projects, canonical_project_path),
        || state.preflight_managed_sessions().ok(),
        || super::external_discovery::discover_external_sessions(state),
    )
}

fn registered_preflight_project(
    projects: &crate::projects::ProjectStore,
    canonical_project_path: &str,
) -> PreflightProjectRegistration {
    match projects.with_registered_project(canonical_project_path, |path, _| {
        Ok(normalize_comparable_path(&path.to_string_lossy()))
    }) {
        Ok(normalized_path) => PreflightProjectRegistration::Registered { normalized_path },
        Err(_) => PreflightProjectRegistration::Unavailable,
    }
}

fn run_external_session_resume_preflight_with_access<ProjectAccess, ManagedAccess, ExternalAccess>(
    selection: &PreflightSelection<'_>,
    history: &ExternalSessionHistoryCollection,
    validate_project: ProjectAccess,
    read_managed: ManagedAccess,
    discover_external: ExternalAccess,
) -> ExternalSessionResumePreflight
where
    ProjectAccess: FnOnce(&str) -> PreflightProjectRegistration,
    ManagedAccess: FnOnce() -> Option<PreflightManagedSessionState>,
    ExternalAccess: FnOnce() -> ExternalSessionDiscovery,
{
    let selected = match validate_external_session_resume_selection(selection, history) {
        Ok(selected) => selected,
        Err(reason) => return denied(reason),
    };
    let project = validate_project(&selected.canonical_project_path);
    if let Err(reason) = validate_registered_project_selection(&selected, &project) {
        return denied(reason);
    }
    let Some(managed) = read_managed() else {
        return denied(ExternalSessionResumeUnavailableReason::SessionStateUnavailable);
    };
    let external = discover_external();
    evaluate_selected_external_session_resume_preflight(&selected, &managed, &external)
}

fn validate_external_session_resume_selection(
    selection: &PreflightSelection<'_>,
    history: &ExternalSessionHistoryCollection,
) -> Result<PreflightResolvedSelection, ExternalSessionResumeUnavailableReason> {
    let Some(provider) = requested_provider(selection.provider) else {
        return Err(ExternalSessionResumeUnavailableReason::SelectionUnavailable);
    };
    let tool_id = provider_tool_id(provider);

    let mut snapshots = history
        .snapshots
        .iter()
        .filter(|snapshot| snapshot.provider == provider);
    let Some(snapshot) = snapshots.next() else {
        return Err(ExternalSessionResumeUnavailableReason::ProviderUnavailable);
    };
    if snapshots.next().is_some() {
        return Err(ExternalSessionResumeUnavailableReason::HistoryChanged);
    }
    if !snapshot.available || snapshot.unavailable_reason.is_some() {
        return Err(ExternalSessionResumeUnavailableReason::ProviderUnavailable);
    }
    if snapshot.revision.as_str() != selection.expected_history_revision {
        return Err(ExternalSessionResumeUnavailableReason::HistoryChanged);
    }
    if snapshot
        .records
        .iter()
        .any(|record| record.provider != provider)
    {
        return Err(ExternalSessionResumeUnavailableReason::HistoryChanged);
    }

    let mut matching_records = snapshot
        .records
        .iter()
        .filter(|record| record.session_id == selection.session_id);
    let Some(record) = matching_records.next() else {
        return Err(ExternalSessionResumeUnavailableReason::SelectionUnavailable);
    };
    if matching_records.next().is_some() {
        return Err(ExternalSessionResumeUnavailableReason::HistoryChanged);
    }
    let record_project_path = normalize_comparable_path(&record.canonical_project_path);
    let selection_project_path = normalize_comparable_path(selection.canonical_project_path);
    if record_project_path != selection_project_path {
        return Err(ExternalSessionResumeUnavailableReason::SelectionUnavailable);
    }
    if !is_valid_cli_session_id(tool_id, &record.session_id) {
        return Err(ExternalSessionResumeUnavailableReason::SelectionUnavailable);
    }
    Ok(PreflightResolvedSelection {
        provider,
        canonical_project_path: record.canonical_project_path.clone(),
        session_id: record.session_id.clone(),
        history_revision: snapshot.revision.clone(),
    })
}

fn validate_registered_project_selection(
    selected: &PreflightResolvedSelection,
    project: &PreflightProjectRegistration,
) -> Result<(), ExternalSessionResumeUnavailableReason> {
    let normalized_project_path = match project {
        PreflightProjectRegistration::Registered { normalized_path } => normalized_path,
        PreflightProjectRegistration::Unavailable => {
            return Err(ExternalSessionResumeUnavailableReason::ProjectUnavailable);
        }
    };
    if normalized_project_path.is_empty() {
        return Err(ExternalSessionResumeUnavailableReason::ProjectUnavailable);
    }
    let record_project_path = normalize_comparable_path(&selected.canonical_project_path);
    if record_project_path != normalized_project_path.as_str() {
        return Err(ExternalSessionResumeUnavailableReason::ProjectUnavailable);
    }
    Ok(())
}

fn evaluate_selected_external_session_resume_preflight(
    selected: &PreflightResolvedSelection,
    managed: &PreflightManagedSessionState,
    external: &ExternalSessionDiscovery,
) -> ExternalSessionResumePreflight {
    let tool_id = provider_tool_id(selected.provider);
    if managed
        .pending_cli_session_ids
        .iter()
        .any(|id| id.as_str() == selected.session_id.as_str())
        || managed.live.iter().any(|session| {
            session.provider == tool_id
                && live_session_conflicts(
                    tool_id,
                    session.cli_session_id.as_deref(),
                    selected.session_id.as_str(),
                )
        })
        || managed.unfinished_history.iter().any(|session| {
            session.provider == tool_id
                && super::equivalent_project_path(
                    &session.project_path,
                    &selected.canonical_project_path,
                )
                && unfinished_history_conflicts(
                    session.cli_session_id.as_deref(),
                    selected.session_id.as_str(),
                )
        })
    {
        return denied(ExternalSessionResumeUnavailableReason::AgentTermManaged);
    }

    if !external.available
        || external.unavailable_reason.is_some()
        || external.platform == DiscoveryPlatform::Unsupported
        || external
            .excluded_managed
            .iter()
            .any(|managed| !managed.identity_verified)
    {
        return denied(ExternalSessionResumeUnavailableReason::ExternalDiscoveryUnavailable);
    }

    let mut saw_unknown_identity = false;
    for session in &external.sessions {
        if session.source != SessionSource::ExternalAlive || session.tool_id != tool_id {
            continue;
        }
        match comparable_session_identifier(tool_id, session) {
            Some(identifier) if identifier == selected.session_id.as_str() => {
                return denied(ExternalSessionResumeUnavailableReason::ExternalAlive);
            }
            Some(_) => {}
            // Pending reservations lack provider metadata, and an external
            // process without a comparable session id cannot be ruled out even
            // when its cwd reports another project. Stay conservative.
            None => saw_unknown_identity = true,
        }
    }
    if saw_unknown_identity {
        return denied(ExternalSessionResumeUnavailableReason::UnknownExternalIdentity);
    }

    ExternalSessionResumePreflight {
        can_resume: true,
        unavailable_reason: None,
        provider: Some(selected.provider),
        canonical_project_path: Some(selected.canonical_project_path.clone()),
        session_id: Some(selected.session_id.clone()),
        history_revision: Some(selected.history_revision.clone()),
    }
}

fn live_session_conflicts(
    provider: &str,
    cli_session_id: Option<&str>,
    target_session_id: &str,
) -> bool {
    match cli_session_id {
        None => true,
        Some(id) => id == target_session_id || !is_valid_cli_session_id(provider, id),
    }
}

fn unfinished_history_conflicts(cli_session_id: Option<&str>, target_session_id: &str) -> bool {
    match cli_session_id {
        None => true,
        Some(id) => id == target_session_id,
    }
}

#[cfg(test)]
fn evaluate_external_session_resume_preflight(
    selection: &PreflightSelection<'_>,
    history: &ExternalSessionHistoryCollection,
    project: &PreflightProjectRegistration,
    managed: Option<&PreflightManagedSessionState>,
    external: &ExternalSessionDiscovery,
) -> ExternalSessionResumePreflight {
    run_external_session_resume_preflight_with_access(
        selection,
        history,
        |_| project.clone(),
        || managed.cloned(),
        || external.clone(),
    )
}

fn requested_provider(raw: &str) -> Option<ExternalSessionHistoryProvider> {
    match raw {
        "codex" => Some(ExternalSessionHistoryProvider::Codex),
        "claude" => Some(ExternalSessionHistoryProvider::Claude),
        _ => None,
    }
}

fn provider_tool_id(provider: ExternalSessionHistoryProvider) -> &'static str {
    match provider {
        ExternalSessionHistoryProvider::Codex => "codex",
        ExternalSessionHistoryProvider::Claude => "claude",
    }
}

fn comparable_session_identifier<'a>(
    provider: &str,
    session: &'a ExternalSession,
) -> Option<&'a str> {
    if session.session_identifier_unavailable_reason.is_some() {
        return None;
    }
    let identifier = session.session_identifier.as_ref()?;
    if identifier.kind != SessionIdentifierKind::SessionId {
        return None;
    }
    is_valid_cli_session_id(provider, &identifier.value).then_some(identifier.value.as_str())
}

fn denied(reason: ExternalSessionResumeUnavailableReason) -> ExternalSessionResumePreflight {
    ExternalSessionResumePreflight {
        can_resume: false,
        unavailable_reason: Some(reason),
        provider: None,
        canonical_project_path: None,
        session_id: None,
        history_revision: None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::SessionManager;
    use super::super::external_discovery::{
        DiscoveryUnavailableReason, SessionIdentifier, SessionIdentifierSource,
    };
    use super::super::external_session_history::{
        ExternalSessionHistoryRecord, ExternalSessionHistorySnapshot, ExternalSessionHistoryState,
        ExternalSessionHistoryUnavailableReason,
    };
    use super::*;

    const CODEX_ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const CODEX_ID_2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const CLAUDE_ID: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const HISTORY_REVISION: &str = "codex-revision-1";
    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    fn project_path() -> String {
        normalize_comparable_path("/work/agentterm-project")
    }

    fn other_project_path() -> String {
        normalize_comparable_path("/work/other-project")
    }

    fn history_record(
        provider: ExternalSessionHistoryProvider,
        canonical_project_path: &str,
        session_id: &str,
    ) -> ExternalSessionHistoryRecord {
        ExternalSessionHistoryRecord {
            provider,
            canonical_project_path: canonical_project_path.to_string(),
            session_id: session_id.to_string(),
            started_at_ms: None,
            updated_at_ms: None,
            history_state: ExternalSessionHistoryState::HistoricalMetadata,
        }
    }

    fn history_snapshot(
        provider: ExternalSessionHistoryProvider,
        available: bool,
        unavailable_reason: Option<ExternalSessionHistoryUnavailableReason>,
        revision: &str,
        records: Vec<ExternalSessionHistoryRecord>,
    ) -> ExternalSessionHistorySnapshot {
        ExternalSessionHistorySnapshot {
            provider,
            available,
            unavailable_reason,
            revision: revision.to_string(),
            history_state: ExternalSessionHistoryState::HistoricalMetadata,
            records,
        }
    }

    fn history_collection(
        provider: ExternalSessionHistoryProvider,
        records: Vec<ExternalSessionHistoryRecord>,
        revision: &str,
    ) -> ExternalSessionHistoryCollection {
        let other_provider = match provider {
            ExternalSessionHistoryProvider::Codex => ExternalSessionHistoryProvider::Claude,
            ExternalSessionHistoryProvider::Claude => ExternalSessionHistoryProvider::Codex,
        };
        ExternalSessionHistoryCollection {
            snapshots: vec![
                history_snapshot(provider, true, None, revision, records),
                history_snapshot(other_provider, true, None, "other-revision", Vec::new()),
            ],
        }
    }

    fn project_registered() -> PreflightProjectRegistration {
        PreflightProjectRegistration::Registered {
            normalized_path: project_path(),
        }
    }

    fn managed_empty() -> PreflightManagedSessionState {
        PreflightManagedSessionState::default()
    }

    fn temp_history_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "agentterm-preflight-{}-{}.jsonl",
            std::process::id(),
            NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn external_empty() -> ExternalSessionDiscovery {
        ExternalSessionDiscovery {
            captured_at_ms: 1,
            platform: DiscoveryPlatform::Linux,
            available: true,
            unavailable_reason: None,
            sessions: Vec::new(),
            excluded_managed: Vec::new(),
        }
    }

    fn external_session(
        tool_id: &str,
        cwd: Option<String>,
        session_identifier: Option<SessionIdentifier>,
        session_identifier_unavailable_reason: Option<DiscoveryUnavailableReason>,
    ) -> ExternalSession {
        let cwd_unavailable_reason = cwd
            .is_none()
            .then_some(DiscoveryUnavailableReason::CwdUnavailable);
        ExternalSession {
            pid: 4312,
            tool_id: tool_id.to_string(),
            executable: format!("{tool_id}.exe"),
            cwd,
            cwd_unavailable_reason,
            parent_pid: None,
            parent_started_at_ms: None,
            parent_relationship_verified: false,
            parent_unavailable_reason: Some(DiscoveryUnavailableReason::ParentNotObserved),
            terminal_window: None,
            terminal_session: None,
            terminal_unavailable_reason: Some(
                DiscoveryUnavailableReason::TerminalNotReliablyDiscoverable,
            ),
            started_at_ms: Some(1),
            started_at_unavailable_reason: None,
            session_identifier,
            session_identifier_unavailable_reason,
            source: SessionSource::ExternalAlive,
        }
    }

    fn session_identifier(value: &str) -> Option<SessionIdentifier> {
        Some(SessionIdentifier {
            kind: SessionIdentifierKind::SessionId,
            value: value.to_string(),
            source: SessionIdentifierSource::CommandLineExplicit,
        })
    }

    fn assert_denied(
        result: &ExternalSessionResumePreflight,
        reason: ExternalSessionResumeUnavailableReason,
    ) {
        assert!(!result.can_resume);
        assert_eq!(result.unavailable_reason, Some(reason));
        assert_eq!(result.provider, None);
        assert_eq!(result.canonical_project_path, None);
        assert_eq!(result.session_id, None);
        assert_eq!(result.history_revision, None);
    }

    #[test]
    fn history_record_alone_allows_both_providers_without_marking_alive() {
        let path = project_path();
        let managed = managed_empty();
        let external = external_empty();
        for (provider, provider_name, session_id) in [
            (ExternalSessionHistoryProvider::Codex, "codex", CODEX_ID),
            (ExternalSessionHistoryProvider::Claude, "claude", CLAUDE_ID),
        ] {
            let history = history_collection(
                provider,
                vec![history_record(provider, &path, session_id)],
                HISTORY_REVISION,
            );
            let selection = PreflightSelection {
                provider: provider_name,
                canonical_project_path: &path,
                session_id,
                expected_history_revision: HISTORY_REVISION,
            };
            let result = evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &external,
            );
            assert_eq!(
                result,
                ExternalSessionResumePreflight {
                    can_resume: true,
                    unavailable_reason: None,
                    provider: Some(provider),
                    canonical_project_path: Some(path.clone()),
                    session_id: Some(session_id.to_string()),
                    history_revision: Some(HISTORY_REVISION.to_string()),
                }
            );
        }
    }

    #[test]
    fn wrong_expected_revision_is_history_changed() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: "stale-revision",
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&managed_empty()),
            &external_empty(),
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::HistoryChanged,
        );
    }

    #[test]
    fn unavailable_provider_is_rejected() {
        let path = project_path();
        let history = ExternalSessionHistoryCollection {
            snapshots: vec![history_snapshot(
                ExternalSessionHistoryProvider::Codex,
                false,
                Some(ExternalSessionHistoryUnavailableReason::RootMissing),
                HISTORY_REVISION,
                Vec::new(),
            )],
        };
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&managed_empty()),
            &external_empty(),
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::ProviderUnavailable,
        );
    }

    #[test]
    fn missing_or_duplicate_selection_is_rejected() {
        let path = project_path();
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = managed_empty();
        let external = external_empty();
        let missing = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID_2,
            )],
            HISTORY_REVISION,
        );
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &missing,
            &project_registered(),
            Some(&managed),
            &external,
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::SelectionUnavailable,
        );

        let duplicate = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![
                history_record(ExternalSessionHistoryProvider::Codex, &path, CODEX_ID),
                history_record(ExternalSessionHistoryProvider::Codex, &path, CODEX_ID),
            ],
            HISTORY_REVISION,
        );
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &duplicate,
            &project_registered(),
            Some(&managed),
            &external,
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::HistoryChanged,
        );
    }

    #[test]
    fn equivalent_project_path_selection_is_accepted() {
        let record_path = project_path();
        let equivalent_path = format!("{record_path}{}", std::path::MAIN_SEPARATOR);
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &record_path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selected = validate_external_session_resume_selection(
            &PreflightSelection {
                provider: "codex",
                canonical_project_path: &equivalent_path,
                session_id: CODEX_ID,
                expected_history_revision: HISTORY_REVISION,
            },
            &history,
        )
        .expect("equivalent project path should match the history record");
        assert_eq!(selected.canonical_project_path, record_path);

        let other_path = other_project_path();
        assert_eq!(
            validate_external_session_resume_selection(
                &PreflightSelection {
                    provider: "codex",
                    canonical_project_path: &other_path,
                    session_id: CODEX_ID,
                    expected_history_revision: HISTORY_REVISION,
                },
                &history,
            ),
            Err(ExternalSessionResumeUnavailableReason::SelectionUnavailable)
        );

        #[cfg(windows)]
        {
            let record_path = r"C:\work\agentterm-project";
            let verbatim_path = r"\\?\C:\work\agentterm-project";
            let history = history_collection(
                ExternalSessionHistoryProvider::Codex,
                vec![history_record(
                    ExternalSessionHistoryProvider::Codex,
                    record_path,
                    CODEX_ID,
                )],
                HISTORY_REVISION,
            );
            let selected = validate_external_session_resume_selection(
                &PreflightSelection {
                    provider: "codex",
                    canonical_project_path: verbatim_path,
                    session_id: CODEX_ID,
                    expected_history_revision: HISTORY_REVISION,
                },
                &history,
            )
            .expect("verbatim Windows project path should match the history record");
            assert_eq!(selected.canonical_project_path, record_path);
        }
    }

    #[test]
    fn unregistered_or_changed_project_is_rejected() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = managed_empty();
        let external = external_empty();
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &PreflightProjectRegistration::Unavailable,
            Some(&managed),
            &external,
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::ProjectUnavailable,
        );
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &PreflightProjectRegistration::Registered {
                normalized_path: other_project_path(),
            },
            Some(&managed),
            &external,
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::ProjectUnavailable,
        );
    }

    #[test]
    fn exact_managed_live_pending_and_unfinished_record_conflict() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let external = external_empty();
        let live = PreflightManagedSessionState {
            live: vec![PreflightLiveSession {
                provider: "codex".to_string(),
                project_path: path.clone(),
                cli_session_id: Some(CODEX_ID.to_string()),
            }],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&live),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );

        let pending = PreflightManagedSessionState {
            pending_cli_session_ids: vec![CODEX_ID.to_string()],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&pending),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );

        let unfinished = PreflightManagedSessionState {
            unfinished_history: vec![PreflightUnfinishedSession {
                provider: "codex".to_string(),
                project_path: path.clone(),
                cli_session_id: Some(CODEX_ID.to_string()),
            }],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&unfinished),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );
    }

    #[test]
    fn managed_live_matches_only_exact_provider_and_session() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = PreflightManagedSessionState {
            live: vec![
                PreflightLiveSession {
                    provider: "codex".to_string(),
                    project_path: path.clone(),
                    cli_session_id: Some(CODEX_ID_2.to_string()),
                },
                PreflightLiveSession {
                    provider: "claude".to_string(),
                    project_path: path.clone(),
                    cli_session_id: Some(CODEX_ID.to_string()),
                },
            ],
            ..Default::default()
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&managed),
            &external_empty(),
        );
        assert!(result.can_resume);
    }

    #[test]
    fn missing_cli_session_id_on_managed_session_fails_closed() {
        let path = project_path();
        let other_path = other_project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let external = external_empty();

        let live_missing = PreflightManagedSessionState {
            live: vec![PreflightLiveSession {
                provider: "codex".to_string(),
                project_path: other_path.clone(),
                cli_session_id: None,
            }],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&live_missing),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );

        let live_invalid_id = PreflightManagedSessionState {
            live: vec![PreflightLiveSession {
                provider: "codex".to_string(),
                project_path: path.clone(),
                cli_session_id: Some("invalid session id".to_string()),
            }],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&live_invalid_id),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );

        let unfinished_missing = PreflightManagedSessionState {
            unfinished_history: vec![PreflightUnfinishedSession {
                provider: "codex".to_string(),
                project_path: path.clone(),
                cli_session_id: None,
            }],
            ..Default::default()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&unfinished_missing),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::AgentTermManaged,
        );

        let unfinished_other_project = PreflightManagedSessionState {
            unfinished_history: vec![PreflightUnfinishedSession {
                provider: "codex".to_string(),
                project_path: other_path,
                cli_session_id: None,
            }],
            ..Default::default()
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&unfinished_other_project),
            &external,
        );
        assert!(result.can_resume);
    }

    #[test]
    fn external_exact_conflict_and_verified_different_session() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = managed_empty();

        let exact = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(path.clone()),
                session_identifier(CODEX_ID),
                None,
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &exact,
            ),
            ExternalSessionResumeUnavailableReason::ExternalAlive,
        );

        let different = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(path.clone()),
                session_identifier(CODEX_ID_2),
                None,
            )],
            ..external_empty()
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&managed),
            &different,
        );
        assert!(result.can_resume);
    }

    #[test]
    fn unknown_external_identity_fails_closed() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = managed_empty();

        let same_project = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(path.clone()),
                None,
                Some(DiscoveryUnavailableReason::NoExplicitSessionIdentifier),
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &same_project,
            ),
            ExternalSessionResumeUnavailableReason::UnknownExternalIdentity,
        );

        let unknown_cwd = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                None,
                None,
                Some(DiscoveryUnavailableReason::InvalidSessionIdentifier),
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &unknown_cwd,
            ),
            ExternalSessionResumeUnavailableReason::UnknownExternalIdentity,
        );

        let conflicting_identifier = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(path.clone()),
                None,
                Some(DiscoveryUnavailableReason::ConflictingSessionIdentifiers),
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &conflicting_identifier,
            ),
            ExternalSessionResumeUnavailableReason::UnknownExternalIdentity,
        );

        let rollout_identifier = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(path.clone()),
                Some(SessionIdentifier {
                    kind: SessionIdentifierKind::RolloutId,
                    value: CODEX_ID.to_string(),
                    source: SessionIdentifierSource::CommandLineExplicit,
                }),
                None,
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed),
                &rollout_identifier,
            ),
            ExternalSessionResumeUnavailableReason::UnknownExternalIdentity,
        );
    }

    #[test]
    fn different_project_unknown_identity_is_conservatively_rejected() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let external = ExternalSessionDiscovery {
            sessions: vec![external_session(
                "codex",
                Some(other_project_path()),
                None,
                Some(DiscoveryUnavailableReason::NoExplicitSessionIdentifier),
            )],
            ..external_empty()
        };
        assert_denied(
            &evaluate_external_session_resume_preflight(
                &selection,
                &history,
                &project_registered(),
                Some(&managed_empty()),
                &external,
            ),
            ExternalSessionResumeUnavailableReason::UnknownExternalIdentity,
        );
    }

    #[test]
    fn cross_provider_external_and_managed_sessions_do_not_conflict() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = PreflightManagedSessionState {
            live: vec![PreflightLiveSession {
                provider: "claude".to_string(),
                project_path: path.clone(),
                cli_session_id: Some(CODEX_ID.to_string()),
            }],
            unfinished_history: vec![PreflightUnfinishedSession {
                provider: "claude".to_string(),
                project_path: path.clone(),
                cli_session_id: Some(CODEX_ID.to_string()),
            }],
            ..Default::default()
        };
        let external = ExternalSessionDiscovery {
            sessions: vec![
                external_session(
                    "claude",
                    Some(path.clone()),
                    session_identifier(CODEX_ID),
                    None,
                ),
                external_session(
                    "claude",
                    None,
                    None,
                    Some(DiscoveryUnavailableReason::NoExplicitSessionIdentifier),
                ),
            ],
            ..external_empty()
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project_registered(),
            Some(&managed),
            &external,
        );
        assert!(result.can_resume);
    }

    #[test]
    fn external_discovery_unavailable_is_rejected() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let managed = managed_empty();
        for reason in [
            DiscoveryUnavailableReason::PlatformUnsupported,
            DiscoveryUnavailableReason::ManagedIdentityUnavailable,
        ] {
            let external = ExternalSessionDiscovery {
                available: false,
                unavailable_reason: Some(reason),
                ..external_empty()
            };
            assert_denied(
                &evaluate_external_session_resume_preflight(
                    &selection,
                    &history,
                    &project_registered(),
                    Some(&managed),
                    &external,
                ),
                ExternalSessionResumeUnavailableReason::ExternalDiscoveryUnavailable,
            );
        }
    }

    #[test]
    fn invalid_selection_does_not_touch_project_or_external_access() {
        let path = project_path();
        let other_path = other_project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );

        for (provider, project, session_id, revision, expected_reason) in [
            (
                "invalid",
                path.as_str(),
                CODEX_ID,
                HISTORY_REVISION,
                ExternalSessionResumeUnavailableReason::SelectionUnavailable,
            ),
            (
                "codex",
                path.as_str(),
                CODEX_ID,
                "stale",
                ExternalSessionResumeUnavailableReason::HistoryChanged,
            ),
            (
                "codex",
                path.as_str(),
                CODEX_ID_2,
                HISTORY_REVISION,
                ExternalSessionResumeUnavailableReason::SelectionUnavailable,
            ),
            (
                "codex",
                other_path.as_str(),
                CODEX_ID,
                HISTORY_REVISION,
                ExternalSessionResumeUnavailableReason::SelectionUnavailable,
            ),
        ] {
            let project_calls = Cell::new(0_usize);
            let managed_calls = Cell::new(0_usize);
            let external_calls = Cell::new(0_usize);
            let selection = PreflightSelection {
                provider,
                canonical_project_path: project,
                session_id,
                expected_history_revision: revision,
            };
            let result = run_external_session_resume_preflight_with_access(
                &selection,
                &history,
                |_| {
                    project_calls.set(project_calls.get() + 1);
                    project_registered()
                },
                || {
                    managed_calls.set(managed_calls.get() + 1);
                    Some(managed_empty())
                },
                || {
                    external_calls.set(external_calls.get() + 1);
                    external_empty()
                },
            );
            assert_eq!(result.unavailable_reason, Some(expected_reason));
            assert_eq!(project_calls.get(), 0);
            assert_eq!(managed_calls.get(), 0);
            assert_eq!(external_calls.get(), 0);
        }

        let project_calls = Cell::new(0_usize);
        let managed_calls = Cell::new(0_usize);
        let external_calls = Cell::new(0_usize);
        let selected_project_path = RefCell::new(None::<String>);
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let result = run_external_session_resume_preflight_with_access(
            &selection,
            &history,
            |project| {
                project_calls.set(project_calls.get() + 1);
                selected_project_path
                    .borrow_mut()
                    .replace(project.to_string());
                project_registered()
            },
            || {
                managed_calls.set(managed_calls.get() + 1);
                Some(managed_empty())
            },
            || {
                external_calls.set(external_calls.get() + 1);
                external_empty()
            },
        );
        assert!(result.can_resume);
        assert_eq!(project_calls.get(), 1);
        assert_eq!(managed_calls.get(), 1);
        assert_eq!(external_calls.get(), 1);
        assert_eq!(
            selected_project_path.into_inner().as_deref(),
            Some(path.as_str())
        );
    }

    #[test]
    fn pending_cli_session_id_requires_an_existing_id() {
        let manager = SessionManager::default();
        let history_path = temp_history_path();
        manager.configure_history(history_path.clone()).unwrap();
        {
            let mut starting = manager.starting.lock().unwrap();
            starting.insert("agentterm-none".to_string(), None);
            starting.insert("agentterm-codex".to_string(), Some(CODEX_ID.to_string()));
        }
        let snapshot = manager.preflight_managed_sessions().unwrap();
        assert_eq!(snapshot.pending_cli_session_ids, vec![CODEX_ID.to_string()]);
        assert!(snapshot.live.is_empty());
        assert!(snapshot.unfinished_history.is_empty());
        assert!(!history_path.exists());
    }

    #[test]
    fn failure_does_not_echo_untrusted_inputs() {
        let path = "UNTRUSTED_PATH_SENTINEL";
        let session_id = "UNTRUSTED_SESSION_SENTINEL";
        let revision = "UNTRUSTED_REVISION_SENTINEL";
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                path,
                CODEX_ID,
            )],
            revision,
        );
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: path,
            session_id,
            expected_history_revision: revision,
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &PreflightProjectRegistration::Registered {
                normalized_path: path.to_string(),
            },
            Some(&managed_empty()),
            &external_empty(),
        );
        assert_denied(
            &result,
            ExternalSessionResumeUnavailableReason::SelectionUnavailable,
        );
        let serialized = serde_json::to_string(&result).unwrap();
        for sentinel in [path, session_id, revision] {
            assert!(!serialized.contains(sentinel));
        }
    }

    #[test]
    fn preflight_does_not_mutate_inputs_or_session_manager_state() {
        let path = project_path();
        let history = history_collection(
            ExternalSessionHistoryProvider::Codex,
            vec![history_record(
                ExternalSessionHistoryProvider::Codex,
                &path,
                CODEX_ID,
            )],
            HISTORY_REVISION,
        );
        let project = project_registered();
        let managed = managed_empty();
        let external = external_empty();
        let history_before = history.clone();
        let project_before = project.clone();
        let managed_before = managed.clone();
        let external_before = external.clone();
        let selection = PreflightSelection {
            provider: "codex",
            canonical_project_path: &path,
            session_id: CODEX_ID,
            expected_history_revision: HISTORY_REVISION,
        };
        let result = evaluate_external_session_resume_preflight(
            &selection,
            &history,
            &project,
            Some(&managed),
            &external,
        );
        assert!(result.can_resume);
        assert_eq!(history, history_before);
        assert_eq!(project, project_before);
        assert_eq!(managed, managed_before);
        assert_eq!(external, external_before);

        let manager = SessionManager::default();
        let history_path = temp_history_path();
        manager.configure_history(history_path.clone()).unwrap();
        let snapshot = manager.preflight_managed_sessions().unwrap();
        assert!(snapshot.live.is_empty());
        assert!(snapshot.pending_cli_session_ids.is_empty());
        assert!(snapshot.unfinished_history.is_empty());
        assert!(!history_path.exists());
        assert!(manager.starting.lock().unwrap().is_empty());
        assert!(manager.list_live().unwrap().is_empty());
    }
}
