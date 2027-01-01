use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use agentterm_core::protocol::{
    self, BackgroundPtySession, BackgroundPtySnapshot, BackgroundPtyState,
    BackgroundPtySubscription, RpcEvent,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use serde_json::{Value, json};

use super::daemon_checkpoint::{
    DaemonCheckpointLifecycle, DaemonCheckpointStore, DaemonSessionCheckpoint, safe_error_summary,
};
use super::pty_process::{Utf8Stream, trim_buffer_front};
use super::{
    INPUT_BLOCKED, MAX_BUFFER_CHARS, ManagedProcessIdentity, ManagedRuntimeKind, SessionExit,
    SessionInfo, SessionOutput, SessionSnapshot, strip_windows_verbatim,
};
use crate::daemon_client::{
    self, DaemonPtyConnection, DaemonPtyStreamError, DaemonPtyStreamErrorKind,
};
use crate::schedule_mcp::ScheduleSessionGuard;
use crate::tools::{is_windows_batch, windows_cmd_executable};

pub(super) const DAEMON_PTY_ENV: &str = "AGENTTERM_DESKTOP_DAEMON_PTY";
const MAX_INPUT_REQUEST_BYTES: usize = 16 * 1024;
const SNAPSHOT_EXIT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const STOP_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const CHECKPOINT_COALESCE_DELAY: Duration = Duration::from_millis(250);
const CHECKPOINT_WRITER_RUNNING: u64 = 1 << 63;

fn parse_daemon_pty_switch(value: Option<&str>) -> Result<bool, String> {
    let normalized = value.map(|value| value.trim().to_ascii_lowercase());
    match normalized.as_deref() {
        None | Some("") | Some("1") | Some("true") => Ok(true),
        Some("0") | Some("false") => Ok(false),
        Some(_) => Err(format!("{DAEMON_PTY_ENV} 只能是 0、1、false 或 true")),
    }
}

/// Desktop switch for routing non-ACP direct PTY sessions to the daemon.
///
/// Routing is enabled by default and can be disabled with an explicit
/// `0`/`false`. ACP (`dsh`) and all other non-direct paths never enter the
/// daemon adapter.
pub(super) fn daemon_tool_supported(tool_id: &str) -> bool {
    matches!(tool_id, "claude" | "codex" | "agy")
}

pub(super) fn daemon_reattach_gate(value: Option<&str>) -> Result<bool, String> {
    parse_daemon_pty_switch(value)
}

pub(super) fn daemon_pty_opt_in() -> Result<bool, String> {
    match std::env::var(DAEMON_PTY_ENV) {
        Ok(value) => daemon_reattach_gate(Some(&value)),
        Err(std::env::VarError::NotPresent) => daemon_reattach_gate(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{DAEMON_PTY_ENV} 不是有效文本")),
    }
}

pub(super) fn route_through_daemon(tool_id: &str) -> Result<bool, String> {
    if !daemon_tool_supported(tool_id) {
        return Ok(false);
    }
    daemon_pty_opt_in()
}

pub(super) trait DaemonPtyBackend: Send + Sync {
    fn ensure_capability(&self) -> Result<String, String>;
    fn ensure_schedule_token_capability(&self) -> Result<String, String>;
    fn rpc(&self, method: &str, params: Value) -> Result<Value, String>;
    fn subscribe(
        &self,
        session_id: &str,
        after_offset: u64,
    ) -> Result<SubscribedDaemonPty, DaemonPtyStreamError>;
}

pub(super) trait DaemonPtyStream: Send {
    fn receive(&mut self) -> Result<Option<RpcEvent>, DaemonPtyStreamError>;
    fn close(&mut self);
}

pub(super) struct SubscribedDaemonPty {
    pub daemon_id: String,
    pub subscription: BackgroundPtySubscription,
    pub stream: Box<dyn DaemonPtyStream>,
}

struct RealDaemonPtyBackend;

struct RealDaemonPtyStream {
    connection: DaemonPtyConnection,
}

impl DaemonPtyStream for RealDaemonPtyStream {
    fn receive(&mut self) -> Result<Option<RpcEvent>, DaemonPtyStreamError> {
        self.connection.receive()
    }

    fn close(&mut self) {
        self.connection.close();
    }
}

impl DaemonPtyBackend for RealDaemonPtyBackend {
    fn ensure_capability(&self) -> Result<String, String> {
        daemon_client::require_background_pty()
    }

    fn ensure_schedule_token_capability(&self) -> Result<String, String> {
        daemon_client::require_background_pty_with_schedule_token()
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        daemon_client::rpc(method.to_string(), params)
    }

    fn subscribe(
        &self,
        session_id: &str,
        after_offset: u64,
    ) -> Result<SubscribedDaemonPty, DaemonPtyStreamError> {
        let (connection, subscription, daemon_id) =
            DaemonPtyConnection::subscribe(session_id, after_offset)?;
        Ok(SubscribedDaemonPty {
            daemon_id,
            subscription,
            stream: Box::new(RealDaemonPtyStream { connection }),
        })
    }
}

pub(super) trait SessionEventSink: Send + Sync {
    fn emit_output(&self, session_id: &str, event: SessionOutput);
    fn emit_exit(&self, session_id: &str, event: SessionExit);
    fn record_history_start(&self, _checkpoint: &DaemonSessionCheckpoint) {}
    fn record_history_end(
        &self,
        _session_id: &str,
        _reason: &str,
        _output_bytes: Option<u64>,
        _ended_at_ms: Option<u64>,
    ) {
    }
}

pub(super) struct DaemonPtyStartRequest {
    pub session_id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub checkpoint_project_path: String,
    pub project_path: String,
    pub cwd: std::path::PathBuf,
    pub binary: std::path::PathBuf,
    pub args: Vec<String>,
    pub rows: u16,
    pub cols: u16,
    pub cli_session_id: Option<String>,
    pub title: Option<String>,
    pub worktree_id: Option<String>,
    pub daemon_id: Option<String>,
    pub schedule: Option<DaemonScheduleBinding>,
}

pub(super) struct DaemonScheduleBinding {
    token: String,
    guard: Arc<ScheduleSessionGuard>,
}

impl DaemonScheduleBinding {
    /// Keeps the startup token and its revocation guard behind one owner so
    /// callers cannot observe or construct only half of the lifetime binding.
    pub(super) fn new(token: String, guard: ScheduleSessionGuard) -> Self {
        Self {
            token,
            guard: Arc::new(guard),
        }
    }

    pub(super) fn token(&self) -> &str {
        &self.token
    }

    pub(super) fn revoke(&self) {
        self.guard.revoke();
    }

    pub(super) fn into_guard(self) -> Arc<ScheduleSessionGuard> {
        self.guard
    }
}

#[derive(Default)]
struct DaemonOutputBuffer {
    data: String,
    end_offset: u64,
}

struct RecoveredStop {
    output: Option<SessionOutput>,
    exit_reason: String,
    final_offset: u64,
    ended_at_ms: u64,
}

#[derive(Clone)]
enum LocalStatus {
    Running,
    Exited,
    Failed(String),
}

struct DaemonSessionState {
    info: SessionInfo,
    local_status: LocalStatus,
    daemon_state: BackgroundPtyState,
    output: DaemonOutputBuffer,
    decoder: Utf8Stream,
    raw_offset: u64,
    input_blocked: bool,
    exit_emitted: bool,
    snapshot_trusted: bool,
    checkpoint: DaemonSessionCheckpoint,
}

struct SharedDaemonState {
    state: Mutex<DaemonSessionState>,
    changed: Condvar,
}

struct DaemonSession {
    shared: Arc<SharedDaemonState>,
    stop: Arc<AtomicBool>,
    thread_finished: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
    schedule_guard: Option<Arc<ScheduleSessionGuard>>,
}

impl DaemonSession {
    fn revoke_schedule(&self) {
        if let Some(guard) = &self.schedule_guard {
            guard.revoke();
        }
    }
}

struct SubscriptionFinishGuard {
    session: Arc<DaemonSession>,
}

impl Drop for SubscriptionFinishGuard {
    fn drop(&mut self) {
        self.session.revoke_schedule();
        self.session.thread_finished.store(true, Ordering::Release);
        let _state = self.session.shared.state.lock();
        self.session.shared.changed.notify_all();
    }
}

#[derive(Clone)]
pub(super) struct DaemonPtySessions {
    backend: Arc<dyn DaemonPtyBackend>,
    sessions: Arc<Mutex<HashMap<String, Arc<DaemonSession>>>>,
    checkpoint: Arc<Mutex<Option<DaemonCheckpointStore>>>,
    event_sink: Arc<Mutex<Option<Arc<dyn SessionEventSink>>>>,
    checkpoint_generation: Arc<AtomicU64>,
    checkpoint_persist_guard: Arc<Mutex<()>>,
}

impl Default for DaemonPtySessions {
    fn default() -> Self {
        Self {
            backend: Arc::new(RealDaemonPtyBackend),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            checkpoint: Arc::new(Mutex::new(None)),
            event_sink: Arc::new(Mutex::new(None)),
            checkpoint_generation: Arc::new(AtomicU64::new(0)),
            checkpoint_persist_guard: Arc::new(Mutex::new(())),
        }
    }
}

#[derive(Debug)]
struct StreamFailure {
    message: String,
    overflow: bool,
}

impl From<DaemonPtyStreamError> for StreamFailure {
    fn from(error: DaemonPtyStreamError) -> Self {
        Self {
            overflow: error.kind == DaemonPtyStreamErrorKind::Overflow,
            message: error.message,
        }
    }
}

fn stream_failure(message: impl Into<String>, overflow: bool) -> StreamFailure {
    StreamFailure {
        message: message.into(),
        overflow,
    }
}

impl DaemonPtySessions {
    #[cfg(test)]
    pub(super) fn with_backend(backend: Arc<dyn DaemonPtyBackend>) -> Self {
        Self {
            backend,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            checkpoint: Arc::new(Mutex::new(None)),
            event_sink: Arc::new(Mutex::new(None)),
            checkpoint_generation: Arc::new(AtomicU64::new(0)),
            checkpoint_persist_guard: Arc::new(Mutex::new(())),
        }
    }

    pub(super) fn configure_event_sink(
        &self,
        sink: Arc<dyn SessionEventSink>,
    ) -> Result<(), String> {
        let mut slot = self
            .event_sink
            .lock()
            .map_err(|_| "桌面 daemon 事件通道暂时不可用".to_string())?;
        *slot = Some(sink);
        Ok(())
    }

    pub(super) fn configure_checkpoint(
        &self,
        checkpoint: DaemonCheckpointStore,
    ) -> Result<(), String> {
        let mut slot = self
            .checkpoint
            .lock()
            .map_err(|_| "桌面 daemon 会话 checkpoint 暂时不可用".to_string())?;
        if slot.is_some() {
            return Err("桌面 daemon 会话 checkpoint 已经配置，不能切换".to_string());
        }
        *slot = Some(checkpoint);
        Ok(())
    }

    pub(super) fn contains(&self, session_id: &str) -> bool {
        self.sessions
            .lock()
            .map(|sessions| sessions.contains_key(session_id))
            .unwrap_or(false)
    }

    fn get(&self, session_id: &str) -> Result<Option<Arc<DaemonSession>>, String> {
        self.sessions
            .lock()
            .map(|sessions| sessions.get(session_id).cloned())
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())
    }

    pub(super) fn start(&self, request: DaemonPtyStartRequest) -> Result<SessionInfo, String> {
        let sink = self
            .event_sink
            .lock()
            .map_err(|_| "桌面 daemon 事件通道暂时不可用".to_string())?
            .clone()
            .ok_or_else(|| "桌面 daemon 事件通道尚未配置".to_string())?;
        self.start_with_sink(request, sink)
    }

    pub(super) fn start_with_sink(
        &self,
        mut request: DaemonPtyStartRequest,
        sink: Arc<dyn SessionEventSink>,
    ) -> Result<SessionInfo, String> {
        let schedule_task_available = request.schedule.is_some();
        let _ = self.configure_event_sink(Arc::clone(&sink));
        let daemon_id = if schedule_task_available {
            self.backend.ensure_schedule_token_capability()?
        } else {
            self.backend.ensure_capability()?
        };
        request.daemon_id = Some(daemon_id);
        if self.contains(&request.session_id) {
            return Err("会话已存在，请换一个会话再启动".to_string());
        }

        let (program, args) = prepare_command(&request.binary, request.args.clone());
        let mut start_params = json!({
            "sessionId": request.session_id,
            "program": program,
            "args": args,
            "cwd": request.cwd.to_string_lossy(),
            "rows": request.rows.max(1),
            "cols": request.cols.max(1),
        });
        if let Some(schedule) = request.schedule.as_ref() {
            start_params["scheduleToken"] = json!(schedule.token());
        }
        let started_value = self
            .backend
            .rpc(protocol::BACKGROUND_PTY_START, start_params)
            .map_err(|error| format!("无法在后台 daemon 启动会话：{error}"))?;
        let started: BackgroundPtySession =
            match decode_rpc_result(started_value, "BackgroundPtySession") {
                Ok(started) => started,
                Err(error) => {
                    return Err(self.cleanup_failed_start(
                        &request.session_id,
                        &request,
                        error,
                        true,
                    ));
                }
            };
        if started.session_id != request.session_id {
            let failure = format!(
                "agenttermd 返回的后台 PTY 会话标识不匹配（请求 {}，实际 {}）",
                request.session_id, started.session_id
            );
            return Err(self.cleanup_failed_start(&started.session_id, &request, failure, false));
        }

        let subscribed = match self.backend.subscribe(&request.session_id, 0) {
            Ok(subscribed) => subscribed,
            Err(error) if is_exited_subscription_error(&error) => {
                return self.finish_fast_exit(request, started, error, sink);
            }
            Err(error) => {
                let failure = format!("无法订阅后台 PTY 输出流：{error}");
                return Err(self.cleanup_failed_start(
                    &request.session_id,
                    &request,
                    failure,
                    true,
                ));
            }
        };
        if !daemon_ids_equal(
            request.daemon_id.as_deref().unwrap_or_default(),
            &subscribed.daemon_id,
        ) {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 订阅连接的 daemonId 不一致".to_string(),
                true,
            ));
        }
        let subscription = subscribed.subscription;
        if subscription.session.session_id != request.session_id {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 订阅响应的会话标识不匹配".to_string(),
                true,
            ));
        }
        if subscription.reset_required {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 初始输出流要求重置；按约束显式失败，不回退本地启动".to_string(),
                true,
            ));
        }
        if subscription.output_start_offset != 0 {
            let failure = format!(
                "后台 PTY 初始输出偏移不连续（期望 0，实际 {}）；按约束显式失败",
                subscription.output_start_offset
            );
            return Err(self.cleanup_failed_start(&request.session_id, &request, failure, true));
        }
        if subscription.output_end_offset != subscription.session.offset
            || subscription.output_start_offset > subscription.output_end_offset
        {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 初始回放窗口与 daemon 会话偏移不一致".to_string(),
                true,
            ));
        }
        let initial_bytes = match decode_output_base64(&subscription.output_base64) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(self.cleanup_failed_start(&request.session_id, &request, error, true));
            }
        };
        if initial_bytes.len() as u64
            != subscription
                .output_end_offset
                .saturating_sub(subscription.output_start_offset)
        {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 初始回放长度与偏移不一致".to_string(),
                true,
            ));
        }

        let mut state = new_session_state(&request, BackgroundPtyState::Running);
        let initial_text = state.decoder.push(&initial_bytes);
        append_output(&mut state, &initial_text);
        state.info.schedule_task_available = Some(schedule_task_available);
        state.raw_offset = subscription.output_end_offset;
        state.daemon_state = subscription.session.state;
        state.checkpoint.daemon_pid = started.pid;
        state.checkpoint.created_at_ms = started.created_at_ms;
        state.checkpoint.lifecycle_started_at_ms = started.created_at_ms;
        state.checkpoint.output_offset = state.raw_offset;
        let history_checkpoint = state.checkpoint.clone();
        let info = state.info.clone();
        let schedule_guard = request
            .schedule
            .take()
            .map(DaemonScheduleBinding::into_guard);
        let session = Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread_finished: AtomicBool::new(false),
            thread: Mutex::new(None),
            schedule_guard,
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(request.session_id.clone(), Arc::clone(&session));
        if let Err(error) = self.persist_checkpoint() {
            if let Ok(mut sessions) = self.sessions.lock() {
                sessions.remove(&request.session_id);
            }
            let failure = format!("无法保存后台 PTY 会话 checkpoint：{error}");
            return Err(self.cleanup_failed_start(&request.session_id, &request, failure, false));
        }
        let thread_session = Arc::clone(&session);
        let thread_owner = self.clone();
        let session_id = request.session_id.clone();
        let subscription_id = subscription.subscription_id;
        let start_gate = Arc::new(Barrier::new(2));
        let thread_gate = Arc::clone(&start_gate);
        let thread_sink = Arc::clone(&sink);
        let finish_session = Arc::clone(&session);
        let handle = thread::Builder::new()
            .name(format!("agentterm-pty-{session_id}"))
            .spawn(move || {
                let _finish = SubscriptionFinishGuard {
                    session: finish_session,
                };
                thread_gate.wait();
                run_subscription(
                    session_id,
                    subscription_id,
                    subscribed.stream,
                    thread_session,
                    thread_owner,
                    thread_sink,
                );
            });
        match handle {
            Ok(handle) => {
                if let Ok(mut slot) = session.thread.lock() {
                    *slot = Some(handle);
                }
                sink.record_history_start(&history_checkpoint);
                start_gate.wait();
                Ok(info)
            }
            Err(error) => {
                session.thread_finished.store(true, Ordering::Release);
                if let Ok(_state) = session.shared.state.lock() {
                    session.shared.changed.notify_all();
                }
                let failure = format!("无法启动后台 PTY 输出线程：{error}");
                Err(self.cleanup_failed_start(&request.session_id, &request, failure, true))
            }
        }
    }

    fn finish_fast_exit(
        &self,
        request: DaemonPtyStartRequest,
        started: BackgroundPtySession,
        subscribe_error: DaemonPtyStreamError,
        sink: Arc<dyn SessionEventSink>,
    ) -> Result<SessionInfo, String> {
        if let Some(schedule) = &request.schedule {
            schedule.revoke();
        }
        let snapshot_value = match self.backend.rpc(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({ "sessionId": request.session_id }),
        ) {
            Ok(value) => value,
            Err(error) => {
                let failure = format!(
                    "无法订阅后台 PTY 输出流（{subscribe_error}），且无法读取退出快照：{error}"
                );
                return Err(self.cleanup_failed_start(
                    &request.session_id,
                    &request,
                    failure,
                    true,
                ));
            }
        };
        let snapshot: BackgroundPtySnapshot =
            match decode_rpc_result(snapshot_value, "BackgroundPtySnapshot") {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    return Err(self.cleanup_failed_start(
                        &request.session_id,
                        &request,
                        error,
                        true,
                    ));
                }
            };
        let current_daemon_id = match self.backend.ensure_capability() {
            Ok(daemon_id) => daemon_id,
            Err(error) => {
                let failure = format!("后台 PTY 快速退出后无法复核 daemonId：{error}");
                return Err(self.cleanup_failed_start(
                    &started.session_id,
                    &request,
                    failure,
                    true,
                ));
            }
        };
        if !daemon_ids_equal(
            request.daemon_id.as_deref().unwrap_or_default(),
            &current_daemon_id,
        ) {
            return Err(self.cleanup_failed_start(
                &started.session_id,
                &request,
                "后台 PTY 快速退出后的 daemonId 与启动实例不一致".to_string(),
                true,
            ));
        }
        if started.session_id != request.session_id
            || snapshot.session.session_id != request.session_id
            || started.pid.is_none()
            || snapshot.session.pid != started.pid
            || snapshot.session.created_at_ms != started.created_at_ms
        {
            return Err(self.cleanup_failed_start(
                &started.session_id,
                &request,
                "后台 PTY 快速退出快照身份不匹配（sessionId、PID 或 createdAtMs 与刚启动会话不一致）"
                    .to_string(),
                true,
            ));
        }
        if snapshot.session.state != BackgroundPtyState::Exited {
            let failure = format!("无法订阅后台 PTY 输出流：{subscribe_error}");
            return Err(self.cleanup_failed_start(&request.session_id, &request, failure, true));
        }
        if snapshot.session.replay_start_offset != 0 {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 在订阅前已退出且回放已裁剪，无法无损恢复输出".to_string(),
                true,
            ));
        }
        let bytes = match decode_output_base64(&snapshot.output_base64) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(self.cleanup_failed_start(&request.session_id, &request, error, true));
            }
        };
        if bytes.len() != snapshot.session.replay_bytes {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 退出快照长度与回放字节数不一致".to_string(),
                true,
            ));
        }
        if snapshot
            .session
            .replay_start_offset
            .checked_add(bytes.len() as u64)
            != Some(snapshot.session.offset)
        {
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                "后台 PTY 退出快照偏移与回放字节数不一致".to_string(),
                true,
            ));
        }
        let mut state = new_session_state(&request, BackgroundPtyState::Exited);
        state.info.schedule_task_available = Some(false);
        let text = state.decoder.push(&bytes);
        append_output(&mut state, &text);
        let tail = state.decoder.finish();
        append_output(&mut state, &tail);
        state.raw_offset = snapshot.session.offset;
        state.local_status = LocalStatus::Exited;
        state.input_blocked = true;
        state.exit_emitted = true;
        state.checkpoint.daemon_pid = snapshot.session.pid;
        state.checkpoint.created_at_ms = snapshot.session.created_at_ms;
        state.checkpoint.lifecycle_started_at_ms = snapshot.session.created_at_ms;
        state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::Exited;
        let ended_at_ms =
            crate::session_history::now_ms().max(snapshot.session.created_at_ms.max(1));
        state.checkpoint.lifecycle_ended_at_ms = Some(ended_at_ms);
        state.checkpoint.output_offset = state.raw_offset;
        let history_checkpoint = state.checkpoint.clone();
        let exit_reason = daemon_exit_reason(&snapshot.session);
        let info = state.info.clone();
        let session = Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread_finished: AtomicBool::new(true),
            thread: Mutex::new(None),
            schedule_guard: None,
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(request.session_id, session);
        if let Err(error) = self.persist_checkpoint() {
            eprintln!("AgentTerm could not persist fast-exit daemon checkpoint: {error}");
        }
        sink.record_history_start(&history_checkpoint);
        sink.record_history_end(
            &history_checkpoint.session_id,
            &exit_reason,
            Some(snapshot.session.offset),
            Some(ended_at_ms),
        );
        Ok(info)
    }

    fn cleanup_failed_start(
        &self,
        daemon_session_id: &str,
        request: &DaemonPtyStartRequest,
        startup_failure: String,
        update_existing: bool,
    ) -> String {
        self.revoke_tracked_schedule(daemon_session_id);
        let block_error = self
            .backend
            .rpc(
                protocol::BACKGROUND_PTY_BLOCK_INPUT,
                json!({ "sessionId": daemon_session_id }),
            )
            .err();
        match self.backend.rpc(
            protocol::BACKGROUND_PTY_STOP,
            json!({ "sessionId": daemon_session_id }),
        ) {
            Ok(_) => {
                let _ = self.backend.rpc(
                    protocol::BACKGROUND_PTY_FORGET,
                    json!({ "sessionId": daemon_session_id }),
                );
                if let Ok(mut sessions) = self.sessions.lock() {
                    sessions.remove(daemon_session_id);
                }
                let _ = self.persist_checkpoint_removing(Some(daemon_session_id));
                startup_failure
            }
            Err(stop_error) if is_session_gone_error(&stop_error) => {
                let _ = self.backend.rpc(
                    protocol::BACKGROUND_PTY_FORGET,
                    json!({ "sessionId": daemon_session_id }),
                );
                if let Ok(mut sessions) = self.sessions.lock() {
                    sessions.remove(daemon_session_id);
                }
                let _ = self.persist_checkpoint_removing(Some(daemon_session_id));
                startup_failure
            }
            Err(stop_error) => {
                let cleanup_detail = if let Some(block_error) = block_error {
                    format!(
                        "pty/stop 未确认（{stop_error}），pty/blockInput 也失败（{block_error}）"
                    )
                } else {
                    format!("pty/stop 未确认（{stop_error}）")
                };
                let reason = format!(
                    "{startup_failure}；清理未确认：{cleanup_detail}；已保留失败会话，快照不可信"
                );
                match self.retain_failed_start(daemon_session_id, request, &reason, update_existing)
                {
                    Ok(()) => {
                        if let Err(error) = self.persist_checkpoint() {
                            format!("{reason}；无法同步失败会话 checkpoint：{error}")
                        } else {
                            reason
                        }
                    }
                    Err(error) => format!("{reason}；无法记录失败会话：{error}"),
                }
            }
        }
    }

    fn retain_failed_start(
        &self,
        session_id: &str,
        request: &DaemonPtyStartRequest,
        reason: &str,
        update_existing: bool,
    ) -> Result<(), String> {
        let daemon_identity = self
            .backend
            .rpc(
                protocol::BACKGROUND_PTY_SNAPSHOT,
                json!({ "sessionId": session_id }),
            )
            .ok()
            .and_then(|value| {
                decode_rpc_result::<BackgroundPtySnapshot>(value, "BackgroundPtySnapshot").ok()
            })
            .map(|snapshot| snapshot.session);
        if let Some(existing) = self.get(session_id)? {
            if !update_existing {
                return Ok(());
            }
            let mut state = existing
                .shared
                .state
                .lock()
                .map_err(|_| "无法更新后台 PTY 失败会话状态".to_string())?;
            apply_checkpoint_identity(&mut state, daemon_identity.as_ref());
            mark_failed_state(&mut state, reason);
            state.snapshot_trusted = false;
            state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::StopFailed;
            state.checkpoint.error_summary = safe_error_summary(reason);
            state.checkpoint.output_offset = state.raw_offset;
            existing.shared.changed.notify_all();
            return Ok(());
        }
        let mut state = new_session_state(request, BackgroundPtyState::StopFailed);
        state.info.id = session_id.to_string();
        apply_checkpoint_identity(&mut state, daemon_identity.as_ref());
        mark_failed_state(&mut state, reason);
        state.snapshot_trusted = false;
        state.checkpoint.session_id = session_id.to_string();
        state.checkpoint.daemon_session_id = session_id.to_string();
        state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::StopFailed;
        state.checkpoint.error_summary = safe_error_summary(reason);
        state.checkpoint.output_offset = state.raw_offset;
        let session = Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread_finished: AtomicBool::new(true),
            thread: Mutex::new(None),
            schedule_guard: None,
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(session_id.to_string(), session);
        Ok(())
    }

    fn revoke_tracked_schedule(&self, session_id: &str) {
        if let Ok(Some(session)) = self.get(session_id) {
            session.revoke_schedule();
            if let Ok(mut state) = session.shared.state.lock() {
                state.info.schedule_task_available = Some(false);
            }
        }
    }

    fn checkpoint_store(&self) -> Option<DaemonCheckpointStore> {
        self.checkpoint.lock().ok().and_then(|slot| slot.clone())
    }

    fn schedule_checkpoint(&self) {
        if self.checkpoint_store().is_none() {
            return;
        }
        let should_spawn = loop {
            let current = self.checkpoint_generation.load(Ordering::Acquire);
            let generation = current & !CHECKPOINT_WRITER_RUNNING;
            let next_generation = generation.wrapping_add(1) & !CHECKPOINT_WRITER_RUNNING;
            let should_spawn = current & CHECKPOINT_WRITER_RUNNING == 0;
            let next = next_generation | CHECKPOINT_WRITER_RUNNING;
            if self
                .checkpoint_generation
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                break should_spawn;
            }
        };
        if !should_spawn {
            return;
        }
        let owner = self.clone();
        let spawned = thread::Builder::new()
            .name("agentterm-daemon-checkpoint".to_string())
            .spawn(move || owner.run_checkpoint_writer());
        if let Err(error) = spawned {
            self.clear_checkpoint_writer_running();
            eprintln!("AgentTerm could not spawn coalesced daemon checkpoint writer: {error}");
            if let Err(error) = self.persist_checkpoint() {
                eprintln!(
                    "AgentTerm could not persist daemon checkpoint after writer spawn failure: {error}"
                );
            }
        }
    }

    fn clear_checkpoint_writer_running(&self) {
        loop {
            let current = self.checkpoint_generation.load(Ordering::Acquire);
            if current & CHECKPOINT_WRITER_RUNNING == 0 {
                return;
            }
            let next = current & !CHECKPOINT_WRITER_RUNNING;
            if self
                .checkpoint_generation
                .compare_exchange(current, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return;
            }
        }
    }

    fn run_checkpoint_writer(&self) {
        loop {
            thread::sleep(CHECKPOINT_COALESCE_DELAY);
            let target =
                self.checkpoint_generation.load(Ordering::Acquire) & !CHECKPOINT_WRITER_RUNNING;
            if let Err(error) = self.persist_checkpoint() {
                eprintln!("AgentTerm could not persist coalesced daemon checkpoint: {error}");
            }
            if self
                .checkpoint_generation
                .compare_exchange(
                    target | CHECKPOINT_WRITER_RUNNING,
                    target,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
            {
                return;
            }
        }
    }

    fn persist_checkpoint(&self) -> Result<(), String> {
        let _guard = self
            .checkpoint_persist_guard
            .lock()
            .map_err(|_| "桌面 daemon 会话 checkpoint 写锁暂时不可用".to_string())?;
        self.persist_checkpoint_removing_unlocked(None)
    }

    fn persist_checkpoint_removing(&self, removed_id: Option<&str>) -> Result<(), String> {
        let _guard = self
            .checkpoint_persist_guard
            .lock()
            .map_err(|_| "桌面 daemon 会话 checkpoint 写锁暂时不可用".to_string())?;
        self.persist_checkpoint_removing_unlocked(removed_id)
    }

    fn persist_checkpoint_removing_unlocked(&self, removed_id: Option<&str>) -> Result<(), String> {
        let Some(store) = self.checkpoint_store() else {
            return Ok(());
        };
        for attempt in 0..3 {
            let entries = {
                let sessions = self
                    .sessions
                    .lock()
                    .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?;
                sessions.values().cloned().collect::<Vec<_>>()
            };
            let (revision, current) = store.snapshot()?;
            let mut by_id = current
                .into_iter()
                .map(|item| (item.session_id.clone(), item))
                .collect::<HashMap<_, _>>();
            if let Some(removed_id) = removed_id {
                by_id.remove(removed_id);
            }
            for session in entries {
                let state = session
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "无法读取后台 PTY 会话 checkpoint 状态".to_string())?;
                by_id.insert(
                    state.checkpoint.session_id.clone(),
                    state.checkpoint.clone(),
                );
            }
            let mut items = by_id.into_values().collect::<Vec<_>>();
            items.sort_by(|left, right| left.session_id.cmp(&right.session_id));
            match store.replace(revision, items) {
                Ok(_) => return Ok(()),
                Err(error) if attempt < 2 && error.contains("revision") => continue,
                Err(error) => return Err(error),
            }
        }
        Err("桌面 daemon 会话 checkpoint 并发更新失败".to_string())
    }

    fn install_failed_checkpoint(
        &self,
        item: &DaemonSessionCheckpoint,
        reason: &str,
        reattached: bool,
        project_path: &str,
    ) -> Result<Arc<DaemonSession>, String> {
        let checkpoint = DaemonSessionCheckpoint {
            lifecycle_state: DaemonCheckpointLifecycle::StopFailed,
            lifecycle_ended_at_ms: None,
            error_summary: safe_error_summary(reason),
            ..item.clone()
        };
        let mut state = new_session_state_from_checkpoint(
            checkpoint,
            BackgroundPtyState::StopFailed,
            project_path.to_string(),
        );
        state.info.reattached = Some(reattached);
        state.info.replay_gap = Some(false);
        state.info.daemon_failure_reason = Some(
            "后台会话停止未确认，输入已封锁；后台状态待核实，本地缓冲不代表最终结果".to_string(),
        );
        state.info.reattach_notice = Some(
            "已发现后台停止未确认会话，保留封锁状态；未伪造退出，停止或移除仍受 daemon 校验约束"
                .to_string(),
        );
        state.local_status =
            LocalStatus::Failed("后台会话停止未确认，输入已封锁；后台状态待核实".to_string());
        state.input_blocked = true;
        state.snapshot_trusted = false;
        Ok(Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread_finished: AtomicBool::new(true),
            thread: Mutex::new(None),
            schedule_guard: None,
        }))
    }

    fn install_unknown_checkpoint(
        &self,
        item: &DaemonSessionCheckpoint,
        reason: &str,
        project_path: &str,
    ) -> Result<Arc<DaemonSession>, String> {
        let checkpoint = unknown_checkpoint(item, reason);
        let mut state = new_session_state_from_checkpoint(
            checkpoint,
            BackgroundPtyState::Running,
            project_path.to_string(),
        );
        state.info.reattached = Some(false);
        state.info.replay_gap = None;
        state.info.daemon_failure_reason = Some(reason.to_string());
        state.info.reattach_notice = Some(format!(
            "无法确认后台会话（{reason}）；未伪造退出，终端状态需人工核实"
        ));
        state.local_status = LocalStatus::Failed(reason.to_string());
        state.input_blocked = true;
        state.snapshot_trusted = false;
        Ok(Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread_finished: AtomicBool::new(true),
            thread: Mutex::new(None),
            schedule_guard: None,
        }))
    }

    /// One-shot startup reconciliation. Daemon sessions are matched by both
    /// daemon identity and creation timestamp before any output is replayed.
    pub(super) fn reattach(
        &self,
        store: &DaemonCheckpointStore,
        validate: impl Fn(&DaemonSessionCheckpoint) -> Result<PathBuf, String>,
    ) -> Result<Vec<DaemonSessionCheckpoint>, String> {
        self.reattach_with_sink(store, validate, None)
    }

    fn reattach_with_sink(
        &self,
        store: &DaemonCheckpointStore,
        validate: impl Fn(&DaemonSessionCheckpoint) -> Result<PathBuf, String>,
        sink: Option<Arc<dyn SessionEventSink>>,
    ) -> Result<Vec<DaemonSessionCheckpoint>, String> {
        let sink = sink.or_else(|| self.event_sink.lock().ok().and_then(|slot| slot.clone()));
        let (revision, saved) = store.snapshot()?;
        let capability = self.backend.ensure_capability();
        let capability_daemon_id = capability.as_ref().ok().cloned();
        let listed = match &capability {
            Ok(_) => self
                .backend
                .rpc(protocol::BACKGROUND_PTY_LIST, Value::Null)
                .and_then(|value| {
                    decode_rpc_result::<Vec<BackgroundPtySession>>(value, "BackgroundPtySessions")
                }),
            Err(error) => Err(error.clone()),
        };
        let daemon_by_id = match &listed {
            Ok(items) => items
                .iter()
                .cloned()
                .map(|session| (session.session_id.clone(), session))
                .collect::<HashMap<_, _>>(),
            Err(_) => HashMap::new(),
        };
        let mut next = Vec::with_capacity(saved.len());
        let mut installed = Vec::<(
            String,
            Arc<DaemonSession>,
            Option<(String, Box<dyn DaemonPtyStream>)>,
        )>::new();

        for item in saved {
            if !daemon_tool_supported(&item.tool_id) {
                let reason = "会话工具不是 daemon PTY 支持范围".to_string();
                let checkpoint = unknown_checkpoint(&item, &reason);
                let session =
                    self.install_unknown_checkpoint(&checkpoint, &reason, &item.project_path)?;
                installed.push((item.session_id.clone(), session, None));
                next.push(checkpoint);
                continue;
            }
            if item.lifecycle_state == DaemonCheckpointLifecycle::Exited {
                let mut ended = item;
                if ended.lifecycle_ended_at_ms.is_none() {
                    ended.lifecycle_ended_at_ms = Some(crate::session_history::now_ms());
                }
                next.push(ended);
                continue;
            }
            let launch_path = match validate(&item) {
                Ok(path) => path,
                Err(reason) => {
                    let state_reason = format!("会话元数据校验失败：{reason}");
                    let checkpoint = unknown_checkpoint(&item, &state_reason);
                    let session = self.install_unknown_checkpoint(
                        &checkpoint,
                        &state_reason,
                        &item.project_path,
                    )?;
                    installed.push((item.session_id.clone(), session, None));
                    next.push(checkpoint);
                    continue;
                }
            };
            let launch_path_text = launch_path.to_string_lossy().into_owned();
            if let Err(error) = &capability {
                let detail = format!("pty/direct 能力不可用：{error}");
                let reason = safe_error_summary(&detail)
                    .unwrap_or_else(|| "daemon 后台 PTY 能力不可用".to_string());
                let checkpoint = unknown_checkpoint(&item, &reason);
                let session =
                    self.install_unknown_checkpoint(&checkpoint, &reason, &launch_path_text)?;
                installed.push((item.session_id.clone(), session, None));
                next.push(checkpoint);
                continue;
            }
            if capability_daemon_id
                .as_deref()
                .is_none_or(|daemon_id| !daemon_ids_equal(&item.daemon_id, daemon_id))
            {
                let reason = "daemonId 与 checkpoint 不匹配".to_string();
                let checkpoint = unknown_checkpoint(&item, &reason);
                let session =
                    self.install_unknown_checkpoint(&checkpoint, &reason, &launch_path_text)?;
                installed.push((item.session_id.clone(), session, None));
                next.push(checkpoint);
                continue;
            }
            let daemon_match = daemon_by_id.get(&item.daemon_session_id).filter(|daemon| {
                daemon.pid.is_some()
                    && daemon.created_at_ms == item.created_at_ms
                    && item.daemon_pid.is_none_or(|pid| daemon.pid == Some(pid))
            });
            if listed.is_err() || daemon_match.is_none() {
                let reason = if let Err(error) = &listed {
                    format!("无法读取 daemon 会话列表：{error}")
                } else {
                    "daemon 会话缺失，或 PID/createdAtMs 与 checkpoint 不匹配".to_string()
                };
                let checkpoint = unknown_checkpoint(&item, &reason);
                let session =
                    self.install_unknown_checkpoint(&checkpoint, &reason, &launch_path_text)?;
                installed.push((item.session_id.clone(), session, None));
                next.push(checkpoint);
                continue;
            }
            let daemon = daemon_match.cloned().expect("matched daemon");
            if item.output_offset > daemon.offset {
                let reason = format!(
                    "checkpoint 输出偏移 {} 超过 daemon 当前偏移 {}",
                    item.output_offset, daemon.offset
                );
                let checkpoint = unknown_checkpoint(&item, &reason);
                let session =
                    self.install_unknown_checkpoint(&checkpoint, &reason, &launch_path_text)?;
                installed.push((item.session_id.clone(), session, None));
                next.push(checkpoint);
                continue;
            }
            match daemon.state {
                BackgroundPtyState::Exited => {
                    let snapshot = self
                        .backend
                        .rpc(
                            protocol::BACKGROUND_PTY_SNAPSHOT,
                            json!({ "sessionId": item.daemon_session_id }),
                        )
                        .and_then(|value| {
                            decode_rpc_result::<BackgroundPtySnapshot>(
                                value,
                                "BackgroundPtySnapshot",
                            )
                        })
                        .and_then(|snapshot| {
                            validate_exited_snapshot(&item, &daemon, &snapshot)
                                .map(|(offset, _)| (snapshot, offset))
                        });
                    match snapshot {
                        Ok((snapshot, final_offset)) => {
                            let mut exited = item;
                            exited.lifecycle_state = DaemonCheckpointLifecycle::Exited;
                            exited.lifecycle_ended_at_ms = Some(
                                crate::session_history::now_ms()
                                    .max(exited.lifecycle_started_at_ms),
                            );
                            exited.error_summary = None;
                            exited.daemon_pid = snapshot.session.pid;
                            exited.output_offset = final_offset;
                            next.push(exited);
                        }
                        Err(reason) => {
                            let reason = format!("后台退出快照不可信：{reason}");
                            let checkpoint = unknown_checkpoint(&item, &reason);
                            let session = self.install_unknown_checkpoint(
                                &checkpoint,
                                &reason,
                                &launch_path_text,
                            )?;
                            installed.push((item.session_id.clone(), session, None));
                            next.push(checkpoint);
                        }
                    }
                }
                BackgroundPtyState::StopFailed => {
                    let reason = daemon
                        .stop_error
                        .as_deref()
                        .and_then(safe_error_summary)
                        .unwrap_or_else(|| "后台会话停止未确认".to_string());
                    let checkpoint = DaemonSessionCheckpoint {
                        lifecycle_state: DaemonCheckpointLifecycle::StopFailed,
                        lifecycle_ended_at_ms: None,
                        error_summary: Some(reason.clone()),
                        daemon_pid: daemon.pid,
                        ..item.clone()
                    };
                    let session = self.install_failed_checkpoint(
                        &checkpoint,
                        &reason,
                        true,
                        &launch_path_text,
                    )?;
                    if let Ok(value) = self.backend.rpc(
                        protocol::BACKGROUND_PTY_SNAPSHOT,
                        json!({ "sessionId": item.daemon_session_id }),
                    ) && let Ok(snapshot) =
                        decode_rpc_result::<BackgroundPtySnapshot>(value, "BackgroundPtySnapshot")
                        && snapshot.session.session_id == item.daemon_session_id
                        && snapshot.session.state == BackgroundPtyState::StopFailed
                        && snapshot.session.pid == daemon.pid
                        && snapshot.session.created_at_ms == daemon.created_at_ms
                        && let Ok(bytes) = decode_output_base64(&snapshot.output_base64)
                        && bytes.len() == snapshot.session.replay_bytes
                        && snapshot
                            .session
                            .replay_start_offset
                            .checked_add(bytes.len() as u64)
                            == Some(snapshot.session.offset)
                    {
                        let mut state = session
                            .shared
                            .state
                            .lock()
                            .map_err(|_| "无法读取停止未确认会话的快照".to_string())?;
                        let replay_gap = item.output_offset < snapshot.session.replay_start_offset;
                        let display = skip_leading_continuation(&bytes);
                        let text = state.decoder.push(display);
                        append_output(&mut state, &text);
                        state.raw_offset = snapshot.session.offset;
                        state.checkpoint.output_offset = state.raw_offset;
                        state.info.replay_gap = Some(replay_gap);
                        state.snapshot_trusted = true;
                        state.info.reattach_notice = Some(if replay_gap {
                            format!(
                                "后台会话停止未确认，且回放窗口已裁剪、前缀丢失；当前仅恢复尾部窗口 {}..{}，输入持续封锁，请核对缺失输出",
                                snapshot.session.replay_start_offset, snapshot.session.offset
                            )
                        } else {
                            format!(
                                "后台会话停止未确认，输入持续封锁；当前恢复尾部窗口 {}..{}，仍需等待停止确认",
                                snapshot.session.replay_start_offset, snapshot.session.offset
                            )
                        });
                    }
                    installed.push((item.session_id.clone(), session, None));
                    next.push(checkpoint);
                }
                BackgroundPtyState::Running => {
                    let subscribed = match self
                        .backend
                        .subscribe(&item.daemon_session_id, daemon.replay_start_offset)
                    {
                        Ok(subscribed) => subscribed,
                        Err(error) => {
                            let reason = format!("后台 PTY 订阅失败：{error}");
                            let checkpoint = unknown_checkpoint(&item, &reason);
                            let session = self.install_unknown_checkpoint(
                                &checkpoint,
                                &reason,
                                &launch_path_text,
                            )?;
                            installed.push((item.session_id.clone(), session, None));
                            next.push(checkpoint);
                            continue;
                        }
                    };
                    let subscribed_daemon_id = subscribed.daemon_id;
                    let subscription = subscribed.subscription;
                    let identity_ok = subscription.session.session_id == item.daemon_session_id
                        && subscription.session.state == BackgroundPtyState::Running
                        && subscription.session.pid.is_some()
                        && subscription.session.pid == daemon.pid
                        && subscription.session.created_at_ms == daemon.created_at_ms
                        && daemon_ids_equal(&item.daemon_id, &subscribed_daemon_id)
                        && subscription.requested_offset == Some(daemon.replay_start_offset)
                        && subscription.session.offset >= daemon.offset;
                    let bytes = if identity_ok {
                        decode_output_base64(&subscription.output_base64)
                    } else {
                        Err("daemon 重附着响应身份不一致".to_string())
                    };
                    let length_ok = bytes.as_ref().is_ok_and(|bytes| {
                        bytes.len() as u64
                            == subscription
                                .output_end_offset
                                .saturating_sub(subscription.output_start_offset)
                    });
                    let offset_ok = subscription.output_end_offset == subscription.session.offset
                        && subscription.output_start_offset <= subscription.output_end_offset
                        && subscription.output_start_offset
                            >= subscription.session.replay_start_offset
                        && item.output_offset <= subscription.output_end_offset;
                    if !identity_ok || !length_ok || !offset_ok {
                        let reason = bytes
                            .err()
                            .unwrap_or_else(|| "daemon 重附着窗口身份或偏移不一致".to_string());
                        let checkpoint = unknown_checkpoint(&item, &reason);
                        let session = self.install_unknown_checkpoint(
                            &checkpoint,
                            &reason,
                            &launch_path_text,
                        )?;
                        installed.push((item.session_id.clone(), session, None));
                        next.push(checkpoint);
                        continue;
                    }
                    let bytes = bytes.expect("validated replay bytes");
                    let replay_gap = subscription.reset_required
                        || item.output_offset < subscription.output_start_offset
                        || item.output_offset < daemon.replay_start_offset;
                    let notice = if replay_gap {
                        format!(
                            "已重新附着到后台会话，但回放窗口已裁剪，非连续 epoch 且前缀丢失；当前仅恢复尾部窗口 {}..{}，请核对缺失输出",
                            subscription.output_start_offset, subscription.output_end_offset
                        )
                    } else {
                        format!(
                            "已重新附着到后台会话并恢复新终端尾部画面（回放窗口 {}..{}）",
                            subscription.output_start_offset, subscription.output_end_offset
                        )
                    };
                    let mut checkpoint = item;
                    checkpoint.daemon_pid = subscription.session.pid;
                    checkpoint.created_at_ms = subscription.session.created_at_ms;
                    checkpoint.lifecycle_state = DaemonCheckpointLifecycle::Running;
                    checkpoint.error_summary = None;
                    checkpoint.output_offset = subscription.output_end_offset;
                    let mut state = new_session_state_from_checkpoint(
                        checkpoint.clone(),
                        BackgroundPtyState::Running,
                        launch_path_text,
                    );
                    state.info.reattached = Some(true);
                    state.info.replay_gap = Some(replay_gap);
                    state.info.reattach_notice = Some(notice);
                    let display_bytes = skip_leading_continuation(&bytes);
                    let text = state.decoder.push(display_bytes);
                    append_output(&mut state, &text);
                    state.raw_offset = subscription.output_end_offset;
                    state.daemon_state = BackgroundPtyState::Running;
                    state.checkpoint.output_offset = state.raw_offset;
                    let session = Arc::new(DaemonSession {
                        shared: Arc::new(SharedDaemonState {
                            state: Mutex::new(state),
                            changed: Condvar::new(),
                        }),
                        stop: Arc::new(AtomicBool::new(false)),
                        thread_finished: AtomicBool::new(false),
                        thread: Mutex::new(None),
                        schedule_guard: None,
                    });
                    installed.push((
                        checkpoint.session_id.clone(),
                        Arc::clone(&session),
                        Some((subscription.subscription_id, subscribed.stream)),
                    ));
                    next.push(checkpoint);
                }
            }
        }

        store.replace(revision, next.clone())?;
        if let Some(event_sink) = sink.as_ref() {
            for checkpoint in &next {
                event_sink.record_history_start(checkpoint);
                if checkpoint.lifecycle_state == DaemonCheckpointLifecycle::Exited {
                    event_sink.record_history_end(
                        &checkpoint.session_id,
                        "后台会话已退出",
                        Some(checkpoint.output_offset),
                        checkpoint.lifecycle_ended_at_ms,
                    );
                }
            }
        }
        let mut spawn_jobs = Vec::new();
        {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?;
            for (id, session, subscription) in installed {
                sessions.insert(id.clone(), Arc::clone(&session));
                if let Some((subscription_id, stream)) = subscription {
                    spawn_jobs.push((id, session, subscription_id, stream));
                }
            }
        }
        let mut spawn_failed = false;
        for (id, session, subscription_id, stream) in spawn_jobs {
            let thread_session = Arc::clone(&session);
            let owner = self.clone();
            let thread_sink = sink
                .clone()
                .unwrap_or_else(|| Arc::new(NullSessionEventSink));
            let finish_session = Arc::clone(&session);
            let handle = thread::Builder::new()
                .name(format!("agentterm-pty-{id}"))
                .spawn(move || {
                    let _finish = SubscriptionFinishGuard {
                        session: finish_session,
                    };
                    run_subscription(
                        id,
                        subscription_id,
                        stream,
                        thread_session,
                        owner,
                        thread_sink,
                    );
                });
            match handle {
                Ok(handle) => {
                    if let Ok(mut slot) = session.thread.lock() {
                        *slot = Some(handle);
                    }
                }
                Err(error) => {
                    eprintln!("AgentTerm could not restart reattached PTY thread: {error}");
                    session.thread_finished.store(true, Ordering::Release);
                    if let Ok(_state) = session.shared.state.lock() {
                        session.shared.changed.notify_all();
                    }
                    let reason = format!("无法启动重附着输出线程：{error}");
                    let mut state = session
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "无法标记重附着输出线程失败".to_string())?;
                    mark_failed_state(&mut state, &reason);
                    state.info.reattached = Some(false);
                    state.info.reattach_notice = Some(format!(
                        "后台会话已发现，但重附着输出线程启动失败：{reason}"
                    ));
                    spawn_failed = true;
                }
            }
        }
        if spawn_failed && let Err(error) = self.persist_checkpoint() {
            eprintln!("AgentTerm could not persist failed reattach checkpoint: {error}");
        }
        Ok(next)
    }

    pub(super) fn snapshot(&self, session_id: &str) -> Result<Option<SessionSnapshot>, String> {
        let Some(session) = self.get(session_id)? else {
            return Ok(None);
        };
        {
            let state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
            if let LocalStatus::Failed(reason) = &state.local_status {
                if state.daemon_state == BackgroundPtyState::StopFailed && state.snapshot_trusted {
                    return Ok(Some(local_snapshot(&state, false)));
                }
                return Err(format!("后台 PTY 输出流失败：{reason}"));
            }
        }
        let snapshot_value = match self.backend.rpc(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({ "sessionId": session_id }),
        ) {
            Ok(value) => value,
            Err(error) => {
                let state = session
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
                if matches!(&state.local_status, LocalStatus::Exited) {
                    return Ok(Some(local_snapshot(&state, false)));
                }
                return Err(error);
            }
        };
        let daemon_snapshot: BackgroundPtySnapshot =
            decode_rpc_result(snapshot_value, "BackgroundPtySnapshot")?;
        let mut state = session
            .shared
            .state
            .lock()
            .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
        if daemon_snapshot.session.state != BackgroundPtyState::Running {
            session.revoke_schedule();
            state.info.schedule_task_available = Some(false);
        }
        if daemon_snapshot.session.state == BackgroundPtyState::Exited
            && matches!(&state.local_status, LocalStatus::Running)
        {
            let deadline = Instant::now() + SNAPSHOT_EXIT_DRAIN_TIMEOUT;
            while matches!(&state.local_status, LocalStatus::Running) {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let (next, _) = session
                    .shared
                    .changed
                    .wait_timeout(state, remaining)
                    .map_err(|_| "后台 PTY 输出收尾等待中断".to_string())?;
                state = next;
            }
        }
        if let LocalStatus::Failed(reason) = &state.local_status {
            if daemon_snapshot.session.state == BackgroundPtyState::StopFailed
                && state.snapshot_trusted
            {
                return Ok(Some(local_snapshot(&state, false)));
            }
            return Err(format!("后台 PTY 输出流失败：{reason}"));
        }
        if daemon_snapshot.session.state == BackgroundPtyState::Exited
            && matches!(&state.local_status, LocalStatus::Running)
        {
            return Err("后台 PTY 已退出，但输出流尚未确认收尾".to_string());
        }
        let running = matches!(&state.local_status, LocalStatus::Running)
            && daemon_snapshot.session.state != BackgroundPtyState::Exited;
        let mut snapshot = local_snapshot(&state, running);
        snapshot.input_blocked |= daemon_snapshot.session.input_blocked;
        Ok(Some(snapshot))
    }

    pub(super) fn info(&self, session_id: &str) -> Result<Option<SessionInfo>, String> {
        let Some(session) = self.get(session_id)? else {
            return Ok(None);
        };
        let state = session
            .shared
            .state
            .lock()
            .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
        let listable = match &state.local_status {
            LocalStatus::Failed(_) => true,
            LocalStatus::Running => state.daemon_state != BackgroundPtyState::Exited,
            LocalStatus::Exited => false,
        };
        Ok(listable.then(|| state.info.clone()))
    }

    pub(super) fn list_live(&self) -> Vec<SessionInfo> {
        let entries: Vec<_> = self
            .sessions
            .lock()
            .map(|sessions| {
                sessions
                    .iter()
                    .map(|(id, session)| (id.clone(), Arc::clone(session)))
                    .collect()
            })
            .unwrap_or_default();
        if entries.is_empty() {
            return Vec::new();
        }
        let daemon_live = self
            .backend
            .rpc(protocol::BACKGROUND_PTY_LIST, Value::Null)
            .ok()
            .and_then(|value| {
                decode_rpc_result::<Vec<BackgroundPtySession>>(value, "BackgroundPtySessions").ok()
            })
            .map(|sessions| {
                sessions
                    .into_iter()
                    .map(|session| (session.session_id, session.state))
                    .collect::<HashMap<_, _>>()
            });
        let mut result = Vec::new();
        for (session_id, session) in entries {
            let Ok(mut state) = session.shared.state.lock() else {
                continue;
            };
            let daemon_state = daemon_live
                .as_ref()
                .and_then(|states| states.get(&session_id).copied());
            if daemon_live.is_some() && daemon_state != Some(BackgroundPtyState::Running) {
                session.revoke_schedule();
                state.info.schedule_task_available = Some(false);
            }
            let failed = matches!(&state.local_status, LocalStatus::Failed(_));
            if !failed
                && (daemon_state == Some(BackgroundPtyState::Exited)
                    || (daemon_live.is_some() && daemon_state.is_none()))
            {
                continue;
            }
            if should_list_live(&state) {
                result.push(state.info.clone());
            }
        }
        result.sort_by(|left, right| left.id.cmp(&right.id));
        result
    }

    /// Daemon-owned PTY roots that can still correspond to a live process.
    /// The OS birth time is used only when it is not later than the daemon's
    /// session creation time; a later birth proves the PID was reused.
    pub(super) fn managed_process_identities(&self) -> Result<Vec<ManagedProcessIdentity>, String> {
        let entries: Vec<_> = self
            .sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用".to_string())?
            .iter()
            .map(|(id, session)| (id.clone(), Arc::clone(session)))
            .collect();
        let mut result = Vec::new();
        for (fallback_id, session) in entries {
            let state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话身份".to_string())?;
            if matches!(state.local_status, LocalStatus::Exited)
                || state.daemon_state == BackgroundPtyState::Exited
            {
                continue;
            }
            let Some(pid) = state.checkpoint.daemon_pid else {
                continue;
            };
            let started_at_ms = match crate::resource_usage::process_birth(pid) {
                Some(started_at_ms) if started_at_ms <= state.checkpoint.created_at_ms => {
                    Some(started_at_ms)
                }
                Some(_) => continue,
                None => None,
            };
            result.push(ManagedProcessIdentity {
                runtime: ManagedRuntimeKind::Daemon,
                session_id: if state.info.id.is_empty() {
                    fallback_id
                } else {
                    state.info.id.clone()
                },
                tool_id: state.info.tool_id.clone(),
                pid,
                started_at_ms,
            });
        }
        Ok(result)
    }

    pub(super) fn write(&self, session_id: &str, data: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Err("会话不存在或已结束".to_string());
        };
        {
            let state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
            if !matches!(&state.local_status, LocalStatus::Running) {
                if matches!(&state.local_status, LocalStatus::Failed(_))
                    && (state.input_blocked || state.daemon_state == BackgroundPtyState::StopFailed)
                {
                    return Err(INPUT_BLOCKED.to_string());
                }
                return Err("会话不存在或已结束".to_string());
            }
            if state.daemon_state == BackgroundPtyState::Exited {
                return Err("会话不存在或已结束".to_string());
            }
            if state.input_blocked || state.daemon_state == BackgroundPtyState::StopFailed {
                return Err(INPUT_BLOCKED.to_string());
            }
        }
        if data.is_empty() {
            return Ok(());
        }
        for chunk in split_input_utf8(data, MAX_INPUT_REQUEST_BYTES) {
            if let Err(error) = self.backend.rpc(
                protocol::BACKGROUND_PTY_INPUT,
                json!({ "sessionId": session_id, "data": chunk }),
            ) {
                if let Ok(mut state) = session.shared.state.lock() {
                    state.input_blocked = true;
                }
                let _ = self.backend.rpc(
                    protocol::BACKGROUND_PTY_BLOCK_INPUT,
                    json!({ "sessionId": session_id }),
                );
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn block_input(&self, session_id: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Err("会话不存在或已结束".to_string());
        };
        self.backend.rpc(
            protocol::BACKGROUND_PTY_BLOCK_INPUT,
            json!({ "sessionId": session_id }),
        )?;
        if let Ok(mut state) = session.shared.state.lock() {
            state.input_blocked = true;
        }
        Ok(())
    }

    pub(super) fn resize(&self, session_id: &str, rows: u16, cols: u16) -> Result<(), String> {
        if !self.contains(session_id) {
            return Err("会话不存在或已结束".to_string());
        }
        self.backend.rpc(
            protocol::BACKGROUND_PTY_RESIZE,
            json!({
                "sessionId": session_id,
                "rows": rows.max(1),
                "cols": cols.max(1),
            }),
        )?;
        Ok(())
    }

    fn recover_unsubscribed_stop(
        &self,
        session: &Arc<DaemonSession>,
        session_id: &str,
        stopped: BackgroundPtySession,
    ) -> Result<RecoveredStop, String> {
        let checkpoint = {
            let state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取待停止后台 PTY 会话状态".to_string())?;
            if matches!(&state.local_status, LocalStatus::Exited) {
                return Err("会话已退出，不能重复确认停止".to_string());
            }
            state.checkpoint.clone()
        };
        validate_stopped_identity(&checkpoint, &stopped)?;

        let snapshot = self
            .backend
            .rpc(
                protocol::BACKGROUND_PTY_SNAPSHOT,
                json!({ "sessionId": session_id }),
            )
            .and_then(|value| {
                decode_rpc_result::<BackgroundPtySnapshot>(value, "BackgroundPtySnapshot")
            })
            .map_err(|error| format!("读取停止后最终快照失败：{error}"))?;
        let daemon_id = self
            .backend
            .ensure_capability()
            .map_err(|error| format!("无法复核停止后 daemonId：{error}"))?;
        if !daemon_ids_equal(&checkpoint.daemon_id, &daemon_id) {
            return Err("停止后 daemonId 与 checkpoint 不一致".to_string());
        }
        let (final_offset, bytes) = validate_exited_snapshot(&checkpoint, &stopped, &snapshot)?;

        let mut state = session
            .shared
            .state
            .lock()
            .map_err(|_| "无法写入后台 PTY 最终停止状态".to_string())?;
        if matches!(&state.local_status, LocalStatus::Exited) {
            return Err("会话在停止快照校验期间已完成退出".to_string());
        }
        if state.checkpoint.daemon_session_id != checkpoint.daemon_session_id
            || state.checkpoint.daemon_id != checkpoint.daemon_id
            || state.checkpoint.daemon_pid != checkpoint.daemon_pid
            || state.checkpoint.created_at_ms != checkpoint.created_at_ms
        {
            return Err("停止快照校验期间会话身份发生变化".to_string());
        }
        if state.raw_offset > final_offset {
            return Err(format!(
                "本地输出偏移 {} 超过停止快照最终偏移 {final_offset}",
                state.raw_offset
            ));
        }

        let window_start = snapshot.session.replay_start_offset;
        let boundary_gap = state.raw_offset < window_start;
        let replay_gap = state.info.replay_gap.unwrap_or(false) || boundary_gap;
        let delta_start = state.raw_offset.max(window_start);
        let delta_index = usize::try_from(delta_start - window_start)
            .map_err(|_| "停止快照窗口偏移超出可寻址范围".to_string())?;
        let delta_bytes = bytes
            .get(delta_index..)
            .ok_or_else(|| "停止快照窗口与最终偏移不一致".to_string())?;

        let mut text = String::new();
        if boundary_gap {
            text.push_str(&state.decoder.finish());
            state.decoder = Utf8Stream::default();
        }
        let display = if boundary_gap {
            skip_leading_continuation(delta_bytes)
        } else {
            delta_bytes
        };
        text.push_str(&state.decoder.push(display));
        text.push_str(&state.decoder.finish());
        append_output(&mut state, &text);

        let ended_at_ms =
            crate::session_history::now_ms().max(state.checkpoint.lifecycle_started_at_ms);
        let exit_reason = daemon_exit_reason(&snapshot.session);
        let notice = if replay_gap {
            format!(
                "后台会话已确认停止，但回放窗口已裁剪、前缀丢失；当前仅恢复有界尾部窗口 {window_start}..{final_offset}，请核对缺失输出"
            )
        } else {
            format!("后台会话已确认停止，并恢复有界尾部输出窗口 {window_start}..{final_offset}")
        };
        state.raw_offset = final_offset;
        state.daemon_state = BackgroundPtyState::Exited;
        state.local_status = LocalStatus::Exited;
        state.input_blocked = true;
        state.exit_emitted = true;
        state.snapshot_trusted = true;
        state.info.daemon_failure_reason = None;
        state.info.replay_gap = Some(replay_gap);
        state.info.reattach_notice = Some(notice);
        state.checkpoint.daemon_pid = snapshot.session.pid;
        state.checkpoint.created_at_ms = snapshot.session.created_at_ms;
        state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::Exited;
        state.checkpoint.lifecycle_ended_at_ms = Some(ended_at_ms);
        state.checkpoint.error_summary = None;
        state.checkpoint.output_offset = final_offset;
        let output = if text.is_empty() {
            None
        } else {
            Some(SessionOutput {
                data: text,
                end_offset: state.output.end_offset,
            })
        };
        session.shared.changed.notify_all();

        Ok(RecoveredStop {
            output,
            exit_reason,
            final_offset,
            ended_at_ms,
        })
    }

    fn finish_unsubscribed_stop(
        &self,
        session: &Arc<DaemonSession>,
        session_id: &str,
        stopped: BackgroundPtySession,
    ) -> Result<(), String> {
        let recovered = match self.recover_unsubscribed_stop(session, session_id, stopped) {
            Ok(recovered) => recovered,
            Err(reason) => {
                let message = format!("后台 PTY 停止已确认，但无法恢复最终尾部输出：{reason}");
                mark_unresolved_stop(session, &message);
                if let Err(error) = self.persist_checkpoint() {
                    eprintln!(
                        "AgentTerm could not persist unresolved stopped daemon checkpoint: {error}"
                    );
                }
                return Err(message);
            }
        };
        let sink = self
            .event_sink
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .unwrap_or_else(|| Arc::new(NullSessionEventSink));
        if let Some(event) = recovered.output {
            sink.emit_output(session_id, event);
        }
        sink.emit_exit(
            session_id,
            SessionExit {
                id: session_id.to_string(),
                reason: recovered.exit_reason.clone(),
            },
        );
        sink.record_history_end(
            session_id,
            &recovered.exit_reason,
            Some(recovered.final_offset),
            Some(recovered.ended_at_ms),
        );
        if let Err(error) = self.persist_checkpoint() {
            eprintln!("AgentTerm could not persist stopped daemon checkpoint: {error}");
        }
        Ok(())
    }

    pub(super) fn stop(&self, session_id: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Err("会话不存在或已结束".to_string());
        };
        session.revoke_schedule();
        let has_thread = session
            .thread
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false);
        {
            let mut state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
            state.info.schedule_task_available = Some(false);
            if matches!(&state.local_status, LocalStatus::Exited) {
                return Err("会话不存在或已结束".to_string());
            }
        }
        match self.backend.rpc(
            protocol::BACKGROUND_PTY_STOP,
            json!({ "sessionId": session_id }),
        ) {
            Ok(value) => {
                if let Ok(mut state) = session.shared.state.lock() {
                    state.input_blocked = true;
                    session.shared.changed.notify_all();
                }
                if !has_thread {
                    let stopped = match decode_rpc_result::<BackgroundPtySession>(
                        value,
                        "BackgroundPtySession",
                    ) {
                        Ok(stopped) => stopped,
                        Err(error) => {
                            let message =
                                format!("后台 PTY 停止响应无效，无法确认最终输出：{error}");
                            mark_unresolved_stop(&session, &message);
                            if let Err(persist_error) = self.persist_checkpoint() {
                                eprintln!(
                                    "AgentTerm could not persist unresolved stopped daemon checkpoint: {persist_error}"
                                );
                            }
                            return Err(message);
                        }
                    };
                    return self.finish_unsubscribed_stop(&session, session_id, stopped);
                }
                if let Err(error) = wait_for_subscription_finish(&session) {
                    let should_persist =
                        session.shared.state.lock().is_ok_and(|state| {
                            matches!(&state.local_status, LocalStatus::Failed(_))
                        });
                    if should_persist && let Err(persist_error) = self.persist_checkpoint() {
                        eprintln!(
                            "AgentTerm could not persist failed stopped daemon checkpoint: {persist_error}"
                        );
                    }
                    return Err(error);
                }
                let failure = {
                    let state = session
                        .shared
                        .state
                        .lock()
                        .map_err(|_| "无法读取后台 PTY 会话停止状态".to_string())?;
                    match &state.local_status {
                        LocalStatus::Exited => None,
                        LocalStatus::Failed(reason) => {
                            Some(format!("后台 PTY 已停止，但输出流失败：{reason}"))
                        }
                        LocalStatus::Running => {
                            Some("后台 PTY 已停止，但订阅线程未收到最终退出事件".to_string())
                        }
                    }
                };
                if let Some(failure) = failure {
                    let should_persist = if let Ok(mut state) = session.shared.state.lock() {
                        if matches!(&state.local_status, LocalStatus::Running) {
                            mark_failed_state(&mut state, &failure);
                            session.shared.changed.notify_all();
                        }
                        matches!(&state.local_status, LocalStatus::Failed(_))
                    } else {
                        false
                    };
                    if should_persist && let Err(error) = self.persist_checkpoint() {
                        eprintln!(
                            "AgentTerm could not persist failed stopped daemon checkpoint: {error}"
                        );
                    }
                    return Err(failure);
                }
                if let Err(error) = self.persist_checkpoint() {
                    eprintln!("AgentTerm could not persist stopped daemon checkpoint: {error}");
                }
                Ok(())
            }
            Err(error) => {
                if (error.contains("未确认")
                    || error.contains("无法确认")
                    || error.contains("STOP_UNCONFIRMED"))
                    && let Ok(mut state) = session.shared.state.lock()
                {
                    state.daemon_state = BackgroundPtyState::StopFailed;
                    state.input_blocked = true;
                    state.snapshot_trusted = true;
                    state.local_status =
                        LocalStatus::Failed("后台会话停止未确认，后台状态待核实".to_string());
                    state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::StopFailed;
                    state.checkpoint.error_summary = safe_error_summary(&error);
                    state.info.daemon_failure_reason =
                        Some("后台会话停止未确认，输入已封锁；后台状态待核实".to_string());
                }
                let _ = self.persist_checkpoint();
                Err(error)
            }
        }
    }

    pub(super) fn forget(&self, session_id: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Ok(());
        };
        session.revoke_schedule();
        if let Ok(mut state) = session.shared.state.lock() {
            state.info.schedule_task_available = Some(false);
        }
        match self.backend.rpc(
            protocol::BACKGROUND_PTY_FORGET,
            json!({ "sessionId": session_id }),
        ) {
            Ok(_) => {}
            Err(error) if error.contains("不存在") || error.contains("NOT_FOUND") => {
                // The daemon may have evicted an already-exited retained entry.
            }
            Err(error) if error.contains("仍在运行") || error.contains("SESSION_RUNNING") => {
                return Err("会话仍在运行，请先结束会话".to_string());
            }
            Err(error) => return Err(error),
        }
        session.stop.store(true, Ordering::SeqCst);
        let handle = match session.thread.lock() {
            Ok(mut slot) => slot.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(session_id);
        }
        if let Err(error) = self.persist_checkpoint_removing(Some(session_id)) {
            eprintln!("AgentTerm could not remove daemon checkpoint: {error}");
        }
        Ok(())
    }

    pub(super) fn rename(&self, session_id: &str, title: String) -> Result<String, String> {
        let Some(session) = self.get(session_id)? else {
            return Err("会话不存在或已结束".to_string());
        };
        let mut state = session
            .shared
            .state
            .lock()
            .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
        state.info.title = Some(title.clone());
        state.checkpoint.title = Some(title.clone());
        drop(state);
        self.persist_checkpoint()?;
        Ok(title)
    }

    pub(super) fn is_running(&self, session_id: &str) -> bool {
        let Ok(Some(session)) = self.get(session_id) else {
            return false;
        };
        session
            .shared
            .state
            .lock()
            .map(|state| {
                matches!(&state.local_status, LocalStatus::Running)
                    && state.daemon_state != BackgroundPtyState::Exited
            })
            .unwrap_or(false)
    }

    pub(super) fn live_ids(&self) -> Vec<String> {
        self.list_live().into_iter().map(|info| info.id).collect()
    }

    pub(super) fn tracked_ids(&self) -> Vec<String> {
        self.sessions
            .lock()
            .map(|sessions| sessions.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Confirm or classify a daemon session during application shutdown.
    ///
    /// Returns `true` only when this call newly confirmed the stop and the
    /// caller should record the application-exit reason. Only a locally
    /// confirmed `Exited` session is an idempotent no-op. Running, StopFailed
    /// and Unknown sessions fail closed when the daemonId changed, the stop is
    /// unconfirmed, or the current daemon cannot find the session.
    pub(super) fn stop_for_exit(&self, session_id: &str) -> Result<bool, String> {
        let Some(session) = self.get(session_id)? else {
            return Err("后台 PTY 会话不存在，无法确认原受管进程树已退出".to_string());
        };
        session.revoke_schedule();
        let (local_status, expected_daemon_id) = {
            let mut state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
            state.info.schedule_task_available = Some(false);
            (
                matches!(&state.local_status, LocalStatus::Exited),
                state.checkpoint.daemon_id.clone(),
            )
        };
        if local_status {
            return Ok(false);
        }
        let current_daemon_id = self
            .backend
            .ensure_capability()
            .map_err(|error| format!("无法确认后台 PTY daemon 实例：{error}"))?;
        if !daemon_ids_equal(&expected_daemon_id, &current_daemon_id) {
            return Err("后台 PTY daemonId 已变化，无法确认原受管进程树已退出".to_string());
        }
        match self.stop(session_id) {
            Ok(()) => Ok(true),
            Err(error) => {
                let state = session
                    .shared
                    .state
                    .lock()
                    .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
                if matches!(&state.local_status, LocalStatus::Exited) {
                    Ok(false)
                } else {
                    Err(error)
                }
            }
        }
    }
}

fn unknown_checkpoint(item: &DaemonSessionCheckpoint, reason: &str) -> DaemonSessionCheckpoint {
    DaemonSessionCheckpoint {
        lifecycle_state: DaemonCheckpointLifecycle::Unknown,
        lifecycle_ended_at_ms: None,
        error_summary: safe_error_summary(reason),
        ..item.clone()
    }
}

fn new_session_state(
    request: &DaemonPtyStartRequest,
    daemon_state: BackgroundPtyState,
) -> DaemonSessionState {
    let started_at_ms = crate::session_history::now_ms();
    let checkpoint = DaemonSessionCheckpoint {
        session_id: request.session_id.clone(),
        daemon_session_id: request.session_id.clone(),
        daemon_id: request.daemon_id.clone().unwrap_or_default(),
        title: request.title.clone(),
        tool_id: request.tool_id.clone(),
        tool_name: request.tool_name.clone(),
        project_path: request.checkpoint_project_path.clone(),
        worktree_id: request.worktree_id.clone(),
        cli_session_id: request.cli_session_id.clone(),
        daemon_pid: None,
        created_at_ms: started_at_ms.max(1),
        output_offset: 0,
        lifecycle_started_at_ms: started_at_ms.max(1),
        lifecycle_ended_at_ms: None,
        lifecycle_state: if daemon_state == BackgroundPtyState::Exited {
            DaemonCheckpointLifecycle::Exited
        } else {
            DaemonCheckpointLifecycle::Running
        },
        error_summary: None,
    };
    new_session_state_from_checkpoint(checkpoint, daemon_state, request.project_path.clone())
}

fn new_session_state_from_checkpoint(
    checkpoint: DaemonSessionCheckpoint,
    daemon_state: BackgroundPtyState,
    project_path: String,
) -> DaemonSessionState {
    DaemonSessionState {
        info: SessionInfo {
            id: checkpoint.session_id.clone(),
            tool_id: checkpoint.tool_id.clone(),
            tool_name: checkpoint.tool_name.clone(),
            project_path,
            title: checkpoint.title.clone(),
            cli_session_id: checkpoint.cli_session_id.clone(),
            schedule_task_available: Some(false),
            daemon_failure_reason: checkpoint.error_summary.clone(),
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
        },
        local_status: if daemon_state == BackgroundPtyState::Exited {
            LocalStatus::Exited
        } else {
            LocalStatus::Running
        },
        daemon_state,
        output: DaemonOutputBuffer::default(),
        decoder: Utf8Stream::default(),
        raw_offset: 0,
        input_blocked: false,
        exit_emitted: false,
        snapshot_trusted: true,
        checkpoint,
    }
}

fn should_list_live(state: &DaemonSessionState) -> bool {
    matches!(&state.local_status, LocalStatus::Failed(_))
        || (!matches!(&state.local_status, LocalStatus::Exited)
            && state.daemon_state != BackgroundPtyState::Exited)
}

fn mark_failed_state(state: &mut DaemonSessionState, reason: &str) {
    state.local_status = LocalStatus::Failed(reason.to_string());
    state.daemon_state = BackgroundPtyState::StopFailed;
    state.input_blocked = true;
    state.info.schedule_task_available = Some(false);
    state.info.daemon_failure_reason = Some(reason.to_string());
    state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::StopFailed;
    state.checkpoint.error_summary = safe_error_summary(reason);
    state.checkpoint.output_offset = state.raw_offset;
    state.snapshot_trusted = false;
}

fn mark_unresolved_stop(session: &Arc<DaemonSession>, reason: &str) {
    session.revoke_schedule();
    let Ok(mut state) = session.shared.state.lock() else {
        return;
    };
    if matches!(&state.local_status, LocalStatus::Exited) {
        return;
    }
    state.local_status = LocalStatus::Failed(reason.to_string());
    state.daemon_state = BackgroundPtyState::StopFailed;
    state.input_blocked = true;
    state.info.schedule_task_available = Some(false);
    state.snapshot_trusted = false;
    state.info.daemon_failure_reason = Some(reason.to_string());
    state.info.replay_gap = Some(true);
    state.info.reattach_notice = Some(format!(
        "后台停止已确认，但最终快照身份或回放窗口不可信；未伪造退出，尾部输出完整性未知（{reason}）"
    ));
    state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::Unknown;
    state.checkpoint.lifecycle_ended_at_ms = None;
    state.checkpoint.error_summary = safe_error_summary(reason);
    state.checkpoint.output_offset = state.checkpoint.output_offset.max(state.raw_offset);
    session.shared.changed.notify_all();
}

fn apply_checkpoint_identity(
    state: &mut DaemonSessionState,
    daemon: Option<&BackgroundPtySession>,
) {
    let Some(daemon) = daemon else {
        return;
    };
    state.checkpoint.daemon_pid = daemon.pid;
    state.checkpoint.created_at_ms = daemon.created_at_ms;
    state.checkpoint.lifecycle_started_at_ms = daemon.created_at_ms;
    state.raw_offset = state.raw_offset.max(daemon.offset);
    state.checkpoint.output_offset = state.raw_offset;
}

fn local_snapshot(state: &DaemonSessionState, running: bool) -> SessionSnapshot {
    SessionSnapshot {
        data: state.output.data.clone(),
        offset: state.output.end_offset,
        running,
        input_blocked: state.input_blocked,
        reattached: state.info.reattached,
        replay_gap: state.info.replay_gap,
        reattach_notice: state.info.reattach_notice.clone(),
    }
}

fn append_output(state: &mut DaemonSessionState, text: &str) {
    if text.is_empty() {
        return;
    }
    state.output.end_offset = state.output.end_offset.saturating_add(text.len() as u64);
    state.output.data.push_str(text);
    trim_buffer_front(&mut state.output.data, MAX_BUFFER_CHARS);
}

fn daemon_ids_equal(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (left, right) in left.iter().zip(right) {
        difference |= left ^ right;
    }
    difference == 0
}

fn validate_stopped_identity(
    item: &DaemonSessionCheckpoint,
    stopped: &BackgroundPtySession,
) -> Result<(), String> {
    let Some(pid) = stopped.pid else {
        return Err("停止响应缺少 PID".to_string());
    };
    if stopped.session_id != item.daemon_session_id {
        return Err("停止响应 sessionId 与 checkpoint 不一致".to_string());
    }
    if stopped.state != BackgroundPtyState::Exited {
        return Err("停止响应未确认退出状态".to_string());
    }
    if item.daemon_pid != Some(pid) {
        return Err("停止响应 PID 与 checkpoint 不一致".to_string());
    }
    if stopped.created_at_ms != item.created_at_ms {
        return Err("停止响应 createdAtMs 与 checkpoint 不一致".to_string());
    }
    Ok(())
}

fn validate_exited_snapshot(
    item: &DaemonSessionCheckpoint,
    daemon: &BackgroundPtySession,
    snapshot: &BackgroundPtySnapshot,
) -> Result<(u64, Vec<u8>), String> {
    let session = &snapshot.session;
    if session.session_id != item.daemon_session_id
        || session.state != BackgroundPtyState::Exited
        || session.pid.is_none()
        || session.pid != daemon.pid
        || session.created_at_ms != daemon.created_at_ms
        || session.created_at_ms != item.created_at_ms
        || session.offset != daemon.offset
        || session.replay_start_offset != daemon.replay_start_offset
    {
        return Err("身份、状态或最终偏移不一致".to_string());
    }
    if session.offset < item.output_offset {
        return Err("最终偏移早于 checkpoint 偏移".to_string());
    }
    let bytes = decode_output_base64(&snapshot.output_base64)?;
    if bytes.len() != session.replay_bytes {
        return Err("回放长度与 replayBytes 不一致".to_string());
    }
    if session.replay_start_offset.checked_add(bytes.len() as u64) != Some(session.offset) {
        return Err("回放窗口与最终偏移不一致".to_string());
    }
    Ok((session.offset, bytes))
}

fn skip_leading_continuation(bytes: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < bytes.len() && (bytes[start] & 0xc0) == 0x80 {
        start += 1;
    }
    &bytes[start..]
}

fn prepare_command(binary: &Path, args: Vec<String>) -> (String, Vec<String>) {
    let clean_binary = strip_windows_verbatim(binary);
    if is_windows_batch(&clean_binary) {
        let mut wrapped = vec![
            "/D".to_string(),
            "/C".to_string(),
            clean_binary.to_string_lossy().into_owned(),
        ];
        wrapped.extend(args);
        (
            windows_cmd_executable().to_string_lossy().into_owned(),
            wrapped,
        )
    } else {
        (clean_binary.to_string_lossy().into_owned(), args)
    }
}

fn decode_rpc_result<T: for<'de> Deserialize<'de>>(
    value: Value,
    expected_kind: &str,
) -> Result<T, String> {
    if value.get("kind").and_then(Value::as_str) != Some(expected_kind) {
        return Err(format!("daemon 响应类型无效（期望 {expected_kind}）"));
    }
    serde_json::from_value(
        value
            .get("value")
            .cloned()
            .ok_or_else(|| "daemon 响应缺少 value".to_string())?,
    )
    .map_err(|error| format!("daemon 响应无效：{error}"))
}

fn decode_output_base64(value: &str) -> Result<Vec<u8>, String> {
    BASE64
        .decode(value)
        .map_err(|error| format!("后台 PTY 输出 base64 无效：{error}"))
}

fn is_exited_subscription_error(error: &DaemonPtyStreamError) -> bool {
    error.rpc_code.as_deref() == Some("SESSION_EXITED") || error.message.contains("已退出")
}

fn is_session_gone_error(error: &str) -> bool {
    error.contains("SESSION_EXITED")
        || error.contains("已退出")
        || error.contains("已结束")
        || error.contains("NOT_FOUND")
        || error.contains("不存在")
}

fn split_input_utf8(data: &str, limit: usize) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    while start < data.len() {
        let mut end = (start + limit).min(data.len());
        while end > start && !data.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = data[start..]
                .char_indices()
                .nth(1)
                .map(|(index, _)| start + index)
                .unwrap_or(data.len());
        }
        result.push(&data[start..end]);
        start = end;
    }
    result
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputEventParams {
    session_id: String,
    subscription_id: String,
    start_offset: u64,
    end_offset: u64,
    output_base64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExitEventParams {
    session_id: String,
    subscription_id: String,
    session: BackgroundPtySession,
}

struct NullSessionEventSink;

impl SessionEventSink for NullSessionEventSink {
    fn emit_output(&self, _session_id: &str, _event: SessionOutput) {}

    fn emit_exit(&self, _session_id: &str, _event: SessionExit) {}
}

fn run_subscription(
    session_id: String,
    subscription_id: String,
    mut stream: Box<dyn DaemonPtyStream>,
    session: Arc<DaemonSession>,
    owner: DaemonPtySessions,
    sink: Arc<dyn SessionEventSink>,
) {
    loop {
        if session.stop.load(Ordering::SeqCst) {
            stream.close();
            return;
        }
        match stream.receive() {
            Ok(None) => continue,
            Ok(Some(event)) if event.method == protocol::BACKGROUND_PTY_OUTPUT => {
                if let Err(failure) =
                    apply_output_event(&session, &sink, &session_id, &subscription_id, event.params)
                {
                    fail_session(&session, &owner, &sink, &session_id, failure);
                    return;
                }
                owner.schedule_checkpoint();
            }
            Ok(Some(event)) if event.method == protocol::BACKGROUND_PTY_EXIT => {
                match apply_exit_event(&session, &sink, &session_id, &subscription_id, event.params)
                {
                    Ok(()) => {
                        if let Err(error) = owner.persist_checkpoint() {
                            eprintln!(
                                "AgentTerm could not persist daemon PTY exit checkpoint: {error}"
                            );
                        }
                        return;
                    }
                    Err(failure) => {
                        fail_session(&session, &owner, &sink, &session_id, failure);
                        return;
                    }
                }
            }
            Ok(Some(_)) => continue,
            Err(error) => {
                if session.stop.load(Ordering::SeqCst) {
                    return;
                }
                fail_session(&session, &owner, &sink, &session_id, error.into());
                return;
            }
        }
    }
}

fn wait_for_subscription_finish(session: &DaemonSession) -> Result<(), String> {
    let deadline = Instant::now() + STOP_DRAIN_TIMEOUT;
    let mut state = session
        .shared
        .state
        .lock()
        .map_err(|_| "无法等待后台 PTY 订阅线程收敛".to_string())?;
    while !session.thread_finished.load(Ordering::Acquire) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(
                "等待后台 PTY 订阅线程排空输出超时；未写入退出 checkpoint，需核实".to_string(),
            );
        }
        let (next, wait_result) = session
            .shared
            .changed
            .wait_timeout(state, remaining)
            .map_err(|_| "等待后台 PTY 订阅线程收敛时状态锁中断".to_string())?;
        state = next;
        if wait_result.timed_out() && !session.thread_finished.load(Ordering::Acquire) {
            return Err(
                "等待后台 PTY 订阅线程排空输出超时；未写入退出 checkpoint，需核实".to_string(),
            );
        }
    }
    drop(state);
    let handle = match session.thread.lock() {
        Ok(mut slot) => slot.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    };
    if let Some(handle) = handle
        && handle.join().is_err()
    {
        if let Ok(mut state) = session.shared.state.lock()
            && matches!(&state.local_status, LocalStatus::Running)
        {
            mark_failed_state(&mut state, "后台 PTY 输出线程异常退出");
            state.exit_emitted = true;
            session.shared.changed.notify_all();
        }
        return Err("后台 PTY 输出线程异常退出；后台状态待核实".to_string());
    }
    Ok(())
}

fn apply_output_event(
    session: &DaemonSession,
    sink: &Arc<dyn SessionEventSink>,
    expected_session_id: &str,
    expected_subscription_id: &str,
    params: Value,
) -> Result<(), StreamFailure> {
    let params: OutputEventParams = serde_json::from_value(params)
        .map_err(|error| stream_failure(format!("后台 PTY 输出事件无效：{error}"), false))?;
    if params.session_id != expected_session_id
        || params.subscription_id != expected_subscription_id
    {
        return Err(stream_failure("后台 PTY 输出事件标识不匹配", false));
    }
    let bytes = decode_output_base64(&params.output_base64)
        .map_err(|error| stream_failure(error, false))?;
    if params.end_offset.checked_sub(params.start_offset) != Some(bytes.len() as u64) {
        return Err(stream_failure("后台 PTY 输出事件长度与偏移不一致", true));
    }
    let event = {
        let mut state = session
            .shared
            .state
            .lock()
            .map_err(|_| stream_failure("后台 PTY 会话状态暂时不可用", false))?;
        if !matches!(&state.local_status, LocalStatus::Running) {
            return Err(stream_failure("后台 PTY 会话退出后仍收到输出事件", false));
        }
        if params.start_offset != state.raw_offset {
            return Err(stream_failure(
                format!(
                    "输出偏移不连续（期望 {}，实际 {}）；未自动重置或重订阅",
                    state.raw_offset, params.start_offset
                ),
                true,
            ));
        }
        let text = state.decoder.push(&bytes);
        state.raw_offset = params.end_offset;
        append_output(&mut state, &text);
        state.checkpoint.output_offset = state.raw_offset;
        let event = if text.is_empty() {
            None
        } else {
            Some(SessionOutput {
                data: text,
                end_offset: state.output.end_offset,
            })
        };
        session.shared.changed.notify_all();
        event
    };
    if let Some(event) = event {
        sink.emit_output(expected_session_id, event);
    }
    Ok(())
}

fn apply_exit_event(
    session: &DaemonSession,
    sink: &Arc<dyn SessionEventSink>,
    expected_session_id: &str,
    expected_subscription_id: &str,
    params: Value,
) -> Result<(), StreamFailure> {
    let params: ExitEventParams = serde_json::from_value(params)
        .map_err(|error| stream_failure(format!("后台 PTY 退出事件无效：{error}"), false))?;
    if params.session_id != expected_session_id
        || params.subscription_id != expected_subscription_id
        || params.session.session_id != expected_session_id
    {
        return Err(stream_failure("后台 PTY 退出事件标识不匹配", false));
    }
    if params.session.state != BackgroundPtyState::Exited {
        return Err(stream_failure("后台 PTY 退出事件状态无效", false));
    }
    session.revoke_schedule();
    let reason = daemon_exit_reason(&params.session);
    let (tail_event, output_bytes, ended_at_ms) = {
        let mut state = session
            .shared
            .state
            .lock()
            .map_err(|_| stream_failure("后台 PTY 会话状态暂时不可用", false))?;
        if params.session.offset != state.raw_offset {
            return Err(stream_failure(
                format!(
                    "退出前输出偏移不连续（期望 {}，退出快照 {}）；未跳过或重置字节",
                    state.raw_offset, params.session.offset
                ),
                true,
            ));
        }
        let tail = state.decoder.finish();
        append_output(&mut state, &tail);
        state.daemon_state = BackgroundPtyState::Exited;
        state.local_status = LocalStatus::Exited;
        state.input_blocked = true;
        state.exit_emitted = true;
        state.info.schedule_task_available = Some(false);
        state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::Exited;
        let ended_at_ms =
            crate::session_history::now_ms().max(state.checkpoint.lifecycle_started_at_ms);
        state.checkpoint.lifecycle_ended_at_ms = Some(ended_at_ms);
        state.checkpoint.error_summary = None;
        state.checkpoint.output_offset = params.session.offset;
        session.shared.changed.notify_all();
        let tail_event = if tail.is_empty() {
            None
        } else {
            Some(SessionOutput {
                data: tail,
                end_offset: state.output.end_offset,
            })
        };
        (tail_event, state.output.end_offset, ended_at_ms)
    };
    if let Some(event) = tail_event {
        sink.emit_output(expected_session_id, event);
    }
    sink.emit_exit(
        expected_session_id,
        SessionExit {
            id: expected_session_id.to_string(),
            reason: reason.clone(),
        },
    );
    sink.record_history_end(
        expected_session_id,
        &reason,
        Some(output_bytes),
        Some(ended_at_ms),
    );
    Ok(())
}

fn fail_session(
    session: &DaemonSession,
    owner: &DaemonPtySessions,
    sink: &Arc<dyn SessionEventSink>,
    session_id: &str,
    failure: StreamFailure,
) {
    session.revoke_schedule();
    let tail_event = {
        let Ok(mut state) = session.shared.state.lock() else {
            return;
        };
        if matches!(&state.local_status, LocalStatus::Exited) || state.exit_emitted {
            return;
        }
        let tail = state.decoder.finish();
        append_output(&mut state, &tail);
        state.local_status = LocalStatus::Failed(failure.message.clone());
        state.info.schedule_task_available = Some(false);
        state.info.daemon_failure_reason = Some(failure.message.clone());
        state.input_blocked = true;
        state.exit_emitted = true;
        state.snapshot_trusted = false;
        state.checkpoint.lifecycle_state = DaemonCheckpointLifecycle::StopFailed;
        state.checkpoint.error_summary = safe_error_summary(&failure.message);
        state.checkpoint.output_offset = state.raw_offset;
        session.shared.changed.notify_all();
        if tail.is_empty() {
            None
        } else {
            Some(SessionOutput {
                data: tail,
                end_offset: state.output.end_offset,
            })
        }
    };
    if let Some(event) = tail_event {
        sink.emit_output(session_id, event);
    }
    let reason = if failure.overflow {
        format!(
            "后台 PTY 输出流已显式失败（未自动重置、重订阅或跳过字节）：{}；请核实并停止会话",
            failure.message
        )
    } else {
        format!(
            "后台 PTY 输出流已断开：{}；请核实并停止会话",
            failure.message
        )
    };
    sink.emit_exit(
        session_id,
        SessionExit {
            id: session_id.to_string(),
            reason,
        },
    );
    let _ = owner.backend.rpc(
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        json!({ "sessionId": session_id }),
    );
    if let Err(error) = owner.persist_checkpoint() {
        eprintln!("AgentTerm could not persist failed daemon checkpoint: {error}");
    }
}

fn daemon_exit_reason(session: &BackgroundPtySession) -> String {
    match session.exit_reason.as_deref() {
        Some("stopped") => "已停止".to_string(),
        Some("daemon shutdown") => "daemon 已停止".to_string(),
        Some("exited") => session
            .exit_code
            .map(|code| format!("exit code: {code}"))
            .unwrap_or_else(|| "进程已结束".to_string()),
        Some(other) if !other.trim().is_empty() => other.to_string(),
        _ => session
            .exit_code
            .map(|code| format!("exit code: {code}"))
            .unwrap_or_else(|| "进程已结束".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver, Sender};

    use crate::schedule_mcp::{ScheduleMcp, ScheduleSessionGuard};
    use agentterm_core::protocol::{BackgroundPtyInputResult, RpcResult};

    type FakeStreamEvent = Result<Option<RpcEvent>, DaemonPtyStreamError>;

    fn schedule_mcp_for_test(port: u16, agy_config_path: Option<PathBuf>) -> ScheduleMcp {
        let mcp = ScheduleMcp::default();
        mcp.configure_sessions_for_test(port, agy_config_path)
            .unwrap();
        mcp
    }

    fn attach_schedule(
        mcp: &ScheduleMcp,
        request: &mut DaemonPtyStartRequest,
        tool_id: &str,
    ) -> String {
        let bridge = mcp
            .issue_session(
                &request.session_id,
                &request.checkpoint_project_path,
                tool_id,
                None,
            )
            .unwrap();
        request.tool_id = tool_id.to_string();
        request.args = bridge.command_args(tool_id).unwrap();
        let token = bridge.token().to_string();
        request.schedule = Some(DaemonScheduleBinding::new(
            token.clone(),
            ScheduleSessionGuard::new(mcp.handle(), &request.session_id),
        ));
        token
    }

    #[derive(Clone)]
    struct RecordedHistoryEnd {
        session_id: String,
        reason: String,
        output_bytes: Option<u64>,
        ended_at_ms: Option<u64>,
    }

    struct RecordingSink {
        outputs: Mutex<Vec<SessionOutput>>,
        exits: Mutex<Vec<SessionExit>>,
        history_starts: Mutex<Vec<DaemonSessionCheckpoint>>,
        history_ends: Mutex<Vec<RecordedHistoryEnd>>,
    }

    impl RecordingSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                outputs: Mutex::new(Vec::new()),
                exits: Mutex::new(Vec::new()),
                history_starts: Mutex::new(Vec::new()),
                history_ends: Mutex::new(Vec::new()),
            })
        }

        fn outputs(&self) -> Vec<SessionOutput> {
            self.outputs.lock().unwrap().clone()
        }

        fn exits(&self) -> Vec<SessionExit> {
            self.exits.lock().unwrap().clone()
        }

        fn history_starts(&self) -> Vec<DaemonSessionCheckpoint> {
            self.history_starts.lock().unwrap().clone()
        }

        fn history_ends(&self) -> Vec<RecordedHistoryEnd> {
            self.history_ends.lock().unwrap().clone()
        }
    }

    impl SessionEventSink for RecordingSink {
        fn emit_output(&self, _session_id: &str, event: SessionOutput) {
            self.outputs.lock().unwrap().push(event);
        }

        fn emit_exit(&self, _session_id: &str, event: SessionExit) {
            self.exits.lock().unwrap().push(event);
        }

        fn record_history_start(&self, checkpoint: &DaemonSessionCheckpoint) {
            self.history_starts.lock().unwrap().push(checkpoint.clone());
        }

        fn record_history_end(
            &self,
            session_id: &str,
            reason: &str,
            output_bytes: Option<u64>,
            ended_at_ms: Option<u64>,
        ) {
            self.history_ends.lock().unwrap().push(RecordedHistoryEnd {
                session_id: session_id.to_string(),
                reason: reason.to_string(),
                output_bytes,
                ended_at_ms,
            });
        }
    }

    struct FakeStream {
        receiver: Receiver<FakeStreamEvent>,
    }

    impl DaemonPtyStream for FakeStream {
        fn receive(&mut self) -> FakeStreamEvent {
            match self.receiver.recv_timeout(Duration::from_millis(20)) {
                Ok(result) => result,
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Closed,
                    "测试输出流已关闭",
                )),
            }
        }

        fn close(&mut self) {}
    }

    struct SessionFixture<'a> {
        session_id: &'a str,
        state: BackgroundPtyState,
        pid: u32,
        created_at_ms: u64,
        output_offset: u64,
        replay_start_offset: u64,
        replay: &'a [u8],
    }

    struct FakeBackend {
        capability: Result<String, String>,
        capability_calls: AtomicU64,
        schedule_token_capability: Mutex<Option<Result<String, String>>>,
        subsequent_capability: Mutex<Option<Result<String, String>>>,
        subscribe_daemon_id: String,
        initial_output: Mutex<Vec<u8>>,
        reset_required: bool,
        subscribe_error: Mutex<Option<DaemonPtyStreamError>>,
        start_response_session_id: Mutex<Option<String>>,
        snapshot_response_session_id: Mutex<Option<String>>,
        rpc_errors: Mutex<Vec<(String, String)>>,
        calls: Mutex<Vec<(String, Value)>>,
        event_senders: Mutex<Vec<Sender<FakeStreamEvent>>>,
        snapshot_state: Mutex<BackgroundPtySession>,
        list_override: Mutex<Option<Vec<BackgroundPtySession>>>,
        corrupt_subscription_length: bool,
    }

    impl FakeBackend {
        fn new(initial_output: Vec<u8>) -> Arc<Self> {
            Arc::new(Self {
                capability: Ok("daemon-test".to_string()),
                capability_calls: AtomicU64::new(0),
                schedule_token_capability: Mutex::new(None),
                subsequent_capability: Mutex::new(None),
                subscribe_daemon_id: "daemon-test".to_string(),
                initial_output: Mutex::new(initial_output),
                reset_required: false,
                subscribe_error: Mutex::new(None),
                start_response_session_id: Mutex::new(None),
                snapshot_response_session_id: Mutex::new(None),
                rpc_errors: Mutex::new(Vec::new()),
                calls: Mutex::new(Vec::new()),
                event_senders: Mutex::new(Vec::new()),
                snapshot_state: Mutex::new(synthetic_session("pty-fake", 0)),
                list_override: Mutex::new(None),
                corrupt_subscription_length: false,
            })
        }

        fn calls(&self) -> Vec<(String, Value)> {
            self.calls.lock().unwrap().clone()
        }

        fn send_event(&self, event: FakeStreamEvent) {
            let sender = self.event_senders.lock().unwrap().last().cloned();
            sender
                .expect("PTY subscription sender")
                .send(event)
                .expect("send fake PTY event");
        }

        fn subscribe_count(&self) -> usize {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(method, _)| method == protocol::BACKGROUND_PTY_SUBSCRIBE)
                .count()
        }

        fn fail_next_rpc(&self, method: &str, error: &str) {
            self.rpc_errors
                .lock()
                .unwrap()
                .push((method.to_string(), error.to_string()));
        }

        fn take_rpc_error(&self, method: &str) -> Option<String> {
            let mut errors = self.rpc_errors.lock().unwrap();
            let index = errors.iter().position(|(name, _)| name == method)?;
            Some(errors.remove(index).1)
        }

        fn set_snapshot_state(&self, state: BackgroundPtyState, offset: u64) {
            let mut snapshot = self.snapshot_state.lock().unwrap();
            snapshot.state = state;
            snapshot.offset = offset;
        }

        fn configure_session(&self, fixture: SessionFixture<'_>) {
            let mut session = self.snapshot_state.lock().unwrap();
            *session = synthetic_session_with_replay(
                fixture.session_id,
                fixture.output_offset,
                fixture.replay.len(),
            );
            session.state = fixture.state;
            session.pid = Some(fixture.pid);
            session.created_at_ms = fixture.created_at_ms;
            session.replay_start_offset = fixture.replay_start_offset;
            session.replay_bytes = fixture.replay.len();
        }

        fn set_list_override(&self, sessions: Option<Vec<BackgroundPtySession>>) {
            *self.list_override.lock().unwrap() = sessions;
        }
    }

    impl DaemonPtyBackend for FakeBackend {
        fn ensure_capability(&self) -> Result<String, String> {
            if self.capability_calls.fetch_add(1, Ordering::SeqCst) > 0
                && let Some(capability) = self.subsequent_capability.lock().unwrap().take()
            {
                return capability;
            }
            self.capability.clone()
        }

        fn ensure_schedule_token_capability(&self) -> Result<String, String> {
            if let Some(capability) = self.schedule_token_capability.lock().unwrap().clone() {
                return capability;
            }
            self.ensure_capability()
        }

        fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
            self.calls
                .lock()
                .unwrap()
                .push((method.to_string(), params.clone()));
            if let Some(error) = self.take_rpc_error(method) {
                return Err(error);
            }
            match method {
                protocol::BACKGROUND_PTY_START => {
                    let session_id = params["sessionId"].as_str().unwrap_or("pty-fake");
                    self.snapshot_state.lock().unwrap().session_id = session_id.to_string();
                    let response_id = self
                        .start_response_session_id
                        .lock()
                        .unwrap()
                        .clone()
                        .unwrap_or_else(|| session_id.to_string());
                    Ok(
                        RpcResult::BackgroundPtySession(synthetic_session(&response_id, 0))
                            .into_value(),
                    )
                }
                protocol::BACKGROUND_PTY_SNAPSHOT => {
                    let mut session = self.snapshot_state.lock().unwrap().clone();
                    if let Some(session_id) =
                        self.snapshot_response_session_id.lock().unwrap().clone()
                    {
                        session.session_id = session_id;
                    }
                    let output = self.initial_output.lock().unwrap();
                    let snapshot = BackgroundPtySnapshot {
                        session,
                        output_base64: BASE64.encode(output.as_slice()),
                    };
                    Ok(RpcResult::BackgroundPtySnapshot(snapshot).into_value())
                }
                protocol::BACKGROUND_PTY_LIST => {
                    let sessions = self
                        .list_override
                        .lock()
                        .unwrap()
                        .clone()
                        .unwrap_or_else(|| vec![self.snapshot_state.lock().unwrap().clone()]);
                    Ok(RpcResult::BackgroundPtySessions(sessions).into_value())
                }
                protocol::BACKGROUND_PTY_INPUT => {
                    Ok(RpcResult::BackgroundPtyInput(BackgroundPtyInputResult {
                        session: self.snapshot_state.lock().unwrap().clone(),
                        bytes_written: params["data"].as_str().unwrap_or("").len(),
                    })
                    .into_value())
                }
                protocol::BACKGROUND_PTY_RESIZE
                | protocol::BACKGROUND_PTY_BLOCK_INPUT
                | protocol::BACKGROUND_PTY_STOP => Ok(RpcResult::BackgroundPtySession(
                    self.snapshot_state.lock().unwrap().clone(),
                )
                .into_value()),
                protocol::BACKGROUND_PTY_FORGET => Ok(RpcResult::Empty.into_value()),
                _ => Err(format!("unexpected fake RPC {method}")),
            }
        }

        fn subscribe(
            &self,
            session_id: &str,
            after_offset: u64,
        ) -> Result<SubscribedDaemonPty, DaemonPtyStreamError> {
            self.calls.lock().unwrap().push((
                protocol::BACKGROUND_PTY_SUBSCRIBE.to_string(),
                json!({ "afterOffset": after_offset }),
            ));
            if let Some(error) = self.subscribe_error.lock().unwrap().take() {
                return Err(error);
            }
            let (sender, receiver) = mpsc::channel();
            self.event_senders.lock().unwrap().push(sender);
            let mut session = self.snapshot_state.lock().unwrap().clone();
            session.session_id = session_id.to_string();
            let replay_start = session.replay_start_offset;
            let reset_required = self.reset_required || after_offset < replay_start;
            let initial_output = self.initial_output.lock().unwrap();
            let bytes = if reset_required {
                initial_output.clone()
            } else {
                let start = after_offset.saturating_sub(replay_start) as usize;
                initial_output.get(start..).unwrap_or(&[]).to_vec()
            };
            let output_end_offset = if self.corrupt_subscription_length {
                session.offset.saturating_add(1)
            } else {
                session.offset
            };
            let output_start_offset = output_end_offset.saturating_sub(bytes.len() as u64);
            let subscription = BackgroundPtySubscription {
                subscription_id: "pty-sub-fake".to_string(),
                session,
                output_base64: BASE64.encode(&bytes),
                requested_offset: Some(after_offset),
                output_start_offset,
                output_end_offset,
                reset_required,
            };
            Ok(SubscribedDaemonPty {
                daemon_id: self.subscribe_daemon_id.clone(),
                subscription,
                stream: Box::new(FakeStream { receiver }),
            })
        }
    }

    fn synthetic_session_with_replay(
        session_id: &str,
        offset: u64,
        replay_bytes: usize,
    ) -> BackgroundPtySession {
        BackgroundPtySession {
            session_id: session_id.to_string(),
            state: BackgroundPtyState::Running,
            pid: Some(42),
            rows: 24,
            cols: 80,
            offset,
            replay_start_offset: 0,
            replay_bytes,
            input_blocked: false,
            exit_code: None,
            exit_reason: None,
            stop_error: None,
            created_at_ms: 1,
        }
    }

    fn synthetic_session(session_id: &str, offset: u64) -> BackgroundPtySession {
        synthetic_session_with_replay(session_id, offset, offset as usize)
    }

    fn start_request(session_id: &str) -> DaemonPtyStartRequest {
        let project_path = if cfg!(windows) {
            "E:\\project"
        } else {
            "/tmp/AgentTerm"
        };
        DaemonPtyStartRequest {
            session_id: session_id.to_string(),
            tool_id: "codex".to_string(),
            tool_name: "Codex".to_string(),
            checkpoint_project_path: project_path.to_string(),
            project_path: project_path.to_string(),
            cwd: std::path::PathBuf::from(project_path),
            binary: std::path::PathBuf::from("codex"),
            args: vec!["--sandbox".to_string(), "workspace-write".to_string()],
            rows: 24,
            cols: 80,
            cli_session_id: Some("cli-session-1".to_string()),
            title: Some("测试会话".to_string()),
            worktree_id: None,
            daemon_id: Some("daemon-test".to_string()),
            schedule: None,
        }
    }

    fn output_event(
        session_id: &str,
        subscription_id: &str,
        start_offset: u64,
        bytes: &[u8],
    ) -> RpcEvent {
        let end_offset = start_offset + bytes.len() as u64;
        RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_OUTPUT.to_string(),
            params: json!({
                "sessionId": session_id,
                "subscriptionId": subscription_id,
                "startOffset": start_offset,
                "endOffset": end_offset,
                "outputBase64": BASE64.encode(bytes),
            }),
        }
    }

    fn wait_until(condition: impl FnMut() -> bool) {
        wait_until_for(Duration::from_secs(2), condition);
    }

    fn checkpoint_writer_running(sessions: &DaemonPtySessions) -> bool {
        sessions.checkpoint_generation.load(Ordering::Acquire) & CHECKPOINT_WRITER_RUNNING != 0
    }

    fn wait_until_for(timeout: Duration, mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if condition() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("条件在超时前未满足");
    }

    static CHECKPOINT_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn checkpoint_store(label: &str) -> (DaemonCheckpointStore, PathBuf) {
        let directory = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "agentterm-daemon-reattach-{label}-{}-{}",
            std::process::id(),
            CHECKPOINT_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("daemon-sessions.json");
        let store = DaemonCheckpointStore::default();
        store.configure(path.clone()).unwrap();
        (store, path)
    }

    fn checkpoint_for(
        session_id: &str,
        daemon_pid: Option<u32>,
        created_at_ms: u64,
        output_offset: u64,
    ) -> DaemonSessionCheckpoint {
        DaemonSessionCheckpoint {
            session_id: session_id.to_string(),
            daemon_session_id: session_id.to_string(),
            daemon_id: "daemon-test".to_string(),
            title: Some("重附着测试".to_string()),
            tool_id: "codex".to_string(),
            tool_name: "Codex".to_string(),
            project_path: if cfg!(windows) {
                "E:\\AgentTerm"
            } else {
                "/tmp/AgentTerm"
            }
            .to_string(),
            worktree_id: None,
            cli_session_id: Some("cli-session-1".to_string()),
            daemon_pid,
            created_at_ms,
            output_offset,
            lifecycle_started_at_ms: created_at_ms,
            lifecycle_ended_at_ms: None,
            lifecycle_state: DaemonCheckpointLifecycle::Running,
            error_summary: None,
        }
    }

    fn launch_path() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from("E:\\AgentTerm\\worktree")
        } else {
            PathBuf::from("/tmp/AgentTerm/worktree")
        }
    }

    fn fast_exit_backend() -> Arc<FakeBackend> {
        let backend = FakeBackend::new(b"hello".to_vec());
        *backend.subscribe_error.lock().unwrap() = Some(DaemonPtyStreamError {
            kind: DaemonPtyStreamErrorKind::Rpc,
            message: "后台 PTY 会话已退出".to_string(),
            rpc_code: Some("SESSION_EXITED".to_string()),
        });
        {
            let mut snapshot = backend.snapshot_state.lock().unwrap();
            snapshot.state = BackgroundPtyState::Exited;
            snapshot.offset = 5;
            snapshot.replay_bytes = 5;
            snapshot.exit_code = Some(0);
            snapshot.exit_reason = Some("exited".to_string());
        }
        backend
    }

    fn assert_fast_exit_rejected(backend: Arc<FakeBackend>, expected_error: &str) {
        let (store, _) = checkpoint_store("fast-exit-rejected");
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        let error = sessions
            .start_with_sink(start_request("session-fast-exit"), sink.clone())
            .unwrap_err();
        assert!(error.contains(expected_error), "{error}");
        assert!(!sessions.contains("session-fast-exit"));
        assert!(sink.history_starts().is_empty());
        assert!(sink.history_ends().is_empty());
        assert!(store.snapshot().unwrap().1.is_empty());
        let methods = backend
            .calls()
            .into_iter()
            .map(|(method, _)| method)
            .collect::<Vec<_>>();
        for expected_method in [
            protocol::BACKGROUND_PTY_BLOCK_INPUT,
            protocol::BACKGROUND_PTY_STOP,
            protocol::BACKGROUND_PTY_FORGET,
        ] {
            assert!(
                methods
                    .iter()
                    .any(|method| method.as_str() == expected_method),
                "缺少清理调用 {expected_method}"
            );
        }
    }

    #[test]
    fn daemon_switch_is_default_on_and_can_be_disabled_explicitly() {
        assert!(daemon_reattach_gate(None).unwrap());
        assert!(daemon_reattach_gate(Some("")).unwrap());
        assert!(daemon_reattach_gate(Some("1")).unwrap());
        assert!(daemon_reattach_gate(Some(" TRUE ")).unwrap());
        assert!(!daemon_reattach_gate(Some("0")).unwrap());
        assert!(!daemon_reattach_gate(Some("false")).unwrap());
        assert!(!daemon_reattach_gate(Some(" FALSE ")).unwrap());
        for invalid in ["yes", "2", "on"] {
            assert!(daemon_reattach_gate(Some(invalid)).is_err());
        }
    }

    #[test]
    fn acp_and_unknown_tools_never_route_to_daemon() {
        assert!(!route_through_daemon("dsh").unwrap());
        assert!(!route_through_daemon("unknown").unwrap());
    }

    #[test]
    fn input_chunks_respect_utf8_boundaries_and_daemon_limit() {
        let text = format!("你a🚀{}", "好".repeat(MAX_INPUT_REQUEST_BYTES));
        let chunks = split_input_utf8(&text, MAX_INPUT_REQUEST_BYTES);
        assert!(chunks.len() >= 2);
        assert!(
            chunks
                .iter()
                .all(|chunk| !chunk.is_empty() && chunk.len() <= MAX_INPUT_REQUEST_BYTES)
        );
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn capability_missing_fails_without_starting_or_falling_back() {
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().capability = Err("缺少 pty/direct".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let mcp = schedule_mcp_for_test(43216, None);
        let mut request = start_request("pty-no-capability");
        attach_schedule(&mcp, &mut request, "codex");
        let error = sessions.start_with_sink(request, sink).unwrap_err();
        assert!(error.contains("pty/direct"));
        assert!(backend.calls().is_empty());
        assert!(!mcp.has_session_for_test("pty-no-capability"));
    }

    #[test]
    fn schedule_token_capability_missing_revokes_binding_before_start() {
        let backend = FakeBackend::new(Vec::new());
        *backend.schedule_token_capability.lock().unwrap() =
            Some(Err("缺少 pty/scheduleToken".to_string()));
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let mcp = schedule_mcp_for_test(43220, None);
        let mut request = start_request("pty-no-schedule-capability");
        attach_schedule(&mcp, &mut request, "codex");

        let error = sessions
            .start_with_sink(request, RecordingSink::new())
            .unwrap_err();

        assert!(error.contains("pty/scheduleToken"));
        assert!(backend.calls().is_empty());
        assert!(!sessions.contains("pty-no-schedule-capability"));
        assert!(!mcp.has_session_for_test("pty-no-schedule-capability"));
    }

    #[test]
    fn daemon_start_without_schedule_token_does_not_require_schedule_token_capability() {
        let backend = FakeBackend::new(Vec::new());
        *backend.schedule_token_capability.lock().unwrap() =
            Some(Err("缺少 pty/scheduleToken".to_string()));
        let sessions = DaemonPtySessions::with_backend(backend.clone());

        let info = sessions
            .start_with_sink(start_request("session-legacy"), RecordingSink::new())
            .unwrap();

        assert_eq!(info.schedule_task_available, Some(false));
        let start_params = backend
            .calls()
            .into_iter()
            .find(|(method, _)| method == protocol::BACKGROUND_PTY_START)
            .expect("pty/start call")
            .1;
        assert!(start_params.get("scheduleToken").is_none());
    }

    #[test]
    fn daemon_live_start_reuses_schedule_bridge_args_and_reports_availability() {
        for tool_id in ["claude", "codex", "agy"] {
            let backend = FakeBackend::new(Vec::new());
            let sessions = DaemonPtySessions::with_backend(backend.clone());
            let agy_path = (tool_id == "agy").then(|| {
                let path = std::env::temp_dir().canonicalize().unwrap().join(format!(
                    "agentterm-daemon-schedule-agy-{}-{tool_id}.json",
                    std::process::id()
                ));
                std::fs::write(&path, "{}").unwrap();
                path
            });
            let mcp = schedule_mcp_for_test(43210, agy_path.clone());
            let session_id = format!("session-schedule-{tool_id}");
            let mut request = start_request(&session_id);
            let token = attach_schedule(&mcp, &mut request, tool_id);

            let info = sessions
                .start_with_sink(request, RecordingSink::new())
                .unwrap();
            assert_eq!(info.schedule_task_available, Some(true), "{tool_id}");
            let info_json = serde_json::to_value(&info).unwrap();
            assert_eq!(info_json["scheduleTaskAvailable"], true, "{tool_id}");
            assert!(!info_json.to_string().contains(&token));

            let start_params = backend
                .calls()
                .into_iter()
                .find(|(method, _)| method == protocol::BACKGROUND_PTY_START)
                .expect("pty/start call")
                .1;
            assert_eq!(start_params["scheduleToken"], token, "{tool_id}");
            let args = start_params["args"].as_array().expect("start args");
            assert!(
                !args
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|arg| arg.contains(&token)),
                "{tool_id} token leaked into argv"
            );
            if tool_id == "agy" {
                assert!(args.is_empty());
                let config = std::fs::read_to_string(agy_path.as_ref().unwrap()).unwrap();
                assert!(config.contains("\"agentterm_scheduler\""));
                assert!(config.contains("${AGENTTERM_SCHEDULE_TOKEN}"));
                assert!(!config.contains(&token));
            } else {
                assert!(
                    args.iter()
                        .filter_map(Value::as_str)
                        .any(|arg| arg.contains("AGENTTERM_SCHEDULE_TOKEN"))
                );
                assert!(
                    args.iter()
                        .filter_map(Value::as_str)
                        .any(|arg| arg.contains("http://127.0.0.1:43210/mcp"))
                );
            }

            assert!(mcp.has_session_for_test(&session_id));
            sessions.forget(&session_id).unwrap();
            assert!(!mcp.has_session_for_test(&session_id));
            if let Some(path) = agy_path {
                let after_forget: Value =
                    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
                assert!(
                    after_forget["mcpServers"]
                        .get("agentterm_scheduler")
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn daemon_start_without_schedule_token_stays_unavailable_and_omits_protocol_field() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let info = sessions
            .start_with_sink(start_request("session-no-schedule"), RecordingSink::new())
            .unwrap();
        assert_eq!(info.schedule_task_available, Some(false));
        let start_params = backend
            .calls()
            .into_iter()
            .find(|(method, _)| method == protocol::BACKGROUND_PTY_START)
            .expect("pty/start call")
            .1;
        assert!(start_params.get("scheduleToken").is_none());
        assert!(start_params.get("env").is_none());
    }

    #[test]
    fn daemon_schedule_token_is_never_persisted_in_checkpoint() {
        let (store, path) = checkpoint_store("schedule-token-not-persisted");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend);
        sessions.configure_checkpoint(store).unwrap();
        let mcp = schedule_mcp_for_test(43215, None);
        let mut request = start_request("session-schedule-checkpoint");
        let token = attach_schedule(&mcp, &mut request, "codex");
        sessions
            .start_with_sink(request, RecordingSink::new())
            .unwrap();

        let persisted = std::fs::read_to_string(path).unwrap();
        assert!(!persisted.contains(&token));
        assert!(!persisted.contains("scheduleToken"));
        assert!(!persisted.contains("AGENTTERM_SCHEDULE_TOKEN"));
        sessions.forget("session-schedule-checkpoint").unwrap();
    }

    #[test]
    fn subscription_daemon_id_mismatch_cleans_up_the_started_session() {
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().subscribe_daemon_id = "daemon-restarted".to_string();
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let error = sessions
            .start_with_sink(
                start_request("session-daemon-mismatch"),
                RecordingSink::new(),
            )
            .unwrap_err();
        assert!(error.contains("daemonId"));
        assert_eq!(backend.subscribe_count(), 1);
        assert!(
            backend
                .calls()
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_STOP)
        );
        assert!(!sessions.contains("session-daemon-mismatch"));
    }

    #[test]
    fn stream_events_decode_split_utf8_without_replacement_and_snapshot_stitches() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let info = sessions
            .start_with_sink(start_request("session-utf8"), sink.clone())
            .unwrap();
        assert_eq!(info.schedule_task_available, Some(false));
        assert!(info.daemon_failure_reason.is_none());
        assert_eq!(info.id, "session-utf8");
        let info_json = serde_json::to_value(&info).unwrap();
        assert_eq!(info_json["scheduleTaskAvailable"], serde_json::json!(false));
        assert!(info_json.get("daemonFailureReason").is_none());

        let text = "你好🚀";
        let bytes = text.as_bytes();
        backend.send_event(Ok(Some(output_event(
            "session-utf8",
            "pty-sub-fake",
            0,
            &bytes[..2],
        ))));
        backend.send_event(Ok(Some(output_event(
            "session-utf8",
            "pty-sub-fake",
            2,
            &bytes[2..],
        ))));
        wait_until(|| {
            sink.outputs()
                .iter()
                .map(|event| event.data.len())
                .sum::<usize>()
                == text.len()
        });
        let outputs = sink.outputs();
        assert_eq!(
            outputs
                .iter()
                .map(|event| event.data.as_str())
                .collect::<String>(),
            text
        );
        assert!(outputs.iter().all(|event| !event.data.contains('\u{FFFD}')));
        assert_eq!(outputs.last().unwrap().end_offset, text.len() as u64);

        backend.set_snapshot_state(BackgroundPtyState::Running, bytes.len() as u64);
        let snapshot = sessions.snapshot("session-utf8").unwrap().unwrap();
        assert_eq!(snapshot.data, text);
        assert_eq!(snapshot.offset, text.len() as u64);
        assert!(snapshot.running);
        assert!(
            backend
                .calls()
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_SNAPSHOT)
        );
    }

    #[test]
    fn coalesces_burst_output_checkpoints_and_flushes_exact_exit_offset() {
        let (store, _) = checkpoint_store("burst-checkpoint");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        let request = start_request("session-burst-checkpoint");
        sessions.start_with_sink(request, sink.clone()).unwrap();
        let (revision_before, _) = store.snapshot().unwrap();

        const EVENTS: u64 = 64;
        let burst_timeout = Duration::from_secs(10);
        let persist_guard = sessions.checkpoint_persist_guard.lock().unwrap();
        for offset in 0..EVENTS {
            backend.send_event(Ok(Some(output_event(
                "session-burst-checkpoint",
                "pty-sub-fake",
                offset,
                b"x",
            ))));
        }
        wait_until_for(burst_timeout, || sink.outputs().len() == EVENTS as usize);
        wait_until_for(burst_timeout, || {
            let generation = sessions.checkpoint_generation.load(Ordering::Acquire);
            (generation & !CHECKPOINT_WRITER_RUNNING) == EVENTS
        });
        assert!(checkpoint_writer_running(&sessions));
        drop(persist_guard);
        wait_until_for(burst_timeout, || {
            let persisted = store
                .snapshot()
                .ok()
                .and_then(|(_, saved)| saved.first().map(|item| item.output_offset))
                == Some(EVENTS);
            !checkpoint_writer_running(&sessions) && persisted
        });
        let (revision_after_burst, saved) = store.snapshot().unwrap();
        let coalesced_writes = revision_after_burst.saturating_sub(revision_before);
        assert!(coalesced_writes > 0);
        assert!(
            coalesced_writes < EVENTS / 4,
            "64 个突发输出应由同一个 writer 合并写盘，实际写入 {coalesced_writes} 次"
        );
        assert_eq!(saved[0].output_offset, EVENTS);
        assert_eq!(backend.subscribe_count(), 1);
        assert!(sink.exits().is_empty());

        let mut exited = synthetic_session("session-burst-checkpoint", EVENTS);
        exited.state = BackgroundPtyState::Exited;
        exited.exit_code = Some(0);
        exited.exit_reason = Some("exited".to_string());
        backend.send_event(Ok(Some(RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_EXIT.to_string(),
            params: json!({
                "sessionId": "session-burst-checkpoint",
                "subscriptionId": "pty-sub-fake",
                "session": exited,
            }),
        })));
        wait_until_for(burst_timeout, || sink.exits().len() == 1);
        wait_until_for(burst_timeout, || {
            store.snapshot().ok().is_some_and(|(_, saved)| {
                saved.first().is_some_and(|item| {
                    item.lifecycle_state == DaemonCheckpointLifecycle::Exited
                        && item.output_offset == EVENTS
                })
            })
        });
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert_eq!(saved[0].output_offset, EVENTS);
        assert_eq!(backend.subscribe_count(), 1);
    }

    #[test]
    fn initial_reset_required_fails_explicitly_and_stops_started_process() {
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().reset_required = true;
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let mcp = schedule_mcp_for_test(43217, None);
        let mut request = start_request("session-reset");
        attach_schedule(&mcp, &mut request, "codex");
        let error = sessions.start_with_sink(request, sink).unwrap_err();
        assert!(error.contains("重置"));
        assert_eq!(backend.subscribe_count(), 1);
        let cleanup_calls: Vec<_> = backend
            .calls()
            .into_iter()
            .filter(|(method, _)| {
                method == protocol::BACKGROUND_PTY_BLOCK_INPUT
                    || method == protocol::BACKGROUND_PTY_STOP
            })
            .map(|(method, _)| method)
            .collect();
        assert_eq!(
            cleanup_calls,
            vec![
                protocol::BACKGROUND_PTY_BLOCK_INPUT.to_string(),
                protocol::BACKGROUND_PTY_STOP.to_string(),
            ]
        );
        assert!(!sessions.contains("session-reset"));
        assert!(sessions.list_live().is_empty());
        assert!(!mcp.has_session_for_test("session-reset"));
    }

    #[test]
    fn mismatched_start_response_stops_the_actual_daemon_session() {
        let backend = FakeBackend::new(Vec::new());
        *backend.start_response_session_id.lock().unwrap() = Some("pty-actual-other".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let error = sessions
            .start_with_sink(start_request("session-requested"), RecordingSink::new())
            .unwrap_err();
        assert!(error.contains("标识不匹配"));
        let cleanup_sessions: Vec<_> = backend
            .calls()
            .into_iter()
            .filter(|(method, _)| {
                method == protocol::BACKGROUND_PTY_BLOCK_INPUT
                    || method == protocol::BACKGROUND_PTY_STOP
            })
            .map(|(_, params)| params["sessionId"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            cleanup_sessions,
            vec![
                "pty-actual-other".to_string(),
                "pty-actual-other".to_string()
            ]
        );
        assert!(!sessions.contains("session-requested"));
        assert!(!sessions.contains("pty-actual-other"));
    }

    #[test]
    fn unconfirmed_start_cleanup_retains_a_discoverable_untrusted_session() {
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().reset_required = true;
        backend.fail_next_rpc(
            protocol::BACKGROUND_PTY_STOP,
            "无法确认整个受管进程树退出（STOP_UNCONFIRMED）",
        );
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let mcp = schedule_mcp_for_test(43211, None);
        let mut request = start_request("session-cleanup-failed");
        attach_schedule(&mcp, &mut request, "codex");
        let error = sessions
            .start_with_sink(request, RecordingSink::new())
            .unwrap_err();
        assert!(error.contains("重置"));
        assert!(error.contains("清理未确认"));
        assert!(error.contains("快照不可信"));
        assert!(sessions.contains("session-cleanup-failed"));

        let listed = sessions.list_live();
        let failed = listed
            .iter()
            .find(|info| info.id == "session-cleanup-failed")
            .expect("failed cleanup session is discoverable");
        assert_eq!(failed.schedule_task_available, Some(false));
        assert!(
            failed
                .daemon_failure_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("清理未确认"))
        );
        assert!(!mcp.has_session_for_test("session-cleanup-failed"));

        let snapshot_error = sessions.snapshot("session-cleanup-failed").unwrap_err();
        assert!(snapshot_error.contains("快照不可信"));
        backend.set_snapshot_state(BackgroundPtyState::Exited, 0);
        sessions.stop("session-cleanup-failed").unwrap();
        sessions.forget("session-cleanup-failed").unwrap();
        assert!(!sessions.contains("session-cleanup-failed"));
    }

    #[test]
    fn stream_overflow_fails_once_without_resubscribe_and_blocks_input() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-overflow"), sink.clone())
            .unwrap();
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Overflow,
            "PTY stream queue full（WebSocket 1013）",
        )));
        wait_until(|| sink.exits().len() == 1);
        let exit = sink.exits().remove(0);
        assert!(exit.reason.contains("PTY stream queue full"));
        assert!(exit.reason.contains("未自动重置"));
        assert_eq!(backend.subscribe_count(), 1);
        assert!(
            backend
                .calls()
                .iter()
                .any(|(method, _)| { method == protocol::BACKGROUND_PTY_BLOCK_INPUT })
        );
        let snapshot_error = sessions.snapshot("session-overflow").unwrap_err();
        assert!(snapshot_error.contains("输出流失败"));
    }

    #[test]
    fn discontinuous_output_offset_is_explicit_overflow_failure() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-gap"), sink.clone())
            .unwrap();
        backend.send_event(Ok(Some(output_event(
            "session-gap",
            "pty-sub-fake",
            5,
            b"gap",
        ))));
        wait_until(|| sink.exits().len() == 1);
        let exit = sink.exits().remove(0);
        assert!(exit.reason.contains("偏移不连续"));
        assert_eq!(backend.subscribe_count(), 1);
    }

    #[test]
    fn input_is_split_and_sent_in_order_under_daemon_limit() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-input"), sink)
            .unwrap();
        let data = "你".repeat(MAX_INPUT_REQUEST_BYTES / 3 + 5);
        sessions.write("session-input", &data).unwrap();
        let inputs: Vec<String> = backend
            .calls()
            .into_iter()
            .filter(|(method, _)| method == protocol::BACKGROUND_PTY_INPUT)
            .map(|(_, params)| params["data"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(inputs.concat(), data);
        assert!(
            inputs
                .iter()
                .all(|input| input.len() <= MAX_INPUT_REQUEST_BYTES)
        );
    }

    #[test]
    fn exit_event_emits_final_output_then_exit_once() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let mcp = schedule_mcp_for_test(43212, None);
        let mut request = start_request("session-exit");
        attach_schedule(&mcp, &mut request, "codex");
        sessions.start_with_sink(request, sink.clone()).unwrap();
        backend.send_event(Ok(Some(output_event(
            "session-exit",
            "pty-sub-fake",
            0,
            b"bye",
        ))));
        let mut exited = synthetic_session("session-exit", 3);
        exited.state = BackgroundPtyState::Exited;
        exited.exit_code = Some(0);
        exited.exit_reason = Some("exited".to_string());
        backend.send_event(Ok(Some(RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_EXIT.to_string(),
            params: json!({
                "sessionId": "session-exit",
                "subscriptionId": "pty-sub-fake",
                "session": exited,
            }),
        })));
        wait_until(|| sink.exits().len() == 1);
        assert!(!mcp.has_session_for_test("session-exit"));
        let session = sessions.get("session-exit").unwrap().unwrap();
        assert_eq!(
            session
                .shared
                .state
                .lock()
                .unwrap()
                .info
                .schedule_task_available,
            Some(false)
        );
        assert_eq!(sink.exits().remove(0).reason, "exit code: 0");
        assert_eq!(sink.outputs().last().unwrap().data, "bye");
        let ends = sink.history_ends();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].session_id, "session-exit");
        assert_eq!(ends[0].reason, "exit code: 0");
        assert_eq!(ends[0].output_bytes, Some(3));
        backend.set_snapshot_state(BackgroundPtyState::Exited, 3);
        let snapshot = sessions.snapshot("session-exit").unwrap().unwrap();
        assert!(!snapshot.running);
        assert!(snapshot.input_blocked);
        assert_eq!(snapshot.data, "bye");
    }

    #[test]
    fn stop_waits_for_queued_tail_output_and_exit_before_checkpointing_exited() {
        let (store, _) = checkpoint_store("stop-drain-tail");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        let mcp = schedule_mcp_for_test(43219, None);
        let mut request = start_request("session-stop-tail");
        attach_schedule(&mcp, &mut request, "codex");
        sessions.start_with_sink(request, sink.clone()).unwrap();
        {
            let mut snapshot = backend.snapshot_state.lock().unwrap();
            snapshot.state = BackgroundPtyState::Exited;
            snapshot.offset = 4;
            snapshot.exit_code = Some(0);
            snapshot.exit_reason = Some("stopped".to_string());
        }

        let stop_sessions = sessions.clone();
        let (done_tx, done_rx) = mpsc::channel();
        let stop_thread = thread::spawn(move || {
            done_tx
                .send(stop_sessions.stop("session-stop-tail"))
                .unwrap();
        });
        wait_until(|| {
            backend
                .calls()
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_STOP)
        });
        assert!(!mcp.has_session_for_test("session-stop-tail"));
        assert!(done_rx.try_recv().is_err());

        backend.send_event(Ok(Some(output_event(
            "session-stop-tail",
            "pty-sub-fake",
            0,
            b"tail",
        ))));
        let mut exited = synthetic_session("session-stop-tail", 4);
        exited.state = BackgroundPtyState::Exited;
        exited.exit_code = Some(0);
        exited.exit_reason = Some("stopped".to_string());
        backend.send_event(Ok(Some(RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_EXIT.to_string(),
            params: json!({
                "sessionId": "session-stop-tail",
                "subscriptionId": "pty-sub-fake",
                "session": exited,
            }),
        })));

        let result = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(result.is_ok(), "{result:?}");
        stop_thread.join().unwrap();
        assert_eq!(sink.outputs().last().unwrap().data, "tail");
        assert_eq!(sink.exits().remove(0).reason, "已停止");
        let snapshot = sessions.snapshot("session-stop-tail").unwrap().unwrap();
        assert!(!snapshot.running);
        assert!(snapshot.input_blocked);
        assert_eq!(snapshot.data, "tail");
        assert_eq!(snapshot.offset, 4);
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert_eq!(saved[0].output_offset, 4);
    }

    #[test]
    fn explicit_stop_and_forget_revoke_schedule_for_retained_unconfirmed_sessions() {
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let mcp = schedule_mcp_for_test(43213, None);
        let mut request = start_request("session-stop-unconfirmed");
        attach_schedule(&mcp, &mut request, "codex");
        sessions
            .start_with_sink(request, RecordingSink::new())
            .unwrap();
        assert!(mcp.has_session_for_test("session-stop-unconfirmed"));

        backend.fail_next_rpc(
            protocol::BACKGROUND_PTY_STOP,
            "无法确认整个受管进程树退出（STOP_UNCONFIRMED）",
        );
        let error = sessions.stop("session-stop-unconfirmed").unwrap_err();
        assert!(error.contains("STOP_UNCONFIRMED"));
        assert!(!mcp.has_session_for_test("session-stop-unconfirmed"));
        let failed = sessions
            .list_live()
            .into_iter()
            .find(|info| info.id == "session-stop-unconfirmed")
            .expect("unconfirmed stop session remains addressable");
        assert_eq!(failed.schedule_task_available, Some(false));
        assert!(
            failed
                .daemon_failure_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("后台状态待核实"))
        );

        backend.fail_next_rpc(protocol::BACKGROUND_PTY_FORGET, "SESSION_RUNNING");
        let error = sessions.forget("session-stop-unconfirmed").unwrap_err();
        assert!(error.contains("仍在运行"));
        assert!(sessions.contains("session-stop-unconfirmed"));
        let session = sessions.get("session-stop-unconfirmed").unwrap().unwrap();
        assert_eq!(
            session
                .shared
                .state
                .lock()
                .unwrap()
                .info
                .schedule_task_available,
            Some(false)
        );

        sessions.forget("session-stop-unconfirmed").unwrap();
        assert!(!sessions.contains("session-stop-unconfirmed"));
    }

    #[test]
    fn stop_reports_subscription_failure_without_writing_exited_checkpoint() {
        let (store, _) = checkpoint_store("stop-drain-failure");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-stop-failure"), sink.clone())
            .unwrap();
        backend.set_snapshot_state(BackgroundPtyState::Exited, 0);

        let stop_sessions = sessions.clone();
        let (done_tx, done_rx) = mpsc::channel();
        let stop_thread = thread::spawn(move || {
            done_tx
                .send(stop_sessions.stop("session-stop-failure"))
                .unwrap();
        });
        wait_until(|| {
            backend
                .calls()
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_STOP)
        });
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Overflow,
            "PTY stream queue full（WebSocket 1013）",
        )));

        let result = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(result.is_err());
        stop_thread.join().unwrap();
        assert_eq!(sink.exits().len(), 1);
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(
            saved[0].lifecycle_state,
            DaemonCheckpointLifecycle::StopFailed
        );
        assert_ne!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert!(saved[0].error_summary.is_some());
    }

    #[test]
    fn session_manager_stop_all_confirms_daemon_sessions_before_returning() {
        let (store, _) = checkpoint_store("stop-all-success");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store).unwrap();
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-stop-all-success"), sink.clone())
            .unwrap();
        let manager = super::super::SessionManager {
            daemon_pty: sessions.clone(),
            ..Default::default()
        };

        let stop_manager = manager.clone();
        let (done_tx, done_rx) = mpsc::channel();
        let stop_thread = thread::spawn(move || {
            done_tx.send(stop_manager.stop_all()).unwrap();
        });
        wait_until(|| {
            backend
                .calls()
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_STOP)
        });
        let mut exited = synthetic_session("session-stop-all-success", 0);
        exited.state = BackgroundPtyState::Exited;
        exited.exit_code = Some(0);
        exited.exit_reason = Some("stopped".to_string());
        backend.send_event(Ok(Some(RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_EXIT.to_string(),
            params: json!({
                "sessionId": "session-stop-all-success",
                "subscriptionId": "pty-sub-fake",
                "session": exited,
            }),
        })));

        let result = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(result.is_ok(), "{result:?}");
        stop_thread.join().unwrap();
        assert!(!sessions.is_running("session-stop-all-success"));
        assert_eq!(sink.exits().last().unwrap().reason, "已停止");
    }

    #[test]
    fn session_manager_stop_all_only_skips_locally_exited_daemon_sessions() {
        let (store, _) = checkpoint_store("stop-all-exited");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store).unwrap();
        let sink = RecordingSink::new();
        let manager = super::super::SessionManager {
            daemon_pty: sessions.clone(),
            ..Default::default()
        };

        sessions
            .start_with_sink(start_request("session-stop-all-exited"), sink.clone())
            .unwrap();
        let mut exited = synthetic_session("session-stop-all-exited", 0);
        exited.state = BackgroundPtyState::Exited;
        exited.exit_reason = Some("exited".to_string());
        backend.send_event(Ok(Some(RpcEvent {
            jsonrpc: "2.0".to_string(),
            method: protocol::BACKGROUND_PTY_EXIT.to_string(),
            params: json!({
                "sessionId": "session-stop-all-exited",
                "subscriptionId": "pty-sub-fake",
                "session": exited,
            }),
        })));
        wait_until(|| !sessions.is_running("session-stop-all-exited"));
        manager.stop_all().unwrap();
        assert!(
            backend
                .calls()
                .iter()
                .all(|(method, _)| method != protocol::BACKGROUND_PTY_STOP)
        );
        assert!(sessions.stop_for_exit("not-tracked").is_err());
    }

    #[test]
    fn session_manager_stop_all_fails_closed_for_not_found_and_changed_daemon_id() {
        let (store, _) = checkpoint_store("stop-all-not-found");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store).unwrap();
        let manager = super::super::SessionManager {
            daemon_pty: sessions.clone(),
            ..Default::default()
        };
        sessions
            .start_with_sink(
                start_request("session-stop-all-not-found"),
                RecordingSink::new(),
            )
            .unwrap();
        backend.fail_next_rpc(protocol::BACKGROUND_PTY_STOP, "后台 PTY 会话不存在");
        let error = manager.stop_all().unwrap_err();
        assert!(error.contains("无法安全结束所有终端"), "{error}");
        assert!(error.contains("后台 PTY 会话不存在"), "{error}");
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Protocol,
            "测试结束",
        )));
        wait_until(|| !sessions.is_running("session-stop-all-not-found"));
        sessions.forget("session-stop-all-not-found").unwrap();

        let restarted_mcp = schedule_mcp_for_test(43220, None);
        let mut restarted_request = start_request("session-stop-all-restarted");
        attach_schedule(&restarted_mcp, &mut restarted_request, "codex");
        sessions
            .start_with_sink(restarted_request, RecordingSink::new())
            .unwrap();
        *backend.subsequent_capability.lock().unwrap() = Some(Ok("daemon-restarted".to_string()));
        let error = manager.stop_all().unwrap_err();
        assert!(error.contains("无法安全结束所有终端"), "{error}");
        assert!(error.contains("daemonId 已变化"), "{error}");
        assert!(!restarted_mcp.has_session_for_test("session-stop-all-restarted"));
        assert!(
            backend
                .calls()
                .iter()
                .filter(|(method, _)| method == protocol::BACKGROUND_PTY_STOP)
                .count()
                == 1
        );
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Protocol,
            "测试结束",
        )));
        wait_until(|| !sessions.is_running("session-stop-all-restarted"));
        sessions.forget("session-stop-all-restarted").unwrap();

        sessions
            .start_with_sink(
                start_request("session-stop-all-backend-exited"),
                RecordingSink::new(),
            )
            .unwrap();
        backend.fail_next_rpc(protocol::BACKGROUND_PTY_STOP, "SESSION_EXITED");
        let error = manager.stop_all().unwrap_err();
        assert!(error.contains("无法安全结束所有终端"), "{error}");
        assert!(error.contains("SESSION_EXITED"), "{error}");
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Protocol,
            "测试结束",
        )));
        wait_until(|| !sessions.is_running("session-stop-all-backend-exited"));
        sessions.forget("session-stop-all-backend-exited").unwrap();
    }

    #[test]
    fn session_manager_stop_all_rejects_stop_failed_and_unknown_daemon_sessions() {
        let (store, _) = checkpoint_store("stop-all-unconfirmed");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store).unwrap();
        let manager = super::super::SessionManager {
            daemon_pty: sessions.clone(),
            ..Default::default()
        };
        let mcp = schedule_mcp_for_test(43214, None);
        let mut request = start_request("session-stop-all-unconfirmed");
        attach_schedule(&mcp, &mut request, "codex");
        sessions
            .start_with_sink(request, RecordingSink::new())
            .unwrap();
        backend.fail_next_rpc(protocol::BACKGROUND_PTY_STOP, "无法确认整个受管进程树退出");
        let error = manager.stop_all().unwrap_err();
        assert!(error.contains("无法安全结束所有终端"), "{error}");
        assert!(error.contains("无法确认整个受管进程树退出"), "{error}");
        assert!(!mcp.has_session_for_test("session-stop-all-unconfirmed"));
        let failed = sessions
            .list_live()
            .into_iter()
            .find(|info| info.id == "session-stop-all-unconfirmed")
            .expect("stop_all leaves the unconfirmed session visible");
        assert_eq!(failed.schedule_task_available, Some(false));
        assert!(failed.daemon_failure_reason.is_some());
        backend.fail_next_rpc(protocol::BACKGROUND_PTY_STOP, "无法确认整个受管进程树退出");
        assert!(manager.stop_all().is_err());
        backend.send_event(Err(DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Protocol,
            "测试结束",
        )));
        wait_until(|| !sessions.is_running("session-stop-all-unconfirmed"));
        sessions.forget("session-stop-all-unconfirmed").unwrap();

        let (unknown_store, _) = checkpoint_store("stop-all-unknown");
        let mut item = checkpoint_for("session-stop-all-unknown", Some(42), 6_000, 0);
        item.tool_id = "dsh".to_string();
        item.tool_name = "DSH".to_string();
        unknown_store.replace(0, vec![item]).unwrap();
        let unknown_backend = FakeBackend::new(Vec::new());
        let unknown_sessions = DaemonPtySessions::with_backend(unknown_backend.clone());
        unknown_sessions
            .configure_checkpoint(unknown_store.clone())
            .unwrap();
        unknown_sessions
            .reattach(&unknown_store, |_| Ok(launch_path()))
            .unwrap();
        let unknown_manager = super::super::SessionManager {
            daemon_pty: unknown_sessions.clone(),
            ..Default::default()
        };
        unknown_backend.fail_next_rpc(protocol::BACKGROUND_PTY_STOP, "后台 PTY 会话不存在");
        let error = unknown_manager.stop_all().unwrap_err();
        assert!(error.contains("无法安全结束所有终端"), "{error}");
        assert!(error.contains("后台 PTY 会话不存在"), "{error}");
        unknown_sessions.forget("session-stop-all-unknown").unwrap();
    }

    #[test]
    fn stop_after_reattached_stop_failed_restores_continued_tail_and_history() {
        let (store, _) = checkpoint_store("stop-failed-tail");
        store
            .replace(
                0,
                vec![checkpoint_for(
                    "session-stop-failed-tail",
                    Some(42),
                    4_000,
                    4,
                )],
            )
            .unwrap();
        let backend = FakeBackend::new(b"part".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-stop-failed-tail",
            state: BackgroundPtyState::StopFailed,
            pid: 42,
            created_at_ms: 4_000,
            output_offset: 4,
            replay_start_offset: 0,
            replay: b"part",
        });
        backend.snapshot_state.lock().unwrap().stop_error = Some("STOP_UNCONFIRMED".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        assert_eq!(backend.subscribe_count(), 0);
        backend
            .initial_output
            .lock()
            .unwrap()
            .extend_from_slice(b"-tail");
        {
            let mut snapshot = backend.snapshot_state.lock().unwrap();
            snapshot.state = BackgroundPtyState::Exited;
            snapshot.offset = 9;
            snapshot.replay_start_offset = 0;
            snapshot.replay_bytes = 9;
            snapshot.exit_code = Some(0);
            snapshot.exit_reason = Some("stopped".to_string());
            snapshot.stop_error = None;
        }

        sessions.stop("session-stop-failed-tail").unwrap();
        assert_eq!(sink.outputs().last().unwrap().data, "-tail");
        assert_eq!(sink.exits().remove(0).reason, "已停止");
        let ends = sink.history_ends();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].output_bytes, Some(9));
        let snapshot = sessions
            .snapshot("session-stop-failed-tail")
            .unwrap()
            .unwrap();
        assert!(!snapshot.running);
        assert_eq!(snapshot.data, "part-tail");
        assert_eq!(snapshot.offset, 9);
        assert_eq!(snapshot.replay_gap, Some(false));
        assert!(snapshot.reattach_notice.unwrap().contains("0..9"));
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert_eq!(saved[0].output_offset, 9);
        sessions.forget("session-stop-failed-tail").unwrap();
    }

    #[test]
    fn stop_after_reattached_unknown_marks_trimmed_tail_window_as_gap() {
        let (store, _) = checkpoint_store("stop-unknown-trimmed");
        let mut item = checkpoint_for("session-stop-unknown-trimmed", Some(42), 4_100, 7);
        item.tool_id = "dsh".to_string();
        item.tool_name = "DSH".to_string();
        store.replace(0, vec![item]).unwrap();
        let backend = FakeBackend::new(b"part".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-stop-unknown-trimmed",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 4_100,
            output_offset: 4,
            replay_start_offset: 0,
            replay: b"part",
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        *backend.initial_output.lock().unwrap() = b"ail".to_vec();
        {
            let mut snapshot = backend.snapshot_state.lock().unwrap();
            snapshot.state = BackgroundPtyState::Exited;
            snapshot.offset = 9;
            snapshot.replay_start_offset = 6;
            snapshot.replay_bytes = 3;
            snapshot.exit_code = Some(0);
            snapshot.exit_reason = Some("stopped".to_string());
            snapshot.stop_error = None;
        }

        sessions.stop("session-stop-unknown-trimmed").unwrap();
        let snapshot = sessions
            .snapshot("session-stop-unknown-trimmed")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.data, "ail");
        assert_eq!(snapshot.offset, 3);
        assert_eq!(snapshot.replay_gap, Some(true));
        let notice = snapshot.reattach_notice.unwrap();
        assert!(notice.contains("裁剪"), "{notice}");
        assert!(notice.contains("6..9"), "{notice}");
        let ends = sink.history_ends();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].output_bytes, Some(9));
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].output_offset, 9);
        sessions.forget("session-stop-unknown-trimmed").unwrap();
    }

    #[test]
    fn stop_after_reattached_stop_failed_keeps_unknown_when_snapshot_is_untrusted() {
        let (store, _) = checkpoint_store("stop-failed-untrusted");
        store
            .replace(
                0,
                vec![checkpoint_for(
                    "session-stop-failed-untrusted",
                    Some(42),
                    4_200,
                    4,
                )],
            )
            .unwrap();
        let backend = FakeBackend::new(b"part".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-stop-failed-untrusted",
            state: BackgroundPtyState::StopFailed,
            pid: 42,
            created_at_ms: 4_200,
            output_offset: 4,
            replay_start_offset: 0,
            replay: b"part",
        });
        backend.snapshot_state.lock().unwrap().stop_error = Some("STOP_UNCONFIRMED".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        {
            let mut snapshot = backend.snapshot_state.lock().unwrap();
            snapshot.state = BackgroundPtyState::Exited;
            snapshot.offset = 4;
            snapshot.replay_start_offset = 0;
            snapshot.replay_bytes = 4;
            snapshot.exit_code = Some(0);
            snapshot.exit_reason = Some("stopped".to_string());
            snapshot.stop_error = None;
        }
        *backend.snapshot_response_session_id.lock().unwrap() = Some("other-session".to_string());

        let error = sessions.stop("session-stop-failed-untrusted").unwrap_err();
        assert!(error.contains("无法恢复最终尾部输出"), "{error}");
        assert!(sink.exits().is_empty());
        assert!(sink.history_ends().is_empty());
        let info = sessions
            .info("session-stop-failed-untrusted")
            .unwrap()
            .unwrap();
        assert_eq!(info.replay_gap, Some(true));
        assert!(info.reattach_notice.unwrap().contains("完整性未知"));
        assert!(sessions.snapshot("session-stop-failed-untrusted").is_err());
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Unknown);
        assert_eq!(saved[0].output_offset, 4);
        assert!(saved[0].lifecycle_ended_at_ms.is_none());
        assert!(saved[0].error_summary.is_some());
        sessions.forget("session-stop-failed-untrusted").unwrap();
    }

    #[test]
    fn fast_exit_before_subscribe_builds_a_finished_snapshot_session() {
        let backend = fast_exit_backend();
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let mcp = schedule_mcp_for_test(43218, None);
        let mut request = start_request("session-fast-exit");
        attach_schedule(&mcp, &mut request, "codex");
        let info = sessions.start_with_sink(request, sink).unwrap();
        assert_eq!(info.schedule_task_available, Some(false));
        assert!(!mcp.has_session_for_test("session-fast-exit"));
        let snapshot = sessions.snapshot("session-fast-exit").unwrap().unwrap();
        assert!(!snapshot.running);
        assert!(snapshot.input_blocked);
        assert_eq!(snapshot.data, "hello");
    }

    #[test]
    fn fast_exit_rechecks_daemon_id_after_snapshot_and_cleans_up() {
        let backend = fast_exit_backend();
        *backend.subsequent_capability.lock().unwrap() = Some(Ok("daemon-restarted".to_string()));

        assert_fast_exit_rejected(backend, "daemonId");
    }

    #[test]
    fn fast_exit_rejects_mismatched_snapshot_identity() {
        let backend = fast_exit_backend();
        *backend.snapshot_response_session_id.lock().unwrap() = Some("pty-other".to_string());
        assert_fast_exit_rejected(backend, "身份不匹配");

        let backend = fast_exit_backend();
        backend.snapshot_state.lock().unwrap().pid = Some(99);
        assert_fast_exit_rejected(backend, "身份不匹配");

        let backend = fast_exit_backend();
        backend.snapshot_state.lock().unwrap().created_at_ms = 999;
        assert_fast_exit_rejected(backend, "身份不匹配");
    }

    #[test]
    fn new_daemon_session_keeps_checkpoint_project_root_separate_from_worktree_launch_path() {
        let (store, _) = checkpoint_store("new-project-root");
        let backend = FakeBackend::new(Vec::new());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        let mut request = start_request("session-project-root");
        request.checkpoint_project_path = launch_path().display().to_string();
        request.project_path = launch_path().join("child").display().to_string();
        request.worktree_id = Some("wt-1".to_string());

        let info = sessions.start_with_sink(request, sink.clone()).unwrap();
        assert_eq!(
            info.project_path,
            launch_path().join("child").display().to_string()
        );
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].project_path, launch_path().display().to_string());
        assert_eq!(saved[0].daemon_id, "daemon-test");
        assert_eq!(saved[0].worktree_id.as_deref(), Some("wt-1"));
        assert_eq!(sink.history_starts().len(), 1);
        assert_eq!(
            sink.history_starts()[0].project_path,
            launch_path().display().to_string()
        );
        sessions.forget("session-project-root").unwrap();
        assert!(store.snapshot().unwrap().1.is_empty());
    }

    #[test]
    fn reattach_running_restores_tail_continues_offsets_and_persists_checkpoint() {
        let (store, _) = checkpoint_store("running");
        store
            .replace(
                0,
                vec![checkpoint_for("session-reattach", Some(42), 1_234, 2)],
            )
            .unwrap();
        let backend = FakeBackend::new(b"cdef".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-reattach",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 1_234,
            output_offset: 6,
            replay_start_offset: 2,
            replay: b"cdef",
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        let restored = sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(
            restored[0].lifecycle_state,
            DaemonCheckpointLifecycle::Running
        );
        let calls = backend.calls();
        assert!(
            calls
                .iter()
                .any(|(method, _)| method == protocol::BACKGROUND_PTY_LIST)
        );
        let subscribe = calls
            .iter()
            .find(|(method, _)| method == protocol::BACKGROUND_PTY_SUBSCRIBE)
            .expect("reattach subscribes");
        assert_eq!(subscribe.1["afterOffset"], 2);

        let info = sessions.info("session-reattach").unwrap().unwrap();
        assert_eq!(info.project_path, launch_path().display().to_string());
        assert_eq!(info.reattached, Some(true));
        assert_eq!(info.schedule_task_available, Some(false));
        assert_eq!(info.replay_gap, Some(false));
        assert!(
            info.reattach_notice
                .as_deref()
                .unwrap()
                .contains("重新附着")
        );
        assert_eq!(sink.history_starts().len(), 1);
        assert_eq!(
            sink.history_starts()[0].project_path,
            restored[0].project_path
        );
        assert!(sink.history_ends().is_empty());

        let snapshot = sessions.snapshot("session-reattach").unwrap().unwrap();
        assert!(snapshot.running);
        assert_eq!(snapshot.data, "cdef");
        assert_eq!(snapshot.offset, 4);
        assert_eq!(snapshot.reattached, Some(true));
        assert_eq!(snapshot.replay_gap, Some(false));
        assert!(sink.outputs().is_empty());

        backend.send_event(Ok(Some(output_event(
            "session-reattach",
            "pty-sub-fake",
            6,
            b"gh",
        ))));
        wait_until(|| {
            sink.outputs()
                .iter()
                .any(|event| event.data == "gh" && event.end_offset == 6)
        });
        wait_until(|| {
            store
                .snapshot()
                .ok()
                .and_then(|(_, sessions)| sessions.first().map(|item| item.output_offset))
                == Some(8)
        });
        sessions.write("session-reattach", "继续\r").unwrap();
        assert!(backend.calls().iter().any(|(method, params)| {
            method == protocol::BACKGROUND_PTY_INPUT
                && params["sessionId"] == "session-reattach"
                && params["data"] == "继续\r"
        }));
        sessions.forget("session-reattach").unwrap();
        assert!(!sessions.contains("session-reattach"));
        assert!(store.snapshot().unwrap().1.is_empty());
    }

    #[test]
    fn reattach_preserves_split_utf8_and_keeps_local_and_raw_offsets_separate() {
        let (store, _) = checkpoint_store("utf8-partial");
        let checkpoint = checkpoint_for("session-utf8-reattach", Some(42), 6_000, 1);
        store.replace(0, vec![checkpoint]).unwrap();
        let initial = [b'a', 0xE4, 0xBD];
        let backend = FakeBackend::new(initial.to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-utf8-reattach",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 6_000,
            output_offset: 3,
            replay_start_offset: 0,
            replay: &initial,
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        let snapshot = sessions.snapshot("session-utf8-reattach").unwrap().unwrap();
        assert_eq!(snapshot.data, "a");
        assert_eq!(snapshot.offset, 1);
        assert!(sink.outputs().is_empty());
        assert_eq!(store.snapshot().unwrap().1[0].output_offset, 3);

        let continuation = [0xA0, 0x1B, b'[', b'0', b'm'];
        backend.send_event(Ok(Some(output_event(
            "session-utf8-reattach",
            "pty-sub-fake",
            3,
            &continuation,
        ))));
        wait_until(|| sink.outputs().len() == 1);
        let output = sink.outputs().remove(0);
        assert_eq!(output.data, "你\x1b[0m");
        assert_eq!(output.end_offset, 8);
        wait_until(|| {
            store
                .snapshot()
                .ok()
                .and_then(|(_, saved)| saved.first().map(|item| item.output_offset))
                == Some(8)
        });
        let snapshot = sessions.snapshot("session-utf8-reattach").unwrap().unwrap();
        assert_eq!(snapshot.data, "a你\x1b[0m");
        assert_eq!(snapshot.offset, 8);
        sessions.forget("session-utf8-reattach").unwrap();
    }

    #[test]
    fn reattach_reset_window_skips_leading_continuation_and_tracks_raw_offset() {
        let (store, _) = checkpoint_store("reset-continuation");
        let checkpoint = checkpoint_for("session-reset-continuation", Some(42), 6_100, 0);
        store.replace(0, vec![checkpoint]).unwrap();
        let initial = [0xBD, 0xA0, b'!'];
        let mut backend = FakeBackend::new(initial.to_vec());
        Arc::get_mut(&mut backend).unwrap().reset_required = true;
        backend.configure_session(SessionFixture {
            session_id: "session-reset-continuation",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 6_100,
            output_offset: 4,
            replay_start_offset: 1,
            replay: &initial,
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        let info = sessions
            .info("session-reset-continuation")
            .unwrap()
            .unwrap();
        assert_eq!(info.replay_gap, Some(true));
        let snapshot = sessions
            .snapshot("session-reset-continuation")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.data, "!");
        assert_eq!(snapshot.offset, 1);
        assert_eq!(store.snapshot().unwrap().1[0].output_offset, 4);

        backend.send_event(Ok(Some(output_event(
            "session-reset-continuation",
            "pty-sub-fake",
            4,
            b"x",
        ))));
        wait_until(|| sink.outputs().len() == 1);
        let output = sink.outputs().remove(0);
        assert_eq!(output.data, "x");
        assert_eq!(output.end_offset, 2);
        wait_until(|| {
            store
                .snapshot()
                .ok()
                .and_then(|(_, saved)| saved.first().map(|item| item.output_offset))
                == Some(5)
        });
        let snapshot = sessions
            .snapshot("session-reset-continuation")
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.data, "!x");
        assert_eq!(snapshot.offset, 2);
        sessions.forget("session-reset-continuation").unwrap();
    }

    #[test]
    fn reattach_marks_replay_gap_for_trimmed_prefix_or_reset_required() {
        let (store, _) = checkpoint_store("gap-trim");
        store
            .replace(0, vec![checkpoint_for("session-gap", Some(42), 2_000, 2)])
            .unwrap();
        let backend = FakeBackend::new(b"6789".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-gap",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 2_000,
            output_offset: 10,
            replay_start_offset: 6,
            replay: b"6789",
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();
        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();

        let info = sessions.info("session-gap").unwrap().unwrap();
        assert_eq!(info.replay_gap, Some(true));
        let notice = info.reattach_notice.unwrap();
        assert!(notice.contains("非连续 epoch"));
        assert!(notice.contains("前缀丢失"));
        assert_eq!(
            sessions.snapshot("session-gap").unwrap().unwrap().data,
            "6789"
        );
        sessions.forget("session-gap").unwrap();

        let (reset_store, _) = checkpoint_store("gap-reset");
        reset_store
            .replace(
                0,
                vec![checkpoint_for("session-reset-re", Some(42), 2_000, 8)],
            )
            .unwrap();
        let mut reset_backend = FakeBackend::new(b"6789".to_vec());
        Arc::get_mut(&mut reset_backend).unwrap().reset_required = true;
        reset_backend.configure_session(SessionFixture {
            session_id: "session-reset-re",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 2_000,
            output_offset: 10,
            replay_start_offset: 6,
            replay: b"6789",
        });
        let reset_sessions = DaemonPtySessions::with_backend(reset_backend);
        reset_sessions
            .configure_checkpoint(reset_store.clone())
            .unwrap();
        reset_sessions
            .configure_event_sink(RecordingSink::new())
            .unwrap();
        reset_sessions
            .reattach(&reset_store, |_| Ok(launch_path()))
            .unwrap();
        assert_eq!(
            reset_sessions
                .info("session-reset-re")
                .unwrap()
                .unwrap()
                .replay_gap,
            Some(true)
        );
        reset_sessions.forget("session-reset-re").unwrap();
    }

    #[test]
    fn reattach_rejects_identity_and_window_mismatches_as_unknown() {
        let cases = [
            ("missing", Some(42), 1_234, 6, 0, false, "daemon 会话缺失"),
            ("pid", Some(41), 1_234, 6, 0, false, "PID"),
            ("created", Some(42), 1_233, 6, 0, false, "createdAtMs"),
            ("offset", Some(42), 1_234, 7, 0, false, "偏移"),
            ("window", Some(42), 1_234, 6, 0, true, "偏移"),
            ("daemon", Some(42), 1_234, 6, 0, false, "daemonId"),
        ];
        for (label, pid, created, checkpoint_offset, replay_start, corrupt, expected) in cases {
            let session_id = format!("session-mismatch-{label}");
            let (store, _) = checkpoint_store(label);
            let item = checkpoint_for(&session_id, pid, created, checkpoint_offset);
            store.replace(0, vec![item]).unwrap();
            let mut backend = FakeBackend::new(b"tail".to_vec());
            Arc::get_mut(&mut backend)
                .unwrap()
                .corrupt_subscription_length = corrupt;
            backend.configure_session(SessionFixture {
                session_id: &session_id,
                state: BackgroundPtyState::Running,
                pid: 42,
                created_at_ms: 1_234,
                output_offset: 6,
                replay_start_offset: replay_start,
                replay: b"tail",
            });
            if label == "missing" {
                backend.set_list_override(Some(Vec::new()));
            }
            if label == "daemon" {
                let backend_mut = Arc::get_mut(&mut backend).unwrap();
                backend_mut.capability = Ok("daemon-restarted".to_string());
                backend_mut.subscribe_daemon_id = "daemon-restarted".to_string();
            }
            let sessions = DaemonPtySessions::with_backend(backend);
            sessions.configure_checkpoint(store.clone()).unwrap();
            let sink = RecordingSink::new();
            sessions.configure_event_sink(sink.clone()).unwrap();
            sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
            let info = sessions.info(&session_id).unwrap().unwrap();
            assert_eq!(info.reattached, Some(false), "{label}");
            assert_eq!(info.schedule_task_available, Some(false), "{label}");
            assert!(
                info.daemon_failure_reason
                    .as_deref()
                    .unwrap()
                    .contains(expected),
                "{label}: {info:?}"
            );
            assert!(sessions.snapshot(&session_id).is_err(), "{label}");
            assert_eq!(sink.history_starts().len(), 1, "{label}");
            assert!(sink.history_ends().is_empty(), "{label}");
            sessions.forget(&session_id).unwrap();
        }
    }

    #[test]
    fn reattach_converges_exited_history_without_installing_a_fake_live_session() {
        let (store, _) = checkpoint_store("exited");
        store
            .replace(
                0,
                vec![checkpoint_for("session-exited-re", Some(42), 3_000, 2)],
            )
            .unwrap();
        let backend = FakeBackend::new(b"hello".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-exited-re",
            state: BackgroundPtyState::Exited,
            pid: 42,
            created_at_ms: 3_000,
            output_offset: 5,
            replay_start_offset: 0,
            replay: b"hello",
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        let next = sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        assert_eq!(next[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert!(next[0].lifecycle_ended_at_ms.is_some());
        assert!(!sessions.contains("session-exited-re"));
        assert!(sessions.list_live().is_empty());
        assert_eq!(sink.history_starts().len(), 1);
        let ends = sink.history_ends();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].session_id, "session-exited-re");
        assert_eq!(ends[0].reason, "后台会话已退出");
        assert_eq!(ends[0].output_bytes, Some(5));
        assert!(ends[0].ended_at_ms.is_some());
        assert_eq!(next[0].output_offset, 5);
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Exited);
        assert_eq!(saved[0].output_offset, 5);
        assert!(
            backend
                .calls()
                .iter()
                .all(|(method, _)| method != protocol::BACKGROUND_PTY_SUBSCRIBE)
        );
    }

    #[test]
    fn reattach_rejects_inconsistent_exited_snapshot_as_unknown() {
        let (store, _) = checkpoint_store("exited-corrupt");
        store
            .replace(
                0,
                vec![checkpoint_for("session-exited-bad", Some(42), 3_500, 2)],
            )
            .unwrap();
        let backend = FakeBackend::new(b"hello".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-exited-bad",
            state: BackgroundPtyState::Exited,
            pid: 42,
            created_at_ms: 3_500,
            output_offset: 5,
            replay_start_offset: 0,
            replay: b"hello",
        });
        backend.snapshot_state.lock().unwrap().replay_bytes = 4;
        let sessions = DaemonPtySessions::with_backend(backend);
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();
        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();

        let info = sessions.info("session-exited-bad").unwrap().unwrap();
        assert_eq!(info.reattached, Some(false));
        assert!(info.daemon_failure_reason.is_some());
        assert!(sink.history_ends().is_empty());
        let (_, saved) = store.snapshot().unwrap();
        assert_eq!(saved[0].lifecycle_state, DaemonCheckpointLifecycle::Unknown);
        assert_eq!(
            saved[0].error_summary.as_deref(),
            Some("daemon 回放窗口或偏移不一致")
        );
        assert!(saved[0].lifecycle_ended_at_ms.is_none());
        sessions.forget("session-exited-bad").unwrap();
    }

    #[test]
    fn reattach_rejects_unsupported_tool_without_subscribing() {
        for (label, state, lifecycle) in [
            (
                "running",
                BackgroundPtyState::Running,
                DaemonCheckpointLifecycle::Running,
            ),
            (
                "exited",
                BackgroundPtyState::Exited,
                DaemonCheckpointLifecycle::Exited,
            ),
        ] {
            let session_id = format!("session-dsh-{label}");
            let (store, _) = checkpoint_store(&format!("unsupported-tool-{label}"));
            let mut item = checkpoint_for(&session_id, Some(42), 3_800, 4);
            item.tool_id = "dsh".to_string();
            item.tool_name = "DSH".to_string();
            if lifecycle == DaemonCheckpointLifecycle::Exited {
                item.lifecycle_state = lifecycle;
                item.lifecycle_ended_at_ms = Some(3_900);
            }
            store.replace(0, vec![item]).unwrap();
            let backend = FakeBackend::new(b"tail".to_vec());
            backend.configure_session(SessionFixture {
                session_id: &session_id,
                state,
                pid: 42,
                created_at_ms: 3_800,
                output_offset: 4,
                replay_start_offset: 0,
                replay: b"tail",
            });
            let sessions = DaemonPtySessions::with_backend(backend.clone());
            sessions.configure_checkpoint(store.clone()).unwrap();
            let sink = RecordingSink::new();
            sessions.configure_event_sink(sink.clone()).unwrap();
            sessions.reattach(&store, |_| Ok(launch_path())).unwrap();

            let info = sessions.info(&session_id).unwrap().unwrap();
            assert_eq!(info.tool_id, "dsh");
            assert_eq!(info.reattached, Some(false), "{label}");
            assert!(info.daemon_failure_reason.is_some(), "{label}");
            assert!(
                backend
                    .calls()
                    .iter()
                    .all(|(method, _)| method != protocol::BACKGROUND_PTY_SUBSCRIBE),
                "{label}"
            );
            let (_, saved) = store.snapshot().unwrap();
            assert_eq!(
                saved[0].lifecycle_state,
                DaemonCheckpointLifecycle::Unknown,
                "{label}"
            );
            assert!(saved[0].lifecycle_ended_at_ms.is_none(), "{label}");
            assert_eq!(
                saved[0].error_summary.as_deref(),
                Some("后台会话状态待核实"),
                "{label}"
            );
            assert_eq!(
                sessions.write(&session_id, "blocked").unwrap_err(),
                INPUT_BLOCKED,
                "{label}"
            );
            assert!(sessions.snapshot(&session_id).is_err(), "{label}");
            assert!(sink.history_ends().is_empty(), "{label}");
            sessions.forget(&session_id).unwrap();
        }
    }

    #[test]
    fn reattach_preserves_stop_failed_session_with_local_snapshot_and_blocked_input() {
        let (store, _) = checkpoint_store("stop-failed");
        store
            .replace(
                0,
                vec![checkpoint_for("session-stop-failed", Some(42), 4_000, 3)],
            )
            .unwrap();
        let backend = FakeBackend::new(b"part".to_vec());
        backend.configure_session(SessionFixture {
            session_id: "session-stop-failed",
            state: BackgroundPtyState::StopFailed,
            pid: 42,
            created_at_ms: 4_000,
            output_offset: 4,
            replay_start_offset: 0,
            replay: b"part",
        });
        backend.snapshot_state.lock().unwrap().stop_error = Some("STOP_UNCONFIRMED".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();

        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();
        let info = sessions.info("session-stop-failed").unwrap().unwrap();
        assert_eq!(info.reattached, Some(true));
        assert_eq!(info.schedule_task_available, Some(false));
        assert!(
            info.daemon_failure_reason
                .as_deref()
                .unwrap()
                .contains("待核实")
        );
        let snapshot = sessions.snapshot("session-stop-failed").unwrap().unwrap();
        assert!(!snapshot.running);
        assert_eq!(snapshot.reattached, Some(true));
        assert!(snapshot.reattach_notice.unwrap().contains("停止未确认"));
        assert_eq!(snapshot.data, "part");
        assert_eq!(snapshot.offset, 4);
        assert_eq!(
            sessions
                .write("session-stop-failed", "blocked")
                .unwrap_err(),
            INPUT_BLOCKED
        );
        assert!(sink.exits().is_empty());
        sessions.forget("session-stop-failed").unwrap();
    }

    #[test]
    fn reattach_capability_failure_skips_list_and_does_not_fake_exit() {
        let (store, _) = checkpoint_store("no-capability");
        store
            .replace(
                0,
                vec![checkpoint_for("session-no-cap", Some(42), 5_000, 0)],
            )
            .unwrap();
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().capability = Err("缺少 pty/direct".to_string());
        backend.configure_session(SessionFixture {
            session_id: "session-no-cap",
            state: BackgroundPtyState::Running,
            pid: 42,
            created_at_ms: 5_000,
            output_offset: 0,
            replay_start_offset: 0,
            replay: b"",
        });
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        sessions.configure_checkpoint(store.clone()).unwrap();
        let sink = RecordingSink::new();
        sessions.configure_event_sink(sink.clone()).unwrap();
        sessions.reattach(&store, |_| Ok(launch_path())).unwrap();

        assert!(
            backend
                .calls()
                .iter()
                .all(|(method, _)| method != protocol::BACKGROUND_PTY_LIST)
        );
        let info = sessions.info("session-no-cap").unwrap().unwrap();
        assert_eq!(info.reattached, Some(false));
        assert_eq!(
            info.daemon_failure_reason.as_deref(),
            Some("daemon 后台 PTY 能力不可用")
        );
        assert!(sink.exits().is_empty());
        sessions.forget("session-no-cap").unwrap();
    }
}
