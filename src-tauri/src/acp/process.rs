use super::protocol::trim_chars_tail;
use super::*;

pub(super) fn send_replies(
    writer: &AcpWriter,
    state: &Mutex<AcpState>,
    outcome: &mut ApplyOutcome,
) {
    let mut failure = None;
    for reply in &outcome.outgoing {
        if let Err(error) = writer.send_json(reply)
            && failure.is_none()
        {
            failure = Some(error);
        }
    }
    if let Some(error) = failure {
        eprintln!("AgentTerm ACP reply enqueue failed: {error}");
        if let Ok(mut guard) = state.lock() {
            if guard.snapshot.phase == AcpPhase::Connecting {
                guard.setup_request_id = None;
                guard.snapshot.phase = AcpPhase::Error;
            }
            guard.snapshot.error = Some(error);
            guard.bump();
            outcome.emitted_snapshot = Some(guard.snapshot.clone());
        }
    }
}

struct ApprovalPollerGuard(String);

impl Drop for ApprovalPollerGuard {
    fn drop(&mut self) {
        if let Some(active) = MOBILE_APPROVAL_POLLERS.get()
            && let Ok(mut guard) = active.lock()
        {
            guard.remove(&self.0);
        }
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct AcpHooks {
    pub on_emit: Box<dyn Fn(&AcpSnapshot) + Send + Sync>,
    pub on_cli_session: Box<dyn Fn(String) + Send + Sync>,
    pub on_permission: Box<dyn Fn(&AcpPermissionObservation) + Send + Sync>,
    pub on_exit: Box<dyn Fn(String, Option<AcpSnapshot>, u64) + Send + Sync>,
}

pub(crate) fn start_mobile_approval_poller(
    state: SessionManager,
    app: AppHandle,
    session_id: String,
) {
    let active = MOBILE_APPROVAL_POLLERS.get_or_init(|| Mutex::new(HashSet::new()));
    let Ok(mut guard) = active.lock() else {
        return;
    };
    if !guard.insert(session_id.clone()) {
        return;
    }
    drop(guard);
    std::thread::spawn(move || {
        let _poller = ApprovalPollerGuard(session_id.clone());
        loop {
            if !state.is_running(&session_id) {
                break;
            }
            let Ok(snapshot) = state.acp_snapshot(&session_id) else {
                break;
            };
            if snapshot.pending_permission.is_none() {
                break;
            }
            if let Ok(responses) = crate::daemon_client::drain_permission_responses(&session_id) {
                let had_response = !responses.is_empty();
                for response in responses {
                    if let Err(error) = state.acp_respond_permission(
                        &app,
                        &session_id,
                        &response.request_id,
                        response.option_id.as_deref(),
                    ) {
                        eprintln!(
                            "AgentTerm ignored one stale or conflicting ACP permission response for {session_id}: {error}"
                        );
                    }
                }
                if had_response {
                    continue;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

pub fn build_acp_command(
    tool_id: &str,
    binary: &Path,
    cwd: &Path,
    additional_env: &[(String, String)],
) -> Command {
    let clean_binary = strip_windows_verbatim(binary);
    let clean_cwd = strip_windows_verbatim(cwd);
    let mut command = if let Some(spec) = resolve_direct_command(tool_id, &clean_binary) {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.prefix_args).args(["--profile", "acp"]);
        for (key, value) in spec.env {
            cmd.env(key, value);
        }
        cmd
    } else if is_windows_batch(&clean_binary) {
        let mut wrapped = Command::new(windows_cmd_executable());
        wrapped
            .arg("/D")
            .arg("/C")
            .arg(&clean_binary)
            .args(["--profile", "acp"]);
        wrapped
    } else {
        let mut cmd = Command::new(&clean_binary);
        cmd.args(["--profile", "acp"]);
        cmd
    };
    command.current_dir(clean_cwd);
    for (key, _) in std::env::vars() {
        if ENV_BLOCKLIST.contains(&key.as_str())
            && !(tool_id == "dsh" && key == "ELECTRON_RUN_AS_NODE")
        {
            command.env_remove(&key);
        }
    }
    for (key, value) in additional_env {
        command.env(key, value);
    }
    command
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

pub fn spawn_acp_session(
    info: SessionInfo,
    binary: &Path,
    cwd: &Path,
    tool_env: &[(String, String)],
    bridge: Option<&SessionBridge>,
    resume_cli_id: Option<String>,
    hooks: AcpHooks,
) -> Result<AcpSessionHandle, String> {
    let command = build_acp_command(&info.tool_id, binary, cwd, tool_env);
    spawn_acp_with_command(info, command, bridge, resume_cli_id, hooks)
}

pub(crate) fn spawn_acp_with_command(
    info: SessionInfo,
    mut command: Command,
    bridge: Option<&SessionBridge>,
    resume_cli_id: Option<String>,
    hooks: AcpHooks,
) -> Result<AcpSessionHandle, String> {
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 ACP 进程：{error}"))?;
    #[cfg(windows)]
    let job = {
        use std::os::windows::io::AsRawHandle;
        match WinJob::attach(child.as_raw_handle()) {
            Ok(job) => Some(job),
            Err(error) => {
                eprintln!("AgentTerm 无法把 ACP 进程加入 Windows Job：{error}");
                None
            }
        }
    };
    #[cfg(unix)]
    let pgid = Some(child.id() as libc::pid_t);

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "无法打开 ACP 标准输入".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法打开 ACP 标准输出".to_string())?;
    let stderr = child.stderr.take();

    let writer = AcpWriter::spawn(stdin);
    let state = Arc::new(Mutex::new(AcpState::new(
        &info.tool_id,
        &info.project_path,
        resume_cli_id,
        bridge,
    )));
    let closed = Arc::new(AtomicBool::new(false));
    let stop_reason: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let resource_started_at = crate::resource_usage::process_birth(child.id());
    let child_arc = Arc::new(Mutex::new(child));

    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(mut stderr_pipe) = stderr {
        let stderr_tail_writer = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            let mut acc = String::new();
            while let Ok(read) = stderr_pipe.read(&mut buf) {
                if read == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf[..read]);
                acc.push_str(&text);
                if acc.chars().count() > MAX_STDERR_CHARS {
                    acc = trim_chars_tail(&acc, MAX_STDERR_CHARS);
                }
                if let Ok(mut guard) = stderr_tail_writer.lock() {
                    *guard = acc.trim().to_string();
                }
            }
        });
    }

    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": {
                    "readTextFile": false,
                    "writeTextFile": false
                },
                "terminal": false
            },
            "clientInfo": {
                "name": "agentterm",
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    });
    writer.send_json(&init_payload)?;

    let reader_state = Arc::clone(&state);
    let reader_writer = writer.clone();
    let reader_child = Arc::clone(&child_arc);
    let reader_closed = Arc::clone(&closed);
    let reader_stop_reason = Arc::clone(&stop_reason);
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        while let Some(Ok(line)) = lines.next() {
            if reader_closed.load(Ordering::SeqCst) {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let mut outcome = {
                let Ok(mut guard) = reader_state.lock() else {
                    break;
                };
                apply_server_message(&mut guard, &value)
            };
            send_replies(&reader_writer, &reader_state, &mut outcome);
            if let Some(observation) = outcome.permission_observation.as_ref() {
                (hooks.on_permission)(observation);
            }
            if let Some(cli_id) = outcome.bound_cli_session {
                (hooks.on_cli_session)(cli_id);
            }
            if let Some(snapshot) = outcome.emitted_snapshot {
                (hooks.on_emit)(&snapshot);
            }
        }

        let natural_reason = wait_for_child_exit(&reader_child)
            .ok()
            .map(|status| format!("{status}"))
            .unwrap_or_else(|| "已退出".to_string());
        let status_reason = reader_stop_reason
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .unwrap_or(natural_reason);
        let stderr_note = stderr_tail
            .lock()
            .ok()
            .filter(|text| !text.is_empty())
            .map(|text| text.clone());
        let (final_snapshot, bytes) = if let Ok(mut guard) = reader_state.lock() {
            let was_connecting = guard.snapshot.phase == AcpPhase::Connecting;
            guard.snapshot.busy = false;
            guard.active_prompt_id = None;
            guard.snapshot.active_turn_id = None;
            guard.snapshot.cancel_requested_at_ms = None;
            let _ = guard.clear_permissions();
            if was_connecting && !reader_closed.load(Ordering::SeqCst) {
                guard.snapshot.phase = AcpPhase::Error;
                let detail = stderr_note
                    .as_deref()
                    .map(|msg| format!("：{msg}"))
                    .unwrap_or_default();
                guard.snapshot.error = Some(format!("ACP 会话在握手完成前退出{detail}"));
            } else {
                guard.snapshot.phase = AcpPhase::Exited;
            }
            guard.snapshot.exit_reason = Some(status_reason.clone());
            guard.bump();
            (Some(guard.snapshot.clone()), guard.total_output_bytes)
        } else {
            (None, 0)
        };
        if let Some(snapshot) = final_snapshot.as_ref() {
            (hooks.on_emit)(snapshot);
        }
        (hooks.on_exit)(status_reason, final_snapshot, bytes);
    });

    Ok(AcpSessionHandle {
        info,
        #[cfg(unix)]
        pgid,
        #[cfg(windows)]
        job,
        child: child_arc,
        resource_started_at,
        writer,
        state,
        closed,
        stop_reason,
        emit_warning: Mutex::new(AcpEmitWarningThrottle::default()),
    })
}

// stdout EOF does not prove process exit. Release the handle lock between
// checks so terminate() can still kill a process which closed stdout first.
pub(super) fn wait_for_child_exit(
    child: &Mutex<Child>,
) -> Result<std::process::ExitStatus, String> {
    loop {
        let status = child
            .lock()
            .map_err(|_| "无法访问 ACP 进程句柄".to_string())?
            .try_wait()
            .map_err(|error| format!("无法确认 ACP 会话状态：{error}"))?;
        if let Some(status) = status {
            return Ok(status);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
