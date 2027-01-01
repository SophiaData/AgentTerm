//! Daemon-owned direct PTY sessions.
//!
//! This service is opt-in and in-memory only. It owns every PTY master,
//! child process, Windows Job or Unix process group it creates, keeps a
//! bounded byte replay window, and never treats persisted metadata as proof
//! that a process is alive.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agentterm_core::protocol::{
    BACKGROUND_PTY_EXIT, BACKGROUND_PTY_OUTPUT, BackgroundPtyAttachment, BackgroundPtyInputResult,
    BackgroundPtySession, BackgroundPtySnapshot, BackgroundPtyState, BackgroundPtySubscription,
    RpcEvent,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

#[cfg(windows)]
type ManagedChildAndJob = (
    Box<dyn portable_pty::Child + Send + Sync>,
    Box<dyn portable_pty::JobControl>,
);

pub const MAX_SESSIONS: usize = 16;
pub const MAX_REPLAY_BYTES: usize = 128 * 1024;
pub const MAX_INPUT_REQUEST_BYTES: usize = 16 * 1024;
pub const WRITE_CHUNK_BYTES: usize = 4 * 1024;
pub const MAX_SUBSCRIBERS_PER_SESSION: usize = 8;
pub const MAX_SUBSCRIBER_BUFFER_BYTES: usize = 256 * 1024;
pub const MAX_STREAM_CHUNK_BYTES: usize = 8 * 1024;
const WRITE_BACKLOG_LIMIT: usize = 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_CONFIRM_TIMEOUT: Duration = Duration::from_secs(10);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PROGRAM_BYTES: usize = 4096;
const MAX_ARGUMENT_COUNT: usize = 64;
const MAX_ARGUMENT_BYTES: usize = 4096;
const MAX_ARGUMENT_TOTAL_BYTES: usize = 16 * 1024;
const MAX_TERMINAL_DIMENSION: u16 = 500;
const SCHEDULE_TOKEN_ENV: &str = "AGENTTERM_SCHEDULE_TOKEN";

const INPUT_BLOCKED_MESSAGE: &str =
    "输入送达状态未确认，该后台会话已封锁输入；请读取快照并显式停止会话，不要重试原输入";
const STOP_UNCONFIRMED_MESSAGE: &str =
    "无法确认整个受管进程树退出；会话已保留且禁止重复停止、输入或缩放";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundPtyError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl BackgroundPtyError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "INVALID_PARAMS",
            message: message.into(),
            retryable: false,
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "INTERNAL",
            message: message.into(),
            retryable: true,
        }
    }

    fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
        }
    }

    fn stop_unconfirmed(detail: impl AsRef<str>) -> Self {
        Self {
            code: "STOP_UNCONFIRMED",
            message: format!("{STOP_UNCONFIRMED_MESSAGE}：{}", detail.as_ref()),
            retryable: false,
        }
    }
}

pub struct StartRequest {
    pub session_id: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub rows: u16,
    pub cols: u16,
    pub schedule_token: Option<String>,
}

pub struct BackgroundPtyStream {
    pub response: BackgroundPtySubscription,
    pub(crate) subscriber: Arc<Mutex<OutputSubscriber>>,
    pub(crate) overflowed: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct OutputWake {
    generation: Mutex<u64>,
    changed: Condvar,
}

impl OutputWake {
    pub(crate) fn generation(&self) -> u64 {
        match self.generation.lock() {
            Ok(value) => *value,
            Err(_) => 0,
        }
    }

    pub(crate) fn notify(&self) {
        if let Ok(mut generation) = self.generation.lock() {
            *generation = generation.wrapping_add(1);
            self.changed.notify_all();
        }
    }

    pub(crate) fn wait_for_change(&self, observed: u64, timeout: Duration) {
        let Ok(generation) = self.generation.lock() else {
            return;
        };
        if *generation == observed {
            let _ = self.changed.wait_timeout(generation, timeout);
        }
    }
}

pub struct BackgroundPtyService {
    sessions: Mutex<HashMap<String, Arc<ManagedPtySession>>>,
    start_gate: Mutex<()>,
}

fn parse_background_pty_switch(value: Option<&str>) -> Result<bool, String> {
    let normalized = value.map(|value| value.trim().to_ascii_lowercase());
    match normalized.as_deref() {
        None | Some("") | Some("1") | Some("true") => Ok(true),
        Some("0") | Some("false") => Ok(false),
        Some(_) => Err("AGENTTERM_BACKGROUND_PTY 只能是 0、1、false 或 true".to_string()),
    }
}

impl Default for BackgroundPtyService {
    fn default() -> Self {
        Self::new()
    }
}

impl BackgroundPtyService {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            start_gate: Mutex::new(()),
        }
    }

    /// The service is published by default and can be disabled explicitly with
    /// `AGENTTERM_BACKGROUND_PTY=0` or `false`.
    pub fn from_env() -> Result<Option<Arc<Self>>, String> {
        let enabled = match std::env::var("AGENTTERM_BACKGROUND_PTY") {
            Ok(value) => parse_background_pty_switch(Some(&value))?,
            Err(std::env::VarError::NotPresent) => parse_background_pty_switch(None)?,
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err("AGENTTERM_BACKGROUND_PTY 不是有效文本".to_string());
            }
        };
        Ok(enabled.then(|| Arc::new(Self::new())))
    }

    pub fn start(&self, request: StartRequest) -> Result<BackgroundPtySession, BackgroundPtyError> {
        let _start_guard = self
            .start_gate
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?;
        let rows = validate_dimension(request.rows, "rows")?;
        let cols = validate_dimension(request.cols, "cols")?;
        let schedule_token = validate_schedule_token(request.schedule_token.as_deref())?;
        let program = validate_program(&request.program)?;
        let args = validate_arguments(&request.args)?;
        let cwd = validate_cwd(&request.cwd)?;
        if let Some(session_id) = request.session_id.as_deref() {
            validate_session_id(session_id)?;
        }

        {
            let sessions = self
                .sessions
                .lock()
                .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?;
            if let Some(session_id) = request.session_id.as_deref()
                && sessions.contains_key(session_id)
            {
                return Err(BackgroundPtyError::conflict(
                    "SESSION_EXISTS",
                    "后台 PTY 会话标识已存在",
                ));
            }
            ensure_capacity_available(&sessions)?;
        }
        let session_id = match request.session_id {
            Some(session_id) => session_id,
            None => self.next_session_id()?,
        };

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| BackgroundPtyError::internal(format!("无法创建 PTY：{error}")))?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| BackgroundPtyError::internal(format!("无法读取 PTY：{error}")))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| BackgroundPtyError::internal(format!("无法写入 PTY：{error}")))?;

        let mut command = CommandBuilder::new(&program);
        for argument in &args {
            command.arg(argument);
        }
        command.cwd(cwd.as_os_str());
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("PYTHONUTF8", "1");
        command.env("PYTHONIOENCODING", "utf-8");
        command.env_remove(SCHEDULE_TOKEN_ENV);
        if let Some(schedule_token) = schedule_token.as_deref() {
            command.env(SCHEDULE_TOKEN_ENV, schedule_token);
        }

        #[cfg(windows)]
        let (child, job) = spawn_in_job(&*pair.slave, command)?;
        #[cfg(unix)]
        let mut child = spawn_unix(&*pair.slave, command)?;
        drop(pair.slave);

        let root_pid = child.process_id();
        #[cfg(unix)]
        let pgid = match pair
            .master
            .process_group_leader()
            .or_else(|| root_pid.and_then(|pid| libc::pid_t::try_from(pid).ok()))
        {
            Some(pgid) => pgid,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(BackgroundPtyError::internal(
                    "无法确认后台 PTY 的 Unix 进程组",
                ));
            }
        };

        let mut process = SessionProcess {
            master: pair.master,
            child,
            #[cfg(unix)]
            pgid,
            #[cfg(windows)]
            job,
        };

        let writer = match PtyWriter::spawn(writer) {
            Ok(writer) => writer,
            Err(error) => {
                let _ = terminate_process_tree(&mut process);
                return Err(error);
            }
        };
        let output = Arc::new(Mutex::new(OutputBuffer::default()));
        let reader_done = Arc::new((Mutex::new(false), Condvar::new()));
        if let Err(error) = spawn_reader(
            reader,
            Arc::clone(&output),
            Arc::clone(&reader_done),
            session_id.clone(),
        ) {
            writer.block();
            let _ = terminate_process_tree(&mut process);
            return Err(error);
        }

        let session = Arc::new(ManagedPtySession {
            id: session_id.clone(),
            created_at_ms: now_ms(),
            state: Mutex::new(SessionState {
                process: Some(process),
                rows,
                cols,
                status: BackgroundPtyState::Running,
                root_pid,
                exit_code: None,
                exit_reason: None,
                stop_error: None,
                stop_in_progress: false,
                exit_event_sent: false,
            }),
            writer,
            output,
            reader_done,
            input_in_flight: Arc::new(AtomicBool::new(false)),
        });
        if let Err(error) = spawn_watcher(&session) {
            session.force_shutdown();
            return Err(error);
        }

        let insertion = {
            let mut sessions = match self.sessions.lock() {
                Ok(sessions) => sessions,
                Err(_) => {
                    session.force_shutdown();
                    return Err(BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"));
                }
            };
            if sessions.contains_key(&session_id) {
                Err(BackgroundPtyError::conflict(
                    "SESSION_EXISTS",
                    "后台 PTY 会话标识已存在",
                ))
            } else {
                match evict_oldest_exited_if_full(&mut sessions) {
                    Err(error) => Err(error),
                    Ok(evicted) => match sessions.entry(session_id) {
                        Entry::Vacant(entry) => {
                            entry.insert(Arc::clone(&session));
                            Ok(evicted)
                        }
                        Entry::Occupied(_) => Err(BackgroundPtyError::conflict(
                            "SESSION_EXISTS",
                            "后台 PTY 会话标识已存在",
                        )),
                    },
                }
            }
        };
        let evicted = match insertion {
            Ok(evicted) => evicted,
            Err(error) => {
                session.force_shutdown();
                return Err(error);
            }
        };
        if let Some(evicted) = evicted {
            evicted.clear_subscribers();
        }
        self.session_view(&session)
    }

    pub fn list(&self) -> Result<Vec<BackgroundPtySession>, BackgroundPtyError> {
        let sessions: Vec<_> = self
            .sessions
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?
            .values()
            .cloned()
            .collect();
        let mut views = Vec::with_capacity(sessions.len());
        for session in sessions {
            views.push(self.session_view(&session)?);
        }
        views.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        Ok(views)
    }

    pub fn snapshot(&self, session_id: &str) -> Result<BackgroundPtySnapshot, BackgroundPtyError> {
        let session = self.session(session_id)?;
        let (view, output, _, _) = capture_snapshot(&session, None)?;
        Ok(BackgroundPtySnapshot {
            session: view,
            output_base64: output,
        })
    }

    pub fn attach(
        &self,
        session_id: &str,
        after_offset: Option<u64>,
    ) -> Result<BackgroundPtyAttachment, BackgroundPtyError> {
        let session = self.session(session_id)?;
        let (view, output, reset_required, requested_offset) =
            capture_snapshot(&session, after_offset)?;
        Ok(BackgroundPtyAttachment {
            session: view,
            output_base64: output,
            requested_offset,
            reset_required,
        })
    }

    pub fn subscribe(
        &self,
        session_id: &str,
        after_offset: Option<u64>,
    ) -> Result<BackgroundPtyStream, BackgroundPtyError> {
        self.subscribe_with_wake(session_id, after_offset, Arc::new(OutputWake::default()))
    }

    pub(crate) fn subscribe_with_wake(
        &self,
        session_id: &str,
        after_offset: Option<u64>,
        wake: Arc<OutputWake>,
    ) -> Result<BackgroundPtyStream, BackgroundPtyError> {
        let session = self.session(session_id)?;
        let state = session
            .state
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
        ensure_running_state(&state)?;
        let mut output = session
            .output
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 输出缓存暂时不可用"))?;
        if output.subscribers.len() >= MAX_SUBSCRIBERS_PER_SESSION {
            return Err(BackgroundPtyError::conflict(
                "LIMIT_EXCEEDED",
                format!("同一后台 PTY 会话最多 {MAX_SUBSCRIBERS_PER_SESSION} 个流订阅"),
            ));
        }
        let (bytes, reset_required) = select_replay(&output, after_offset)?;
        let output_end_offset = output.end_offset;
        let output_start_offset = output_end_offset.saturating_sub(bytes.len() as u64);
        let subscription_id = next_subscription_id(&output)?;
        let overflowed = Arc::new(AtomicBool::new(false));
        let view = background_pty_view(&session, &state, &output);
        let subscriber = Arc::new(Mutex::new(OutputSubscriber {
            pending: Vec::new(),
            pending_offset: output_end_offset,
            next_offset: output_end_offset,
            exit: None,
            overflowed: Arc::clone(&overflowed),
            wake,
        }));
        output
            .subscribers
            .insert(subscription_id.clone(), Arc::clone(&subscriber));
        Ok(BackgroundPtyStream {
            response: BackgroundPtySubscription {
                subscription_id,
                session: view,
                output_base64: BASE64.encode(bytes),
                requested_offset: after_offset,
                output_start_offset,
                output_end_offset,
                reset_required,
            },
            subscriber,
            overflowed,
        })
    }

    pub fn unsubscribe(
        &self,
        session_id: &str,
        subscription_id: &str,
    ) -> Result<(), BackgroundPtyError> {
        validate_session_id(session_id)?;
        validate_session_id(subscription_id)?;
        let session = self
            .sessions
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?
            .get(session_id)
            .cloned();
        let Some(session) = session else {
            return Ok(());
        };
        session
            .output
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 输出缓存暂时不可用"))?
            .subscribers
            .remove(subscription_id);
        Ok(())
    }

    pub fn input(
        &self,
        session_id: &str,
        data: &str,
    ) -> Result<BackgroundPtyInputResult, BackgroundPtyError> {
        validate_input(data)?;
        let session = self.session(session_id)?;
        self.ensure_running(&session)?;
        let _guard = InputGate::acquire(&session.input_in_flight)?;
        self.ensure_running(&session)?;
        session.writer.send(data.as_bytes())?;
        Ok(BackgroundPtyInputResult {
            session: self.session_view(&session)?,
            bytes_written: data.len(),
        })
    }

    pub fn resize(
        &self,
        session_id: &str,
        rows: u16,
        cols: u16,
    ) -> Result<BackgroundPtySession, BackgroundPtyError> {
        let rows = validate_dimension(rows, "rows")?;
        let cols = validate_dimension(cols, "cols")?;
        let session = self.session(session_id)?;
        {
            let mut state = session
                .state
                .lock()
                .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
            ensure_running_state(&state)?;
            let process = state
                .process
                .as_ref()
                .ok_or_else(|| BackgroundPtyError::internal("后台 PTY 进程句柄缺失"))?;
            process
                .master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|error| {
                    BackgroundPtyError::internal(format!("无法调整 PTY 尺寸：{error}"))
                })?;
            state.rows = rows;
            state.cols = cols;
        }
        self.session_view(&session)
    }

    pub fn block_input(
        &self,
        session_id: &str,
    ) -> Result<BackgroundPtySession, BackgroundPtyError> {
        let session = self.session(session_id)?;
        session.writer.block();
        self.session_view(&session)
    }

    pub fn stop(&self, session_id: &str) -> Result<BackgroundPtySession, BackgroundPtyError> {
        let session = self.session(session_id)?;
        self.stop_with(&session, terminate_process_tree)
    }

    pub fn forget(&self, session_id: &str) -> Result<(), BackgroundPtyError> {
        validate_session_id(session_id)?;
        let removed = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?;
            let session = sessions
                .get(session_id)
                .cloned()
                .ok_or_else(|| BackgroundPtyError::conflict("NOT_FOUND", "后台 PTY 会话不存在"))?;
            let state = session
                .state
                .lock()
                .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
            match state.status {
                BackgroundPtyState::Exited => {
                    drop(state);
                    sessions.remove(session_id);
                    Some(session)
                }
                BackgroundPtyState::Running => {
                    return Err(BackgroundPtyError::conflict(
                        "SESSION_RUNNING",
                        "后台 PTY 会话仍在运行，不能移除",
                    ));
                }
                BackgroundPtyState::StopFailed => {
                    let detail = state
                        .stop_error
                        .clone()
                        .unwrap_or_else(|| "之前的停止结果未确认".to_string());
                    return Err(BackgroundPtyError::stop_unconfirmed(detail));
                }
            }
        };
        if let Some(session) = removed {
            session.clear_subscribers();
        }
        Ok(())
    }

    fn stop_with(
        &self,
        session: &Arc<ManagedPtySession>,
        terminate: impl FnOnce(&mut SessionProcess) -> Result<Option<u32>, String>,
    ) -> Result<BackgroundPtySession, BackgroundPtyError> {
        session.writer.block();
        let mut process = {
            let mut state = session
                .state
                .lock()
                .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
            if let Some(error) = state.stop_error.clone() {
                return Err(BackgroundPtyError::stop_unconfirmed(error));
            }
            match state.status {
                BackgroundPtyState::Exited => {
                    return Err(BackgroundPtyError::conflict(
                        "SESSION_EXITED",
                        "后台 PTY 会话已退出，不能重复停止",
                    ));
                }
                BackgroundPtyState::StopFailed => {
                    return Err(BackgroundPtyError::stop_unconfirmed("之前的停止结果未确认"));
                }
                BackgroundPtyState::Running if state.stop_in_progress => {
                    return Err(BackgroundPtyError::conflict(
                        "STOP_IN_PROGRESS",
                        "后台 PTY 会话正在执行停止，禁止重复停止",
                    ));
                }
                BackgroundPtyState::Running => {}
            }
            let Some(process) = state.process.take() else {
                let detail = "受管进程句柄缺失，无法确认进程树退出";
                state.status = BackgroundPtyState::StopFailed;
                state.stop_error = Some(detail.to_string());
                return Err(BackgroundPtyError::stop_unconfirmed(detail));
            };
            state.stop_in_progress = true;
            process
        };

        match terminate(&mut process) {
            Ok(exit_code) => {
                let _ = wait_for_reader(&session.reader_done, DRAIN_TIMEOUT);
                {
                    let mut state = session
                        .state
                        .lock()
                        .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
                    state.stop_in_progress = false;
                    state.status = BackgroundPtyState::Exited;
                    state.exit_code = exit_code.or(state.exit_code);
                    state.exit_reason = Some("stopped".into());
                    state.stop_error = None;
                    drop(process);
                    notify_exit_locked(session, &mut state);
                }
                self.session_view(session)
            }
            Err(detail) => {
                let message = {
                    let mut state = session
                        .state
                        .lock()
                        .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
                    state.stop_in_progress = false;
                    state.status = BackgroundPtyState::StopFailed;
                    state.stop_error = Some(detail.clone());
                    state.process = Some(process);
                    detail
                };
                Err(BackgroundPtyError::stop_unconfirmed(message))
            }
        }
    }

    fn session(&self, session_id: &str) -> Result<Arc<ManagedPtySession>, BackgroundPtyError> {
        validate_session_id(session_id)?;
        self.sessions
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?
            .get(session_id)
            .cloned()
            .ok_or_else(|| BackgroundPtyError::conflict("NOT_FOUND", "后台 PTY 会话不存在"))
    }

    fn ensure_running(&self, session: &ManagedPtySession) -> Result<(), BackgroundPtyError> {
        let state = session
            .state
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
        ensure_running_state(&state)
    }

    fn session_view(
        &self,
        session: &ManagedPtySession,
    ) -> Result<BackgroundPtySession, BackgroundPtyError> {
        let state = session
            .state
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
        let output = session
            .output
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 输出缓存暂时不可用"))?;
        Ok(background_pty_view(session, &state, &output))
    }

    fn next_session_id(&self) -> Result<String, BackgroundPtyError> {
        let existing = self
            .sessions
            .lock()
            .map_err(|_| BackgroundPtyError::internal("后台 PTY 会话表暂时不可用"))?;
        for _ in 0..8 {
            let token = crate::storage::random_token().map_err(|error| {
                BackgroundPtyError::internal(format!("无法生成会话标识：{error}"))
            })?;
            let id = format!("pty-{}", &token[..24]);
            if !existing.contains_key(&id) {
                return Ok(id);
            }
        }
        Err(BackgroundPtyError::internal(
            "无法生成唯一的后台 PTY 会话标识",
        ))
    }
}

fn ensure_capacity_available(
    sessions: &HashMap<String, Arc<ManagedPtySession>>,
) -> Result<(), BackgroundPtyError> {
    if sessions.len() < MAX_SESSIONS || oldest_exited_session_id(sessions).is_some() {
        return Ok(());
    }
    Err(BackgroundPtyError::conflict(
        "LIMIT_EXCEEDED",
        format!("后台 PTY 会话最多 {MAX_SESSIONS} 个"),
    ))
}

fn oldest_exited_session_id(sessions: &HashMap<String, Arc<ManagedPtySession>>) -> Option<String> {
    sessions
        .iter()
        .filter_map(|(session_id, session)| {
            let state = session.state.lock().ok()?;
            if state.status == BackgroundPtyState::Exited {
                Some((session.created_at_ms, session_id.clone()))
            } else {
                None
            }
        })
        .min()
        .map(|(_, session_id)| session_id)
}

fn evict_oldest_exited_if_full(
    sessions: &mut HashMap<String, Arc<ManagedPtySession>>,
) -> Result<Option<Arc<ManagedPtySession>>, BackgroundPtyError> {
    if sessions.len() < MAX_SESSIONS {
        return Ok(None);
    }
    let Some(session_id) = oldest_exited_session_id(sessions) else {
        return Err(BackgroundPtyError::conflict(
            "LIMIT_EXCEEDED",
            format!("后台 PTY 会话最多 {MAX_SESSIONS} 个"),
        ));
    };
    Ok(sessions.remove(&session_id))
}

impl Drop for BackgroundPtyService {
    fn drop(&mut self) {
        let sessions: Vec<_> = self
            .sessions
            .lock()
            .map(|guard| guard.values().cloned().collect())
            .unwrap_or_default();
        for session in sessions {
            session.force_shutdown();
        }
    }
}

struct ManagedPtySession {
    id: String,
    created_at_ms: u64,
    state: Mutex<SessionState>,
    writer: PtyWriter,
    output: Arc<Mutex<OutputBuffer>>,
    reader_done: Arc<(Mutex<bool>, Condvar)>,
    input_in_flight: Arc<AtomicBool>,
}

struct SessionState {
    process: Option<SessionProcess>,
    rows: u16,
    cols: u16,
    status: BackgroundPtyState,
    root_pid: Option<u32>,
    exit_code: Option<u32>,
    exit_reason: Option<String>,
    stop_error: Option<String>,
    stop_in_progress: bool,
    exit_event_sent: bool,
}

struct SessionProcess {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    #[cfg(unix)]
    pgid: libc::pid_t,
    #[cfg(windows)]
    job: Box<dyn portable_pty::JobControl>,
}

impl ManagedPtySession {
    fn clear_subscribers(&self) {
        if let Ok(mut output) = self.output.lock() {
            output.subscribers.clear();
        }
    }

    fn force_shutdown(&self) {
        self.writer.block();
        let mut process = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.stop_in_progress {
                return;
            }
            state.stop_in_progress = true;
            state.process.take()
        };
        if let Some(process) = process.as_mut() {
            let _ = terminate_process_tree(process);
        }
        drop(process);
        let _ = wait_for_reader(&self.reader_done, DRAIN_TIMEOUT);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.stop_in_progress = false;
        let should_notify = if state.status == BackgroundPtyState::Running {
            state.status = BackgroundPtyState::Exited;
            state.exit_reason = Some("daemon shutdown".into());
            true
        } else {
            state.status == BackgroundPtyState::Exited && !state.exit_event_sent
        };
        if should_notify {
            notify_exit_locked(self, &mut state);
        }
    }
}

fn ensure_running_state(state: &SessionState) -> Result<(), BackgroundPtyError> {
    if let Some(error) = state.stop_error.as_ref() {
        return Err(BackgroundPtyError::stop_unconfirmed(error));
    }
    if state.stop_in_progress {
        return Err(BackgroundPtyError::conflict(
            "STOP_IN_PROGRESS",
            "后台 PTY 会话正在执行停止，暂时不能操作",
        ));
    }
    match state.status {
        BackgroundPtyState::Running => Ok(()),
        BackgroundPtyState::Exited => Err(BackgroundPtyError::conflict(
            "SESSION_EXITED",
            "后台 PTY 会话已退出",
        )),
        BackgroundPtyState::StopFailed => {
            Err(BackgroundPtyError::stop_unconfirmed("之前的停止结果未确认"))
        }
    }
}

fn background_pty_view(
    session: &ManagedPtySession,
    state: &SessionState,
    output: &OutputBuffer,
) -> BackgroundPtySession {
    BackgroundPtySession {
        session_id: session.id.clone(),
        state: state.status,
        pid: state.root_pid,
        rows: state.rows,
        cols: state.cols,
        offset: output.end_offset,
        replay_start_offset: output.replay_start_offset(),
        replay_bytes: output.data.len(),
        input_blocked: session.writer.is_closed(),
        exit_code: state.exit_code,
        exit_reason: state.exit_reason.clone(),
        stop_error: state.stop_error.clone(),
        created_at_ms: session.created_at_ms,
    }
}

fn capture_snapshot(
    session: &ManagedPtySession,
    after_offset: Option<u64>,
) -> Result<(BackgroundPtySession, String, bool, Option<u64>), BackgroundPtyError> {
    let state = session
        .state
        .lock()
        .map_err(|_| BackgroundPtyError::internal("后台 PTY 状态暂时不可用"))?;
    let output = session
        .output
        .lock()
        .map_err(|_| BackgroundPtyError::internal("后台 PTY 输出缓存暂时不可用"))?;
    let view = background_pty_view(session, &state, &output);
    let (bytes, reset_required) = select_replay(&output, after_offset)?;
    Ok((view, BASE64.encode(bytes), reset_required, after_offset))
}

#[derive(Default)]
struct OutputBuffer {
    data: Vec<u8>,
    end_offset: u64,
    subscribers: HashMap<String, Arc<Mutex<OutputSubscriber>>>,
}

pub(crate) struct OutputSubscriber {
    pending: Vec<u8>,
    pending_offset: u64,
    next_offset: u64,
    exit: Option<BackgroundPtySession>,
    overflowed: Arc<AtomicBool>,
    wake: Arc<OutputWake>,
}

impl OutputSubscriber {
    pub(crate) fn drain_events(
        &mut self,
        session_id: &str,
        subscription_id: &str,
    ) -> (Vec<RpcEvent>, bool) {
        let mut events = Vec::new();
        if !self.pending.is_empty() {
            let mut offset = self.pending_offset;
            for chunk in self.pending.chunks(MAX_STREAM_CHUNK_BYTES) {
                let end_offset = offset.saturating_add(chunk.len() as u64);
                events.push(RpcEvent {
                    jsonrpc: "2.0".to_string(),
                    method: BACKGROUND_PTY_OUTPUT.to_string(),
                    params: serde_json::json!({
                        "sessionId": session_id,
                        "subscriptionId": subscription_id,
                        "startOffset": offset,
                        "endOffset": end_offset,
                        "outputBase64": BASE64.encode(chunk),
                    }),
                });
                offset = end_offset;
            }
            self.pending.clear();
            self.pending_offset = offset;
        }
        if let Some(session) = self.exit.take() {
            events.push(RpcEvent {
                jsonrpc: "2.0".to_string(),
                method: BACKGROUND_PTY_EXIT.to_string(),
                params: serde_json::json!({
                    "sessionId": session_id,
                    "subscriptionId": subscription_id,
                    "session": session,
                }),
            });
            return (events, true);
        }
        (events, false)
    }
}

impl OutputBuffer {
    fn append(&mut self, _session_id: &str, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let start_offset = self.end_offset;
        let end_offset = start_offset.saturating_add(chunk.len() as u64);
        self.end_offset = end_offset;
        self.data.extend_from_slice(chunk);
        if self.data.len() > MAX_REPLAY_BYTES {
            let excess = self.data.len() - MAX_REPLAY_BYTES;
            self.data.drain(..excess);
        }
        if self.subscribers.is_empty() {
            return;
        }
        let mut failed = Vec::new();
        for (subscription_id, subscriber) in &self.subscribers {
            let mut subscriber = match subscriber.lock() {
                Ok(subscriber) => subscriber,
                Err(_) => {
                    failed.push(subscription_id.clone());
                    continue;
                }
            };
            if subscriber.next_offset != start_offset {
                subscriber.overflowed.store(true, Ordering::SeqCst);
                subscriber.wake.notify();
                failed.push(subscription_id.clone());
                continue;
            }
            if subscriber.pending.len().saturating_add(chunk.len()) > MAX_SUBSCRIBER_BUFFER_BYTES {
                subscriber.overflowed.store(true, Ordering::SeqCst);
                subscriber.wake.notify();
                failed.push(subscription_id.clone());
                continue;
            }
            if subscriber.pending.capacity() == 0 {
                subscriber
                    .pending
                    .reserve_exact(MAX_SUBSCRIBER_BUFFER_BYTES);
            }
            subscriber.pending.extend_from_slice(chunk);
            subscriber.next_offset = end_offset;
            subscriber.wake.notify();
        }
        for subscription_id in failed {
            self.subscribers.remove(&subscription_id);
        }
    }

    fn replay_start_offset(&self) -> u64 {
        self.end_offset.saturating_sub(self.data.len() as u64)
    }
}

fn next_subscription_id(output: &OutputBuffer) -> Result<String, BackgroundPtyError> {
    for _ in 0..8 {
        let token = crate::storage::random_token()
            .map_err(|error| BackgroundPtyError::internal(format!("无法生成订阅标识：{error}")))?;
        let subscription_id = format!("pty-sub-{}", &token[..24]);
        if !output.subscribers.contains_key(&subscription_id) {
            return Ok(subscription_id);
        }
    }
    Err(BackgroundPtyError::internal(
        "无法生成唯一的后台 PTY 订阅标识",
    ))
}

fn notify_exit_locked(session: &ManagedPtySession, state: &mut SessionState) {
    if state.status != BackgroundPtyState::Exited || state.exit_event_sent {
        return;
    }
    state.exit_event_sent = true;
    let Ok(mut output) = session.output.lock() else {
        return;
    };
    if output.subscribers.is_empty() {
        return;
    }
    let view = background_pty_view(session, state, &output);
    let mut failed = Vec::new();
    for (subscription_id, subscriber) in &output.subscribers {
        let Ok(mut subscriber) = subscriber.lock() else {
            failed.push(subscription_id.clone());
            continue;
        };
        if subscriber.exit.is_none() {
            subscriber.exit = Some(view.clone());
            subscriber.wake.notify();
        }
    }
    for subscription_id in failed {
        output.subscribers.remove(&subscription_id);
    }
}

fn select_replay(
    output: &OutputBuffer,
    after_offset: Option<u64>,
) -> Result<(Vec<u8>, bool), BackgroundPtyError> {
    let start = output.replay_start_offset();
    let Some(after) = after_offset else {
        return Ok((output.data.clone(), false));
    };
    if after > output.end_offset {
        return Err(BackgroundPtyError::conflict(
            "OFFSET_OUT_OF_RANGE",
            "请求的输出偏移超过当前会话已产生的字节数",
        ));
    }
    if after < start {
        return Ok((output.data.clone(), true));
    }
    let index = usize::try_from(after - start).unwrap_or(usize::MAX);
    Ok((output.data[index.min(output.data.len())..].to_vec(), false))
}

fn spawn_reader(
    mut reader: Box<dyn Read + Send>,
    output: Arc<Mutex<OutputBuffer>>,
    done: Arc<(Mutex<bool>, Condvar)>,
    session_id: String,
) -> Result<(), BackgroundPtyError> {
    std::thread::Builder::new()
        .name("agenttermd-pty-reader".into())
        .spawn(move || {
            let mut buffer = [0_u8; MAX_STREAM_CHUNK_BYTES];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let Ok(mut output) = output.lock() else {
                            break;
                        };
                        output.append(&session_id, &buffer[..count]);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            if let Ok(mut finished) = done.0.lock() {
                *finished = true;
                done.1.notify_all();
            }
        })
        .map_err(|error| BackgroundPtyError::internal(format!("无法启动 PTY 读取线程：{error}")))?;
    Ok(())
}

fn spawn_watcher(session: &Arc<ManagedPtySession>) -> Result<(), BackgroundPtyError> {
    let weak: Weak<ManagedPtySession> = Arc::downgrade(session);
    std::thread::Builder::new()
        .name("agenttermd-pty-watcher".into())
        .spawn(move || {
            loop {
                let Some(session) = weak.upgrade() else {
                    break;
                };
                let outcome = {
                    let Ok(mut state) = session.state.lock() else {
                        break;
                    };
                    if state.status != BackgroundPtyState::Running || state.stop_in_progress {
                        break;
                    }
                    let Some(process) = state.process.as_mut() else {
                        break;
                    };
                    process.poll_tree_exit()
                };
                match outcome {
                    Ok(Some(exit_code)) => {
                        session.writer.block();
                        let _ = wait_for_reader(&session.reader_done, DRAIN_TIMEOUT);
                        let Ok(mut state) = session.state.lock() else {
                            break;
                        };
                        if state.status == BackgroundPtyState::Running && !state.stop_in_progress {
                            state.status = BackgroundPtyState::Exited;
                            state.exit_code = Some(exit_code);
                            state.exit_reason = Some("exited".into());
                            state.process = None;
                            notify_exit_locked(&session, &mut state);
                        }
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(error) => {
                        eprintln!("agenttermd background PTY liveness check failed: {error}");
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
            }
        })
        .map_err(|error| BackgroundPtyError::internal(format!("无法启动 PTY 监控线程：{error}")))?;
    Ok(())
}

fn wait_for_reader(done: &Arc<(Mutex<bool>, Condvar)>, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let Ok(mut finished) = done.0.lock() else {
        return false;
    };
    while !*finished {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        match done.1.wait_timeout(finished, remaining) {
            Ok((guard, _)) => finished = guard,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(windows)]
fn spawn_in_job(
    slave: &dyn portable_pty::SlavePty,
    command: CommandBuilder,
) -> Result<ManagedChildAndJob, BackgroundPtyError> {
    slave
        .spawn_command_in_job(command)
        .map_err(|error| BackgroundPtyError::internal(format!("无法启动受管 PTY 进程：{error}")))
}

#[cfg(unix)]
fn spawn_unix(
    slave: &dyn portable_pty::SlavePty,
    command: CommandBuilder,
) -> Result<Box<dyn portable_pty::Child + Send + Sync>, BackgroundPtyError> {
    slave
        .spawn_command(command)
        .map_err(|error| BackgroundPtyError::internal(format!("无法启动受管 PTY 进程：{error}")))
}

impl SessionProcess {
    fn poll_tree_exit(&mut self) -> Result<Option<u32>, String> {
        #[cfg(windows)]
        {
            let root = self
                .child
                .try_wait()
                .map_err(|error| format!("无法读取根进程状态：{error}"))?;
            let active = self
                .job
                .active_process_count()
                .map_err(|error| format!("无法读取 Windows Job 活动进程数：{error}"))?;
            if active == 0
                && let Some(status) = root
            {
                return Ok(Some(status.exit_code()));
            }
            Ok(None)
        }
        #[cfg(unix)]
        {
            let root = self
                .child
                .try_wait()
                .map_err(|error| format!("无法读取根进程状态：{error}"))?;
            if let Some(status) = root
                && !process_group_alive(self.pgid)?
            {
                return Ok(Some(status.exit_code()));
            }
            Ok(None)
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.child
                .try_wait()
                .map(|status| status.map(|status| status.exit_code()))
                .map_err(|error| format!("无法读取根进程状态：{error}"))
        }
    }
}

fn terminate_process_tree(process: &mut SessionProcess) -> Result<Option<u32>, String> {
    #[cfg(windows)]
    {
        process.job.terminate();
        let deadline = Instant::now() + STOP_CONFIRM_TIMEOUT;
        let mut root_exit = None;
        loop {
            if root_exit.is_none() {
                root_exit = process
                    .child
                    .try_wait()
                    .map_err(|error| format!("无法读取根进程退出状态：{error}"))?
                    .map(|status| status.exit_code());
            }
            let active = process
                .job
                .active_process_count()
                .map_err(|error| format!("无法读取 Windows Job 活动进程数：{error}"))?;
            if root_exit.is_some() && active == 0 {
                return Ok(root_exit);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "等待 {} 秒后 Windows Job 仍报告 {active} 个活动进程",
                    STOP_CONFIRM_TIMEOUT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    #[cfg(unix)]
    {
        let result = unsafe { libc::kill(-process.pgid, libc::SIGKILL) };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(format!("无法终止 Unix 受管进程组：{error}"));
            }
        }
        let deadline = Instant::now() + STOP_CONFIRM_TIMEOUT;
        let mut root_exit = None;
        loop {
            if root_exit.is_none() {
                root_exit = process
                    .child
                    .try_wait()
                    .map_err(|error| format!("无法读取根进程退出状态：{error}"))?
                    .map(|status| status.exit_code());
            }
            let alive = process_group_alive(process.pgid)?;
            if root_exit.is_some() && !alive {
                return Ok(root_exit);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "等待 {} 秒后 Unix 进程组仍有存活进程",
                    STOP_CONFIRM_TIMEOUT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        process
            .child
            .kill()
            .map_err(|error| format!("无法停止受管进程：{error}"))?;
        let status = process
            .child
            .wait()
            .map_err(|error| format!("无法等待受管进程退出：{error}"))?;
        Ok(Some(status.exit_code()))
    }
}

#[cfg(unix)]
fn process_group_alive(pgid: libc::pid_t) -> Result<bool, String> {
    let result = unsafe { libc::kill(-pgid, 0) };
    if result == 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(false),
        // macOS 进程组只剩尚未回收的僵尸进程时，kill(-pgid, 0) 返回 EPERM。
        // 只要进程组仍存在就继续等待确认退出，超时后仍按停止未确认处理。
        Some(libc::EPERM) => Ok(true),
        _ => Err(format!("无法确认 Unix 进程组状态：{error}")),
    }
}

fn validate_program(program: &str) -> Result<String, BackgroundPtyError> {
    if program.is_empty() {
        return Err(BackgroundPtyError::invalid("program 不能为空"));
    }
    if program.len() > MAX_PROGRAM_BYTES || program.as_bytes().contains(&0) {
        return Err(BackgroundPtyError::invalid(format!(
            "program 不能包含 NUL 字节且最多 {MAX_PROGRAM_BYTES} 字节"
        )));
    }
    Ok(strip_windows_verbatim(PathBuf::from(program))
        .to_string_lossy()
        .into_owned())
}

fn validate_arguments(args: &[String]) -> Result<Vec<String>, BackgroundPtyError> {
    if args.len() > MAX_ARGUMENT_COUNT {
        return Err(BackgroundPtyError::invalid(format!(
            "args 最多 {MAX_ARGUMENT_COUNT} 项"
        )));
    }
    let mut total = 0usize;
    for argument in args {
        if argument.len() > MAX_ARGUMENT_BYTES || argument.as_bytes().contains(&0) {
            return Err(BackgroundPtyError::invalid(format!(
                "单个参数不能包含 NUL 字节且最多 {MAX_ARGUMENT_BYTES} 字节"
            )));
        }
        total = total.saturating_add(argument.len());
        if total > MAX_ARGUMENT_TOTAL_BYTES {
            return Err(BackgroundPtyError::invalid(format!(
                "args 总长度最多 {MAX_ARGUMENT_TOTAL_BYTES} 字节"
            )));
        }
    }
    Ok(args.to_vec())
}

fn validate_cwd(cwd: &str) -> Result<PathBuf, BackgroundPtyError> {
    if cwd.trim().is_empty() || cwd.as_bytes().contains(&0) {
        return Err(BackgroundPtyError::invalid("cwd 必须是非空目录路径"));
    }
    let path = PathBuf::from(cwd);
    let canonical = std::fs::canonicalize(&path)
        .map_err(|error| BackgroundPtyError::invalid(format!("cwd 无法访问：{error}")))?;
    if !canonical.is_dir() {
        return Err(BackgroundPtyError::invalid("cwd 必须是已存在目录"));
    }
    Ok(strip_windows_verbatim(canonical))
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

fn validate_dimension(value: u16, field: &str) -> Result<u16, BackgroundPtyError> {
    if !(1..=MAX_TERMINAL_DIMENSION).contains(&value) {
        return Err(BackgroundPtyError::invalid(format!(
            "{field} 必须在 1 到 {MAX_TERMINAL_DIMENSION} 之间"
        )));
    }
    Ok(value)
}

fn validate_session_id(session_id: &str) -> Result<(), BackgroundPtyError> {
    if session_id.is_empty()
        || session_id.len() > 80
        || !session_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(BackgroundPtyError::invalid("sessionId 无效"));
    }
    Ok(())
}

fn validate_schedule_token(token: Option<&str>) -> Result<Option<String>, BackgroundPtyError> {
    let Some(token) = token else {
        return Ok(None);
    };
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(BackgroundPtyError::invalid(
            "scheduleToken 必须是 64 位十六进制令牌",
        ));
    }
    Ok(Some(token.to_string()))
}

fn validate_input(data: &str) -> Result<(), BackgroundPtyError> {
    if data.is_empty() {
        return Err(BackgroundPtyError::invalid("data 不能为空"));
    }
    if data.len() > MAX_INPUT_REQUEST_BYTES {
        return Err(BackgroundPtyError::conflict(
            "LIMIT_EXCEEDED",
            format!("单次输入最多 {MAX_INPUT_REQUEST_BYTES} 字节"),
        ));
    }
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

struct InputGate<'a> {
    active: &'a AtomicBool,
}

impl<'a> InputGate<'a> {
    fn acquire(active: &'a AtomicBool) -> Result<Self, BackgroundPtyError> {
        if active
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(BackgroundPtyError::conflict(
                "INPUT_BUSY",
                "该后台 PTY 会话已有输入请求在途，请等待完成后再试",
            ));
        }
        Ok(Self { active })
    }
}

impl Drop for InputGate<'_> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
    }
}

struct WriteReservation {
    bytes: usize,
    queued: Arc<AtomicUsize>,
}

impl WriteReservation {
    fn acquire(queued: &Arc<AtomicUsize>, bytes: usize) -> Result<Self, BackgroundPtyError> {
        let mut current = queued.load(Ordering::SeqCst);
        loop {
            let next = current
                .checked_add(bytes)
                .filter(|next| *next <= WRITE_BACKLOG_LIMIT)
                .ok_or_else(|| {
                    BackgroundPtyError::conflict(
                        "INPUT_LIMIT",
                        "后台 PTY 输入积压超过上限，请等待当前输入完成后再试",
                    )
                })?;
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
    reply: std::sync::mpsc::Sender<Result<usize, BackgroundPtyError>>,
    deadline: Instant,
    _reservation: WriteReservation,
}

#[derive(Clone)]
struct PtyWriter {
    sender: Arc<Mutex<std::sync::mpsc::Sender<WriteRequest>>>,
    queued: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
}

impl PtyWriter {
    fn spawn(mut writer: Box<dyn Write + Send>) -> Result<Self, BackgroundPtyError> {
        let (sender, receiver) = std::sync::mpsc::channel::<WriteRequest>();
        let queued = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let dead = Arc::clone(&closed);
        std::thread::Builder::new()
            .name("agenttermd-pty-writer".into())
            .spawn(move || {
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
            })
            .map_err(|error| {
                BackgroundPtyError::internal(format!("无法启动 PTY 写入线程：{error}"))
            })?;
        Ok(Self {
            sender: Arc::new(Mutex::new(sender)),
            queued,
            closed,
        })
    }

    fn write_request(
        writer: &mut dyn Write,
        request: &WriteRequest,
        closed: &AtomicBool,
    ) -> Result<usize, BackgroundPtyError> {
        let check = || {
            if closed.load(Ordering::SeqCst) {
                Err(BackgroundPtyError::conflict(
                    "INPUT_BLOCKED",
                    INPUT_BLOCKED_MESSAGE,
                ))
            } else if Instant::now() >= request.deadline {
                Err(BackgroundPtyError::conflict(
                    "INPUT_TIMEOUT",
                    format!("终端写入超时；{INPUT_BLOCKED_MESSAGE}"),
                ))
            } else {
                Ok(())
            }
        };
        let mut offset = 0;
        while offset < request.data.len() {
            check()?;
            let end = (offset + WRITE_CHUNK_BYTES).min(request.data.len());
            match writer.write(&request.data[offset..end]) {
                Ok(0) => {
                    return Err(BackgroundPtyError::conflict(
                        "INPUT_BLOCKED",
                        format!("终端写入未完成；{INPUT_BLOCKED_MESSAGE}"),
                    ));
                }
                Ok(written) => offset += written,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(BackgroundPtyError::conflict(
                        "INPUT_BLOCKED",
                        format!("无法写入终端：{error}；{INPUT_BLOCKED_MESSAGE}"),
                    ));
                }
            }
        }
        check()?;
        writer.flush().map_err(|error| {
            BackgroundPtyError::conflict(
                "INPUT_BLOCKED",
                format!("无法刷新终端写入：{error}；{INPUT_BLOCKED_MESSAGE}"),
            )
        })?;
        check()?;
        Ok(request.data.len())
    }

    fn block(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn send(&self, data: &[u8]) -> Result<usize, BackgroundPtyError> {
        self.send_with_timeout(data, WRITE_TIMEOUT)
    }

    fn send_with_timeout(
        &self,
        data: &[u8],
        timeout: Duration,
    ) -> Result<usize, BackgroundPtyError> {
        if data.is_empty() {
            return Ok(0);
        }
        if self.is_closed() {
            return Err(BackgroundPtyError::conflict(
                "INPUT_BLOCKED",
                INPUT_BLOCKED_MESSAGE,
            ));
        }
        let reservation = WriteReservation::acquire(&self.queued, data.len())?;
        let (reply, answer) = std::sync::mpsc::channel();
        let deadline = Instant::now() + timeout;
        let sent = self
            .sender
            .lock()
            .map_err(|_| BackgroundPtyError::internal("PTY 写入通道暂时不可用"))?
            .send(WriteRequest {
                data: data.to_vec(),
                reply,
                deadline,
                _reservation: reservation,
            })
            .is_ok();
        if !sent {
            self.block();
            return Err(BackgroundPtyError::conflict(
                "INPUT_BLOCKED",
                INPUT_BLOCKED_MESSAGE,
            ));
        }
        loop {
            if self.is_closed() {
                return Err(BackgroundPtyError::conflict(
                    "INPUT_BLOCKED",
                    INPUT_BLOCKED_MESSAGE,
                ));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.block();
                return Err(BackgroundPtyError::conflict(
                    "INPUT_TIMEOUT",
                    format!("终端写入超时；{INPUT_BLOCKED_MESSAGE}"),
                ));
            }
            match answer.recv_timeout(remaining.min(Duration::from_millis(50))) {
                Ok(result) => return result,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    self.block();
                    return Err(BackgroundPtyError::conflict(
                        "INPUT_BLOCKED",
                        INPUT_BLOCKED_MESSAGE,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn drain_stream_events(stream: &BackgroundPtyStream) -> (Vec<RpcEvent>, bool) {
        let session_id = stream.response.session.session_id.clone();
        let subscription_id = stream.response.subscription_id.clone();
        stream
            .subscriber
            .lock()
            .unwrap()
            .drain_events(&session_id, &subscription_id)
    }

    #[test]
    fn background_pty_switch_is_default_on_and_can_be_disabled_explicitly() {
        assert!(parse_background_pty_switch(None).unwrap());
        assert!(parse_background_pty_switch(Some("")).unwrap());
        assert!(parse_background_pty_switch(Some("1")).unwrap());
        assert!(parse_background_pty_switch(Some(" TRUE ")).unwrap());
        assert!(!parse_background_pty_switch(Some("0")).unwrap());
        assert!(!parse_background_pty_switch(Some("false")).unwrap());
        assert!(!parse_background_pty_switch(Some(" FALSE ")).unwrap());
        for invalid in ["yes", "2", "on"] {
            assert!(parse_background_pty_switch(Some(invalid)).is_err());
        }
    }

    #[test]
    fn schedule_token_is_optional_and_strictly_sixty_four_hex_characters() {
        assert_eq!(validate_schedule_token(None).unwrap(), None);
        let token = "AbCdEf0123456789".repeat(4);
        assert_eq!(validate_schedule_token(Some(&token)).unwrap(), Some(token));
        for invalid in [
            String::new(),
            "a".repeat(63),
            "a".repeat(65),
            format!("{}g", "a".repeat(63)),
            format!(" {} ", "a".repeat(62)),
        ] {
            let error = validate_schedule_token(Some(&invalid)).unwrap_err();
            assert_eq!(error.code, "INVALID_PARAMS");
            assert!(error.message.contains("scheduleToken"));
            if !invalid.is_empty() {
                assert!(!error.message.contains(&invalid));
            }
        }
    }

    #[test]
    fn output_buffer_trims_but_keeps_monotonic_offsets_and_replay_ranges() {
        let mut output = OutputBuffer::default();
        output.append("pty-test", &vec![b'a'; MAX_REPLAY_BYTES + 10]);
        assert_eq!(output.end_offset, (MAX_REPLAY_BYTES + 10) as u64);
        assert_eq!(output.data.len(), MAX_REPLAY_BYTES);
        assert_eq!(output.replay_start_offset(), 10);

        let (before, reset) = select_replay(&output, Some(5)).unwrap();
        assert!(reset);
        assert_eq!(before.len(), MAX_REPLAY_BYTES);

        let (tail, reset) = select_replay(&output, Some(output.end_offset - 10)).unwrap();
        assert!(!reset);
        assert_eq!(tail.len(), 10);
        assert!(select_replay(&output, Some(output.end_offset + 1)).is_err());
    }

    struct CaptureWriter {
        chunks: Arc<Mutex<Vec<usize>>>,
        bytes: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.chunks.lock().unwrap().push(buf.len());
            self.bytes.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn writer_chunks_one_request_without_exceeding_the_chunk_limit() {
        let chunks = Arc::new(Mutex::new(Vec::new()));
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let writer = PtyWriter::spawn(Box::new(CaptureWriter {
            chunks: Arc::clone(&chunks),
            bytes: Arc::clone(&bytes),
        }))
        .unwrap();
        let data = vec![b'x'; WRITE_CHUNK_BYTES * 2 + 17];
        assert_eq!(writer.send(&data).unwrap(), data.len());
        let chunks = chunks.lock().unwrap();
        assert!(chunks.iter().all(|size| *size <= WRITE_CHUNK_BYTES));
        assert_eq!(chunks.iter().sum::<usize>(), data.len());
        assert_eq!(*bytes.lock().unwrap(), data);
    }

    struct BlockingWriter {
        started: mpsc::Sender<()>,
        release: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Write for BlockingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let _ = self.started.send(());
            let (lock, condvar) = &*self.release;
            let mut released = lock.lock().unwrap();
            while !*released {
                released = condvar.wait(released).unwrap();
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn timed_out_input_blocks_later_requests_and_single_gate_rejects_overlap() {
        let (started_tx, started_rx) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let writer = PtyWriter::spawn(Box::new(BlockingWriter {
            started: started_tx,
            release: Arc::clone(&release),
        }))
        .unwrap();
        let writer_for_timeout = writer.clone();
        let timeout_handle = std::thread::spawn(move || {
            writer_for_timeout.send_with_timeout(b"slow", Duration::from_millis(40))
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let timeout = timeout_handle.join().unwrap();
        {
            let (lock, condvar) = &*release;
            *lock.lock().unwrap() = true;
            condvar.notify_all();
        }
        assert_eq!(timeout.unwrap_err().code, "INPUT_TIMEOUT");
        assert_eq!(writer.send(b"later").unwrap_err().code, "INPUT_BLOCKED");
        assert!(writer.is_closed());

        let gate = AtomicBool::new(false);
        let _first = InputGate::acquire(&gate).unwrap();
        assert_eq!(InputGate::acquire(&gate).err().unwrap().code, "INPUT_BUSY");
    }

    #[test]
    fn input_size_limit_is_bounded() {
        assert!(validate_input("").is_err());
        assert!(validate_input("ok").is_ok());
        let too_long = "x".repeat(MAX_INPUT_REQUEST_BYTES + 1);
        assert_eq!(
            validate_input(&too_long).unwrap_err().code,
            "LIMIT_EXCEEDED"
        );
    }

    fn synthetic_session(
        id: &str,
        created_at_ms: u64,
        status: BackgroundPtyState,
    ) -> Arc<ManagedPtySession> {
        let writer = PtyWriter::spawn(Box::new(std::io::sink())).unwrap();
        let (exit_code, exit_reason, stop_error) = match status {
            BackgroundPtyState::Exited => (Some(0), Some("exited".to_string()), None),
            BackgroundPtyState::StopFailed => (None, None, Some("stop failed".to_string())),
            BackgroundPtyState::Running => (None, None, None),
        };
        Arc::new(ManagedPtySession {
            id: id.into(),
            created_at_ms,
            state: Mutex::new(SessionState {
                process: None,
                rows: 24,
                cols: 80,
                status,
                root_pid: Some(123),
                exit_code,
                exit_reason,
                stop_error,
                stop_in_progress: false,
                exit_event_sent: false,
            }),
            writer,
            output: Arc::new(Mutex::new(OutputBuffer::default())),
            reader_done: Arc::new((Mutex::new(true), Condvar::new())),
            input_in_flight: Arc::new(AtomicBool::new(false)),
        })
    }

    #[test]
    fn capacity_evicts_oldest_exited_session_and_allows_seventeenth_start() {
        let service = BackgroundPtyService::new();
        {
            let mut sessions = service.sessions.lock().unwrap();
            sessions.insert(
                "pty-running-oldest".into(),
                synthetic_session("pty-running-oldest", 1, BackgroundPtyState::Running),
            );
            sessions.insert(
                "pty-stop-failed".into(),
                synthetic_session("pty-stop-failed", 2, BackgroundPtyState::StopFailed),
            );
            sessions.insert(
                "pty-exited-b".into(),
                synthetic_session("pty-exited-b", 100, BackgroundPtyState::Exited),
            );
            sessions.insert(
                "pty-exited-a".into(),
                synthetic_session("pty-exited-a", 100, BackgroundPtyState::Exited),
            );
            for index in 0..12 {
                let id = format!("pty-exited-new-{index:02}");
                sessions.insert(
                    id.clone(),
                    synthetic_session(&id, 101 + index as u64, BackgroundPtyState::Exited),
                );
            }
        }
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS);

        let program = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let started = service
            .start(StartRequest {
                session_id: None,
                program,
                args: vec!["--help".into()],
                cwd,
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .expect("a full table with an exited session must allow the seventeenth start");
        assert!(started.session_id.starts_with("pty-"));

        assert_eq!(
            service.snapshot("pty-exited-a").unwrap_err().code,
            "NOT_FOUND"
        );
        assert!(service.snapshot("pty-exited-b").is_ok());
        assert!(service.snapshot("pty-running-oldest").is_ok());
        assert!(service.snapshot("pty-stop-failed").is_ok());
        let listed = service.list().unwrap();
        assert_eq!(listed.len(), MAX_SESSIONS);
        assert!(
            listed
                .iter()
                .any(|session| session.session_id == started.session_id)
        );
    }

    #[test]
    fn capacity_does_not_evict_running_or_stop_failed_sessions() {
        let service = BackgroundPtyService::new();
        let mut ids = Vec::new();
        {
            let mut sessions = service.sessions.lock().unwrap();
            for index in 0..MAX_SESSIONS {
                let id = format!("pty-active-{index:02}");
                let status = if index % 2 == 0 {
                    BackgroundPtyState::Running
                } else {
                    BackgroundPtyState::StopFailed
                };
                sessions.insert(id.clone(), synthetic_session(&id, index as u64, status));
                ids.push(id);
            }
        }

        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let error = service
            .start(StartRequest {
                session_id: None,
                program: "agentterm-missing-capacity-test-program".into(),
                args: Vec::new(),
                cwd,
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .unwrap_err();
        assert_eq!(error.code, "LIMIT_EXCEEDED");
        assert_eq!(service.list().unwrap().len(), MAX_SESSIONS);
        for id in ids {
            assert!(service.snapshot(&id).is_ok(), "{id} must be retained");
        }
    }

    #[test]
    fn failed_start_retains_evictable_exited_session() {
        let service = BackgroundPtyService::new();
        {
            let mut sessions = service.sessions.lock().unwrap();
            sessions.insert(
                "pty-retained-exited".into(),
                synthetic_session("pty-retained-exited", 1, BackgroundPtyState::Exited),
            );
            for index in 0..(MAX_SESSIONS - 1) {
                let id = format!("pty-running-{index:02}");
                sessions.insert(
                    id.clone(),
                    synthetic_session(&id, 100 + index as u64, BackgroundPtyState::Running),
                );
            }
        }
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS);

        let cwd_path = std::env::current_dir().unwrap();
        let cwd = cwd_path.to_string_lossy().into_owned();
        let program = cwd_path
            .join("agentterm-missing-capacity-test-program")
            .to_string_lossy()
            .into_owned();
        let error = service
            .start(StartRequest {
                session_id: None,
                program,
                args: Vec::new(),
                cwd,
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .unwrap_err();
        assert_eq!(error.code, "INTERNAL");
        assert!(error.message.contains("无法启动受管 PTY 进程"));
        assert!(service.snapshot("pty-retained-exited").is_ok());
        assert_eq!(service.list().unwrap().len(), MAX_SESSIONS);
    }

    #[test]
    fn client_session_id_validation_and_duplicate_precede_eviction_and_spawn() {
        let service = BackgroundPtyService::new();
        {
            let mut sessions = service.sessions.lock().unwrap();
            sessions.insert(
                "pty-oldest-exited".into(),
                synthetic_session("pty-oldest-exited", 1, BackgroundPtyState::Exited),
            );
            sessions.insert(
                "client-existing".into(),
                synthetic_session("client-existing", 2, BackgroundPtyState::Running),
            );
            for index in 0..(MAX_SESSIONS - 2) {
                let id = format!("pty-running-{index:02}");
                sessions.insert(
                    id.clone(),
                    synthetic_session(&id, 10 + index as u64, BackgroundPtyState::Running),
                );
            }
        }

        let cwd_path = std::env::current_dir().unwrap();
        let cwd = cwd_path.to_string_lossy().into_owned();
        let missing_program = cwd_path
            .join("agentterm-missing-session-id-test-program")
            .to_string_lossy()
            .into_owned();
        let duplicate = service
            .start(StartRequest {
                session_id: Some("client-existing".into()),
                program: missing_program.clone(),
                args: Vec::new(),
                cwd: cwd.clone(),
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .unwrap_err();
        assert_eq!(duplicate.code, "SESSION_EXISTS");
        assert!(service.snapshot("pty-oldest-exited").is_ok());
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS);

        let invalid = service
            .start(StartRequest {
                session_id: Some("invalid session id".into()),
                program: missing_program,
                args: Vec::new(),
                cwd,
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .unwrap_err();
        assert_eq!(invalid.code, "INVALID_PARAMS");
        assert!(service.snapshot("pty-oldest-exited").is_ok());
    }

    #[test]
    fn block_input_persists_and_rejects_later_input() {
        let service = BackgroundPtyService::new();
        service.sessions.lock().unwrap().insert(
            "pty-blocked".into(),
            synthetic_session("pty-blocked", 1, BackgroundPtyState::Running),
        );

        let blocked = service.block_input("pty-blocked").unwrap();
        assert!(blocked.input_blocked);
        assert!(service.list().unwrap()[0].input_blocked);
        assert_eq!(
            service
                .input("pty-blocked", "after-block")
                .unwrap_err()
                .code,
            "INPUT_BLOCKED"
        );
        assert!(
            service
                .snapshot("pty-blocked")
                .unwrap()
                .session
                .input_blocked
        );
        assert!(service.block_input("pty-blocked").unwrap().input_blocked);
    }

    #[test]
    fn forget_only_removes_exited_sessions_and_frees_capacity() {
        let service = BackgroundPtyService::new();
        {
            let mut sessions = service.sessions.lock().unwrap();
            sessions.insert(
                "pty-running".into(),
                synthetic_session("pty-running", 1, BackgroundPtyState::Running),
            );
            sessions.insert(
                "pty-stop-failed".into(),
                synthetic_session("pty-stop-failed", 2, BackgroundPtyState::StopFailed),
            );
            sessions.insert(
                "pty-exited".into(),
                synthetic_session("pty-exited", 3, BackgroundPtyState::Exited),
            );
            for index in 0..(MAX_SESSIONS - 3) {
                let id = format!("pty-running-{index:02}");
                sessions.insert(
                    id.clone(),
                    synthetic_session(&id, 10 + index as u64, BackgroundPtyState::Running),
                );
            }
        }

        assert_eq!(
            service.forget("pty-running").unwrap_err().code,
            "SESSION_RUNNING"
        );
        assert_eq!(
            service.forget("pty-stop-failed").unwrap_err().code,
            "STOP_UNCONFIRMED"
        );
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS);

        service.forget("pty-exited").unwrap();
        assert_eq!(
            service.snapshot("pty-exited").unwrap_err().code,
            "NOT_FOUND"
        );
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS - 1);
        assert_eq!(service.forget("pty-exited").unwrap_err().code, "NOT_FOUND");

        let program = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let started = service
            .start(StartRequest {
                session_id: None,
                program,
                args: vec!["--help".into()],
                cwd,
                rows: 24,
                cols: 80,
                schedule_token: None,
            })
            .unwrap();
        assert!(started.session_id.starts_with("pty-"));
        assert!(service.snapshot("pty-running").is_ok());
        assert!(service.snapshot("pty-stop-failed").is_ok());
        assert_eq!(service.sessions.lock().unwrap().len(), MAX_SESSIONS);
    }

    #[test]
    fn subscriptions_enforce_limit_unsubscribe_and_running_state() {
        let service = BackgroundPtyService::new();
        let session = synthetic_session("pty-sub-limit", 1, BackgroundPtyState::Running);
        service
            .sessions
            .lock()
            .unwrap()
            .insert("pty-sub-limit".into(), Arc::clone(&session));

        let mut streams = Vec::new();
        for _ in 0..MAX_SUBSCRIBERS_PER_SESSION {
            streams.push(service.subscribe("pty-sub-limit", Some(0)).unwrap());
        }
        let ids: Vec<_> = streams
            .iter()
            .map(|stream| stream.response.subscription_id.clone())
            .collect();
        for (index, subscription_id) in ids.iter().enumerate() {
            assert!(
                ids[..index]
                    .iter()
                    .all(|existing| existing != subscription_id)
            );
        }

        let limited = service
            .subscribe("pty-sub-limit", Some(0))
            .err()
            .expect("the ninth subscriber must be rejected");
        assert_eq!(limited.code, "LIMIT_EXCEEDED");

        service.unsubscribe("pty-sub-limit", &ids[0]).unwrap();
        let replacement = service.subscribe("pty-sub-limit", Some(0)).unwrap();
        assert!(!ids.contains(&replacement.response.subscription_id));
        assert!(service.unsubscribe("pty-missing", &ids[0]).is_ok());

        session.state.lock().unwrap().status = BackgroundPtyState::Exited;
        let exited = service
            .subscribe("pty-sub-limit", Some(0))
            .err()
            .expect("an exited session must not accept new subscribers");
        assert_eq!(exited.code, "SESSION_EXITED");
    }

    #[test]
    fn stream_delivers_ordered_bounded_output_across_replay_trim_and_utf8_splits() {
        let service = BackgroundPtyService::new();
        let session = synthetic_session("pty-stream", 1, BackgroundPtyState::Running);
        service
            .sessions
            .lock()
            .unwrap()
            .insert("pty-stream".into(), Arc::clone(&session));
        let stream = service.subscribe("pty-stream", Some(0)).unwrap();
        assert!(!stream.response.reset_required);
        assert_eq!(stream.response.output_start_offset, 0);
        assert_eq!(stream.response.output_end_offset, 0);

        let emoji = "😀".as_bytes();
        let mut payload = Vec::new();
        for index in 0..((MAX_REPLAY_BYTES / emoji.len()) + 1_500) {
            payload.extend_from_slice(emoji);
            if index % 17 == 0 {
                payload.extend_from_slice(b"ascii-");
            }
        }
        assert!(payload.len() > MAX_REPLAY_BYTES);

        let chunk_sizes = [1usize, 2, 3, 5, 7, 13, 8 * 1024, 4 * 1024];
        let mut position = 0usize;
        let mut chunk_index = 0usize;
        let mut assembled = Vec::new();
        let mut next_offset = 0u64;
        let mut largest_event_bytes = 0usize;
        while position < payload.len() {
            let take = chunk_sizes[chunk_index % chunk_sizes.len()].min(payload.len() - position);
            session
                .output
                .lock()
                .unwrap()
                .append("pty-stream", &payload[position..position + take]);
            for event in drain_stream_events(&stream).0 {
                assert_eq!(event.method, BACKGROUND_PTY_OUTPUT);
                let start_offset = event.params["startOffset"].as_u64().unwrap();
                let end_offset = event.params["endOffset"].as_u64().unwrap();
                assert_eq!(start_offset, next_offset);
                let bytes =
                    base64::Engine::decode(&BASE64, event.params["outputBase64"].as_str().unwrap())
                        .unwrap();
                assert_eq!(bytes.len() as u64, end_offset - start_offset);
                assert!(bytes.len() <= MAX_STREAM_CHUNK_BYTES);
                largest_event_bytes = largest_event_bytes.max(bytes.len());
                assembled.extend_from_slice(&bytes);
                next_offset = end_offset;
            }
            position += take;
            chunk_index += 1;
        }

        assert_eq!(assembled, payload);
        assert_eq!(next_offset, payload.len() as u64);
        assert!(largest_event_bytes <= MAX_STREAM_CHUNK_BYTES);
        assert!(!stream.overflowed.load(Ordering::SeqCst));
        assert!(session.output.lock().unwrap().replay_start_offset() > 0);
        let (remaining, done) = drain_stream_events(&stream);
        assert!(remaining.is_empty());
        assert!(!done);
    }

    #[test]
    fn stream_coalesces_small_chunks_within_byte_budget_and_overflow_is_explicit() {
        let service = BackgroundPtyService::new();
        let session = synthetic_session("pty-overflow", 1, BackgroundPtyState::Running);
        service
            .sessions
            .lock()
            .unwrap()
            .insert("pty-overflow".into(), Arc::clone(&session));
        let stream = service.subscribe("pty-overflow", Some(0)).unwrap();
        let chunk = vec![b'x'; 256];
        let chunks = MAX_SUBSCRIBER_BUFFER_BYTES / chunk.len();
        for _ in 0..chunks {
            session
                .output
                .lock()
                .unwrap()
                .append("pty-overflow", &chunk);
        }

        assert!(!stream.overflowed.load(Ordering::SeqCst));
        let (events, done) = drain_stream_events(&stream);
        assert!(!done);
        assert_eq!(
            events.len(),
            MAX_SUBSCRIBER_BUFFER_BYTES / MAX_STREAM_CHUNK_BYTES
        );
        let mut assembled = Vec::new();
        let mut next_offset = 0u64;
        for event in events {
            let start_offset = event.params["startOffset"].as_u64().unwrap();
            let end_offset = event.params["endOffset"].as_u64().unwrap();
            assert_eq!(start_offset, next_offset);
            let bytes =
                base64::Engine::decode(&BASE64, event.params["outputBase64"].as_str().unwrap())
                    .unwrap();
            assert!(bytes.len() <= MAX_STREAM_CHUNK_BYTES);
            assembled.extend_from_slice(&bytes);
            next_offset = end_offset;
        }
        assert_eq!(assembled.len(), MAX_SUBSCRIBER_BUFFER_BYTES);
        assert_eq!(next_offset, MAX_SUBSCRIBER_BUFFER_BYTES as u64);

        for _ in 0..chunks {
            session
                .output
                .lock()
                .unwrap()
                .append("pty-overflow", &chunk);
        }
        session.output.lock().unwrap().append("pty-overflow", b"y");
        assert!(stream.overflowed.load(Ordering::SeqCst));
        assert!(session.output.lock().unwrap().subscribers.is_empty());

        let offset = session.output.lock().unwrap().end_offset;
        let replacement = service.subscribe("pty-overflow", Some(offset)).unwrap();
        assert!(!replacement.response.reset_required);
        assert_eq!(replacement.response.output_end_offset, offset);
        assert_eq!(offset, (2 * MAX_SUBSCRIBER_BUFFER_BYTES + 1) as u64);
    }

    #[test]
    fn stream_emits_one_exit_event_after_all_output() {
        let service = BackgroundPtyService::new();
        let session = synthetic_session("pty-exit", 1, BackgroundPtyState::Running);
        service
            .sessions
            .lock()
            .unwrap()
            .insert("pty-exit".into(), Arc::clone(&session));
        let stream = service.subscribe("pty-exit", Some(0)).unwrap();
        session
            .output
            .lock()
            .unwrap()
            .append("pty-exit", b"final-output");
        {
            let mut state = session.state.lock().unwrap();
            state.status = BackgroundPtyState::Exited;
            state.exit_reason = Some("exited".into());
            notify_exit_locked(&session, &mut state);
            notify_exit_locked(&session, &mut state);
        }

        let (events, done) = drain_stream_events(&stream);
        assert!(done);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].method, BACKGROUND_PTY_OUTPUT);
        assert_eq!(events[1].method, BACKGROUND_PTY_EXIT);
        assert_eq!(events[1].params["session"]["state"], "exited");
        assert_eq!(
            events[1].params["session"]["offset"],
            b"final-output".len() as u64
        );
        let (remaining, done) = drain_stream_events(&stream);
        assert!(remaining.is_empty());
        assert!(!done);
    }

    #[test]
    fn failed_stop_retains_session_and_prohibits_repeat_operations() {
        let writer = PtyWriter::spawn(Box::new(std::io::sink())).unwrap();
        let session = Arc::new(ManagedPtySession {
            id: "pty-test".into(),
            created_at_ms: 1,
            state: Mutex::new(SessionState {
                process: None,
                rows: 24,
                cols: 80,
                status: BackgroundPtyState::Running,
                root_pid: Some(123),
                exit_code: None,
                exit_reason: None,
                stop_error: None,
                stop_in_progress: false,
                exit_event_sent: false,
            }),
            writer,
            output: Arc::new(Mutex::new(OutputBuffer::default())),
            reader_done: Arc::new((Mutex::new(true), Condvar::new())),
            input_in_flight: Arc::new(AtomicBool::new(false)),
        });
        let service = BackgroundPtyService::new();
        service
            .sessions
            .lock()
            .unwrap()
            .insert("pty-test".into(), Arc::clone(&session));

        let error = service.stop("pty-test").unwrap_err();
        assert_eq!(error.code, "STOP_UNCONFIRMED");
        let listed = service.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, BackgroundPtyState::StopFailed);
        assert!(listed[0].input_blocked);
        assert!(listed[0].stop_error.is_some());
        assert_eq!(
            service.stop("pty-test").unwrap_err().code,
            "STOP_UNCONFIRMED"
        );
        assert_eq!(
            service.input("pty-test", "x").unwrap_err().code,
            "STOP_UNCONFIRMED"
        );
        assert_eq!(
            service.resize("pty-test", 40, 120).unwrap_err().code,
            "STOP_UNCONFIRMED"
        );
        assert!(service.snapshot("pty-test").is_ok());
    }
}
