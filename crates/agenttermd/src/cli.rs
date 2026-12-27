use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use agentterm_core::limits::MAX_RPC_BYTES;
use agentterm_core::protocol::{self, RpcRequest, RpcResponse};
use agentterm_core::workflow::WorkflowGraph;
use serde_json::{Value, json};

use crate::storage;

struct Connection {
    address: String,
    token: String,
    daemon_id: String,
}

pub fn run(args: &[String]) -> Result<(), String> {
    if let Some(output) = local_command(args)? {
        return print_output(&output);
    }
    let connection = local_connection()?;
    let output = run_with_connection(args, &connection)?;
    print_output(&output)
}

fn print_output(output: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(&output).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn local_connection() -> Result<Connection, String> {
    let runtime = storage::data_dir()
        .map_err(|error| format!("无法定位 daemon 数据目录：{error}"))?
        .join("daemon");
    let port = storage::read_token(&runtime.join("endpoint"))
        .map_err(|error| format!("无法读取本地 daemon endpoint：{error}"))?
        .parse::<u16>()
        .map_err(|_| "本地 daemon endpoint 无效".to_string())?;
    if port == 0 {
        return Err("本地 daemon endpoint 无效".to_string());
    }
    let token = storage::read_token(&runtime.join("session.token"))
        .map_err(|error| format!("无法读取本地 daemon token：{error}"))?;
    Ok(Connection {
        address: format!("127.0.0.1:{port}"),
        daemon_id: storage::daemon_id(&token),
        token,
    })
}

fn local_command(args: &[String]) -> Result<Option<Value>, String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(help());
    };
    match command {
        "help" | "--help" | "-h" if args.len() == 1 => Ok(Some(json!({ "usage": help() }))),
        "status" | "capabilities" => {
            if args.len() != 1 {
                return Err(format!("{command} 不接受额外参数"));
            }
            Ok(None)
        }
        "board" if args.get(1).map(String::as_str) == Some("snapshot") && args.len() == 2 => {
            Ok(None)
        }
        "workflow" => {
            validate_workflow_options(&args[1..])?;
            Ok(None)
        }
        _ => Err(help()),
    }
}

fn validate_workflow_options(args: &[String]) -> Result<(), String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(help());
    };
    let values = parse_options(&args[1..])?;
    let keys: &[&str] = match action {
        "snapshot" => &["project", "task", "worktree", "session"],
        "upsert" => &["project", "task", "worktree", "session", "revision", "file"],
        "advance" => &[
            "project", "task", "worktree", "session", "revision", "graph", "edge",
        ],
        _ => return Err(help()),
    };
    require_exact_keys(&values, keys)?;
    for key in ["project", "task", "worktree", "session"] {
        required(&values, key)?;
    }
    if matches!(action, "upsert" | "advance") {
        parse_revision(required(&values, "revision")?)?;
    }
    if action == "upsert" {
        required(&values, "file")?;
    }
    if action == "advance" {
        required(&values, "graph")?;
        required(&values, "edge")?;
    }
    Ok(())
}

fn run_with_connection(args: &[String], connection: &Connection) -> Result<Value, String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(help());
    };
    match command {
        "status" => {
            if args.len() != 1 {
                return Err("status 不接受额外参数".into());
            }
            rpc(connection, "ping", Value::Null)
        }
        "capabilities" => {
            if args.len() != 1 {
                return Err("capabilities 不接受额外参数".into());
            }
            rpc(connection, "capabilities", Value::Null)
        }
        "board" if args.get(1).map(String::as_str) == Some("snapshot") && args.len() == 2 => {
            require_capability(connection, protocol::BOARD_SNAPSHOT)?;
            rpc(connection, protocol::BOARD_SNAPSHOT, Value::Null)
        }
        "workflow" => workflow_command(&args[1..], connection),
        "help" | "--help" | "-h" => Ok(json!({ "usage": help() })),
        _ => Err(help()),
    }
}

fn workflow_command(args: &[String], connection: &Connection) -> Result<Value, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(help());
    };
    let values = parse_options(&args[1..])?;
    match action {
        "snapshot" => {
            require_exact_keys(&values, &["project", "task", "worktree", "session"])?;
            require_capability(connection, protocol::WORKFLOW_SNAPSHOT)?;
            rpc(
                connection,
                protocol::WORKFLOW_SNAPSHOT,
                json!({
                    "binding": {
                        "projectId": required(&values, "project")?,
                        "taskId": required(&values, "task")?,
                        "worktreeId": required(&values, "worktree")?,
                        "sessionId": required(&values, "session")?
                    }
                }),
            )
        }
        "upsert" => {
            require_exact_keys(
                &values,
                &["project", "task", "worktree", "session", "revision", "file"],
            )?;
            let graph = read_graph(required(&values, "file")?)?;
            require_capability(connection, protocol::WORKFLOW_UPSERT)?;
            rpc(
                connection,
                protocol::WORKFLOW_UPSERT,
                json!({
                    "binding": binding(&values)?,
                    "graph": graph
                }),
            )
        }
        "advance" => {
            require_exact_keys(
                &values,
                &[
                    "project", "task", "worktree", "session", "revision", "graph", "edge",
                ],
            )?;
            require_capability(connection, protocol::WORKFLOW_ADVANCE)?;
            rpc(
                connection,
                protocol::WORKFLOW_ADVANCE,
                json!({
                    "binding": binding(&values)?,
                    "graphId": required(&values, "graph")?,
                    "edgeId": required(&values, "edge")?
                }),
            )
        }
        _ => Err(help()),
    }
}

fn binding(values: &HashMap<String, String>) -> Result<Value, String> {
    Ok(json!({
        "projectId": required(values, "project")?,
        "taskId": required(values, "task")?,
        "worktreeId": required(values, "worktree")?,
        "sessionId": required(values, "session")?,
        "expectedRevision": parse_revision(required(values, "revision")?)?
    }))
}

fn parse_revision(value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| "revision 必须是非负整数".to_string())
}

fn parse_options(args: &[String]) -> Result<HashMap<String, String>, String> {
    if !args.len().is_multiple_of(2) {
        return Err("参数必须使用 --名称 值 成对提供".into());
    }
    let mut values = HashMap::new();
    let (pairs, remainder) = args.as_chunks::<2>();
    debug_assert!(remainder.is_empty());
    for pair in pairs {
        let key = pair[0]
            .strip_prefix("--")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("未知参数：{}", pair[0]))?;
        if values.insert(key.to_string(), pair[1].clone()).is_some() {
            return Err(format!("参数 --{key} 重复"));
        }
    }
    Ok(values)
}

fn require_exact_keys(values: &HashMap<String, String>, expected: &[&str]) -> Result<(), String> {
    if values.len() != expected.len() || expected.iter().any(|key| !values.contains_key(*key)) {
        return Err(format!("需要且只能提供：{}", expected.join(", ")));
    }
    Ok(())
}

fn required<'a>(values: &'a HashMap<String, String>, key: &str) -> Result<&'a str, String> {
    values
        .get(key)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{key} 不能为空"))
}

fn read_graph(path: &str) -> Result<WorkflowGraph, String> {
    let path = Path::new(path);
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("无法读取图定义：{error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("图定义必须是普通 JSON 文件".into());
    }
    if metadata.len() > MAX_RPC_BYTES as u64 {
        return Err("图定义超过 RPC 上限".into());
    }
    let bytes = fs::read(path).map_err(|error| format!("无法读取图定义：{error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("图定义 JSON 无效：{error}"))
}

fn require_capability(connection: &Connection, method: &str) -> Result<(), String> {
    let capabilities = rpc(connection, "capabilities", Value::Null)?;
    let features = capabilities
        .get("value")
        .and_then(|value| value.get("features"))
        .and_then(Value::as_array)
        .ok_or_else(|| "daemon capabilities 响应格式无效".to_string())?;
    if !features.iter().any(|value| value.as_str() == Some(method)) {
        return Err(format!("daemon 未声明 capability：{method}"));
    }
    Ok(())
}

fn rpc(connection: &Connection, method: &str, params: Value) -> Result<Value, String> {
    let request = RpcRequest {
        jsonrpc: "2.0".into(),
        id: "agentterm-cli".into(),
        method: method.into(),
        params,
    };
    let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
    if body.len() > MAX_RPC_BYTES {
        return Err("RPC 请求超过上限".into());
    }
    verify_identity(connection)?;
    let mut stream = TcpStream::connect(&connection.address)
        .map_err(|error| format!("无法连接本地 agenttermd：{error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    write!(
        stream,
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        connection.token,
        body.len()
    )
    .map_err(|error| format!("无法发送 RPC 请求：{error}"))?;
    stream
        .write_all(&body)
        .map_err(|error| format!("无法发送 RPC 请求：{error}"))?;
    let mut response = Vec::new();
    stream
        .take((MAX_RPC_BYTES + 8192) as u64)
        .read_to_end(&mut response)
        .map_err(|error| format!("无法读取 RPC 响应：{error}"))?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "agenttermd 响应格式无效".to_string())?;
    let headers =
        std::str::from_utf8(&response[..split]).map_err(|_| "agenttermd 响应头无效".to_string())?;
    let content_length = headers
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .ok_or_else(|| "agenttermd 响应缺少有效 Content-Length".to_string())?;
    if content_length > MAX_RPC_BYTES {
        return Err("agenttermd RPC 响应超过上限".into());
    }
    if response.len() != split + 4 + content_length {
        return Err("agenttermd RPC 响应不完整".into());
    }
    let status = headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| "agenttermd 响应状态无效".to_string())?;
    if status == 401 {
        return Err("鉴权失败：当前本地 token 未被 agenttermd 接受".into());
    }
    if status != 200 {
        return Err(format!("agenttermd 请求失败：HTTP {status}"));
    }
    let payload: RpcResponse = serde_json::from_slice(&response[split + 4..])
        .map_err(|_| "agenttermd RPC 响应 JSON 无效".to_string())?;
    if let Some(error) = payload.error {
        return Err(format!("{}：{}", error.code, error.message));
    }
    payload
        .result
        .ok_or_else(|| "agenttermd RPC 响应缺少 result".to_string())
}

fn verify_identity(connection: &Connection) -> Result<(), String> {
    let mut stream = TcpStream::connect(&connection.address)
        .map_err(|error| format!("无法连接本地 agenttermd：{error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    stream
        .write_all(b"GET /identity HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .map_err(|error| format!("无法查询 daemon 身份：{error}"))?;
    let mut response = Vec::new();
    stream
        .take(8192)
        .read_to_end(&mut response)
        .map_err(|error| format!("无法读取 daemon 身份：{error}"))?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "daemon 身份响应格式无效".to_string())?;
    let headers =
        std::str::from_utf8(&response[..split]).map_err(|_| "daemon 身份响应头无效".to_string())?;
    if headers
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        != Some("200")
    {
        return Err("daemon 身份查询失败".into());
    }
    let payload: Value = serde_json::from_slice(&response[split + 4..])
        .map_err(|_| "daemon 身份响应 JSON 无效".to_string())?;
    if payload.get("daemonId").and_then(Value::as_str) != Some(connection.daemon_id.as_str()) {
        return Err("本地 endpoint 不属于当前配对 daemon，已拒绝发送 token".into());
    }
    Ok(())
}

fn help() -> String {
    "用法：agentterm status | capabilities | board snapshot | workflow snapshot --project <id> --task <id> --worktree <id> --session <id> | workflow upsert --project <id> --task <id> --worktree <id> --session <id> --revision <n> --file <json> | workflow advance --project <id> --task <id> --worktree <id> --session <id> --revision <n> --graph <id> --edge <id>".into()
}

#[cfg(test)]
mod tests {
    use super::{Connection, rpc, run_with_connection};
    use agentterm_core::model::Capabilities;
    use agentterm_core::protocol::{self, RpcResult};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn cli_rejects_a_token_that_does_not_match_the_daemon() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 4096];
            read_request(&mut stream, &mut buffer);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 26\r\nConnection: close\r\n\r\n{\"daemonId\":\"daemon-test\"}",
                )
                .unwrap();
            drop(stream);
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream, &mut buffer);
            stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        });
        let connection = Connection {
            address,
            token: "token-that-must-not-leak".into(),
            daemon_id: "daemon-test".into(),
        };
        let error = rpc(&connection, "ping", serde_json::Value::Null).unwrap_err();
        server.join().unwrap();
        assert!(error.contains("鉴权失败"));
        assert!(!error.contains("token-that-must-not-leak"));
    }

    #[test]
    fn cli_refuses_methods_missing_from_daemon_capabilities() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let body = serde_json::to_vec(&protocol::ok_response(
            "agentterm-cli".into(),
            RpcResult::Capabilities(Capabilities {
                protocol_version: 1,
                daemon_id: "daemon-test".into(),
                schema_version: 1,
                features: vec![],
                max_rpc_bytes: 1024,
                max_event_bytes: 1024,
                max_connections: 1,
            }),
        ))
        .unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 4096];
            read_request(&mut stream, &mut buffer);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 26\r\nConnection: close\r\n\r\n{\"daemonId\":\"daemon-test\"}",
                )
                .unwrap();
            drop(stream);
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream, &mut buffer);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        });
        let connection = Connection {
            address,
            token: "paired-token".into(),
            daemon_id: "daemon-test".into(),
        };
        let error =
            run_with_connection(&["board".into(), "snapshot".into()], &connection).unwrap_err();
        server.join().unwrap();
        assert!(error.contains("未声明 capability"));
        assert!(error.contains(protocol::BOARD_SNAPSHOT));
    }

    #[test]
    fn cli_rejects_an_endpoint_with_a_different_daemon_identity() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 4096];
            let count = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..count]);
            assert!(request.starts_with("GET /identity "));
            assert!(!request.contains("Authorization"));
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 27\r\nConnection: close\r\n\r\n{\"daemonId\":\"daemon-other\"}",
                )
                .unwrap();
        });
        let connection = Connection {
            address,
            token: "paired-token".into(),
            daemon_id: "daemon-test".into(),
        };
        let error = rpc(&connection, "ping", serde_json::Value::Null).unwrap_err();
        server.join().unwrap();
        assert!(error.contains("不属于当前配对 daemon"));
    }

    fn read_request(stream: &mut std::net::TcpStream, buffer: &mut [u8]) {
        let mut request = Vec::new();
        loop {
            let count = stream.read(buffer).unwrap();
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if let Some(index) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = std::str::from_utf8(&request[..index]).unwrap();
                let length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if request.len() >= index + 4 + length {
                    break;
                }
            }
        }
    }
}
