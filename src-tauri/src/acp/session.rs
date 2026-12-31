use super::*;

/// Minimum interval between warnings for repeated ACP snapshot notification failures.
const ACP_EMIT_WARNING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// Rate-limits warnings for a high-frequency ACP snapshot notification stream.
#[derive(Default)]
pub(crate) struct AcpEmitWarningThrottle {
    last_warning: Option<std::time::Instant>,
    suppressed: u64,
}

impl AcpEmitWarningThrottle {
    /// Records one failed snapshot notification at `now` and returns the warning
    /// to print when one is due: the first failure, then at most once per minute.
    /// The warning never contains session identifiers or snapshot contents.
    pub(crate) fn record_failure(&mut self, now: std::time::Instant) -> Option<String> {
        if let Some(last) = self.last_warning
            && now.saturating_duration_since(last) < ACP_EMIT_WARNING_INTERVAL
        {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        let suppressed = std::mem::take(&mut self.suppressed);
        self.last_warning = Some(now);
        if suppressed == 0 {
            return Some("AgentTerm ACP state notification failed".to_string());
        }
        Some(format!(
            "AgentTerm ACP state notification failed ({suppressed} similar failures suppressed)"
        ))
    }
}

pub struct AcpSessionHandle {
    pub info: SessionInfo,
    #[cfg(unix)]
    pub(super) pgid: Option<libc::pid_t>,
    #[cfg(windows)]
    pub(super) job: Option<WinJob>,
    pub(super) child: Arc<Mutex<Child>>,
    pub(super) resource_started_at: Option<u64>,
    pub(super) writer: AcpWriter,
    pub(super) state: Arc<Mutex<AcpState>>,
    pub(super) closed: Arc<AtomicBool>,
    pub(super) emit_warning: Mutex<AcpEmitWarningThrottle>,
    pub(super) stop_reason: Arc<Mutex<Option<String>>>,
}

impl AcpSessionHandle {
    pub(crate) fn process_identity(&self) -> Result<(u32, Option<u64>), String> {
        let child = self
            .child
            .lock()
            .map_err(|_| "ACP 会话进程身份暂时不可用".to_string())?;
        Ok((child.id(), self.resource_started_at))
    }

    pub(crate) fn resource_root(&self) -> crate::resource_usage::ResourceRoot {
        crate::resource_usage::ResourceRoot::session(
            &self.info,
            self.child.lock().ok().map(|child| child.id()),
            self.resource_started_at,
        )
    }

    pub fn snapshot(&self) -> Result<AcpSnapshot, String> {
        self.state
            .lock()
            .map(|guard| guard.snapshot.clone())
            .map_err(|_| "无法读取 ACP 会话状态".to_string())
    }

    pub fn project_path(&self) -> PathBuf {
        self.state
            .lock()
            .map(|guard| PathBuf::from(&guard.project_path))
            .unwrap_or_else(|_| strip_windows_verbatim(Path::new(&self.info.project_path)))
    }

    pub fn send_prompt(&self, raw_text: &str, images: &[AcpImageInput]) -> Result<(), String> {
        let text = raw_text.trim();
        if text.is_empty() && images.is_empty() {
            return Err("发送内容不能为空".to_string());
        }
        let mut prompt_blocks = validate_acp_images(images)?;
        if !text.is_empty() {
            prompt_blocks.push(json!({
                "type": "text",
                "text": text,
            }));
        }
        let display_text = format_user_prompt_display(text, images);
        let (request_id, cli_session_id) = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "ACP 会话状态不可用".to_string())?;
            if guard.snapshot.phase != AcpPhase::Ready {
                return Err("ACP 会话尚未就绪".to_string());
            }
            if guard.snapshot.busy {
                return Err("当前轮次仍在执行，请等待完成或先停止".to_string());
            }
            let cli_session_id = guard
                .snapshot
                .cli_session_id
                .clone()
                .ok_or_else(|| "ACP 会话标识尚未建立".to_string())?;
            let id = guard.next_request_id;
            guard.next_request_id = guard.next_request_id.saturating_add(1);
            guard.active_prompt_id = Some(id);
            guard.snapshot.active_turn_id = Some(id);
            guard.snapshot.cancel_requested_at_ms = None;
            guard.snapshot.busy = true;
            guard.snapshot.error = None;
            guard.push_message("user", display_text);
            (id, cli_session_id)
        };
        let payload = json!({
            "jsonrpc": "2.0",
            "id": request_id,
            "method": "session/prompt",
            "params": {
                "sessionId": cli_session_id,
                "prompt": prompt_blocks,
            }
        });
        if let Err(error) = self.writer.send_json(&payload) {
            if let Ok(mut guard) = self.state.lock() {
                guard.snapshot.busy = false;
                guard.active_prompt_id = None;
                guard.snapshot.active_turn_id = None;
                guard.snapshot.cancel_requested_at_ms = None;
                guard.snapshot.error = Some(error.clone());
                guard.bump();
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn cancel_turn(&self, turn_id: u64) -> Result<AcpSnapshot, String> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| "ACP 会话状态不可用".to_string())?;
        guard.cancel_turn(&self.writer, turn_id)?;
        Ok(guard.snapshot.clone())
    }

    pub fn respond_permission(
        &self,
        request_id: &str,
        option_id: Option<&str>,
    ) -> Result<(), String> {
        self.state
            .lock()
            .map_err(|_| "ACP 会话状态不可用".to_string())?
            .respond_permission(&self.writer, request_id, option_id)
    }

    pub(crate) fn permission_details(
        &self,
        request_id: &str,
        option_id: Option<&str>,
    ) -> Result<AcpPermissionDetails, String> {
        self.state
            .lock()
            .map_err(|_| "ACP 会话状态不可用".to_string())?
            .permission_details(request_id, option_id)
    }

    pub fn respond_permission_action(
        &self,
        request_id: &str,
        action: AcpPermissionAction,
    ) -> Result<(), String> {
        self.state
            .lock()
            .map_err(|_| "ACP 会话状态不可用".to_string())?
            .respond_permission_action(&self.writer, request_id, action)
    }

    pub(crate) fn confirm_permission(
        &self,
        request_id: &str,
        option_id: &str,
        expected: &AcpPermissionDetails,
    ) -> Result<(), String> {
        self.state
            .lock()
            .map_err(|_| "ACP 会话状态不可用".to_string())?
            .confirm_permission(&self.writer, request_id, option_id, expected)
    }

    pub fn set_config_option(&self, config_id: &str, value: &str) -> Result<(), String> {
        let config_id = config_id.trim();
        if config_id.is_empty() || value.is_empty() {
            return Err("配置参数不能为空".to_string());
        }
        let (request_id, cli_session_id) = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "ACP 会话状态不可用".to_string())?;
            if guard.snapshot.phase != AcpPhase::Ready {
                return Err("ACP 会话尚未就绪".to_string());
            }
            if guard.snapshot.busy {
                return Err("当前轮次仍在执行，请稍后再切换配置".to_string());
            }
            let cli_session_id = guard
                .snapshot
                .cli_session_id
                .clone()
                .ok_or_else(|| "ACP 会话标识尚未建立".to_string())?;
            let id = guard.next_request_id;
            guard.next_request_id = guard.next_request_id.saturating_add(1);
            guard.pending_config_requests.insert(id);
            guard.snapshot.error = None;
            guard.bump();
            (id, cli_session_id)
        };
        let payload = json!({
            "jsonrpc": "2.0",
            "id": request_id,
            "method": "session/set_config_option",
            "params": {
                "sessionId": cli_session_id,
                "configId": config_id,
                "value": value,
            }
        });
        if let Err(error) = self.writer.send_json(&payload) {
            if let Ok(mut guard) = self.state.lock() {
                guard.pending_config_requests.remove(&request_id);
                guard.snapshot.error = Some(error.clone());
                guard.bump();
            }
            return Err(error);
        }
        Ok(())
    }

    /// Remembers the first explicit stop reason and reports whether this call
    /// wrote it. The reader thread prefers it over the status-derived exit
    /// reason, so the exit watcher cannot overwrite the explicit stop reason.
    pub fn request_stop(&self, reason: &str) -> bool {
        let Ok(mut slot) = self.stop_reason.lock() else {
            return false;
        };
        if slot.is_some() {
            return false;
        }
        *slot = Some(reason.to_string());
        true
    }

    /// Drops a stop reason written by a stop attempt that failed to terminate
    /// the process, so the later natural exit is not mislabelled.
    pub fn clear_stop_reason(&self) {
        if let Ok(mut slot) = self.stop_reason.lock() {
            *slot = None;
        }
    }

    /// Records the explicit reason, then terminates the process. A failed
    /// terminate rolls the reason back, matching the PTY stop path.
    pub fn terminate_with_reason(&self, reason: &str) -> Result<(), String> {
        let marked = self.request_stop(reason);
        if let Err(error) = self.terminate() {
            if marked {
                self.clear_stop_reason();
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn terminate(&self) -> Result<(), String> {
        self.closed.store(true, Ordering::SeqCst);
        let cli_id = self
            .state
            .lock()
            .ok()
            .and_then(|guard| guard.snapshot.cli_session_id.clone());
        let mut close_queued = false;
        if let Some(cli_id) = cli_id {
            close_queued = self
                .writer
                .send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": 999_999,
                    "method": "session/close",
                    "params": { "sessionId": cli_id }
                }))
                .is_ok();
        }
        // Wait for the writer thread to flush the queued `session/close`
        // before the process is killed; otherwise the frame is lost.
        if close_queued {
            if !self
                .writer
                .block_and_flush(std::time::Duration::from_millis(250))
            {
                eprintln!("AgentTerm could not flush ACP session/close within 250 ms");
            }
        } else {
            self.writer.block();
        }
        let mut child = self
            .child
            .lock()
            .map_err(|_| "无法访问 ACP 进程句柄".to_string())?;
        match child.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) => child
                .kill()
                .map_err(|error| format!("无法结束 ACP 会话：{error}"))?,
            Err(error) => return Err(format!("无法确认 ACP 会话状态：{error}")),
        }
        #[cfg(unix)]
        crate::sessions::kill_process_group(self.pgid);
        #[cfg(windows)]
        if let Some(job) = self.job.as_ref() {
            job.terminate();
        }
        Ok(())
    }

    pub fn output_bytes(&self) -> u64 {
        self.state
            .lock()
            .map(|guard| guard.total_output_bytes)
            .unwrap_or(0)
    }

    pub fn emit_snapshot(&self, app: &AppHandle) {
        let Ok(snapshot) = self.snapshot() else {
            return;
        };
        if app
            .emit(&format!("acp-state-{}", self.info.id), snapshot)
            .is_err()
        {
            self.warn_emit_failure();
        }
    }

    fn warn_emit_failure(&self) {
        warn_acp_emit_failure(&self.emit_warning);
    }
}

/// Prints at most one throttled warning for repeatedly failing ACP snapshot notifications.
pub(crate) fn warn_acp_emit_failure(throttle: &Mutex<AcpEmitWarningThrottle>) {
    let mut throttle = throttle
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(warning) = throttle.record_failure(std::time::Instant::now()) {
        eprintln!("{warning}");
    }
}
