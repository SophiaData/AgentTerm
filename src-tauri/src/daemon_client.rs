use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

const START_WAIT_ATTEMPTS: usize = 40;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatus {
    pub connected: bool,
    pub address: String,
    pub daemon_id: Option<String>,
    pub error: Option<String>,
}

fn runtime_root() -> Result<PathBuf, String> {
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
        let candidate = current.with_file_name(if cfg!(windows) {
            "agenttermd.exe"
        } else {
            "agenttermd"
        });
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    "agenttermd".to_string()
}

fn http_json<T: DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<T, String> {
    let mut stream =
        TcpStream::connect(address()?).map_err(|error| format!("无法连接 agenttermd：{error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|error| error.to_string())?;
    let bytes = body
        .map(|value| serde_json::to_vec(value).map_err(|error| error.to_string()))
        .transpose()?
        .unwrap_or_default();
    if bytes.len() > agentterm_core::limits::MAX_RPC_BYTES {
        return Err("daemon RPC 请求超过上限".to_string());
    }
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", token()?, bytes.len()).map_err(|error| error.to_string())?;
    stream
        .write_all(&bytes)
        .map_err(|error| error.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| error.to_string())?;
    let (_, body) = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| response.split_at(index + 4))
        .ok_or("daemon 响应不完整")?;
    serde_json::from_slice(body).map_err(|error| format!("daemon 响应无效：{error}"))
}

fn health() -> Result<DaemonStatus, String> {
    let address = address()?;
    let result: Value = http_json("GET", "/healthz", None)?;
    Ok(DaemonStatus {
        connected: result.get("status").and_then(Value::as_str) == Some("ok"),
        address,
        daemon_id: result
            .get("daemonId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        error: None,
    })
}

pub fn ensure_running() -> Result<DaemonStatus, String> {
    if let Ok(status) = health() {
        return Ok(status);
    }
    Command::new(daemon_binary())
        .arg("--port")
        .arg("0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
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
    let mut stream =
        TcpStream::connect(address()?).map_err(|error| format!("无法连接 agenttermd：{error}"))?;
    let body = serde_json::to_vec(&serde_json::json!({ "jsonrpc": "2.0", "id": "desktop-stop", "method": "daemon/stop", "params": null })).map_err(|error| error.to_string())?;
    write!(stream, "POST /rpc HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", token()?, body.len()).map_err(|error| error.to_string())?;
    stream.write_all(&body).map_err(|error| error.to_string())?;
    let _ = stream.shutdown(Shutdown::Both);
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
    match rpc(method.to_string(), params.clone()) {
        Ok(result) => Ok(result),
        Err(error) => {
            let status = ensure_running()
                .map_err(|start_error| format!("{error}；自动拉起 daemon 失败：{start_error}"))?;
            if !status.connected {
                return Err(format!("{error}；daemon 启动后未就绪"));
            }
            rpc(method.to_string(), params)
                .map_err(|retry_error| format!("{error}；daemon 就绪后重试失败：{retry_error}"))
        }
    }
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

pub fn clear_permissions(session_id: &str) -> Result<(), String> {
    let _ = rpc(
        "acp/permissionClear".to_string(),
        serde_json::json!({ "sessionId": session_id }),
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

#[tauri::command]
pub fn daemon_status() -> DaemonStatus {
    match health() {
        Ok(status) => status,
        Err(error) => DaemonStatus {
            connected: false,
            address: "127.0.0.1:0".to_string(),
            daemon_id: None,
            error: Some(error),
        },
    }
}
#[tauri::command]
pub fn daemon_start() -> Result<DaemonStatus, String> {
    ensure_running()
}
#[tauri::command]
pub fn daemon_stop() -> Result<(), String> {
    stop()
}
#[tauri::command]
pub fn daemon_rpc(method: String, params: Value) -> Result<Value, String> {
    rpc(method, params)
}

#[tauri::command]
pub fn daemon_pairing_link() -> Result<String, String> {
    let endpoint = address()?;
    let token = token()?;
    let encoded = token
        .bytes()
        .map(|byte| format!("%{byte:02X}"))
        .collect::<String>();
    Ok(format!(
        "?mobile=1#endpoint=http://{endpoint}&token={encoded}"
    ))
}

#[cfg(test)]
mod tests {
    use super::daemon_binary;

    #[test]
    fn daemon_binary_can_be_overridden_without_logging_credentials() {
        unsafe {
            std::env::set_var("AGENTTERM_DAEMON_BIN", "agenttermd-test");
        }
        assert_eq!(daemon_binary(), "agenttermd-test");
        unsafe {
            std::env::remove_var("AGENTTERM_DAEMON_BIN");
        }
    }
}
