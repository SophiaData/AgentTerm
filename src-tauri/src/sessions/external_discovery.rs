//! Read-only discovery of Claude Code and Codex processes that are not owned by
//! AgentTerm. Process inspection uses OS APIs or direct `/proc` reads only; it
//! never starts a helper command, attaches to a session, or writes state.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::session_history::{is_valid_uuid, now_ms};

use super::{ManagedProcessIdentity, ManagedRuntimeKind, SessionManager};

const MAX_PROCESSES: usize = 16_384;
const MAX_COMMAND_LINE_BYTES: usize = 64 * 1024;
const MAX_EXECUTABLE_CHARS: usize = 512;
const MAX_CWD_CHARS: usize = 4096;
const MAX_PARENT_DEPTH: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoveryPlatform {
    Windows,
    Linux,
    MacOs,
    Unsupported,
}

/// Fixed, machine-readable reasons. The frontend maps these to short Chinese
/// explanations; no raw OS error text, command line, or external content is
/// serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoveryUnavailableReason {
    PlatformUnsupported,
    ProcessEnumerationFailed,
    ProcessLimitExceeded,
    ManagedIdentityUnavailable,
    ProcessStartTimeUnavailable,
    CwdUnavailable,
    ParentProcessUnavailable,
    ParentNotObserved,
    ParentStartTimeUnavailable,
    ParentStartedAfterChild,
    CommandLineUnavailable,
    NoExplicitSessionIdentifier,
    InvalidSessionIdentifier,
    ConflictingSessionIdentifiers,
    TerminalNotReliablyDiscoverable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionSource {
    AgentTermManaged,
    ExternalAlive,
    /// Historical records live in the separate history view and are never
    /// emitted as live discovery sessions.
    HistoryRecord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionIdentifierKind {
    SessionId,
    RolloutId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionIdentifierSource {
    CommandLineExplicit,
    CliMetadataUnique,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionIdentifier {
    pub kind: SessionIdentifierKind,
    pub value: String,
    pub source: SessionIdentifierSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSession {
    pub pid: u32,
    pub tool_id: String,
    pub executable: String,
    pub cwd: Option<String>,
    pub cwd_unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub parent_pid: Option<u32>,
    pub parent_started_at_ms: Option<u64>,
    pub parent_relationship_verified: bool,
    pub parent_unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub terminal_window: Option<String>,
    pub terminal_session: Option<String>,
    pub terminal_unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub started_at_ms: Option<u64>,
    pub started_at_unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub session_identifier: Option<SessionIdentifier>,
    pub session_identifier_unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub source: SessionSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedSessionExclusion {
    pub runtime: ManagedRuntimeKind,
    pub session_id: String,
    pub tool_id: String,
    pub pid: u32,
    pub started_at_ms: Option<u64>,
    pub identity_verified: bool,
    pub covered_descendants: usize,
    pub source: SessionSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSessionDiscovery {
    pub captured_at_ms: u64,
    pub platform: DiscoveryPlatform,
    pub available: bool,
    pub unavailable_reason: Option<DiscoveryUnavailableReason>,
    pub sessions: Vec<ExternalSession>,
    pub excluded_managed: Vec<ManagedSessionExclusion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObservedProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub executable: String,
    pub started_at_ms: Option<u64>,
    pub cwd: Option<String>,
    pub command_line: Option<Vec<String>>,
}

impl ObservedProcess {
    #[cfg(test)]
    fn new(
        pid: u32,
        parent_pid: Option<u32>,
        executable: &str,
        started_at_ms: Option<u64>,
    ) -> Self {
        Self {
            pid,
            parent_pid,
            executable: executable.to_string(),
            started_at_ms,
            cwd: None,
            command_line: None,
        }
    }
}

pub(super) fn discover_external_sessions(state: &SessionManager) -> ExternalSessionDiscovery {
    let captured_at_ms = now_ms();
    let platform = current_platform();
    let managed = state.managed_process_identities();
    match (managed, platform_snapshot()) {
        (Ok(managed), Ok(processes)) => {
            discover_from_parts(captured_at_ms, platform, Ok(managed), Ok(processes))
        }
        (Err(_), _) => unavailable(
            captured_at_ms,
            platform,
            DiscoveryUnavailableReason::ManagedIdentityUnavailable,
        ),
        (_, Err(reason)) => unavailable(captured_at_ms, platform, reason),
    }
}

pub(super) fn list_external_sessions(
    state: tauri::State<'_, SessionManager>,
) -> ExternalSessionDiscovery {
    discover_external_sessions(state.inner())
}

fn unavailable(
    captured_at_ms: u64,
    platform: DiscoveryPlatform,
    reason: DiscoveryUnavailableReason,
) -> ExternalSessionDiscovery {
    ExternalSessionDiscovery {
        captured_at_ms,
        platform,
        available: false,
        unavailable_reason: Some(reason),
        sessions: Vec::new(),
        excluded_managed: Vec::new(),
    }
}

fn discover_from_parts(
    captured_at_ms: u64,
    platform: DiscoveryPlatform,
    managed: Result<Vec<ManagedProcessIdentity>, DiscoveryUnavailableReason>,
    processes: Result<Vec<ObservedProcess>, DiscoveryUnavailableReason>,
) -> ExternalSessionDiscovery {
    if platform == DiscoveryPlatform::Unsupported {
        return unavailable(
            captured_at_ms,
            platform,
            DiscoveryUnavailableReason::PlatformUnsupported,
        );
    }
    let managed = match managed {
        Ok(managed) => managed,
        Err(reason) => return unavailable(captured_at_ms, platform, reason),
    };
    let observed = match processes {
        Ok(observed) => observed,
        Err(reason) => return unavailable(captured_at_ms, platform, reason),
    };
    if observed.len() > MAX_PROCESSES {
        return unavailable(
            captured_at_ms,
            platform,
            DiscoveryUnavailableReason::ProcessLimitExceeded,
        );
    }
    if let Some(reason) = validate_observations(&observed) {
        return unavailable(captured_at_ms, platform, reason);
    }
    let by_pid: BTreeMap<u32, &ObservedProcess> = observed
        .iter()
        .map(|process| (process.pid, process))
        .collect();
    let children = child_map(&by_pid);
    let (excluded_pids, excluded_managed) = classify_managed(&by_pid, &children, &managed);

    let mut sessions = Vec::new();
    for process in by_pid.values() {
        if excluded_pids.contains(&process.pid) {
            continue;
        }
        let Some(tool_id) = detect_tool(&process.executable, process.command_line.as_deref())
        else {
            continue;
        };
        sessions.push(build_session(process, &by_pid, tool_id));
    }
    sessions.sort_by(|left, right| {
        left.started_at_ms
            .unwrap_or(u64::MAX)
            .cmp(&right.started_at_ms.unwrap_or(u64::MAX))
            .then_with(|| left.pid.cmp(&right.pid))
            .then_with(|| left.tool_id.cmp(&right.tool_id))
            .then_with(|| {
                left.executable
                    .to_ascii_lowercase()
                    .cmp(&right.executable.to_ascii_lowercase())
            })
    });

    ExternalSessionDiscovery {
        captured_at_ms,
        platform,
        available: true,
        unavailable_reason: None,
        sessions,
        excluded_managed,
    }
}

fn validate_observations(observed: &[ObservedProcess]) -> Option<DiscoveryUnavailableReason> {
    let mut seen = HashSet::new();
    for process in observed {
        if process.pid == 0
            || !seen.insert(process.pid)
            || process.executable.is_empty()
            || process.executable.chars().count() > MAX_EXECUTABLE_CHARS
            || process.executable.chars().any(char::is_control)
        {
            return Some(DiscoveryUnavailableReason::ProcessEnumerationFailed);
        }
        if process.started_at_ms == Some(0)
            || process
                .cwd
                .as_deref()
                .is_some_and(|cwd| cwd.is_empty() || cwd.chars().count() > MAX_CWD_CHARS)
            || process.command_line.as_ref().is_some_and(|args| {
                args.is_empty()
                    || args.iter().any(|arg| {
                        arg.len() > MAX_COMMAND_LINE_BYTES || arg.chars().any(char::is_control)
                    })
            })
        {
            return Some(DiscoveryUnavailableReason::ProcessEnumerationFailed);
        }
    }
    None
}

fn child_map(by_pid: &BTreeMap<u32, &ObservedProcess>) -> HashMap<u32, Vec<u32>> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for process in by_pid.values() {
        if let Some(parent_pid) = process.parent_pid
            && parent_pid != 0
            && parent_pid != process.pid
        {
            children.entry(parent_pid).or_default().push(process.pid);
        }
    }
    for values in children.values_mut() {
        values.sort_unstable();
    }
    children
}

fn classify_managed(
    by_pid: &BTreeMap<u32, &ObservedProcess>,
    children: &HashMap<u32, Vec<u32>>,
    managed: &[ManagedProcessIdentity],
) -> (HashSet<u32>, Vec<ManagedSessionExclusion>) {
    let mut ordered = managed.to_vec();
    ordered.sort_by(|left, right| {
        left.pid
            .cmp(&right.pid)
            .then_with(|| runtime_order(left.runtime).cmp(&runtime_order(right.runtime)))
            .then_with(|| left.session_id.cmp(&right.session_id))
            .then_with(|| left.started_at_ms.cmp(&right.started_at_ms))
    });
    let mut excluded = HashSet::new();
    let mut exclusions = Vec::new();
    let mut seen_roots = HashSet::new();
    for identity in ordered {
        let Some(root) = by_pid.get(&identity.pid) else {
            continue;
        };
        let (Some(expected_started), Some(actual_started)) =
            (identity.started_at_ms, root.started_at_ms)
        else {
            continue;
        };
        // Only a PID plus exact OS start-time match proves ownership. Missing
        // or mismatched times must not hide a possibly reused external PID.
        if expected_started != actual_started {
            continue;
        }
        if !seen_roots.insert((identity.pid, identity.started_at_ms, identity.runtime)) {
            continue;
        }

        let mut covered = 0_usize;
        let mut stack = vec![(identity.pid, 0_usize)];
        let mut visited = HashSet::new();
        while let Some((pid, depth)) = stack.pop() {
            if depth > MAX_PARENT_DEPTH || !visited.insert(pid) {
                continue;
            }
            excluded.insert(pid);
            if pid != identity.pid {
                covered = covered.saturating_add(1);
            }
            let Some(next) = children.get(&pid) else {
                continue;
            };
            let Some(parent_started) = by_pid.get(&pid).and_then(|entry| entry.started_at_ms)
            else {
                continue;
            };
            for child_pid in next {
                let Some(child_started) =
                    by_pid.get(child_pid).and_then(|entry| entry.started_at_ms)
                else {
                    continue;
                };
                if child_started < parent_started {
                    continue;
                }
                stack.push((*child_pid, depth + 1));
            }
        }
        exclusions.push(ManagedSessionExclusion {
            runtime: identity.runtime,
            session_id: identity.session_id,
            tool_id: identity.tool_id,
            pid: identity.pid,
            started_at_ms: identity.started_at_ms,
            identity_verified: true,
            covered_descendants: covered,
            source: SessionSource::AgentTermManaged,
        });
    }
    exclusions.sort_by(|left, right| {
        left.pid
            .cmp(&right.pid)
            .then_with(|| runtime_order(left.runtime).cmp(&runtime_order(right.runtime)))
            .then_with(|| left.session_id.cmp(&right.session_id))
    });
    (excluded, exclusions)
}

fn runtime_order(runtime: ManagedRuntimeKind) -> u8 {
    match runtime {
        ManagedRuntimeKind::LocalPty => 0,
        ManagedRuntimeKind::Acp => 1,
        ManagedRuntimeKind::Daemon => 2,
    }
}

fn build_session(
    process: &ObservedProcess,
    by_pid: &BTreeMap<u32, &ObservedProcess>,
    tool_id: &'static str,
) -> ExternalSession {
    let parent_pid = process
        .parent_pid
        .filter(|parent_pid| *parent_pid != 0 && *parent_pid != process.pid);
    let parent = parent_pid.and_then(|parent_pid| by_pid.get(&parent_pid).copied());
    let parent_started_at_ms = parent.and_then(|entry| entry.started_at_ms);
    let (parent_relationship_verified, parent_unavailable_reason) =
        verify_parent(process, parent_pid, parent);
    let started_at_ms = process.started_at_ms;
    let started_at_unavailable_reason = started_at_ms
        .is_none()
        .then_some(DiscoveryUnavailableReason::ProcessStartTimeUnavailable);
    let cwd = process.cwd.as_ref().filter(|cwd| !cwd.is_empty()).cloned();
    let cwd_unavailable_reason = cwd
        .is_none()
        .then_some(DiscoveryUnavailableReason::CwdUnavailable);
    let (session_identifier, session_identifier_unavailable_reason) =
        match process.command_line.as_deref() {
            Some(args) => extract_identifier(tool_id, args),
            None => (
                None,
                Some(DiscoveryUnavailableReason::CommandLineUnavailable),
            ),
        };
    ExternalSession {
        pid: process.pid,
        tool_id: tool_id.to_string(),
        executable: executable_basename(&process.executable),
        cwd,
        cwd_unavailable_reason,
        parent_pid,
        parent_started_at_ms,
        parent_relationship_verified,
        parent_unavailable_reason,
        terminal_window: None,
        terminal_session: None,
        terminal_unavailable_reason: Some(
            DiscoveryUnavailableReason::TerminalNotReliablyDiscoverable,
        ),
        started_at_ms,
        started_at_unavailable_reason,
        session_identifier,
        session_identifier_unavailable_reason,
        source: SessionSource::ExternalAlive,
    }
}

fn verify_parent(
    process: &ObservedProcess,
    parent_pid: Option<u32>,
    parent: Option<&ObservedProcess>,
) -> (bool, Option<DiscoveryUnavailableReason>) {
    if parent_pid.is_none() {
        return (
            false,
            Some(DiscoveryUnavailableReason::ParentProcessUnavailable),
        );
    }
    let Some(parent) = parent else {
        return (false, Some(DiscoveryUnavailableReason::ParentNotObserved));
    };
    let (Some(parent_started), Some(child_started)) = (parent.started_at_ms, process.started_at_ms)
    else {
        return (
            false,
            Some(DiscoveryUnavailableReason::ParentStartTimeUnavailable),
        );
    };
    if parent_started > child_started {
        return (
            false,
            Some(DiscoveryUnavailableReason::ParentStartedAfterChild),
        );
    }
    (true, None)
}

fn executable_basename(raw: &str) -> String {
    std::path::Path::new(raw)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(raw)
        .to_string()
}

fn normalized_executable(raw: &str) -> String {
    let name = executable_basename(raw).to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn detect_tool(executable: &str, command_line: Option<&[String]>) -> Option<&'static str> {
    match normalized_executable(executable).as_str() {
        "claude" | "claude-code" => return Some("claude"),
        "codex" => return Some("codex"),
        "node" | "nodejs" | "bun" => {}
        _ => return None,
    }
    let args = command_line?;
    for arg in args.iter().skip(1) {
        let normalized = arg.replace('\\', "/").to_ascii_lowercase();
        if normalized.contains("@anthropic-ai/claude-code/") && normalized.ends_with(".js") {
            return Some("claude");
        }
        if normalized.ends_with("/@openai/codex/bin/codex.js")
            || normalized.ends_with("/@openai/codex/bin/codex")
        {
            return Some("codex");
        }
    }
    None
}

fn extract_identifier(
    tool_id: &str,
    args: &[String],
) -> (
    Option<SessionIdentifier>,
    Option<DiscoveryUnavailableReason>,
) {
    let mut candidates = BTreeSet::new();
    let mut invalid = false;
    let mut index = 1_usize;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            break;
        }
        match tool_id {
            "claude" => {
                if matches!(arg, "--resume" | "-r" | "--session-id") {
                    match args.get(index + 1) {
                        Some(value) if is_valid_uuid(value) => {
                            candidates.insert(value.clone());
                            index += 1;
                        }
                        _ => invalid = true,
                    }
                } else if let Some(value) = arg
                    .strip_prefix("--resume=")
                    .or_else(|| arg.strip_prefix("--session-id="))
                {
                    if is_valid_uuid(value) {
                        candidates.insert(value.to_string());
                    } else {
                        invalid = true;
                    }
                }
            }
            "codex" => {
                if matches!(arg, "--resume" | "--session-id") {
                    match args.get(index + 1) {
                        Some(value) if is_valid_uuid(value) => {
                            candidates.insert(value.clone());
                            index += 1;
                        }
                        _ => invalid = true,
                    }
                } else if let Some(value) = arg
                    .strip_prefix("--resume=")
                    .or_else(|| arg.strip_prefix("--session-id="))
                {
                    if is_valid_uuid(value) {
                        candidates.insert(value.to_string());
                    } else {
                        invalid = true;
                    }
                } else if arg == "resume" {
                    match args.get(index + 1) {
                        // `--last` selects the newest history without naming a
                        // session and is therefore not live evidence.
                        Some(value) if value.starts_with('-') => {}
                        Some(value) if is_valid_uuid(value) => {
                            candidates.insert(value.clone());
                            index += 1;
                        }
                        Some(_) => invalid = true,
                        None => {}
                    }
                }
            }
            _ => {}
        }
        index += 1;
    }
    if candidates.len() > 1 {
        return (
            None,
            Some(DiscoveryUnavailableReason::ConflictingSessionIdentifiers),
        );
    }
    if !invalid && let Some(value) = candidates.into_iter().next() {
        return (
            Some(SessionIdentifier {
                kind: SessionIdentifierKind::SessionId,
                value,
                source: SessionIdentifierSource::CommandLineExplicit,
            }),
            None,
        );
    }
    (
        None,
        Some(if invalid {
            DiscoveryUnavailableReason::InvalidSessionIdentifier
        } else {
            DiscoveryUnavailableReason::NoExplicitSessionIdentifier
        }),
    )
}

fn current_platform() -> DiscoveryPlatform {
    #[cfg(windows)]
    {
        DiscoveryPlatform::Windows
    }
    #[cfg(target_os = "linux")]
    {
        DiscoveryPlatform::Linux
    }
    #[cfg(target_os = "macos")]
    {
        DiscoveryPlatform::MacOs
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        DiscoveryPlatform::Unsupported
    }
}

fn platform_snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
    platform::snapshot()
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    fn boot_time_ms() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        for line in stat.lines() {
            if let Some(value) = line.strip_prefix("btime ")
                && let Ok(seconds) = value.trim().parse::<u64>()
            {
                return seconds.checked_mul(1_000);
            }
        }
        None
    }

    fn clock_ticks() -> Option<u64> {
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        (ticks > 0).then_some(ticks as u64)
    }

    fn parse_stat(text: &str) -> Option<(String, u32, u64)> {
        let open = text.find('(')?;
        let close = text.rfind(')')?;
        if close <= open {
            return None;
        }
        let comm = text.get(open + 1..close)?.to_string();
        let rest = text.get(close + 1..)?.trim();
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let parent_pid = fields.get(1)?.parse::<u32>().ok()?;
        let start_ticks = fields.get(19)?.parse::<u64>().ok()?;
        Some((comm, parent_pid, start_ticks))
    }

    fn read_stat(pid: u32) -> Option<(String, u32, u64)> {
        let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        parse_stat(&text)
    }

    fn read_comm(pid: u32) -> Option<String> {
        let text = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        let value = text.trim();
        (!value.is_empty()).then(|| value.to_string())
    }

    fn read_exe_name(pid: u32) -> Option<String> {
        let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        path.file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
    }

    fn read_cwd(pid: u32) -> Option<String> {
        let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
        path.into_os_string().into_string().ok()
    }

    fn read_command_line(pid: u32) -> Option<Vec<String>> {
        let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        if bytes.is_empty() || bytes.len() > MAX_COMMAND_LINE_BYTES {
            return None;
        }
        let mut args = Vec::new();
        for raw in bytes.split(|byte| *byte == 0) {
            if raw.is_empty() {
                continue;
            }
            let value = std::str::from_utf8(raw).ok()?;
            if value.chars().any(char::is_control) {
                return None;
            }
            args.push(value.to_string());
        }
        (!args.is_empty()).then_some(args)
    }

    fn inspect_candidate(name: &str) -> bool {
        matches!(
            normalized_executable(name).as_str(),
            "claude" | "claude-code" | "codex" | "node" | "nodejs" | "bun"
        )
    }

    pub(super) fn snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
        let boot_time_ms =
            boot_time_ms().ok_or(DiscoveryUnavailableReason::ProcessEnumerationFailed)?;
        let clock_ticks =
            clock_ticks().ok_or(DiscoveryUnavailableReason::ProcessEnumerationFailed)?;
        let entries = std::fs::read_dir("/proc")
            .map_err(|_| DiscoveryUnavailableReason::ProcessEnumerationFailed)?;
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
                continue;
            };
            if let Ok(pid) = name.parse::<u32>()
                && pid > 0
            {
                pids.push(pid);
            }
            if pids.len() > MAX_PROCESSES {
                return Err(DiscoveryUnavailableReason::ProcessLimitExceeded);
            }
        }
        pids.sort_unstable();
        let mut observed = Vec::with_capacity(pids.len());
        for pid in pids {
            let Some((stat_comm, parent_pid, start_ticks)) = read_stat(pid) else {
                continue;
            };
            let comm = read_comm(pid).unwrap_or(stat_comm);
            let exe = read_exe_name(pid).unwrap_or_else(|| comm.clone());
            let started_at_ms =
                boot_time_ms.checked_add(start_ticks.saturating_mul(1_000) / clock_ticks);
            let (cwd, command_line) = if inspect_candidate(&comm) || inspect_candidate(&exe) {
                (read_cwd(pid), read_command_line(pid))
            } else {
                (None, None)
            };
            observed.push(ObservedProcess {
                pid,
                parent_pid: (parent_pid != 0).then_some(parent_pid),
                executable: exe,
                started_at_ms,
                cwd,
                command_line,
            });
        }
        Ok(observed)
    }
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
    use windows_sys::Win32::Foundation::{
        CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree, UNICODE_STRING,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS, Toolhelp32ReadProcessMemory,
    };
    use windows_sys::Win32::System::Threading::{
        IsWow64Process, OpenProcess, PEB, PROCESS_BASIC_INFORMATION,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    const MAX_UNICODE_BYTES: usize = 64 * 1024;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    #[repr(C)]
    #[allow(dead_code)] // Mirrors RTL_USER_PROCESS_PARAMETERS for remote reads.
    struct ProcessParameters {
        maximum_length: u32,
        length: u32,
        flags: u32,
        debug_flags: u32,
        console_handle: *mut c_void,
        console_flags: u32,
        _padding: u32,
        standard_input: *mut c_void,
        standard_output: *mut c_void,
        standard_error: *mut c_void,
        current_directory_dos_path: UNICODE_STRING,
        current_directory_handle: *mut c_void,
        dll_path: UNICODE_STRING,
        image_path_name: UNICODE_STRING,
        command_line: UNICODE_STRING,
    }

    fn wide_slice_to_string(value: &[u16]) -> String {
        let length = value
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(value.len());
        String::from_utf16_lossy(&value[..length])
    }

    fn read_remote(pid: u32, address: *const c_void, buffer: &mut [u8]) -> bool {
        if buffer.is_empty() {
            return true;
        }
        let mut read = 0_usize;
        let ok = unsafe {
            Toolhelp32ReadProcessMemory(
                pid,
                address,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut read,
            )
        };
        ok != 0 && read == buffer.len()
    }

    fn read_unicode(pid: u32, value: &UNICODE_STRING, max_bytes: usize) -> Option<String> {
        let length = usize::from(value.Length);
        if value.Buffer.is_null()
            || length == 0
            || length % 2 != 0
            || length > usize::from(value.MaximumLength)
            || length > max_bytes
        {
            return None;
        }
        let mut bytes = vec![0_u8; length];
        if !read_remote(pid, value.Buffer.cast::<c_void>(), &mut bytes) {
            return None;
        }
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_ne_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units)
            .ok()
            .filter(|text| !text.is_empty())
    }

    fn split_command_line(command_line: &str) -> Option<Vec<String>> {
        if command_line.len() > MAX_COMMAND_LINE_BYTES {
            return None;
        }
        let wide: Vec<u16> = command_line
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut argc = 0_i32;
        let argv = unsafe { CommandLineToArgvW(wide.as_ptr(), &mut argc) };
        if argv.is_null() || argc <= 0 {
            if !argv.is_null() {
                unsafe {
                    LocalFree(argv.cast());
                }
            }
            return None;
        }
        let result = (|| {
            let mut args = Vec::with_capacity(argc as usize);
            for index in 0..argc as usize {
                let pointer = unsafe { *argv.add(index) };
                if pointer.is_null() {
                    return None;
                }
                let mut length = 0_usize;
                while length < MAX_COMMAND_LINE_BYTES / 2 && unsafe { *pointer.add(length) } != 0 {
                    length += 1;
                }
                if length == MAX_COMMAND_LINE_BYTES / 2 {
                    return None;
                }
                let units = unsafe { std::slice::from_raw_parts(pointer, length) };
                let value = String::from_utf16(units).ok()?;
                if value.chars().any(char::is_control) {
                    return None;
                }
                args.push(value);
            }
            (!args.is_empty()).then_some(args)
        })();
        unsafe {
            LocalFree(argv.cast());
        }
        result
    }

    fn process_details(pid: u32) -> (Option<String>, Option<Vec<String>>) {
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return (None, None);
        }
        let handle = OwnedHandle(handle);
        let mut wow64 = 0_i32;
        if unsafe { IsWow64Process(handle.0, &mut wow64) } == 0 || wow64 != 0 {
            return (None, None);
        }
        let mut basic = PROCESS_BASIC_INFORMATION::default();
        let mut returned = 0_u32;
        let status = unsafe {
            NtQueryInformationProcess(
                handle.0,
                ProcessBasicInformation,
                (&mut basic as *mut PROCESS_BASIC_INFORMATION).cast(),
                size_of::<PROCESS_BASIC_INFORMATION>() as u32,
                &mut returned,
            )
        };
        if status < 0 || basic.PebBaseAddress.is_null() {
            return (None, None);
        }
        let mut peb = PEB::default();
        if !read_remote(pid, basic.PebBaseAddress.cast::<c_void>(), unsafe {
            std::slice::from_raw_parts_mut((&mut peb as *mut PEB).cast::<u8>(), size_of::<PEB>())
        }) || peb.ProcessParameters.is_null()
        {
            return (None, None);
        }
        let mut parameters: ProcessParameters = unsafe { std::mem::zeroed() };
        if !read_remote(pid, peb.ProcessParameters.cast::<c_void>(), unsafe {
            std::slice::from_raw_parts_mut(
                (&mut parameters as *mut ProcessParameters).cast::<u8>(),
                size_of::<ProcessParameters>(),
            )
        }) {
            return (None, None);
        }
        let cwd = read_unicode(
            pid,
            &parameters.current_directory_dos_path,
            MAX_CWD_CHARS * 2,
        );
        let command_line = read_unicode(pid, &parameters.command_line, MAX_UNICODE_BYTES)
            .and_then(|raw| split_command_line(&raw));
        (cwd, command_line)
    }

    fn inspect_candidate(name: &str) -> bool {
        matches!(
            normalized_executable(name).as_str(),
            "claude" | "claude-code" | "codex" | "node" | "nodejs" | "bun"
        )
    }

    pub(super) fn snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(DiscoveryUnavailableReason::ProcessEnumerationFailed);
        }
        let handle = OwnedHandle(handle);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(handle.0, &mut entry) } == 0 {
            return Err(DiscoveryUnavailableReason::ProcessEnumerationFailed);
        }
        let mut basic = Vec::new();
        loop {
            if basic.len() >= MAX_PROCESSES {
                return Err(DiscoveryUnavailableReason::ProcessLimitExceeded);
            }
            let executable = wide_slice_to_string(&entry.szExeFile);
            if entry.th32ProcessID != 0 && !executable.is_empty() {
                basic.push((entry.th32ProcessID, entry.th32ParentProcessID, executable));
            }
            if unsafe { Process32NextW(handle.0, &mut entry) } == 0 {
                break;
            }
        }
        let mut observed = Vec::with_capacity(basic.len());
        for (pid, parent_pid, executable) in basic {
            let started_at_ms = crate::resource_usage::process_birth(pid);
            let (cwd, command_line) = if inspect_candidate(&executable) {
                process_details(pid)
            } else {
                (None, None)
            };
            observed.push(ObservedProcess {
                pid,
                parent_pid: (parent_pid != 0).then_some(parent_pid),
                executable,
                started_at_ms,
                cwd,
                command_line,
            });
        }
        Ok(observed)
    }
}

#[cfg(all(windows, not(target_pointer_width = "64")))]
mod platform {
    use super::*;

    pub(super) fn snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
        Err(DiscoveryUnavailableReason::PlatformUnsupported)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;

    const PROCARGS_HEADER_BYTES: usize = std::mem::size_of::<i32>();
    const PROCARGS_EXECUTABLE_BYTES: usize = 4096;

    fn macos_path_to_string(raw: &[libc::c_char]) -> Option<String> {
        let length = raw
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(raw.len());
        if length == 0 {
            return None;
        }
        let bytes: Vec<u8> = raw[..length].iter().map(|value| *value as u8).collect();
        let value = String::from_utf8(bytes).ok()?;
        if value.is_empty() || value.chars().any(char::is_control) {
            return None;
        }
        Some(value)
    }

    fn vnode_path_to_string(raw: &[[libc::c_char; 32]]) -> Option<String> {
        let mut bytes = Vec::with_capacity(raw.len() * 32);
        for chunk in raw {
            for value in chunk {
                if *value == 0 {
                    return parse_path_bytes(&bytes);
                }
                bytes.push(*value as u8);
            }
        }
        parse_path_bytes(&bytes)
    }

    fn parse_path_bytes(bytes: &[u8]) -> Option<String> {
        if bytes.is_empty() {
            return None;
        }
        let value = String::from_utf8(bytes.to_vec()).ok()?;
        if value.is_empty() || value.chars().any(char::is_control) {
            return None;
        }
        Some(value)
    }

    fn command_line_from_procargs(raw: &[u8]) -> Option<Vec<String>> {
        if raw.len() < PROCARGS_HEADER_BYTES || raw.len() > MAX_COMMAND_LINE_BYTES {
            return None;
        }
        let argc = i32::from_ne_bytes(raw[..PROCARGS_HEADER_BYTES].try_into().ok()?);
        let argc = usize::try_from(argc).ok()?;
        if argc == 0 || argc > raw.len() {
            return None;
        }
        let mut offset = PROCARGS_HEADER_BYTES;
        let executable_end = offset
            .checked_add(PROCARGS_EXECUTABLE_BYTES)
            .map(|end| end.min(raw.len()))
            .filter(|end| *end > offset)?;
        let nul = raw[offset..executable_end]
            .iter()
            .position(|byte| *byte == 0)?;
        offset += nul;
        while offset < raw.len() && raw[offset] == 0 {
            offset += 1;
        }
        let mut args = Vec::with_capacity(argc);
        while args.len() < argc && offset < raw.len() {
            let end = raw[offset..]
                .iter()
                .position(|byte| *byte == 0)
                .map(|length| offset + length)?;
            let value = parse_path_bytes(&raw[offset..end])?;
            args.push(value);
            offset = end.saturating_add(1);
        }
        (args.len() == argc).then_some(args)
    }

    fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
        let pid = i32::try_from(pid).ok()?;
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = i32::try_from(std::mem::size_of_val(&info)).ok()?;
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                std::ptr::from_mut(&mut info).cast(),
                size,
            )
        };
        (written == size && info.pbi_status != libc::SZOMB).then_some(info)
    }

    fn executable_path(pid: u32) -> Option<String> {
        let pid = i32::try_from(pid).ok()?;
        let mut raw = [0_i8; PROCARGS_EXECUTABLE_BYTES];
        let written = unsafe {
            libc::proc_pidpath(pid, raw.as_mut_ptr().cast(), u32::try_from(raw.len()).ok()?)
        };
        if written <= 0 || usize::try_from(written).ok()? > raw.len() {
            return None;
        }
        let length = usize::try_from(written).ok()?;
        let end = raw[..length]
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(length);
        let bytes: Vec<u8> = raw[..end].iter().map(|value| *value as u8).collect();
        parse_path_bytes(&bytes).map(|path| executable_basename(&path))
    }

    fn current_directory(pid: u32) -> Option<String> {
        let pid = i32::try_from(pid).ok()?;
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = i32::try_from(std::mem::size_of_val(&info)).ok()?;
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                std::ptr::from_mut(&mut info).cast(),
                size,
            )
        };
        if written == size {
            vnode_path_to_string(&info.pvi_cdir.vip_path)
        } else {
            None
        }
    }

    fn argument_maximum() -> Option<usize> {
        let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
        let mut size = std::mem::size_of::<i32>();
        let mut value = 0_i32;
        let result = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len().try_into().ok()?,
                std::ptr::from_mut(&mut value).cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result == 0
            && size == std::mem::size_of::<i32>()
            && value > 0
            && let Ok(value) = usize::try_from(value)
        {
            Some(value)
        } else {
            None
        }
    }

    fn command_line(pid: u32) -> Option<Vec<String>> {
        let pid = i32::try_from(pid).ok()?;
        let argmax = argument_maximum()?;
        if argmax < PROCARGS_HEADER_BYTES {
            return None;
        }
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size = argmax.min(MAX_COMMAND_LINE_BYTES);
        let mut raw = vec![0_u8; size];
        let result = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len().try_into().ok()?,
                raw.as_mut_ptr().cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result != 0 || size < PROCARGS_HEADER_BYTES {
            return None;
        }
        raw.truncate(size);
        command_line_from_procargs(&raw)
    }

    fn inspect_candidate(name: &str) -> bool {
        matches!(
            normalized_executable(name).as_str(),
            "claude" | "claude-code" | "codex" | "node" | "nodejs" | "bun"
        )
    }

    fn enumerate_pids(limit: usize) -> Result<Vec<u32>, DiscoveryUnavailableReason> {
        let mut pids = vec![0_i32; limit];
        let bytes = i32::try_from(std::mem::size_of_val(pids.as_slice()))
            .map_err(|_| DiscoveryUnavailableReason::ProcessEnumerationFailed)?;
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        if count <= 0 {
            return Err(DiscoveryUnavailableReason::ProcessEnumerationFailed);
        }
        let count = usize::try_from(count)
            .map_err(|_| DiscoveryUnavailableReason::ProcessEnumerationFailed)?;
        if count >= limit {
            return Err(DiscoveryUnavailableReason::ProcessLimitExceeded);
        }
        let mut result: Vec<u32> = pids
            .into_iter()
            .take(count)
            .filter(|pid| *pid > 0)
            .map(|pid| pid as u32)
            .collect();
        result.sort_unstable();
        result.dedup();
        Ok(result)
    }

    pub(super) fn snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
        let pids = enumerate_pids(MAX_PROCESSES)?;
        let mut observed = Vec::with_capacity(pids.len());
        for pid in pids {
            let Some(info) = bsd_info(pid) else {
                continue;
            };
            let started_at_ms = crate::resource_usage::macos_process_started_at_ms(
                info.pbi_start_tvsec,
                info.pbi_start_tvusec,
            );
            let executable = executable_path(pid)
                .or_else(|| macos_path_to_string(&info.pbi_name))
                .or_else(|| macos_path_to_string(&info.pbi_comm));
            let Some(executable) = executable else {
                continue;
            };
            let (cwd, command_line) = if inspect_candidate(&executable) {
                (current_directory(pid), command_line(pid))
            } else {
                (None, None)
            };
            observed.push(ObservedProcess {
                pid,
                parent_pid: (info.pbi_ppid != 0).then_some(info.pbi_ppid),
                executable,
                started_at_ms,
                cwd,
                command_line,
            });
        }
        Ok(observed)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn procargs_fixture(args: &[&str]) -> Vec<u8> {
            let mut raw = Vec::new();
            raw.extend_from_slice(&i32::try_from(args.len()).unwrap().to_ne_bytes());
            let executable = args.first().copied().unwrap_or("/usr/bin/node");
            raw.extend_from_slice(executable.as_bytes());
            raw.push(0);
            while raw.len() < PROCARGS_HEADER_BYTES + PROCARGS_EXECUTABLE_BYTES {
                raw.push(0);
            }
            for arg in args {
                raw.extend_from_slice(arg.as_bytes());
                raw.push(0);
            }
            raw
        }

        #[test]
        fn procargs_parser_reads_exact_argument_count() {
            let raw = procargs_fixture(&[
                "/usr/local/bin/node",
                "/opt/lib/node_modules/@openai/codex/bin/codex.js",
                "resume",
                "33333333-3333-4333-8333-333333333333",
            ]);
            assert_eq!(
                command_line_from_procargs(&raw),
                Some(vec![
                    "/usr/local/bin/node".to_string(),
                    "/opt/lib/node_modules/@openai/codex/bin/codex.js".to_string(),
                    "resume".to_string(),
                    "33333333-3333-4333-8333-333333333333".to_string(),
                ])
            );
        }

        #[test]
        fn procargs_parser_preserves_node_wrapper_evidence() {
            let raw = procargs_fixture(&[
                "node",
                "/opt/lib/node_modules/@openai/codex/bin/codex.js",
                "resume",
                "33333333-3333-4333-8333-333333333333",
            ]);
            let args = command_line_from_procargs(&raw).expect("parse procargs");
            assert_eq!(detect_tool("node", Some(&args)), Some("codex"));
        }

        #[test]
        fn procargs_parser_rejects_truncated_or_non_utf8_input() {
            let too_short = [0_u8; 3];
            assert_eq!(command_line_from_procargs(&too_short), None);

            let mut short = Vec::new();
            short.extend_from_slice(&2_i32.to_ne_bytes());
            short.extend_from_slice(b"/usr/bin/claude\0");
            short.extend_from_slice(b"claude\0--resume\0");
            assert_eq!(
                command_line_from_procargs(&short),
                Some(vec!["claude".to_string(), "--resume".to_string()])
            );

            let mut truncated = procargs_fixture(&["/usr/bin/claude", "--resume"]);
            truncated.truncate(PROCARGS_HEADER_BYTES + PROCARGS_EXECUTABLE_BYTES + 4);
            assert_eq!(command_line_from_procargs(&truncated), None);

            let mut non_utf8 = procargs_fixture(&["/usr/bin/claude", "--resume"]);
            non_utf8[PROCARGS_HEADER_BYTES + PROCARGS_EXECUTABLE_BYTES] = 0xff;
            assert_eq!(command_line_from_procargs(&non_utf8), None);
        }

        #[test]
        fn vnode_path_conversion_handles_fixed_buffer_layout() {
            let mut raw = [[0_i8; 32]; 32];
            for (index, byte) in b"/tmp/agentterm".iter().enumerate() {
                raw[index / 32][index % 32] = *byte as i8;
            }
            assert_eq!(
                vnode_path_to_string(&raw).as_deref(),
                Some("/tmp/agentterm")
            );
        }

        #[test]
        fn managed_process_birth_matches_external_snapshot_start_time() {
            let mut child = std::process::Command::new("/bin/sleep")
                .arg("10")
                .spawn()
                .expect("spawn sleep fixture");
            let pid = child.id();
            let info = bsd_info(pid).expect("managed child must have BSD info");
            let snapshot_started_at_ms = crate::resource_usage::macos_process_started_at_ms(
                info.pbi_start_tvsec,
                info.pbi_start_tvusec,
            );
            let identity_started_at_ms = crate::resource_usage::process_birth(pid);
            child.kill().expect("kill sleep fixture");
            child.wait().expect("reap sleep fixture");
            assert!(snapshot_started_at_ms.is_some());
            assert_eq!(identity_started_at_ms, snapshot_started_at_ms);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;

    pub(super) fn snapshot() -> Result<Vec<ObservedProcess>, DiscoveryUnavailableReason> {
        Err(DiscoveryUnavailableReason::PlatformUnsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_1: &str = "11111111-1111-4111-8111-111111111111";
    const CLAUDE_2: &str = "22222222-2222-4222-8222-222222222222";
    const CODEX_1: &str = "33333333-3333-4333-8333-333333333333";

    fn managed(
        runtime: ManagedRuntimeKind,
        session_id: &str,
        tool_id: &str,
        pid: u32,
        started_at_ms: Option<u64>,
    ) -> ManagedProcessIdentity {
        ManagedProcessIdentity {
            runtime,
            session_id: session_id.to_string(),
            tool_id: tool_id.to_string(),
            pid,
            started_at_ms,
        }
    }

    fn process(
        pid: u32,
        parent_pid: Option<u32>,
        executable: &str,
        started: u64,
    ) -> ObservedProcess {
        ObservedProcess::new(pid, parent_pid, executable, Some(started))
    }

    fn discover(
        managed: Vec<ManagedProcessIdentity>,
        processes: Vec<ObservedProcess>,
    ) -> ExternalSessionDiscovery {
        discover_from_parts(50, DiscoveryPlatform::Windows, Ok(managed), Ok(processes))
    }

    #[test]
    fn excludes_local_acp_and_daemon_trees_including_cli_descendants() {
        let mut local_claude = process(120, Some(110), "claude.exe", 1_200);
        local_claude.cwd = Some("E:\\managed-local".to_string());
        local_claude.command_line = Some(vec![
            "claude.exe".to_string(),
            "--session-id".to_string(),
            CLAUDE_1.to_string(),
        ]);
        let mut daemon_codex = process(220, Some(210), "codex.exe", 2_200);
        daemon_codex.cwd = Some("E:\\managed-daemon".to_string());
        daemon_codex.command_line = Some(vec![
            "codex.exe".to_string(),
            "resume".to_string(),
            CODEX_1.to_string(),
        ]);
        let mut acp_claude = process(320, None, "claude.exe", 3_200);
        acp_claude.command_line = Some(vec!["claude.exe".to_string()]);
        let mut external = process(420, Some(410), "claude.exe", 4_200);
        external.cwd = Some("E:\\external".to_string());
        external.command_line = Some(vec![
            "claude.exe".to_string(),
            "--resume".to_string(),
            CLAUDE_2.to_string(),
        ]);
        let result = discover(
            vec![
                managed(
                    ManagedRuntimeKind::LocalPty,
                    "pt-local",
                    "claude",
                    110,
                    Some(1_100),
                ),
                managed(
                    ManagedRuntimeKind::Daemon,
                    "pt-daemon",
                    "codex",
                    210,
                    Some(2_100),
                ),
                managed(
                    ManagedRuntimeKind::Acp,
                    "pt-acp",
                    "claude",
                    320,
                    Some(3_200),
                ),
            ],
            vec![
                process(110, None, "cmd.exe", 1_100),
                local_claude,
                process(210, None, "cmd.exe", 2_100),
                daemon_codex,
                acp_claude,
                process(410, None, "explorer.exe", 4_100),
                external,
            ],
        );
        assert!(result.available);
        assert_eq!(result.sessions.len(), 1);
        assert_eq!(result.sessions[0].pid, 420);
        assert_eq!(
            result
                .sessions
                .iter()
                .map(|session| session.source)
                .collect::<Vec<_>>(),
            vec![SessionSource::ExternalAlive]
        );
        assert_eq!(result.excluded_managed.len(), 3);
        let runtimes = result
            .excluded_managed
            .iter()
            .map(|entry| (entry.runtime, entry.covered_descendants))
            .collect::<Vec<_>>();
        assert!(runtimes.contains(&(ManagedRuntimeKind::LocalPty, 1)));
        assert!(runtimes.contains(&(ManagedRuntimeKind::Acp, 0)));
        assert!(runtimes.contains(&(ManagedRuntimeKind::Daemon, 1)));
    }

    #[test]
    fn reused_pid_does_not_hide_a_new_external_process_and_parent_failure_is_explicit() {
        let mut external = process(700, Some(699), "codex.exe", 7_000);
        external.command_line = Some(vec!["codex.exe".to_string()]);
        let result = discover(
            vec![managed(
                ManagedRuntimeKind::LocalPty,
                "stale",
                "codex",
                700,
                Some(6_000),
            )],
            vec![external],
        );
        assert_eq!(result.sessions.len(), 1);
        assert_eq!(result.sessions[0].pid, 700);
        assert!(result.excluded_managed.is_empty());
        assert!(!result.sessions[0].parent_relationship_verified);
        assert_eq!(
            result.sessions[0].parent_unavailable_reason,
            Some(DiscoveryUnavailableReason::ParentNotObserved)
        );
    }

    #[test]
    fn missing_managed_start_times_do_not_hide_a_possible_external_pid_reuse() {
        let mut child_of_expected_missing_root = process(710, Some(700), "claude.exe", 1_100);
        child_of_expected_missing_root.command_line = Some(vec!["claude.exe".to_string()]);
        let root_without_actual_time = ObservedProcess::new(720, None, "codex.exe", None);
        let mut child_of_actual_missing_root = process(721, Some(720), "claude.exe", 7_210);
        child_of_actual_missing_root.command_line = Some(vec!["claude.exe".to_string()]);
        let result = discover(
            vec![
                managed(
                    ManagedRuntimeKind::LocalPty,
                    "missing-expected",
                    "claude",
                    700,
                    None,
                ),
                managed(
                    ManagedRuntimeKind::LocalPty,
                    "missing-actual",
                    "codex",
                    720,
                    Some(7_200),
                ),
            ],
            vec![
                process(700, None, "cmd.exe", 1_000),
                child_of_expected_missing_root,
                root_without_actual_time,
                child_of_actual_missing_root,
            ],
        );
        let by_pid: BTreeMap<u32, &ExternalSession> = result
            .sessions
            .iter()
            .map(|session| (session.pid, session))
            .collect();
        assert!(by_pid.contains_key(&710));
        assert!(by_pid.contains_key(&720));
        assert!(by_pid.contains_key(&721));
        assert!(result.excluded_managed.is_empty());
    }

    #[test]
    fn managed_descendants_require_complete_nonreversed_start_times() {
        let mut child_without_time = process(120, Some(110), "cmd.exe", 0);
        child_without_time.started_at_ms = None;
        let grandchild_via_unknown_parent = process(130, Some(120), "claude.exe", 1_300);
        let mut completed_child = process(140, Some(110), "cmd.exe", 1_200);
        completed_child.command_line = Some(vec!["cmd.exe".to_string()]);
        let inverted_grandchild = process(150, Some(140), "claude.exe", 1_100);
        let result = discover(
            vec![managed(
                ManagedRuntimeKind::LocalPty,
                "root",
                "cmd",
                110,
                Some(1_100),
            )],
            vec![
                process(110, None, "cmd.exe", 1_100),
                child_without_time,
                grandchild_via_unknown_parent,
                completed_child,
                inverted_grandchild,
            ],
        );
        assert_eq!(
            result
                .sessions
                .iter()
                .map(|session| session.pid)
                .collect::<Vec<_>>(),
            vec![150, 130]
        );
        assert_eq!(result.excluded_managed.len(), 1);
        assert_eq!(result.excluded_managed[0].covered_descendants, 1);
    }

    #[test]
    fn missing_and_inverted_parent_times_fail_closed() {
        let missing = ObservedProcess::new(20, Some(10), "claude.exe", Some(200));
        let mut parent_without_time = process(10, None, "cmd.exe", 100);
        parent_without_time.started_at_ms = None;
        let child_without_parent_time = process(21, Some(10), "claude.exe", 210);
        let inverted_parent = process(30, None, "cmd.exe", 400);
        let inverted_child = process(31, Some(30), "codex.exe", 300);
        let mut first = process(40, Some(400), "claude.exe", 500);
        first.command_line = Some(vec!["claude.exe".to_string()]);
        let result = discover(
            vec![],
            vec![
                missing,
                parent_without_time,
                child_without_parent_time,
                inverted_parent,
                inverted_child,
                first,
            ],
        );
        let by_pid: BTreeMap<u32, &ExternalSession> = result
            .sessions
            .iter()
            .map(|session| (session.pid, session))
            .collect();
        assert_eq!(
            by_pid[&20].parent_unavailable_reason,
            Some(DiscoveryUnavailableReason::ParentStartTimeUnavailable)
        );
        assert_eq!(
            by_pid[&21].parent_unavailable_reason,
            Some(DiscoveryUnavailableReason::ParentStartTimeUnavailable)
        );
        assert_eq!(
            by_pid[&31].parent_unavailable_reason,
            Some(DiscoveryUnavailableReason::ParentStartedAfterChild)
        );
        assert_eq!(
            by_pid[&40].parent_unavailable_reason,
            Some(DiscoveryUnavailableReason::ParentNotObserved)
        );
    }

    #[test]
    fn only_explicit_valid_identifiers_are_kept_and_conflicts_fail_closed() {
        let mut claude = process(10, None, "claude.exe", 100);
        claude.command_line = Some(vec![
            "claude.exe".to_string(),
            "--resume".to_string(),
            CLAUDE_1.to_string(),
        ]);
        let mut codex = process(20, None, "codex.exe", 200);
        codex.command_line = Some(vec![
            "codex.exe".to_string(),
            "exec".to_string(),
            "resume".to_string(),
            CODEX_1.to_string(),
        ]);
        let mut none = process(30, None, "claude.exe", 300);
        none.command_line = Some(vec!["claude.exe".to_string()]);
        let mut conflict = process(40, None, "claude.exe", 400);
        conflict.command_line = Some(vec![
            "claude.exe".to_string(),
            "--resume".to_string(),
            CLAUDE_1.to_string(),
            "--session-id".to_string(),
            CLAUDE_2.to_string(),
        ]);
        let mut last = process(50, None, "codex.exe", 500);
        last.command_line = Some(vec![
            "codex.exe".to_string(),
            "resume".to_string(),
            "--last".to_string(),
        ]);
        let result = discover(vec![], vec![claude, codex, none, conflict, last]);
        let by_pid: BTreeMap<u32, &ExternalSession> = result
            .sessions
            .iter()
            .map(|session| (session.pid, session))
            .collect();
        assert_eq!(
            by_pid[&10].session_identifier,
            Some(SessionIdentifier {
                kind: SessionIdentifierKind::SessionId,
                value: CLAUDE_1.to_string(),
                source: SessionIdentifierSource::CommandLineExplicit,
            })
        );
        assert_eq!(
            by_pid[&20]
                .session_identifier
                .as_ref()
                .map(|identifier| identifier.value.as_str()),
            Some(CODEX_1)
        );
        assert_eq!(
            by_pid[&30].session_identifier_unavailable_reason,
            Some(DiscoveryUnavailableReason::NoExplicitSessionIdentifier)
        );
        assert_eq!(
            by_pid[&40].session_identifier_unavailable_reason,
            Some(DiscoveryUnavailableReason::ConflictingSessionIdentifiers)
        );
        assert_eq!(
            by_pid[&50].session_identifier_unavailable_reason,
            Some(DiscoveryUnavailableReason::NoExplicitSessionIdentifier)
        );
    }

    #[test]
    fn unavailable_fields_use_fixed_reasons_without_guessing_terminal_or_history() {
        let external = ObservedProcess::new(10, None, "claude.exe", None);
        let result = discover(vec![], vec![external]);
        let session = &result.sessions[0];
        assert_eq!(session.cwd, None);
        assert_eq!(
            session.cwd_unavailable_reason,
            Some(DiscoveryUnavailableReason::CwdUnavailable)
        );
        assert_eq!(session.started_at_ms, None);
        assert_eq!(
            session.started_at_unavailable_reason,
            Some(DiscoveryUnavailableReason::ProcessStartTimeUnavailable)
        );
        assert_eq!(
            session.session_identifier_unavailable_reason,
            Some(DiscoveryUnavailableReason::CommandLineUnavailable)
        );
        assert_eq!(session.terminal_window, None);
        assert_eq!(session.terminal_session, None);
        assert_eq!(
            session.terminal_unavailable_reason,
            Some(DiscoveryUnavailableReason::TerminalNotReliablyDiscoverable)
        );
        assert_eq!(session.source, SessionSource::ExternalAlive);
    }

    #[test]
    fn stable_sort_and_refresh_drop_exited_processes() {
        let mut first = process(20, None, "codex.exe", 200);
        first.command_line = Some(vec!["codex.exe".to_string()]);
        let mut second = process(10, None, "claude.exe", 200);
        second.command_line = Some(vec!["claude.exe".to_string()]);
        let result = discover(vec![], vec![first.clone(), second.clone()]);
        assert_eq!(
            result
                .sessions
                .iter()
                .map(|session| session.pid)
                .collect::<Vec<_>>(),
            vec![10, 20]
        );
        let refreshed = discover(vec![], vec![first]);
        assert_eq!(
            refreshed
                .sessions
                .iter()
                .map(|session| session.pid)
                .collect::<Vec<_>>(),
            vec![20]
        );
    }

    #[test]
    fn node_wrappers_need_exact_cli_package_evidence() {
        let mut real = process(10, None, "node.exe", 100);
        real.command_line = Some(vec![
            "node.exe".to_string(),
            "C:\\Tools\\node_modules\\@anthropic-ai\\claude-code\\cli.js".to_string(),
        ]);
        let mut unrelated = process(20, None, "node.exe", 200);
        unrelated.command_line = Some(vec![
            "node.exe".to_string(),
            "E:\\work\\claude-code\\cli.js".to_string(),
        ]);
        let result = discover(vec![], vec![real, unrelated]);
        assert_eq!(result.sessions.len(), 1);
        assert_eq!(result.sessions[0].pid, 10);
        assert_eq!(result.sessions[0].tool_id, "claude");
    }

    #[test]
    fn macos_process_snapshot_is_available_and_keeps_managed_exclusions() {
        let macos =
            discover_from_parts(20, DiscoveryPlatform::MacOs, Ok(Vec::new()), Ok(Vec::new()));
        assert!(macos.available);
        assert_eq!(macos.platform, DiscoveryPlatform::MacOs);
        assert!(macos.sessions.is_empty());

        let mut macos_claude = process(25, Some(24), "/usr/local/bin/claude", 250);
        macos_claude.cwd = Some("/tmp/external".to_string());
        macos_claude.command_line = Some(vec![
            "claude".to_string(),
            "--resume".to_string(),
            CLAUDE_1.to_string(),
        ]);
        let macos_external = discover_from_parts(
            21,
            DiscoveryPlatform::MacOs,
            Ok(Vec::new()),
            Ok(vec![process(24, None, "/sbin/launchd", 200), macos_claude]),
        );
        assert!(macos_external.available);
        assert_eq!(macos_external.platform, DiscoveryPlatform::MacOs);
        assert_eq!(macos_external.sessions.len(), 1);
        assert_eq!(macos_external.sessions[0].pid, 25);
        assert_eq!(macos_external.sessions[0].executable, "claude");
        assert_eq!(
            macos_external.sessions[0]
                .session_identifier
                .as_ref()
                .map(|identifier| identifier.value.as_str()),
            Some(CLAUDE_1)
        );
        assert!(macos_external.sessions[0].parent_relationship_verified);

        let mut macos_managed_claude = process(31, Some(30), "/usr/local/bin/claude", 310);
        macos_managed_claude.command_line = Some(vec!["claude".to_string()]);
        let macos_managed = discover_from_parts(
            22,
            DiscoveryPlatform::MacOs,
            Ok(vec![managed(
                ManagedRuntimeKind::Daemon,
                "mac-daemon",
                "claude",
                30,
                Some(300),
            )]),
            Ok(vec![
                process(30, None, "/usr/local/bin/claude", 300),
                macos_managed_claude,
            ]),
        );
        assert!(macos_managed.available);
        assert!(macos_managed.sessions.is_empty());
        assert_eq!(macos_managed.excluded_managed.len(), 1);
        assert_eq!(macos_managed.excluded_managed[0].covered_descendants, 1);

        let macos_failure = discover_from_parts(
            23,
            DiscoveryPlatform::MacOs,
            Ok(Vec::new()),
            Err(DiscoveryUnavailableReason::ProcessEnumerationFailed),
        );
        assert!(!macos_failure.available);
        assert_eq!(
            macos_failure.unavailable_reason,
            Some(DiscoveryUnavailableReason::ProcessEnumerationFailed)
        );
    }

    #[test]
    fn unsupported_platform_and_identity_failures_are_whole_snapshot_unavailable() {
        let unsupported = discover_from_parts(
            20,
            DiscoveryPlatform::Unsupported,
            Ok(Vec::new()),
            Err(DiscoveryUnavailableReason::PlatformUnsupported),
        );
        assert!(!unsupported.available);
        assert_eq!(
            unsupported.unavailable_reason,
            Some(DiscoveryUnavailableReason::PlatformUnsupported)
        );
        assert!(unsupported.sessions.is_empty());

        let identity_failure = discover_from_parts(
            30,
            DiscoveryPlatform::Windows,
            Err(DiscoveryUnavailableReason::ManagedIdentityUnavailable),
            Ok(Vec::new()),
        );
        assert!(!identity_failure.available);
        assert_eq!(
            identity_failure.unavailable_reason,
            Some(DiscoveryUnavailableReason::ManagedIdentityUnavailable)
        );
        assert!(identity_failure.sessions.is_empty());
    }
}
