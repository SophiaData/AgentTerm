use super::protocol::{trim_chars, trim_chars_tail};
use super::*;

pub(crate) struct AcpState {
    pub(super) tool_id: String,
    pub(super) project_path: String,
    pub(super) resume_id: Option<String>,
    pub(super) mcp_servers: Vec<Value>,
    pub(super) retried_without_mcp: bool,
    pub(super) next_request_id: u64,
    pub(super) active_prompt_id: Option<u64>,
    pub(super) setup_request_id: Option<u64>,
    pub(super) pending_config_requests: HashSet<u64>,
    pub(super) active_stream: Option<(String, Option<String>)>,
    pub(super) pending_permission_raw_id: Option<(String, Value)>,
    pub(super) queued_permissions: VecDeque<(AcpPermissionRequest, Value)>,
    next_message_seq: u64,
    active_stream_chars: usize,
    pub(super) total_output_bytes: u64,
    pub(super) snapshot: AcpSnapshot,
}

impl AcpState {
    pub(super) fn new(
        tool_id: &str,
        project_path: &str,
        resume_id: Option<String>,
        bridge: Option<&SessionBridge>,
    ) -> Self {
        let clean_project_path = strip_windows_verbatim(Path::new(project_path))
            .display()
            .to_string();
        let mcp_servers = bridge
            .map(|entry| {
                vec![json!({
                    "type": "http",
                    "name": crate::schedule_mcp::TOOL_NAME,
                    "url": entry.endpoint(),
                    "headers": [{
                        "name": "Authorization",
                        "value": format!("Bearer {}", entry.token()),
                    }]
                })]
            })
            .unwrap_or_default();
        Self {
            tool_id: tool_id.to_string(),
            project_path: clean_project_path,
            resume_id: resume_id.clone(),
            mcp_servers,
            retried_without_mcp: false,
            next_request_id: 2,
            active_prompt_id: None,
            setup_request_id: None,
            pending_config_requests: HashSet::new(),
            active_stream: None,
            pending_permission_raw_id: None,
            queued_permissions: VecDeque::new(),
            next_message_seq: 0,
            active_stream_chars: 0,
            total_output_bytes: 0,
            snapshot: AcpSnapshot {
                phase: AcpPhase::Connecting,
                busy: false,
                active_turn_id: None,
                cancel_requested_at_ms: None,
                cli_session_id: resume_id,
                error: None,
                exit_reason: None,
                messages: Vec::new(),
                tool_calls: Vec::new(),
                timeline: Vec::new(),
                usage: None,
                available_commands: Vec::new(),
                config_options: Vec::new(),
                pending_permission: None,
                version: 1,
            },
        }
    }

    pub(super) fn bump(&mut self) {
        self.snapshot.version = self.snapshot.version.saturating_add(1);
    }

    fn record_timeline(&mut self, kind: &str, id: &str) {
        self.snapshot.timeline.push(AcpTimelineEntry {
            kind: kind.to_string(),
            id: id.to_string(),
        });
    }

    fn remove_timeline(&mut self, kind: &str, id: &str) {
        self.snapshot
            .timeline
            .retain(|entry| !(entry.kind == kind && entry.id == id));
    }

    fn evict_oldest_message_if_full(&mut self) {
        if self.snapshot.messages.len() >= MAX_MESSAGES {
            let removed = self.snapshot.messages.remove(0);
            self.remove_timeline("message", &removed.id);
        }
    }

    pub(super) fn push_message(&mut self, role: &str, text: String) {
        if text.is_empty() {
            return;
        }
        self.next_message_seq = self.next_message_seq.saturating_add(1);
        self.total_output_bytes = self.total_output_bytes.saturating_add(text.len() as u64);
        let id = format!("msg-{}", self.next_message_seq);
        let msg = AcpMessage {
            id: id.clone(),
            role: role.to_string(),
            text: trim_chars(&text, MAX_MESSAGE_CHARS),
        };
        self.evict_oldest_message_if_full();
        self.snapshot.messages.push(msg);
        self.record_timeline("message", &id);
        self.active_stream = None;
        self.active_stream_chars = 0;
        self.bump();
    }

    pub(super) fn append_streaming_message(
        &mut self,
        role: &str,
        message_key: Option<&str>,
        chunk: &str,
    ) {
        if chunk.is_empty() {
            return;
        }
        self.total_output_bytes = self.total_output_bytes.saturating_add(chunk.len() as u64);
        let key_owned = message_key.map(str::to_string);
        let same_stream = self
            .active_stream
            .as_ref()
            .is_some_and(|(active_role, active_key)| {
                active_role == role && (key_owned.is_none() || *active_key == key_owned)
            });
        let can_append = same_stream
            && matches!(self.snapshot.messages.last(), Some(last) if last.role == role)
            && matches!(self.snapshot.timeline.last(), Some(last) if last.kind == "message");
        if !can_append && chunk.trim().is_empty() {
            return;
        }
        if can_append && let Some(last) = self.snapshot.messages.last_mut() {
            last.text.push_str(chunk);
            let appended = chunk.chars().count();
            self.active_stream_chars = self.active_stream_chars.saturating_add(appended);
            if self.active_stream_chars > MAX_MESSAGE_CHARS {
                last.text = trim_chars_tail(&last.text, MAX_MESSAGE_CHARS);
                self.active_stream_chars = last.text.chars().count();
            }
        } else {
            self.next_message_seq = self.next_message_seq.saturating_add(1);
            let id = format!("msg-{}", self.next_message_seq);
            self.evict_oldest_message_if_full();
            let trimmed = trim_chars_tail(chunk, MAX_MESSAGE_CHARS);
            self.active_stream_chars = trimmed.chars().count();
            self.snapshot.messages.push(AcpMessage {
                id: id.clone(),
                role: role.to_string(),
                text: trimmed,
            });
            self.record_timeline("message", &id);
            self.active_stream = Some((role.to_string(), key_owned));
        }
        self.bump();
    }

    pub(super) fn upsert_tool_call(&mut self, call: AcpToolCall) {
        if let Some(existing) = self
            .snapshot
            .tool_calls
            .iter_mut()
            .find(|item| item.id == call.id)
        {
            if !call.title.is_empty() {
                existing.title = call.title;
            }
            if call.name.is_some() {
                existing.name = call.name;
            }
            if call.kind.is_some() {
                existing.kind = call.kind;
            }
            if !call.status.is_empty() {
                existing.status = call.status;
            }
            if call.input.is_some() {
                existing.input = call.input;
            }
            if call.detail.is_some() {
                existing.detail = call.detail;
            }
        } else {
            if self.snapshot.tool_calls.len() >= MAX_TOOL_CALLS {
                let removed = self.snapshot.tool_calls.remove(0);
                self.remove_timeline("tool", &removed.id);
            }
            let id = call.id.clone();
            self.snapshot.tool_calls.push(call);
            self.record_timeline("tool", &id);
            self.active_stream = None;
            self.active_stream_chars = 0;
        }
        self.bump();
    }

    pub(super) fn update_tool_call(
        &mut self,
        id: &str,
        title: Option<String>,
        status: Option<String>,
        input: Option<String>,
        detail: Option<String>,
    ) {
        if let Some(existing) = self
            .snapshot
            .tool_calls
            .iter_mut()
            .find(|item| item.id == id)
        {
            if let Some(title) = title.filter(|value| !value.is_empty()) {
                existing.title = title;
            }
            if let Some(status) = status.filter(|value| !value.is_empty()) {
                existing.status = status;
            }
            if input.is_some() {
                existing.input = input;
            }
            if detail.is_some() {
                existing.detail = detail;
            }
            self.bump();
        } else {
            self.upsert_tool_call(AcpToolCall {
                id: id.to_string(),
                title: title.unwrap_or_else(|| "工具调用".to_string()),
                name: None,
                kind: None,
                status: status.unwrap_or_else(|| "in_progress".to_string()),
                input,
                detail,
            });
        }
    }

    pub(super) fn cancel_turn(&mut self, writer: &AcpWriter, turn_id: u64) -> Result<(), String> {
        if self.snapshot.phase != AcpPhase::Ready
            || !self.snapshot.busy
            || self.active_prompt_id != Some(turn_id)
        {
            return Err("当前轮次已变化，请核对会话状态".to_string());
        }
        if self.snapshot.cancel_requested_at_ms.is_some() {
            return Ok(());
        }
        let cli_id = self
            .snapshot
            .cli_session_id
            .as_ref()
            .ok_or_else(|| "ACP 会话尚未就绪".to_string())?;
        // Queue under the turn lock: the next prompt cannot overtake this cancel.
        // Success means queued, not delivered or stopped. Queue rejection is retryable.
        writer.send_json(&json!({
            "jsonrpc": "2.0", "method": "session/cancel",
            "params": {"sessionId": cli_id}
        }))?;
        self.snapshot.cancel_requested_at_ms = Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(u64::MAX as u128) as u64,
        );
        self.bump();
        Ok(())
    }

    pub(super) fn respond_permission(
        &mut self,
        writer: &AcpWriter,
        request_id: &str,
        option_id: Option<&str>,
    ) -> Result<(), String> {
        if self.snapshot.cancel_requested_at_ms.is_some() {
            return Err("正在等待本轮停止，不能再处理权限确认".to_string());
        }
        let Some((expected_id, raw_id)) = self.pending_permission_raw_id.as_ref() else {
            return Err("当前没有待处理的权限确认".to_string());
        };
        if expected_id != request_id {
            return Err("权限请求已过期或编号不匹配".to_string());
        }
        if let Some(chosen) = option_id
            && !self
                .snapshot
                .pending_permission
                .as_ref()
                .is_some_and(|request| {
                    request
                        .options
                        .iter()
                        .any(|option| option.option_id == chosen)
                })
        {
            return Err("权限选项无效，请重新核对请求".to_string());
        }
        let outcome = match option_id {
            Some(chosen) => json!({ "outcome": "selected", "optionId": chosen }),
            None => json!({ "outcome": "cancelled" }),
        };
        // Keep the request available on queue rejection; the user can retry.
        writer.send_json(&json!({
            "jsonrpc": "2.0", "id": raw_id,
            "result": { "outcome": outcome }
        }))?;
        if let Some((next, raw_id)) = self.queued_permissions.pop_front() {
            self.pending_permission_raw_id = Some((next.request_id.clone(), raw_id));
            self.snapshot.pending_permission = Some(next);
        } else {
            self.pending_permission_raw_id = None;
            self.snapshot.pending_permission = None;
        }
        self.bump();
        Ok(())
    }

    pub(super) fn clear_permissions(&mut self) -> Vec<Value> {
        let mut cancelled = Vec::new();
        if let Some((_, raw_id)) = self.pending_permission_raw_id.take() {
            cancelled.push(permission_cancelled(raw_id));
        }
        cancelled.extend(
            self.queued_permissions
                .drain(..)
                .map(|(_, id)| permission_cancelled(id)),
        );
        self.snapshot.pending_permission = None;
        cancelled
    }
}

pub(super) fn permission_cancelled(raw_id: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": raw_id, "result": {"outcome": {"outcome": "cancelled"}}})
}
