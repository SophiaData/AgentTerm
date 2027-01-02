use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use self::ExternalSessionHistoryUnavailableReason::{
    Conflict, InvalidMetadata, LimitExceeded, LinkOrReparse, ProjectPathUnsupported,
    ProjectRegistryUnavailable, RootInvalid, RootMissing, RootUnreadable,
};
use super::cli_history::{
    CliSessionStores, encode_claude_project_dir, normalize_comparable_path, parse_rfc3339_ms,
};
use crate::projects::ProjectStore;
use crate::session_history::is_valid_uuid;

const MIN_SESSION_ID_BYTES: usize = 8;
const MAX_SESSION_ID_BYTES: usize = 128;
const MAX_PATH_BYTES: usize = 1024;
const MAX_RECURSION_DEPTH: usize = 4;
const MAX_FILES: usize = 256;
// Real Codex CLI session_meta may embed large fixed instruction metadata in
// the first line; keep this bounded at 256 KiB and never read a second line.
const MAX_FIRST_LINE_BYTES: usize = 256 * 1024;
const MAX_CANDIDATES: usize = 128;
const MAX_CLAUDE_PROJECT_DIR_BYTES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalSessionHistoryProvider {
    Codex,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalSessionHistoryState {
    HistoricalMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalSessionHistoryUnavailableReason {
    RootMissing,
    RootUnreadable,
    RootInvalid,
    ProjectRegistryUnavailable,
    ProjectPathUnsupported,
    InvalidMetadata,
    LimitExceeded,
    LinkOrReparse,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalSessionHistoryRecord {
    pub provider: ExternalSessionHistoryProvider,
    pub canonical_project_path: String,
    pub session_id: String,
    pub started_at_ms: Option<u64>,
    pub updated_at_ms: Option<u64>,
    pub history_state: ExternalSessionHistoryState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalSessionHistorySnapshot {
    pub provider: ExternalSessionHistoryProvider,
    pub available: bool,
    pub unavailable_reason: Option<ExternalSessionHistoryUnavailableReason>,
    pub revision: String,
    pub history_state: ExternalSessionHistoryState,
    pub records: Vec<ExternalSessionHistoryRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalSessionHistoryCollection {
    pub snapshots: Vec<ExternalSessionHistorySnapshot>,
}

#[derive(Debug, Clone, Copy)]
struct HistoryLimits {
    max_depth: usize,
    max_files: usize,
    max_first_line_bytes: usize,
    max_path_bytes: usize,
    max_candidates: usize,
}

#[derive(Clone, Copy)]
struct HistoryAccess<'a> {
    read_dir: &'a dyn Fn(&Path) -> io::Result<fs::ReadDir>,
    open_read_no_follow: &'a dyn Fn(&Path) -> io::Result<File>,
}

#[derive(Clone, Copy)]
struct ClaudeHistoryAccess<'a> {
    read_dir: &'a dyn Fn(&Path) -> io::Result<fs::ReadDir>,
}

const DEFAULT_LIMITS: HistoryLimits = HistoryLimits {
    max_depth: MAX_RECURSION_DEPTH,
    max_files: MAX_FILES,
    max_first_line_bytes: MAX_FIRST_LINE_BYTES,
    max_path_bytes: MAX_PATH_BYTES,
    max_candidates: MAX_CANDIDATES,
};

/// Parses a Codex `session_meta` first line already read into memory.
/// `payload.timestamp` must be an RFC3339 string accepted by the existing parser.
pub(crate) fn parse_codex_session_meta_first_line(
    line: &str,
    max_bytes: usize,
) -> Result<(String, String, u64), ExternalSessionHistoryUnavailableReason> {
    if line.is_empty() {
        return Err(InvalidMetadata);
    }
    if line.len() > max_bytes {
        return Err(LimitExceeded);
    }
    if line.chars().any(char::is_control) {
        return Err(InvalidMetadata);
    }

    let value: Value = serde_json::from_str(line).map_err(|_| InvalidMetadata)?;
    let object = value.as_object().ok_or(InvalidMetadata)?;
    if object.get("type").and_then(Value::as_str) != Some("session_meta") {
        return Err(InvalidMetadata);
    }
    let payload = object
        .get("payload")
        .and_then(Value::as_object)
        .ok_or(InvalidMetadata)?;
    let session_id = payload
        .get("id")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;
    let project_path = payload
        .get("cwd")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;
    let timestamp = payload
        .get("timestamp")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;

    validate_session_id(session_id)?;
    validate_project_path(project_path)?;
    let started_at_ms = parse_rfc3339_ms(timestamp).ok_or(InvalidMetadata)?;
    Ok((
        session_id.to_string(),
        project_path.to_string(),
        started_at_ms,
    ))
}

// Conservative temporary rule; re-check the CLI session ID contract before wiring.
fn validate_session_id(value: &str) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    if !(MIN_SESSION_ID_BYTES..=MAX_SESSION_ID_BYTES).contains(&value.len()) {
        return Err(InvalidMetadata);
    }
    let valid = value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'));
    if !valid {
        return Err(InvalidMetadata);
    }
    Ok(())
}

fn validate_project_path(value: &str) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    if value.is_empty() || value.chars().any(char::is_control) || !Path::new(value).is_absolute() {
        return Err(InvalidMetadata);
    }
    if value.len() > MAX_PATH_BYTES {
        return Err(LimitExceeded);
    }
    Ok(())
}

pub(crate) fn discover_codex_session_history(
    codex_sessions_dir: &Path,
    registered_project_paths: &[PathBuf],
) -> ExternalSessionHistorySnapshot {
    discover_codex_session_history_with_limits(
        codex_sessions_dir,
        registered_project_paths,
        DEFAULT_LIMITS,
    )
}

pub(crate) fn list_external_session_history(
    projects: &ProjectStore,
) -> ExternalSessionHistoryCollection {
    let stores = CliSessionStores::from_env();
    build_external_session_history(projects, &stores, ProjectStore::list)
}

fn build_external_session_history(
    project_store: &ProjectStore,
    stores: &CliSessionStores,
    list_projects: impl FnOnce(&ProjectStore) -> Result<Vec<crate::projects::Project>, String>,
) -> ExternalSessionHistoryCollection {
    let needs_registry =
        stores.codex_sessions_dir.is_some() || stores.claude_projects_dir.is_some();
    let registry_paths: Option<Result<Vec<PathBuf>, String>> = if needs_registry {
        let registered = list_projects(project_store);
        Some(registered.map(|projects| {
            projects
                .into_iter()
                .map(|project| PathBuf::from(project.path))
                .collect()
        }))
    } else {
        None
    };
    let codex_snapshot = match stores.codex_sessions_dir.as_deref() {
        None => unavailable_snapshot(ExternalSessionHistoryProvider::Codex, RootMissing),
        Some(root) => match registry_paths.as_ref() {
            Some(Ok(paths)) => discover_codex_session_history(root, paths),
            Some(Err(_)) => unavailable_snapshot(
                ExternalSessionHistoryProvider::Codex,
                ProjectRegistryUnavailable,
            ),
            None => unreachable!("a present Codex root always requests registered projects"),
        },
    };
    let claude_snapshot = match stores.claude_projects_dir.as_deref() {
        None => unavailable_snapshot(ExternalSessionHistoryProvider::Claude, RootMissing),
        Some(root) => match registry_paths.as_ref() {
            Some(Ok(paths)) => discover_claude_session_history(root, paths),
            Some(Err(_)) => unavailable_snapshot(
                ExternalSessionHistoryProvider::Claude,
                ProjectRegistryUnavailable,
            ),
            None => unreachable!("a present Claude root always requests registered projects"),
        },
    };
    ExternalSessionHistoryCollection {
        snapshots: vec![codex_snapshot, claude_snapshot],
    }
}

fn unavailable_snapshot(
    provider: ExternalSessionHistoryProvider,
    reason: ExternalSessionHistoryUnavailableReason,
) -> ExternalSessionHistorySnapshot {
    let revision = revision_for(provider, false, Some(reason), None, &[], &[]);
    ExternalSessionHistorySnapshot {
        provider,
        available: false,
        unavailable_reason: Some(reason),
        revision,
        history_state: ExternalSessionHistoryState::HistoricalMetadata,
        records: Vec::new(),
    }
}

pub(crate) fn discover_claude_session_history(
    claude_projects_dir: &Path,
    registered_project_paths: &[PathBuf],
) -> ExternalSessionHistorySnapshot {
    discover_claude_session_history_with_limits(
        claude_projects_dir,
        registered_project_paths,
        DEFAULT_LIMITS,
    )
}

fn discover_claude_session_history_with_limits(
    claude_projects_dir: &Path,
    registered_project_paths: &[PathBuf],
    limits: HistoryLimits,
) -> ExternalSessionHistorySnapshot {
    let access = claude_history_access();
    discover_claude_session_history_with_limits_and_access(
        claude_projects_dir,
        registered_project_paths,
        limits,
        &access,
    )
}

fn discover_claude_session_history_with_limits_and_access(
    claude_projects_dir: &Path,
    registered_project_paths: &[PathBuf],
    limits: HistoryLimits,
    access: &ClaudeHistoryAccess<'_>,
) -> ExternalSessionHistorySnapshot {
    let result = (|| -> Result<_, ExternalSessionHistoryUnavailableReason> {
        let root = validate_sessions_root(claude_projects_dir, &limits)?;
        let projects = build_registered_projects(registered_project_paths, &limits)?;
        let mappings = build_claude_project_mappings(projects)?;
        let collected = collect_claude_history(&root, &mappings, &limits, access)?;
        Ok((collected, mappings))
    })();
    finalize_claude_snapshot(result)
}

fn discover_codex_session_history_with_limits(
    codex_sessions_dir: &Path,
    registered_project_paths: &[PathBuf],
    limits: HistoryLimits,
) -> ExternalSessionHistorySnapshot {
    let access = history_access();
    discover_codex_session_history_with_limits_and_access(
        codex_sessions_dir,
        registered_project_paths,
        limits,
        &access,
    )
}

fn discover_codex_session_history_with_limits_and_access(
    codex_sessions_dir: &Path,
    registered_project_paths: &[PathBuf],
    limits: HistoryLimits,
    access: &HistoryAccess<'_>,
) -> ExternalSessionHistorySnapshot {
    let result = (|| -> Result<_, ExternalSessionHistoryUnavailableReason> {
        let root = validate_sessions_root(codex_sessions_dir, &limits)?;
        let registered_projects = build_registered_projects(registered_project_paths, &limits)?;
        let registered_projects = codex_registered_project_map(registered_projects);
        let candidates = collect_rollout_candidates(&root, &limits, access)?;
        collect_records(&candidates, &registered_projects, &limits, access)
    })();
    finalize_snapshot(result)
}

fn read_directory(path: &Path) -> io::Result<fs::ReadDir> {
    fs::read_dir(path)
}

fn validate_sessions_root(
    root: &Path,
    limits: &HistoryLimits,
) -> Result<PathBuf, ExternalSessionHistoryUnavailableReason> {
    validate_path_text(root, limits).map_err(|reason| match reason {
        LimitExceeded => LimitExceeded,
        _ => RootInvalid,
    })?;
    if !root.is_absolute() || has_relative_components(root) {
        return Err(RootInvalid);
    }
    let metadata = fs::symlink_metadata(root).map_err(|error| map_root_access_error(&error))?;
    if is_symlink_or_reparse(&metadata) {
        return Err(LinkOrReparse);
    }
    if !metadata.is_dir() {
        return Err(RootInvalid);
    }
    let canonical = fs::canonicalize(root).map_err(|error| map_root_access_error(&error))?;
    validate_path_text(&canonical, limits).map_err(|reason| match reason {
        LimitExceeded => LimitExceeded,
        _ => RootInvalid,
    })?;
    let canonical_metadata =
        fs::symlink_metadata(&canonical).map_err(|error| map_root_access_error(&error))?;
    if is_symlink_or_reparse(&canonical_metadata) {
        return Err(LinkOrReparse);
    }
    if !canonical_metadata.is_dir() {
        return Err(RootInvalid);
    }
    Ok(canonical)
}

struct RegisteredProject {
    canonical_path: String,
    normalized_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeProjectMapping {
    encoded_project_dir: String,
    canonical_project_path: String,
}

fn build_registered_projects(
    registered_project_paths: &[PathBuf],
    limits: &HistoryLimits,
) -> Result<Vec<RegisteredProject>, ExternalSessionHistoryUnavailableReason> {
    let mut projects = Vec::with_capacity(registered_project_paths.len());
    let mut seen = BTreeSet::new();
    for path in registered_project_paths {
        validate_path_text(path, limits)?;
        if !path.is_absolute() || has_relative_components(path) {
            return Err(InvalidMetadata);
        }
        let metadata = fs::symlink_metadata(path).map_err(|_| InvalidMetadata)?;
        if is_symlink_or_reparse(&metadata) {
            return Err(LinkOrReparse);
        }
        if !metadata.is_dir() {
            return Err(InvalidMetadata);
        }
        let canonical = fs::canonicalize(path).map_err(|_| InvalidMetadata)?;
        validate_path_text(&canonical, limits)?;
        let Some(text) = canonical.to_str() else {
            return Err(InvalidMetadata);
        };
        let normalized = normalize_comparable_path(text);
        validate_normalized_project_path(&normalized, limits)?;
        if !seen.insert(normalized.clone()) {
            return Err(Conflict);
        }
        projects.push(RegisteredProject {
            canonical_path: text.to_string(),
            normalized_path: normalized,
        });
    }
    Ok(projects)
}

fn codex_registered_project_map(projects: Vec<RegisteredProject>) -> BTreeMap<String, String> {
    projects
        .into_iter()
        .map(|project| {
            let normalized = project.normalized_path;
            (normalized.clone(), normalized)
        })
        .collect()
}

fn build_claude_project_mappings(
    mut projects: Vec<RegisteredProject>,
) -> Result<Vec<ClaudeProjectMapping>, ExternalSessionHistoryUnavailableReason> {
    projects.sort_by(|left, right| {
        left.normalized_path
            .cmp(&right.normalized_path)
            .then_with(|| left.canonical_path.cmp(&right.canonical_path))
    });
    let mut mappings = BTreeMap::new();
    for project in projects {
        let encoded_project_dir = encode_claude_project_dir(&project.canonical_path);
        if encoded_project_dir.is_empty()
            || encoded_project_dir.len() > MAX_CLAUDE_PROJECT_DIR_BYTES
        {
            return Err(ProjectPathUnsupported);
        }
        let collision_key = if cfg!(windows) {
            encoded_project_dir.to_ascii_lowercase()
        } else {
            encoded_project_dir.clone()
        };
        let mapping = ClaudeProjectMapping {
            encoded_project_dir,
            canonical_project_path: project.normalized_path,
        };
        if mappings.insert(collision_key, mapping).is_some() {
            return Err(Conflict);
        }
    }
    let mut mappings = mappings.into_values().collect::<Vec<_>>();
    mappings.sort_by(|left, right| {
        left.canonical_project_path
            .cmp(&right.canonical_project_path)
            .then_with(|| left.encoded_project_dir.cmp(&right.encoded_project_dir))
    });
    Ok(mappings)
}

fn collect_claude_history(
    root: &Path,
    mappings: &[ClaudeProjectMapping],
    limits: &HistoryLimits,
    access: &ClaudeHistoryAccess<'_>,
) -> Result<CollectedClaudeHistory, ExternalSessionHistoryUnavailableReason> {
    let mut files_seen = 0_usize;
    let mut seen_session_ids = BTreeSet::new();
    let mut records = Vec::new();
    let mut revision_entries = Vec::new();
    for mapping in mappings {
        let project_dir = root.join(&mapping.encoded_project_dir);
        validate_contained_path(root, &project_dir, limits)?;
        let project_metadata = match fs::symlink_metadata(&project_dir) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err(RootUnreadable),
        };
        if is_symlink_or_reparse(&project_metadata) {
            return Err(LinkOrReparse);
        }
        if !project_metadata.is_dir() {
            return Err(RootInvalid);
        }
        let read_dir = (access.read_dir)(&project_dir).map_err(|_| RootUnreadable)?;
        let mut entries = Vec::new();
        for entry in read_dir {
            entries.push(entry.map_err(|_| RootUnreadable)?);
        }
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            validate_contained_path(root, &path, limits)?;
            let metadata = fs::symlink_metadata(&path).map_err(|_| RootUnreadable)?;
            if is_symlink_or_reparse(&metadata) {
                return Err(LinkOrReparse);
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return Err(InvalidMetadata);
            };
            if metadata.is_dir() {
                if !is_valid_uuid(name) {
                    return Err(InvalidMetadata);
                }
                continue;
            }
            if !metadata.is_file() {
                return Err(InvalidMetadata);
            }
            files_seen = files_seen.saturating_add(1);
            if files_seen > limits.max_files {
                return Err(LimitExceeded);
            }
            let Some(session_id) = claude_jsonl_session_id(name)? else {
                continue;
            };
            if metadata.len() == 0 {
                continue;
            }
            if revision_entries.len() >= limits.max_candidates {
                return Err(LimitExceeded);
            }
            if !seen_session_ids.insert(session_id.to_ascii_lowercase()) {
                return Err(Conflict);
            }
            let canonical_project_path = mapping.canonical_project_path.clone();
            revision_entries.push(RevisionEntry {
                session_id: session_id.to_string(),
                normalized_cwd: canonical_project_path.clone(),
                started_at_ms: None,
            });
            records.push(ExternalSessionHistoryRecord {
                provider: ExternalSessionHistoryProvider::Claude,
                canonical_project_path,
                session_id: session_id.to_string(),
                started_at_ms: None,
                updated_at_ms: None,
                history_state: ExternalSessionHistoryState::HistoricalMetadata,
            });
        }
    }
    records.sort_by(|left, right| {
        left.canonical_project_path
            .cmp(&right.canonical_project_path)
            .then_with(|| left.session_id.cmp(&right.session_id))
    });
    revision_entries.sort_by(|left, right| {
        left.session_id
            .cmp(&right.session_id)
            .then_with(|| left.normalized_cwd.cmp(&right.normalized_cwd))
            .then_with(|| left.started_at_ms.cmp(&right.started_at_ms))
    });
    Ok(CollectedClaudeHistory {
        records,
        revision_entries,
    })
}

fn claude_jsonl_session_id(
    name: &str,
) -> Result<Option<&str>, ExternalSessionHistoryUnavailableReason> {
    let Some(suffix) = name.get(name.len().saturating_sub(6)..) else {
        return Ok(None);
    };
    if !suffix.eq_ignore_ascii_case(".jsonl") {
        return Ok(None);
    }
    let Some(session_id) = name.strip_suffix(".jsonl") else {
        return Err(InvalidMetadata);
    };
    if !is_valid_uuid(session_id) {
        return Err(InvalidMetadata);
    }
    Ok(Some(session_id))
}

fn collect_rollout_candidates(
    root: &Path,
    limits: &HistoryLimits,
    access: &HistoryAccess<'_>,
) -> Result<Vec<PathBuf>, ExternalSessionHistoryUnavailableReason> {
    let mut queue = VecDeque::from([(root.to_path_buf(), 0_usize)]);
    let mut files_seen = 0_usize;
    let mut candidates = Vec::new();
    while let Some((directory, depth)) = queue.pop_front() {
        let is_root = directory == root;
        let read_dir = (access.read_dir)(&directory).map_err(|error| {
            if is_root {
                map_root_access_error(&error)
            } else {
                RootUnreadable
            }
        })?;
        let mut entries = Vec::new();
        for entry in read_dir {
            entries.push(entry.map_err(|error| {
                if is_root {
                    map_root_access_error(&error)
                } else {
                    RootUnreadable
                }
            })?);
        }
        entries.sort_by_key(|left| left.file_name());
        for entry in entries {
            let path = entry.path();
            validate_contained_path(root, &path, limits)?;
            let metadata = fs::symlink_metadata(&path).map_err(|_| RootUnreadable)?;
            if is_symlink_or_reparse(&metadata) {
                return Err(LinkOrReparse);
            }
            if metadata.is_dir() {
                if depth >= limits.max_depth {
                    return Err(LimitExceeded);
                }
                queue.push_back((path, depth + 1));
            } else if metadata.is_file() {
                files_seen = files_seen.saturating_add(1);
                if files_seen > limits.max_files {
                    return Err(LimitExceeded);
                }
                if is_rollout_file(&path)? {
                    if candidates.len() >= limits.max_candidates {
                        return Err(LimitExceeded);
                    }
                    candidates.push(path);
                }
            } else {
                return Err(InvalidMetadata);
            }
        }
    }
    candidates.sort();
    Ok(candidates)
}

fn collect_records(
    candidates: &[PathBuf],
    registered_projects: &BTreeMap<String, String>,
    limits: &HistoryLimits,
    access: &HistoryAccess<'_>,
) -> Result<CollectedHistory, ExternalSessionHistoryUnavailableReason> {
    let mut seen_session_ids = BTreeSet::new();
    let mut records = Vec::with_capacity(candidates.len());
    let mut revision_entries = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let first_line = read_first_line_bounded(candidate, limits, access)?;
        let text = std::str::from_utf8(&first_line).map_err(|_| InvalidMetadata)?;
        let (session_id, cwd, started_at_ms) =
            parse_codex_session_meta_first_line(text, limits.max_first_line_bytes)?;
        if !seen_session_ids.insert(session_id.clone()) {
            return Err(Conflict);
        }
        let (normalized_cwd, recorded_project) =
            resolve_registered_project(&cwd, registered_projects, limits)?;
        revision_entries.push(RevisionEntry {
            session_id: session_id.clone(),
            normalized_cwd,
            started_at_ms: Some(started_at_ms),
        });
        let Some(canonical_project_path) = recorded_project else {
            continue;
        };
        records.push(ExternalSessionHistoryRecord {
            provider: ExternalSessionHistoryProvider::Codex,
            canonical_project_path,
            session_id,
            started_at_ms: Some(started_at_ms),
            updated_at_ms: None,
            history_state: ExternalSessionHistoryState::HistoricalMetadata,
        });
    }
    records.sort_by(|left, right| {
        left.canonical_project_path
            .cmp(&right.canonical_project_path)
            .then_with(|| left.session_id.cmp(&right.session_id))
    });
    revision_entries.sort_by(|left, right| {
        left.session_id
            .cmp(&right.session_id)
            .then_with(|| left.normalized_cwd.cmp(&right.normalized_cwd))
            .then_with(|| left.started_at_ms.cmp(&right.started_at_ms))
    });
    Ok(CollectedHistory {
        records,
        revision_entries,
    })
}

fn resolve_registered_project(
    cwd: &str,
    registered_projects: &BTreeMap<String, String>,
    limits: &HistoryLimits,
) -> Result<(String, Option<String>), ExternalSessionHistoryUnavailableReason> {
    let path = Path::new(cwd);
    let metadata = fs::symlink_metadata(path).map_err(|_| InvalidMetadata)?;
    if is_symlink_or_reparse(&metadata) {
        return Err(LinkOrReparse);
    }
    if !metadata.is_dir() {
        return Err(InvalidMetadata);
    }
    let canonical = fs::canonicalize(path).map_err(|_| InvalidMetadata)?;
    validate_path_text(&canonical, limits)?;
    let Some(text) = canonical.to_str() else {
        return Err(InvalidMetadata);
    };
    let normalized = normalize_comparable_path(text);
    validate_normalized_project_path(&normalized, limits)?;
    let recorded = registered_projects.get(&normalized).cloned();
    Ok((normalized, recorded))
}

fn read_first_line_bounded(
    path: &Path,
    limits: &HistoryLimits,
    access: &HistoryAccess<'_>,
) -> Result<Vec<u8>, ExternalSessionHistoryUnavailableReason> {
    let before = fs::symlink_metadata(path).map_err(|_| RootUnreadable)?;
    if is_symlink_or_reparse(&before) {
        return Err(LinkOrReparse);
    }
    if !before.is_file() {
        return Err(InvalidMetadata);
    }
    let mut file =
        (access.open_read_no_follow)(path).map_err(|error| classify_open_error(&error))?;
    let after = file.metadata().map_err(|_| RootUnreadable)?;
    if is_symlink_or_reparse(&after) {
        return Err(LinkOrReparse);
    }
    if !after.is_file() {
        return Err(InvalidMetadata);
    }

    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    loop {
        let read = file.read(&mut byte).map_err(|_| RootUnreadable)?;
        if read == 0 || byte[0] == b'\n' {
            break;
        }
        if line.len() >= limits.max_first_line_bytes {
            return Err(LimitExceeded);
        }
        line.push(byte[0]);
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(line)
}

fn history_access() -> HistoryAccess<'static> {
    HistoryAccess {
        read_dir: &read_directory,
        open_read_no_follow: &open_read_no_follow,
    }
}

fn claude_history_access() -> ClaudeHistoryAccess<'static> {
    ClaudeHistoryAccess {
        read_dir: &read_directory,
    }
}

fn open_read_no_follow(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

fn classify_open_error(error: &io::Error) -> ExternalSessionHistoryUnavailableReason {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ELOOP) {
        return LinkOrReparse;
    }
    #[cfg(not(unix))]
    let _ = error;
    RootUnreadable
}

fn validate_contained_path(
    root: &Path,
    path: &Path,
    limits: &HistoryLimits,
) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    validate_path_text(path, limits)?;
    let Ok(relative) = path.strip_prefix(root) else {
        return Err(InvalidMetadata);
    };
    if relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(InvalidMetadata);
    }
    Ok(())
}

fn validate_path_text(
    path: &Path,
    limits: &HistoryLimits,
) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    let Some(text) = path.to_str() else {
        return Err(InvalidMetadata);
    };
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(InvalidMetadata);
    }
    if text.len() > limits.max_path_bytes {
        return Err(LimitExceeded);
    }
    Ok(())
}

fn validate_normalized_project_path(
    path: &str,
    limits: &HistoryLimits,
) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    if path.is_empty() || path.chars().any(char::is_control) || !Path::new(path).is_absolute() {
        return Err(InvalidMetadata);
    }
    if path.len() > limits.max_path_bytes {
        return Err(LimitExceeded);
    }
    Ok(())
}

fn has_relative_components(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::CurDir | Component::ParentDir))
}

fn is_rollout_file(path: &Path) -> Result<bool, ExternalSessionHistoryUnavailableReason> {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err(InvalidMetadata);
    };
    Ok(name.starts_with("rollout-") && name.ends_with(".jsonl"))
}

fn map_root_access_error(error: &io::Error) -> ExternalSessionHistoryUnavailableReason {
    if error.kind() == io::ErrorKind::NotFound {
        RootMissing
    } else {
        RootUnreadable
    }
}

fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

struct CollectedHistory {
    records: Vec<ExternalSessionHistoryRecord>,
    revision_entries: Vec<RevisionEntry>,
}

struct CollectedClaudeHistory {
    records: Vec<ExternalSessionHistoryRecord>,
    revision_entries: Vec<RevisionEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionEntry {
    session_id: String,
    normalized_cwd: String,
    started_at_ms: Option<u64>,
}

fn finalize_snapshot(
    result: Result<CollectedHistory, ExternalSessionHistoryUnavailableReason>,
) -> ExternalSessionHistorySnapshot {
    let (available, unavailable_reason, records, revision_entries) = match result {
        Ok(collected) => (true, None, collected.records, collected.revision_entries),
        Err(reason) => (false, Some(reason), Vec::new(), Vec::new()),
    };
    let revision = revision_for(
        ExternalSessionHistoryProvider::Codex,
        available,
        unavailable_reason,
        None,
        &revision_entries,
        &records,
    );
    ExternalSessionHistorySnapshot {
        provider: ExternalSessionHistoryProvider::Codex,
        available,
        unavailable_reason,
        revision,
        history_state: ExternalSessionHistoryState::HistoricalMetadata,
        records,
    }
}

fn finalize_claude_snapshot(
    result: Result<
        (CollectedClaudeHistory, Vec<ClaudeProjectMapping>),
        ExternalSessionHistoryUnavailableReason,
    >,
) -> ExternalSessionHistorySnapshot {
    match result {
        Ok((collected, project_mappings)) => {
            let revision = revision_for(
                ExternalSessionHistoryProvider::Claude,
                true,
                None,
                Some(&project_mappings),
                &collected.revision_entries,
                &collected.records,
            );
            ExternalSessionHistorySnapshot {
                provider: ExternalSessionHistoryProvider::Claude,
                available: true,
                unavailable_reason: None,
                revision,
                history_state: ExternalSessionHistoryState::HistoricalMetadata,
                records: collected.records,
            }
        }
        Err(reason) => unavailable_snapshot(ExternalSessionHistoryProvider::Claude, reason),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionMaterial<'a> {
    provider: ExternalSessionHistoryProvider,
    history_state: ExternalSessionHistoryState,
    available: bool,
    unavailable_reason: Option<ExternalSessionHistoryUnavailableReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    projects: Option<&'a [ClaudeProjectMapping]>,
    candidates: &'a [RevisionEntry],
    records: &'a [ExternalSessionHistoryRecord],
}

fn revision_for(
    provider: ExternalSessionHistoryProvider,
    available: bool,
    unavailable_reason: Option<ExternalSessionHistoryUnavailableReason>,
    projects: Option<&[ClaudeProjectMapping]>,
    candidates: &[RevisionEntry],
    records: &[ExternalSessionHistoryRecord],
) -> String {
    let material = RevisionMaterial {
        provider,
        history_state: ExternalSessionHistoryState::HistoricalMetadata,
        available,
        unavailable_reason,
        projects,
        candidates,
        records,
    };
    // Revision material contains only plain serializable values. Never fall back to
    // hashing empty bytes and returning a plausible revision when serialization fails.
    let bytes =
        serde_json::to_vec(&material).expect("validated history revision material must serialize");
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    const VALID_ID: &str = "codex-1234";
    const VALID_ID_2: &str = "codex-5678";
    const CLAUDE_ID: &str = "11111111-1111-4111-8111-111111111111";
    const CLAUDE_ID_2: &str = "22222222-2222-4222-8222-222222222222";
    const CLAUDE_ID_3: &str = "33333333-3333-4333-8333-333333333333";
    const VALID_TIMESTAMP: &str = "2026-11-27T03:00:04.000Z";
    const VALID_MS: u64 = 1795748404000;
    static TEST_TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            #[cfg(windows)]
            let temp_dir = std::env::temp_dir();
            #[cfg(not(windows))]
            let temp_dir = std::env::temp_dir().canonicalize().unwrap();
            let path = temp_dir.join(format!(
                "agentterm-session-history-{label}-{}-{nonce}-{seq}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn sessions(&self) -> PathBuf {
            let path = self.0.join("sessions");
            fs::create_dir_all(&path).unwrap();
            path
        }

        fn claude_projects(&self) -> PathBuf {
            let path = self.0.join("claude-projects");
            fs::create_dir_all(&path).unwrap();
            path
        }

        fn project(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(&path).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn meta_line(id: &str, cwd: &Path, timestamp: &str) -> String {
        json!({
            "type": "session_meta",
            "payload": {
                "id": id,
                "cwd": cwd.to_string_lossy(),
                "timestamp": timestamp,
                "payload_extra": "PAYLOAD_SENTINEL"
            }
        })
        .to_string()
    }

    fn write_rollout(
        sessions: &Path,
        relative: &str,
        first_line: &str,
        second_line: &str,
    ) -> PathBuf {
        let path = sessions.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut content = first_line.as_bytes().to_vec();
        content.push(b'\n');
        if !second_line.is_empty() {
            content.extend_from_slice(second_line.as_bytes());
            content.push(b'\n');
        }
        fs::write(&path, content).unwrap();
        path
    }

    fn encoded_claude_project_dir(project: &Path) -> String {
        let canonical = fs::canonicalize(project).unwrap();
        encode_claude_project_dir(canonical.to_str().unwrap())
    }

    fn claude_project_dir(root: &Path, project: &Path) -> PathBuf {
        root.join(encoded_claude_project_dir(project))
    }

    fn write_claude_entry(root: &Path, project: &Path, name: &str, content: &[u8]) -> PathBuf {
        let directory = claude_project_dir(root, project);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn tree_snapshot(root: &Path) -> Vec<(PathBuf, bool, Vec<u8>, Option<SystemTime>)> {
        let mut snapshot = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(directory) = stack.pop() {
            let mut entries = fs::read_dir(&directory)
                .unwrap()
                .map(|entry| entry.unwrap())
                .collect::<Vec<_>>();
            entries.sort_by_key(|left| left.path());
            for entry in entries {
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path).unwrap();
                let is_dir = metadata.is_dir();
                let content = if metadata.is_file() {
                    fs::read(&path).unwrap()
                } else {
                    Vec::new()
                };
                snapshot.push((path.clone(), is_dir, content, metadata.modified().ok()));
                if is_dir {
                    stack.push(path);
                }
            }
        }
        snapshot.sort_by(|left, right| left.0.cmp(&right.0));
        snapshot
    }

    fn assert_sha256_hex(value: &str) {
        assert_eq!(value.len(), 64);
        assert!(value.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    fn assert_unavailable(
        snapshot: &ExternalSessionHistorySnapshot,
        reason: ExternalSessionHistoryUnavailableReason,
    ) {
        assert_unavailable_for(snapshot, ExternalSessionHistoryProvider::Codex, reason);
    }

    fn assert_unavailable_for(
        snapshot: &ExternalSessionHistorySnapshot,
        provider: ExternalSessionHistoryProvider,
        reason: ExternalSessionHistoryUnavailableReason,
    ) {
        assert_eq!(snapshot.provider, provider);
        assert_eq!(
            snapshot.history_state,
            ExternalSessionHistoryState::HistoricalMetadata
        );
        assert!(!snapshot.available);
        assert_eq!(snapshot.unavailable_reason, Some(reason));
        assert!(snapshot.records.is_empty());
        assert_sha256_hex(&snapshot.revision);
    }

    fn snapshot_for_provider(
        collection: &ExternalSessionHistoryCollection,
        provider: ExternalSessionHistoryProvider,
    ) -> &ExternalSessionHistorySnapshot {
        collection
            .snapshots
            .iter()
            .find(|snapshot| snapshot.provider == provider)
            .unwrap()
    }

    fn meta_line_from_value(payload: Value) -> String {
        json!({"type": "session_meta", "payload": payload}).to_string()
    }

    #[test]
    fn enumerates_registered_rollout_without_reading_body_or_writing_fixture() {
        let fixture = TempDir::new("normal");
        let sessions = fixture.sessions();
        let alpha = fixture.project("alpha");
        let zeta = fixture.project("zeta");
        let unregistered = fixture.project("unregistered");
        let raw_cwd_alias = zeta.join(".");
        write_rollout(
            &sessions,
            "2026/11/27/rollout-1.jsonl",
            &meta_line(VALID_ID, &raw_cwd_alias, VALID_TIMESTAMP),
            "{\"type\":\"message\",\"text\":\"BODY_SENTINEL\"}",
        );
        write_rollout(
            &sessions,
            "2026/11/27/rollout-2.jsonl",
            &meta_line(VALID_ID_2, &alpha, VALID_TIMESTAMP),
            "UNREGISTERED_BODY_SENTINEL",
        );
        write_rollout(
            &sessions,
            "2026/11/27/rollout-3.jsonl",
            &meta_line("codex-unregistered", &unregistered, VALID_TIMESTAMP),
            "UNREGISTERED_BODY_SENTINEL",
        );
        fs::write(sessions.join("notes.txt"), "ignored").unwrap();

        let registered = [zeta.clone(), alpha.clone()];
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_codex_session_history(&sessions, &registered);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(
            snapshot,
            discover_codex_session_history(&sessions, &registered)
        );

        assert_eq!(snapshot.provider, ExternalSessionHistoryProvider::Codex);
        assert_eq!(
            snapshot.history_state,
            ExternalSessionHistoryState::HistoricalMetadata
        );
        assert!(snapshot.available);
        assert_eq!(snapshot.unavailable_reason, None);
        assert_eq!(snapshot.records.len(), 2);
        assert_sha256_hex(&snapshot.revision);

        let expected_alpha =
            normalize_comparable_path(fs::canonicalize(&alpha).unwrap().to_str().unwrap());
        let expected_zeta =
            normalize_comparable_path(fs::canonicalize(&zeta).unwrap().to_str().unwrap());
        let mut expected_paths = vec![expected_alpha.clone(), expected_zeta.clone()];
        expected_paths.sort();
        let actual_paths = snapshot
            .records
            .iter()
            .map(|record| record.canonical_project_path.clone())
            .collect::<Vec<_>>();
        assert_eq!(actual_paths, expected_paths);
        for record in &snapshot.records {
            assert_eq!(record.provider, ExternalSessionHistoryProvider::Codex);
            assert_eq!(record.started_at_ms, Some(VALID_MS));
            assert_eq!(record.updated_at_ms, None);
            assert_eq!(
                record.history_state,
                ExternalSessionHistoryState::HistoricalMetadata
            );
            if record.session_id == VALID_ID {
                assert_eq!(record.canonical_project_path, expected_zeta);
            } else {
                assert_eq!(record.session_id, VALID_ID_2);
                assert_eq!(record.canonical_project_path, expected_alpha);
            }
        }

        let serialized = serde_json::to_string(&snapshot).unwrap();
        let debug = format!("{snapshot:?}");
        for sentinel in [
            "BODY_SENTINEL",
            "UNREGISTERED_BODY_SENTINEL",
            "PAYLOAD_SENTINEL",
        ] {
            assert!(!serialized.contains(sentinel));
            assert!(!debug.contains(sentinel));
        }
        let raw_alias_owned = raw_cwd_alias.to_string_lossy().into_owned();
        if raw_alias_owned != expected_zeta {
            let quoted_alias = serde_json::to_string(&raw_alias_owned).unwrap();
            assert!(!serialized.contains(&quoted_alias));
        }
        assert!(serialized.contains("\"provider\":\"codex\""));
        assert!(serialized.contains("\"historyState\":\"historicalMetadata\""));
        assert!(serialized.contains("\"updatedAtMs\":null"));
        assert!(!serialized.contains("codex-unregistered"));
    }

    #[test]
    fn missing_or_invalid_root_fails_closed_with_fixed_reason() {
        let fixture = TempDir::new("root");
        let missing = fixture.path().join("missing-sessions");
        assert_unavailable(&discover_codex_session_history(&missing, &[]), RootMissing);

        let file_root = fixture.path().join("not-a-directory");
        fs::write(&file_root, "plain file").unwrap();
        assert_unavailable(
            &discover_codex_session_history(&file_root, &[]),
            RootInvalid,
        );

        let relative = PathBuf::from("relative-sessions");
        assert_unavailable(&discover_codex_session_history(&relative, &[]), RootInvalid);

        assert_eq!(
            map_root_access_error(&io::Error::from(io::ErrorKind::PermissionDenied)),
            RootUnreadable
        );
        assert_eq!(
            map_root_access_error(&io::Error::from(io::ErrorKind::NotFound)),
            RootMissing
        );
    }

    #[test]
    fn invalid_rollout_metadata_fails_the_whole_provider() {
        let fixture = TempDir::new("invalid-meta");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        let project_text = || project.to_string_lossy().into_owned();
        let control_cwd = format!("{}\0", project.to_string_lossy());
        let invalid_lines = [
            "{".to_string(),
            json!({"type": "event_msg", "payload": {}}).to_string(),
            json!({"type": "session_meta"}).to_string(),
            json!({"type": "session_meta", "payload": []}).to_string(),
            meta_line_from_value(json!({
                "id": 42,
                "cwd": project_text(),
                "timestamp": VALID_TIMESTAMP
            })),
            meta_line_from_value(json!({
                "id": VALID_ID,
                "cwd": "relative/path",
                "timestamp": VALID_TIMESTAMP
            })),
            meta_line_from_value(json!({
                "id": VALID_ID,
                "cwd": control_cwd.to_string(),
                "timestamp": VALID_TIMESTAMP
            })),
            meta_line_from_value(json!({
                "id": VALID_ID,
                "cwd": project_text(),
                "timestamp": VALID_MS
            })),
            meta_line_from_value(json!({
                "id": VALID_ID,
                "cwd": project_text(),
                "timestamp": "bad-time"
            })),
        ];
        for line in invalid_lines {
            write_rollout(&sessions, "rollout-invalid.jsonl", &line, "BODY_SENTINEL");
            assert_unavailable(
                &discover_codex_session_history(&sessions, std::slice::from_ref(&project)),
                InvalidMetadata,
            );
        }

        let fixture = TempDir::new("no-partial");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-valid.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        write_rollout(&sessions, "rollout-invalid.jsonl", "{", "BODY_SENTINEL");
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_codex_session_history(&sessions, &[project]);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_unavailable(&snapshot, InvalidMetadata);
    }

    #[test]
    fn fixed_limits_fail_closed_without_truncating_results() {
        let fixture = TempDir::new("line-limit");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-too-long.jsonl",
            &"x".repeat(MAX_FIRST_LINE_BYTES + 1),
            "",
        );
        assert_unavailable(
            &discover_codex_session_history(&sessions, std::slice::from_ref(&project)),
            LimitExceeded,
        );

        let fixture = TempDir::new("depth-limit");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "1/2/3/4/5/rollout.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        assert_unavailable(
            &discover_codex_session_history(&sessions, &[project]),
            LimitExceeded,
        );

        let fixture = TempDir::new("file-limit");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "",
        );
        fs::write(sessions.join("extra.txt"), "extra").unwrap();
        let snapshot = discover_codex_session_history_with_limits(
            &sessions,
            std::slice::from_ref(&project),
            HistoryLimits {
                max_files: 1,
                ..DEFAULT_LIMITS
            },
        );
        assert_unavailable(&snapshot, LimitExceeded);

        let fixture = TempDir::new("candidate-limit");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "",
        );
        write_rollout(
            &sessions,
            "rollout-2.jsonl",
            &meta_line(VALID_ID_2, &project, VALID_TIMESTAMP),
            "",
        );
        let snapshot = discover_codex_session_history_with_limits(
            &sessions,
            std::slice::from_ref(&project),
            HistoryLimits {
                max_candidates: 1,
                ..DEFAULT_LIMITS
            },
        );
        assert_unavailable(&snapshot, LimitExceeded);

        let fixture = TempDir::new("path-limit");
        let project = fixture.project("project");
        let mut long_cwd = project.to_string_lossy().into_owned();
        long_cwd.push_str(&"a".repeat(MAX_PATH_BYTES + 1 - long_cwd.len()));
        let line = meta_line_from_value(json!({
            "id": VALID_ID,
            "cwd": long_cwd,
            "timestamp": VALID_TIMESTAMP
        }));
        assert_eq!(
            parse_codex_session_meta_first_line(&line, MAX_FIRST_LINE_BYTES),
            Err(LimitExceeded)
        );
    }

    #[test]
    fn parses_real_cli_large_session_meta_with_large_base_instructions() {
        let fixture = TempDir::new("real-cli-meta");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        let base_instructions = "x".repeat(MAX_FIRST_LINE_BYTES - 4096);
        let line = meta_line_from_value(json!({
            "id": VALID_ID,
            "cwd": project.to_string_lossy(),
            "timestamp": VALID_TIMESTAMP,
            "base_instructions": base_instructions,
            "originator": "codex_cli_rs",
            "cli_version": "fixture-version",
            "git": {
                "commit_hash": "synthetic-commit",
                "branch": "main",
                "repository_url": "https://example.invalid/agentterm"
            }
        }));
        assert!(line.len() > 16 * 1024);
        assert!(line.len() < MAX_FIRST_LINE_BYTES);
        write_rollout(
            &sessions,
            "rollout-real-cli.jsonl",
            &line,
            "{\"type\":\"message\",\"text\":\"BODY_SENTINEL\"}",
        );

        let snapshot = discover_codex_session_history(&sessions, std::slice::from_ref(&project));
        let snapshot = snapshot_for_provider(&snapshot, ExternalSessionHistoryProvider::Codex);
        assert!(snapshot.available);
        assert_eq!(snapshot.records.len(), 1);
        assert_eq!(snapshot.records[0].session_id, VALID_ID);
        assert_eq!(
            snapshot.records[0].canonical_project_path,
            normalize_comparable_path(
                fs::canonicalize(&project).unwrap().to_str().unwrap()
            )
        );
    }

    #[test]
    fn parser_rejects_malformed_second_line_numeric_timestamp_and_control_chars() {
        let fixture = TempDir::new("parser");
        let project = fixture.project("project");
        let line = format!(
            "{}\n{{\"type\":\"message\",\"text\":\"BODY_SENTINEL\"}}",
            meta_line(VALID_ID, &project, VALID_TIMESTAMP)
        );
        let error = parse_codex_session_meta_first_line(&line, 4096).unwrap_err();
        assert_eq!(error, InvalidMetadata);
        let debug = format!("{error:?}");
        let serialized = serde_json::to_string(&error).unwrap();
        assert!(!debug.contains("BODY_SENTINEL"));
        assert!(!serialized.contains("BODY_SENTINEL"));

        let control_cwd = format!("{}\0", project.to_string_lossy());
        for payload in [
            json!({"id": VALID_ID, "cwd": project.to_string_lossy(), "timestamp": VALID_MS}),
            json!({"id": VALID_ID, "cwd": control_cwd, "timestamp": VALID_TIMESTAMP}),
            json!({"id": VALID_ID, "cwd": project.to_string_lossy(), "timestamp": "bad-time"}),
        ] {
            let line = meta_line_from_value(payload);
            assert_eq!(
                parse_codex_session_meta_first_line(&line, 4096),
                Err(InvalidMetadata)
            );
        }

        let parsed = parse_codex_session_meta_first_line(
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            MAX_FIRST_LINE_BYTES,
        )
        .unwrap();
        assert_eq!(parsed.0, VALID_ID);
        assert_eq!(parsed.2, VALID_MS);
    }

    #[test]
    fn duplicate_identities_and_ambiguous_registered_mapping_fail_closed() {
        for different_project in [false, true] {
            let fixture = TempDir::new("duplicate");
            let sessions = fixture.sessions();
            let first = fixture.project("first");
            let second = if different_project {
                fixture.project("second")
            } else {
                first.clone()
            };
            write_rollout(
                &sessions,
                "rollout-1.jsonl",
                &meta_line(VALID_ID, &first, VALID_TIMESTAMP),
                "BODY_SENTINEL",
            );
            write_rollout(
                &sessions,
                "rollout-2.jsonl",
                &meta_line(VALID_ID, &second, VALID_TIMESTAMP),
                "BODY_SENTINEL",
            );
            let registered = if different_project {
                vec![first, second]
            } else {
                vec![first]
            };
            assert_unavailable(
                &discover_codex_session_history(&sessions, &registered),
                Conflict,
            );
        }

        let fixture = TempDir::new("ambiguous-map");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        assert_unavailable(
            &discover_codex_session_history(&sessions, &[project.clone(), project]),
            Conflict,
        );
    }

    #[test]
    fn unregistered_projects_are_skipped_only_after_valid_metadata() {
        let fixture = TempDir::new("unregistered");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        let snapshot = discover_codex_session_history(&sessions, &[]);
        assert!(snapshot.available);
        assert!(snapshot.records.is_empty());
        assert_sha256_hex(&snapshot.revision);
    }

    #[test]
    fn backend_binding_uses_only_trusted_root_and_registered_projects() {
        let fixture = TempDir::new("binding");
        let sessions = fixture.sessions();
        let registered = fixture.project("registered");
        let unregistered = fixture.project("unregistered");
        write_rollout(
            &sessions,
            "rollout-registered.jsonl",
            &meta_line(VALID_ID, &registered, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        write_rollout(
            &sessions,
            "rollout-unregistered.jsonl",
            &meta_line(VALID_ID_2, &unregistered, VALID_TIMESTAMP),
            "UNREGISTERED_BODY_SENTINEL",
        );
        let stores = CliSessionStores {
            codex_sessions_dir: Some(sessions.clone()),
            ..Default::default()
        };
        let expected_path =
            normalize_comparable_path(fs::canonicalize(&registered).unwrap().to_str().unwrap());
        let project_store = ProjectStore::default();
        project_store.add(registered.to_str().unwrap()).unwrap();
        let before = tree_snapshot(fixture.path());
        let collection =
            build_external_session_history(&project_store, &stores, ProjectStore::list);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(collection.snapshots.len(), 2);
        let snapshot = snapshot_for_provider(&collection, ExternalSessionHistoryProvider::Codex);
        assert!(snapshot.available);
        assert_eq!(snapshot.unavailable_reason, None);
        assert_eq!(snapshot.records.len(), 1);
        assert_eq!(snapshot.records[0].session_id, VALID_ID);
        assert_eq!(snapshot.records[0].canonical_project_path, expected_path);
        let claude = snapshot_for_provider(&collection, ExternalSessionHistoryProvider::Claude);
        assert_unavailable_for(claude, ExternalSessionHistoryProvider::Claude, RootMissing);
        let serialized = serde_json::to_string(&collection).unwrap();
        assert!(!serialized.contains("unregistered"));
        assert!(!serialized.contains("UNREGISTERED_BODY_SENTINEL"));
        assert!(!serialized.contains("BODY_SENTINEL"));
    }

    #[test]
    fn backend_binding_converts_missing_root_and_registry_error_to_fixed_unavailable() {
        let project_store = ProjectStore::default();
        let fixture = TempDir::new("binding-missing-root");
        let missing_stores = CliSessionStores {
            codex_sessions_dir: None,
            ..Default::default()
        };
        let missing = build_external_session_history(
            &project_store,
            &missing_stores,
            |_| -> Result<Vec<crate::projects::Project>, String> {
                panic!("registry must not be read when the trusted root is absent")
            },
        );
        assert_eq!(missing.snapshots.len(), 2);
        assert_unavailable_for(
            snapshot_for_provider(&missing, ExternalSessionHistoryProvider::Codex),
            ExternalSessionHistoryProvider::Codex,
            RootMissing,
        );
        assert_unavailable_for(
            snapshot_for_provider(&missing, ExternalSessionHistoryProvider::Claude),
            ExternalSessionHistoryProvider::Claude,
            RootMissing,
        );

        let stores = CliSessionStores {
            codex_sessions_dir: Some(fixture.sessions()),
            claude_projects_dir: Some(fixture.claude_projects()),
            ..Default::default()
        };
        let before = tree_snapshot(fixture.path());
        let registry_error = build_external_session_history(&project_store, &stores, |_| {
            Err("internal registry path must not leak".to_string())
        });
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(registry_error.snapshots.len(), 2);
        assert_unavailable_for(
            snapshot_for_provider(&registry_error, ExternalSessionHistoryProvider::Codex),
            ExternalSessionHistoryProvider::Codex,
            ProjectRegistryUnavailable,
        );
        assert_unavailable_for(
            snapshot_for_provider(&registry_error, ExternalSessionHistoryProvider::Claude),
            ExternalSessionHistoryProvider::Claude,
            ProjectRegistryUnavailable,
        );
        let serialized = serde_json::to_string(&registry_error).unwrap();
        assert!(!serialized.contains("internal registry path"));
        assert!(!serialized.contains("registry-error"));
    }

    #[test]
    fn revision_tracks_valid_unregistered_candidates_without_exposing_them() {
        let fixture = TempDir::new("unregistered-revision");
        let sessions = fixture.sessions();
        let registered = fixture.project("registered");
        let hidden_project = fixture.project("hidden");
        write_rollout(
            &sessions,
            "rollout-registered.jsonl",
            &meta_line(VALID_ID, &registered, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );

        let baseline = discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(baseline.records.len(), 1);
        let serialized_baseline = serde_json::to_string(&baseline).unwrap();
        assert!(!serialized_baseline.contains("hidden"));

        let hidden_id = "codex-hidden";
        let hidden_timestamp = "2026-11-27T04:00:04.000Z";
        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line(hidden_id, &hidden_project, hidden_timestamp),
            "HIDDEN_BODY_SENTINEL",
        );
        let with_hidden =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(with_hidden.records, baseline.records);
        let serialized_with_hidden = serde_json::to_string(&with_hidden).unwrap();
        assert!(!serialized_with_hidden.contains("hidden"));
        assert!(!serialized_with_hidden.contains("HIDDEN_BODY_SENTINEL"));
        assert!(!serialized_with_hidden.contains(hidden_id));
        assert_ne!(with_hidden.revision, baseline.revision);
        assert_eq!(
            with_hidden,
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered),)
        );

        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line(hidden_id, &hidden_project, hidden_timestamp),
            "CHANGED_HIDDEN_BODY_SENTINEL",
        );
        let same_metadata =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(
            same_metadata.revision, with_hidden.revision,
            "body-only changes must not change the revision"
        );

        let changed_timestamp = "2026-11-27T05:00:04.000Z";
        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line(hidden_id, &hidden_project, changed_timestamp),
            "CHANGED_HIDDEN_BODY_SENTINEL",
        );
        let changed_metadata =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_ne!(changed_metadata.revision, with_hidden.revision);

        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line("codex-hidden-2", &hidden_project, changed_timestamp),
            "CHANGED_HIDDEN_BODY_SENTINEL",
        );
        let changed_identity =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_ne!(changed_identity.revision, changed_metadata.revision);

        let hidden_alias = hidden_project.join(".");
        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line("codex-hidden-2", &hidden_alias, changed_timestamp),
            "CHANGED_HIDDEN_BODY_SENTINEL",
        );
        let same_normalized_cwd =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(
            same_normalized_cwd.revision, changed_identity.revision,
            "aliases resolving to the same cwd must not change the revision"
        );

        let second_hidden_project = fixture.project("hidden-2");
        write_rollout(
            &sessions,
            "rollout-hidden-1.jsonl",
            &meta_line("codex-hidden-2", &second_hidden_project, changed_timestamp),
            "CHANGED_HIDDEN_BODY_SENTINEL",
        );
        let changed_cwd =
            discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(changed_cwd.records, baseline.records);
        assert_ne!(changed_cwd.revision, changed_identity.revision);
        let serialized_changed_cwd = serde_json::to_string(&changed_cwd).unwrap();
        assert!(!serialized_changed_cwd.contains("hidden-2"));
        fs::remove_file(sessions.join("rollout-hidden-1.jsonl")).unwrap();
        let removed = discover_codex_session_history(&sessions, std::slice::from_ref(&registered));
        assert_eq!(removed.records, baseline.records);
        assert_eq!(removed.revision, baseline.revision);
    }

    #[test]
    fn permission_denied_during_discovery_fails_closed_without_partial_records() {
        let fixture = TempDir::new("permission");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );
        write_rollout(
            &sessions,
            "rollout-2.jsonl",
            &meta_line(VALID_ID_2, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );

        let denied = |path: &Path| -> io::Result<File> {
            if path.file_name().and_then(|name| name.to_str()) == Some("rollout-2.jsonl") {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                open_read_no_follow(path)
            }
        };
        let defaults = history_access();
        let access = HistoryAccess {
            read_dir: defaults.read_dir,
            open_read_no_follow: &denied,
        };
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_codex_session_history_with_limits_and_access(
            &sessions,
            std::slice::from_ref(&project),
            DEFAULT_LIMITS,
            &access,
        );
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_unavailable(&snapshot, RootUnreadable);
        assert!(snapshot.records.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_root_child_and_file_links() {
        use std::os::unix::fs::symlink;

        let fixture = TempDir::new("links");
        let sessions = fixture.sessions();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-1.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "BODY_SENTINEL",
        );

        let root_link = fixture.path().join("sessions-link");
        symlink(&sessions, &root_link).unwrap();
        assert_unavailable(
            &discover_codex_session_history(&root_link, std::slice::from_ref(&project)),
            LinkOrReparse,
        );

        let child_link = sessions.join("linked");
        symlink(fixture.path(), &child_link).unwrap();
        assert_unavailable(
            &discover_codex_session_history(&sessions, std::slice::from_ref(&project)),
            LinkOrReparse,
        );
        fs::remove_file(&child_link).unwrap();

        let file_link = sessions.join("rollout-link.jsonl");
        let target = fixture.path().join("outside.jsonl");
        fs::write(&target, "outside").unwrap();
        symlink(&target, &file_link).unwrap();
        assert_unavailable(
            &discover_codex_session_history(&sessions, &[project]),
            LinkOrReparse,
        );
    }

    #[test]
    fn claude_enumerates_only_registered_direct_metadata_without_reading_content() {
        let fixture = TempDir::new("claude-normal");
        let root = fixture.claude_projects();
        let alpha = fixture.project("alpha");
        let zeta = fixture.project("zeta");
        let unregistered = fixture.project("unregistered");
        let alpha_dir = claude_project_dir(&root, &alpha);

        write_claude_entry(
            &root,
            &alpha,
            &format!("{CLAUDE_ID}.jsonl"),
            b"not-json\nBODY_SENTINEL\nSECOND_LINE_SENTINEL",
        );
        write_claude_entry(&root, &alpha, &format!("{CLAUDE_ID_2}.jsonl"), b"");
        write_claude_entry(
            &root,
            &alpha,
            &format!("{CLAUDE_ID_3}.jsonl"),
            &[0xff, 0x00, b'X'],
        );
        fs::write(
            alpha_dir.join("sessions-index.json"),
            "SESSIONS_INDEX_SENTINEL",
        )
        .unwrap();
        let nested_session_dir = alpha_dir.join("44444444-4444-4444-8444-444444444444");
        fs::create_dir_all(&nested_session_dir).unwrap();
        fs::write(
            nested_session_dir.join("nested.jsonl"),
            "NESTED_SESSION_SENTINEL",
        )
        .unwrap();

        let zeta_id = "55555555-5555-4555-8555-555555555555";
        write_claude_entry(
            &root,
            &zeta,
            &format!("{zeta_id}.jsonl"),
            b"ZETA_BODY_SENTINEL",
        );
        let hidden_id = "66666666-6666-4666-8666-666666666666";
        write_claude_entry(
            &root,
            &unregistered,
            &format!("{hidden_id}.jsonl"),
            b"UNREGISTERED_CLAUDE_SENTINEL",
        );

        let registered = [zeta.clone(), alpha.clone()];
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_claude_session_history(&root, &registered);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(
            snapshot,
            discover_claude_session_history(&root, &registered)
        );
        assert_eq!(snapshot.provider, ExternalSessionHistoryProvider::Claude);
        assert_eq!(
            snapshot.history_state,
            ExternalSessionHistoryState::HistoricalMetadata
        );
        assert!(snapshot.available);
        assert_eq!(snapshot.unavailable_reason, None);
        assert_eq!(snapshot.records.len(), 3);
        assert_sha256_hex(&snapshot.revision);

        let expected_alpha =
            normalize_comparable_path(fs::canonicalize(&alpha).unwrap().to_str().unwrap());
        let expected_zeta =
            normalize_comparable_path(fs::canonicalize(&zeta).unwrap().to_str().unwrap());
        let mut expected_paths = vec![
            expected_alpha.clone(),
            expected_alpha.clone(),
            expected_zeta.clone(),
        ];
        expected_paths.sort();
        let actual_paths = snapshot
            .records
            .iter()
            .map(|record| record.canonical_project_path.clone())
            .collect::<Vec<_>>();
        assert_eq!(actual_paths, expected_paths);
        let session_ids = snapshot
            .records
            .iter()
            .map(|record| record.session_id.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            session_ids,
            BTreeSet::from([CLAUDE_ID, CLAUDE_ID_3, zeta_id])
        );
        for record in &snapshot.records {
            assert_eq!(record.provider, ExternalSessionHistoryProvider::Claude);
            assert_eq!(record.started_at_ms, None);
            assert_eq!(record.updated_at_ms, None);
            assert_eq!(
                record.history_state,
                ExternalSessionHistoryState::HistoricalMetadata
            );
        }

        let serialized = serde_json::to_string(&snapshot).unwrap();
        let debug = format!("{snapshot:?}");
        for sentinel in [
            "BODY_SENTINEL",
            "SECOND_LINE_SENTINEL",
            "SESSIONS_INDEX_SENTINEL",
            "NESTED_SESSION_SENTINEL",
            "ZETA_BODY_SENTINEL",
            "UNREGISTERED_CLAUDE_SENTINEL",
        ] {
            assert!(!serialized.contains(sentinel));
            assert!(!debug.contains(sentinel));
        }
        assert!(serialized.contains("\"provider\":\"claude\""));
        assert!(serialized.contains("\"historyState\":\"historicalMetadata\""));
        assert!(serialized.contains("\"startedAtMs\":null"));
        assert!(serialized.contains("\"updatedAtMs\":null"));
        assert!(!serialized.contains(hidden_id));
        assert!(!serialized.contains(CLAUDE_ID_2));
    }

    #[test]
    fn claude_rejects_invalid_jsonl_names_but_ignores_empty_and_normal_files() {
        let fixture = TempDir::new("claude-names");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let project_dir = claude_project_dir(&root, &project);
        fs::create_dir_all(&project_dir).unwrap();

        for invalid_name in [
            "not-a-uuid.jsonl",
            "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA.JSONL",
            "history.jsonl",
            ".jsonl",
        ] {
            let path = project_dir.join(invalid_name);
            fs::write(&path, b"INVALID_CLAUDE_SENTINEL").unwrap();
            assert_unavailable_for(
                &discover_claude_session_history(&root, std::slice::from_ref(&project)),
                ExternalSessionHistoryProvider::Claude,
                InvalidMetadata,
            );
            fs::remove_file(path).unwrap();
        }

        write_claude_entry(&root, &project, &format!("{CLAUDE_ID}.jsonl"), b"");
        let empty = discover_claude_session_history(&root, std::slice::from_ref(&project));
        assert!(empty.available);
        assert!(empty.records.is_empty());

        fs::write(project_dir.join("sessions-index.json"), "INDEX_SENTINEL").unwrap();
        let with_index = discover_claude_session_history(&root, std::slice::from_ref(&project));
        assert!(with_index.available);
        assert!(with_index.records.is_empty());

        let unexpected_dir = project_dir.join("notes");
        fs::create_dir(&unexpected_dir).unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[project]),
            ExternalSessionHistoryProvider::Claude,
            InvalidMetadata,
        );
    }

    #[test]
    fn claude_conflicts_on_encoded_directory_collision_and_duplicate_uuid() {
        let fixture = TempDir::new("claude-collision");
        let root = fixture.claude_projects();
        let underscore = fixture.project("foo_bar");
        let hyphen = fixture.project("foo-bar");
        let first_encoded = encoded_claude_project_dir(&underscore);
        let second_encoded = encoded_claude_project_dir(&hyphen);
        assert_eq!(first_encoded, second_encoded);
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[underscore, hyphen]),
            ExternalSessionHistoryProvider::Claude,
            Conflict,
        );

        let fixture = TempDir::new("claude-duplicate");
        let root = fixture.claude_projects();
        let first = fixture.project("first");
        let second = fixture.project("second");
        write_claude_entry(
            &root,
            &first,
            &format!("{CLAUDE_ID}.jsonl"),
            b"FIRST_DUPLICATE_SENTINEL",
        );
        write_claude_entry(
            &root,
            &second,
            &format!("{}.jsonl", CLAUDE_ID.to_ascii_uppercase()),
            b"SECOND_DUPLICATE_SENTINEL",
        );
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[first, second]),
            ExternalSessionHistoryProvider::Claude,
            Conflict,
        );
    }

    #[test]
    fn claude_encoded_project_path_over_200_chars_is_unsupported() {
        let fixture = TempDir::new("claude-long-path");
        let root = fixture.claude_projects();
        let mut project = fixture.project("long");
        while encoded_claude_project_dir(&project).len() <= MAX_CLAUDE_PROJECT_DIR_BYTES {
            project = project.join("a".repeat(64));
            fs::create_dir(&project).unwrap();
        }
        assert!(encoded_claude_project_dir(&project).len() > MAX_CLAUDE_PROJECT_DIR_BYTES);
        let snapshot = discover_claude_session_history(&root, &[project]);
        assert_unavailable_for(
            &snapshot,
            ExternalSessionHistoryProvider::Claude,
            ProjectPathUnsupported,
        );
        assert_eq!(
            serde_json::to_string(&ProjectPathUnsupported).unwrap(),
            "\"projectPathUnsupported\""
        );
    }

    #[cfg(unix)]
    #[test]
    fn claude_rejects_root_project_and_candidate_links_and_type_errors() {
        use std::os::unix::fs::symlink;

        let fixture = TempDir::new("claude-links");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let root_link = fixture.path().join("claude-root-link");
        symlink(&root, &root_link).unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&root_link, std::slice::from_ref(&project)),
            ExternalSessionHistoryProvider::Claude,
            LinkOrReparse,
        );

        let fixture = TempDir::new("claude-project-link");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let target = fixture.path().join("target");
        fs::create_dir(&target).unwrap();
        let project_dir = claude_project_dir(&root, &project);
        symlink(&target, &project_dir).unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[project]),
            ExternalSessionHistoryProvider::Claude,
            LinkOrReparse,
        );

        let fixture = TempDir::new("claude-candidate-link");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let project_dir = claude_project_dir(&root, &project);
        fs::create_dir_all(&project_dir).unwrap();
        let target = fixture.path().join("outside.jsonl");
        fs::write(&target, "OUTSIDE_SENTINEL").unwrap();
        let candidate_link = project_dir.join(format!("{CLAUDE_ID}.jsonl"));
        symlink(&target, &candidate_link).unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[project]),
            ExternalSessionHistoryProvider::Claude,
            LinkOrReparse,
        );

        let fixture = TempDir::new("claude-types");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let project_dir = claude_project_dir(&root, &project);
        fs::write(&project_dir, b"not a directory").unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&root, &[project]),
            ExternalSessionHistoryProvider::Claude,
            RootInvalid,
        );
        let file_root = fixture.path().join("file-root");
        fs::write(&file_root, b"not a directory").unwrap();
        assert_unavailable_for(
            &discover_claude_session_history(&file_root, &[]),
            ExternalSessionHistoryProvider::Claude,
            RootInvalid,
        );
        assert_unavailable_for(
            &discover_claude_session_history(&fixture.path().join("missing"), &[]),
            ExternalSessionHistoryProvider::Claude,
            RootMissing,
        );
    }

    #[test]
    fn claude_missing_project_directory_is_treated_as_empty_history() {
        let fixture = TempDir::new("claude-missing-only");
        let root = fixture.claude_projects();
        let project = fixture.project("project");
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_claude_session_history(&root, &[project]);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(snapshot.provider, ExternalSessionHistoryProvider::Claude);
        assert_eq!(
            snapshot.history_state,
            ExternalSessionHistoryState::HistoricalMetadata
        );
        assert!(snapshot.available);
        assert_eq!(snapshot.unavailable_reason, None);
        assert!(snapshot.records.is_empty());
        assert_sha256_hex(&snapshot.revision);
    }

    #[test]
    fn claude_missing_project_directory_does_not_hide_other_projects() {
        let fixture = TempDir::new("claude-missing-mixed");
        let root = fixture.claude_projects();
        let missing = fixture.project("missing");
        let present = fixture.project("present");
        write_claude_entry(
            &root,
            &present,
            &format!("{CLAUDE_ID}.jsonl"),
            b"PRESENT_SESSION_SENTINEL",
        );
        let expected_path =
            normalize_comparable_path(fs::canonicalize(&present).unwrap().to_str().unwrap());
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_claude_session_history(&root, &[missing, present]);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert!(snapshot.available);
        assert_eq!(snapshot.unavailable_reason, None);
        assert_eq!(snapshot.records.len(), 1);
        let record = &snapshot.records[0];
        assert_eq!(record.provider, ExternalSessionHistoryProvider::Claude);
        assert_eq!(record.session_id, CLAUDE_ID);
        assert_eq!(record.canonical_project_path, expected_path);
        assert_eq!(record.started_at_ms, None);
        assert_eq!(record.updated_at_ms, None);
        let serialized = serde_json::to_string(&snapshot).unwrap();
        assert!(!serialized.contains("PRESENT_SESSION_SENTINEL"));
    }

    #[test]
    fn claude_read_failure_fails_closed_without_partial_records() {
        let fixture = TempDir::new("claude-read-error");
        let root = fixture.claude_projects();
        let first = fixture.project("first");
        let second = fixture.project("second");
        write_claude_entry(
            &root,
            &first,
            &format!("{CLAUDE_ID}.jsonl"),
            b"FIRST_READ_ERROR_SENTINEL",
        );
        let denied_dir = claude_project_dir(&root, &second);
        fs::create_dir_all(&denied_dir).unwrap();
        let denied_name = denied_dir.file_name().unwrap().to_os_string();
        let denied = |path: &Path| -> io::Result<fs::ReadDir> {
            if path.file_name() == Some(denied_name.as_os_str()) {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                read_directory(path)
            }
        };
        let access = ClaudeHistoryAccess { read_dir: &denied };
        let before = tree_snapshot(fixture.path());
        let snapshot = discover_claude_session_history_with_limits_and_access(
            &root,
            &[first, second],
            DEFAULT_LIMITS,
            &access,
        );
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_unavailable_for(
            &snapshot,
            ExternalSessionHistoryProvider::Claude,
            RootUnreadable,
        );
    }

    #[test]
    fn claude_total_file_and_candidate_limits_fail_closed() {
        let fixture = TempDir::new("claude-file-limit");
        let root = fixture.claude_projects();
        let first = fixture.project("first");
        let second = fixture.project("second");
        write_claude_entry(
            &root,
            &first,
            &format!("{CLAUDE_ID}.jsonl"),
            b"LIMIT_SENTINEL",
        );
        let second_dir = claude_project_dir(&root, &second);
        fs::create_dir_all(&second_dir).unwrap();
        fs::write(
            second_dir.join("sessions-index.json"),
            "INDEX_LIMIT_SENTINEL",
        )
        .unwrap();
        let snapshot = discover_claude_session_history_with_limits(
            &root,
            &[first, second],
            HistoryLimits {
                max_files: 1,
                ..DEFAULT_LIMITS
            },
        );
        assert_unavailable_for(
            &snapshot,
            ExternalSessionHistoryProvider::Claude,
            LimitExceeded,
        );

        let fixture = TempDir::new("claude-candidate-limit");
        let root = fixture.claude_projects();
        let first = fixture.project("first");
        let second = fixture.project("second");
        write_claude_entry(
            &root,
            &first,
            &format!("{CLAUDE_ID}.jsonl"),
            b"CANDIDATE_ONE_SENTINEL",
        );
        write_claude_entry(
            &root,
            &second,
            &format!("{CLAUDE_ID_2}.jsonl"),
            b"CANDIDATE_TWO_SENTINEL",
        );
        let snapshot = discover_claude_session_history_with_limits(
            &root,
            &[first, second],
            HistoryLimits {
                max_candidates: 1,
                ..DEFAULT_LIMITS
            },
        );
        assert_unavailable_for(
            &snapshot,
            ExternalSessionHistoryProvider::Claude,
            LimitExceeded,
        );
    }

    #[test]
    fn claude_revision_binds_project_mapping_and_candidates_not_content() {
        let fixture = TempDir::new("claude-revision");
        let root = fixture.claude_projects();
        let alpha = fixture.project("alpha");
        let beta = fixture.project("beta");
        fs::create_dir_all(claude_project_dir(&root, &beta)).unwrap();
        let first = write_claude_entry(
            &root,
            &alpha,
            &format!("{CLAUDE_ID}.jsonl"),
            b"FIRST_REVISION_SENTINEL",
        );
        let baseline = discover_claude_session_history(&root, std::slice::from_ref(&alpha));
        assert!(baseline.available);
        assert_eq!(baseline.records.len(), 1);
        assert_eq!(baseline.records[0].started_at_ms, None);
        assert_eq!(
            baseline,
            discover_claude_session_history(&root, std::slice::from_ref(&alpha))
        );

        fs::write(&first, b"CHANGED_REVISION_CONTENT_SENTINEL").unwrap();
        let content_changed = discover_claude_session_history(&root, std::slice::from_ref(&alpha));
        assert_eq!(content_changed.revision, baseline.revision);

        write_claude_entry(&root, &alpha, &format!("{CLAUDE_ID_2}.jsonl"), b"");
        let with_empty = discover_claude_session_history(&root, std::slice::from_ref(&alpha));
        assert_eq!(with_empty.revision, baseline.revision);
        fs::write(
            claude_project_dir(&root, &alpha).join("sessions-index.json"),
            "NORMAL_FILE_REVISION_SENTINEL",
        )
        .unwrap();
        let with_index = discover_claude_session_history(&root, std::slice::from_ref(&alpha));
        assert_eq!(with_index.revision, baseline.revision);

        write_claude_entry(
            &root,
            &alpha,
            &format!("{CLAUDE_ID_3}.jsonl"),
            b"SECOND_CANDIDATE_SENTINEL",
        );
        let with_second = discover_claude_session_history(&root, std::slice::from_ref(&alpha));
        assert_ne!(with_second.revision, baseline.revision);

        let reverse = discover_claude_session_history(&root, &[beta.clone(), alpha.clone()]);
        let forward = discover_claude_session_history(&root, &[alpha.clone(), beta.clone()]);
        assert_eq!(reverse, forward);
        assert_eq!(reverse.records, with_second.records);
        assert_ne!(reverse.revision, with_second.revision);
    }

    #[test]
    fn backend_binding_returns_claude_and_codex_snapshots() {
        let fixture = TempDir::new("binding-both");
        let sessions = fixture.sessions();
        let claude_root = fixture.claude_projects();
        let project = fixture.project("project");
        write_rollout(
            &sessions,
            "rollout-registered.jsonl",
            &meta_line(VALID_ID, &project, VALID_TIMESTAMP),
            "CODEX_BODY_SENTINEL",
        );
        write_claude_entry(
            &claude_root,
            &project,
            &format!("{CLAUDE_ID}.jsonl"),
            b"CLAUDE_BODY_SENTINEL",
        );
        let stores = CliSessionStores {
            claude_projects_dir: Some(claude_root.clone()),
            codex_sessions_dir: Some(sessions.clone()),
            ..Default::default()
        };
        let project_store = ProjectStore::default();
        project_store.add(project.to_str().unwrap()).unwrap();
        let before = tree_snapshot(fixture.path());
        let collection =
            build_external_session_history(&project_store, &stores, ProjectStore::list);
        let after = tree_snapshot(fixture.path());
        assert_eq!(before, after);
        assert_eq!(collection.snapshots.len(), 2);
        assert_eq!(
            collection.snapshots[0].provider,
            ExternalSessionHistoryProvider::Codex
        );
        assert_eq!(
            collection.snapshots[1].provider,
            ExternalSessionHistoryProvider::Claude
        );
        let codex = snapshot_for_provider(&collection, ExternalSessionHistoryProvider::Codex);
        assert!(codex.available);
        assert_eq!(codex.records.len(), 1);
        assert_eq!(codex.records[0].started_at_ms, Some(VALID_MS));
        let claude = snapshot_for_provider(&collection, ExternalSessionHistoryProvider::Claude);
        assert!(claude.available);
        assert_eq!(claude.records.len(), 1);
        assert_eq!(claude.records[0].session_id, CLAUDE_ID);
        assert_eq!(claude.records[0].started_at_ms, None);
        let serialized = serde_json::to_string(&collection).unwrap();
        assert!(!serialized.contains("CODEX_BODY_SENTINEL"));
        assert!(!serialized.contains("CLAUDE_BODY_SENTINEL"));
    }
}
