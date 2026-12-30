use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
use tauri::{AppHandle, Emitter};

use super::pty_process::{Utf8Stream, trim_buffer_front};
use super::{
    INPUT_BLOCKED, MAX_BUFFER_CHARS, SessionExit, SessionInfo, SessionOutput, SessionSnapshot,
    strip_windows_verbatim,
};
use crate::daemon_client::{
    self, DaemonPtyConnection, DaemonPtyStreamError, DaemonPtyStreamErrorKind,
};
use crate::tools::{is_windows_batch, windows_cmd_executable};

pub(super) const DAEMON_PTY_ENV: &str = "AGENTTERM_DESKTOP_DAEMON_PTY";
const MAX_INPUT_REQUEST_BYTES: usize = 16 * 1024;
const SNAPSHOT_EXIT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

fn parse_daemon_pty_switch(value: Option<&str>) -> Result<bool, String> {
    let normalized = value.map(|value| value.trim().to_ascii_lowercase());
    match normalized.as_deref() {
        None | Some("") | Some("0") | Some("false") => Ok(false),
        Some("1") | Some("true") => Ok(true),
        Some(_) => Err(format!("{DAEMON_PTY_ENV} 只能是 0、1、false 或 true")),
    }
}

/// Hidden desktop switch for routing non-ACP direct PTY sessions to the daemon.
///
/// The switch is default-off. ACP (`dsh`) and all other non-direct paths never
/// enter the daemon adapter.
pub(super) fn route_through_daemon(tool_id: &str) -> Result<bool, String> {
    if !matches!(tool_id, "claude" | "codex" | "agy") {
        return Ok(false);
    }
    match std::env::var(DAEMON_PTY_ENV) {
        Ok(value) => parse_daemon_pty_switch(Some(&value)),
        Err(std::env::VarError::NotPresent) => Ok(false),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{DAEMON_PTY_ENV} 不是有效文本")),
    }
}

pub(super) trait DaemonPtyBackend: Send + Sync {
    fn ensure_capability(&self) -> Result<(), String>;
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
    fn ensure_capability(&self) -> Result<(), String> {
        daemon_client::require_background_pty()
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        daemon_client::rpc(method.to_string(), params)
    }

    fn subscribe(
        &self,
        session_id: &str,
        after_offset: u64,
    ) -> Result<SubscribedDaemonPty, DaemonPtyStreamError> {
        let (connection, subscription) = DaemonPtyConnection::subscribe(session_id, after_offset)?;
        Ok(SubscribedDaemonPty {
            subscription,
            stream: Box::new(RealDaemonPtyStream { connection }),
        })
    }
}

pub(super) trait SessionEventSink: Send + Sync {
    fn emit_output(&self, session_id: &str, event: SessionOutput);
    fn emit_exit(&self, session_id: &str, event: SessionExit);
}

struct TauriSessionEventSink {
    app: AppHandle,
}

impl SessionEventSink for TauriSessionEventSink {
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
}

pub(super) struct DaemonPtyStartRequest {
    pub session_id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub project_path: String,
    pub cwd: std::path::PathBuf,
    pub binary: std::path::PathBuf,
    pub args: Vec<String>,
    pub rows: u16,
    pub cols: u16,
    pub cli_session_id: Option<String>,
    pub title: Option<String>,
}

#[derive(Default)]
struct DaemonOutputBuffer {
    data: String,
    end_offset: u64,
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
}

struct SharedDaemonState {
    state: Mutex<DaemonSessionState>,
    changed: Condvar,
}

struct DaemonSession {
    shared: Arc<SharedDaemonState>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub(super) struct DaemonPtySessions {
    backend: Arc<dyn DaemonPtyBackend>,
    sessions: Arc<Mutex<HashMap<String, Arc<DaemonSession>>>>,
}

impl Default for DaemonPtySessions {
    fn default() -> Self {
        Self {
            backend: Arc::new(RealDaemonPtyBackend),
            sessions: Arc::new(Mutex::new(HashMap::new())),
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
        }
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

    pub(super) fn start(
        &self,
        app: AppHandle,
        request: DaemonPtyStartRequest,
    ) -> Result<SessionInfo, String> {
        let sink: Arc<dyn SessionEventSink> = Arc::new(TauriSessionEventSink { app });
        self.start_with_sink(request, sink)
    }

    pub(super) fn start_with_sink(
        &self,
        request: DaemonPtyStartRequest,
        sink: Arc<dyn SessionEventSink>,
    ) -> Result<SessionInfo, String> {
        self.backend.ensure_capability()?;
        if self.contains(&request.session_id) {
            return Err("会话已存在，请换一个会话再启动".to_string());
        }

        let (program, args) = prepare_command(&request.binary, request.args.clone());
        let started_value = self
            .backend
            .rpc(
                protocol::BACKGROUND_PTY_START,
                json!({
                    "sessionId": request.session_id,
                    "program": program,
                    "args": args,
                    "cwd": request.cwd.to_string_lossy(),
                    "rows": request.rows.max(1),
                    "cols": request.cols.max(1),
                }),
            )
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
            return Err(self.cleanup_failed_start(
                &started.session_id,
                &request,
                failure,
                false,
            ));
        }

        let subscribed = match self.backend.subscribe(&request.session_id, 0) {
            Ok(subscribed) => subscribed,
            Err(error) if is_exited_subscription_error(&error) => {
                return self.finish_fast_exit(request, error);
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
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                failure,
                true,
            ));
        }
        let initial_bytes = match decode_output_base64(&subscription.output_base64) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(self.cleanup_failed_start(
                    &request.session_id,
                    &request,
                    error,
                    true,
                ));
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
        state.raw_offset = subscription.output_end_offset;
        state.daemon_state = subscription.session.state;
        let info = state.info.clone();
        let shared = Arc::new(SharedDaemonState {
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        let session = Arc::new(DaemonSession {
            shared,
            stop: Arc::new(AtomicBool::new(false)),
            thread: Mutex::new(None),
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(request.session_id.clone(), Arc::clone(&session));

        let thread_session = Arc::clone(&session);
        let thread_backend = Arc::clone(&self.backend);
        let session_id = request.session_id.clone();
        let subscription_id = subscription.subscription_id;
        let handle = thread::Builder::new()
            .name(format!("agentterm-pty-{session_id}"))
            .spawn(move || {
                run_subscription(
                    session_id,
                    subscription_id,
                    subscribed.stream,
                    thread_session,
                    thread_backend,
                    sink,
                );
            });
        match handle {
            Ok(handle) => {
                if let Ok(mut slot) = session.thread.lock() {
                    *slot = Some(handle);
                }
                Ok(info)
            }
            Err(error) => {
                let failure = format!("无法启动后台 PTY 输出线程：{error}");
                Err(self.cleanup_failed_start(
                    &request.session_id,
                    &request,
                    failure,
                    true,
                ))
            }
        }
    }

    fn finish_fast_exit(
        &self,
        request: DaemonPtyStartRequest,
        subscribe_error: DaemonPtyStreamError,
    ) -> Result<SessionInfo, String> {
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
        if snapshot.session.state != BackgroundPtyState::Exited {
            let failure = format!("无法订阅后台 PTY 输出流：{subscribe_error}");
            return Err(self.cleanup_failed_start(
                &request.session_id,
                &request,
                failure,
                true,
            ));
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
                return Err(self.cleanup_failed_start(
                    &request.session_id,
                    &request,
                    error,
                    true,
                ));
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
        let text = state.decoder.push(&bytes);
        append_output(&mut state, &text);
        let tail = state.decoder.finish();
        append_output(&mut state, &tail);
        state.raw_offset = snapshot.session.offset;
        state.local_status = LocalStatus::Exited;
        state.input_blocked = true;
        state.exit_emitted = true;
        let info = state.info.clone();
        let session = Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread: Mutex::new(None),
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(request.session_id, session);
        Ok(info)
    }

    fn cleanup_failed_start(
        &self,
        daemon_session_id: &str,
        request: &DaemonPtyStartRequest,
        startup_failure: String,
        update_existing: bool,
    ) -> String {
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
                match self.retain_failed_start(
                    daemon_session_id,
                    request,
                    &reason,
                    update_existing,
                ) {
                    Ok(()) => reason,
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
        if let Some(existing) = self.get(session_id)? {
            if !update_existing {
                return Ok(());
            }
            let mut state = existing
                .shared
                .state
                .lock()
                .map_err(|_| "无法更新后台 PTY 失败会话状态".to_string())?;
            mark_failed_state(&mut state, reason);
            existing.shared.changed.notify_all();
            return Ok(());
        }
        let mut state = new_session_state(request, BackgroundPtyState::StopFailed);
        state.info.id = session_id.to_string();
        mark_failed_state(&mut state, reason);
        let session = Arc::new(DaemonSession {
            shared: Arc::new(SharedDaemonState {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread: Mutex::new(None),
        });
        self.sessions
            .lock()
            .map_err(|_| "后台 PTY 会话表暂时不可用，请重试".to_string())?
            .insert(session_id.to_string(), session);
        Ok(())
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
            let Ok(state) = session.shared.state.lock() else {
                continue;
            };
            let daemon_state = daemon_live
                .as_ref()
                .and_then(|states| states.get(&session_id).copied());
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

    pub(super) fn stop(&self, session_id: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Err("会话不存在或已结束".to_string());
        };
        {
            let state = session
                .shared
                .state
                .lock()
                .map_err(|_| "无法读取后台 PTY 会话状态".to_string())?;
            if matches!(&state.local_status, LocalStatus::Exited) {
                return Err("会话不存在或已结束".to_string());
            }
        }
        match self.backend.rpc(
            protocol::BACKGROUND_PTY_STOP,
            json!({ "sessionId": session_id }),
        ) {
            Ok(_) => Ok(()),
            Err(error) => {
                if error.contains("未确认")
                    || error.contains("无法确认")
                    || error.contains("STOP_UNCONFIRMED")
                {
                    if let Ok(mut state) = session.shared.state.lock() {
                        state.daemon_state = BackgroundPtyState::StopFailed;
                        state.input_blocked = true;
                    }
                }
                Err(error)
            }
        }
    }

    pub(super) fn forget(&self, session_id: &str) -> Result<(), String> {
        let Some(session) = self.get(session_id)? else {
            return Ok(());
        };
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
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(session_id);
        }
        session.stop.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = session.thread.lock()
            && let Some(handle) = slot.take()
        {
            let _ = handle.join();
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
}

fn new_session_state(
    request: &DaemonPtyStartRequest,
    daemon_state: BackgroundPtyState,
) -> DaemonSessionState {
    DaemonSessionState {
        info: SessionInfo {
            id: request.session_id.clone(),
            tool_id: request.tool_id.clone(),
            tool_name: request.tool_name.clone(),
            project_path: request.project_path.clone(),
            title: request.title.clone(),
            cli_session_id: request.cli_session_id.clone(),
            schedule_task_available: Some(false),
            daemon_failure_reason: None,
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
    state.info.daemon_failure_reason = Some(reason.to_string());
}

fn local_snapshot(state: &DaemonSessionState, running: bool) -> SessionSnapshot {
    SessionSnapshot {
        data: state.output.data.clone(),
        offset: state.output.end_offset,
        running,
        input_blocked: state.input_blocked,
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

fn run_subscription(
    session_id: String,
    subscription_id: String,
    mut stream: Box<dyn DaemonPtyStream>,
    session: Arc<DaemonSession>,
    backend: Arc<dyn DaemonPtyBackend>,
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
                    fail_session(&session, &backend, &sink, &session_id, failure);
                    return;
                }
            }
            Ok(Some(event)) if event.method == protocol::BACKGROUND_PTY_EXIT => {
                match apply_exit_event(&session, &sink, &session_id, &subscription_id, event.params)
                {
                    Ok(()) => return,
                    Err(failure) => {
                        fail_session(&session, &backend, &sink, &session_id, failure);
                        return;
                    }
                }
            }
            Ok(Some(_)) => continue,
            Err(error) => {
                if session.stop.load(Ordering::SeqCst) {
                    return;
                }
                fail_session(&session, &backend, &sink, &session_id, error.into());
                return;
            }
        }
    }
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
    let reason = daemon_exit_reason(&params.session);
    let tail_event = {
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
        sink.emit_output(expected_session_id, event);
    }
    sink.emit_exit(
        expected_session_id,
        SessionExit {
            id: expected_session_id.to_string(),
            reason,
        },
    );
    Ok(())
}

fn fail_session(
    session: &DaemonSession,
    backend: &Arc<dyn DaemonPtyBackend>,
    sink: &Arc<dyn SessionEventSink>,
    session_id: &str,
    failure: StreamFailure,
) {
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
        state.info.daemon_failure_reason = Some(failure.message.clone());
        state.input_blocked = true;
        state.exit_emitted = true;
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
    let _ = backend.rpc(
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        json!({ "sessionId": session_id }),
    );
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

    use agentterm_core::protocol::{BackgroundPtyInputResult, RpcResult};

    struct RecordingSink {
        outputs: Mutex<Vec<SessionOutput>>,
        exits: Mutex<Vec<SessionExit>>,
    }

    impl RecordingSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                outputs: Mutex::new(Vec::new()),
                exits: Mutex::new(Vec::new()),
            })
        }

        fn outputs(&self) -> Vec<SessionOutput> {
            self.outputs.lock().unwrap().clone()
        }

        fn exits(&self) -> Vec<SessionExit> {
            self.exits.lock().unwrap().clone()
        }
    }

    impl SessionEventSink for RecordingSink {
        fn emit_output(&self, _session_id: &str, event: SessionOutput) {
            self.outputs.lock().unwrap().push(event);
        }

        fn emit_exit(&self, _session_id: &str, event: SessionExit) {
            self.exits.lock().unwrap().push(event);
        }
    }

    struct FakeStream {
        receiver: Receiver<Result<Option<RpcEvent>, DaemonPtyStreamError>>,
    }

    impl DaemonPtyStream for FakeStream {
        fn receive(&mut self) -> Result<Option<RpcEvent>, DaemonPtyStreamError> {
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

    struct FakeBackend {
        capability: Result<(), String>,
        initial_output: Vec<u8>,
        reset_required: bool,
        subscribe_error: Mutex<Option<DaemonPtyStreamError>>,
        start_response_session_id: Mutex<Option<String>>,
        rpc_errors: Mutex<Vec<(String, String)>>,
        calls: Mutex<Vec<(String, Value)>>,
        event_senders: Mutex<Vec<Sender<Result<Option<RpcEvent>, DaemonPtyStreamError>>>>,
        snapshot_state: Mutex<BackgroundPtySession>,
    }

    impl FakeBackend {
        fn new(initial_output: Vec<u8>) -> Arc<Self> {
            Arc::new(Self {
                capability: Ok(()),
                initial_output,
                reset_required: false,
                subscribe_error: Mutex::new(None),
                start_response_session_id: Mutex::new(None),
                rpc_errors: Mutex::new(Vec::new()),
                calls: Mutex::new(Vec::new()),
                event_senders: Mutex::new(Vec::new()),
                snapshot_state: Mutex::new(synthetic_session("pty-fake", 0)),
            })
        }

        fn calls(&self) -> Vec<(String, Value)> {
            self.calls.lock().unwrap().clone()
        }

        fn send_event(&self, event: Result<Option<RpcEvent>, DaemonPtyStreamError>) {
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
    }

    impl DaemonPtyBackend for FakeBackend {
        fn ensure_capability(&self) -> Result<(), String> {
            self.capability.clone()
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
                    let snapshot = BackgroundPtySnapshot {
                        session: self.snapshot_state.lock().unwrap().clone(),
                        output_base64: BASE64.encode(&self.initial_output),
                    };
                    Ok(RpcResult::BackgroundPtySnapshot(snapshot).into_value())
                }
                protocol::BACKGROUND_PTY_LIST => Ok(RpcResult::BackgroundPtySessions(vec![
                    self.snapshot_state.lock().unwrap().clone(),
                ])
                .into_value()),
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
            let subscription = BackgroundPtySubscription {
                subscription_id: "pty-sub-fake".to_string(),
                session: synthetic_session(session_id, self.initial_output.len() as u64),
                output_base64: BASE64.encode(&self.initial_output),
                requested_offset: Some(after_offset),
                output_start_offset: after_offset,
                output_end_offset: self.initial_output.len() as u64,
                reset_required: self.reset_required,
            };
            Ok(SubscribedDaemonPty {
                subscription,
                stream: Box::new(FakeStream { receiver }),
            })
        }
    }

    fn synthetic_session(session_id: &str, offset: u64) -> BackgroundPtySession {
        BackgroundPtySession {
            session_id: session_id.to_string(),
            state: BackgroundPtyState::Running,
            pid: Some(42),
            rows: 24,
            cols: 80,
            offset,
            replay_start_offset: 0,
            replay_bytes: offset as usize,
            input_blocked: false,
            exit_code: None,
            exit_reason: None,
            stop_error: None,
            created_at_ms: 1,
        }
    }

    fn start_request(session_id: &str) -> DaemonPtyStartRequest {
        DaemonPtyStartRequest {
            session_id: session_id.to_string(),
            tool_id: "codex".to_string(),
            tool_name: "Codex".to_string(),
            project_path: "E:\\project".to_string(),
            cwd: std::path::PathBuf::from("E:\\project"),
            binary: std::path::PathBuf::from("codex"),
            args: vec!["--sandbox".to_string(), "workspace-write".to_string()],
            rows: 24,
            cols: 80,
            cli_session_id: Some("cli-session-1".to_string()),
            title: Some("测试会话".to_string()),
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

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if condition() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("条件在超时前未满足");
    }

    #[test]
    fn daemon_switch_is_explicit_and_default_off() {
        assert!(!parse_daemon_pty_switch(None).unwrap());
        assert!(!parse_daemon_pty_switch(Some("")).unwrap());
        assert!(!parse_daemon_pty_switch(Some("0")).unwrap());
        assert!(!parse_daemon_pty_switch(Some("false")).unwrap());
        assert!(parse_daemon_pty_switch(Some("1")).unwrap());
        assert!(parse_daemon_pty_switch(Some("true")).unwrap());
        assert!(parse_daemon_pty_switch(Some("yes")).is_err());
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
        let error = sessions
            .start_with_sink(start_request("pty-no-capability"), sink)
            .unwrap_err();
        assert!(error.contains("pty/direct"));
        assert!(backend.calls().is_empty());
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
    fn initial_reset_required_fails_explicitly_and_stops_started_process() {
        let mut backend = FakeBackend::new(Vec::new());
        Arc::get_mut(&mut backend).unwrap().reset_required = true;
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        let error = sessions
            .start_with_sink(start_request("session-reset"), sink)
            .unwrap_err();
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
    }

    #[test]
    fn mismatched_start_response_stops_the_actual_daemon_session() {
        let backend = FakeBackend::new(Vec::new());
        *backend.start_response_session_id.lock().unwrap() = Some("pty-actual-other".to_string());
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let error = sessions
            .start_with_sink(
                start_request("session-requested"),
                RecordingSink::new(),
            )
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
        let error = sessions
            .start_with_sink(
                start_request("session-cleanup-failed"),
                RecordingSink::new(),
            )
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
        assert!(failed
            .daemon_failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("清理未确认")));

        let snapshot_error = sessions
            .snapshot("session-cleanup-failed")
            .unwrap_err();
        assert!(snapshot_error.contains("快照不可信"));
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
        sessions
            .start_with_sink(start_request("session-exit"), sink.clone())
            .unwrap();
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
        assert_eq!(sink.exits().remove(0).reason, "exit code: 0");
        assert_eq!(sink.outputs().last().unwrap().data, "bye");
        backend.set_snapshot_state(BackgroundPtyState::Exited, 3);
        let snapshot = sessions.snapshot("session-exit").unwrap().unwrap();
        assert!(!snapshot.running);
        assert!(snapshot.input_blocked);
        assert_eq!(snapshot.data, "bye");
    }

    #[test]
    fn fast_exit_before_subscribe_builds_a_finished_snapshot_session() {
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
        let sessions = DaemonPtySessions::with_backend(backend.clone());
        let sink = RecordingSink::new();
        sessions
            .start_with_sink(start_request("session-fast-exit"), sink)
            .unwrap();
        let snapshot = sessions.snapshot("session-fast-exit").unwrap().unwrap();
        assert!(!snapshot.running);
        assert!(snapshot.input_blocked);
        assert_eq!(snapshot.data, "hello");
    }
}
