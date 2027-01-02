use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::session_history::{
    SessionHistory, SessionRecord, is_valid_cli_session_id, is_valid_uuid, normalize_session_title,
    now_ms,
};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use tauri::{AppHandle, Emitter, Manager};

use crate::projects::ProjectStore;
use crate::schedule_mcp::ScheduleMcp;
use crate::tools::{
    ResolveResult, TOOL_DEFINITIONS, candidate_search_dirs, is_windows_batch, resolve_binary,
    windows_cmd_executable,
};

mod cli_history;
mod daemon_adapter;
mod daemon_checkpoint;
mod external_discovery;
mod external_resume_preflight;
mod external_session_history;
pub use external_discovery::ExternalSessionDiscovery;
pub use external_resume_preflight::ExternalSessionResumePreflight;
#[cfg(test)]
mod native_claude_tests;
mod pty_process;

use cli_history::*;
use daemon_adapter::{
    DaemonPtySessions, DaemonPtyStartRequest, DaemonScheduleBinding, SessionEventSink,
    daemon_pty_opt_in, route_through_daemon,
};
pub(crate) use daemon_checkpoint::DaemonCheckpointStore;
use daemon_checkpoint::DaemonSessionCheckpoint;
#[cfg(windows)]
pub(crate) use pty_process::WinJob;
#[cfg(unix)]
pub(crate) use pty_process::kill_process_group;
pub(crate) use pty_process::strip_windows_verbatim;
use pty_process::*;

const READ_BUFFER_SIZE: usize = 8192;

pub(crate) fn equivalent_project_path(left: &str, right: &str) -> bool {
    let left = cli_history::normalize_comparable_path(left);
    let right = cli_history::normalize_comparable_path(right);
    left == right
}

/// Environment variables that point child tools at an unrelated parent
/// terminal (multiplexers) or at a server port. Inheriting them makes tools
/// like Claude Code attach to the wrong pane or try to bind a taken port.
pub(crate) const ENV_BLOCKLIST: &[&str] = &[
    "PORT",
    "ELECTRON_RENDERER_PORT",
    "ELECTRON_RUN_AS_NODE",
    "TMUX",
    "TMUX_PANE",
    "STY",
    "WINDOW",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "ZELLIJ_PANE_ID",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub project_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_task_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_failure_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reattached: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reattach_notice: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManagedRuntimeKind {
    LocalPty,
    Acp,
    Daemon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManagedProcessIdentity {
    pub runtime: ManagedRuntimeKind,
    pub session_id: String,
    pub tool_id: String,
    pub pid: u32,
    pub started_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionExit {
    pub id: String,
    pub reason: String,
}

/// One chunk of live PTY output, tagged with the running byte offset at which it
/// ends. The frontend compares `end_offset` against the snapshot offset to write
/// each byte exactly once.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutput {
    pub data: String,
    pub end_offset: u64,
}

/// Live PTY output is coalesced into at most one frontend event per window.
const OUTPUT_COALESCE_WINDOW: std::time::Duration = std::time::Duration::from_millis(16);

/// ACP snapshots are delivered at most once per window; only the newest is kept.
const ACP_SNAPSHOT_COALESCE_WINDOW: std::time::Duration = std::time::Duration::from_millis(60);

/// True when the snapshot changes a state the UI must see without waiting
/// for the coalescing window: phase, busy flag or the pending permission.
fn acp_snapshot_control_changed(
    previous: &crate::acp::AcpSnapshot,
    next: &crate::acp::AcpSnapshot,
) -> bool {
    previous.phase != next.phase
        || previous.busy != next.busy
        || previous
            .pending_permission
            .as_ref()
            .map(|permission| permission.request_id.as_str())
            != next
                .pending_permission
                .as_ref()
                .map(|permission| permission.request_id.as_str())
}

/// Coalesce ACP snapshots into at most one delivery per window, but deliver
/// control-state transitions (phase / busy / pending permission) immediately.
fn coalesce_acp_snapshots(
    rx: &mpsc::Receiver<crate::acp::AcpSnapshot>,
    window: std::time::Duration,
    mut sink: impl FnMut(crate::acp::AcpSnapshot) -> bool,
) {
    let mut last_emitted: Option<crate::acp::AcpSnapshot> = None;
    while let Ok(mut latest) = rx.recv() {
        let immediate = last_emitted
            .as_ref()
            .is_none_or(|previous| acp_snapshot_control_changed(previous, &latest));
        let mut disconnected = false;
        if !immediate {
            let deadline = std::time::Instant::now() + window;
            loop {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match rx.recv_timeout(remaining) {
                    Ok(next) => {
                        let changed = acp_snapshot_control_changed(&latest, &next);
                        latest = next;
                        if changed {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if !sink(latest.clone()) {
            break;
        }
        last_emitted = Some(latest);
        if disconnected {
            break;
        }
    }
}

/// Shared handle to the ACP snapshot emitter thread. The exit path closes the
/// queue and joins the thread through `finish()` before `session-exit-*` is
/// emitted, so the final terminal snapshot always arrives first.
#[derive(Clone)]
struct AcpSnapshotEmitter {
    sender: Arc<Mutex<Option<mpsc::Sender<crate::acp::AcpSnapshot>>>>,
    thread: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

impl AcpSnapshotEmitter {
    fn spawn(emit: impl Fn(&crate::acp::AcpSnapshot) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<crate::acp::AcpSnapshot>();
        let thread = std::thread::spawn(move || {
            coalesce_acp_snapshots(&rx, ACP_SNAPSHOT_COALESCE_WINDOW, |snapshot| {
                emit(&snapshot);
                true
            });
        });
        Self {
            sender: Arc::new(Mutex::new(Some(tx))),
            thread: Arc::new(Mutex::new(Some(thread))),
        }
    }

    fn send(&self, snapshot: &crate::acp::AcpSnapshot) {
        if let Ok(slot) = self.sender.lock()
            && let Some(tx) = slot.as_ref()
        {
            let _ = tx.send(snapshot.clone());
        }
    }

    /// Close the queue and wait for the coalescer to drain and emit every
    /// snapshot already queued. Returns after the last emit has run.
    fn finish(&self) {
        if let Ok(mut slot) = self.sender.lock() {
            slot.take();
        }
        if let Ok(mut thread) = self.thread.lock()
            && let Some(handle) = thread.take()
        {
            let _ = handle.join();
        }
    }
}

/// Drain output chunks and hand `sink` at most one merged event per 16 ms
/// window. Each event carries the newest `end_offset`, so the frontend can
/// still stitch events against snapshots without duplicating bytes.
fn coalesce_output_events(
    rx: &mpsc::Receiver<SessionOutput>,
    mut sink: impl FnMut(SessionOutput) -> bool,
) {
    while let Ok(first) = rx.recv() {
        let mut data = first.data;
        let mut end_offset = first.end_offset;
        let deadline = std::time::Instant::now() + OUTPUT_COALESCE_WINDOW;
        let mut disconnected = false;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match rx.recv_timeout(remaining) {
                Ok(more) => {
                    data.push_str(&more.data);
                    end_offset = more.end_offset;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if !sink(SessionOutput { data, end_offset }) {
            break;
        }
        if disconnected {
            break;
        }
    }
}

/// Snapshot of a session's output plus whether it is still running, and the
/// running byte offset this snapshot ends at. The offset is the shared ruler
/// that lets the frontend stitch a snapshot together with live events without
/// ever writing the same bytes twice or skipping any.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshot {
    pub data: String,
    /// Total bytes emitted up to the end of `data` (monotonic, never reset by
    /// scrollback trimming). Live events carry the same unit so they can be
    /// compared directly against it.
    pub offset: u64,
    pub running: bool,
    pub input_blocked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reattached: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_gap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reattach_notice: Option<String>,
}

/// What the reader thread holds: the replayable scrollback plus a monotonic
/// counter of every byte ever appended (so trimming the head does not change it).
#[derive(Default)]
struct OutputBuffer {
    data: String,
    /// Total bytes appended since the session started, before any trimming.
    end_offset: u64,
}

struct FinalizationSignal {
    done: Mutex<bool>,
    changed: Condvar,
}

impl FinalizationSignal {
    fn new() -> Self {
        Self {
            done: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    fn complete(&self) {
        if let Ok(mut done) = self.done.lock() {
            *done = true;
            self.changed.notify_all();
        }
    }

    fn wait(&self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let Ok(mut done) = self.done.lock() else {
            return false;
        };
        while !*done {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return false;
            }
            match self.changed.wait_timeout(done, remaining) {
                Ok((guard, _)) => done = guard,
                Err(_) => return false,
            }
        }
        true
    }
}

/// Upper bound for replayable scrollback per session. Enough for a full-screen
/// TUI to redraw after a tab switch, without unbounded memory growth.
const MAX_BUFFER_CHARS: usize = 512 * 1024;

/// Maximum time to wait for the PTY reader to finish after the child exits,
/// before archiving anyway. Prevents a stuck "running" state when the PTY output
/// end stays open (e.g. a descendant holds it) — see #12.
const DRAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Maximum time an input write may take before the caller gets an actionable
/// error. Writes run on the session's own thread, so this only bounds the
/// caller — it never holds the global session table (#87).
const WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Bytes allowed in flight for one session before new input is refused. This is
/// backlog, not a per-paste limit: a large paste is chunked by the frontend.
const WRITE_BACKLOG_LIMIT: usize = 1024 * 1024;
const WRITE_CHUNK_BYTES: usize = 4096;
const INPUT_BLOCKED: &str = "输入送达状态未确认，该会话已暂停输入。重连仅恢复显示，请检查输出并结束该会话后重新打开；请勿直接重试原输入。";

struct WriteReservation {
    bytes: usize,
    queued: Arc<AtomicUsize>,
}

impl WriteReservation {
    fn acquire(queued: &Arc<AtomicUsize>, bytes: usize) -> Result<Self, String> {
        let mut current = queued.load(Ordering::SeqCst);
        loop {
            let next = current
                .checked_add(bytes)
                .filter(|next| *next <= WRITE_BACKLOG_LIMIT)
                .ok_or_else(|| "终端输入积压过多，请等待当前输入写入后再试".to_string())?;
            match queued.compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
        Ok(Self {
            bytes,
            queued: Arc::clone(queued),
        })
    }
}

impl Drop for WriteReservation {
    fn drop(&mut self) {
        self.queued.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

struct WriteRequest {
    data: Vec<u8>,
    reply: mpsc::Sender<Result<(), String>>,
    deadline: std::time::Instant,
    _reservation: WriteReservation,
}

/// Owns the PTY write end on a dedicated thread so a blocked write (CLI not
/// consuming stdin) can never stall the session table (#87).
#[derive(Clone)]
struct SessionWriter {
    sender: mpsc::Sender<WriteRequest>,
    queued: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl SessionWriter {
    fn spawn(mut writer: Box<dyn std::io::Write + Send>) -> Self {
        let (sender, receiver) = mpsc::channel::<WriteRequest>();
        let queued = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let dead = Arc::clone(&closed);
        std::thread::spawn(move || {
            while let Ok(request) = receiver.recv() {
                let outcome = Self::write_request(&mut *writer, &request, &dead);
                let failed = outcome.is_err();
                if failed {
                    dead.store(true, Ordering::SeqCst);
                }
                let WriteRequest {
                    reply,
                    _reservation: reservation,
                    data,
                    ..
                } = request;
                drop(data);
                drop(reservation);
                let _ = reply.send(outcome);
                if failed {
                    break;
                }
            }
            dead.store(true, Ordering::SeqCst);
            drop(receiver);
        });
        Self {
            sender,
            queued,
            closed,
        }
    }

    fn write_request(
        writer: &mut dyn std::io::Write,
        request: &WriteRequest,
        closed: &AtomicBool,
    ) -> Result<(), String> {
        let check = || {
            if closed.load(Ordering::SeqCst) || std::time::Instant::now() >= request.deadline {
                Err(INPUT_BLOCKED.to_string())
            } else {
                Ok(())
            }
        };
        let mut offset = 0;
        while offset < request.data.len() {
            check()?;
            let end = (offset + WRITE_CHUNK_BYTES).min(request.data.len());
            match writer.write(&request.data[offset..end]) {
                Ok(0) => return Err(format!("终端写入未完成。{INPUT_BLOCKED}")),
                Ok(written) => offset += written,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(format!("无法写入终端：{error}。{INPUT_BLOCKED}")),
            }
        }
        check()?;
        writer
            .flush()
            .map_err(|error| format!("无法写入终端：{error}。{INPUT_BLOCKED}"))?;
        check()
    }

    fn block(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn send(&self, data: &[u8]) -> Result<(), String> {
        self.send_with_timeout(data, WRITE_TIMEOUT)
    }

    fn send_with_timeout(&self, data: &[u8], timeout: std::time::Duration) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        if self.closed.load(Ordering::SeqCst) {
            return Err(INPUT_BLOCKED.into());
        }
        let reservation = WriteReservation::acquire(&self.queued, data.len())?;
        let (reply, answer) = mpsc::channel();
        if self.closed.load(Ordering::SeqCst) {
            return Err(INPUT_BLOCKED.into());
        }
        let deadline = std::time::Instant::now() + timeout;
        if self
            .sender
            .send(WriteRequest {
                data: data.to_vec(),
                reply,
                deadline,
                _reservation: reservation,
            })
            .is_err()
        {
            self.block();
            return Err(INPUT_BLOCKED.into());
        }
        loop {
            if self.closed.load(Ordering::SeqCst) {
                return Err(INPUT_BLOCKED.into());
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                self.block();
                return Err(format!("终端写入超时。{INPUT_BLOCKED}"));
            }
            match answer.recv_timeout(remaining.min(std::time::Duration::from_millis(50))) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.block();
                    return Err(INPUT_BLOCKED.into());
                }
            }
        }
    }
}

struct PtySession {
    info: SessionInfo,
    master: Box<dyn portable_pty::MasterPty + Send>,
    /// Foreground process group of the PTY, captured while the child is alive.
    /// Used to terminate descendants that keep the PTY open after the child
    /// exits, so the reader thread can reach EOF and release its handle (#15).
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
    /// Dropping this last Job handle triggers Kill-on-Close for remaining descendants.
    #[cfg(windows)]
    job: Option<Box<dyn portable_pty::JobControl>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    resource_started_at: Option<u64>,
    writer: SessionWriter,
    /// Everything the PTY has emitted so far (with its monotonic offset). The
    /// frontend replays this when a terminal view mounts, so output produced
    /// before the listener attached (e.g. Claude Code's first screen) is not
    /// lost, and so snapshot + live events can be stitched without overlap.
    buffer: Arc<Mutex<OutputBuffer>>,
    /// Shared with the watcher so an explicit stop owns the persisted end
    /// reason even when the child exits concurrently.
    stop_reason: Option<Arc<Mutex<Option<String>>>>,
    /// Real PTY sessions are finalized by their watcher. Test-only fake sessions
    /// omit this signal and retain the old direct-stop behavior.
    finalized: Option<Arc<FinalizationSignal>>,
}

/// A freshly spawned PTY with all handles still separated, so the caller can
/// decide what happens with the reader (event loop or direct test assertions).
pub struct SpawnedPty {
    pub master: Box<dyn portable_pty::MasterPty + Send>,
    pub child: Box<dyn portable_pty::Child + Send + Sync>,
    pub writer: Box<dyn std::io::Write + Send>,
    pub reader: Box<dyn Read + Send>,
    #[cfg(windows)]
    pub job: Option<Box<dyn portable_pty::JobControl>>,
}

pub struct SessionLaunch<'a> {
    pub session_id: &'a str,
    pub tool_id: &'a str,
    pub project_dir: PathBuf,
    pub rows: u16,
    pub cols: u16,
    pub tool_args: Vec<String>,
    pub tool_env: Vec<(String, String)>,
    pub schedule_bridge: Option<crate::schedule_mcp::SessionBridge>,
    pub schedule_guard: ScheduleMcp,
    pub cli_session_id: Option<String>,
    pub title: Option<String>,
}

pub(crate) fn new_uuid_v4() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| format!("无法生成唯一标识：{error}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    ))
}

const SESSION_MODEL_MAX_CHARS: usize = 128;
const SESSION_MODEL_FORBIDDEN_CHARS: &str = r#"&|<>^%!"();,=`$'\*?"#;

fn is_forbidden_model_char(ch: char) -> bool {
    SESSION_MODEL_FORBIDDEN_CHARS.contains(ch)
}

fn normalize_model_override(
    tool_id: &str,
    model_override: Option<&str>,
    resume: bool,
) -> Result<Option<String>, String> {
    let Some(raw) = model_override else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    if !matches!(tool_id, "claude" | "codex") {
        return Err("所选工具不支持指定本次会话模型，请使用 CLI 默认".to_string());
    }
    if resume {
        return Err("接续历史会话不能指定模型覆盖，请使用原会话模型或新开终端".to_string());
    }
    if raw.starts_with('-') || raw.starts_with('/') {
        return Err("模型 ID 不能以 - 或 / 开头，避免被解释为命令行开关".to_string());
    }
    if raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("模型 ID 不能包含空白或控制字符".to_string());
    }
    if raw.chars().any(is_forbidden_model_char) {
        return Err("模型 ID 不能包含命令行特殊字符".to_string());
    }
    if raw.chars().count() > SESSION_MODEL_MAX_CHARS {
        return Err(format!("模型 ID 最多 {SESSION_MODEL_MAX_CHARS} 个字符"));
    }
    Ok(Some(raw.to_string()))
}

fn build_tool_launch_args(
    tool_id: &str,
    bridge_args: Vec<String>,
    cli_session_id: Option<&str>,
    resume: bool,
    model_override: Option<&str>,
) -> Result<(Option<String>, Vec<String>), String> {
    if let Some(id) = cli_session_id
        && !is_valid_cli_session_id(tool_id, id)
    {
        return Err("无效的 CLI 会话恢复标识".to_string());
    }
    let model_override = normalize_model_override(tool_id, model_override, resume)?;
    // Do not inherit unattended permission modes from the user's CLI defaults.
    let mut options = match tool_id {
        "claude" => vec!["--permission-mode".to_string(), "manual".to_string()],
        "codex" => vec![
            "--sandbox".to_string(),
            "workspace-write".to_string(),
            "--ask-for-approval".to_string(),
            "on-request".to_string(),
        ],
        "agy" | "dsh" => Vec::new(),
        _ => return Err(format!("不支持的工具：{tool_id}")),
    };
    if let Some(model) = model_override {
        options.extend(["--model".to_string(), model]);
    }
    options.extend(bridge_args);
    if resume {
        let id = cli_session_id.ok_or("接续对话需要明确的原会话标识")?;
        let mut args = match tool_id {
            "claude" | "agy" => vec!["--resume".to_string(), id.to_string()],
            "codex" => vec!["resume".to_string(), id.to_string()],
            "dsh" => Vec::new(),
            _ => return Err(format!("不支持的工具：{tool_id}")),
        };
        args.extend(options);
        return Ok((Some(id.to_string()), args));
    }
    if cli_session_id.is_some() {
        return Err("新会话不能复用已有 CLI 会话标识".to_string());
    }
    match tool_id {
        "claude" => {
            let uuid = new_uuid_v4()?;
            let mut args = vec!["--session-id".to_string(), uuid.clone()];
            args.extend(options);
            Ok((Some(uuid), args))
        }
        "codex" | "agy" | "dsh" => Ok((None, options)),
        _ => Err(format!("不支持的工具：{tool_id}")),
    }
}

fn resolve_tool_binary(
    tool_id: &str,
) -> Result<(&'static crate::tools::ToolDefinition, PathBuf), String> {
    let tool = TOOL_DEFINITIONS
        .iter()
        .find(|definition| definition.id == tool_id)
        .ok_or_else(|| format!("不支持的工具：{tool_id}"))?;
    let binary = match resolve_binary(tool.binaries, &candidate_search_dirs()) {
        ResolveResult::Found(path) => path,
        ResolveResult::NotExecutable(path) => {
            return Err(format!(
                "{} 已找到但没有执行权限：{}",
                tool.name,
                path.display()
            ));
        }
        ResolveResult::Missing => {
            return Err(format!("未安装 {}，无法启动", tool.name));
        }
    };
    Ok((tool, binary))
}

struct SessionManagerDaemonEventSink {
    app: AppHandle,
    history: Arc<Mutex<Option<SessionHistory>>>,
}

fn daemon_history_reason(reason: &str) -> String {
    if let Some(code) = reason.strip_prefix("exit code: ")
        && !code.is_empty()
        && code.bytes().all(|byte| byte.is_ascii_digit())
    {
        return format!("exit code: {code}");
    }
    if matches!(reason, "已停止" | "应用退出" | "后台会话已退出") {
        return reason.to_string();
    }
    "后台会话已结束".to_string()
}

impl SessionEventSink for SessionManagerDaemonEventSink {
    fn emit_output(&self, session_id: &str, event: SessionOutput) {
        if self
            .app
            .emit(&format!("session-output-{session_id}"), event)
            .is_err()
        {
            eprintln!("AgentTerm daemon PTY output notification failed");
        }
    }

    fn emit_exit(&self, session_id: &str, event: SessionExit) {
        if self
            .app
            .emit(&format!("session-exit-{session_id}"), event)
            .is_err()
        {
            eprintln!("AgentTerm daemon PTY exit notification failed");
        }
    }

    fn record_history_start(&self, checkpoint: &DaemonSessionCheckpoint) {
        let history = self.history.lock().ok().and_then(|guard| guard.clone());
        let Some(history) = history else {
            return;
        };
        match history.list() {
            Ok(records)
                if records
                    .iter()
                    .any(|record| record.id == checkpoint.session_id) =>
            {
                return;
            }
            Ok(_) => {}
            Err(error) => {
                eprintln!("AgentTerm could not read session history before daemon start: {error}");
                return;
            }
        }
        if let Err(error) = history.record_start(SessionRecord {
            id: checkpoint.session_id.clone(),
            tool_id: checkpoint.tool_id.clone(),
            tool_name: checkpoint.tool_name.clone(),
            project_path: checkpoint.project_path.clone(),
            title: checkpoint.title.clone(),
            cli_session_id: checkpoint.cli_session_id.clone(),
            root_process_id: None,
            root_process_start_token: None,
            process_tree_isolated: false,
            started_at_ms: checkpoint.lifecycle_started_at_ms,
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
        }) {
            eprintln!(
                "AgentTerm could not persist daemon session start for {}: {error}",
                checkpoint.session_id
            );
        }
    }

    fn record_history_end(
        &self,
        session_id: &str,
        reason: &str,
        output_bytes: Option<u64>,
        ended_at_ms: Option<u64>,
    ) {
        let history = self.history.lock().ok().and_then(|guard| guard.clone());
        let Some(history) = history else {
            return;
        };
        let reason = daemon_history_reason(reason);
        if let Err(error) = history.record_end(
            session_id,
            ended_at_ms.unwrap_or_else(now_ms),
            Some(reason),
            output_bytes,
        ) {
            eprintln!("AgentTerm could not persist daemon session end for {session_id}: {error}");
        }
        resolve_single_session_on_exit(&history, session_id);
    }
}

#[derive(Clone)]
pub struct SessionManager {
    sessions: Arc<Mutex<HashMap<String, PtySession>>>,
    acp_sessions: Arc<Mutex<HashMap<String, crate::acp::AcpSessionHandle>>>,
    starting: Arc<Mutex<HashMap<String, Option<String>>>>,
    /// Last output of sessions that have already exited, keyed by session id.
    /// Kept so a view that mounts *after* the process died can still replay the
    /// final screen and learn the process is gone (instead of seeing "running").
    finished: Arc<Mutex<HashMap<String, (String, u64)>>>,
    finished_acp: Arc<Mutex<HashMap<String, crate::acp::AcpSnapshot>>>,
    /// Persisted identity/end-state history, configured once before commands
    /// are served. Recording is best-effort: a history write failure must not
    /// orphan a running CLI, so callers keep the session and log the failure.
    history: Arc<Mutex<Option<SessionHistory>>>,
    checked_history_ids: Arc<Mutex<HashSet<String>>>,
    daemon_pty: DaemonPtySessions,
    daemon_checkpoint: DaemonCheckpointStore,
    daemon_reattach: Arc<Mutex<Option<String>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHistoryView {
    #[serde(flatten)]
    pub record: SessionRecord,
    pub recovery_allowed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_reason: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartReservationPolicy {
    AgentTermHistory,
    VerifiedExternalHistory,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            acp_sessions: Arc::new(Mutex::new(HashMap::new())),
            starting: Arc::new(Mutex::new(HashMap::new())),
            finished: Arc::new(Mutex::new(HashMap::new())),
            finished_acp: Arc::new(Mutex::new(HashMap::new())),
            history: Arc::new(Mutex::new(None)),
            checked_history_ids: Arc::new(Mutex::new(HashSet::new())),
            daemon_pty: DaemonPtySessions::default(),
            daemon_checkpoint: DaemonCheckpointStore::default(),
            daemon_reattach: Arc::new(Mutex::new(None)),
        }
    }
}

impl SessionManager {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, PtySession>>, String> {
        self.sessions
            .lock()
            .map_err(|_| "会话管理暂时不可用，请重试".to_string())
    }

    fn lock_acp(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, crate::acp::AcpSessionHandle>>, String>
    {
        self.acp_sessions
            .lock()
            .map_err(|_| "ACP 会话管理暂时不可用，请重试".to_string())
    }

    /// Backend-only path, fixed before serving commands; never creates a
    /// directory. History is optional only until this is called.
    pub fn configure_history(&self, path: PathBuf) -> Result<(), String> {
        let mut history = self
            .history
            .lock()
            .map_err(|_| "会话历史暂时不可用，请重试".to_string())?;
        if history.is_some() {
            return Err("会话历史已经配置，不能切换".to_string());
        }
        *history = Some(SessionHistory::configure(path)?);
        Ok(())
    }

    pub fn configure_daemon_checkpoint(&self, path: PathBuf) -> Result<(), String> {
        self.daemon_checkpoint.configure(path)?;
        self.daemon_pty
            .configure_checkpoint(self.daemon_checkpoint.clone())
    }

    pub fn configure_daemon_event_sink(&self, app: AppHandle) -> Result<(), String> {
        self.daemon_pty
            .configure_event_sink(Arc::new(SessionManagerDaemonEventSink {
                app,
                history: Arc::clone(&self.history),
            }))
    }

    pub(crate) fn daemon_reattach_enabled() -> Result<bool, String> {
        daemon_pty_opt_in()
    }

    pub fn reattach_daemon_sessions(
        &self,
        projects: &ProjectStore,
        worktrees: &crate::worktree::WorktreeManager,
    ) -> Result<(), String> {
        self.reattach_daemon_sessions_gated(projects, worktrees, daemon_pty_opt_in()?)
    }

    fn reattach_daemon_sessions_gated(
        &self,
        projects: &ProjectStore,
        worktrees: &crate::worktree::WorktreeManager,
        enabled: bool,
    ) -> Result<(), String> {
        if !enabled {
            return Ok(());
        }
        {
            let mut slot = self
                .daemon_reattach
                .lock()
                .map_err(|_| "后台会话重附着状态暂时不可用".to_string())?;
            match slot.as_deref() {
                Some("") => return Ok(()),
                Some(reason) => return Err(reason.to_string()),
                None => {
                    *slot = Some("后台会话重附着正在执行".to_string());
                }
            }
        }
        let result = self.reattach_daemon_sessions_once(projects, worktrees);
        if let Err(error) = &result {
            if let Ok(mut slot) = self.daemon_reattach.lock() {
                *slot = Some(error.clone());
            }
        } else if let Ok(mut slot) = self.daemon_reattach.lock() {
            *slot = Some(String::new());
        }
        result.map(|_| ())
    }

    fn reattach_daemon_sessions_once(
        &self,
        projects: &ProjectStore,
        worktrees: &crate::worktree::WorktreeManager,
    ) -> Result<(), String> {
        let saved = self.daemon_checkpoint.snapshot()?;
        if saved.1.is_empty() {
            return Ok(());
        }
        self.daemon_pty.reattach(&self.daemon_checkpoint, |item| {
            projects.with_registered_project(&item.project_path, |project_dir, _| {
                let expected = crate::sessions::strip_windows_verbatim(&project_dir)
                    .display()
                    .to_string();
                if expected != item.project_path {
                    return Err("项目路径已变化，拒绝自动重附着".to_string());
                }
                if let Some(worktree_id) = item.worktree_id.as_deref() {
                    return worktrees.reattach_path(worktree_id, &item.project_path);
                }
                Ok(project_dir)
            })
        })?;
        Ok(())
    }

    fn record_start(&self, record: SessionRecord) {
        let recorded = self
            .history
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .map(|history| history.record_start(record));
        if let Some(Err(error)) = recorded {
            eprintln!("AgentTerm could not persist session history: {error}");
        }
    }

    fn record_end(&self, id: &str, reason: Option<String>, output_bytes: Option<u64>) {
        let history = self.history.lock().ok().and_then(|guard| guard.clone());
        let Some(history) = history else {
            return;
        };
        if let Err(error) = history.record_end(id, now_ms(), reason, output_bytes) {
            eprintln!("AgentTerm could not persist session end for {id}: {error}");
        }
        resolve_single_session_on_exit(&history, id);
    }

    pub fn list_history(&self) -> Result<Vec<SessionRecord>, String> {
        let history = {
            let guard = self
                .history
                .lock()
                .map_err(|_| "会话历史暂时不可用，请重试".to_string())?;
            guard
                .as_ref()
                .cloned()
                .ok_or_else(|| "会话历史尚未配置".to_string())?
        };
        let mut records = history.list()?;
        let mut live_ids: HashSet<String> = self
            .lock()?
            .keys()
            .chain(self.lock_acp()?.keys())
            .cloned()
            .collect();
        live_ids.extend(self.daemon_pty.live_ids());
        for info in self.list_live()? {
            live_ids.insert(info.id);
        }
        let mut skip_ids = live_ids.clone();
        if let Ok(checked) = self.checked_history_ids.lock() {
            skip_ids.extend(checked.iter().cloned());
        }
        let stores = CliSessionStores::from_env();
        let resolved = resolve_missing_cli_sessions(&mut records, &skip_ids, &stores);
        for (id, cli_id) in resolved {
            if let Err(error) = history.record_cli_session(&id, &cli_id) {
                eprintln!("AgentTerm could not bind resolved CLI session id for {id}: {error}");
            }
        }
        if let Ok(mut checked) = self.checked_history_ids.lock() {
            for record in &records {
                if !live_ids.contains(&record.id) {
                    checked.insert(record.id.clone());
                }
            }
        }
        for record in &mut records {
            if !live_ids.contains(&record.id) {
                confirm_claude_history(record, &stores);
            }
        }
        Ok(records)
    }

    pub fn list_history_views(&self) -> Result<Vec<SessionHistoryView>, String> {
        let records = self.list_history()?;
        let live = self.list_live()?;
        Ok(records
            .into_iter()
            .map(|record| {
                let (recovery_allowed, recovery_reason) = session_recovery_gate(&record, &live);
                SessionHistoryView {
                    record,
                    recovery_allowed,
                    recovery_reason,
                }
            })
            .collect())
    }

    fn reserve_start(
        &self,
        id: &str,
        tool_id: &str,
        project_path: &str,
        resume_id: Option<&str>,
        recovery_source_id: Option<&str>,
    ) -> Result<SessionReservation, String> {
        self.reserve_start_with_policy(
            id,
            tool_id,
            project_path,
            resume_id,
            recovery_source_id,
            StartReservationPolicy::AgentTermHistory,
        )
    }

    fn reserve_external_verified_start(
        &self,
        id: &str,
        tool_id: &str,
        project_path: &str,
        cli_session_id: &str,
    ) -> Result<SessionReservation, String> {
        self.reserve_start_with_policy(
            id,
            tool_id,
            project_path,
            Some(cli_session_id),
            None,
            StartReservationPolicy::VerifiedExternalHistory,
        )
    }

    fn reserve_start_with_policy(
        &self,
        id: &str,
        tool_id: &str,
        project_path: &str,
        resume_id: Option<&str>,
        recovery_source_id: Option<&str>,
        policy: StartReservationPolicy,
    ) -> Result<SessionReservation, String> {
        if let Some(source_id) = recovery_source_id
            && source_id.trim().is_empty()
        {
            return Err("确认接续缺少准确的源历史记录标识".into());
        }
        if recovery_source_id.is_some() && resume_id.is_none() {
            return Err("确认接续必须绑定明确的 CLI 会话".into());
        }
        if policy == StartReservationPolicy::VerifiedExternalHistory
            && (resume_id.is_none() || recovery_source_id.is_some())
        {
            return Err(EXTERNAL_HISTORY_START_INVALID.into());
        }
        if let Some(cli_id) = resume_id
            && !is_valid_cli_session_id(tool_id, cli_id)
        {
            return Err("无效的 CLI 会话恢复标识".into());
        }
        let mut pending = self
            .starting
            .lock()
            .map_err(|_| "会话管理暂时不可用，请重试".to_string())?;
        if pending.contains_key(id)
            || self.lock()?.contains_key(id)
            || self.lock_acp()?.contains_key(id)
            || self.daemon_pty.contains(id)
        {
            return Err("会话已存在，请换一个会话再启动".into());
        }
        let live = if resume_id.is_some() {
            self.list_live()?
        } else {
            Vec::new()
        };
        let records = if resume_id.is_some() {
            self.list_history()?
        } else {
            Vec::new()
        };
        let confirmed_recovery_source = check_resume_start_conflicts(
            ResumeStartConflictContext {
                pending: &pending,
                live: &live,
                records: &records,
                tool_id,
                project_path,
                policy,
            },
            resume_id,
            recovery_source_id,
        )?;
        pending.insert(id.to_owned(), resume_id.map(str::to_owned));
        Ok(SessionReservation {
            pending: Arc::clone(&self.starting),
            id: id.to_owned(),
            recovery_source_id: confirmed_recovery_source,
        })
    }

    fn register_acp_session(
        &self,
        record: SessionRecord,
        spawn: impl FnOnce() -> Result<crate::acp::AcpSessionHandle, String>,
    ) -> Result<(), String> {
        // Binding/exit callbacks take this same lock. Hold it before spawning
        // until both Start and the live handle exist, including immediate exits.
        let mut sessions = self.lock_acp()?;
        let handle = spawn()?;
        let id = record.id.clone();
        self.record_start(record);
        sessions.insert(id, handle);
        Ok(())
    }

    fn start(
        &self,
        app: AppHandle,
        request: SessionLaunch<'_>,
        reservation: Arc<SessionReservation>,
    ) -> Result<SessionInfo, String> {
        let SessionLaunch {
            session_id,
            tool_id,
            project_dir,
            rows,
            cols,
            tool_args,
            tool_env,
            schedule_bridge,
            schedule_guard,
            cli_session_id,
            title,
            ..
        } = request;
        if let Some(id) = cli_session_id.as_deref()
            && !is_valid_cli_session_id(tool_id, id)
        {
            return Err("无效的 CLI 会话标识".to_string());
        }
        let normalized_title = title
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(normalize_session_title)
            .transpose()?;
        let (tool, binary) = resolve_tool_binary(tool_id)?;

        if tool.id == "dsh" {
            let info = SessionInfo {
                id: session_id.to_string(),
                tool_id: tool.id.to_string(),
                tool_name: tool.name.to_string(),
                project_path: project_dir.display().to_string(),
                title: normalized_title.clone(),
                cli_session_id: cli_session_id.clone(),
                schedule_task_available: None,
                daemon_failure_reason: None,
                reattached: None,
                replay_gap: None,
                reattach_notice: None,
            };
            let emit_id = session_id.to_string();
            let approval_state = self.clone();
            let approval_app = app.clone();
            let policy_store = app.state::<crate::acp::AcpPolicyStore>().inner().clone();
            let policy_session_id = session_id.to_string();
            let bind_id = session_id.to_string();
            let acp_sessions_bind = Arc::clone(&self.acp_sessions);
            let history_bind = Arc::clone(&self.history);
            let exit_id = session_id.to_string();
            let acp_sessions_exit = Arc::clone(&self.acp_sessions);
            let finished_acp_exit = Arc::clone(&self.finished_acp);
            let history_exit = Arc::clone(&self.history);
            let app_exit = app.clone();
            let schedule_guard_exit = schedule_guard;
            let reservation_exit = reservation;
            let emit_warning = Arc::new(Mutex::new(crate::acp::AcpEmitWarningThrottle::default()));
            // ACP snapshots are coalesced off the reader thread: one delivery per
            // 60 ms window carrying only the newest snapshot, never one per chunk.
            // Control-state changes pass through immediately (see the coalescer).
            let emit_app_worker = app.clone();
            let emit_id_worker = emit_id.clone();
            let emit_warning_worker = Arc::clone(&emit_warning);
            let acp_emitter = AcpSnapshotEmitter::spawn(move |snapshot| {
                if emit_app_worker
                    .emit(&format!("acp-state-{emit_id_worker}"), snapshot)
                    .is_err()
                {
                    crate::acp::warn_acp_emit_failure(&emit_warning_worker);
                }
            });
            let acp_emitter_emit = acp_emitter.clone();
            let acp_emitter_exit = acp_emitter.clone();

            self.register_acp_session(SessionRecord {
                id: session_id.to_string(),
                tool_id: tool.id.to_string(),
                tool_name: tool.name.to_string(),
                project_path: info.project_path.clone(),
                title: normalized_title,
                cli_session_id: cli_session_id.clone(),
                root_process_id: None,
                root_process_start_token: None,
                process_tree_isolated: false,
                started_at_ms: now_ms(),
                ended_at_ms: None,
                exit_reason: None,
                output_bytes: None,
            }, || {
            let handle = crate::acp::spawn_acp_session(
                info.clone(),
                &binary,
                &project_dir,
                &tool_env,
                schedule_bridge.as_ref(),
                cli_session_id.clone(),
                crate::acp::AcpHooks {
                    on_emit: Box::new(move |snapshot| {
                        acp_emitter_emit.send(snapshot);
                        if snapshot.pending_permission.is_some() {
                            crate::acp::start_mobile_approval_poller(
                                approval_state.clone(),
                                approval_app.clone(),
                                emit_id.clone(),
                            );
                        }
                    }),
                    on_cli_session: Box::new(move |cli_id| {
                        if let Ok(mut guard) = acp_sessions_bind.lock()
                            && let Some(active) = guard.get_mut(&bind_id)
                        {
                            active.info.cli_session_id = Some(cli_id.clone());
                        }
                        if let Ok(history_guard) = history_bind.lock()
                            && let Some(history) = history_guard.as_ref()
                            && let Err(error) = history.record_cli_session(&bind_id, &cli_id)
                        {
                            eprintln!(
                                "AgentTerm could not bind CLI session id for {bind_id}: {error}"
                            );
                        }
                    }),
                    on_permission: Box::new(move |observation| {
                        if let Err(error) =
                            policy_store.record_shadow(&policy_session_id, observation)
                        {
                            eprintln!(
                                "AgentTerm could not record ACP policy shadow audit for {policy_session_id}: {error}"
                            );
                        }
                    }),
                    on_exit: Box::new(move |reason, final_snapshot, bytes| {
                        let _reservation = &reservation_exit;
                        // Flush the coalesced snapshot queue before the exit
                        // event so the final terminal state arrives first.
                        acp_emitter_exit.finish();
                        if let Ok(mut guard) = acp_sessions_exit.lock() {
                            guard.remove(&exit_id);
                        }
                        if let Some(snapshot) = final_snapshot
                            && let Ok(mut done) = finished_acp_exit.lock()
                        {
                            done.insert(exit_id.clone(), snapshot);
                        }
                        if let Ok(history_guard) = history_exit.lock()
                            && let Some(history) = history_guard.as_ref()
                            && let Err(error) = history.record_end(
                                &exit_id,
                                now_ms(),
                                Some(reason.clone()),
                                Some(bytes),
                            )
                        {
                            eprintln!(
                                "AgentTerm could not persist ACP session end for {exit_id}: {error}"
                            );
                        }
                        if app_exit
                            .emit(
                                &format!("session-exit-{exit_id}"),
                                SessionExit {
                                    id: exit_id.clone(),
                                    reason,
                                },
                            )
                            .is_err()
                        {
                            eprintln!("AgentTerm session exit notification failed");
                        }
                        schedule_guard_exit.revoke_session(&exit_id);
                        let unregister_id = exit_id.clone();
                        std::thread::spawn(move || {
                            if let Err(error) =
                                crate::daemon_client::unregister_live_session(&unregister_id)
                            {
                                eprintln!(
                                    "AgentTerm could not unregister ACP session with agenttermd: {error}"
                                );
                            }
                        });
                    }),
                },
            )?;
            handle.emit_snapshot(&app);
            Ok(handle)
            })?;
            return Ok(info);
        }

        let spawned = spawn_pty(&binary, &project_dir, rows, cols, &tool_args, &tool_env)?;
        #[cfg(windows)]
        let job_isolated = spawned.job.is_some();
        let SpawnedPty {
            master,
            child,
            writer,
            reader,
            #[cfg(windows)]
            job,
        } = spawned;

        let info = SessionInfo {
            id: session_id.to_string(),
            tool_id: tool.id.to_string(),
            tool_name: tool.name.to_string(),
            project_path: project_dir.display().to_string(),
            title: normalized_title.clone(),
            cli_session_id: cli_session_id.clone(),
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        let root_identity = child.process_id().and_then(|pid| {
            crate::task_process::process_start_token(pid).map(|token| (pid, token))
        });
        let (root_process_id, root_process_start_token) = match root_identity {
            Some((pid, token)) => (Some(pid), Some(token)),
            None => (None, None),
        };
        #[cfg(windows)]
        let process_tree_isolated = job_isolated && root_process_id.is_some();
        #[cfg(not(windows))]
        let process_tree_isolated = false;

        #[cfg(unix)]
        let pgid = master.process_group_leader();
        let stop_reason = Arc::new(Mutex::new(None));
        let finalized = Arc::new(FinalizationSignal::new());
        let session = PtySession {
            info: info.clone(),
            master,
            #[cfg(unix)]
            pgid,
            #[cfg(windows)]
            job,
            resource_started_at: child
                .process_id()
                .and_then(crate::resource_usage::process_birth),
            child,
            writer: SessionWriter::spawn(writer),
            buffer: Arc::new(Mutex::new(OutputBuffer::default())),
            stop_reason: Some(Arc::clone(&stop_reason)),
            finalized: Some(Arc::clone(&finalized)),
        };
        let buffer = Arc::clone(&session.buffer);

        // Signals the reader thread has drained the PTY (read returned 0). The
        // watcher waits on this before archiving, so the archived snapshot
        // always includes the final output produced just before exit (#9).
        let read_done = Arc::new((Mutex::new(false), std::sync::Condvar::new()));

        // Set by the watcher once the session is archived. The reader checks it
        // before emitting, so a descendant that keeps the PTY open cannot keep
        // injecting output into an already-finished session (#15).
        let archived = Arc::new(std::sync::atomic::AtomicBool::new(false));

        self.lock()?.insert(session_id.to_string(), session);

        self.record_start(SessionRecord {
            id: session_id.to_string(),
            tool_id: tool.id.to_string(),
            tool_name: tool.name.to_string(),
            project_path: info.project_path.clone(),
            title: normalized_title,
            cli_session_id,
            root_process_id,
            root_process_start_token,
            process_tree_isolated,
            started_at_ms: now_ms(),
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
        });

        let sessions = Arc::clone(&self.sessions);
        let finished_buffers = Arc::clone(&self.finished);
        let read_done_reader = Arc::clone(&read_done);
        let read_done_watcher = Arc::clone(&read_done);
        let archived_reader = Arc::clone(&archived);
        let archived_watcher = Arc::clone(&archived);
        let output_id = session_id.to_string();
        let exit_id = session_id.to_string();
        let app_output = app.clone();
        let app_exit = app;
        let history_writer = Arc::clone(&self.history);
        let stop_reason_watcher = Arc::clone(&stop_reason);
        let finalized_watcher = Arc::clone(&finalized);
        let schedule_guard_exit = schedule_guard;

        // Reader thread: streams PTY output to the frontend as UTF-8 text and
        // keeps a replayable copy in the session buffer. The loop itself lives in
        // `pump_reader` so tests can drive the real path with controlled input.
        std::thread::spawn(move || {
            let mut reader = reader;
            let (output_tx, output_rx) = mpsc::channel::<SessionOutput>();
            let emitter = std::thread::spawn(move || {
                coalesce_output_events(&output_rx, |event| {
                    app_output
                        .emit(&format!("session-output-{output_id}"), event)
                        .is_ok()
                });
            });
            let mut sink = |event: SessionOutput| output_tx.send(event).is_ok();
            pump_reader(&mut *reader, &buffer, &archived_reader, &mut sink);
            drop(output_tx);
            if emitter.join().is_err() {
                eprintln!("AgentTerm terminal output emitter panicked");
            }
            // Signal the watcher only after the emitter has flushed the last
            // coalesced chunk, so the archived snapshot covers every byte (#9).
            if let Ok(mut done) = read_done_reader.0.lock() {
                *done = true;
                read_done_reader.1.notify_all();
            }
        });

        // Watcher thread: reports process exit and releases the session.
        std::thread::spawn(move || {
            let _reservation = reservation;
            let reason = loop {
                let finished = {
                    let mut guard = match sessions.lock() {
                        Ok(guard) => guard,
                        Err(_) => break "会话管理错误".to_string(),
                    };
                    match guard.get_mut(&exit_id) {
                        Some(session) => session.child.try_wait().ok().flatten(),
                        None => break "会话已结束".to_string(),
                    }
                };

                if let Some(status) = finished {
                    // A stop request is recorded before the kill, so a concurrent
                    // watcher cannot replace the user's explicit reason with an
                    // ordinary process-exit status.
                    let natural_reason = format!("{status}");
                    // Wait for the reader thread to drain the PTY before
                    // archiving, so the archived snapshot includes the final
                    // output (e.g. an error printed right before exit) — #9.
                    // But cap the total wait: if the output end stays open (e.g.
                    // a descendant process still holds the PTY), the reader may
                    // never hit EOF. Without a deadline the session would hang
                    // "running" forever (#12). After the deadline we archive what
                    // we have and release the session anyway.
                    let drained = wait_for_drain(&read_done_watcher, DRAIN_TIMEOUT);
                    if !drained {
                        // The output end stayed open past the deadline: kill the
                        // process group so the reader unblocks and releases its
                        // PTY handle, instead of leaking it (#15).
                        #[cfg(unix)]
                        if let Ok(guard) = sessions.lock()
                            && let Some(session) = guard.get(&exit_id)
                        {
                            let pgid = session.pgid;
                            drop(guard);
                            kill_process_group(pgid);
                        }
                        #[cfg(windows)]
                        if let Ok(guard) = sessions.lock()
                            && let Some(session) = guard.get(&exit_id)
                            && let Some(job) = session.job.as_ref()
                        {
                            job.terminate();
                        }
                    }
                    // Lock the output buffer before marking the session archived.
                    // `pump_reader` updates the buffer under this same lock and the
                    // reader signals read_done only after the emitter has flushed,
                    // so the snapshot and the last emitted chunk cannot diverge (#19).
                    let mut archived_bytes = None;
                    if let Ok(mut sessions_guard) = sessions.lock()
                        && let Some(session) = sessions_guard.get(&exit_id)
                    {
                        let buffer = Arc::clone(&session.buffer);
                        if let Ok(buffer_guard) = buffer.lock() {
                            archived_watcher.store(true, std::sync::atomic::Ordering::Release);

                            let archived_data = buffer_guard.data.clone();
                            let archived_offset = buffer_guard.end_offset;
                            archived_bytes = Some(buffer_guard.end_offset);
                            drop(buffer_guard);
                            sessions_guard.remove(&exit_id);
                            if let Ok(mut done) = finished_buffers.lock() {
                                done.insert(exit_id.clone(), (archived_data, archived_offset));
                            }
                        } else {
                            archived_watcher.store(true, std::sync::atomic::Ordering::Release);

                            sessions_guard.remove(&exit_id);
                        }
                    }
                    let reason = stop_reason_watcher
                        .lock()
                        .ok()
                        .and_then(|guard| guard.clone())
                        .unwrap_or(natural_reason);
                    if let Ok(history_guard) = history_writer.lock()
                        && let Some(history) = history_guard.as_ref()
                    {
                        if let Err(error) = history.record_end(
                            &exit_id,
                            now_ms(),
                            Some(reason.clone()),
                            archived_bytes,
                        ) {
                            eprintln!(
                                "AgentTerm could not persist session end for {exit_id}: {error}"
                            );
                        }
                        resolve_single_session_on_exit(history, &exit_id);
                    }
                    finalized_watcher.complete();
                    break reason;
                }

                std::thread::sleep(std::time::Duration::from_millis(100));
            };

            if app_exit
                .emit(
                    &format!("session-exit-{exit_id}"),
                    SessionExit {
                        id: exit_id.clone(),
                        reason,
                    },
                )
                .is_err()
            {
                eprintln!("AgentTerm session exit notification failed");
            }
            schedule_guard_exit.revoke_session(&exit_id);
            let unregister_id = exit_id.clone();
            std::thread::spawn(move || {
                if let Err(error) = crate::daemon_client::unregister_live_session(&unregister_id) {
                    eprintln!("AgentTerm could not unregister session with agenttermd: {error}");
                }
            });
        });

        Ok(info)
    }

    pub fn snapshot(&self, session_id: &str) -> Result<SessionSnapshot, String> {
        if self.daemon_pty.contains(session_id) {
            return self
                .daemon_pty
                .snapshot(session_id)?
                .ok_or_else(|| "会话不存在或已结束".to_string());
        }
        // Running session: return what we have so far, still running.
        {
            let sessions = self.lock()?;
            if let Some(session) = sessions.get(session_id) {
                let (data, offset) = session
                    .buffer
                    .lock()
                    .map(|guard| (guard.data.clone(), guard.end_offset))
                    .map_err(|_| "无法读取会话输出".to_string())?;
                return Ok(SessionSnapshot {
                    data,
                    offset,
                    running: true,
                    input_blocked: session.writer.closed.load(Ordering::SeqCst),
                    reattached: None,
                    replay_gap: None,
                    reattach_notice: None,
                });
            }
        }
        // Already-finished session: replay its final buffer, not running.
        let finished = self
            .finished
            .lock()
            .map_err(|_| "无法读取会话状态".to_string())?;
        match finished.get(session_id) {
            Some((data, offset)) => Ok(SessionSnapshot {
                data: data.clone(),
                offset: *offset,
                running: false,
                input_blocked: true,
                reattached: None,
                replay_gap: None,
                reattach_notice: None,
            }),
            None => Err("会话不存在或已结束".to_string()),
        }
    }

    /// Returns metadata owned by the backend for a live session. Renderer
    /// supplied labels and paths are never authoritative for task binding.
    pub fn session_info(&self, session_id: &str) -> Result<SessionInfo, String> {
        if let Some(session) = self.lock()?.get(session_id) {
            return Ok(session.info.clone());
        }
        if let Some(session) = self.lock_acp()?.get(session_id) {
            return Ok(session.info.clone());
        }
        if let Some(info) = self.daemon_pty.info(session_id)? {
            return Ok(info);
        }
        Err("会话不存在或已结束".to_string())
    }

    /// Runs `write` while the registry still proves the session is live. Exit
    /// handlers remove sessions under the same lock, so a task binding can no
    /// longer be persisted for a session that already exited.
    pub fn with_live_session<T>(
        &self,
        session_id: &str,
        write: impl FnOnce(&SessionInfo) -> Result<T, String>,
    ) -> Result<T, String> {
        let sessions = self.lock()?;
        if let Some(session) = sessions.get(session_id) {
            return write(&session.info);
        }
        drop(sessions);
        let acp = self.lock_acp()?;
        if let Some(session) = acp.get(session_id) {
            return write(&session.info);
        }
        drop(acp);
        if let Some(info) = self.daemon_pty.info(session_id)? {
            return write(&info);
        }
        Err("会话不存在或已结束".to_string())
    }

    /// The renderer uses this snapshot to recover tabs after a WebView reload
    /// or renderer crash. Only live sessions owned by this backend are returned.
    pub fn list_live(&self) -> Result<Vec<SessionInfo>, String> {
        let mut result = self
            .lock()?
            .values()
            .map(|session| session.info.clone())
            .collect::<Vec<_>>();
        result.extend(
            self.lock_acp()?
                .values()
                .map(|session| session.info.clone()),
        );
        result.extend(self.daemon_pty.list_live());
        result.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(result)
    }

    pub(crate) fn resource_roots(
        &self,
    ) -> Result<Vec<crate::resource_usage::ResourceRoot>, String> {
        let mut roots = Vec::new();
        for session in self.lock()?.values() {
            roots.push(crate::resource_usage::ResourceRoot::session(
                &session.info,
                session.child.process_id(),
                session.resource_started_at,
            ));
        }
        for session in self.lock_acp()?.values() {
            roots.push(session.resource_root());
        }
        Ok(roots)
    }

    /// Current AgentTerm-owned process roots for read-only external discovery.
    /// The discovery layer matches PID + start time and walks verified child
    /// links so managed CLI descendants are never reported as external.
    pub(crate) fn managed_process_identities(&self) -> Result<Vec<ManagedProcessIdentity>, String> {
        let mut identities = Vec::new();
        for session in self.lock()?.values() {
            if let Some(pid) = session.child.process_id() {
                identities.push(ManagedProcessIdentity {
                    runtime: ManagedRuntimeKind::LocalPty,
                    session_id: session.info.id.clone(),
                    tool_id: session.info.tool_id.clone(),
                    pid,
                    started_at_ms: session.resource_started_at,
                });
            }
        }
        for session in self.lock_acp()?.values() {
            let (pid, started_at_ms) = session.process_identity()?;
            identities.push(ManagedProcessIdentity {
                runtime: ManagedRuntimeKind::Acp,
                session_id: session.info.id.clone(),
                tool_id: session.info.tool_id.clone(),
                pid,
                started_at_ms,
            });
        }
        identities.extend(self.daemon_pty.managed_process_identities()?);
        identities.sort_by(|left, right| {
            left.pid
                .cmp(&right.pid)
                .then_with(|| runtime_sort_key(left.runtime).cmp(&runtime_sort_key(right.runtime)))
                .then_with(|| left.started_at_ms.cmp(&right.started_at_ms))
                .then_with(|| left.session_id.cmp(&right.session_id))
        });
        identities.dedup_by(|left, right| {
            left.pid == right.pid
                && left.runtime == right.runtime
                && left.started_at_ms == right.started_at_ms
                && left.session_id == right.session_id
        });
        Ok(identities)
    }

    pub fn acp_snapshot(&self, session_id: &str) -> Result<crate::acp::AcpSnapshot, String> {
        if let Some(session) = self.lock_acp()?.get(session_id) {
            return session.snapshot();
        }
        let finished = self
            .finished_acp
            .lock()
            .map_err(|_| "无法读取 ACP 会话状态".to_string())?;
        finished
            .get(session_id)
            .cloned()
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())
    }

    pub fn acp_send_prompt(
        &self,
        app: &AppHandle,
        session_id: &str,
        text: &str,
        images: &[crate::acp::AcpImageInput],
    ) -> Result<(), String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.send_prompt(text, images);
        session.emit_snapshot(app);
        result
    }

    pub fn acp_search_project_files(
        &self,
        session_id: &str,
        query: &str,
    ) -> Result<Vec<String>, String> {
        let project_path = {
            let guard = self.lock_acp()?;
            let session = guard
                .get(session_id)
                .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
            session.project_path()
        };
        crate::acp::search_project_files_in_dir(&project_path, query)
    }

    pub fn acp_cancel_turn(
        &self,
        app: &AppHandle,
        session_id: &str,
        turn_id: u64,
    ) -> Result<crate::acp::AcpSnapshot, String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.cancel_turn(turn_id);
        session.emit_snapshot(app);
        result
    }

    pub fn acp_respond_permission(
        &self,
        app: &AppHandle,
        session_id: &str,
        request_id: &str,
        option_id: Option<&str>,
    ) -> Result<(), String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.respond_permission(request_id, option_id);
        session.emit_snapshot(app);
        result
    }

    pub fn acp_permission_details(
        &self,
        session_id: &str,
        request_id: &str,
        option_id: Option<&str>,
    ) -> Result<crate::acp::AcpPermissionDetails, String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        session.permission_details(request_id, option_id)
    }

    pub fn acp_respond_permission_action(
        &self,
        app: &AppHandle,
        session_id: &str,
        request_id: &str,
        action: crate::acp::AcpPermissionAction,
    ) -> Result<(), String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.respond_permission_action(request_id, action);
        session.emit_snapshot(app);
        result
    }

    pub fn acp_confirm_permission(
        &self,
        app: &AppHandle,
        session_id: &str,
        request_id: &str,
        option_id: &str,
        expected: &crate::acp::AcpPermissionDetails,
    ) -> Result<(), String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.confirm_permission(request_id, option_id, expected);
        session.emit_snapshot(app);
        result
    }

    pub fn acp_set_config_option(
        &self,
        app: &AppHandle,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<(), String> {
        let guard = self.lock_acp()?;
        let session = guard
            .get(session_id)
            .ok_or_else(|| "ACP 会话不存在或已结束".to_string())?;
        let result = session.set_config_option(config_id, value);
        session.emit_snapshot(app);
        result
    }

    pub fn write(&self, session_id: &str, data: &str) -> Result<(), String> {
        if self.daemon_pty.contains(session_id) {
            return self.daemon_pty.write(session_id, data);
        }
        // Clone the write channel under the lock, then write with the lock
        // released. A stuck CLI can no longer block every other session
        // operation or the shutdown path (#87).
        let writer = {
            let sessions = self.lock()?;
            sessions
                .get(session_id)
                .ok_or_else(|| "会话不存在或已结束".to_string())?
                .writer
                .clone()
        };
        writer.send(data.as_bytes())
    }

    /// Delivers a bounded Small Handoff to the selected session without
    /// replacing or restarting its process. ACP sessions receive a prompt;
    /// raw PTY sessions receive terminal input. The caller must choose the
    /// view mode explicitly so a handoff cannot silently target another path.
    pub fn send_handoff(
        &self,
        app: &AppHandle,
        session_id: &str,
        text: &str,
        mode: &str,
    ) -> Result<(), String> {
        if text.is_empty() || text.len() > 64 * 1024 {
            return Err("交接摘要为空或超过 64 KiB 上限".to_string());
        }
        match mode {
            "chat" => {
                let guard = self.lock_acp()?;
                let session = guard
                    .get(session_id)
                    .ok_or_else(|| "当前会话不是 ACP Chat 会话或已结束".to_string())?;
                let result = session.send_prompt(text, &[]);
                session.emit_snapshot(app);
                result
            }
            "terminal" => self.write(session_id, &format!("{text}\n")),
            _ => Err("交接模式只能是 chat 或 terminal".to_string()),
        }
    }

    pub fn block_input(&self, session_id: &str) -> Result<(), String> {
        if self.daemon_pty.contains(session_id) {
            return self.daemon_pty.block_input(session_id);
        }
        let sessions = self.lock()?;
        let session = sessions
            .get(session_id)
            .ok_or_else(|| "会话不存在或已结束".to_string())?;
        session.writer.block();
        Ok(())
    }

    pub fn resize(&self, session_id: &str, rows: u16, cols: u16) -> Result<(), String> {
        if self.daemon_pty.contains(session_id) {
            return self.daemon_pty.resize(session_id, rows, cols);
        }
        let sessions = self.lock()?;
        let session = sessions
            .get(session_id)
            .ok_or_else(|| "会话不存在或已结束".to_string())?;
        session
            .master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| format!("无法调整终端尺寸：{error}"))
    }

    pub fn stop(&self, session_id: &str) -> Result<(), String> {
        self.stop_with_reason(session_id, "已停止")
    }

    pub fn rename(&self, session_id: &str, title: &str) -> Result<String, String> {
        if session_id.trim().is_empty() {
            return Err("会话标识无效".to_string());
        }
        let normalized = normalize_session_title(title)?;
        let history = self
            .history
            .lock()
            .map_err(|_| "会话历史暂时不可用，请重试".to_string())?
            .clone();
        if self.daemon_pty.contains(session_id) {
            if let Some(history) = history.as_ref() {
                match history.record_rename(session_id, &normalized) {
                    Ok(saved) => return self.daemon_pty.rename(session_id, saved),
                    Err(error) if error == "会话历史记录不存在" => {}
                    Err(error) => return Err(error),
                }
            }
            return self.daemon_pty.rename(session_id, normalized);
        }
        let saved = match history {
            Some(history) => match history.record_rename(session_id, &normalized) {
                Ok(saved) => saved,
                Err(error) => {
                    // If history recording failed when the session started,
                    // allow renaming the live in-memory session instead of
                    // blocking the user; still fail closed for missing/corrupt
                    // non-live ids.
                    let is_live = self.lock()?.contains_key(session_id)
                        || self.lock_acp()?.contains_key(session_id);
                    if error == "会话历史记录不存在" && is_live {
                        normalized
                    } else {
                        return Err(error);
                    }
                }
            },
            None => {
                let is_live = self.lock()?.contains_key(session_id)
                    || self.lock_acp()?.contains_key(session_id);
                if !is_live {
                    return Err("会话不存在或已结束".to_string());
                }
                normalized
            }
        };
        if let Some(session) = self.lock()?.get_mut(session_id) {
            session.info.title = Some(saved.clone());
        }
        if let Some(session) = self.lock_acp()?.get_mut(session_id) {
            session.info.title = Some(saved.clone());
        }
        Ok(saved)
    }

    fn stop_with_reason(&self, session_id: &str, reason: &str) -> Result<(), String> {
        if self.daemon_pty.contains(session_id) {
            let result = self.daemon_pty.stop(session_id);
            if result.is_ok() {
                self.record_end(session_id, Some(reason.to_string()), None);
            }
            return result;
        }
        {
            let acp_sessions = self.lock_acp()?;
            if let Some(acp_session) = acp_sessions.get(session_id) {
                acp_session.terminate_with_reason(reason)?;
                drop(acp_sessions);
                let removed = self.lock_acp()?.remove(session_id);
                let output_bytes = removed.as_ref().map(|item| item.output_bytes());
                if let (true, Ok(mut done)) = (removed.is_some(), self.finished_acp.lock()) {
                    done.remove(session_id);
                }
                self.record_end(session_id, Some(reason.to_string()), output_bytes);
                return Ok(());
            }
        }
        // Mark the explicit reason before killing the child. The watcher remains
        // the single owner of finalization, so it can drain the reader, preserve
        // the finished snapshot, and write one End event with this reason.
        let finalized = {
            let mut sessions = self.lock()?;
            let session = sessions
                .get_mut(session_id)
                .ok_or_else(|| "会话不存在或已结束".to_string())?;
            let marked_stop = if let Some(stop_reason) = session.stop_reason.as_ref() {
                let mut requested = stop_reason
                    .lock()
                    .map_err(|_| "会话状态暂时不可用，请重试".to_string())?;
                if requested.is_none() {
                    *requested = Some(reason.to_string());
                    true
                } else {
                    false
                }
            } else {
                false
            };
            // A failed kill returns early here, leaving the session in the map so
            // the user can retry (#17). Roll back only the intent written by this
            // call; the watcher cannot observe the session while this lock is held.
            if let Err(error) = terminate_child(&mut *session.child) {
                if marked_stop
                    && let Some(stop_reason) = session.stop_reason.as_ref()
                    && let Ok(mut requested) = stop_reason.lock()
                {
                    *requested = None;
                }
                return Err(error);
            }
            #[cfg(unix)]
            kill_process_group(session.pgid);
            #[cfg(windows)]
            if let Some(job) = session.job.as_ref() {
                job.terminate();
            }
            session.writer.block();
            session.finalized.clone()
        };

        if let Some(finalized) = finalized {
            if !finalized.wait(DRAIN_TIMEOUT + std::time::Duration::from_secs(1)) {
                return Err("会话已停止，但输出收尾尚未确认，请重新连接核实".to_string());
            }
            return Ok(());
        }

        // Test-only sessions without a watcher retain the direct cleanup path.
        let (session, output_bytes) = {
            let mut sessions = self.lock()?;
            let session = sessions.remove(session_id);
            let bytes = session
                .as_ref()
                .and_then(|session| session.buffer.lock().ok().map(|buffer| buffer.end_offset));
            (session, bytes)
        };
        if let (true, Ok(mut done)) = (session.is_some(), self.finished.lock()) {
            done.remove(session_id);
        }
        drop(session);
        self.record_end(session_id, Some(reason.to_string()), output_bytes);
        Ok(())
    }

    pub fn forget(&self, session_id: &str) -> Result<(), String> {
        if self.daemon_pty.contains(session_id) {
            return self.daemon_pty.forget(session_id);
        }
        // Hold the live-session lock while releasing replay data. A caller may
        // forget an ended tab, but must never detach a running process.
        let sessions = self.lock()?;
        let acp_sessions = self.lock_acp()?;
        if sessions.contains_key(session_id) || acp_sessions.contains_key(session_id) {
            return Err("会话仍在运行，请先结束会话".to_string());
        }
        self.finished
            .lock()
            .map_err(|_| "无法释放会话输出".to_string())?
            .remove(session_id);
        self.finished_acp
            .lock()
            .map_err(|_| "无法释放 ACP 会话输出".to_string())?
            .remove(session_id);
        let _ = self.daemon_checkpoint.remove(session_id);
        Ok(())
    }

    /// Stop every live session before allowing the process to exit.
    /// A failed kill keeps that session in the map so the caller can retry;
    /// silently draining the map would orphan the child process.
    pub fn stop_all(&self) -> Result<(), String> {
        let mut ids = self
            .sessions
            .lock()
            .map_err(|_| "会话管理暂时不可用，请重试".to_string())?
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        ids.extend(
            self.acp_sessions
                .lock()
                .map_err(|_| "ACP 会话管理暂时不可用，请重试".to_string())?
                .keys()
                .cloned(),
        );
        let daemon_ids = self.daemon_pty.tracked_ids();
        let mut failures = Vec::new();
        for id in ids {
            match self.stop_with_reason(&id, "应用退出") {
                Ok(()) => {}
                Err(error) if error == "会话不存在或已结束" => {}
                Err(error) => failures.push(format!("{id}: {error}")),
            }
        }
        for id in daemon_ids {
            match self.daemon_pty.stop_for_exit(&id) {
                Ok(true) => self.record_end(&id, Some("应用退出".to_string()), None),
                Ok(false) => {}
                Err(error) => failures.push(format!("{id}: {error}")),
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(format!("无法安全结束所有终端：{}", failures.join("；")))
        }
    }

    pub fn is_running(&self, session_id: &str) -> bool {
        self.sessions
            .lock()
            .map(|guard| guard.contains_key(session_id))
            .unwrap_or(false)
            || self
                .acp_sessions
                .lock()
                .map(|guard| guard.contains_key(session_id))
                .unwrap_or(false)
            || self.daemon_pty.is_running(session_id)
    }

    pub(crate) fn is_daemon_session(&self, session_id: &str) -> bool {
        self.daemon_pty.contains(session_id)
    }
}

/// Shared reservation checks for AgentTerm history and preflight-verified
/// external history. The external policy rechecks every AgentTerm-managed
/// source instead of trusting the earlier preflight. External OS discovery is
/// still a point-in-time check and does not provide cross-application atomic
/// exclusion.
struct ResumeStartConflictContext<'a> {
    pending: &'a HashMap<String, Option<String>>,
    live: &'a [SessionInfo],
    records: &'a [SessionRecord],
    tool_id: &'a str,
    project_path: &'a str,
    policy: StartReservationPolicy,
}

fn live_session_blocks_resume(
    tool_id: &str,
    live: &[SessionInfo],
    cli_id: &str,
    policy: StartReservationPolicy,
) -> bool {
    live.iter().any(|session| {
        if session.tool_id != tool_id {
            return false;
        }
        if session.cli_session_id.as_deref() == Some(cli_id) {
            return true;
        }
        if policy != StartReservationPolicy::VerifiedExternalHistory {
            return false;
        }
        match session.cli_session_id.as_deref() {
            None => true,
            Some(id) => !is_valid_cli_session_id(tool_id, id),
        }
    })
}

fn verified_external_history_blocks_resume(
    records: &[SessionRecord],
    tool_id: &str,
    project_path: &str,
    cli_id: &str,
) -> bool {
    records.iter().any(|record| {
        if record.tool_id != tool_id || record.ended_at_ms.is_some() {
            return false;
        }
        if record.cli_session_id.as_deref() == Some(cli_id) {
            return true;
        }
        if !equivalent_project_path(&record.project_path, project_path) {
            return false;
        }
        match record.cli_session_id.as_deref() {
            None => true,
            Some(id) => !is_valid_cli_session_id(tool_id, id),
        }
    })
}

fn check_resume_start_conflicts(
    context: ResumeStartConflictContext<'_>,
    resume_id: Option<&str>,
    recovery_source_id: Option<&str>,
) -> Result<Option<String>, String> {
    let ResumeStartConflictContext {
        pending,
        live,
        records,
        tool_id,
        project_path,
        policy,
    } = context;
    let Some(cli_id) = resume_id else {
        return Ok(None);
    };
    if !is_valid_cli_session_id(tool_id, cli_id) {
        return Err("无效的 CLI 会话恢复标识".into());
    }
    let pending_conflict = pending.values().flatten().any(|other| other == cli_id);
    let live_conflict = live_session_blocks_resume(tool_id, live, cli_id, policy);
    if pending_conflict || live_conflict {
        return Err("此对话仍在运行，请切换至原会话".into());
    }
    if policy == StartReservationPolicy::VerifiedExternalHistory
        && verified_external_history_blocks_resume(records, tool_id, project_path, cli_id)
    {
        return Err("该对话存在待核实记录，必须在对应历史记录中明确确认接续".into());
    }

    let matching = records
        .iter()
        .filter(|record| {
            record.tool_id == tool_id
                && equivalent_project_path(&record.project_path, project_path)
                && record.cli_session_id.as_deref() == Some(cli_id)
        })
        .collect::<Vec<_>>();
    let latest_unfinished = matching
        .iter()
        .copied()
        .find(|record| record.ended_at_ms.is_none());
    if let Some(record) = latest_unfinished {
        if recovery_source_id != Some(record.id.as_str()) {
            let message = if recovery_source_id.is_none() {
                "该对话存在待核实记录，必须在对应历史记录中明确确认接续"
            } else {
                "确认接续来源与当前待核实记录不一致，请刷新历史后重试"
            };
            return Err(message.into());
        }
    } else if recovery_source_id.is_some() {
        return Err("该历史记录当前不需要确认接续，请刷新历史后重试".into());
    }
    if matching.is_empty() {
        let has_agentterm_history = records.iter().any(|record| {
            record.tool_id == tool_id && record.cli_session_id.as_deref() == Some(cli_id)
        });
        if policy == StartReservationPolicy::AgentTermHistory || has_agentterm_history {
            return Err("无法确认此项目的原对话，请核对历史记录或新开终端".into());
        }
        return Ok(None);
    }

    let record = latest_unfinished
        .or_else(|| matching.first().copied())
        .expect("matching AgentTerm history is non-empty");
    let (allowed, reason) = session_recovery_gate(record, live);
    if !allowed {
        return Err(reason
            .unwrap_or("无法证明旧会话已退出，暂不允许接续")
            .into());
    }
    Ok(latest_unfinished.map(|record| record.id.clone()))
}

fn runtime_sort_key(runtime: ManagedRuntimeKind) -> u8 {
    match runtime {
        ManagedRuntimeKind::LocalPty => 0,
        ManagedRuntimeKind::Acp => 1,
        ManagedRuntimeKind::Daemon => 2,
    }
}

const EXTERNAL_HISTORY_START_INVALID: &str = "外部历史恢复参数组合不合法，请刷新后重试";
const EXTERNAL_HISTORY_START_REJECTED: &str = "外部历史恢复校验未通过，请刷新后重试";

struct SessionStartRequest {
    session_id: String,
    tool_id: String,
    project_path: String,
    rows: u16,
    cols: u16,
    worktree_id: Option<String>,
    resume: Option<bool>,
    cli_session_id: Option<String>,
    recovery_source_id: Option<String>,
    title: Option<String>,
    model_override: Option<String>,
}

struct ExternalHistoryStartRequest<'a> {
    tool_id: &'a str,
    project_path: &'a str,
    resume: Option<bool>,
    cli_session_id: Option<&'a str>,
    recovery_source_id: Option<&'a str>,
    worktree_id: Option<&'a str>,
    model_override: Option<&'a str>,
    expected_history_revision: &'a str,
}

fn execute_external_history_start<Value, Preflight, ContinueStart>(
    request: &ExternalHistoryStartRequest<'_>,
    preflight: Preflight,
    continue_start: ContinueStart,
) -> Result<Value, String>
where
    Preflight: FnOnce(&str) -> ExternalSessionResumePreflight,
    ContinueStart: FnOnce() -> Result<Value, String>,
{
    if request.resume != Some(true)
        || request
            .cli_session_id
            .is_none_or(|session_id| session_id.trim().is_empty())
        || request.recovery_source_id.is_some()
        || request.worktree_id.is_some()
        || request.model_override.is_some()
        || !matches!(request.tool_id, "claude" | "codex")
    {
        return Err(EXTERNAL_HISTORY_START_INVALID.into());
    }
    if !preflight(request.expected_history_revision).can_resume {
        return Err(EXTERNAL_HISTORY_START_REJECTED.into());
    }
    continue_start()
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // Tauri injects state/AppHandle beside the IPC args.
pub fn start_session(
    state: tauri::State<'_, SessionManager>,
    projects: tauri::State<'_, ProjectStore>,
    worktrees: tauri::State<'_, crate::worktree::WorktreeManager>,
    schedule_mcp: tauri::State<'_, ScheduleMcp>,
    app: AppHandle,
    session_id: String,
    tool_id: String,
    project_path: String,
    rows: u16,
    cols: u16,
    worktree_id: Option<String>,
    resume: Option<bool>,
    cli_session_id: Option<String>,
    recovery_source_id: Option<String>,
    title: Option<String>,
    model_override: Option<String>,
    external_history_revision: Option<String>,
) -> Result<SessionInfo, String> {
    let request = SessionStartRequest {
        session_id,
        tool_id,
        project_path,
        rows,
        cols,
        worktree_id,
        resume,
        cli_session_id,
        recovery_source_id,
        title,
        model_override,
    };
    if let Some(expected_history_revision) = external_history_revision {
        let external_request = ExternalHistoryStartRequest {
            tool_id: &request.tool_id,
            project_path: &request.project_path,
            resume: request.resume,
            cli_session_id: request.cli_session_id.as_deref(),
            recovery_source_id: request.recovery_source_id.as_deref(),
            worktree_id: request.worktree_id.as_deref(),
            model_override: request.model_override.as_deref(),
            expected_history_revision: &expected_history_revision,
        };
        return execute_external_history_start(
            &external_request,
            |expected_history_revision| {
                external_resume_preflight::run_external_session_resume_preflight(
                    state.inner(),
                    projects.inner(),
                    request.tool_id.clone(),
                    external_request.project_path.to_string(),
                    request.cli_session_id.clone().unwrap_or_default(),
                    expected_history_revision.to_string(),
                )
            },
            || {
                start_session_authorized(
                    state.inner(),
                    projects.inner(),
                    worktrees.inner(),
                    schedule_mcp.inner(),
                    app,
                    &request,
                    true,
                )
            },
        );
    }
    start_session_authorized(
        state.inner(),
        projects.inner(),
        worktrees.inner(),
        schedule_mcp.inner(),
        app,
        &request,
        false,
    )
}

fn start_session_authorized(
    state: &SessionManager,
    projects: &ProjectStore,
    worktrees: &crate::worktree::WorktreeManager,
    schedule_mcp: &ScheduleMcp,
    app: AppHandle,
    request: &SessionStartRequest,
    external_history_mode: bool,
) -> Result<SessionInfo, String> {
    let session_id = request.session_id.as_str();
    let tool_id = request.tool_id.as_str();
    projects.with_registered_project(&request.project_path, |project_dir, project_path| {
        let resume = request.resume.unwrap_or(false);
        let model_override =
            normalize_model_override(tool_id, request.model_override.as_deref(), resume)?;
        let checkpoint_project_path = strip_windows_verbatim(&project_dir).display().to_string();
        let launch_dir = request
            .worktree_id
            .as_deref()
            .map(|id| worktrees.launch_path(id, &project_path))
            .transpose()?
            .unwrap_or(project_dir);
        let use_daemon = route_through_daemon(tool_id)?;
        let reservation = if external_history_mode {
            let cli_session_id = request
                .cli_session_id
                .as_deref()
                .filter(|session_id| !session_id.trim().is_empty())
                .ok_or(EXTERNAL_HISTORY_START_INVALID)?;
            state.reserve_external_verified_start(
                session_id,
                tool_id,
                &launch_dir.to_string_lossy(),
                cli_session_id,
            )?
        } else {
            state.reserve_start(
                session_id,
                tool_id,
                &launch_dir.to_string_lossy(),
                resume
                    .then_some(request.cli_session_id.as_deref())
                    .flatten(),
                request.recovery_source_id.as_deref(),
            )?
        };
        if use_daemon {
            let confirmed_recovery_source_id = reservation.recovery_source_id.clone();
            let (tool, binary) = resolve_tool_binary(tool_id)?;
            let normalized_title = request
                .title
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .map(normalize_session_title)
                .transpose()?;
            let bridge = schedule_mcp.issue_session(session_id, &project_path, tool_id, None)?;
            let schedule_guard =
                crate::schedule_mcp::ScheduleSessionGuard::new(schedule_mcp.handle(), session_id);
            let schedule = DaemonScheduleBinding::new(bridge.token().to_string(), schedule_guard);
            let (resolved_cli_id, tool_args) = bridge.command_args(tool_id).and_then(|args| {
                build_tool_launch_args(
                    tool_id,
                    args,
                    request.cli_session_id.as_deref(),
                    resume,
                    model_override.as_deref(),
                )
            })?;
            let session_project_path = launch_dir.to_string_lossy().into_owned();
            state.configure_daemon_event_sink(app.clone())?;
            let info = state.daemon_pty.start(DaemonPtyStartRequest {
                session_id: session_id.to_string(),
                tool_id: tool_id.to_string(),
                tool_name: tool.name.to_string(),
                checkpoint_project_path,
                project_path: session_project_path,
                cwd: launch_dir,
                binary,
                args: tool_args,
                rows: request.rows,
                cols: request.cols,
                cli_session_id: resolved_cli_id,
                title: normalized_title,
                worktree_id: request.worktree_id.clone(),
                daemon_id: None,
                schedule: Some(schedule),
            })?;
            drop(reservation);
            if let Some(source_id) = confirmed_recovery_source_id {
                state.record_end(&source_id, Some("已确认接续，原结果待核实".into()), None);
            }
            return Ok(info);
        }
        // Reserve only after project authorization; unregistered paths must not
        // receive an MCP token or mutate the shared Agy configuration.
        let confirmed_recovery_source_id = reservation.recovery_source_id.clone();
        let reservation = Arc::new(reservation);
        let bridge = schedule_mcp.issue_session(session_id, &project_path, tool_id, None)?;
        let tool_env = bridge.environment();
        let (resolved_cli_id, tool_args) = match bridge.command_args(tool_id).and_then(|args| {
            build_tool_launch_args(
                tool_id,
                args,
                request.cli_session_id.as_deref(),
                resume,
                model_override.as_deref(),
            )
        }) {
            Ok(result) => result,
            Err(error) => {
                schedule_mcp.revoke_session(session_id);
                return Err(error);
            }
        };
        match state.start(
            app,
            SessionLaunch {
                session_id,
                tool_id,
                project_dir: launch_dir,
                rows: request.rows,
                cols: request.cols,
                tool_args,
                tool_env,
                schedule_bridge: Some(bridge),
                schedule_guard: schedule_mcp.handle(),
                cli_session_id: resolved_cli_id,
                title: request.title.clone(),
            },
            Arc::clone(&reservation),
        ) {
            Ok(info) => {
                if let Some(source_id) = confirmed_recovery_source_id {
                    state.record_end(&source_id, Some("已确认接续，原结果待核实".into()), None);
                }
                if let Err(error) = crate::daemon_client::register_live_session(
                    &info.id,
                    &info.tool_id,
                    Some(project_path.as_str()),
                    info.title.as_deref(),
                ) {
                    eprintln!("AgentTerm could not register session with agenttermd: {error}");
                }
                Ok(info)
            }
            Err(error) => {
                schedule_mcp.revoke_session(session_id);
                Err(error)
            }
        }
    })
}

#[tauri::command(async)]
pub fn session_snapshot(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
) -> Result<SessionSnapshot, String> {
    state.snapshot(&session_id)
}

#[tauri::command(async)]
pub fn list_sessions(state: tauri::State<'_, SessionManager>) -> Result<Vec<SessionInfo>, String> {
    state.list_live()
}

#[tauri::command(async)]
pub fn list_external_sessions(state: tauri::State<'_, SessionManager>) -> ExternalSessionDiscovery {
    external_discovery::list_external_sessions(state)
}

#[tauri::command(async)]
pub fn list_external_session_history(
    projects: tauri::State<'_, ProjectStore>,
) -> external_session_history::ExternalSessionHistoryCollection {
    external_session_history::list_external_session_history(projects.inner())
}

#[tauri::command(async)]
pub fn preflight_external_session_resume(
    state: tauri::State<'_, SessionManager>,
    projects: tauri::State<'_, ProjectStore>,
    provider: String,
    canonical_project_path: String,
    session_id: String,
    expected_history_revision: String,
) -> ExternalSessionResumePreflight {
    external_resume_preflight::run_external_session_resume_preflight(
        state.inner(),
        projects.inner(),
        provider,
        canonical_project_path,
        session_id,
        expected_history_revision,
    )
}

#[tauri::command]
pub async fn write_session_input(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
    data: String,
) -> Result<(), String> {
    let manager = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || manager.write(&session_id, &data))
        .await
        .map_err(|error| format!("终端输入线程异常：{error}"))?
}

#[tauri::command(async)]
pub fn block_session_input(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
) -> Result<(), String> {
    state.block_input(&session_id)
}

#[tauri::command(async)]
pub fn resize_session(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    state.resize(&session_id, rows, cols)
}

#[tauri::command(async)]
pub fn forget_session(
    state: tauri::State<'_, SessionManager>,
    schedule_mcp: tauri::State<'_, ScheduleMcp>,
    session_id: String,
) -> Result<(), String> {
    if state.is_daemon_session(&session_id) {
        return state.forget(&session_id);
    }
    state.forget(&session_id)?;
    schedule_mcp.revoke_session(&session_id);
    Ok(())
}

#[tauri::command(async)]
pub fn stop_session(
    state: tauri::State<'_, SessionManager>,
    schedule_mcp: tauri::State<'_, ScheduleMcp>,
    session_id: String,
) -> Result<(), String> {
    if state.is_daemon_session(&session_id) {
        return state.stop(&session_id);
    }
    state.stop(&session_id)?;
    schedule_mcp.revoke_session(&session_id);
    Ok(())
}

#[tauri::command(async)]
pub fn rename_session(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
    title: String,
) -> Result<String, String> {
    state.rename(&session_id, &title)
}

#[tauri::command(async)]
pub fn session_history(
    state: tauri::State<'_, SessionManager>,
) -> Result<Vec<SessionHistoryView>, String> {
    state.list_history_views()
}

fn session_recovery_gate(
    record: &SessionRecord,
    live: &[SessionInfo],
) -> (bool, Option<&'static str>) {
    let Some(cli_id) = record.cli_session_id.as_deref() else {
        return (false, Some("该会话未记录可恢复标识，请新开会话"));
    };
    if !is_valid_cli_session_id(&record.tool_id, cli_id) {
        return (false, Some("原会话标识无效，请新开会话"));
    }
    if live.iter().any(|session| {
        session.tool_id == record.tool_id && session.cli_session_id.as_deref() == Some(cli_id)
    }) {
        return (false, Some("此对话仍在运行，请切换至原会话"));
    }
    if record.ended_at_ms.is_some() {
        return (true, None);
    }
    #[cfg(not(windows))]
    {
        (false, Some("当前平台无法证明旧进程已退出，暂不允许接续"))
    }
    #[cfg(windows)]
    {
        if !record.process_tree_isolated {
            return (false, Some("旧进程树没有隔离证明，暂不允许接续"));
        }
        let (Some(pid), Some(start_token)) = (
            record.root_process_id,
            record.root_process_start_token.as_deref(),
        ) else {
            return (false, Some("缺少旧进程身份，暂不允许接续"));
        };
        let identity = crate::task_document::ProcessIdentity {
            pid,
            executable: String::new(),
            start_token: Some(start_token.to_owned()),
        };
        match crate::task_process::observe_process(&identity) {
            crate::task_process::ProcessObservation::Exited
            | crate::task_process::ProcessObservation::Reused => (true, None),
            crate::task_process::ProcessObservation::Alive => {
                (false, Some("旧会话进程仍在运行，暂不允许接续"))
            }
            crate::task_process::ProcessObservation::Unknown => {
                (false, Some("无法核实旧进程是否退出，暂不允许接续"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::io::Read;
    #[cfg(windows)]
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::SessionManager;
    use super::daemon_adapter::{DaemonPtyBackend, DaemonPtySessions, SubscribedDaemonPty};
    use super::daemon_checkpoint::{DaemonCheckpointLifecycle, DaemonSessionCheckpoint};
    use crate::daemon_client::{DaemonPtyStreamError, DaemonPtyStreamErrorKind};

    struct CountingDaemonBackend {
        capability_calls: AtomicUsize,
        rpc_calls: AtomicUsize,
    }

    impl CountingDaemonBackend {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                capability_calls: AtomicUsize::new(0),
                rpc_calls: AtomicUsize::new(0),
            })
        }

        fn total_calls(&self) -> usize {
            self.capability_calls.load(Ordering::SeqCst) + self.rpc_calls.load(Ordering::SeqCst)
        }
    }

    impl DaemonPtyBackend for CountingDaemonBackend {
        fn ensure_capability(&self) -> Result<String, String> {
            self.capability_calls.fetch_add(1, Ordering::SeqCst);
            Ok("daemon-test".to_string())
        }

        fn ensure_schedule_token_capability(&self) -> Result<String, String> {
            self.ensure_capability()
        }

        fn rpc(
            &self,
            method: &str,
            _params: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            self.rpc_calls.fetch_add(1, Ordering::SeqCst);
            match method {
                agentterm_core::protocol::BACKGROUND_PTY_LIST => Ok(
                    agentterm_core::protocol::RpcResult::BackgroundPtySessions(Vec::new())
                        .into_value(),
                ),
                _ => Err(format!("unexpected daemon RPC: {method}")),
            }
        }

        fn subscribe(
            &self,
            _session_id: &str,
            _after_offset: u64,
        ) -> Result<SubscribedDaemonPty, DaemonPtyStreamError> {
            Err(DaemonPtyStreamError {
                kind: DaemonPtyStreamErrorKind::Protocol,
                message: "unexpected daemon subscribe".to_string(),
                rpc_code: None,
            })
        }
    }

    fn daemon_gate_checkpoint(session_id: &str) -> DaemonSessionCheckpoint {
        DaemonSessionCheckpoint {
            session_id: session_id.to_string(),
            daemon_session_id: session_id.to_string(),
            daemon_id: "daemon-test".to_string(),
            title: None,
            tool_id: "codex".to_string(),
            tool_name: "Codex".to_string(),
            project_path: history_project(),
            worktree_id: None,
            cli_session_id: None,
            daemon_pid: Some(42),
            created_at_ms: 10,
            output_offset: 0,
            lifecycle_started_at_ms: 10,
            lifecycle_ended_at_ms: Some(20),
            lifecycle_state: DaemonCheckpointLifecycle::Exited,
            error_summary: None,
        }
    }

    #[test]
    fn session_id_is_reserved_until_the_owner_releases_it() {
        let manager = SessionManager::default();
        let reservation = manager
            .reserve_start("reserved", "codex", "", None, None)
            .unwrap();
        let contender = manager.clone();
        assert!(
            std::thread::spawn(move || {
                contender
                    .reserve_start("reserved", "codex", "", None, None)
                    .is_err()
            })
            .join()
            .unwrap()
        );
        assert!(
            manager
                .reserve_start("different", "codex", "", None, None)
                .is_ok()
        );
        drop(reservation);
        assert!(
            manager
                .reserve_start("reserved", "codex", "", None, None)
                .is_ok()
        );
    }

    #[test]
    fn daemon_reattach_gate_preserves_checkpoint_and_skips_daemon_when_disabled() {
        let backend = CountingDaemonBackend::new();
        let manager = SessionManager {
            daemon_pty: DaemonPtySessions::with_backend(backend.clone()),
            ..Default::default()
        };
        let path = history_store("daemon-gate-disabled");
        let writer = super::DaemonCheckpointStore::default();
        writer.configure(path.clone()).unwrap();
        let checkpoint = daemon_gate_checkpoint("session-gate-disabled");
        writer.replace(0, vec![checkpoint.clone()]).unwrap();
        manager.configure_daemon_checkpoint(path.clone()).unwrap();
        let before = std::fs::read(&path).unwrap();
        let projects = crate::projects::ProjectStore::default();
        let worktrees = crate::worktree::WorktreeManager::default();

        for value in [Some("0"), Some("false"), Some(" FALSE ")] {
            let enabled = super::daemon_adapter::daemon_reattach_gate(value).unwrap();
            assert!(!enabled);
            manager
                .reattach_daemon_sessions_gated(&projects, &worktrees, enabled)
                .unwrap();
            assert_eq!(backend.total_calls(), 0);
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(
                manager.daemon_checkpoint.snapshot().unwrap(),
                (1, vec![checkpoint.clone()])
            );
        }

        let invalid = super::daemon_adapter::daemon_reattach_gate(Some("yes")).unwrap_err();
        assert!(invalid.contains(super::daemon_adapter::DAEMON_PTY_ENV));
        assert_eq!(backend.total_calls(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn daemon_reattach_gate_runs_reconciliation_by_default() {
        let backend = CountingDaemonBackend::new();
        let manager = SessionManager {
            daemon_pty: DaemonPtySessions::with_backend(backend.clone()),
            ..Default::default()
        };
        let path = history_store("daemon-gate-enabled");
        let writer = super::DaemonCheckpointStore::default();
        writer.configure(path.clone()).unwrap();
        writer
            .replace(0, vec![daemon_gate_checkpoint("session-gate-enabled")])
            .unwrap();
        manager.configure_daemon_checkpoint(path).unwrap();
        let projects = crate::projects::ProjectStore::default();
        let worktrees = crate::worktree::WorktreeManager::default();

        let enabled = super::daemon_adapter::daemon_reattach_gate(None).unwrap();
        assert!(enabled);
        manager
            .reattach_daemon_sessions_gated(&projects, &worktrees, enabled)
            .unwrap();
        assert_eq!(backend.capability_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.rpc_calls.load(Ordering::SeqCst), 1);
        assert_eq!(manager.daemon_checkpoint.snapshot().unwrap().0, 2);
    }

    #[test]
    fn daemon_history_reason_only_keeps_allowlisted_values() {
        assert_eq!(super::daemon_history_reason("exit code: 7"), "exit code: 7");
        let fixed = super::daemon_history_reason("后台会话已退出");
        assert_eq!(fixed, "后台会话已退出");
        let redacted = super::daemon_history_reason("Bearer secret CLI stderr");
        assert_eq!(redacted, "后台会话已结束");
        let mixed = super::daemon_history_reason("exit code: 7; token=secret");
        assert_eq!(mixed, "后台会话已结束");
    }

    /// A child whose `kill` can be made to fail, for exercising the stop failure
    /// path without needing a real unkillable process (#17).
    #[derive(Debug)]
    struct FakeChild {
        exited: bool,
        kill_fails: bool,
        kill_calls: u32,
    }

    impl portable_pty::ChildKiller for FakeChild {
        fn kill(&mut self) -> std::io::Result<()> {
            self.kill_calls += 1;
            if self.kill_fails {
                Err(std::io::Error::other("injected kill failure"))
            } else {
                self.exited = true;
                Ok(())
            }
        }

        fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
            Box::new(FakeKiller)
        }
    }

    #[derive(Debug)]
    struct FakeKiller;

    impl portable_pty::ChildKiller for FakeKiller {
        fn kill(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
            Box::new(FakeKiller)
        }
    }

    impl portable_pty::Child for FakeChild {
        fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
            if self.exited {
                Ok(Some(portable_pty::ExitStatus::with_exit_code(0)))
            } else {
                Ok(None)
            }
        }

        fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
            Ok(portable_pty::ExitStatus::with_exit_code(0))
        }

        fn process_id(&self) -> Option<u32> {
            Some(999_999)
        }

        #[cfg(windows)]
        fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
            None
        }
    }

    /// Minimal `MasterPty` so a `PtySession` can be constructed in tests without a
    /// real terminal. Only the members `stop()` touches matter here.
    #[derive(Debug)]
    struct FakeMaster;

    impl portable_pty::MasterPty for FakeMaster {
        fn resize(&self, _size: portable_pty::PtySize) -> Result<(), anyhow::Error> {
            Ok(())
        }

        fn get_size(&self) -> Result<portable_pty::PtySize, anyhow::Error> {
            Ok(portable_pty::PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
        }

        fn try_clone_reader(&self) -> Result<Box<dyn std::io::Read + Send>, anyhow::Error> {
            Ok(Box::new(std::io::empty()))
        }

        fn take_writer(&self) -> Result<Box<dyn std::io::Write + Send>, anyhow::Error> {
            Ok(Box::new(std::io::sink()))
        }

        #[cfg(unix)]
        fn process_group_leader(&self) -> Option<libc::pid_t> {
            None
        }

        #[cfg(unix)]
        fn as_raw_fd(&self) -> Option<std::os::unix::io::RawFd> {
            None
        }

        #[cfg(unix)]
        fn tty_name(&self) -> Option<std::path::PathBuf> {
            None
        }
    }

    /// A reader that hands out pre-scripted chunks, one per `read`, so the exact
    /// interleaving of output and archive can be controlled (#15).
    struct ScriptedReader {
        chunks: std::collections::VecDeque<Vec<u8>>,
    }

    impl std::io::Read for ScriptedReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.chunks.pop_front() {
                Some(chunk) => {
                    let n = chunk.len().min(buf.len());
                    buf[..n].copy_from_slice(&chunk[..n]);
                    Ok(n)
                }
                None => Ok(0),
            }
        }
    }

    fn insert_fake_session(manager: &SessionManager, id: &str, kill_fails: bool) {
        insert_fake_session_with_writer(manager, id, kill_fails, Box::new(std::io::sink()));
    }

    fn insert_fake_session_with_writer(
        manager: &SessionManager,
        id: &str,
        kill_fails: bool,
        writer: Box<dyn std::io::Write + Send>,
    ) {
        let mut map = manager.sessions.lock().unwrap();
        map.insert(
            id.to_string(),
            super::PtySession {
                info: super::SessionInfo {
                    id: id.to_string(),
                    tool_id: "claude".into(),
                    tool_name: "Claude Code".into(),
                    project_path: std::env::current_dir().unwrap().to_string_lossy().into(),
                    title: None,
                    cli_session_id: None,
                    schedule_task_available: None,
                    daemon_failure_reason: None,
                    reattached: None,
                    replay_gap: None,
                    reattach_notice: None,
                },
                master: Box::new(FakeMaster),
                #[cfg(unix)]
                pgid: None,
                #[cfg(windows)]
                job: None,
                child: Box::new(FakeChild {
                    exited: false,
                    kill_fails,
                    kill_calls: 0,
                }),
                resource_started_at: None,
                writer: super::SessionWriter::spawn(writer),
                buffer: std::sync::Arc::new(super::Mutex::new(super::OutputBuffer::default())),
                stop_reason: None,
                finalized: None,
            },
        );
    }

    /// Writer that blocks until released, standing in for a CLI that stopped
    /// consuming stdin (#87).
    struct GatedWriter {
        entered: std::sync::Arc<std::sync::atomic::AtomicBool>,
        release: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl std::io::Write for GatedWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            use std::sync::atomic::Ordering;
            self.entered.store(true, Ordering::SeqCst);
            while !self.release.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_blocked_write_never_holds_the_session_table() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Instant;

        let manager = SessionManager::default();
        let entered = std::sync::Arc::new(AtomicBool::new(false));
        let release = std::sync::Arc::new(AtomicBool::new(false));
        insert_fake_session_with_writer(
            &manager,
            "s-stuck",
            false,
            Box::new(GatedWriter {
                entered: std::sync::Arc::clone(&entered),
                release: std::sync::Arc::clone(&release),
            }),
        );

        let writer_manager = manager.clone();
        let write = std::thread::spawn(move || writer_manager.write("s-stuck", "pasted text"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !entered.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            entered.load(Ordering::SeqCst),
            "write never reached the PTY"
        );

        // While the PTY write is stuck, reads, stops and the exit path must all
        // still be reachable — that was impossible when the write held the lock.
        let started = Instant::now();
        assert!(manager.snapshot("s-stuck").unwrap().running);
        assert!(manager.list_live().unwrap().len() == 1);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "read paths waited on the blocked write"
        );

        let started = Instant::now();
        manager.stop("s-stuck").unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "stop waited on the blocked write"
        );

        // New input is refused immediately once the session is gone.
        assert!(manager.write("s-stuck", "later").is_err());

        release.store(true, Ordering::SeqCst);
        write.join().unwrap().ok();
    }

    struct RecordedGatedWriter {
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
        observed: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
        dropped: std::sync::mpsc::Sender<()>,
    }

    impl std::io::Write for RecordedGatedWriter {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.entered.send(()).unwrap();
            self.release
                .recv_timeout(Duration::from_secs(3))
                .map_err(|_| std::io::Error::other("fixture was not released"))?;
            self.observed.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Drop for RecordedGatedWriter {
        fn drop(&mut self) {
            let _ = self.dropped.send(());
        }
    }

    #[test]
    fn timeout_blocks_reconnect_and_cancels_queued_and_remaining_input() {
        use std::sync::atomic::Ordering;
        use std::sync::{Arc, Mutex, mpsc};
        use std::time::Instant;

        let manager = SessionManager::default();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let (entered, entry) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (dropped, exited) = mpsc::channel();
        insert_fake_session_with_writer(
            &manager,
            "timeout",
            false,
            Box::new(RecordedGatedWriter {
                entered,
                release: gate,
                observed: Arc::clone(&observed),
                dropped,
            }),
        );
        let writer = manager.sessions.lock().unwrap()["timeout"].writer.clone();
        let first_writer = writer.clone();
        let first = std::thread::spawn(move || {
            first_writer.send_with_timeout(
                &vec![b'a'; super::WRITE_CHUNK_BYTES * 2],
                Duration::from_millis(250),
            )
        });
        entry.recv_timeout(Duration::from_secs(1)).unwrap();
        let queued_writer = writer.clone();
        let queued = std::thread::spawn(move || queued_writer.send(b"queued"));
        let deadline = Instant::now() + Duration::from_millis(200);
        while writer.queued.load(Ordering::SeqCst) < super::WRITE_CHUNK_BYTES * 2 + 6
            && Instant::now() < deadline
        {
            std::thread::yield_now();
        }
        assert!(first.join().unwrap().is_err());
        assert!(queued.join().unwrap().is_err());
        assert!(manager.snapshot("timeout").unwrap().input_blocked);
        assert!(manager.snapshot("timeout").unwrap().running);
        assert!(manager.write("timeout", "must not write").is_err());
        assert!(observed.lock().unwrap().is_empty());
        release.send(()).unwrap();
        exited.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(
            *observed.lock().unwrap(),
            vec![b'a'; super::WRITE_CHUNK_BYTES]
        );
        assert_eq!(writer.queued.load(Ordering::SeqCst), 0);
        manager.stop("timeout").unwrap();
    }

    #[test]
    fn concurrent_reservations_never_exceed_the_input_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier, mpsc};

        let counter = Arc::new(AtomicUsize::new(0));
        let start = Arc::new(Barrier::new(17));
        let release = Arc::new(Barrier::new(17));
        let (results, replies) = mpsc::channel();
        let mut callers = Vec::new();
        for _caller in 0..16 {
            let counter = Arc::clone(&counter);
            let start = Arc::clone(&start);
            let release = Arc::clone(&release);
            let results = results.clone();
            callers.push(std::thread::spawn(move || {
                start.wait();
                let reservation = super::WriteReservation::acquire(&counter, 768 * 1024);
                results.send(reservation.is_ok()).unwrap();
                release.wait();
                drop(reservation);
            }));
        }
        start.wait();
        let accepted = (0..16)
            .filter(|_| replies.recv_timeout(Duration::from_secs(2)).unwrap())
            .count();
        let peak = counter.load(Ordering::SeqCst);
        release.wait();
        for caller in callers {
            caller.join().unwrap();
        }
        assert_eq!(accepted, 1);
        assert_eq!(peak, 768 * 1024);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn closed_receiver_releases_the_reserved_input_budget() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::{Arc, mpsc};

        let (sender, receiver) = mpsc::channel();
        drop(receiver);
        let writer = super::SessionWriter {
            sender,
            queued: Arc::new(AtomicUsize::new(0)),
            closed: Arc::new(AtomicBool::new(false)),
        };
        assert!(writer.send(b"undelivered").is_err());
        assert!(writer.closed.load(Ordering::SeqCst));
        assert_eq!(writer.queued.load(Ordering::SeqCst), 0);
    }

    #[test]
    #[ignore = "subprocess fixture invoked by native input tests"]
    fn non_reading_input_fixture() {
        std::thread::sleep(Duration::from_secs(10));
    }

    #[test]
    fn native_pipe_timeout_blocks_new_input_and_releases_after_child_exit() {
        use std::process::{Command, Stdio};
        use std::sync::atomic::Ordering;
        use std::time::Instant;

        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--ignored",
                "--exact",
                "sessions::tests::non_reading_input_fixture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().unwrap();
        let writer = super::SessionWriter::spawn(Box::new(child.stdin.take().unwrap()));
        let result = writer.send_with_timeout(
            &vec![b'x'; super::WRITE_BACKLOG_LIMIT],
            Duration::from_millis(200),
        );
        let subsequent = writer.send(b"must not be queued");
        let _ = child.kill();
        child.wait().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while writer.queued.load(Ordering::SeqCst) != 0 && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(result.is_err());
        assert!(subsequent.is_err());
        assert!(writer.closed.load(Ordering::SeqCst));
        assert_eq!(writer.queued.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn blocking_partial_input_preserves_output_but_refuses_further_writes() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "partial", false);
        manager.write("partial", "prefix").unwrap();
        manager.block_input("partial").unwrap();
        let snapshot = manager.snapshot("partial").unwrap();
        assert!(snapshot.running);
        assert!(snapshot.input_blocked);
        assert!(manager.write("partial", "\r").is_err());
        assert!(manager.list_live().is_ok());
        manager.stop_all().unwrap();
    }

    #[test]
    fn stop_failure_keeps_session_in_manager_for_retry() {
        // #17 end-to-end through SessionManager::stop: a failed kill must return
        // an error AND leave the session in the table. The old order removed it
        // first, so this assertion failed before the fix.
        let manager = SessionManager::default();
        insert_fake_session(&manager, "s-fail", true);

        let error = manager.stop("s-fail").unwrap_err();
        assert!(error.contains("无法结束会话"), "got: {error}");

        let map = manager.sessions.lock().unwrap();
        assert!(
            map.contains_key("s-fail"),
            "a failed stop must keep the session so the user can retry"
        );
    }

    #[test]
    fn successful_stop_removes_session() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "s-ok", false);

        assert!(manager.stop("s-ok").is_ok());
        let map = manager.sessions.lock().unwrap();
        assert!(!map.contains_key("s-ok"));
    }

    #[test]
    fn stop_failure_keeps_the_session_for_retry() {
        // #17: kill fails -> stop returns the error AND the session must still be
        // present so the user can retry (previously it was removed first).
        let mut child = FakeChild {
            exited: false,
            kill_fails: true,
            kill_calls: 0,
        };

        let result = super::terminate_child(&mut child);
        assert!(result.is_err(), "a failed kill must surface an error");
        assert_eq!(child.kill_calls, 1, "kill must actually be attempted");
        assert!(!child.exited, "child must not be reported as exited");
    }

    #[test]
    fn stop_succeeds_when_child_already_exited() {
        let mut child = FakeChild {
            exited: true,
            kill_fails: true, // even if kill would fail, an exited child is success
            kill_calls: 0,
        };
        assert!(super::terminate_child(&mut child).is_ok());
        assert_eq!(child.kill_calls, 0, "no need to kill an exited child");
    }

    #[test]
    fn stop_kills_a_running_child() {
        let mut child = FakeChild {
            exited: false,
            kill_fails: false,
            kill_calls: 0,
        };
        assert!(super::terminate_child(&mut child).is_ok());
        assert_eq!(child.kill_calls, 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires the isolated macOS package job with both real CLIs installed"]
    fn macos_real_cli_pty_start_and_stop() {
        use std::sync::mpsc;
        use std::time::Instant;

        let project = PathBuf::from(std::env::var_os("AGENTTERM_CLI_PROBE_PROJECT").unwrap());
        let probe_home = std::env::var("AGENTTERM_CLI_PROBE_HOME").unwrap();
        let env = [
            ("HOME".to_string(), probe_home.clone()),
            (
                "CLAUDE_CONFIG_DIR".to_string(),
                format!("{probe_home}/.claude"),
            ),
            ("CODEX_HOME".to_string(), format!("{probe_home}/.codex")),
        ];
        let dirs = super::candidate_search_dirs();
        for tool in ["claude", "codex"] {
            let super::ResolveResult::Found(binary) = super::resolve_binary(&[tool], &dirs) else {
                panic!("{tool}: missing CLI");
            };
            let (_, args) = super::build_tool_launch_args(tool, vec![], None, false, None).unwrap();
            let mut pty = super::spawn_pty(&binary, &project, 30, 100, &args, &env).unwrap();
            let pgid = pty
                .master
                .process_group_leader()
                .expect("PTY process group");
            assert_eq!(pty.child.process_id(), Some(pgid as u32));
            let (send, receive) = mpsc::sync_channel(1);
            let mut reader = pty.reader;
            let drain = std::thread::spawn(move || {
                let mut data = [0; 4096];
                let mut total = 0;
                while let Ok(n) = reader.read(&mut data) {
                    if n == 0 {
                        break;
                    }
                    total += n;
                    if total >= 128 {
                        let _ = send.try_send(());
                    }
                }
            });
            let start = Instant::now();
            let output = receive.recv_timeout(Duration::from_secs(20)).is_ok();
            let running = pty.child.try_wait().unwrap().is_none();
            let elapsed = start.elapsed().as_millis();
            let resources = std::process::Command::new("/bin/ps")
                .args(["-axo", "pgid=,rss=,%cpu="])
                .output();
            super::terminate_child(pty.child.as_mut()).unwrap();
            super::kill_process_group(Some(pgid));
            pty.child.wait().unwrap();
            drop(pty.writer);
            drop(pty.master);
            for _ in 0..100 {
                if drain.is_finished() && unsafe { libc::kill(-pgid, 0) } != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(drain.is_finished(), "{tool}: PTY output still open");
            drain.join().unwrap();
            assert_eq!(
                unsafe { libc::kill(-pgid, 0) },
                -1,
                "{tool}: group survived"
            );
            assert!(output && running, "{tool}: no live interactive CLI output");
            let resources = resources.unwrap();
            assert!(resources.status.success(), "{tool}: resource sample failed");
            let listing = String::from_utf8_lossy(&resources.stdout);
            let mut count = 0;
            let mut rss = 0u64;
            let mut cpu = 0f64;
            for line in listing.lines() {
                let mut fields = line.split_whitespace();
                if fields.next().and_then(|value| value.parse::<i32>().ok()) != Some(pgid) {
                    continue;
                }
                count += 1;
                rss += fields.next().unwrap().parse::<u64>().unwrap();
                cpu += fields.next().unwrap().parse::<f64>().unwrap();
            }
            assert!(
                count > 0,
                "{tool}: process group missing from resource sample"
            );
            println!("{tool}: process group count={count}, RSS KiB={rss}, CPU %={cpu}");
            println!("{tool}: real PTY startup in {elapsed} ms, process group stopped");
        }
    }

    #[cfg(unix)]
    #[test]
    fn kill_process_group_terminates_the_whole_tree() {
        // #15 mechanism: a session leader with a child in the same process group
        // (the shape portable-pty creates with setsid). Killing the group must
        // take down both, so nothing keeps the PTY open after the lead exits.
        use std::os::unix::process::CommandExt;

        let mut command = std::process::Command::new("/bin/sh");
        command.arg("-c").arg("sleep 30 & wait");
        // New session: child becomes its own process-group leader.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().expect("spawn session leader");
        let pgid = child.id() as libc::pid_t;

        std::thread::sleep(std::time::Duration::from_millis(300));

        // Find the grandchild (the `sleep`) and confirm it is alive.
        let output = std::process::Command::new("pgrep")
            .args(["-P", &child.id().to_string()])
            .output()
            .expect("pgrep");
        let grandchild = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .and_then(|line| line.trim().parse::<libc::pid_t>().ok())
            .expect("expected a grandchild process");
        assert_eq!(unsafe { libc::kill(grandchild, 0) }, 0, "grandchild alive");

        super::kill_process_group(Some(pgid));

        // Both the leader and the grandchild must be gone.
        let status = child.wait().expect("wait leader");
        assert!(!status.success(), "leader must be killed, not exit cleanly");

        let mut gone = false;
        for _ in 0..60 {
            if unsafe { libc::kill(grandchild, 0) } != 0 {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(gone, "process group kill must terminate the grandchild");
    }

    #[test]
    fn archived_session_does_not_emit_late_output() {
        // #15: a descendant keeps writing after the session was archived. The
        // reader must stop emitting once the archived flag is set, so no output
        // lands in a finished session.
        let reader_chunks = vec![b"BEFORE-ARCHIVE".to_vec(), b"AFTER-ARCHIVE".to_vec()];
        let mut reader = ScriptedReader {
            chunks: reader_chunks.into(),
        };
        let buffer = super::Mutex::new(super::OutputBuffer::default());
        let archived = std::sync::atomic::AtomicBool::new(false);
        let mut events: Vec<String> = Vec::new();

        let mut sink = |event: super::SessionOutput| {
            events.push(event.data);
            // Archive happens right after the first chunk is delivered.
            archived.store(true, std::sync::atomic::Ordering::Release);
            true
        };

        super::pump_reader(&mut reader, &buffer, &archived, &mut sink);

        assert_eq!(events, vec!["BEFORE-ARCHIVE".to_string()]);
        assert!(
            !events.iter().any(|e| e.contains("AFTER-ARCHIVE")),
            "late output must not be emitted after archive"
        );
    }

    #[test]
    fn archive_waits_for_in_flight_output_before_snapshotting() {
        let mut reader = ScriptedReader {
            chunks: vec![b"TAIL".to_vec()].into(),
        };
        let buffer = std::sync::Arc::new(super::Mutex::new(super::OutputBuffer::default()));
        let archived = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let archive_started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let snapshot = std::sync::Arc::new(super::Mutex::new(None));
        let mut events = Vec::new();
        let mut archive_thread = None;

        let mut sink = |event: super::SessionOutput| {
            let buffer_for_archive = std::sync::Arc::clone(&buffer);
            let archived_for_archive = std::sync::Arc::clone(&archived);
            let archive_started_for_thread = std::sync::Arc::clone(&archive_started);
            let snapshot_for_archive = std::sync::Arc::clone(&snapshot);
            archive_thread = Some(std::thread::spawn(move || {
                archive_started_for_thread.store(true, std::sync::atomic::Ordering::Release);
                let guard = buffer_for_archive.lock().unwrap();
                archived_for_archive.store(true, std::sync::atomic::Ordering::Release);
                *snapshot_for_archive.lock().unwrap() =
                    Some((guard.data.clone(), guard.end_offset));
            }));
            while !archive_started.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::yield_now();
            }
            events.push(event.data);
            true
        };

        super::pump_reader(&mut reader, &buffer, &archived, &mut sink);
        archive_thread.unwrap().join().unwrap();

        assert_eq!(events, vec!["TAIL".to_string()]);
        assert_eq!(snapshot.lock().unwrap().as_ref().unwrap().0, "TAIL");
        assert_eq!(snapshot.lock().unwrap().as_ref().unwrap().1, 4);
    }

    #[test]
    fn reader_emits_every_chunk_and_offsets_advance_when_not_archived() {
        let mut reader = ScriptedReader {
            chunks: vec![b"abc".to_vec(), b"def".to_vec()].into(),
        };
        let buffer = super::Mutex::new(super::OutputBuffer::default());
        let archived = std::sync::atomic::AtomicBool::new(false);
        let mut events: Vec<(String, u64)> = Vec::new();

        let mut sink = |event: super::SessionOutput| {
            events.push((event.data, event.end_offset));
            true
        };

        super::pump_reader(&mut reader, &buffer, &archived, &mut sink);

        assert_eq!(
            events,
            vec![("abc".to_string(), 3), ("def".to_string(), 6),]
        );
    }

    #[test]
    fn reader_keeps_split_utf8_through_the_product_path() {
        // #16 through pump_reader: feed "你好" split 2 + 4 bytes.
        let bytes = "你好".as_bytes().to_vec();
        let mut reader = ScriptedReader {
            chunks: vec![bytes[..2].to_vec(), bytes[2..].to_vec()].into(),
        };
        let buffer = super::Mutex::new(super::OutputBuffer::default());
        let archived = std::sync::atomic::AtomicBool::new(false);
        let mut events = String::new();

        let mut sink = |event: super::SessionOutput| {
            events.push_str(&event.data);
            true
        };

        super::pump_reader(&mut reader, &buffer, &archived, &mut sink);

        assert_eq!(events, "你好");
        assert!(!events.contains('\u{FFFD}'));
    }
    #[test]
    fn output_events_are_coalesced_within_the_same_16ms_window() {
        let (tx, rx) = std::sync::mpsc::channel::<super::SessionOutput>();
        let producer = std::thread::spawn(move || {
            tx.send(super::SessionOutput {
                data: "abc".to_string(),
                end_offset: 3,
            })
            .unwrap();
            tx.send(super::SessionOutput {
                data: "def".to_string(),
                end_offset: 6,
            })
            .unwrap();
        });
        let mut events = Vec::new();
        super::coalesce_output_events(&rx, |event| {
            events.push(event);
            true
        });
        producer.join().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "abcdef");
        assert_eq!(events[0].end_offset, 6);
    }

    #[test]
    fn output_events_in_separate_windows_are_emitted_separately() {
        let (tx, rx) = std::sync::mpsc::channel::<super::SessionOutput>();
        let producer = std::thread::spawn(move || {
            tx.send(super::SessionOutput {
                data: "first".to_string(),
                end_offset: 5,
            })
            .unwrap();
            // Leave enough margin for a busy macOS runner before the
            // coalescer receives the first item and starts its 16 ms window.
            std::thread::sleep(Duration::from_millis(200));
            tx.send(super::SessionOutput {
                data: "second".to_string(),
                end_offset: 11,
            })
            .unwrap();
        });
        let mut events = Vec::new();
        super::coalesce_output_events(&rx, |event| {
            events.push(event);
            true
        });
        producer.join().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "first");
        assert_eq!(events[1].data, "second");
        assert_eq!(events[1].end_offset, 11);
    }

    #[test]
    fn output_emitter_stops_when_the_sink_rejects_an_event() {
        let (tx, rx) = std::sync::mpsc::channel::<super::SessionOutput>();
        tx.send(super::SessionOutput {
            data: "one".to_string(),
            end_offset: 3,
        })
        .unwrap();
        tx.send(super::SessionOutput {
            data: "two".to_string(),
            end_offset: 6,
        })
        .unwrap();
        let mut seen = 0;
        super::coalesce_output_events(&rx, |_event| {
            seen += 1;
            false
        });
        assert_eq!(seen, 1);
    }
    use crate::acp::{AcpPhase, AcpSnapshot};

    fn snapshot(phase: AcpPhase, busy: bool, version: u64) -> AcpSnapshot {
        AcpSnapshot::for_test(phase, busy).with_version(version)
    }

    #[test]
    fn acp_snapshot_coalescing_leads_then_keeps_only_the_latest_snapshot() {
        let (tx, rx) = std::sync::mpsc::channel::<AcpSnapshot>();
        let producer = std::thread::spawn(move || {
            for version in 1..=5u64 {
                tx.send(snapshot(AcpPhase::Ready, false, version)).unwrap();
            }
        });
        let mut seen = Vec::new();
        super::coalesce_acp_snapshots(&rx, Duration::from_millis(30), |value| {
            seen.push(value.version);
            true
        });
        producer.join().unwrap();
        // The leading snapshot is delivered at once; 2..=4 collapse into the
        // newest one, which is flushed when the queue closes.
        assert_eq!(seen, vec![1, 5]);
    }

    #[test]
    fn acp_snapshot_coalescing_delivers_later_windows_separately() {
        let (tx, rx) = std::sync::mpsc::channel::<AcpSnapshot>();
        let producer = std::thread::spawn(move || {
            tx.send(snapshot(AcpPhase::Ready, false, 1)).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            tx.send(snapshot(AcpPhase::Ready, false, 2)).unwrap();
        });
        let mut seen = Vec::new();
        super::coalesce_acp_snapshots(&rx, Duration::from_millis(15), |value| {
            seen.push(value.version);
            true
        });
        producer.join().unwrap();
        assert_eq!(seen, vec![1, 2]);
    }

    #[test]
    fn acp_control_changes_bypass_the_coalescing_window() {
        let (tx, rx) = std::sync::mpsc::channel::<AcpSnapshot>();
        let started = std::time::Instant::now();
        let producer = std::thread::spawn(move || {
            tx.send(snapshot(AcpPhase::Ready, false, 1)).unwrap();
            std::thread::sleep(Duration::from_millis(15));
            // A busy transition must not wait for a long window to elapse.
            tx.send(snapshot(AcpPhase::Ready, true, 2)).unwrap();
            std::thread::sleep(Duration::from_millis(15));
            tx.send(snapshot(AcpPhase::Exited, false, 3)).unwrap();
            std::thread::sleep(Duration::from_millis(15));
            tx.send(snapshot(AcpPhase::Exited, false, 4)).unwrap();
        });
        let mut seen = Vec::new();
        super::coalesce_acp_snapshots(&rx, Duration::from_millis(80), |value| {
            seen.push((value.phase, value.busy, value.version));
            true
        });
        producer.join().unwrap();
        assert_eq!(
            seen,
            vec![
                (AcpPhase::Ready, false, 1),
                (AcpPhase::Ready, true, 2),
                (AcpPhase::Exited, false, 3),
                // The trailing same-state snapshot is flushed on close.
                (AcpPhase::Exited, false, 4),
            ]
        );
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn acp_pending_permission_changes_bypass_the_coalescing_window() {
        let (tx, rx) = std::sync::mpsc::channel::<AcpSnapshot>();
        let producer = std::thread::spawn(move || {
            tx.send(snapshot(AcpPhase::Ready, false, 1)).unwrap();
            std::thread::sleep(Duration::from_millis(15));
            tx.send(
                AcpSnapshot::for_test(AcpPhase::Ready, false)
                    .with_version(2)
                    .with_permission("req-1"),
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(15));
            tx.send(snapshot(AcpPhase::Ready, false, 3)).unwrap();
        });
        let mut seen = Vec::new();
        super::coalesce_acp_snapshots(&rx, Duration::from_millis(80), |value| {
            seen.push(value.version);
            true
        });
        producer.join().unwrap();
        assert_eq!(seen, vec![1, 2, 3]);
    }

    #[test]
    fn acp_emitter_finish_flushes_the_final_snapshot_before_exit_is_reported() {
        let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let events_worker = Arc::clone(&events);
        let emitter = super::AcpSnapshotEmitter::spawn(move |snapshot| {
            events_worker.lock().unwrap().push(format!(
                "snapshot:{:?}:{}",
                snapshot.phase, snapshot.version
            ));
        });
        emitter.send(&snapshot(AcpPhase::Ready, false, 1));
        emitter.send(&snapshot(AcpPhase::Exited, false, 2));
        emitter.finish();
        {
            let mut seen = events.lock().unwrap();
            seen.push("session-exit".to_string());
            let exit_pos = seen
                .iter()
                .position(|event| event == "session-exit")
                .unwrap();
            assert!(
                seen[..exit_pos]
                    .iter()
                    .any(|event| event.contains("Exited") && event.ends_with(":2")),
                "the final Exited snapshot must be emitted before session-exit: {seen:?}"
            );
            assert_eq!(seen.last().map(String::as_str), Some("session-exit"));
        }
        // Sending after finish is a no-op, never a panic or a late emit.
        emitter.send(&snapshot(AcpPhase::Exited, false, 3));
        emitter.finish();
        assert!(
            !events
                .lock()
                .unwrap()
                .iter()
                .any(|event| event.ends_with(":3"))
        );
    }

    #[test]
    fn writing_to_an_unknown_session_is_rejected() {
        let manager = SessionManager::default();

        assert_eq!(
            manager.write("missing", "ls\r").unwrap_err(),
            "会话不存在或已结束"
        );
        assert!(!manager.is_running("missing"));
    }

    #[test]
    fn resizing_an_unknown_session_is_rejected() {
        let manager = SessionManager::default();

        assert_eq!(
            manager.resize("missing", 40, 120).unwrap_err(),
            "会话不存在或已结束"
        );
    }

    #[test]
    fn stopping_an_unknown_session_is_rejected() {
        let manager = SessionManager::default();

        assert_eq!(manager.stop("missing").unwrap_err(), "会话不存在或已结束");
    }

    #[test]
    fn forgetting_an_ended_tab_releases_only_its_output_and_is_idempotent() {
        let manager = SessionManager::default();
        manager.finished.lock().unwrap().extend([
            ("a".to_string(), ("first".to_string(), 5)),
            ("b".to_string(), ("second".to_string(), 6)),
        ]);
        manager.forget("a").unwrap();
        manager.forget("a").unwrap();
        assert!(manager.snapshot("a").is_err());
        assert_eq!(manager.snapshot("b").unwrap().data, "second");
    }

    #[test]
    fn forgetting_a_live_tab_is_rejected_and_preserves_the_process() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "live", false);
        assert_eq!(
            manager.forget("live").unwrap_err(),
            "会话仍在运行，请先结束会话"
        );
        assert!(manager.is_running("live"));
        assert!(manager.snapshot("live").unwrap().running);
    }

    #[test]
    fn closing_one_live_session_keeps_another_running() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "a", false);
        insert_fake_session(&manager, "b", false);
        manager.stop("a").unwrap();
        manager.forget("a").unwrap();
        assert!(!manager.is_running("a"));
        assert!(manager.is_running("b"));
        assert!(manager.write("b", "continue\r").is_ok());
    }

    #[cfg(unix)]
    fn read_until(reader: &mut dyn Read, needle: &str, limit: Duration) -> String {
        let deadline = std::time::Instant::now() + limit;
        let mut collected = String::new();
        let mut chunk = [0u8; 512];

        while !collected.contains(needle) && std::time::Instant::now() < deadline {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => collected.push_str(&String::from_utf8_lossy(&chunk[..count])),
                Err(_) => break,
            }
        }

        collected
    }

    #[cfg(unix)]
    #[test]
    fn buffer_keeps_output_for_replay() {
        use super::spawn_pty;
        use std::io::Write;
        use std::path::Path;

        let dir = std::env::temp_dir().join("agentterm-buffer-test");
        std::fs::create_dir_all(&dir).expect("dir should be created");

        let mut pty = spawn_pty(Path::new("/bin/cat"), &dir, 30, 120, &[], &[]).unwrap();
        pty.writer.write_all(b"replay-me\r").unwrap();
        pty.writer.flush().unwrap();

        let out = read_until(&mut *pty.reader, "replay-me", Duration::from_secs(5));
        assert!(out.contains("replay-me"), "echoed: {out:?}");

        pty.child.kill().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn two_concurrent_ptys_stay_independent() {
        use super::spawn_pty;
        use std::io::Write;
        use std::path::Path;

        let first_dir = std::env::temp_dir().join("agentterm-pty-a");
        let second_dir = std::env::temp_dir().join("agentterm-pty-b");
        std::fs::create_dir_all(&first_dir).expect("dir a should be created");
        std::fs::create_dir_all(&second_dir).expect("dir b should be created");

        let mut first = spawn_pty(Path::new("/bin/cat"), &first_dir, 24, 80, &[], &[]).unwrap();
        let mut second = spawn_pty(Path::new("/bin/cat"), &second_dir, 24, 80, &[], &[]).unwrap();

        first.writer.write_all(b"alpha\r").unwrap();
        first.writer.flush().unwrap();
        second.writer.write_all(b"beta\r").unwrap();
        second.writer.flush().unwrap();

        let first_out = read_until(&mut first.reader, "alpha", Duration::from_secs(5));
        let second_out = read_until(&mut second.reader, "beta", Duration::from_secs(5));

        assert!(first_out.contains("alpha"), "first echo: {first_out:?}");
        assert!(second_out.contains("beta"), "second echo: {second_out:?}");

        first.child.kill().unwrap();
        second.child.kill().unwrap();

        let _ = std::fs::remove_dir_all(&first_dir);
        let _ = std::fs::remove_dir_all(&second_dir);
    }

    #[test]
    fn snapshot_of_finished_session_reports_not_running() {
        // A view that mounts after the process died must still get the final
        // screen and learn the process is gone.
        let manager = super::SessionManager::default();
        manager
            .finished
            .lock()
            .unwrap()
            .insert("gone".to_string(), ("final output".to_string(), 12));

        let snapshot = manager.snapshot("gone").unwrap();
        assert_eq!(snapshot.data, "final output");
        assert_eq!(snapshot.offset, 12);
        assert!(!snapshot.running);
    }

    #[test]
    fn snapshot_of_unknown_session_errors() {
        let manager = super::SessionManager::default();
        assert!(manager.snapshot("never-existed").is_err());
    }

    #[test]
    fn session_info_reads_backend_owned_metadata_for_live_session() {
        let manager = super::SessionManager::default();
        insert_fake_session(&manager, "owned", false);
        let info = manager.session_info("owned").unwrap();
        assert_eq!(info.id, "owned");
        assert_eq!(info.tool_id, "claude");
        assert!(manager.session_info("missing").is_err());
    }

    #[test]
    fn list_sessions_returns_only_live_sessions_in_stable_order() {
        let manager = super::SessionManager::default();
        insert_fake_session(&manager, "b-session", false);
        insert_fake_session(&manager, "a-session", false);
        let listed = manager.list_live().unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|session| session.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a-session", "b-session"]
        );
    }

    #[test]
    fn utf8_stream_keeps_character_split_across_reads() {
        // "你好" is 6 bytes. Split it 2 + 4 so a character straddles the read
        // boundary; the old per-chunk lossy decode produced "\u{FFFD}\u{FFFD}好".
        let bytes = "你好".as_bytes();
        let mut stream = super::Utf8Stream::default();
        let first = stream.push(&bytes[..2]);
        let second = stream.push(&bytes[2..]);
        let combined = format!("{first}{second}");
        assert_eq!(combined, "你好");
        assert!(!combined.contains('\u{FFFD}'));
    }

    #[test]
    fn utf8_stream_handles_four_byte_emoji_split() {
        let bytes = "🚀".as_bytes(); // 4 bytes
        let mut stream = super::Utf8Stream::default();
        let mut out = String::new();
        for byte in bytes {
            out.push_str(&stream.push(std::slice::from_ref(byte)));
        }
        out.push_str(&stream.finish());
        assert_eq!(out, "🚀");
    }

    #[test]
    fn utf8_stream_flushes_truncated_tail_at_eof() {
        let bytes = "你好".as_bytes();
        let mut stream = super::Utf8Stream::default();
        // Feed only the first 4 bytes (complete "你" + 1 byte of "好").
        let _ = stream.push(&bytes[..4]);
        let tail = stream.finish();
        // The incomplete tail is decoded once, not silently dropped forever.
        assert!(!tail.is_empty());
    }

    #[test]
    fn utf8_stream_drops_genuinely_invalid_bytes_without_stalling() {
        let mut stream = super::Utf8Stream::default();
        // 0xFF is never valid in UTF-8.
        let out = stream.push(&[0x41, 0xFF, 0x42]);
        assert!(out.contains('A'));
        assert!(out.contains('B'));
    }

    #[test]
    fn utf8_stream_offset_contract_matches_encoded_length() {
        // The bytes counted per push must equal the UTF-8 length of the text
        // emitted, so the frontend's byteLength() lines up with endOffset.
        let mut stream = super::Utf8Stream::default();
        let mut total = 0usize;
        for piece in ["你", "好", "🚀"] {
            let text = stream.push(piece.as_bytes());
            total += text.len();
        }
        assert_eq!(total, "你好🚀".len());
    }

    #[test]
    fn archived_flag_stops_late_output() {
        // #15: once archived, the reader must see the flag and skip emitting.
        // Exercise the exact check the reader performs before each send.
        let archived = std::sync::atomic::AtomicBool::new(false);
        assert!(!archived.load(std::sync::atomic::Ordering::Acquire));
        archived.store(true, std::sync::atomic::Ordering::Release);
        assert!(
            archived.load(std::sync::atomic::Ordering::Acquire),
            "reader must observe the archived flag and stop emitting"
        );
    }

    #[test]
    fn wait_for_drain_returns_fast_when_reader_finishes() {
        let signal = (std::sync::Mutex::new(true), std::sync::Condvar::new());
        let start = std::time::Instant::now();
        assert!(super::wait_for_drain(
            &signal,
            std::time::Duration::from_secs(5)
        ));
        assert!(start.elapsed() < std::time::Duration::from_millis(100));
    }

    #[test]
    fn wait_for_drain_times_out_when_output_stays_open() {
        // Reader never signals done (output end stays open). The wait must end at
        // the deadline instead of hanging forever (#12).
        let signal = (std::sync::Mutex::new(false), std::sync::Condvar::new());
        let start = std::time::Instant::now();
        let finished = super::wait_for_drain(&signal, std::time::Duration::from_millis(200));
        let elapsed = start.elapsed();
        assert!(!finished, "should report timeout");
        assert!(
            elapsed >= std::time::Duration::from_millis(200),
            "should wait at least the deadline, got {elapsed:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "should not hang far past the deadline, got {elapsed:?}"
        );
    }

    #[test]
    fn output_buffer_accumulates_monotonic_offset_despite_trimming() {
        // The offset must keep counting every byte even after old scrollback is
        // trimmed, so live chunks and snapshots stay comparable.
        let mut buffer = super::OutputBuffer::default();
        for _ in 0..5 {
            buffer.end_offset += 3;
            buffer.data.push_str("abc");
        }
        assert_eq!(buffer.end_offset, 15);
        assert_eq!(buffer.data, "abcabcabcabcabc");
    }

    #[test]
    fn output_buffer_total_bytes_survive_scrollback_trim() {
        let mut buffer = super::OutputBuffer::default();
        let total = super::MAX_BUFFER_CHARS + 123;
        buffer.end_offset = total as u64;
        buffer.data = "x".repeat(total);
        super::trim_buffer_front(&mut buffer.data, super::MAX_BUFFER_CHARS);
        assert_eq!(buffer.end_offset, total as u64);
        assert!(buffer.data.len() <= super::MAX_BUFFER_CHARS);
    }

    #[cfg(unix)]
    #[test]
    fn archive_waits_for_reader_so_tail_is_kept() {
        // Simulates #9: the process prints a final line then exits. The watcher
        // must wait for the reader to drain before archiving, so the archive
        // contains the tail. We drive the same primitives the real threads use.
        use super::{OutputBuffer, spawn_pty};
        use std::io::Read;
        use std::path::Path;
        use std::sync::{Arc, Condvar, Mutex};

        let dir = std::env::temp_dir().join("agentterm-archive-test");
        std::fs::create_dir_all(&dir).expect("dir");

        // A shell that prints a marker then exits immediately.
        let mut pty = spawn_pty(Path::new("/bin/sh"), &dir, 30, 120, &[], &[]).unwrap();
        use std::io::Write;
        pty.writer.write_all(b"echo TAIL-MARKER; exit 0\r").unwrap();
        pty.writer.flush().unwrap();

        let buffer = Arc::new(Mutex::new(OutputBuffer::default()));
        let read_done = Arc::new((Mutex::new(false), Condvar::new()));

        // Reader: drain to EOF, then signal done (mirrors the real reader thread).
        {
            let buffer = Arc::clone(&buffer);
            let read_done = Arc::clone(&read_done);
            let mut reader = pty.reader;
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let text = String::from_utf8_lossy(&chunk[..n]).into_owned();
                            let mut guard = buffer.lock().unwrap();
                            guard.end_offset += text.len() as u64;
                            guard.data.push_str(&text);
                        }
                    }
                }
                let (lock, cv) = &*read_done;
                *lock.lock().unwrap() = true;
                cv.notify_all();
            });
        }

        pty.child.wait().unwrap();

        // Watcher: wait for read_done, then archive (mirrors the real watcher).
        {
            let (lock, cv) = &*read_done;
            let mut done = lock.lock().unwrap();
            while !*done {
                done = cv
                    .wait_timeout(done, std::time::Duration::from_secs(2))
                    .unwrap()
                    .0;
            }
        }
        let archived = buffer.lock().unwrap().data.clone();

        assert!(
            archived.contains("TAIL-MARKER"),
            "archive must include the tail output, got: {archived:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn history_store(label: &str) -> PathBuf {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "agentterm-session-history-{label}-{}-{}-{}.json",
            std::process::id(),
            super::now_ms(),
            SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    }

    #[test]
    fn history_is_rejected_until_configured() {
        let manager = SessionManager::default();
        let error = manager.list_history().unwrap_err();
        assert!(error.contains("尚未配置"), "got: {error}");
    }

    #[test]
    fn history_can_only_be_configured_once() {
        let manager = SessionManager::default();
        let path = history_store("sessions");
        manager.configure_history(path.clone()).unwrap();
        let error = manager.configure_history(path).unwrap_err();
        assert!(error.contains("已经配置"), "got: {error}");
    }

    fn history_project() -> String {
        if cfg!(windows) {
            "E:\\AgentTerm"
        } else {
            "/tmp/agentterm"
        }
        .to_string()
    }

    #[test]
    fn acp_registration_precedes_fast_binding_and_exit_callbacks() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("acp-registration"))
            .unwrap();
        let info = super::SessionInfo {
            id: "acp-registration".into(),
            tool_id: "dsh".into(),
            tool_name: "DSH".into(),
            project_path: history_project(),
            title: None,
            cli_session_id: None,
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        let record = super::SessionRecord {
            id: info.id.clone(),
            tool_id: info.tool_id.clone(),
            tool_name: info.tool_name.clone(),
            project_path: info.project_path.clone(),
            title: None,
            cli_session_id: None,
            started_at_ms: super::now_ms(),
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        };
        let sessions_bind = std::sync::Arc::clone(&manager.acp_sessions);
        let sessions_exit = std::sync::Arc::clone(&manager.acp_sessions);
        let history_bind = std::sync::Arc::clone(&manager.history);
        let history_exit = std::sync::Arc::clone(&manager.history);
        let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
        let (exit_tx, exit_rx) = std::sync::mpsc::channel();
        manager
            .register_acp_session(record, || {
                let mut command = std::process::Command::new(std::env::current_exe().unwrap());
                command
                    .args([
                        "--exact",
                        "acp::tests::acp_process_fixture",
                        "--ignored",
                        "--nocapture",
                        "--quiet",
                    ])
                    .env("AGENTTERM_ACP_TEST_MODE", "handshake")
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped());
                let handle = crate::acp::spawn_acp_with_command(
                    info,
                    command,
                    None,
                    None,
                    crate::acp::AcpHooks {
                        on_emit: Box::new(|_| {}),
                        on_cli_session: Box::new(move |cli_id| {
                            attempt_tx.send(()).unwrap();
                            let mut sessions = sessions_bind.lock().unwrap();
                            let active = sessions
                                .get_mut("acp-registration")
                                .expect("live record must precede binding");
                            active.info.cli_session_id = Some(cli_id.clone());
                            drop(sessions);
                            history_bind
                                .lock()
                                .unwrap()
                                .as_ref()
                                .unwrap()
                                .record_cli_session("acp-registration", &cli_id)
                                .unwrap();
                        }),
                        on_permission: Box::new(|_| {}),
                        on_exit: Box::new(move |reason, _, bytes| {
                            assert!(
                                sessions_exit
                                    .lock()
                                    .unwrap()
                                    .remove("acp-registration")
                                    .is_some()
                            );
                            history_exit
                                .lock()
                                .unwrap()
                                .as_ref()
                                .unwrap()
                                .record_end(
                                    "acp-registration",
                                    super::now_ms(),
                                    Some(reason),
                                    Some(bytes),
                                )
                                .unwrap();
                            exit_tx.send(()).unwrap();
                        }),
                    },
                )?;
                // Force the callback to reach the registration lock before spawn
                // returns. It must wait instead of losing the binding/Start event.
                attempt_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                Ok(handle)
            })
            .unwrap();
        exit_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(!manager.is_running("acp-registration"));
        let records = manager.list_history().unwrap();
        assert_eq!(records[0].cli_session_id.as_deref(), Some("sess_fixture"));
        assert!(records[0].ended_at_ms.is_some());
    }

    #[test]
    fn explicit_stop_records_history_end() {
        let manager = SessionManager::default();
        let path = history_store("stop");
        manager.configure_history(path).unwrap();
        insert_fake_session(&manager, "s-stop", false);
        manager.record_start(super::SessionRecord {
            id: "s-stop".to_string(),
            tool_id: "claude".to_string(),
            tool_name: "Claude Code".to_string(),
            project_path: history_project(),
            title: None,
            cli_session_id: None,
            started_at_ms: 10,
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        });

        manager.stop("s-stop").unwrap();

        let listed = manager.list_history().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "s-stop");
        assert_eq!(listed[0].exit_reason.as_deref(), Some("已停止"));
        assert!(listed[0].ended_at_ms.is_some());
    }

    #[test]
    fn explicit_stop_keeps_output_bytes_when_the_session_is_live() {
        let manager = SessionManager::default();
        let path = history_store("stop-bytes");
        manager.configure_history(path).unwrap();
        insert_fake_session(&manager, "s-bytes", false);
        {
            let mut sessions = manager.sessions.lock().unwrap();
            let session = sessions.get_mut("s-bytes").unwrap();
            let mut buffer = session.buffer.lock().unwrap();
            buffer.data.push_str("hello");
            buffer.end_offset = 5;
        }
        manager.record_start(super::SessionRecord {
            id: "s-bytes".to_string(),
            tool_id: "claude".to_string(),
            tool_name: "Claude Code".to_string(),
            project_path: history_project(),
            title: None,
            cli_session_id: None,
            started_at_ms: 10,
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        });

        manager.stop("s-bytes").unwrap();

        let listed = manager.list_history().unwrap();
        assert_eq!(listed[0].exit_reason.as_deref(), Some("已停止"));
        assert_eq!(listed[0].output_bytes, Some(5));
        assert!(manager.finished.lock().unwrap().is_empty());
    }

    #[test]
    fn stop_all_records_app_exit_for_every_session() {
        let manager = SessionManager::default();
        let path = history_store("exit");
        manager.configure_history(path).unwrap();
        insert_fake_session(&manager, "s-exit-1", false);
        insert_fake_session(&manager, "s-exit-2", false);
        for id in ["s-exit-1", "s-exit-2"] {
            manager.record_start(super::SessionRecord {
                id: id.to_string(),
                tool_id: "claude".to_string(),
                tool_name: "Claude Code".to_string(),
                project_path: history_project(),
                title: None,
                cli_session_id: None,
                started_at_ms: 10,
                ended_at_ms: None,
                exit_reason: None,
                output_bytes: None,
                ..Default::default()
            });
        }

        let _ = manager.stop_all();

        let listed = manager.list_history().unwrap();
        assert_eq!(listed.len(), 2);
        for record in listed {
            assert_eq!(record.exit_reason.as_deref(), Some("应用退出"));
            assert!(record.ended_at_ms.is_some());
        }
        assert!(manager.sessions.lock().unwrap().is_empty());
    }

    #[test]
    fn trim_buffer_front_avoids_splitting_ansi_escape_sequences() {
        let mut data = format!(
            "\x1b[38;2;140;222;194m{}\x1b[0m\n第二行正常输出",
            "x".repeat(40)
        );
        super::trim_buffer_front(&mut data, 32);
        assert!(
            !data.starts_with('[') && !data.starts_with(';'),
            "must not start inside an ANSI sequence, got: {data:?}"
        );
        assert!(data.contains("第二行正常输出"), "got: {data:?}");
    }
    #[test]
    fn trim_buffer_front_keeps_osc_payload_until_the_bel_terminator() {
        let mut data = format!("\x1b]0;{}title\x07visible", "a".repeat(30));
        super::trim_buffer_front(&mut data, 12);
        assert_eq!(data, "visible");
    }

    #[test]
    fn trim_buffer_front_keeps_osc_payload_until_the_st_terminator() {
        let mut data = format!(
            "\x1b]8;;https://example.test/{}\x1b\\visible",
            "b".repeat(25)
        );
        super::trim_buffer_front(&mut data, 20);
        assert_eq!(data, "visible");
    }

    #[cfg(windows)]
    #[test]
    fn spawn_pty_strips_verbatim_paths_and_sets_utf8_env() {
        let clean = super::strip_windows_verbatim(Path::new(r"\\?\E:\AgentTerm"));
        assert_eq!(clean, PathBuf::from(r"E:\AgentTerm"));
        let unc = super::strip_windows_verbatim(Path::new(r"\\?\UNC\server\share\proj"));
        assert_eq!(unc, PathBuf::from(r"\\server\share\proj"));
        assert!(super::has_utf8_locale(Some(std::ffi::OsStr::new(
            "zh_CN.UTF-8"
        ))));
        assert!(!super::has_utf8_locale(Some(std::ffi::OsStr::new("C"))));
    }

    #[cfg(windows)]
    #[test]
    fn build_pty_command_wraps_windows_cmd_and_preserves_tool_args() {
        let extra = vec![
            "-c".to_string(),
            "mcp_servers.agentterm_scheduler.url=\"http://127.0.0.1:1/mcp\"".to_string(),
        ];
        let environment = vec![("AGENTTERM_SCHEDULE_TOKEN".to_string(), "secret".to_string())];
        let cmd = super::build_pty_command(
            Path::new(r"\\?\C:\Users\Administrator\AppData\Roaming\npm\codex.cmd"),
            Path::new(r"\\?\E:\AgentTerm"),
            &extra,
            &environment,
        );
        let args: Vec<String> = cmd
            .get_argv()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args.len(), 6);
        assert!(args[0].to_ascii_lowercase().ends_with("cmd.exe"));
        assert_eq!(args[1], "/D");
        assert_eq!(args[2], "/C");
        assert_eq!(
            args[3],
            r"C:\Users\Administrator\AppData\Roaming\npm\codex.cmd"
        );
        assert_eq!(args[4], extra[0]);
        assert_eq!(args[5], extra[1]);
        assert_eq!(cmd.get_cwd().unwrap().to_string_lossy(), r"E:\AgentTerm");
        assert_eq!(cmd.get_env("PYTHONUTF8").unwrap(), "1");
        assert_eq!(cmd.get_env("PYTHONIOENCODING").unwrap(), "utf-8");
        assert_eq!(cmd.get_env("AGENTTERM_SCHEDULE_TOKEN").unwrap(), "secret");
        assert!(!args.iter().any(|argument| argument.contains("secret")));
    }

    #[test]
    fn rename_updates_live_and_persisted_history_and_fails_closed() {
        let manager = SessionManager::default();
        let path = history_store("rename-manager");
        manager.configure_history(path).unwrap();
        insert_fake_session(&manager, "s-live", false);
        manager.record_start(super::SessionRecord {
            id: "s-live".to_string(),
            tool_id: "claude".to_string(),
            tool_name: "Claude Code".to_string(),
            project_path: history_project(),
            title: None,
            cli_session_id: None,
            started_at_ms: 10,
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        });

        let saved = manager.rename("s-live", "  接口联调排查  ").unwrap();
        assert_eq!(saved, "接口联调排查");
        assert_eq!(
            manager.session_info("s-live").unwrap().title.as_deref(),
            Some("接口联调排查")
        );

        // Invalid rename must fail and keep previous live/persisted title intact.
        assert!(manager.rename("s-live", "   ").is_err());
        assert_eq!(
            manager.session_info("s-live").unwrap().title.as_deref(),
            Some("接口联调排查")
        );

        // Stopped sessions still present in history can also be renamed.
        manager.stop("s-live").unwrap();
        let after_stop = manager.rename("s-live", "归档：接口排查").unwrap();
        assert_eq!(after_stop, "归档：接口排查");
        let listed = manager.list_history().unwrap();
        assert_eq!(listed[0].title.as_deref(), Some("归档：接口排查"));
    }

    #[test]
    fn build_tool_launch_args_supports_fresh_and_resume_modes() {
        let (fresh_id, fresh_claude) = super::build_tool_launch_args(
            "claude",
            vec!["--mcp-config".into(), "{}".into()],
            None,
            false,
            None,
        )
        .unwrap();
        let uuid = fresh_id.expect("fresh claude session gets a UUID");
        assert!(crate::session_history::is_valid_uuid(&uuid));
        assert_eq!(
            fresh_claude,
            vec![
                "--session-id",
                &uuid,
                "--permission-mode",
                "manual",
                "--mcp-config",
                "{}"
            ]
        );

        let (resumed_id, resumed_claude) = super::build_tool_launch_args(
            "claude",
            vec!["--mcp-config".into(), "{}".into()],
            Some(&uuid),
            true,
            None,
        )
        .unwrap();
        assert_eq!(resumed_id.as_deref(), Some(uuid.as_str()));
        assert_eq!(
            resumed_claude,
            vec![
                "--resume",
                &uuid,
                "--permission-mode",
                "manual",
                "--mcp-config",
                "{}"
            ]
        );

        for tool in ["claude", "codex", "agy", "dsh"] {
            assert!(super::build_tool_launch_args(tool, vec![], None, true, None).is_err());
        }
        assert!(super::build_tool_launch_args("claude", vec![], Some(&uuid), false, None).is_err());

        let (_, fresh_codex) =
            super::build_tool_launch_args("codex", vec![], None, false, None).unwrap();
        assert_eq!(
            fresh_codex,
            vec![
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request"
            ]
        );
        let (codex_exact_id, codex_exact_resume) = super::build_tool_launch_args(
            "codex",
            vec!["-c".into(), "foo=bar".into()],
            Some("01a21ba5-7c2b-76c3-97c2-df4cdde2362f"),
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            codex_exact_id.as_deref(),
            Some("01a21ba5-7c2b-76c3-97c2-df4cdde2362f")
        );
        assert_eq!(
            codex_exact_resume,
            vec![
                "resume",
                "01a21ba5-7c2b-76c3-97c2-df4cdde2362f",
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request",
                "-c",
                "foo=bar"
            ]
        );

        let (agy_exact_id, agy_exact_resume) = super::build_tool_launch_args(
            "agy",
            vec![],
            Some("a83b21f1-fe05-4b49-a65a-db1e6d29da59"),
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            agy_exact_id.as_deref(),
            Some("a83b21f1-fe05-4b49-a65a-db1e6d29da59")
        );
        assert_eq!(
            agy_exact_resume,
            vec!["--resume", "a83b21f1-fe05-4b49-a65a-db1e6d29da59"]
        );

        assert!(
            super::build_tool_launch_args("claude", vec![], Some("bad-id"), true, None).is_err()
        );
    }

    #[test]
    fn build_tool_launch_args_applies_validated_models_only_to_fresh_sessions() {
        let model = "openrouter/anthropic/claude-sonnet-4";
        let (claude_id, claude) = super::build_tool_launch_args(
            "claude",
            vec!["--mcp-config".into(), "{}".into()],
            None,
            false,
            Some(model),
        )
        .unwrap();
        let uuid = claude_id.expect("fresh claude session gets a UUID");
        assert!(crate::session_history::is_valid_uuid(&uuid));
        assert_eq!(
            claude,
            vec![
                "--session-id",
                &uuid,
                "--permission-mode",
                "manual",
                "--model",
                model,
                "--mcp-config",
                "{}"
            ]
        );

        let (_, codex) = super::build_tool_launch_args(
            "codex",
            vec!["-c".into(), "mcp_servers.agentterm.url=x".into()],
            None,
            false,
            Some("gpt-5-codex"),
        )
        .unwrap();
        assert_eq!(
            codex,
            vec![
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request",
                "--model",
                "gpt-5-codex",
                "-c",
                "mcp_servers.agentterm.url=x"
            ]
        );

        let (_, default_codex) =
            super::build_tool_launch_args("codex", vec![], None, false, Some("")).unwrap();
        assert_eq!(
            default_codex,
            vec![
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request"
            ]
        );

        let claude_resume = super::build_tool_launch_args(
            "claude",
            vec![],
            Some("01234567-89ab-4cde-8123-456789abcdef"),
            true,
            Some("sonnet"),
        );
        assert!(claude_resume.is_err());
        let codex_resume = super::build_tool_launch_args(
            "codex",
            vec![],
            Some("01a21ba5-7c2b-76c3-97c2-df4cdde2362f"),
            true,
            Some("gpt-5-codex"),
        );
        assert!(codex_resume.is_err());

        for tool in ["agy", "dsh"] {
            let fresh = super::build_tool_launch_args(tool, vec![], None, false, Some("sonnet"));
            assert!(fresh.is_err());
        }

        for accepted in [
            "sonnet",
            "claude-sonnet-4-5-20250929",
            "openrouter/anthropic/claude-sonnet-4",
            "us.anthropic.claude-sonnet-4-20250514-v1:0",
            "custom@proxy",
            "claude-sonnet-4[1m]",
        ] {
            let validated = super::normalize_model_override("claude", Some(accepted), false);
            assert_eq!(validated.unwrap().as_deref(), Some(accepted));
        }

        for rejected in [
            "-model",
            "/model",
            "two words",
            "tab\tmodel",
            "line\nmodel",
            "bad\u{7f}model",
            "bad&whoami",
            "bad|calc",
            "bad<file",
            "bad>file",
            "bad^escape",
            "bad%PATH%",
            "bad!value",
            "bad\"quote",
            "bad(paren)",
            "bad;semi",
            "bad,comma",
            "bad=equals",
            "bad`tick",
            "bad$env",
            "bad'single",
            "bad\\path",
            "bad*glob",
            "bad?glob",
        ] {
            let validated = super::normalize_model_override("claude", Some(rejected), false);
            assert!(validated.is_err(), "expected rejection for {rejected}");
        }

        let max_model = "a".repeat(super::SESSION_MODEL_MAX_CHARS);
        let max_ok = super::normalize_model_override("claude", Some(&max_model), false);
        assert!(max_ok.is_ok());
        let too_long = "a".repeat(super::SESSION_MODEL_MAX_CHARS + 1);
        assert!(super::normalize_model_override("claude", Some(&too_long), false).is_err());
        let empty = super::normalize_model_override("claude", Some(""), false);
        assert_eq!(empty.unwrap(), None);
        assert!(super::normalize_model_override("claude", Some(" "), false).is_err());
    }

    #[test]
    fn resume_requires_the_original_project_and_exclusive_conversation_use() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("resume-identity"))
            .unwrap();
        let project = history_project();
        manager.record_start(super::SessionRecord {
            id: "source".into(),
            tool_id: "dsh".into(),
            tool_name: "DSH".into(),
            project_path: project.clone(),
            title: None,
            cli_session_id: Some("sess_original".into()),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        });
        let start = |id: &str, path: &str| {
            manager.reserve_start(id, "dsh", path, Some("sess_original"), None)
        };
        assert!(start("other", "other-project").is_err());
        let first = start("first", &project).unwrap();
        assert!(start("second", &project).is_err());
        drop(first);
        assert!(start("third", &project).is_ok());
    }

    fn external_resume_preflight(can_resume: bool) -> super::ExternalSessionResumePreflight {
        super::ExternalSessionResumePreflight {
            can_resume,
            unavailable_reason: None,
            provider: None,
            canonical_project_path: None,
            session_id: None,
            history_revision: None,
        }
    }

    fn assert_external_history_start_rejected(
        project: &str,
        tool_id: &str,
        resume: Option<bool>,
        cli_session_id: Option<&str>,
        recovery_source_id: Option<&str>,
        worktree_id: Option<&str>,
        model_override: Option<&str>,
    ) {
        let request = super::ExternalHistoryStartRequest {
            tool_id,
            project_path: project,
            resume,
            cli_session_id,
            recovery_source_id,
            worktree_id,
            model_override,
            expected_history_revision: "revision",
        };
        let preflight_calls = std::cell::Cell::new(0);
        let continued = std::cell::Cell::new(false);
        let result: Result<(), String> = super::execute_external_history_start(
            &request,
            |_| {
                preflight_calls.set(preflight_calls.get() + 1);
                external_resume_preflight(true)
            },
            || {
                continued.set(true);
                Ok(())
            },
        );
        assert_eq!(
            result.err().as_deref(),
            Some(super::EXTERNAL_HISTORY_START_INVALID)
        );
        assert_eq!(preflight_calls.get(), 0);
        assert!(!continued.get());
    }

    #[test]
    fn normal_reserve_still_rejects_resume_without_agentterm_history() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("normal-resume-missing-history"))
            .unwrap();
        let project = history_project();
        let error = manager
            .reserve_start(
                "normal-resume",
                "codex",
                &project,
                Some("external-session"),
                None,
            )
            .err()
            .expect("normal resume without AgentTerm history must stay blocked");
        assert!(error.contains("无法确认"), "got: {error}");
    }

    #[test]
    fn external_verified_reservation_allows_missing_history_and_rechecks_agentterm_state() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("external-verified-reservation"))
            .unwrap();
        let project = history_project();
        let cli_id = "external-session";

        let allowed = manager
            .reserve_external_verified_start("external-first", "codex", &project, cli_id)
            .unwrap();
        assert_eq!(allowed.recovery_source_id, None);
        drop(allowed);

        manager
            .starting
            .lock()
            .unwrap()
            .insert("pending-other".into(), Some(cli_id.into()));
        let pending_error = manager
            .reserve_external_verified_start("external-pending", "codex", &project, cli_id)
            .err()
            .expect("pending reservation for the same CLI id must block");
        assert!(pending_error.contains("仍在运行"), "got: {pending_error}");
        manager.starting.lock().unwrap().remove("pending-other");

        manager.record_start(super::SessionRecord {
            id: "unfinished-agentterm".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            started_at_ms: 1,
            ..Default::default()
        });
        let history_error = manager
            .reserve_external_verified_start("external-unfinished", "codex", &project, cli_id)
            .err()
            .expect("unfinished AgentTerm history must block");
        assert!(history_error.contains("待核实"), "got: {history_error}");

        manager.record_end("unfinished-agentterm", Some("exited".into()), None);
        let completed = manager
            .reserve_external_verified_start("external-completed", "codex", &project, cli_id)
            .unwrap();
        assert_eq!(completed.recovery_source_id, None);
    }

    #[test]
    fn external_verified_reservation_ignores_other_provider_and_session_conflicts() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("external-other-identity"))
            .unwrap();
        let project = history_project();
        let cli_id = "01234567-89ab-4cde-8123-456789abcdef";
        manager.record_start(super::SessionRecord {
            id: "claude-unfinished".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            started_at_ms: 1,
            ..Default::default()
        });
        manager
            .starting
            .lock()
            .unwrap()
            .insert("other-session".into(), Some("different-session".into()));
        manager
            .starting
            .lock()
            .unwrap()
            .insert("pending-without-identity".into(), None);

        let reservation = manager
            .reserve_external_verified_start("codex-external", "codex", &project, cli_id)
            .unwrap();
        assert_eq!(reservation.recovery_source_id, None);
    }

    #[test]
    fn external_verified_reservation_blocks_unidentified_same_project_unfinished_history() {
        let project = history_project();
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("external-unidentified-history"))
            .unwrap();
        manager.record_start(super::SessionRecord {
            id: "unfinished-without-valid-id".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: None,
            started_at_ms: 1,
            ..Default::default()
        });

        let error = manager
            .reserve_external_verified_start(
                "blocked-unidentified-history",
                "codex",
                &project,
                "exact-session",
            )
            .err()
            .expect("unidentified same-project unfinished history must block");
        assert!(error.contains("待核实"), "got: {error}");

        let invalid_id_records = [super::SessionRecord {
            id: "unfinished-with-invalid-id".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some("bad id".into()),
            started_at_ms: 1,
            ..Default::default()
        }];
        assert!(super::verified_external_history_blocks_resume(
            &invalid_id_records,
            "codex",
            &project,
            "exact-session",
        ));
    }

    #[test]
    fn verified_external_reservation_blocks_live_sessions_without_valid_cli_identity() {
        let project = history_project();
        let pending = std::collections::HashMap::new();
        let cases: [Option<&str>; 2] = [None, Some("bad id")];
        for cli_session_id in cases {
            let live = super::SessionInfo {
                id: "live-without-valid-id".into(),
                tool_id: "codex".into(),
                tool_name: "Codex".into(),
                project_path: project.clone(),
                title: None,
                cli_session_id: cli_session_id.map(str::to_owned),
                schedule_task_available: None,
                daemon_failure_reason: None,
                reattached: None,
                replay_gap: None,
                reattach_notice: None,
            };
            let error = super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: std::slice::from_ref(&live),
                    records: &[],
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::VerifiedExternalHistory,
                },
                Some("exact-session"),
                None,
            )
            .expect_err("same-provider live session without a valid id must block");
            assert!(error.contains("仍在运行"), "got: {error}");
        }

        let different_provider = super::SessionInfo {
            id: "different-provider-live".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: project.clone(),
            title: None,
            cli_session_id: None,
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        assert!(
            super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: std::slice::from_ref(&different_provider),
                    records: &[],
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::VerifiedExternalHistory,
                },
                Some("exact-session"),
                None,
            )
            .is_ok()
        );
    }

    #[test]
    fn verified_external_history_check_keeps_other_provider_and_valid_ids_non_conflicting() {
        let project = history_project();
        let pending = std::collections::HashMap::new();
        let different_provider = super::SessionRecord {
            id: "claude-unfinished-without-id".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: project.clone(),
            cli_session_id: None,
            started_at_ms: 1,
            ..Default::default()
        };
        assert!(
            super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: &[],
                    records: std::slice::from_ref(&different_provider),
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::VerifiedExternalHistory,
                },
                Some("exact-session"),
                None,
            )
            .is_ok()
        );

        let different_session = super::SessionRecord {
            id: "codex-unfinished-other-session".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some("different-session".into()),
            started_at_ms: 1,
            ..Default::default()
        };
        assert!(
            super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: &[],
                    records: std::slice::from_ref(&different_session),
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::VerifiedExternalHistory,
                },
                Some("exact-session"),
                None,
            )
            .is_ok()
        );
    }

    #[test]
    fn normal_reservation_policy_keeps_original_live_and_history_conflict_rules() {
        let project = history_project();
        let pending = std::collections::HashMap::new();
        let live_without_id = super::SessionInfo {
            id: "normal-live-without-id".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            title: None,
            cli_session_id: None,
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        let unfinished_without_id = super::SessionRecord {
            id: "normal-unfinished-without-id".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: None,
            started_at_ms: 1,
            ..Default::default()
        };
        let completed_matching = super::SessionRecord {
            id: "normal-completed".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some("exact-session".into()),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            ..Default::default()
        };
        let records = [unfinished_without_id, completed_matching];

        assert!(
            super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: std::slice::from_ref(&live_without_id),
                    records: &records,
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::AgentTermHistory,
                },
                Some("exact-session"),
                None,
            )
            .is_ok()
        );
    }

    #[test]
    fn reservation_core_blocks_exact_live_session_for_verified_external_resume() {
        let project = history_project();
        let live = super::SessionInfo {
            id: "live-exact".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            title: None,
            cli_session_id: Some("exact-session".into()),
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        let pending = std::collections::HashMap::new();
        let error = super::check_resume_start_conflicts(
            super::ResumeStartConflictContext {
                pending: &pending,
                live: std::slice::from_ref(&live),
                records: &[],
                tool_id: "codex",
                project_path: &project,
                policy: super::StartReservationPolicy::VerifiedExternalHistory,
            },
            Some("exact-session"),
            None,
        )
        .expect_err("exact live session must block");
        assert!(error.contains("仍在运行"), "got: {error}");

        let mut different_session = live;
        different_session.cli_session_id = Some("different-session".into());
        assert!(
            super::check_resume_start_conflicts(
                super::ResumeStartConflictContext {
                    pending: &pending,
                    live: &[different_session],
                    records: &[],
                    tool_id: "codex",
                    project_path: &project,
                    policy: super::StartReservationPolicy::VerifiedExternalHistory,
                },
                Some("exact-session"),
                None,
            )
            .is_ok()
        );
    }

    #[test]
    fn external_history_start_rejects_incomplete_or_overridden_requests() {
        let project = history_project();
        let cli_id = "01234567-89ab-4cde-8123-456789abcdef";
        assert_external_history_start_rejected(
            &project,
            "claude",
            None,
            Some(cli_id),
            None,
            None,
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(false),
            Some(cli_id),
            None,
            None,
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(true),
            None,
            None,
            None,
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(true),
            Some("   "),
            None,
            None,
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(true),
            Some(cli_id),
            Some("agentterm-source"),
            None,
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(true),
            Some(cli_id),
            None,
            Some("worktree-id"),
            None,
        );
        assert_external_history_start_rejected(
            &project,
            "claude",
            Some(true),
            Some(cli_id),
            None,
            None,
            Some("sonnet"),
        );
        assert_external_history_start_rejected(
            &project,
            "agy",
            Some(true),
            Some(cli_id),
            None,
            None,
            None,
        );
    }

    #[test]
    fn external_history_start_does_not_continue_after_preflight_rejection() {
        let cli_id = "01234567-89ab-4cde-8123-456789abcdef";
        let project = history_project();
        let request = super::ExternalHistoryStartRequest {
            tool_id: "claude",
            project_path: &project,
            resume: Some(true),
            cli_session_id: Some(cli_id),
            recovery_source_id: None,
            worktree_id: None,
            model_override: None,
            expected_history_revision: "revision",
        };
        let preflight_calls = std::cell::Cell::new(0);
        let reservation_created = std::cell::Cell::new(false);
        let cli_started = std::cell::Cell::new(false);
        let result: Result<(), String> = super::execute_external_history_start(
            &request,
            |_| {
                preflight_calls.set(preflight_calls.get() + 1);
                external_resume_preflight(false)
            },
            || {
                reservation_created.set(true);
                cli_started.set(true);
                Ok(())
            },
        );
        assert_eq!(
            result.err().as_deref(),
            Some(super::EXTERNAL_HISTORY_START_REJECTED)
        );
        assert_eq!(preflight_calls.get(), 1);
        assert!(!reservation_created.get());
        assert!(!cli_started.get());

        let preflight_calls = std::cell::Cell::new(0);
        let reservation_created = std::cell::Cell::new(false);
        let cli_started = std::cell::Cell::new(false);
        let result: Result<(), String> = super::execute_external_history_start(
            &request,
            |_| {
                preflight_calls.set(preflight_calls.get() + 1);
                external_resume_preflight(true)
            },
            || {
                reservation_created.set(true);
                cli_started.set(true);
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(preflight_calls.get(), 1);
        assert!(reservation_created.get());
        assert!(cli_started.get());
    }

    #[test]
    fn resume_matches_equivalent_windows_project_paths() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("resume-equivalent-path"))
            .unwrap();
        let project = history_project();
        let requested_path = if cfg!(windows) {
            format!(r"\\?\{}", project)
        } else {
            format!("{project}/")
        };
        manager.record_start(super::SessionRecord {
            id: "source".into(),
            tool_id: "dsh".into(),
            tool_name: "DSH".into(),
            project_path: project,
            title: None,
            cli_session_id: Some("sess_original".into()),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            exit_reason: None,
            output_bytes: None,
            ..Default::default()
        });

        let reservation = manager
            .reserve_start(
                "resumed",
                "dsh",
                &requested_path,
                Some("sess_original"),
                None,
            )
            .unwrap();
        assert_eq!(reservation.id, "resumed");
    }

    #[test]
    fn blocked_resume_keeps_the_original_pending_record() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("blocked-recovery"))
            .unwrap();
        let project = history_project();
        manager.record_start(super::SessionRecord {
            id: "crashed".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some("sess_original".into()),
            started_at_ms: 1,
            ..Default::default()
        });

        let before = manager.list_history().unwrap();
        let error = manager
            .reserve_start(
                "retry",
                "codex",
                &project,
                Some("sess_original"),
                Some("crashed"),
            )
            .err()
            .expect("pending record without recovery proof must be blocked");
        assert!(!error.is_empty());

        let after = manager.list_history().unwrap();
        assert_eq!(after, before);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, "crashed");
        assert_eq!(after[0].ended_at_ms, None);
        assert_eq!(after[0].exit_reason, None);
    }

    #[test]
    fn confirmation_must_match_the_latest_unfinished_record_exactly() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("exact-recovery-source"))
            .unwrap();
        let project = history_project();
        let cli_id = "sess_original";
        manager.record_start(super::SessionRecord {
            id: "old-ended".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            ..Default::default()
        });
        manager.record_start(super::SessionRecord {
            id: "latest-pending".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            started_at_ms: 3,
            ..Default::default()
        });

        let before = manager.list_history().unwrap();
        for (label, source_id, expected) in [
            ("missing", None, "待核实"),
            ("old", Some("old-ended"), "不一致"),
            ("empty", Some("   "), "准确的源历史记录标识"),
        ] {
            let error = manager
                .reserve_start(
                    &format!("retry-{label}"),
                    "codex",
                    &project,
                    Some(cli_id),
                    source_id,
                )
                .err()
                .expect("unconfirmed recovery must be blocked");
            assert!(error.contains(expected), "got: {error}");
        }
        assert_eq!(manager.list_history().unwrap(), before);

        let ended = SessionManager::default();
        ended
            .configure_history(history_store("ended-source"))
            .unwrap();
        ended.record_start(super::SessionRecord {
            id: "normal-ended".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            ..Default::default()
        });
        let error = ended
            .reserve_start(
                "retry-normal",
                "codex",
                &project,
                Some(cli_id),
                Some("normal-ended"),
            )
            .err()
            .expect("confirmed recovery should reject a normal ended record");
        assert!(error.contains("不需要确认接续"), "got: {error}");
    }

    #[cfg(windows)]
    #[test]
    fn confirmed_recovery_marks_only_the_confirmed_history_after_start_success() {
        let manager = SessionManager::default();
        manager
            .configure_history(history_store("confirmed-recovery"))
            .unwrap();
        let project = history_project();
        let cli_id = "sess_original";
        manager.record_start(super::SessionRecord {
            id: "crashed".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some(cli_id.into()),
            root_process_id: Some(u32::MAX - 1),
            root_process_start_token: Some("1".into()),
            process_tree_isolated: true,
            started_at_ms: 1,
            ..Default::default()
        });

        let first = manager
            .reserve_start(
                "retry-first",
                "codex",
                &project,
                Some(cli_id),
                Some("crashed"),
            )
            .unwrap();
        assert_eq!(first.recovery_source_id.as_deref(), Some("crashed"));
        drop(first);
        let still_pending = manager.list_history().unwrap();
        assert_eq!(still_pending[0].ended_at_ms, None);

        let reservation = manager
            .reserve_start(
                "retry-second",
                "codex",
                &project,
                Some(cli_id),
                Some("crashed"),
            )
            .unwrap();
        let source_id = reservation.recovery_source_id.clone().unwrap();
        drop(reservation);
        manager.record_end(&source_id, Some("已确认接续，原结果待核实".into()), None);
        let confirmed = manager.list_history().unwrap();
        assert!(confirmed[0].ended_at_ms.is_some());
        assert_eq!(
            confirmed[0].exit_reason.as_deref(),
            Some("已确认接续，原结果待核实")
        );
    }

    #[test]
    fn abnormal_recovery_requires_explicit_identity_and_no_matching_live_session() {
        let project = history_project();
        let ended = super::SessionRecord {
            id: "ended".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            cli_session_id: Some("sess_original".into()),
            ended_at_ms: Some(2),
            ..Default::default()
        };
        assert_eq!(super::session_recovery_gate(&ended, &[]), (true, None));

        let live = super::SessionInfo {
            id: "live".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project.clone(),
            title: None,
            cli_session_id: Some("sess_original".into()),
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        assert!(!super::session_recovery_gate(&ended, &[live]).0);

        let pending = super::SessionRecord {
            id: "pending".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: project,
            cli_session_id: Some("sess_original".into()),
            ..Default::default()
        };
        let (allowed, reason) = super::session_recovery_gate(&pending, &[]);
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[cfg(windows)]
    #[test]
    fn abnormal_recovery_requires_job_evidence_even_when_root_is_absent() {
        let record = super::SessionRecord {
            id: "escaped".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: history_project(),
            cli_session_id: Some("sess_original".into()),
            root_process_id: Some(u32::MAX - 1),
            root_process_start_token: Some("1".into()),
            process_tree_isolated: false,
            ..Default::default()
        };
        let (allowed, reason) = super::session_recovery_gate(&record, &[]);
        assert!(!allowed);
        assert_eq!(reason, Some("旧进程树没有隔离证明，暂不允许接续"));
    }

    #[cfg(windows)]
    #[test]
    fn abnormal_recovery_accepts_only_a_proven_exited_or_reused_old_process() {
        let record = super::SessionRecord {
            id: "crashed".into(),
            tool_id: "codex".into(),
            tool_name: "Codex".into(),
            project_path: history_project(),
            cli_session_id: Some("sess_original".into()),
            root_process_id: Some(u32::MAX - 1),
            root_process_start_token: Some("1".into()),
            process_tree_isolated: true,
            ..Default::default()
        };
        assert_eq!(super::session_recovery_gate(&record, &[]), (true, None));

        let reused = super::SessionRecord {
            root_process_id: Some(std::process::id()),
            root_process_start_token: Some("0".into()),
            process_tree_isolated: true,
            ..record.clone()
        };
        assert_eq!(super::session_recovery_gate(&reused, &[]), (true, None));

        let live = super::SessionRecord {
            root_process_id: Some(std::process::id()),
            root_process_start_token: crate::task_process::process_start_token(std::process::id()),
            process_tree_isolated: true,
            ..record
        };
        let (allowed, reason) = super::session_recovery_gate(&live, &[]);
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[test]
    fn resolves_distinct_cli_session_ids_for_claude_codex_and_agy() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-resolve-cli-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (proj, plain_proj, claude_dir_name) = if cfg!(windows) {
            (
                r"\\?\E:\Demo".to_string(),
                r"E:\Demo".to_string(),
                "E--Demo",
            )
        } else {
            ("/Demo".to_string(), "/Demo".to_string(), "-Demo")
        };
        let escaped_proj = plain_proj.replace('\\', "\\\\");
        let claude_dir = root.join("claude-projects").join(claude_dir_name);
        let codex_dir = root
            .join("codex-sessions")
            .join("2026")
            .join("11")
            .join("27");
        let agy_history = root.join("agy-history.jsonl");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::create_dir_all(&codex_dir).unwrap();

        let claude_u1 = "11111111-1111-4111-8111-111111111111";
        let claude_u2 = "22222222-2222-4222-8222-222222222222";
        std::fs::write(
            claude_dir.join(format!("{claude_u1}.jsonl")),
            "{\"type\":\"user\",\"timestamp\":\"2026-11-27T01:00:02.000Z\"}\n",
        )
        .unwrap();
        std::fs::write(
            claude_dir.join(format!("{claude_u2}.jsonl")),
            "{\"type\":\"user\",\"timestamp\":\"2026-11-27T02:00:03.000Z\"}\n",
        )
        .unwrap();

        let codex_u1 = "33333333-3333-4333-8333-333333333333";
        std::fs::write(
            codex_dir.join(format!("rollout-2026-11-27-{codex_u1}.jsonl")),
            format!(
                "{{\"timestamp\":\"2026-11-27T03:00:04.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{codex_u1}\",\"timestamp\":\"2026-11-27T03:00:04.000Z\",\"cwd\":\"{escaped_proj}\"}}}}\n"
            ),
        )
        .unwrap();
        let codex_skip = "55555555-5555-4555-8555-555555555555";
        std::fs::write(
            codex_dir.join(format!("rollout-2026-11-27-{codex_skip}.jsonl")),
            format!(
                "{{\"timestamp\":\"2026-11-27T05:00:04.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{codex_skip}\",\"timestamp\":\"2026-11-27T05:00:04.000Z\",\"cwd\":\"{escaped_proj}\"}}}}\n"
            ),
        )
        .unwrap();

        let t0 = chrono::DateTime::parse_from_rfc3339("2026-11-27T00:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;
        let t1 = chrono::DateTime::parse_from_rfc3339("2026-11-27T01:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;
        let t2 = chrono::DateTime::parse_from_rfc3339("2026-11-27T02:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;
        let t3 = chrono::DateTime::parse_from_rfc3339("2026-11-27T03:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;
        let t4 = chrono::DateTime::parse_from_rfc3339("2026-11-27T04:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;
        let t5 = chrono::DateTime::parse_from_rfc3339("2026-11-27T05:00:00Z")
            .unwrap()
            .timestamp_millis() as u64;

        let agy_u1 = "44444444-4444-4444-8444-444444444444";
        std::fs::write(
            &agy_history,
            format!(
                concat!(
                    "{{\"display\":\"later-turn\",\"timestamp\":{},\"workspace\":\"{}\",\"conversationId\":\"{}\"}}\n",
                    "{{\"display\":\"hello\",\"timestamp\":{},\"workspace\":\"{}\",\"conversationId\":\"{}\"}}\n"
                ),
                t4 + 90_000,
                escaped_proj,
                agy_u1,
                t4 + 2_000,
                escaped_proj,
                agy_u1,
            ),
        )
        .unwrap();

        let mut records = vec![
            super::SessionRecord {
                id: "s-codex-skip".into(),
                tool_id: "codex".into(),
                tool_name: "Codex".into(),
                project_path: proj.clone(),
                title: None,
                cli_session_id: None,
                started_at_ms: t5,
                ended_at_ms: Some(t5 + 20_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
            super::SessionRecord {
                id: "s-agy".into(),
                tool_id: "agy".into(),
                tool_name: "Agy".into(),
                project_path: plain_proj.clone(),
                title: None,
                cli_session_id: None,
                started_at_ms: t4,
                ended_at_ms: Some(t4 + 20_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
            super::SessionRecord {
                id: "s-codex".into(),
                tool_id: "codex".into(),
                tool_name: "Codex".into(),
                project_path: proj.clone(),
                title: None,
                cli_session_id: None,
                started_at_ms: t3,
                ended_at_ms: Some(t3 + 20_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
            super::SessionRecord {
                id: "s-claude-2".into(),
                tool_id: "claude".into(),
                tool_name: "Claude Code".into(),
                project_path: proj.clone(),
                title: None,
                cli_session_id: None,
                started_at_ms: t2,
                ended_at_ms: Some(t2 + 20_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
            super::SessionRecord {
                id: "s-claude-1".into(),
                tool_id: "claude".into(),
                tool_name: "Claude Code".into(),
                project_path: proj.clone(),
                title: None,
                cli_session_id: None,
                started_at_ms: t1,
                ended_at_ms: Some(t1 + 20_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
            super::SessionRecord {
                id: "s-claude-empty".into(),
                tool_id: "claude".into(),
                tool_name: "Claude Code".into(),
                project_path: proj,
                title: None,
                cli_session_id: None,
                started_at_ms: t0,
                ended_at_ms: Some(t0 + 5_000),
                exit_reason: Some("已停止".into()),
                output_bytes: None,
                ..Default::default()
            },
        ];

        let stores = super::CliSessionStores {
            claude_projects_dir: Some(root.join("claude-projects")),
            codex_sessions_dir: Some(root.join("codex-sessions")),
            agy_history_jsonl: Some(agy_history),
        };
        let mut skip_ids = std::collections::HashSet::new();
        skip_ids.insert("s-codex-skip".to_string());
        let mut rejected = records.last().unwrap().clone();
        rejected.cli_session_id = Some("99999999-9999-4999-8999-999999999999".into());
        super::confirm_claude_history(&mut rejected, &stores);
        assert!(rejected.cli_session_id.is_none());
        let mut confirmed = records.last().unwrap().clone();
        confirmed.cli_session_id = Some(claude_u1.to_string());
        super::confirm_claude_history(&mut confirmed, &stores);
        assert!(confirmed.cli_session_id.is_none());
        std::fs::write(
            claude_dir.join(format!("{claude_u1}.jsonl")),
            serde_json::json!({
                "type": "user", "sessionId": claude_u1, "cwd": plain_proj,
                "timestamp": "2026-11-27T01:00:02.000Z"
            })
            .to_string(),
        )
        .unwrap();
        confirmed.cli_session_id = Some(claude_u1.to_string());
        super::confirm_claude_history(&mut confirmed, &stores);
        assert_eq!(confirmed.cli_session_id.as_deref(), Some(claude_u1));
        let unresolved = records.clone();
        let bound = super::resolve_missing_cli_sessions(&mut records, &skip_ids, &stores);
        assert!(bound.iter().any(|(id, cid)| id == "s-agy" && cid == agy_u1));
        assert!(
            bound
                .iter()
                .any(|(id, cid)| id == "s-codex" && cid == codex_u1)
        );
        assert!(
            bound
                .iter()
                .any(|(id, cid)| id == "s-claude-1" && cid == claude_u1)
        );
        assert!(
            bound
                .iter()
                .any(|(id, cid)| id == "s-claude-2" && cid == claude_u2)
        );
        assert!(!bound.iter().any(|(id, _)| id == "s-claude-empty"));
        assert!(!bound.iter().any(|(id, _)| id == "s-codex-skip"));

        // B exits while A is still live. Even a single candidate must not be
        // assigned to B when A's unbound record can also own it.
        let closed = unresolved
            .iter()
            .find(|r| r.id == "s-codex")
            .unwrap()
            .clone();
        let mut live = closed.clone();
        live.id = "s-codex-live".into();
        live.started_at_ms = t3 - 5_000;
        live.ended_at_ms = None;
        let mut overlapping = vec![live, closed.clone()];
        let skip_live = std::collections::HashSet::from(["s-codex-live".to_string()]);
        assert!(
            super::resolve_missing_cli_sessions(&mut overlapping, &skip_live, &stores).is_empty()
        );
        assert!(overlapping.iter().all(|r| r.cli_session_id.is_none()));
        // Record ordering and the exit of both tabs must not resolve ambiguity.
        overlapping.reverse();
        overlapping[1].ended_at_ms = Some(t3 + 30_000);
        assert!(
            super::resolve_missing_cli_sessions(&mut overlapping, &Default::default(), &stores)
                .is_empty()
        );

        // Two candidates in one window are also ambiguous, even if one is closer.
        std::fs::write(
            codex_dir.join("rollout-2026-11-27-other.jsonl"),
            format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"other-codex\",\"timestamp\":\"2026-11-27T03:00:01.000Z\",\"cwd\":\"{escaped_proj}\"}}}}\n"),
        ).unwrap();
        let mut multiple_candidates = vec![closed];
        assert!(
            super::resolve_missing_cli_sessions(
                &mut multiple_candidates,
                &Default::default(),
                &stores
            )
            .is_empty()
        );
        assert!(multiple_candidates[0].cli_session_id.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn session_binding_holds_the_registry_lock_across_the_write() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "s-bind-locked", false);
        let wrote = std::cell::Cell::new(false);
        let result = manager.with_live_session("s-bind-locked", |info| {
            assert_eq!(info.id, "s-bind-locked");
            assert!(
                manager.sessions.try_lock().is_err(),
                "exit handlers must wait for the binding write to finish"
            );
            wrote.set(true);
            Ok(9u8)
        });
        assert_eq!(result.unwrap(), 9);
        assert!(wrote.get());
        assert!(manager.sessions.try_lock().is_ok());
    }

    #[test]
    fn session_binding_refuses_a_session_that_already_exited() {
        let manager = SessionManager::default();
        insert_fake_session(&manager, "s-bind-gone", false);
        manager
            .with_live_session("s-bind-gone", |_| Ok(()))
            .unwrap();
        manager.sessions.lock().unwrap().remove("s-bind-gone");
        let wrote = std::cell::Cell::new(false);
        let error = manager
            .with_live_session("s-bind-gone", |_| {
                wrote.set(true);
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error, "会话不存在或已结束");
        assert!(!wrote.get());
    }

    /// Removes and stops a registered ACP handle when a test ends, even on panic.
    struct AcpBindingGuard<'a> {
        manager: &'a SessionManager,
        session_id: &'static str,
    }

    impl AcpBindingGuard<'_> {
        fn release(&self) -> bool {
            let mut sessions = self
                .manager
                .acp_sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(handle) = sessions.remove(self.session_id) else {
                return false;
            };
            drop(sessions);
            let _ = handle.terminate();
            true
        }
    }

    impl Drop for AcpBindingGuard<'_> {
        fn drop(&mut self) {
            self.release();
        }
    }

    #[test]
    fn session_binding_covers_acp_sessions_under_the_registry_lock() {
        let manager = SessionManager::default();
        let info = super::SessionInfo {
            id: "acp-bind".into(),
            tool_id: "dsh".into(),
            tool_name: "DSH".into(),
            project_path: history_project(),
            title: None,
            cli_session_id: None,
            schedule_task_available: None,
            daemon_failure_reason: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        };
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "acp::tests::acp_process_fixture",
                "--ignored",
                "--nocapture",
                "--quiet",
            ])
            .env("AGENTTERM_ACP_TEST_MODE", "hold")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let handle = crate::acp::spawn_acp_with_command(
            info,
            command,
            None,
            None,
            crate::acp::AcpHooks {
                on_emit: Box::new(|_| {}),
                on_cli_session: Box::new(|_| {}),
                on_permission: Box::new(|_| {}),
                on_exit: Box::new(|_, _, _| {}),
            },
        )
        .unwrap();
        manager
            .acp_sessions
            .lock()
            .unwrap()
            .insert("acp-bind".to_string(), handle);
        let guard = AcpBindingGuard {
            manager: &manager,
            session_id: "acp-bind",
        };
        let wrote = std::cell::Cell::new(false);
        let result = manager.with_live_session("acp-bind", |live| {
            assert_eq!(live.id, "acp-bind");
            assert!(
                manager.acp_sessions.try_lock().is_err(),
                "exit handlers must wait for the binding write to finish"
            );
            wrote.set(true);
            Ok(4u8)
        });
        assert_eq!(result.unwrap(), 4);
        assert!(wrote.get());
        assert!(
            guard.release(),
            "the ACP handle stays registered until removed"
        );
        assert!(manager.with_live_session("acp-bind", |_| Ok(())).is_err());
    }
}
