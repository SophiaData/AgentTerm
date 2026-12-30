use super::state::permission_cancelled;
use super::*;

pub(crate) struct ApplyOutcome {
    pub emitted_snapshot: Option<AcpSnapshot>,
    pub outgoing: Vec<Value>,
    pub bound_cli_session: Option<String>,
    pub permission_observation: Option<AcpPermissionObservation>,
}

pub(crate) fn apply_server_message(state: &mut AcpState, value: &Value) -> ApplyOutcome {
    let mut outgoing = Vec::new();
    let mut bound_cli_session = None;
    let mut permission_observation = None;
    let initial_version = state.snapshot.version;

    let method = value.get("method").and_then(Value::as_str);
    let has_id = value.get("id").is_some() && !value["id"].is_null();

    match (method, has_id) {
        (None, true) => {
            let id_num = value["id"].as_u64();
            let err_msg = extract_rpc_error(value);
            if id_num == Some(1) {
                if let Some(err) = err_msg {
                    state.snapshot.phase = AcpPhase::Error;
                    state.snapshot.error = Some(format!("ACP 握手失败：{err}"));
                    state.bump();
                } else {
                    let req_id = state.next_request_id;
                    state.next_request_id = state.next_request_id.saturating_add(1);
                    state.setup_request_id = Some(req_id);
                    outgoing.push(build_session_open_request(
                        req_id,
                        &state.project_path,
                        state.resume_id.as_deref(),
                        &state.mcp_servers,
                    ));
                }
            } else if id_num.is_some() && id_num == state.setup_request_id {
                if let Some(err) = err_msg {
                    if !state.retried_without_mcp && !state.mcp_servers.is_empty() {
                        state.retried_without_mcp = true;
                        let req_id = state.next_request_id;
                        state.next_request_id = state.next_request_id.saturating_add(1);
                        state.setup_request_id = Some(req_id);
                        state.push_message(
                            "system",
                            format!("未能挂载定时任务 MCP，已降级为普通 ACP 会话（{err}）"),
                        );
                        outgoing.push(build_session_open_request(
                            req_id,
                            &state.project_path,
                            state.resume_id.as_deref(),
                            &[],
                        ));
                    } else {
                        state.snapshot.phase = AcpPhase::Error;
                        state.snapshot.error = Some(format!("无法创建或恢复 ACP 会话：{err}"));
                        state.bump();
                    }
                } else {
                    let returned_id = value
                        .get("result")
                        .and_then(|res| res.get("sessionId"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| state.resume_id.clone());
                    if let Some(cli_id) = returned_id
                        && is_valid_cli_session_id(&state.tool_id, &cli_id)
                    {
                        state.snapshot.cli_session_id = Some(cli_id.clone());
                        bound_cli_session = Some(cli_id);
                    }
                    if let Some(options) = parse_config_options(
                        value.get("result").and_then(|res| res.get("configOptions")),
                    ) {
                        state.snapshot.config_options = options;
                    }
                    state.snapshot.phase = AcpPhase::Ready;
                    state.snapshot.error = None;
                    state.bump();
                }
            } else if id_num.is_some() && id_num == state.active_prompt_id {
                outgoing.extend(state.clear_permissions());
                state.snapshot.busy = false;
                state.active_prompt_id = None;
                state.snapshot.active_turn_id = None;
                state.snapshot.cancel_requested_at_ms = None;
                state.active_stream = None;
                if let Some(err) = err_msg {
                    state.snapshot.error = Some(err.clone());
                    state.push_message("system", format!("请求失败：{err}"));
                }
                state.bump();
            } else if let Some(req_id) = id_num
                && state.pending_config_requests.remove(&req_id)
            {
                if let Some(err) = err_msg {
                    state.snapshot.error = Some(format!("切换配置失败：{err}"));
                } else {
                    if let Some(options) = parse_config_options(
                        value.get("result").and_then(|res| res.get("configOptions")),
                    ) {
                        state.snapshot.config_options = options;
                    }
                    state.snapshot.error = None;
                }
                state.bump();
            }
        }
        (Some("session/update"), false) => {
            if let Some(update) = value.get("params").and_then(|p| p.get("update")) {
                apply_session_update(state, update);
            }
        }
        (Some("session/request_permission"), true) => {
            let raw_id = value["id"].clone();
            let params = value.get("params").unwrap_or(&Value::Null);
            if let Some(session_id) = params.get("sessionId") {
                let matches_bound_session = session_id.as_str().is_some_and(|session_id| {
                    !session_id.trim().is_empty()
                        && state.snapshot.cli_session_id.as_deref() == Some(session_id)
                });
                if !matches_bound_session {
                    outgoing.push(json!({
                        "jsonrpc": "2.0",
                        "id": raw_id,
                        "error": {
                            "code": -32602,
                            "message": "ACP permission request sessionId does not match the bound CLI session"
                        }
                    }));
                    return ApplyOutcome {
                        emitted_snapshot: None,
                        outgoing,
                        bound_cli_session,
                        permission_observation: None,
                    };
                }
            }
            let title = params
                .get("title")
                .and_then(Value::as_str)
                .or_else(|| {
                    params
                        .get("toolCall")
                        .and_then(|tc| tc.get("title"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("需要确认工具操作权限")
                .to_string();
            let description = params
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string);
            let tool_call_id = params
                .get("toolCall")
                .and_then(|tc| tc.get("toolCallId"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let options = params
                .get("options")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            let option_id = item
                                .get("optionId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let name = match item.get("name").and_then(Value::as_str) {
                                Some(name) => name.to_string(),
                                None if option_id.is_empty() => "未命名权限选项".to_string(),
                                None => option_id.clone(),
                            };
                            let kind = item.get("kind").and_then(Value::as_str).map(str::to_string);
                            AcpPermissionOption {
                                option_id,
                                name,
                                kind,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let duplicate_raw_id = state
                .pending_permission_raw_id
                .as_ref()
                .is_some_and(|(_, queued_raw_id)| queued_raw_id == &raw_id)
                || state
                    .queued_permissions
                    .iter()
                    .any(|(_, queued_raw_id, _)| queued_raw_id == &raw_id);
            if duplicate_raw_id {
                outgoing.push(permission_cancelled(raw_id));
            } else {
                match new_uuid_v4() {
                    Ok(request_id) => {
                        let request = AcpPermissionRequest {
                            request_id,
                            title,
                            description,
                            tool_call_id,
                            options,
                        };
                        let generation = if state.pending_permission_raw_id.is_none()
                            || state.queued_permissions.len() + 1 < MAX_PENDING_PERMISSIONS
                        {
                            state.allocate_permission_generation()
                        } else {
                            None
                        };
                        if let Some(generation) = generation {
                            let observation = AcpPermissionObservation::from_request(
                                &state.project_path,
                                state.snapshot.cli_session_id.clone(),
                                generation,
                                &request,
                            );
                            permission_observation = Some(observation);
                            if state.pending_permission_raw_id.is_none() {
                                state.permission_generation = generation;
                                state.pending_permission_raw_id =
                                    Some((request.request_id.clone(), raw_id));
                                state.snapshot.pending_permission = Some(request);
                            } else {
                                state
                                    .queued_permissions
                                    .push_back((request, raw_id, generation));
                            }
                        } else {
                            outgoing.push(permission_cancelled(raw_id));
                        }
                    }
                    Err(_) => outgoing.push(permission_cancelled(raw_id)),
                }
            }
            state.bump();
        }
        (Some(_), true) => {
            outgoing.push(json!({
                "jsonrpc": "2.0",
                "id": value["id"].clone(),
                "error": {
                    "code": -32601,
                    "message": "Method not supported by AgentTerm ACP client"
                }
            }));
        }
        _ => {}
    }

    let emitted_snapshot =
        (state.snapshot.version != initial_version).then(|| state.snapshot.clone());
    ApplyOutcome {
        emitted_snapshot,
        outgoing,
        bound_cli_session,
        permission_observation,
    }
}

fn build_session_open_request(
    req_id: u64,
    cwd: &str,
    resume_id: Option<&str>,
    mcp_servers: &[Value],
) -> Value {
    if let Some(session_id) = resume_id {
        json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "session/resume",
            "params": {
                "sessionId": session_id,
                "cwd": cwd,
                "mcpServers": mcp_servers,
            }
        })
    } else {
        json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "session/new",
            "params": {
                "cwd": cwd,
                "mcpServers": mcp_servers,
            }
        })
    }
}

fn apply_session_update(state: &mut AcpState, update: &Value) {
    match update.get("sessionUpdate").and_then(Value::as_str) {
        Some("agent_message_chunk") => {
            let message_id = update.get("messageId").and_then(Value::as_str);
            if let Some(text) = extract_content_text(update.get("content")) {
                state.append_streaming_message("assistant", message_id, &text);
            }
        }
        Some("agent_thought_chunk") => {
            let message_id = update.get("messageId").and_then(Value::as_str);
            if let Some(text) = extract_content_text(update.get("content")) {
                state.append_streaming_message("thought", message_id, &text);
            }
        }
        Some("user_message_chunk") => {
            let message_id = update.get("messageId").and_then(Value::as_str);
            if let Some(text) = extract_content_text(update.get("content")) {
                state.append_streaming_message("user", message_id, &text);
            }
        }
        Some("tool_call") => {
            let Some(id) = update.get("toolCallId").and_then(Value::as_str) else {
                return;
            };
            let title = update
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("工具调用")
                .to_string();
            let name = update
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string);
            let kind = update
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_string);
            let status = update
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("pending")
                .to_string();
            let input = format_json_field(update.get("rawInput"));
            let detail = extract_tool_output(update);
            state.upsert_tool_call(AcpToolCall {
                id: id.to_string(),
                title,
                name,
                kind,
                status,
                input,
                detail,
            });
        }
        Some("tool_call_update") => {
            let Some(id) = update.get("toolCallId").and_then(Value::as_str) else {
                return;
            };
            let title = update
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string);
            let status = update
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_string);
            let input = format_json_field(update.get("rawInput"));
            let detail = extract_tool_output(update);
            state.update_tool_call(id, title, status, input, detail);
        }
        Some("usage_update") => {
            if let (Some(used), Some(size)) = (
                update.get("used").and_then(Value::as_u64),
                update.get("size").and_then(Value::as_u64),
            ) {
                state.snapshot.usage = Some(AcpUsage { used, size });
                state.bump();
            }
        }
        Some("available_commands_update") => {
            if let Some(items) = update.get("availableCommands").and_then(Value::as_array) {
                state.snapshot.available_commands = items
                    .iter()
                    .filter_map(|item| {
                        let name = item.get("name").and_then(Value::as_str)?.trim();
                        if name.is_empty() {
                            return None;
                        }
                        let description = item
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let input_hint = item
                            .get("input")
                            .and_then(|input| input.get("hint"))
                            .or_else(|| item.get("hint"))
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        Some(AcpCommandSpec {
                            name: name.to_string(),
                            description,
                            input_hint,
                        })
                    })
                    .collect();
                state.bump();
            }
        }
        Some("config_option_update") => {
            if let Some(options) = parse_config_options(update.get("configOptions")) {
                state.snapshot.config_options = options;
                state.bump();
            }
        }
        _ => {}
    }
}

fn parse_config_options(raw: Option<&Value>) -> Option<Vec<AcpConfigOption>> {
    let items = raw?.as_array()?;
    let mut parsed = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(current_value) = item.get("currentValue").and_then(Value::as_str) else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        let category = item
            .get("category")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut choices = Vec::new();
        if let Some(options) = item.get("options").and_then(Value::as_array) {
            for entry in options {
                if let Some(group_items) = entry.get("options").and_then(Value::as_array) {
                    let group_label = entry
                        .get("name")
                        .or_else(|| entry.get("group"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    for sub in group_items {
                        if let Some(choice) = parse_config_choice(sub, group_label.as_deref()) {
                            choices.push(choice);
                        }
                    }
                } else if let Some(choice) = parse_config_choice(entry, None) {
                    choices.push(choice);
                }
            }
        }
        parsed.push(AcpConfigOption {
            id: id.to_string(),
            name,
            category,
            current_value: current_value.to_string(),
            choices,
        });
    }
    Some(parsed)
}

fn parse_config_choice(value: &Value, group: Option<&str>) -> Option<AcpConfigChoice> {
    let val = value.get("value").and_then(Value::as_str)?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(val)
        .to_string();
    let description = value
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(AcpConfigChoice {
        value: val.to_string(),
        name,
        group: group.map(str::to_string),
        description,
    })
}

fn extract_content_text(content: Option<&Value>) -> Option<String> {
    let content = content?;
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Object(map) => map.get("text").and_then(Value::as_str).map(str::to_string),
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    out.push_str(text);
                } else if let Some(inner) = item
                    .get("content")
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str)
                {
                    out.push_str(inner);
                }
            }
            (!out.is_empty()).then_some(out)
        }
        _ => None,
    }
}

fn format_json_field(raw: Option<&Value>) -> Option<String> {
    let value = raw?;
    if value.is_null() {
        return None;
    }
    let formatted = match value {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    if formatted.trim().is_empty() || formatted.trim() == "{}" {
        None
    } else {
        Some(trim_chars(&formatted, MAX_TOOL_DETAIL_CHARS))
    }
}

fn extract_tool_output(update: &Value) -> Option<String> {
    if let Some(text) = extract_content_text(update.get("content")) {
        return Some(trim_chars(&text, MAX_TOOL_DETAIL_CHARS));
    }
    format_json_field(update.get("rawOutput"))
}

fn extract_rpc_error(value: &Value) -> Option<String> {
    let err = value.get("error")?;
    if err.is_null() {
        return None;
    }
    let details = err
        .get("data")
        .and_then(|data| {
            data.get("details")
                .or_else(|| data.get("message"))
                .and_then(Value::as_str)
        })
        .filter(|text| !text.trim().is_empty());
    let message = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("未知 ACP 错误");
    Some(match details {
        Some(detail) if detail != message => format!("{message}: {detail}"),
        _ => message.to_string(),
    })
}

pub(super) fn trim_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(super) fn trim_chars_tail(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let skip = count.saturating_sub(max_chars);
    text.chars().skip(skip).collect()
}

fn is_valid_canonical_base64(data: &str) -> bool {
    if data.is_empty() || data.len() > MAX_IMAGE_BASE64_BYTES || !data.len().is_multiple_of(4) {
        return false;
    }
    let bytes = data.as_bytes();
    let mut padding_seen = false;
    let mut padding_count = 0usize;
    for &byte in bytes {
        if byte == b'=' {
            padding_seen = true;
            padding_count += 1;
            if padding_count > 2 {
                return false;
            }
        } else if padding_seen || !(byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/') {
            return false;
        }
    }
    true
}

pub(super) fn validate_acp_images(images: &[AcpImageInput]) -> Result<Vec<Value>, String> {
    if images.len() > MAX_PROMPT_IMAGES {
        return Err(format!("单次最多附带 {MAX_PROMPT_IMAGES} 张图片"));
    }
    let mut blocks = Vec::with_capacity(images.len());
    for img in images {
        let mime = img.mime_type.trim();
        if !matches!(
            mime,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) {
            return Err("仅支持 PNG、JPEG、WebP 或 GIF 图片".to_string());
        }
        if !is_valid_canonical_base64(&img.data) {
            return Err("图片编码格式无效或体积超出限制".to_string());
        }
        blocks.push(json!({
            "type": "image",
            "mimeType": mime,
            "data": img.data,
        }));
    }
    Ok(blocks)
}

pub(super) fn format_user_prompt_display(text: &str, images: &[AcpImageInput]) -> String {
    if images.is_empty() {
        return text.to_string();
    }
    let tags: Vec<String> = images
        .iter()
        .enumerate()
        .map(|(index, img)| {
            let label = img
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("图片 {}", index + 1));
            format!("[图片: {label}]")
        })
        .collect();
    if text.is_empty() {
        tags.join(" ")
    } else {
        format!("{}\n{}", tags.join(" "), text)
    }
}
