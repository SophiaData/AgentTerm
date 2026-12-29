//! Session, host registration and permission-approval control-plane handlers.

use super::*;

pub(super) fn respond_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let mut guard = state.lock().map_err(lock_error)?;
    respond_permission_locked(params, &mut guard)
}

fn respond_permission_locked(
    params: &serde_json::Value,
    guard: &mut ControlState,
) -> Result<RpcResult, RpcError> {
    let (session_id, request_id, response) = protocol::parse_approval(params)?;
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
    if let Some(option) = &response.option_id
        && !approval
            .options
            .iter()
            .any(|candidate| &candidate.id == option)
    {
        return Err(protocol::error("INVALID_PARAMS", "审批选项不存在", false));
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

pub fn handle_mobile_request(
    request: RpcRequest,
    state: &SharedState,
    digest: [u8; 32],
) -> RpcResponse {
    let result = (|| {
        let mut guard = state.lock().map_err(lock_error)?;
        if guard.mobile_pairing.is_none_or(|(expected, expires)| {
            digest != expected || std::time::Instant::now() >= expires
        }) {
            return Err(protocol::error(
                "PAIRING_REQUIRED",
                "移动审批配对已失效",
                false,
            ));
        }
        if request.jsonrpc != "2.0" || request.id.is_empty() {
            return Err(protocol::error(
                "INVALID_REQUEST",
                "JSON-RPC 请求格式无效",
                false,
            ));
        }
        match request.method.as_str() {
            "mobile/status" => Ok(RpcResult::MobileStatus(
                agentterm_core::protocol::MobileStatus {
                    paired: true,
                    pending_approvals: guard.approvals.len(),
                    revision: guard.revision,
                },
            )),
            "acp/permissionList" => Ok(RpcResult::Approvals(
                guard.approvals.values().cloned().collect(),
            )),
            "acp/permissionRespond"
                if request
                    .params
                    .get("expectedRevision")
                    .and_then(serde_json::Value::as_u64)
                    .is_some_and(|revision| revision > 0) =>
            {
                respond_permission_locked(&request.params, &mut guard)
            }
            _ => Err(protocol::error(
                "FORBIDDEN",
                "移动审批请求超出授权范围",
                false,
            )),
        }
    })();
    match result {
        Ok(result) => protocol::ok_response(request.id, result),
        Err(error) => protocol::error_response(request.id, error),
    }
}

pub(super) fn sync_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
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

pub(super) fn clear_permission(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let session_id = required(params, "sessionId")?;
    let revision = params.get("revision").and_then(serde_json::Value::as_u64);
    let mut guard = state.lock().map_err(lock_error)?;
    if let Some(revision) = revision {
        if guard
            .approval_revisions
            .get(&session_id)
            .is_some_and(|previous| *previous > revision)
        {
            return Ok(RpcResult::Empty);
        }
        guard
            .approval_revisions
            .insert(session_id.clone(), revision);
    }
    guard
        .approvals
        .retain(|_, approval| approval.session_id != session_id);
    guard
        .approval_responses
        .retain(|response| response.session_id.as_deref() != Some(session_id.as_str()));
    Ok(RpcResult::Empty)
}

pub(super) fn drain_permission_responses(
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

pub(super) fn register_host(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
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
    let socket = address
        .parse::<std::net::SocketAddr>()
        .map_err(|_| protocol::error("INVALID_PARAMS", "Host 地址必须是 IP:port", false))?;
    if socket.port() == 0
        || (matches!(transport, TransportKind::Loopback) && !socket.ip().is_loopback())
    {
        return Err(protocol::error(
            "ENCRYPTED_TRANSPORT_REQUIRED",
            "loopback Host 必须使用本机回环地址",
            false,
        ));
    }
    let pairing_token = params
        .get("pairingToken")
        .and_then(serde_json::Value::as_str)
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 256
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        })
        .map(str::to_owned);
    if pairing_token.is_none() {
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

pub(super) fn connect_host(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    host_request(params, state, None)
}

pub(super) fn host_request(
    params: &serde_json::Value,
    state: &SharedState,
    operation: Option<&str>,
) -> Result<RpcResult, RpcError> {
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
    if address.port() == 0 {
        return Err(protocol::error("INVALID_PARAMS", "Host 端口无效", false));
    }
    let stream = std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_secs(3))
        .map_err(|_| protocol::error("HOST_UNREACHABLE", "无法连接远端 agenttermd", true))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(3))))
        .map_err(|_| protocol::error("HOST_UNREACHABLE", "无法设置连接时限", true))?;
    let mut response = String::new();
    if matches!(host.transport, TransportKind::Loopback) {
        if operation.is_some() {
            return Err(invalid_params("跨设备任务只允许使用已验证的 HTTPS Host"));
        }
        if !address.ip().is_loopback() {
            return Err(protocol::error(
                "ENCRYPTED_TRANSPORT_REQUIRED",
                "loopback Host 必须使用本机回环地址",
                false,
            ));
        }
        probe_loopback_host(stream, &address, &token, &mut response)?;
    } else {
        let payload = match operation {
            Some("remote/status") => Some(remote_payload("remote/status", serde_json::json!({}))),
            Some("remote/start") => {
                let run_id = required(params, "runId")?;
                Some(remote_payload(
                    "remote/start",
                    serde_json::json!({ "runId": run_id }),
                ))
            }
            Some(_) => return Err(invalid_params("未知的远程任务操作")),
            None => None,
        };
        remote_https(stream, &address, &host.name, &token, payload, &mut response)?;
    }
    if !response.starts_with("HTTP/1.1 200") {
        return Err(protocol::error(
            "HOST_AUTH_FAILED",
            "远端配对 Token 无效",
            false,
        ));
    }
    if operation.is_some() {
        let (_, body) = response.split_once("\r\n\r\n").ok_or_else(remote_unknown)?;
        let reply: RpcResponse = serde_json::from_str(body).map_err(|_| remote_unknown())?;
        if reply.id != "host-task" || reply.jsonrpc != "2.0" {
            return Err(remote_unknown());
        }
        if reply.error.is_some() {
            return Err(protocol::error(
                "HOST_DENIED",
                "请在运行机核实授权与任务状态",
                false,
            ));
        }
        let value = reply.result.ok_or_else(remote_unknown)?;
        let result: RpcResult = serde_json::from_value(value).map_err(|_| remote_unknown())?;
        let RpcResult::RemoteTask(Some(task)) = result else {
            return Err(remote_unknown());
        };
        if operation == Some("remote/start") && task.run_id != required(params, "runId")? {
            return Err(remote_unknown());
        }
        return Ok(RpcResult::RemoteTask(Some(task)));
    }
    Ok(RpcResult::Empty)
}

fn remote_payload(method: &str, params: serde_json::Value) -> String {
    serde_json::json!({
        "jsonrpc": "2.0", "id": "host-task", "method": method, "params": params
    })
    .to_string()
}

fn remote_unknown() -> RpcError {
    protocol::error("RECONCILE", "远程响应中断，请查询任务状态", false)
}

fn probe_loopback_host(
    mut stream: std::net::TcpStream,
    address: &std::net::SocketAddr,
    token: &str,
    response: &mut String,
) -> Result<(), RpcError> {
    use std::io::{Read, Write};
    write!(
        stream,
        "GET /healthz HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        address, token
    )
    .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面连接失败", true))?;
    stream
        .take(agentterm_core::limits::MAX_RPC_BYTES as u64)
        .read_to_string(response)
        .map_err(|_| protocol::error("HOST_UNREACHABLE", "远端控制面响应无效", true))?;
    Ok(())
}

fn remote_https(
    stream: std::net::TcpStream,
    address: &std::net::SocketAddr,
    server_name: &str,
    token: &str,
    payload: Option<String>,
    response: &mut String,
) -> Result<(), RpcError> {
    use std::io::{Read, Write};
    let ca_path = std::env::var_os("AGENTTERM_REMOTE_CA").ok_or_else(|| {
        protocol::error(
            "ENCRYPTED_TRANSPORT_REQUIRED",
            "LAN/Tailscale Host 需要配置 AGENTTERM_REMOTE_CA",
            false,
        )
    })?;
    let ca_file = std::fs::File::open(ca_path)
        .map_err(|_| protocol::error("ENCRYPTED_TRANSPORT_REQUIRED", "无法读取远程 CA", false))?;
    let certificates = rustls_pemfile::certs(&mut std::io::BufReader::new(ca_file))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| protocol::error("ENCRYPTED_TRANSPORT_REQUIRED", "远程 CA 格式无效", false))?;
    let mut roots = rustls::RootCertStore::empty();
    for certificate in certificates {
        roots
            .add(certificate)
            .map_err(|_| protocol::error("ENCRYPTED_TRANSPORT_REQUIRED", "远程 CA 无效", false))?;
    }
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(server_name.to_owned())
        .map_err(|_| protocol::error("INVALID_PARAMS", "Host 名称不是有效 TLS 主机名", false))?;
    let connection = rustls::ClientConnection::new(std::sync::Arc::new(config), name)
        .map_err(|_| protocol::error("HOST_AUTH_FAILED", "TLS 主机名校验失败", false))?;
    let mut tls = rustls::StreamOwned::new(connection, stream);
    let (route, body) = match payload {
        Some(body) => ("POST /rpc", body),
        None => ("GET /healthz", String::new()),
    };
    write!(
        tls,
        "{route} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .map_err(|_| remote_unknown())?;
    tls.take(agentterm_core::limits::MAX_RPC_BYTES as u64)
        .read_to_string(response)
        .map_err(|_| remote_unknown())?;
    Ok(())
}

pub(super) fn forget_host(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let mut guard = state.lock().map_err(lock_error)?;
    guard.hosts.retain(|host| host.id != id);
    Ok(RpcResult::Hosts(guard.hosts.clone()))
}

pub(super) fn create_mobile_pairing(state: &SharedState) -> Result<RpcResult, RpcError> {
    let value = crate::storage::random_token()
        .map_err(|_| protocol::error("PAIRING_FAILED", "无法建立移动审批配对", false))?;
    let digest: [u8; 32] = Sha256::digest(value.as_bytes()).into();
    state.lock().map_err(lock_error)?.mobile_pairing =
        Some((digest, std::time::Instant::now() + Duration::from_secs(900)));
    Ok(RpcResult::MobilePairing(value))
}

pub(super) fn revoke_mobile_pairing(state: &SharedState) -> Result<RpcResult, RpcError> {
    state.lock().map_err(lock_error)?.mobile_pairing = None;
    Ok(RpcResult::Empty)
}

pub(super) fn create_remote_pairing(state: &SharedState) -> Result<RpcResult, RpcError> {
    let value = crate::storage::random_token()
        .map_err(|_| protocol::error("PAIRING_FAILED", "无法建立远程 runtime 配对", false))?;
    let digest: [u8; 32] = Sha256::digest(value.as_bytes()).into();
    let mut guard = state.lock().map_err(lock_error)?;
    if !guard.remote_enabled {
        return Err(protocol::error(
            "HOST_DISABLED",
            "请先配置远程 HTTPS 监听",
            false,
        ));
    }
    guard.remote_pairing = Some(remote::Grant::new(digest));
    Ok(RpcResult::RemotePairing(value))
}

pub(super) fn revoke_remote_pairing(state: &SharedState) -> Result<RpcResult, RpcError> {
    state.lock().map_err(lock_error)?.remote_pairing = None;
    Ok(RpcResult::Empty)
}

pub(super) fn register_session(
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

/// Remove a live session snapshot after the desktop session has exited.
pub(super) fn unregister_session(
    params: &serde_json::Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let id = required(params, "id")?;
    let mut guard = state.lock().map_err(lock_error)?;
    guard.sessions.retain(|session| session.id != id);
    guard
        .approvals
        .retain(|_, approval| approval.session_id != id);
    guard.approval_revisions.remove(&id);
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
    if let Some(existing) = guard.approvals.get(&approval.request_id)
        && existing.session_id != approval.session_id
    {
        return Err(protocol::error(
            "CONFLICT",
            "审批请求 ID 已绑定其他会话",
            false,
        ));
    }
    if guard.approval_responses.iter().any(|response| {
        response.request_id == approval.request_id
            && response.session_id.as_deref() != Some(approval.session_id.as_str())
    }) {
        return Err(protocol::error(
            "CONFLICT",
            "审批请求 ID 已绑定其他会话",
            false,
        ));
    }
    if let Some(previous_revision) = guard.approval_revisions.get(&approval.session_id)
        && *previous_revision >= approval.revision
    {
        return Ok(());
    }
    let remaining_approvals = guard
        .approvals
        .iter()
        .filter(|(key, existing)| {
            *key != &approval.request_id && existing.session_id != approval.session_id
        })
        .count();
    if remaining_approvals >= MAX_APPROVALS {
        return Err(protocol::error("LIMIT", "审批请求队列已满", true));
    }
    let same_request_response_pending = guard.approval_responses.iter().any(|response| {
        response.session_id.as_deref() == Some(approval.session_id.as_str())
            && response.request_id == approval.request_id
    });
    guard.approvals.retain(|key, existing| {
        key == &approval.request_id || existing.session_id != approval.session_id
    });
    guard
        .approval_revisions
        .insert(approval.session_id.clone(), approval.revision);
    if !same_request_response_pending {
        guard
            .approvals
            .insert(approval.request_id.clone(), approval);
    }
    Ok(())
}

pub fn stopping(state: &SharedState) -> bool {
    state.lock().map(|guard| guard.stopping).unwrap_or(true)
}
