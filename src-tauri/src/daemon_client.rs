use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use agentterm_core::limits::MAX_RPC_BYTES;
use agentterm_core::protocol::{self, RpcEvent, RpcRequest, RpcResponse};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tauri::Emitter;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{Message, WebSocket, WebSocketConfig};

const START_WAIT_ATTEMPTS: usize = 40;
const RPC_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const RPC_IO_TIMEOUT: Duration = Duration::from_secs(3);
const BOARD_CHANGED_EVENT: &str = "board:changed";
const WORKFLOW_CHANGED_EVENT: &str = "workflow:changed";
const INBOX_CHANGED_EVENT: &str = "inbox:changed";
const BOT_COMMS_APPENDED_EVENT: &str = "bot_comms:appended";
const RUNTIME_CHANGED_EVENT: &str = "runtime:changed";
const RECONNECT_INITIAL: Duration = Duration::from_millis(250);
const RECONNECT_MAX: Duration = Duration::from_secs(5);
const RECONNECT_STABLE: Duration = Duration::from_secs(5);
const SOCKET_POLL_INTERVAL: Duration = Duration::from_millis(100);
const PTY_SOCKET_POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const PTY_STREAM_QUEUE_FULL: &str = "PTY stream queue full";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonPtyStreamErrorKind {
    Rpc,
    Overflow,
    Closed,
    Protocol,
    Transport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonPtyStreamError {
    pub kind: DaemonPtyStreamErrorKind,
    pub message: String,
    pub rpc_code: Option<String>,
}

impl DaemonPtyStreamError {
    pub(crate) fn new(kind: DaemonPtyStreamErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            rpc_code: None,
        }
    }

    fn rpc(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: DaemonPtyStreamErrorKind::Rpc,
            message: message.into(),
            rpc_code: Some(code.into()),
        }
    }
}

impl fmt::Display for DaemonPtyStreamError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatus {
    pub connected: bool,
    pub address: String,
    pub daemon_id: Option<String>,
    pub error: Option<String>,
    /// Protocol version the daemon reports in `/healthz`. `None` when an
    /// older daemon does not report it.
    pub protocol_version: Option<u32>,
    /// Feature names the daemon reports in `/healthz`. Empty for an older
    /// daemon that does not report them.
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardChangedEvent {
    pub revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    pub resync: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotCommsAppendedEvent {
    pub revision: Option<u64>,
    pub seq: Option<u64>,
    pub resync: bool,
    pub comm: Option<Value>,
}

pub struct DaemonBoardSubscription {
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl DaemonBoardSubscription {
    pub fn start(app: tauri::AppHandle) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("agentterm-board-ws".to_string())
            .spawn(move || {
                let sink = TauriBoardEventSink { app };
                run_board_subscription(
                    connect_daemon_board,
                    &sink,
                    &thread_stop,
                    RECONNECT_INITIAL,
                    RECONNECT_MAX,
                );
            })?;
        Ok(Self {
            stop,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let thread = self
            .thread
            .lock()
            .expect("board subscription thread lock poisoned")
            .take();
        if thread.is_some_and(|thread| thread.join().is_err()) {
            eprintln!("AgentTerm board subscription thread panicked");
        }
    }
}

impl Drop for DaemonBoardSubscription {
    fn drop(&mut self) {
        self.shutdown();
    }
}

trait BoardEventSink {
    fn emit_board(&self, event: BoardChangedEvent) -> Result<(), String>;
    fn emit_workflow(&self, event: BoardChangedEvent) -> Result<(), String>;
    fn emit_inbox(&self, event: BoardChangedEvent) -> Result<(), String>;
    fn emit_bot_comms(&self, event: BotCommsAppendedEvent) -> Result<(), String>;
    fn emit_runtime(&self, event: BoardChangedEvent) -> Result<(), String>;
}

struct TauriBoardEventSink {
    app: tauri::AppHandle,
}

impl BoardEventSink for TauriBoardEventSink {
    fn emit_board(&self, event: BoardChangedEvent) -> Result<(), String> {
        self.app
            .emit(BOARD_CHANGED_EVENT, event)
            .map_err(|error| error.to_string())
    }

    fn emit_workflow(&self, event: BoardChangedEvent) -> Result<(), String> {
        self.app
            .emit(WORKFLOW_CHANGED_EVENT, event)
            .map_err(|error| error.to_string())
    }

    fn emit_inbox(&self, event: BoardChangedEvent) -> Result<(), String> {
        self.app
            .emit(INBOX_CHANGED_EVENT, event)
            .map_err(|error| error.to_string())
    }

    fn emit_bot_comms(&self, event: BotCommsAppendedEvent) -> Result<(), String> {
        self.app
            .emit(BOT_COMMS_APPENDED_EVENT, event)
            .map_err(|error| error.to_string())
    }

    fn emit_runtime(&self, event: BoardChangedEvent) -> Result<(), String> {
        self.app
            .emit(RUNTIME_CHANGED_EVENT, event)
            .map_err(|error| error.to_string())
    }
}

trait BoardSubscriptionConnection {
    fn receive(&mut self) -> Result<Option<RpcEvent>, String>;
}

struct DaemonBoardConnection {
    socket: WebSocket<TcpStream>,
}

impl BoardSubscriptionConnection for DaemonBoardConnection {
    fn receive(&mut self) -> Result<Option<RpcEvent>, String> {
        loop {
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(format!("agenttermd WS 读取失败：{error}")),
            };
            match message {
                Message::Text(text) => {
                    let event: RpcEvent = serde_json::from_str(&text)
                        .map_err(|error| format!("agenttermd WS 事件无效：{error}"))?;
                    if event.method == protocol::BOARD_CHANGED {
                        let revision = event
                            .params
                            .get("revision")
                            .and_then(Value::as_u64)
                            .ok_or("agenttermd WS 事件缺少 revision")?;
                        let seq = event
                            .params
                            .get("seq")
                            .and_then(Value::as_u64)
                            .unwrap_or(revision);
                        return Ok(Some(protocol::board_changed_seq(revision, seq)));
                    }
                    if event.method == protocol::WORKFLOW_CHANGED {
                        let revision = event
                            .params
                            .get("revision")
                            .and_then(Value::as_u64)
                            .ok_or("agenttermd WS 事件缺少 revision")?;
                        let seq = event
                            .params
                            .get("seq")
                            .and_then(Value::as_u64)
                            .unwrap_or(revision);
                        return Ok(Some(protocol::workflow_changed_seq(revision, seq)));
                    }
                    if event.method == protocol::INBOX_CHANGED {
                        let revision = event
                            .params
                            .get("revision")
                            .and_then(Value::as_u64)
                            .ok_or("agenttermd WS 事件缺少 revision")?;
                        let seq = event
                            .params
                            .get("seq")
                            .and_then(Value::as_u64)
                            .unwrap_or(revision);
                        return Ok(Some(protocol::inbox_changed_seq(revision, seq)));
                    }
                    if event.method == protocol::RUNTIME_CHANGED {
                        let revision = event
                            .params
                            .get("revision")
                            .and_then(Value::as_u64)
                            .ok_or("agenttermd WS 事件缺少 revision")?;
                        let seq = event
                            .params
                            .get("seq")
                            .and_then(Value::as_u64)
                            .unwrap_or(revision);
                        return Ok(Some(protocol::runtime_changed_seq(revision, seq)));
                    }
                    if event.method == protocol::BOT_COMMS_APPENDED {
                        return Ok(Some(event));
                    }
                }
                Message::Ping(_) | Message::Pong(_) => {
                    self.socket
                        .flush()
                        .map_err(|error| format!("agenttermd WS flush 失败：{error}"))?;
                }
                Message::Close(_) => return Err("agenttermd WS 已关闭".to_string()),
                Message::Binary(_) | Message::Frame(_) => {
                    return Err("agenttermd WS 只接受文本事件".to_string());
                }
            }
        }
    }
}

fn connect_daemon_board() -> Result<DaemonBoardConnection, String> {
    let endpoint = address()?;
    let token = token()?;
    let mut request = format!("ws://{endpoint}/ws")
        .into_client_request()
        .map_err(|error| format!("agenttermd WS 请求无效：{error}"))?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "agenttermd Bearer token 格式无效".to_string())?,
    );
    let stream = TcpStream::connect(&endpoint)
        .map_err(|error| format!("无法连接 agenttermd WS：{error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|error| error.to_string())?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_RPC_BYTES))
        .max_frame_size(Some(MAX_RPC_BYTES))
        .max_write_buffer_size(MAX_RPC_BYTES.saturating_mul(2));
    let (mut socket, _) = tungstenite::client::client_with_config(request, stream, Some(config))
        .map_err(|error| format!("agenttermd WS 握手失败：{error}"))?;
    let hello = RpcRequest {
        jsonrpc: "2.0".to_string(),
        id: "desktop-board-subscription".to_string(),
        method: "hello".to_string(),
        params: Value::Null,
    };
    socket
        .send(Message::Text(
            serde_json::to_string(&hello)
                .map_err(|error| error.to_string())?
                .into(),
        ))
        .map_err(|error| format!("agenttermd WS hello 发送失败：{error}"))?;
    let response = socket
        .read()
        .map_err(|error| format!("agenttermd WS hello 响应失败：{error}"))?
        .into_text()
        .map_err(|_| "agenttermd WS hello 响应不是文本".to_string())?;
    let response: RpcResponse = serde_json::from_str(&response)
        .map_err(|error| format!("agenttermd WS hello 响应无效：{error}"))?;
    if let Some(error) = response.error {
        return Err(format!("agenttermd WS hello 被拒绝：{}", error.code));
    }
    socket
        .get_mut()
        .set_read_timeout(Some(SOCKET_POLL_INTERVAL))
        .map_err(|error| error.to_string())?;
    Ok(DaemonBoardConnection { socket })
}

pub struct DaemonPtyConnection {
    socket: WebSocket<TcpStream>,
    pending: VecDeque<RpcEvent>,
}

impl DaemonPtyConnection {
    pub fn subscribe(
        session_id: &str,
        after_offset: u64,
    ) -> Result<(Self, protocol::BackgroundPtySubscription, String), DaemonPtyStreamError> {
        let endpoint = address().map_err(|error| {
            DaemonPtyStreamError::new(DaemonPtyStreamErrorKind::Transport, error)
        })?;
        let token = token().map_err(|error| {
            DaemonPtyStreamError::new(DaemonPtyStreamErrorKind::Transport, error)
        })?;
        let mut request = format!("ws://{endpoint}/ws")
            .into_client_request()
            .map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    format!("agenttermd PTY WS 请求无效：{error}"),
                )
            })?;
        request.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Transport,
                    "agenttermd Bearer token 格式无效",
                )
            })?,
        );
        let stream = TcpStream::connect(&endpoint).map_err(|error| {
            DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Transport,
                format!("无法连接 agenttermd PTY WS：{error}"),
            )
        })?;
        stream
            .set_read_timeout(Some(RPC_IO_TIMEOUT))
            .map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Transport,
                    format!("无法设置 agenttermd PTY WS 读取超时：{error}"),
                )
            })?;
        stream
            .set_write_timeout(Some(RPC_IO_TIMEOUT))
            .map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Transport,
                    format!("无法设置 agenttermd PTY WS 写入超时：{error}"),
                )
            })?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_RPC_BYTES))
            .max_frame_size(Some(MAX_RPC_BYTES))
            .max_write_buffer_size(MAX_RPC_BYTES.saturating_mul(2));
        let (mut socket, _) =
            tungstenite::client::client_with_config(request, stream, Some(config)).map_err(
                |error| {
                    DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Transport,
                        format!("agenttermd PTY WS 握手失败：{error}"),
                    )
                },
            )?;

        let hello_id = "desktop-pty-hello";
        send_ws_request(&mut socket, hello_id, "hello", Value::Null)?;
        let mut pending = VecDeque::new();
        let hello_result = read_ws_response(&mut socket, hello_id, &mut pending)?;
        let hello_features = hello_result
            .get("value")
            .and_then(|value| value.get("features"))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    "agenttermd PTY WS hello 缺少 features",
                )
            })?;
        if !hello_features
            .iter()
            .any(|feature| feature.as_str() == Some(protocol::FEATURE_BACKGROUND_PTY))
        {
            return Err(DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                "agenttermd 未发布 pty/direct 能力",
            ));
        }
        let daemon_id = hello_result
            .get("value")
            .and_then(|value| value.get("daemonId"))
            .and_then(Value::as_str)
            .filter(|id| is_valid_daemon_id(id))
            .ok_or_else(|| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    "agenttermd PTY WS hello 缺少有效 daemonId",
                )
            })?
            .to_string();

        let subscribe_id = format!("desktop-pty-subscribe-{session_id}");
        send_ws_request(
            &mut socket,
            &subscribe_id,
            protocol::BACKGROUND_PTY_SUBSCRIBE,
            serde_json::json!({
                "sessionId": session_id,
                "afterOffset": after_offset,
            }),
        )?;
        let subscribe_result = read_ws_response(&mut socket, &subscribe_id, &mut pending)?;
        if subscribe_result.get("kind").and_then(Value::as_str) != Some("BackgroundPtySubscription")
        {
            return Err(DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                "agenttermd PTY 订阅响应类型无效",
            ));
        }
        let subscription: protocol::BackgroundPtySubscription =
            serde_json::from_value(subscribe_result.get("value").cloned().ok_or_else(|| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    "agenttermd PTY 订阅响应缺少 value",
                )
            })?)
            .map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    format!("agenttermd PTY 订阅响应无效：{error}"),
                )
            })?;
        if subscription.session.session_id != session_id {
            return Err(DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                "agenttermd PTY 订阅响应的会话标识不匹配",
            ));
        }
        socket
            .get_mut()
            .set_read_timeout(Some(PTY_SOCKET_POLL_INTERVAL))
            .map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Transport,
                    format!("无法设置 agenttermd PTY WS 轮询超时：{error}"),
                )
            })?;
        Ok((Self { socket, pending }, subscription, daemon_id))
    }

    pub fn receive(&mut self) -> Result<Option<RpcEvent>, DaemonPtyStreamError> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(event));
        }
        loop {
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Err(DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Closed,
                        "agenttermd PTY WS 已关闭",
                    ));
                }
                Err(tungstenite::Error::Protocol(
                    tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
                )) => {
                    return Err(DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Closed,
                        "agenttermd PTY WS 未发送关闭帧即断开",
                    ));
                }
                Err(error) => {
                    return Err(DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Transport,
                        format!("agenttermd PTY WS 读取失败：{error}"),
                    ));
                }
            };
            match message {
                Message::Text(text) => {
                    let value: Value = serde_json::from_str(&text).map_err(|error| {
                        DaemonPtyStreamError::new(
                            DaemonPtyStreamErrorKind::Protocol,
                            format!("agenttermd PTY WS 消息无效：{error}"),
                        )
                    })?;
                    let event: RpcEvent = serde_json::from_value(value).map_err(|error| {
                        DaemonPtyStreamError::new(
                            DaemonPtyStreamErrorKind::Protocol,
                            format!("agenttermd PTY WS 事件无效：{error}"),
                        )
                    })?;
                    if event.method == protocol::BACKGROUND_PTY_OUTPUT
                        || event.method == protocol::BACKGROUND_PTY_EXIT
                    {
                        return Ok(Some(event));
                    }
                }
                Message::Ping(_) | Message::Pong(_) => {
                    self.socket.flush().map_err(|error| {
                        DaemonPtyStreamError::new(
                            DaemonPtyStreamErrorKind::Transport,
                            format!("agenttermd PTY WS flush 失败：{error}"),
                        )
                    })?;
                }
                Message::Close(frame) => return Err(pty_close_error(frame)),
                Message::Binary(_) | Message::Frame(_) => {
                    return Err(DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Protocol,
                        "agenttermd PTY WS 只接受文本事件",
                    ));
                }
            }
        }
    }

    pub fn close(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

fn send_ws_request(
    socket: &mut WebSocket<TcpStream>,
    id: &str,
    method: &str,
    params: Value,
) -> Result<(), DaemonPtyStreamError> {
    let request = RpcRequest {
        jsonrpc: "2.0".to_string(),
        id: id.to_string(),
        method: method.to_string(),
        params,
    };
    let text = serde_json::to_string(&request).map_err(|error| {
        DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Protocol,
            format!("agenttermd PTY WS 请求无效：{error}"),
        )
    })?;
    socket.send(Message::Text(text.into())).map_err(|error| {
        DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Transport,
            format!("agenttermd PTY WS 发送失败：{error}"),
        )
    })
}

fn read_ws_response(
    socket: &mut WebSocket<TcpStream>,
    expected_id: &str,
    pending: &mut VecDeque<RpcEvent>,
) -> Result<Value, DaemonPtyStreamError> {
    loop {
        let message = socket.read().map_err(|error| {
            DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Transport,
                format!("agenttermd PTY WS 响应失败：{error}"),
            )
        })?;
        let text = match message {
            Message::Text(text) => text,
            Message::Ping(_) | Message::Pong(_) => {
                socket.flush().map_err(|error| {
                    DaemonPtyStreamError::new(
                        DaemonPtyStreamErrorKind::Transport,
                        format!("agenttermd PTY WS flush 失败：{error}"),
                    )
                })?;
                continue;
            }
            Message::Close(frame) => return Err(pty_close_error(frame)),
            Message::Binary(_) | Message::Frame(_) => {
                return Err(DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    "agenttermd PTY WS 响应不是文本",
                ));
            }
        };
        let value: Value = serde_json::from_str(&text).map_err(|error| {
            DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                format!("agenttermd PTY WS 响应无效：{error}"),
            )
        })?;
        if value.get("method").is_some() {
            let event: RpcEvent = serde_json::from_value(value).map_err(|error| {
                DaemonPtyStreamError::new(
                    DaemonPtyStreamErrorKind::Protocol,
                    format!("agenttermd PTY WS 事件无效：{error}"),
                )
            })?;
            pending.push_back(event);
            continue;
        }
        let response: RpcResponse = serde_json::from_value(value).map_err(|error| {
            DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                format!("agenttermd PTY WS 响应无效：{error}"),
            )
        })?;
        if response.id != expected_id {
            continue;
        }
        if let Some(error) = response.error {
            return Err(DaemonPtyStreamError::rpc(error.code, error.message));
        }
        return response.result.ok_or_else(|| {
            DaemonPtyStreamError::new(
                DaemonPtyStreamErrorKind::Protocol,
                "agenttermd PTY WS 响应缺少 result",
            )
        });
    }
}

fn pty_close_error(frame: Option<CloseFrame>) -> DaemonPtyStreamError {
    let Some(frame) = frame else {
        return DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Closed,
            "agenttermd PTY WS 已关闭",
        );
    };
    let reason = frame.reason.to_string();
    if frame.code == CloseCode::Again || reason == PTY_STREAM_QUEUE_FULL {
        return DaemonPtyStreamError::new(
            DaemonPtyStreamErrorKind::Overflow,
            if reason.is_empty() {
                PTY_STREAM_QUEUE_FULL.to_string()
            } else {
                format!("{reason}（WebSocket 1013）")
            },
        );
    }
    DaemonPtyStreamError::new(
        DaemonPtyStreamErrorKind::Closed,
        if reason.is_empty() {
            format!("agenttermd PTY WS 已关闭（{}）", u16::from(frame.code))
        } else {
            format!(
                "agenttermd PTY WS 已关闭（{}）：{reason}",
                u16::from(frame.code)
            )
        },
    )
}

fn next_reconnect_delay(current: Duration, maximum: Duration) -> Duration {
    current.saturating_mul(2).min(maximum)
}

fn wait_for_reconnect(stop: &AtomicBool, delay: Duration) -> bool {
    let deadline = Instant::now() + delay;
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

fn run_board_subscription<C, Connect, Sink>(
    mut connect: Connect,
    sink: &Sink,
    stop: &AtomicBool,
    initial_backoff: Duration,
    maximum_backoff: Duration,
) where
    C: BoardSubscriptionConnection,
    Connect: FnMut() -> Result<C, String>,
    Sink: BoardEventSink,
{
    let mut backoff = initial_backoff;
    while !stop.load(Ordering::SeqCst) {
        match connect() {
            Ok(mut connection) => {
                let connected_at = Instant::now();
                if sink
                    .emit_board(BoardChangedEvent {
                        revision: None,
                        seq: None,
                        resync: true,
                    })
                    .is_err()
                    || sink
                        .emit_workflow(BoardChangedEvent {
                            revision: None,
                            seq: None,
                            resync: true,
                        })
                        .is_err()
                    || sink
                        .emit_inbox(BoardChangedEvent {
                            revision: None,
                            seq: None,
                            resync: true,
                        })
                        .is_err()
                    || sink
                        .emit_runtime(BoardChangedEvent {
                            revision: None,
                            seq: None,
                            resync: true,
                        })
                        .is_err()
                    || sink
                        .emit_bot_comms(BotCommsAppendedEvent {
                            revision: None,
                            seq: None,
                            resync: true,
                            comm: None,
                        })
                        .is_err()
                {
                    break;
                }
                loop {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    match connection.receive() {
                        Ok(Some(event)) => {
                            if event.method == protocol::BOT_COMMS_APPENDED {
                                let changed = BotCommsAppendedEvent {
                                    revision: event.params.get("revision").and_then(Value::as_u64),
                                    seq: event.params.get("seq").and_then(Value::as_u64),
                                    resync: false,
                                    comm: event.params.get("comm").cloned(),
                                };
                                if sink.emit_bot_comms(changed).is_err() {
                                    return;
                                }
                                continue;
                            }
                            let Some(revision) =
                                event.params.get("revision").and_then(Value::as_u64)
                            else {
                                continue;
                            };
                            let changed = BoardChangedEvent {
                                revision: Some(revision),
                                seq: event.params.get("seq").and_then(Value::as_u64),
                                resync: false,
                            };
                            let forwarded = if event.method == protocol::WORKFLOW_CHANGED {
                                sink.emit_workflow(changed)
                            } else if event.method == protocol::INBOX_CHANGED {
                                sink.emit_inbox(changed)
                            } else if event.method == protocol::RUNTIME_CHANGED {
                                sink.emit_runtime(changed)
                            } else {
                                sink.emit_board(changed)
                            };
                            if forwarded.is_err() {
                                return;
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!("AgentTerm board WS disconnected; reconnecting: {error}");
                            break;
                        }
                    }
                }
                if connected_at.elapsed() >= RECONNECT_STABLE {
                    backoff = initial_backoff;
                }
            }
            Err(error) => eprintln!("AgentTerm board WS unavailable; retrying: {error}"),
        }
        if !wait_for_reconnect(stop, backoff) {
            break;
        }
        backoff = next_reconnect_delay(backoff, maximum_backoff);
    }
}

pub(crate) fn runtime_root() -> Result<PathBuf, String> {
    if let Some(override_dir) = std::env::var_os("AGENTTERM_DAEMON_DATA_DIR") {
        return Ok(PathBuf::from(override_dir).join("daemon"));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    }
    .ok_or_else(|| "无法确定 AgentTerm 用户数据目录".to_string())?;
    Ok(base.join("AgentTerm").join("daemon"))
}

fn read_runtime(name: &str) -> Result<String, String> {
    let mut value = std::fs::read_to_string(runtime_root()?.join(name))
        .map_err(|error| format!("无法读取 daemon {name}：{error}"))?;
    value.truncate(value.trim_end().len());
    if value.is_empty() || value.len() > 256 {
        return Err(format!("daemon {name} 无效"));
    }
    Ok(value)
}

fn address() -> Result<String, String> {
    Ok(format!("127.0.0.1:{}", read_runtime("endpoint")?))
}
fn token() -> Result<String, String> {
    read_runtime("session.token")
}
fn daemon_binary() -> String {
    if let Some(path) = std::env::var_os("AGENTTERM_DAEMON_BIN") {
        return path.to_string_lossy().into_owned();
    }
    if let Ok(current) = std::env::current_exe() {
        let candidates = if cfg!(windows) {
            vec![current.with_file_name("agenttermd.exe")]
        } else if cfg!(target_os = "macos") {
            vec![
                current.with_file_name("agenttermd"),
                current.with_file_name("agenttermd-aarch64-apple-darwin"),
            ]
        } else {
            vec![current.with_file_name("agenttermd")]
        };
        for candidate in candidates {
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    "agenttermd".to_string()
}

fn rpc_io_error(error: std::io::Error, action: &str) -> String {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            format!(
                "{action}超时（{} 秒），agenttermd 可能正忙，请稍后重试",
                RPC_IO_TIMEOUT.as_secs()
            )
        }
        _ => format!("{action}失败：{error}"),
    }
}

fn http_json<T: DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<T, String> {
    let address = address()?;
    let socket = address
        .parse::<SocketAddr>()
        .map_err(|error| format!("agenttermd 地址无效（{address}）：{error}"))?;
    let mut stream = TcpStream::connect_timeout(&socket, RPC_CONNECT_TIMEOUT).map_err(|error| {
        if matches!(
            error.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ) {
            "连接 agenttermd 超时（2 秒），请确认本地 daemon 正在运行".to_string()
        } else {
            format!("无法连接 agenttermd：{error}")
        }
    })?;
    stream
        .set_read_timeout(Some(RPC_IO_TIMEOUT))
        .map_err(|error| format!("无法设置 agenttermd 读取超时：{error}"))?;
    stream
        .set_write_timeout(Some(RPC_IO_TIMEOUT))
        .map_err(|error| format!("无法设置 agenttermd 写入超时：{error}"))?;
    let bytes = body
        .map(|value| serde_json::to_vec(value).map_err(|error| error.to_string()))
        .transpose()?
        .unwrap_or_default();
    if bytes.len() > agentterm_core::limits::MAX_RPC_BYTES {
        return Err("daemon RPC 请求超过上限".to_string());
    }
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", token()?, bytes.len()).map_err(|error| rpc_io_error(error, "向 agenttermd 发送请求"))?;
    stream
        .write_all(&bytes)
        .map_err(|error| rpc_io_error(error, "向 agenttermd 发送请求"))?;
    let response_limit = MAX_RPC_BYTES
        .saturating_add(MAX_HTTP_HEADER_BYTES)
        .saturating_add(1);
    let mut response = Vec::new();
    stream
        .take(response_limit as u64)
        .read_to_end(&mut response)
        .map_err(|error| rpc_io_error(error, "读取 agenttermd 响应"))?;
    if response.len() >= response_limit {
        return Err("daemon 响应超过上限".to_string());
    }
    let (headers, body) = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| response.split_at(index + 4))
        .ok_or("daemon 响应不完整")?;
    if headers.len() > MAX_HTTP_HEADER_BYTES {
        return Err("daemon 响应头超过上限".to_string());
    }
    let headers = std::str::from_utf8(headers).map_err(|_| "daemon 响应头不是 UTF-8")?;
    let status_line = headers.lines().next().ok_or("daemon 响应缺少状态行")?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or("daemon 响应状态码无效")?;
    if !(200..300).contains(&status) {
        return Err(format!("daemon 返回非成功状态：{status_line}"));
    }
    if body.len() > MAX_RPC_BYTES {
        return Err("daemon RPC 响应超过上限".to_string());
    }
    serde_json::from_slice(body).map_err(|error| format!("daemon 响应无效：{error}"))
}

/// Translate a `/healthz` JSON body into the `daemon_status` IPC shape.
/// A legacy daemon that omits `protocolVersion`/`features` still produces a
/// connected status with `protocolVersion: None` and an empty feature list;
/// the client then reports the compatibility issue instead of failing.
fn daemon_status_from_health(address: String, result: &Value) -> DaemonStatus {
    let protocol_version = result
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    let features = result
        .get("features")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    DaemonStatus {
        connected: result.get("status").and_then(Value::as_str) == Some("ok"),
        address,
        daemon_id: result
            .get("daemonId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        error: None,
        protocol_version,
        features,
    }
}

fn health() -> Result<DaemonStatus, String> {
    let address = address()?;
    let result: Value = http_json("GET", "/healthz", None)?;
    Ok(daemon_status_from_health(address, &result))
}

fn is_valid_daemon_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

pub fn require_background_pty() -> Result<String, String> {
    require_background_pty_features(false)
}

pub fn require_background_pty_with_schedule_token() -> Result<String, String> {
    require_background_pty_features(true)
}

fn require_background_pty_features(require_schedule_token: bool) -> Result<String, String> {
    let status = health()?;
    if !status.connected {
        return Err("agenttermd 状态异常，无法使用后台 PTY".to_string());
    }
    if !status
        .features
        .iter()
        .any(|feature| feature == protocol::FEATURE_BACKGROUND_PTY)
    {
        return Err(
            "agenttermd 未发布 pty/direct 能力，请升级 daemon 或确认未通过 AGENTTERM_BACKGROUND_PTY=0/false 关闭后台 PTY"
                .to_string(),
        );
    }
    if require_schedule_token
        && !status
            .features
            .iter()
            .any(|feature| feature == protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN)
    {
        return Err(
            "agenttermd 未发布 pty/scheduleToken 能力，请升级 daemon 后再启动带定时任务能力的会话"
                .to_string(),
        );
    }
    let daemon_id = status
        .daemon_id
        .filter(|id| is_valid_daemon_id(id))
        .ok_or_else(|| "agenttermd 未提供有效 daemonId，无法确认后台 PTY 身份".to_string())?;
    Ok(daemon_id)
}

pub fn ensure_running() -> Result<DaemonStatus, String> {
    if let Ok(status) = health() {
        return Ok(status);
    }
    let mut command = Command::new(daemon_binary());
    command
        .arg("--port")
        .arg("0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
        .spawn()
        .map_err(|error| format!("无法自动拉起 agenttermd：{error}"))?;
    for _ in 0..START_WAIT_ATTEMPTS {
        thread::sleep(Duration::from_millis(50));
        if let Ok(status) = health() {
            return Ok(status);
        }
    }
    Err("agenttermd 启动后未在限定时间内就绪".to_string())
}

pub fn stop() -> Result<(), String> {
    let response: RpcResponse = http_json(
        "POST",
        "/rpc",
        Some(&serde_json::json!({
            "jsonrpc": "2.0", "id": "desktop-stop", "method": "daemon/stop", "params": null
        })),
    )?;
    confirm_stop(response)
}

fn confirm_stop(response: RpcResponse) -> Result<(), String> {
    if response.jsonrpc != "2.0"
        || response.id != "desktop-stop"
        || response.error.is_some()
        || response.result != Some(protocol::RpcResult::Empty.into_value())
    {
        return Err("agenttermd 未确认停止请求".to_string());
    }
    Ok(())
}

pub fn rpc(method: String, params: Value) -> Result<Value, String> {
    let response: Value = http_json(
        "POST",
        "/rpc",
        Some(
            &serde_json::json!({ "jsonrpc": "2.0", "id": "desktop", "method": method, "params": params }),
        ),
    )?;
    if let Some(error) = response.get("error") {
        return Err(error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("daemon RPC 失败")
            .to_string());
    }
    Ok(response.get("result").cloned().unwrap_or(Value::Null))
}

pub fn rpc_with_start(method: &str, params: Value) -> Result<Value, String> {
    ensure_running()?;
    rpc(method.to_string(), params)
}

pub fn register_live_session(
    id: &str,
    tool_id: &str,
    project_id: Option<&str>,
    title: Option<&str>,
) -> Result<(), String> {
    let _ = rpc(
        "session/register".to_string(),
        serde_json::json!({ "id": id, "toolId": tool_id, "projectId": project_id, "title": title }),
    )?;
    Ok(())
}

pub fn unregister_live_session(id: &str) -> Result<(), String> {
    let _ = rpc(
        "session/unregister".to_string(),
        serde_json::json!({ "id": id }),
    )?;
    Ok(())
}

pub fn sync_permission(
    session_id: &str,
    request_id: &str,
    prompt: &str,
    options: &[(&str, &str)],
    revision: u64,
) -> Result<(), String> {
    let options = options
        .iter()
        .map(|(id, label)| serde_json::json!({ "id": id, "label": label }))
        .collect::<Vec<_>>();
    let _ = rpc(
        "acp/permissionSync".to_string(),
        serde_json::json!({
            "sessionId": session_id,
            "requestId": request_id,
            "prompt": prompt,
            "options": options,
            "revision": revision,
        }),
    )?;
    Ok(())
}

pub fn clear_permissions(session_id: &str, revision: u64) -> Result<(), String> {
    let _ = rpc(
        "acp/permissionClear".to_string(),
        serde_json::json!({ "sessionId": session_id, "revision": revision }),
    )?;
    Ok(())
}

pub fn drain_permission_responses(
    session_id: &str,
) -> Result<Vec<agentterm_core::model::ApprovalResponse>, String> {
    let result = rpc(
        "acp/drainPermissionResponses".to_string(),
        serde_json::json!({ "sessionId": session_id }),
    )?;
    if result.get("kind").and_then(Value::as_str) != Some("ApprovalResponses") {
        return Err("daemon 审批响应格式无效".to_string());
    }
    serde_json::from_value(
        result
            .get("value")
            .cloned()
            .ok_or("daemon 审批响应缺少 value")?,
    )
    .map_err(|error| format!("daemon 审批响应解析失败：{error}"))
}

fn disconnected_daemon(error: String) -> DaemonStatus {
    DaemonStatus {
        connected: false,
        address: "127.0.0.1:0".to_string(),
        daemon_id: None,
        error: Some(error),
        protocol_version: None,
        features: Vec::new(),
    }
}

#[tauri::command]
pub async fn daemon_status() -> DaemonStatus {
    match tauri::async_runtime::spawn_blocking(health).await {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => disconnected_daemon(error),
        Err(error) => disconnected_daemon(format!("daemon 状态检查中断：{error}")),
    }
}
#[tauri::command]
pub async fn daemon_start() -> Result<DaemonStatus, String> {
    tauri::async_runtime::spawn_blocking(ensure_running)
        .await
        .map_err(|error| format!("daemon 启动任务中断：{error}"))?
}
#[tauri::command]
pub async fn daemon_stop() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(stop)
        .await
        .map_err(|error| format!("daemon 停止任务中断：{error}"))?
}
#[tauri::command]
pub async fn daemon_rpc(method: String, params: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || rpc(method, params))
        .await
        .map_err(|error| format!("daemon RPC 任务中断：{error}"))?
}

#[tauri::command]
pub async fn daemon_pairing_link() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| -> Result<String, String> {
        let local_endpoint = format!("http://{}", address()?);
        let endpoint = rpc("mobile/endpoint".to_string(), serde_json::Value::Null)?;
        if endpoint.get("kind").and_then(Value::as_str) != Some("MobileEndpoint") {
            return Err("无法确认移动审批连接地址".into());
        }
        let remote_endpoint = endpoint.get("value").and_then(Value::as_str);
        let endpoint = remote_endpoint.unwrap_or(&local_endpoint);
        let pairing = rpc("mobile/pairingCreate".to_string(), serde_json::Value::Null)?;
        let value = pairing
            .get("value")
            .and_then(Value::as_str)
            .filter(|_| pairing.get("kind").and_then(Value::as_str) == Some("MobilePairing"))
            .ok_or("移动审批配对响应无效")?;
        let encoded = value
            .bytes()
            .map(|byte| format!("%{byte:02X}"))
            .collect::<String>();
        let page = remote_endpoint.unwrap_or("");
        Ok(format!(
            "{page}/?mobile=1#endpoint={endpoint}&token={encoded}"
        ))
    })
    .await
    .map_err(|error| format!("daemon 配对链接任务中断：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::{
        BoardChangedEvent, BoardEventSink, BoardSubscriptionConnection, daemon_binary,
        run_board_subscription,
    };
    use agentterm_core::automation::{BotComm, BotCommDeliveryStatus, BotCommEdgeType};
    use agentterm_core::protocol::{self, RpcEvent};
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct FakeSink {
        board_events: Arc<Mutex<Vec<BoardChangedEvent>>>,
        workflow_events: Arc<Mutex<Vec<BoardChangedEvent>>>,
        inbox_events: Arc<Mutex<Vec<BoardChangedEvent>>>,
        bot_comms_events: Arc<Mutex<Vec<super::BotCommsAppendedEvent>>>,
        stop: Arc<AtomicBool>,
    }

    impl BoardEventSink for FakeSink {
        fn emit_board(&self, event: BoardChangedEvent) -> Result<(), String> {
            let stop = event.revision == Some(3);
            self.board_events.lock().unwrap().push(event);
            if stop {
                self.stop.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        fn emit_workflow(&self, event: BoardChangedEvent) -> Result<(), String> {
            let stop = event.revision == Some(4);
            self.workflow_events.lock().unwrap().push(event);
            if stop {
                self.stop.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        fn emit_inbox(&self, event: BoardChangedEvent) -> Result<(), String> {
            self.inbox_events.lock().unwrap().push(event);
            Ok(())
        }

        fn emit_bot_comms(&self, event: super::BotCommsAppendedEvent) -> Result<(), String> {
            self.bot_comms_events.lock().unwrap().push(event);
            Ok(())
        }

        fn emit_runtime(&self, _event: BoardChangedEvent) -> Result<(), String> {
            Ok(())
        }
    }

    struct FakeConnection {
        messages: VecDeque<Result<Option<RpcEvent>, String>>,
    }

    impl BoardSubscriptionConnection for FakeConnection {
        fn receive(&mut self) -> Result<Option<RpcEvent>, String> {
            self.messages
                .pop_front()
                .unwrap_or_else(|| Err("closed".to_string()))
        }
    }

    #[test]
    fn daemon_binary_can_be_overridden_without_logging_credentials() {
        let _env = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_DAEMON_BIN", "agenttermd-test");
        }
        assert_eq!(daemon_binary(), "agenttermd-test");
        unsafe {
            std::env::remove_var("AGENTTERM_DAEMON_BIN");
        }
    }

    #[test]
    fn subscription_reconnects_resyncs_and_forwards_board_and_workflow_revisions() {
        let board_events = Arc::new(Mutex::new(Vec::new()));
        let workflow_events = Arc::new(Mutex::new(Vec::new()));
        let inbox_events = Arc::new(Mutex::new(Vec::new()));
        let bot_comms_events = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(AtomicUsize::new(0));
        let sink = FakeSink {
            board_events: Arc::clone(&board_events),
            workflow_events: Arc::clone(&workflow_events),
            inbox_events: Arc::clone(&inbox_events),
            bot_comms_events: Arc::clone(&bot_comms_events),
            stop: Arc::clone(&stop),
        };
        let connect_attempts = Arc::clone(&connections);
        run_board_subscription(
            move || {
                let attempt = connect_attempts.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    Ok(FakeConnection {
                        messages: VecDeque::from([
                            Ok(Some(protocol::board_changed_seq(1, 10))),
                            Ok(Some(protocol::workflow_changed_seq(2, 20))),
                            Ok(Some(protocol::inbox_changed_seq(2, 21))),
                            Ok(Some(protocol::bot_comm_appended(
                                BotComm {
                                    comm_id: "comm-1".into(),
                                    run_id: "run-1".into(),
                                    issue_id: "issue-1".into(),
                                    from_actor: "CODER".into(),
                                    to_actor: "REVIEWER_SNAPSHOT".into(),
                                    edge_type: BotCommEdgeType::ReviewLoop,
                                    loop_index: 1,
                                    delivery_status: BotCommDeliveryStatus::Delivered,
                                    idempotency_key: "key".into(),
                                    payload_json: "{}".into(),
                                    created_at: 1,
                                    delivered_at: Some(1),
                                },
                                2,
                                30,
                            ))),
                            Err("disconnected".to_string()),
                        ]),
                    })
                } else {
                    Ok(FakeConnection {
                        messages: VecDeque::from([Ok(Some(protocol::board_changed_seq(3, 40)))]),
                    })
                }
            },
            &sink,
            &stop,
            Duration::from_millis(1),
            Duration::from_millis(4),
        );

        assert_eq!(connections.load(Ordering::SeqCst), 2);
        assert_eq!(
            *board_events.lock().unwrap(),
            vec![
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
                BoardChangedEvent {
                    revision: Some(1),
                    seq: Some(10),
                    resync: false,
                },
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
                BoardChangedEvent {
                    revision: Some(3),
                    seq: Some(40),
                    resync: false,
                },
            ]
        );
        assert_eq!(
            *workflow_events.lock().unwrap(),
            vec![
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
                BoardChangedEvent {
                    revision: Some(2),
                    seq: Some(20),
                    resync: false,
                },
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
            ]
        );
        assert_eq!(
            *inbox_events.lock().unwrap(),
            vec![
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
                BoardChangedEvent {
                    revision: Some(2),
                    seq: Some(21),
                    resync: false,
                },
                BoardChangedEvent {
                    revision: None,
                    seq: None,
                    resync: true,
                },
            ]
        );
        let bot_comms = bot_comms_events.lock().unwrap();
        assert_eq!(bot_comms.len(), 3);
        assert!(bot_comms[0].resync);
        assert_eq!(bot_comms[1].seq, Some(30));
        assert_eq!(bot_comms[1].comm.as_ref().unwrap()["commId"], "comm-1");
        assert!(bot_comms[2].resync);
    }
}

#[cfg(test)]
mod golden_contract_tests {
    use super::daemon_status_from_health;
    use serde_json::Value;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const HEALTHZ: &str = include_str!("../../contracts/golden/healthz.json");
    const HEALTHZ_LEGACY: &str = include_str!("../../contracts/golden/healthz-legacy.json");
    const DAEMON_STATUS: &str = include_str!("../../contracts/golden/daemon-status.json");
    const DAEMON_STATUS_LEGACY: &str =
        include_str!("../../contracts/golden/daemon-status-legacy.json");

    #[test]
    fn daemon_status_ipc_shape_matches_the_shared_golden_fixtures() {
        let current: Value = serde_json::from_str(HEALTHZ).unwrap();
        let status = daemon_status_from_health("127.0.0.1:34567".to_string(), &current);
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::from_str::<Value>(DAEMON_STATUS).unwrap()
        );

        let legacy: Value = serde_json::from_str(HEALTHZ_LEGACY).unwrap();
        let status = daemon_status_from_health("127.0.0.1:34567".to_string(), &legacy);
        assert!(status.connected);
        assert!(status.protocol_version.is_none());
        assert!(status.features.is_empty());
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::from_str::<Value>(DAEMON_STATUS_LEGACY).unwrap()
        );
    }

    #[test]
    fn daemon_id_validation_rejects_empty_oversized_and_path_like_values() {
        assert!(super::is_valid_daemon_id("daemon-abc_1.2"));
        assert!(!super::is_valid_daemon_id(""));
        assert!(!super::is_valid_daemon_id("daemon/other"));
        assert!(!super::is_valid_daemon_id("daemon id"));
        assert!(!super::is_valid_daemon_id(&"a".repeat(129)));
    }

    #[test]
    fn shutdown_reports_a_panicked_subscription_thread() {
        let subscription = super::DaemonBoardSubscription {
            stop: Arc::new(AtomicBool::new(false)),
            thread: Mutex::new(Some(std::thread::spawn(|| panic!("subscription fixture")))),
        };
        subscription.shutdown();
        assert!(subscription.stop.load(Ordering::SeqCst));
        assert!(subscription.thread.lock().unwrap().is_none());
    }

    #[test]
    fn stop_requires_a_matching_success_response() {
        use agentterm_core::protocol::{RpcResult, ok_response};

        let mut response = ok_response("desktop-stop".into(), RpcResult::Empty);
        assert!(super::confirm_stop(response.clone()).is_ok());
        response.id = "another-request".into();
        assert!(super::confirm_stop(response.clone()).is_err());
        response.id = "desktop-stop".into();
        response.result = None;
        assert!(super::confirm_stop(response).is_err());
    }

    #[test]
    fn rpc_io_errors_explain_timeouts_in_chinese() {
        let timed_out = super::rpc_io_error(
            std::io::Error::new(std::io::ErrorKind::TimedOut, "os error"),
            "读取 agenttermd 响应",
        );
        assert!(timed_out.contains("超时"), "got: {timed_out}");
        assert!(timed_out.contains("agenttermd"), "got: {timed_out}");
        let refused = super::rpc_io_error(
            std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"),
            "向 agenttermd 发送请求",
        );
        assert!(refused.contains("失败"), "got: {refused}");
    }

    #[test]
    fn pty_close_1013_maps_to_an_explicit_overflow_error() {
        let overflow = super::pty_close_error(Some(tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::Again,
            reason: "PTY stream queue full".into(),
        }));
        assert_eq!(overflow.kind, super::DaemonPtyStreamErrorKind::Overflow);
        assert!(overflow.message.contains("PTY stream queue full"));

        let closed = super::pty_close_error(Some(tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::Normal,
            reason: "done".into(),
        }));
        assert_eq!(closed.kind, super::DaemonPtyStreamErrorKind::Closed);
    }
}
