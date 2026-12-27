use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use agentterm_core::limits::{MAX_CONNECTIONS, MAX_RPC_BYTES};
use agentterm_core::protocol::{RpcRequest, RpcResponse};
use tungstenite::Message;
use tungstenite::protocol::WebSocketConfig;

use crate::lock::InstanceLock;
use crate::rpc::{self, BoardService, SharedState};
use crate::storage;

const DEFAULT_PORT: u16 = 0;

pub fn run(args: Vec<String>) -> Result<(), String> {
    let options = Options::parse(&args)?;
    let _runtime = storage::runtime_dir().map_err(|error| error.to_string())?;
    let token_path = storage::token_path().map_err(|error| error.to_string())?;
    if options.stop {
        return stop_existing(&token_path, options.port);
    }
    let lock_path = storage::lock_path().map_err(|error| error.to_string())?;
    let board_directory = storage::data_dir().map_err(|error| error.to_string())?;
    let token = storage::random_token().map_err(|error| error.to_string())?;
    let daemon_id = storage::daemon_id(&token);
    let (_instance, board) = acquire_instance_and_board(&lock_path, &board_directory, &daemon_id)?;
    storage::write_token(&token_path, &token).map_err(|error| error.to_string())?;
    let listener = TcpListener::bind((options.bind.as_str(), options.port))
        .map_err(|error| format!("无法监听控制面：{error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    storage::write_token(
        &storage::endpoint_path().map_err(|error| error.to_string())?,
        &address.port().to_string(),
    )
    .map_err(|error| error.to_string())?;
    let state = rpc::new_state();
    let mut saved =
        storage::load_state().map_err(|error| format!("无法恢复 daemon 状态：{error}"))?;
    // `stopping` is an in-memory lifecycle flag. A clean stop must not make
    // the next explicitly started daemon exit immediately after loading JSON.
    saved.stopping = false;
    *state.lock().map_err(|_| "控制面状态不可用".to_string())? = saved;
    eprintln!("agenttermd listening on {address}");
    serve(
        listener,
        token,
        daemon_id,
        state,
        board,
        options.max_connections,
    )
}

fn acquire_instance_and_board(
    lock_path: &std::path::Path,
    board_directory: &std::path::Path,
    daemon_instance_id: &str,
) -> Result<(InstanceLock, Arc<BoardService>), String> {
    let instance = InstanceLock::acquire(lock_path).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock
            || matches!(error.raw_os_error(), Some(11) | Some(33))
        {
            "已有 agenttermd 实例正在运行".to_string()
        } else {
            format!("无法获取 daemon 单实例锁：{error}")
        }
    })?;
    let ledger_directory = if std::env::var_os("AGENTTERM_DAEMON_DATA_DIR").is_some() {
        board_directory
    } else {
        board_directory.parent().ok_or("无法定位主任务账本")?
    };
    let board = Arc::new(
        BoardService::open(
            &board_directory.join("agentterm-board.sqlite3"),
            &board_directory.join("agentterm-board-snapshot.json"),
            daemon_instance_id,
        )
        .map_err(|error| format!("无法打开 SQLite 看板：{error}"))?
        .with_main_ledger_path(ledger_directory.join("agentterm-main-task-ledger.log")),
    );
    Ok((instance, board))
}

#[derive(Debug)]
struct Options {
    bind: String,
    port: u16,
    stop: bool,
    max_connections: usize,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            bind: "127.0.0.1".to_string(),
            port: DEFAULT_PORT,
            stop: false,
            max_connections: MAX_CONNECTIONS,
        };
        let mut cursor = args.iter();
        while let Some(arg) = cursor.next() {
            match arg.as_str() {
                "--stop" => options.stop = true,
                "--bind" => options.bind = cursor.next().ok_or("--bind 需要地址")?.clone(),
                "--port" => {
                    options.port = cursor
                        .next()
                        .ok_or("--port 需要端口")?
                        .parse()
                        .map_err(|_| "--port 无效")?
                }
                "--max-connections" => {
                    options.max_connections = cursor
                        .next()
                        .ok_or("--max-connections 需要数值")?
                        .parse()
                        .map_err(|_| "--max-connections 无效")?
                }
                "--allow-lan" => {}
                "--help" | "-h" => {
                    println!("agenttermd [--bind 127.0.0.1] [--port 0] [--allow-lan] [--stop]");
                    std::process::exit(0);
                }
                unknown => return Err(format!("未知参数：{unknown}")),
            }
        }
        if options.bind != "127.0.0.1"
            && options.bind != "0.0.0.0"
            && options.bind.parse::<std::net::IpAddr>().is_err()
        {
            return Err("--bind 必须是 IP 地址".to_string());
        }
        let loopback = options
            .bind
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
        if !loopback && !options.stop {
            return Err("控制面只允许本机回环监听；远程访问需要加密传输".to_string());
        }
        if options.max_connections == 0 || options.max_connections > MAX_CONNECTIONS {
            return Err("--max-connections 超出上限".to_string());
        }
        Ok(options)
    }
}

fn serve(
    listener: TcpListener,
    token: String,
    daemon_id: String,
    state: SharedState,
    board: Arc<BoardService>,
    max_connections: usize,
) -> Result<(), String> {
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    loop {
        if rpc::stopping(&state) {
            board.shutdown();
            return Ok(());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                stream
                    .set_nonblocking(false)
                    .map_err(|error| format!("无法设置控制面连接为阻塞模式：{error}"))?;
                let current = active.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
                if current > max_connections {
                    active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    let _ = write_http_error(stream, 429, "连接数超过上限");
                    continue;
                }
                let token = token.clone();
                let daemon_id = daemon_id.clone();
                let state = Arc::clone(&state);
                let board = Arc::clone(&board);
                let active = Arc::clone(&active);
                thread::spawn(move || {
                    if let Err(error) =
                        handle_connection(stream, &token, &daemon_id, &state, &board)
                    {
                        eprintln!("agenttermd connection failed: {error}");
                    }
                    if let Err(error) = storage::save_state(&state) {
                        eprintln!("agenttermd state persistence failed: {error}");
                    }
                    active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25))
            }
            Err(error) => {
                board.shutdown();
                return Err(format!("控制面监听失败：{error}"));
            }
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    token: &str,
    daemon_id: &str,
    state: &SharedState,
    board: &BoardService,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    let mut preview = [0_u8; 256];
    let preview_len = stream
        .peek(&mut preview)
        .map_err(|error| error.to_string())?;
    if std::str::from_utf8(&preview[..preview_len])
        .unwrap_or_default()
        .starts_with("GET /ws")
    {
        return handle_websocket(stream, token, daemon_id, state, board);
    }
    let request = read_http_request(&mut stream).map_err(|error| error.to_string())?;
    if request.method == "OPTIONS" && request.path == "/rpc" {
        return write_preflight(stream, request.origin.as_deref());
    }
    if request.method == "GET" && request.path == "/identity" {
        // The daemon identifier is a short digest derived from the token. It
        // lets the CLI verify that the listener still belongs to its paired
        // daemon before sending the Bearer credential to that port.
        return HttpResponse::json(200, serde_json::json!({ "daemonId": daemon_id }))
            .write_to(stream, request.origin.as_deref());
    }
    let administrator = request.authorization.as_deref() == Some(&format!("Bearer {token}"));
    let mobile_digest = request.authorization.as_deref().and_then(|header| {
        if administrator {
            return None;
        }
        let value = header.strip_prefix("Bearer ")?;
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] = Sha256::digest(value.as_bytes()).into();
        let valid = state.lock().is_ok_and(|guard| {
            guard.mobile_pairing.is_some_and(|(expected, expires)| {
                digest == expected && std::time::Instant::now() < expires
            })
        });
        valid.then_some(digest)
    });
    let mobile = mobile_digest.is_some();
    if !administrator && !mobile {
        write_http_error(stream, 401, "需要有效的 Bearer token")?;
        return Ok(());
    }
    if mobile && (request.path != "/rpc" || request.method != "POST") {
        return write_http_error(stream, 403, "移动配对仅用于审批");
    }
    let response = match request.path.as_str() {
        "/healthz" => {
            // Self-describing status: the desktop shell reads the protocol
            // version and feature list here to surface an old daemon instead
            // of silently degrading the read filters it does not implement.
            let capabilities = rpc::capabilities(daemon_id.to_string());
            HttpResponse::json(
                200,
                serde_json::json!({
                    "status": "ok",
                    "daemonId": daemon_id,
                    "protocolVersion": capabilities.protocol_version,
                    "features": capabilities.features,
                }),
            )
        }
        "/capabilities" => HttpResponse::json(200, rpc::capabilities(daemon_id.to_string())),
        "/rpc" if request.method == "POST" => {
            if request.body.len() > MAX_RPC_BYTES {
                return write_http_error(stream, 413, "请求超过上限");
            }
            let parsed: RpcRequest = serde_json::from_slice(&request.body)
                .map_err(|_| "JSON-RPC 请求无效".to_string())?;
            if mobile
                && !matches!(
                    parsed.method.as_str(),
                    "acp/permissionList" | "acp/permissionRespond"
                )
            {
                return write_http_error(stream, 403, "移动配对仅用于审批");
            }
            if mobile
                && parsed.method == "acp/permissionRespond"
                && parsed
                    .params
                    .get("expectedRevision")
                    .and_then(serde_json::Value::as_u64)
                    .is_none_or(|revision| revision == 0)
            {
                return write_http_error(stream, 403, "审批必须绑定当前版本");
            }
            let result = if let Some(digest) = mobile_digest {
                rpc::handle_mobile_request(parsed, state, digest)
            } else {
                rpc::handle_with_board(parsed, state, Some(board), daemon_id)
            };
            HttpResponse::json(200, result)
        }
        _ => HttpResponse::json(404, serde_json::json!({ "error": "not found" })),
    };
    response.write_to(stream, request.origin.as_deref())
}

fn handle_websocket(
    stream: TcpStream,
    token: &str,
    daemon_id: &str,
    state: &SharedState,
    board: &BoardService,
) -> Result<(), String> {
    let expected = format!("Bearer {token}");
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_RPC_BYTES))
        .max_frame_size(Some(MAX_RPC_BYTES))
        .max_write_buffer_size(MAX_RPC_BYTES.saturating_mul(2));
    let mut socket = tungstenite::accept_hdr_with_config(
        stream,
        |request: &tungstenite::handshake::server::Request,
         response: tungstenite::handshake::server::Response| {
            let actual = request
                .headers()
                .get("Authorization")
                .and_then(|value| value.to_str().ok());
            if actual != Some(expected.as_str()) {
                return Err(tungstenite::http::Response::builder()
                    .status(tungstenite::http::StatusCode::UNAUTHORIZED)
                    .body(Some("需要有效的 Bearer token".to_string()))
                    .expect("static unauthorized response is valid"));
            }
            Ok(response)
        },
        Some(config),
    )
    .map_err(|error| format!("WebSocket 握手失败：{error}"))?;
    let board_events = board.subscribe();
    let hello = socket
        .read()
        .map_err(|error| format!("读取 hello 失败：{error}"))?;
    {
        let message = hello
            .into_text()
            .map_err(|_| "WS hello 必须是文本".to_string())?;
        let parsed: RpcRequest =
            serde_json::from_str(&message).map_err(|_| "WS hello JSON 无效".to_string())?;
        if parsed.method != "hello" {
            let response = RpcResponse {
                jsonrpc: "2.0".to_string(),
                id: parsed.id,
                result: None,
                error: Some(agentterm_core::protocol::error(
                    "HELLO_REQUIRED",
                    "必须先发送 hello",
                    false,
                )),
            };
            socket
                .send(Message::Text(
                    serde_json::to_string(&response).unwrap().into(),
                ))
                .map_err(|error| error.to_string())?;
            let _ = socket.close(None);
            return Ok(());
        }
        let response = rpc::handle_with_board(parsed, state, Some(board), daemon_id);
        socket
            .send(Message::Text(
                serde_json::to_string(&response).unwrap().into(),
            ))
            .map_err(|error| error.to_string())?;
    }
    socket
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|error| error.to_string())?;
    loop {
        while let Ok(event) = board_events.try_recv() {
            let text = serde_json::to_string(&event).map_err(|error| error.to_string())?;
            if text.len() > agentterm_core::limits::MAX_EVENT_BYTES {
                return Err("WS 事件超过上限".to_string());
            }
            socket
                .send(Message::Text(text.into()))
                .map_err(|error| error.to_string())?;
        }
        if rpc::stopping(state) {
            break;
        }
        let message = match socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(error) => return Err(format!("WS 读取失败：{error}")),
        };
        if message.is_close() {
            break;
        }
        let text = message
            .into_text()
            .map_err(|_| "WS 只支持文本 JSON-RPC".to_string())?;
        if text.len() > MAX_RPC_BYTES {
            return Err("WS 消息超过上限".to_string());
        }
        let request: RpcRequest =
            serde_json::from_str(&text).map_err(|_| "JSON-RPC 请求无效".to_string())?;
        let response = rpc::handle_with_board(request, state, Some(board), daemon_id);
        socket
            .send(Message::Text(
                serde_json::to_string(&response).unwrap().into(),
            ))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

struct HttpRequest {
    method: String,
    path: String,
    authorization: Option<String>,
    body: Vec<u8>,
    origin: Option<String>,
}

fn read_http_request(stream: &mut TcpStream) -> io::Result<HttpRequest> {
    let mut bytes = Vec::with_capacity(4096);
    let mut chunk = [0_u8; 4096];
    let header_end;
    loop {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "请求为空"));
        }
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.len() > MAX_RPC_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "请求超过上限"));
        }
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = index + 4;
            break;
        }
    }
    let headers = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "请求头不是 UTF-8"))?;
    let mut lines = headers.split("\r\n");
    let first = lines
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "请求行缺失"))?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut authorization = None;
    let mut content_length = 0_usize;
    let mut origin = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "authorization" => authorization = Some(value.trim().to_string()),
                "content-length" => {
                    content_length = value.trim().parse().map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "Content-Length 无效")
                    })?
                }
                "origin" => origin = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    if content_length > MAX_RPC_BYTES || header_end + content_length > MAX_RPC_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "请求体超过上限"));
    }
    while bytes.len() < header_end + content_length {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "请求体不完整"));
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(HttpRequest {
        method,
        path,
        authorization,
        body: bytes[header_end..header_end + content_length].to_vec(),
        origin,
    })
}

struct HttpResponse {
    status: u16,
    body: Vec<u8>,
    content_type: &'static str,
}

impl HttpResponse {
    fn json<T: serde::Serialize>(status: u16, value: T) -> Self {
        Self {
            status,
            body: serde_json::to_vec(&value).unwrap(),
            content_type: "application/json",
        }
    }
    fn write_to(self, mut stream: TcpStream, origin: Option<&str>) -> Result<(), String> {
        let reason = match self.status {
            200 => "OK",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Payload Too Large",
            429 => "Too Many Requests",
            _ => "Error",
        };
        let cors = allowed_origin(origin)
            .map(|value| format!("Access-Control-Allow-Origin: {value}\r\nVary: Origin\r\n"))
            .unwrap_or_default();
        write!(stream, "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{cors}Connection: close\r\n\r\n", self.status, self.content_type, self.body.len()).map_err(|error| error.to_string())?;
        stream
            .write_all(&self.body)
            .map_err(|error| error.to_string())
    }
}

fn write_http_error(stream: TcpStream, status: u16, message: &str) -> Result<(), String> {
    HttpResponse::json(status, serde_json::json!({ "error": message })).write_to(stream, None)
}

fn allowed_origin(origin: Option<&str>) -> Option<&str> {
    let origin = origin?;
    let local = origin.starts_with("http://127.0.0.1:")
        || origin.starts_with("http://localhost:")
        || origin == "http://127.0.0.1"
        || origin == "http://localhost";
    if local || std::env::var("AGENTTERM_ALLOWED_ORIGIN").ok().as_deref() == Some(origin) {
        Some(origin)
    } else {
        None
    }
}

fn write_preflight(mut stream: TcpStream, origin: Option<&str>) -> Result<(), String> {
    let Some(origin) = allowed_origin(origin) else {
        return write_http_error(stream, 403, "Origin 未获允许");
    };
    write!(
        stream,
        "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {origin}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Max-Age: 300\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .map_err(|error| error.to_string())
}

fn stop_existing(token_path: &std::path::Path, port: u16) -> Result<(), String> {
    let token = storage::read_token(token_path)
        .map_err(|error| format!("无法读取 daemon token：{error}"))?;
    let port = if port == 0 {
        let endpoint = storage::endpoint_path().map_err(|error| error.to_string())?;
        storage::read_token(&endpoint)
            .map_err(|error| format!("无法读取 daemon 端口：{error}"))?
            .parse::<u16>()
            .map_err(|_| "daemon 端口无效".to_string())?
    } else {
        port
    };
    let address = format!("127.0.0.1:{port}");
    let mut stream =
        TcpStream::connect(address).map_err(|error| format!("无法连接现有 daemon：{error}"))?;
    let body = serde_json::to_vec(&agentterm_core::protocol::RpcRequest {
        jsonrpc: "2.0".to_string(),
        id: "stop".to_string(),
        method: "daemon/stop".to_string(),
        params: serde_json::Value::Null,
    })
    .map_err(|error| error.to_string())?;
    write!(stream, "POST /rpc HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).map_err(|error| error.to_string())?;
    stream.write_all(&body).map_err(|error| error.to_string())?;
    let _ = stream.shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Options, acquire_instance_and_board, handle_connection};
    use crate::lock::InstanceLock;
    use crate::rpc::{self, BoardService};
    use agentterm_core::repository::BoardTask;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use tungstenite::Message;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::handshake::server::{Request, Response};
    use tungstenite::http::HeaderValue;
    use tungstenite::http::StatusCode;

    fn temp_root(label: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "agentterm-daemon-{label}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn board_service(label: &str) -> (std::path::PathBuf, Arc<BoardService>) {
        let root = temp_root(label);
        let board = BoardService::open(
            &root.join("agentterm-board.sqlite3"),
            &root.join("agentterm-board-snapshot.json"),
            "daemon-test",
        )
        .unwrap();
        (root, Arc::new(board))
    }

    #[test]
    fn binds_loopback_by_default_and_rejects_unknown_flags() {
        let options = Options::parse(&[]).unwrap();
        assert_eq!(options.bind, "127.0.0.1");
        assert!(Options::parse(&["--unknown".to_string()]).is_err());
        assert!(Options::parse(&["--bind".to_string(), "0.0.0.0".to_string()]).is_err());
        assert!(
            Options::parse(&[
                "--bind".to_string(),
                "0.0.0.0".to_string(),
                "--allow-lan".to_string()
            ])
            .is_err()
        );
    }

    fn authorize_websocket(
        request: &Request,
        response: Response,
        expected: &str,
    ) -> Result<Response, tungstenite::handshake::server::ErrorResponse> {
        let actual = request
            .headers()
            .get("Authorization")
            .and_then(|value| value.to_str().ok());
        if actual != Some(expected) {
            return Err(tungstenite::http::Response::builder()
                .status(StatusCode::UNAUTHORIZED)
                .body(Some("需要有效的 Bearer token".to_string()))
                .unwrap());
        }
        Ok(response)
    }

    #[test]
    fn websocket_handshake_rejects_missing_and_wrong_tokens() {
        let response = Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .body(())
            .unwrap();
        let missing = Request::builder().uri("/ws").body(()).unwrap();
        let wrong = Request::builder()
            .uri("/ws")
            .header("Authorization", "Bearer wrong")
            .body(())
            .unwrap();
        assert!(authorize_websocket(&missing, response.clone(), "Bearer expected").is_err());
        assert!(authorize_websocket(&wrong, response, "Bearer expected").is_err());
    }

    #[test]
    fn instance_lock_is_acquired_before_the_board_database_is_opened() {
        let root = temp_root("lock-order");
        let lock_path = root.join("agenttermd.lock");
        let board_directory = root.join("data");
        fs::create_dir_all(&board_directory).unwrap();
        let database = board_directory.join("agentterm-board.sqlite3");

        assert!(!database.exists());
        {
            let (_instance, _board) =
                acquire_instance_and_board(&lock_path, &board_directory, "daemon-test").unwrap();
            assert!(database.exists());
            let error = acquire_instance_and_board(&lock_path, &board_directory, "daemon-test")
                .err()
                .unwrap();
            assert!(error.contains("已有 agenttermd 实例正在运行"), "{error}");
        }
        assert!(InstanceLock::acquire(&lock_path).is_ok());
    }

    #[test]
    fn http_rpc_rejects_missing_and_wrong_bearer_tokens() {
        for (label, authorization) in [
            ("missing", None),
            ("wrong", Some("Bearer wrong")),
            ("correct", Some("Bearer expected")),
        ] {
            let (_root, board) = board_service(label);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let token = "expected".to_string();
            let server = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let state = rpc::new_state();
                handle_connection(stream, &token, "daemon-test", &state, board.as_ref())
            });
            let mut client = TcpStream::connect(address).unwrap();
            let body = serde_json::to_vec(&agentterm_core::protocol::RpcRequest {
                jsonrpc: "2.0".into(),
                id: "ping".into(),
                method: "ping".into(),
                params: serde_json::Value::Null,
            })
            .unwrap();
            let authorization = authorization
                .map(|value| format!("Authorization: {value}\r\n"))
                .unwrap_or_default();
            write!(
                client,
                "POST /rpc HTTP/1.1\r\nHost: localhost\r\n{authorization}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            client.write_all(&body).unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            server.join().unwrap().unwrap();
            if label == "correct" {
                assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            } else {
                assert!(response.starts_with("HTTP/1.1 401"), "{response}");
            }
        }
    }

    #[test]
    fn mobile_pairing_is_scoped_and_revocable() {
        let (_root, board) = board_service("mobile-pairing");
        let state = rpc::new_state();
        let request =
            |method: &str, params: serde_json::Value| agentterm_core::protocol::RpcRequest {
                jsonrpc: "2.0".into(),
                id: "mobile-fixture".into(),
                method: method.into(),
                params,
            };
        let call = |method: &str, params: serde_json::Value| {
            rpc::handle_with_board(request(method, params), &state, None, "daemon-test")
        };
        let created = call("mobile/pairingCreate", serde_json::Value::Null);
        let pairing = created.result.unwrap()["value"]
            .as_str()
            .unwrap()
            .to_owned();
        let rpc_over_http = |method: &str, params: serde_json::Value| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server_state = Arc::clone(&state);
            let server_board = Arc::clone(&board);
            let server = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                handle_connection(
                    stream,
                    "administrator-fixture",
                    "daemon-test",
                    &server_state,
                    &server_board,
                )
            });
            let body = serde_json::to_vec(&request(method, params)).unwrap();
            let mut client = TcpStream::connect(address).unwrap();
            write!(
                client,
                "POST /rpc HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {pairing}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            client.write_all(&body).unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            server.join().unwrap().unwrap();
            response
        };
        let list_status = rpc_over_http("acp/permissionList", serde_json::Value::Null);
        assert!(list_status.starts_with("HTTP/1.1 200"));
        let session = call(
            "session/register",
            serde_json::json!({"id":"s", "toolId":"codex"}),
        );
        assert!(session.error.is_none());
        let approval = call(
            "acp/permissionSync",
            serde_json::json!({
                "sessionId":"s", "requestId":"a", "prompt":"fixture",
                "options":[{"id":"allow", "label":"Allow"}], "revision":7
            }),
        );
        assert!(approval.error.is_none());
        let parse_response = |response: &str| -> serde_json::Value {
            assert!(response.starts_with("HTTP/1.1 200"));
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
        };
        let visible = rpc_over_http("acp/permissionList", serde_json::Value::Null);
        assert_eq!(
            parse_response(&visible)["result"]["value"][0]["revision"],
            7
        );
        let respond = |option: &str, revision: u64| {
            rpc_over_http(
                "acp/permissionRespond",
                serde_json::json!({"sessionId":"s", "requestId":"a", "optionId":option, "expectedRevision":revision}),
            )
        };
        assert_eq!(
            parse_response(&respond("allow", 6))["error"]["code"],
            "STALE_REVISION"
        );
        assert_eq!(
            parse_response(&respond("unknown", 7))["error"]["code"],
            "INVALID_PARAMS"
        );
        assert_eq!(
            parse_response(&respond("allow", 7))["result"]["kind"],
            "Approval"
        );
        assert_eq!(
            parse_response(&respond("allow", 7))["error"]["code"],
            "NOT_FOUND"
        );
        assert_eq!(state.lock().unwrap().approval_responses.len(), 1);
        let stop_status = rpc_over_http("daemon/stop", serde_json::Value::Null);
        assert!(stop_status.starts_with("HTTP/1.1 403"));
        let pair_status = rpc_over_http("mobile/pairingCreate", serde_json::Value::Null);
        assert!(pair_status.starts_with("HTTP/1.1 403"));
        let unbound_status = rpc_over_http(
            "acp/permissionRespond",
            serde_json::json!({"sessionId":"s", "requestId":"a"}),
        );
        assert!(unbound_status.starts_with("HTTP/1.1 403"));
        assert!(!rpc::stopping(&state));
        let revoked = call("mobile/pairingRevoke", serde_json::Value::Null);
        assert!(revoked.error.is_none());
        let revoked_status = rpc_over_http("acp/permissionList", serde_json::Value::Null);
        assert!(revoked_status.starts_with("HTTP/1.1 401"));
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] = Sha256::digest(pairing.as_bytes()).into();
        let after_revoke = rpc::handle_mobile_request(
            request("acp/permissionList", serde_json::Value::Null),
            &state,
            digest,
        );
        assert_eq!(after_revoke.error.unwrap().code, "PAIRING_REQUIRED");
    }

    #[test]
    fn healthz_reports_the_protocol_version_and_feature_list() {
        let (_root, board) = board_service("healthz-capabilities");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let token = "expected".to_string();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let state = rpc::new_state();
            handle_connection(stream, &token, "daemon-test", &state, board.as_ref())
        });
        let mut client = TcpStream::connect(address).unwrap();
        write!(
            client,
            "GET /healthz HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer expected\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        server.join().unwrap().unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        let body = response.split("\r\n\r\n").nth(1).unwrap();
        let value: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(value["status"], "ok");
        assert_eq!(value["protocolVersion"], 1);
        let features = value["features"].as_array().unwrap();
        for name in [
            agentterm_core::protocol::FEATURE_BOT_COMMS_RUN_FILTERS,
            agentterm_core::protocol::FEATURE_BOT_COMMS_WORKTREE_SCOPE,
            agentterm_core::protocol::FEATURE_WORKFLOW_RETAINED_LEASES,
        ] {
            assert!(
                features
                    .iter()
                    .any(|feature| feature.as_str() == Some(name)),
                "/healthz must advertise {name}: {features:?}"
            );
        }
    }

    #[test]
    fn websocket_receives_board_changed_after_a_mutation() {
        let (_root, board) = board_service("websocket-event");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server_board = Arc::clone(&board);
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let state = rpc::new_state();
            handle_connection(
                stream,
                "expected",
                "daemon-test",
                &state,
                server_board.as_ref(),
            )
        });

        let mut request = format!("ws://{address}/ws").into_client_request().unwrap();
        request
            .headers_mut()
            .insert("Authorization", HeaderValue::from_static("Bearer expected"));
        let stream = TcpStream::connect(address).unwrap();
        let (mut socket, _) = tungstenite::client::client(request, stream).unwrap();
        socket
            .get_mut()
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
            .send(Message::Text(
                serde_json::to_string(&agentterm_core::protocol::RpcRequest {
                    jsonrpc: "2.0".into(),
                    id: "hello".into(),
                    method: "hello".into(),
                    params: serde_json::Value::Null,
                })
                .unwrap()
                .into(),
            ))
            .unwrap();
        let hello = socket.read().unwrap().into_text().unwrap();
        assert!(hello.contains("Capabilities"), "{hello}");

        let task = BoardTask {
            id: "task-ws".into(),
            project_id: "project".into(),
            title: "WS 事件".into(),
            source_system: None,
            source_task_id: None,
            source_description: None,
            source_url: None,
            status: agentterm_core::repository::BoardStatus::Todo,
            max_review_rounds: 1,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 1,
            updated_at: 1,
        };
        let response = rpc::handle_with_board(
            agentterm_core::protocol::RpcRequest {
                jsonrpc: "2.0".into(),
                id: "create".into(),
                method: agentterm_core::protocol::BOARD_TASK_CREATE.into(),
                params: serde_json::json!({ "task": task }),
            },
            &rpc::new_state(),
            Some(board.as_ref()),
            "daemon-test",
        );
        assert!(response.error.is_none());

        let event = socket.read().unwrap().into_text().unwrap();
        let event: agentterm_core::protocol::RpcEvent = serde_json::from_str(&event).unwrap();
        assert_eq!(event.method, agentterm_core::protocol::BOARD_CHANGED);
        assert_eq!(event.params["revision"], 1);

        let second = rpc::handle_with_board(
            agentterm_core::protocol::RpcRequest {
                jsonrpc: "2.0".into(),
                id: "create-second".into(),
                method: agentterm_core::protocol::BOARD_TASK_CREATE.into(),
                params: serde_json::json!({
                    "task": {
                        "id": "task-ws-2",
                        "projectId": "project",
                        "title": "WS 单调事件",
                        "status": "Todo",
                        "maxReviewRounds": 1,
                        "reviewRound": 0,
                        "humanApproved": false,
                        "activeAttemptId": null,
                        "writerLeaseId": null,
                        "createdAt": 2,
                        "updatedAt": 2
                    }
                }),
            },
            &rpc::new_state(),
            Some(board.as_ref()),
            "daemon-test",
        );
        assert!(second.error.is_none());
        let second_event = socket.read().unwrap().into_text().unwrap();
        let second_event: agentterm_core::protocol::RpcEvent =
            serde_json::from_str(&second_event).unwrap();
        assert_eq!(second_event.method, agentterm_core::protocol::BOARD_CHANGED);
        assert_eq!(second_event.params["revision"], 2);
        socket.send(Message::Close(None)).unwrap();
        drop(socket);
        server.join().unwrap().unwrap();
    }
}
