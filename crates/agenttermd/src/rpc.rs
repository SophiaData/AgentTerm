use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agentterm_core::limits::{MAX_APPROVALS, MAX_CONNECTIONS, MAX_SESSIONS};
use agentterm_core::model::{
    ApprovalRequest, ApprovalResponse, Capabilities, Host, SessionSnapshot, SessionState,
    TransportKind,
};
use agentterm_core::protocol::{self, RpcError, RpcRequest, RpcResponse, RpcResult};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct ControlState {
    pub sessions: Vec<SessionSnapshot>,
    pub approvals: HashMap<String, ApprovalRequest>,
    #[serde(default)]
    pub approval_responses: Vec<ApprovalResponse>,
    pub hosts: Vec<Host>,
    pub revision: u64,
    pub stopping: bool,
}

pub type SharedState = Arc<Mutex<ControlState>>;

pub fn new_state() -> SharedState {
    Arc::new(Mutex::new(ControlState::default()))
}

pub fn capabilities(daemon_id: String) -> Capabilities {
    Capabilities {
        protocol_version: 1,
        daemon_id,
        schema_version: 1,
        features: vec![
            "session/snapshot".to_string(),
            "acp/permissionRespond".to_string(),
            "host/list".to_string(),
            "transport/loopback".to_string(),
            "transport/lan".to_string(),
            "transport/tailscale".to_string(),
        ],
        max_rpc_bytes: agentterm_core::limits::MAX_RPC_BYTES,
        max_event_bytes: agentterm_core::limits::MAX_EVENT_BYTES,
        max_connections: MAX_CONNECTIONS,
    }
}

pub fn handle(request: RpcRequest, state: &SharedState, daemon_id: &str) -> RpcResponse {
    if request.jsonrpc != "2.0" || request.id.is_empty() || request.method.is_empty() {
        return protocol::error_response(
            request.id,
            protocol::error("INVALID_REQUEST", "JSON-RPC 请求格式无效", false),
        );
    }
    let result = match request.method.as_str() {
        "hello" | "capabilities" => {
            Ok(RpcResult::Capabilities(capabilities(daemon_id.to_string())))
        }
        "ping" => Ok(RpcResult::Empty),
        "session/list" | "session/snapshot" => state
            .lock()
            .map(|guard| RpcResult::Sessions(guard.sessions.clone()))
            .map_err(lock_error),
        "session/register" => register_session(&request.params, state),
        "host/list" => state
            .lock()
            .map(|guard| RpcResult::Hosts(guard.hosts.clone()))
            .map_err(lock_error),
        "host/connect" => connect_host(&request.params, state),
        "acp/permissionRespond" => respond_permission(&request.params, state),
        "acp/permissionSync" => sync_permission(&request.params, state),
        "acp/permissionClear" => clear_permission(&request.params, state),
        "acp/permissionList" => state
            .lock()
            .map(|guard| RpcResult::Approvals(guard.approvals.values().cloned().collect()))
            .map_err(lock_error),
        "acp/drainPermissionResponses" => drain_permission_responses(&request.params, state),
        "daemon/stop" => state
            .lock()
            .map(|mut guard| {
                guard.stopping = true;
                RpcResult::Empty
            })
            .map_err(lock_error),
        "host/register" => register_host(&request.params, state),
        _ => Err(protocol::error(
            "METHOD_NOT_FOUND",
            "控制面不支持该方法",
            false,
        )),
    };
    match result {
        Ok(value) => protocol::ok_response(request.id, value),
        Err(error) => protocol::error_response(request.id, error),
    }
}

fn lock_error(_: std::sync::PoisonError<std::sync::MutexGuard<'_, ControlState>>) -> RpcError {
    protocol::error("INTERNAL", "控制面状态不可用", true)
}

fn respond_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let (session_id, request_id, response) = protocol::parse_approval(params)?;
    let mut guard = state.lock().map_err(lock_error)?;
    let approval = guard
        .approvals
        .get(&request_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "审批请求不存在或已处理", false))?;
    if approval.session_id != session_id
        || (response.revision != 0 && response.revision != approval.revision)
    {
        return Err(protocol::error(
            "STALE_REVISION",
            "审批状态已变化，请重新读取",
            false,
        ));
    }
    if guard.approval_responses.len() >= MAX_APPROVALS {
        return Err(protocol::error(
            "LIMIT",
            "审批响应队列已满，请先让桌面端接收响应",
            true,
        ));
    }
    let response = ApprovalResponse {
        revision: guard.revision.saturating_add(1),
        session_id: Some(session_id.clone()),
        ..response
    };
    guard.revision = response.revision;
    guard.approvals.remove(&request_id);
    guard.approval_responses.push(response.clone());
    if let Some(session) = guard
        .sessions
        .iter_mut()
        .find(|session| session.id == session_id)
    {
        session.state = SessionState::Running;
        session.revision = response.revision;
    }
    Ok(RpcResult::Approval(response))
}

fn sync_permission(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let request_id = required(params, "requestId")?;
    let prompt = required(params, "prompt")?;
    let options = params
        .get("options")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| protocol::error("INVALID_PARAMS", "options is required", false))?
        .iter()
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|_| protocol::error("INVALID_PARAMS", "审批选项无效", false))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let approval = ApprovalRequest {
        request_id,
        session_id,
        prompt,
        options,
        revision: params
            .get("revision")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
    };
    crate::rpc::sync_approval(state, approval)?;
    Ok(RpcResult::Empty)
}

fn clear_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let mut guard = state.lock().map_err(lock_error)?;
    guard
        .approvals
        .retain(|_, approval| approval.session_id != session_id);
    guard
        .approval_responses
        .retain(|response| response.session_id.as_deref() != Some(session_id.as_str()));
    Ok(RpcResult::Empty)
}

fn drain_permission_responses(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let mut guard = state.lock().map_err(lock_error)?;
    let mut selected = Vec::new();
    let mut remaining = Vec::new();
    for response in std::mem::take(&mut guard.approval_responses) {
        if response.session_id.as_deref() == Some(session_id.as_str()) {
            selected.push(response);
        } else {
            remaining.push(response);
        }
    }
    guard.approval_responses = remaining;
    Ok(RpcResult::ApprovalResponses(selected))
}

fn register_host(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let name = required(params, "name")?;
    let address = required(params, "address")?;
    let transport = match params.get("transport").and_then(serde_json::Value::as_str) {
        Some("loopback") => TransportKind::Loopback,
        Some("lan") => TransportKind::Lan,
        Some("tailscale") => TransportKind::Tailscale,
        _ => {
            return Err(protocol::error(
                "INVALID_PARAMS",
                "transport 必须是 loopback、lan 或 tailscale",
                false,
            ));
        }
    };
    if matches!(transport, TransportKind::Lan | TransportKind::Tailscale)
        && !params
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    {
        return Err(protocol::error(
            "HOST_DISABLED",
            "LAN/Tailscale 直连必须由用户显式启用",
            false,
        ));
    }
    let pairing_token = params
        .get("pairingToken")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if pairing_token.is_none() && !matches!(transport, TransportKind::Loopback) {
        return Err(protocol::error(
            "INVALID_PARAMS",
            "远端 Host 必须提供配对 Token",
            false,
        ));
    }
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.hosts.len() >= MAX_SESSIONS {
        return Err(protocol::error("LIMIT", "Host 数量超过上限", false));
    }
    let host = Host {
        id,
        name,
        address,
        transport,
        enabled: true,
        pairing_token,
    };
    guard.hosts.retain(|item| item.id != host.id);
    guard.hosts.push(host);
    Ok(RpcResult::Hosts(guard.hosts.clone()))
}

fn connect_host(params: &serde_json::Value, state: &SharedState) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let host = state
        .lock()
        .map_err(lock_error)?
        .hosts
        .iter()
        .find(|host| host.id == id)
        .cloned()
        .ok_or_else(|| protocol::error("NOT_FOUND", "Host 未登记", false))?;
    if !host.enabled {
        return Err(protocol::error("HOST_DISABLED", "Host 未启用", false));
    }
    let token = host
        .pairing_token
        .ok_or_else(|| protocol::error("PAIRING_REQUIRED", "Host 需要重新配对", false))?;
    let address = host
        .address
        .parse::<std::net::SocketAddr>()
        .map_err(|_| protocol::error("INVALID_PARAMS", "Host 地址必须是 host:port", false))?;
    let mut stream =
        std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(3))
            .map_err(|_| protocol::error("HOST_UNREACHABLE", "无法连接远端 agenttermd", true))?;
    use std::io::Write;
    write!(
        stream,
        "GET /healthz HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        address, token
    )
    .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面连接失败", true))?;
    let mut response = String::new();
    use std::io::Read;
    stream
        .read_to_string(&mut response)
        .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面响应无效", true))?;
    if !response.starts_with("HTTP/1.1 200") {
        return Err(protocol::error(
            "HOST_AUTH_FAILED",
            "远端配对 Token 无效",
            false,
        ));
    }
    Ok(RpcResult::Empty)
}

fn register_session(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let tool_id = required(params, "toolId")?;
    let snapshot = SessionSnapshot {
        id,
        project_id: params
            .get("projectId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        tool_id,
        title: params
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        state: SessionState::Running,
        revision: 1,
    };
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.sessions.len() >= MAX_SESSIONS {
        return Err(protocol::error("LIMIT", "会话数量超过上限", false));
    }
    guard.sessions.retain(|session| session.id != snapshot.id);
    guard.sessions.push(snapshot);
    Ok(RpcResult::Sessions(guard.sessions.clone()))
}

fn required(params: &serde_json::Value, name: &str) -> Result<String, RpcError> {
    params
        .get(name)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| protocol::error("INVALID_PARAMS", format!("{name} is required"), false))
}

#[allow(dead_code)]
pub fn add_approval(state: &SharedState, approval: ApprovalRequest) -> Result<(), RpcError> {
    let mut guard = state.lock().map_err(lock_error)?;
    if guard.approvals.len() >= MAX_APPROVALS {
        return Err(protocol::error("LIMIT", "审批请求队列已满", true));
    }
    if !guard
        .sessions
        .iter()
        .any(|session| session.id == approval.session_id)
    {
        return Err(protocol::error("NOT_FOUND", "会话不存在", false));
    }
    guard
        .approvals
        .insert(approval.request_id.clone(), approval);
    Ok(())
}

pub fn sync_approval(state: &SharedState, approval: ApprovalRequest) -> Result<(), RpcError> {
    let mut guard = state.lock().map_err(lock_error)?;
    if !guard
        .sessions
        .iter()
        .any(|session| session.id == approval.session_id)
    {
        return Err(protocol::error("NOT_FOUND", "会话不存在", false));
    }
    if guard.approvals.len() >= MAX_APPROVALS && !guard.approvals.contains_key(&approval.request_id)
    {
        return Err(protocol::error("LIMIT", "审批请求队列已满", true));
    }
    guard
        .approvals
        .insert(approval.request_id.clone(), approval);
    Ok(())
}

pub fn stopping(state: &SharedState) -> bool {
    state.lock().map(|guard| guard.stopping).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::{add_approval, handle, new_state};
    use agentterm_core::model::{ApprovalOption, ApprovalRequest, SessionSnapshot, SessionState};
    use agentterm_core::protocol::RpcRequest;

    #[test]
    fn mobile_permission_response_updates_the_same_session_state() {
        let state = new_state();
        state.lock().unwrap().sessions.push(SessionSnapshot {
            id: "s1".into(),
            project_id: None,
            tool_id: "codex".into(),
            title: None,
            state: SessionState::WaitingApproval,
            revision: 3,
        });
        add_approval(
            &state,
            ApprovalRequest {
                request_id: "a1".into(),
                session_id: "s1".into(),
                prompt: "确认".into(),
                options: vec![ApprovalOption {
                    id: "allow".into(),
                    label: "允许".into(),
                }],
                revision: 3,
            },
        )
        .unwrap();
        let response = handle(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "r1".into(),
                method: "acp/permissionRespond".into(),
                params: serde_json::json!({ "sessionId": "s1", "requestId": "a1", "optionId": "allow", "expectedRevision": 3 }),
            },
            &state,
            "daemon-test",
        );
        assert!(response.error.is_none());
        assert!(state.lock().unwrap().approvals.is_empty());
        assert_eq!(
            state.lock().unwrap().approval_responses[0]
                .session_id
                .as_deref(),
            Some("s1")
        );
        assert_eq!(
            state.lock().unwrap().sessions[0].state,
            SessionState::Running
        );
    }

    #[test]
    fn lan_host_requires_an_explicit_user_switch() {
        let response = handle(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "r1".into(),
                method: "host/register".into(),
                params: serde_json::json!({ "id": "host-1", "name": "LAN", "address": "192.168.1.4:0", "transport": "lan" }),
            },
            &new_state(),
            "daemon-test",
        );
        assert_eq!(response.error.unwrap().code, "HOST_DISABLED");
    }

    #[test]
    fn closing_and_reopening_a_client_keeps_the_daemon_session_snapshot() {
        let state = new_state();
        let register = RpcRequest {
            jsonrpc: "2.0".into(),
            id: "register".into(),
            method: "session/register".into(),
            params: serde_json::json!({ "id": "s-reconnect", "toolId": "codex", "title": "持续会话" }),
        };
        assert!(handle(register, &state, "daemon-test").error.is_none());
        let reopened = handle(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: "list".into(),
                method: "session/list".into(),
                params: serde_json::Value::Null,
            },
            &state,
            "daemon-test",
        );
        let result = reopened.result.unwrap();
        let sessions = result.get("value").unwrap().as_array().unwrap();
        assert_eq!(
            sessions[0].get("id").and_then(serde_json::Value::as_str),
            Some("s-reconnect")
        );
    }
}
