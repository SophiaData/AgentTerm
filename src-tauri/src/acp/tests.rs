use super::process::wait_for_child_exit;
use super::state::permission_cancelled;
use super::*;

#[test]
#[ignore = "local subprocess fixture, invoked by lifecycle regression tests"]
fn acp_process_fixture() {
    use std::io::{BufRead, Write};
    match std::env::var("AGENTTERM_ACP_TEST_MODE").as_deref() {
        Ok("wait") => std::thread::sleep(std::time::Duration::from_secs(2)),
        Ok("handshake") => {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str() {
                    Some("initialize") => json!({"protocolVersion": 1}),
                    Some("session/new") => json!({"sessionId": "sess_fixture"}),
                    _ => continue,
                };
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0", "id":request["id"], "result":result})
                );
                std::io::stdout().flush().unwrap();
                if request["method"] == "session/new" {
                    break;
                }
            }
        }
        Ok("hold") => {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str() {
                    Some("initialize") => json!({"protocolVersion": 1}),
                    Some("session/new") => json!({"sessionId": "sess_fixture"}),
                    _ => continue,
                };
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0", "id":request["id"], "result":result})
                );
                std::io::stdout().flush().unwrap();
            }
        }
        _ => panic!("fixture mode missing"),
    }
}

#[test]
fn waiting_for_exit_leaves_child_available_for_stop() {
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "acp::tests::acp_process_fixture",
            "--ignored",
            "--nocapture",
            "--quiet",
        ])
        .env("AGENTTERM_ACP_TEST_MODE", "wait")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let child = Arc::new(Mutex::new(child));
    let watched = Arc::clone(&child);
    let (done_tx, done_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let result = wait_for_child_exit(&watched);
        done_tx.send(result).unwrap();
    });
    std::thread::sleep(Duration::from_millis(100));
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut stopped = false;
    while Instant::now() < deadline {
        if let Ok(mut process) = child.try_lock() {
            process.kill().unwrap();
            stopped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done_rx
        .recv_timeout(Duration::from_secs(4))
        .unwrap()
        .unwrap();
    waiter.join().unwrap();
    assert!(stopped, "exit waiter held the child lock and blocked stop");
}

fn permission_request(id: serde_json::Value) -> serde_json::Value {
    json!({"jsonrpc":"2.0", "id":id, "method":"session/request_permission",
            "params":{"options":[{"optionId":"allow", "name":"允许一次", "kind":"allow_once"}]}})
}

#[test]
fn disconnected_writer_exposes_failed_setup_in_the_emitted_snapshot() {
    let mut state = AcpState::new("dsh", "/project", None, None);
    let mut outcome = apply_server_message(&mut state, &json!({"id":1,"result":{}}));
    assert!(state.setup_request_id.is_some());
    let state = Mutex::new(state);
    let (tx, rx) = mpsc::sync_channel(1);
    drop(rx);
    super::process::send_replies(&AcpWriter::from_channel(tx), &state, &mut outcome);

    let snapshot = outcome.emitted_snapshot.unwrap();
    assert_eq!(snapshot.phase, AcpPhase::Error);
    assert_eq!(snapshot.error.as_deref(), Some("ACP 会话写入通道已关闭"));
    let guard = state.lock().unwrap();
    assert!(guard.setup_request_id.is_none());
    assert_eq!(guard.snapshot.version, snapshot.version);
}

#[test]
fn cancellation_is_bound_to_the_active_turn_and_survives_snapshot_reload() {
    let mut state = AcpState::new("dsh", "/project", Some("sess_cancel".into()), None);
    state.snapshot.phase = AcpPhase::Ready;
    state.snapshot.busy = true;
    state.active_prompt_id = Some(10);
    state.snapshot.active_turn_id = Some(10);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let writer = AcpWriter::from_channel(tx);
    // A stale request cannot cancel the current turn, even before any cancel.
    assert!(state.cancel_turn(&writer, 9).is_err());
    assert!(rx.try_recv().is_err());
    writer.send_json(&json!({"occupied":true})).unwrap();
    assert!(state.cancel_turn(&writer, 10).is_err());
    assert!(state.snapshot.cancel_requested_at_ms.is_none());
    assert!(state.snapshot.busy);
    rx.recv().unwrap();
    state.cancel_turn(&writer, 10).unwrap();
    let cancelled_at = state.snapshot.cancel_requested_at_ms.unwrap();
    let version = state.snapshot.version;
    state.cancel_turn(&writer, 10).unwrap();
    assert_eq!(state.snapshot.version, version);
    assert_eq!(state.snapshot.cancel_requested_at_ms, Some(cancelled_at));
    let message: serde_json::Value = serde_json::from_str(&rx.recv().unwrap()).unwrap();
    assert_eq!(
        message,
        json!({"jsonrpc":"2.0", "method":"session/cancel", "params":{"sessionId":"sess_cancel"}})
    );
    assert!(rx.try_recv().is_err());
    let serialized = serde_json::to_value(&state.snapshot).unwrap();
    assert_eq!(serialized["activeTurnId"], 10);
    assert_eq!(serialized["cancelRequestedAtMs"], cancelled_at);
    assert_eq!(serialized["busy"], true);

    apply_server_message(&mut state, &permission_request(json!(20)));
    assert!(
        state
            .respond_permission(&writer, "20", Some("allow"))
            .is_err()
    );
    assert!(rx.try_recv().is_err());
    let completed = apply_server_message(
        &mut state,
        &json!({"id":10,"result":{"stopReason":"cancelled"}}),
    );
    assert_eq!(completed.outgoing, vec![permission_cancelled(json!(20))]);
    assert!(!state.snapshot.busy);
    assert!(state.snapshot.active_turn_id.is_none());
    assert!(state.snapshot.cancel_requested_at_ms.is_none());
    assert!(state.cancel_turn(&writer, 10).is_err());

    state.active_prompt_id = Some(11);
    state.snapshot.active_turn_id = Some(11);
    state.snapshot.busy = true;
    assert!(state.cancel_turn(&writer, 10).is_err());
    apply_server_message(
        &mut state,
        &json!({"id":10,"error":{"message":"late old error"}}),
    );
    assert!(state.snapshot.busy);
    assert_eq!(state.snapshot.active_turn_id, Some(11));
    assert!(state.snapshot.error.is_none());
    state.cancel_turn(&writer, 11).unwrap();
    rx.recv().unwrap();
    apply_server_message(
        &mut state,
        &json!({"id":11,"error":{"message":"current failure"}}),
    );
    assert!(!state.snapshot.busy);
    assert!(state.snapshot.cancel_requested_at_ms.is_none());
    assert!(state.snapshot.active_turn_id.is_none());
    assert!(state.snapshot.error.is_some());
}

#[test]
fn permissions_are_answered_in_order_and_failed_send_is_retryable() {
    let mut state = AcpState::new("dsh", "/project", None, None);
    apply_server_message(&mut state, &permission_request(json!(42)));
    apply_server_message(&mut state, &permission_request(json!("second")));
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let writer = AcpWriter::from_channel(tx);
    // A full writer queue must retain the first request and its options.
    writer.send_json(&json!({"occupied":true})).unwrap();
    assert!(
        state
            .respond_permission(&writer, "42", Some("allow"))
            .is_err()
    );
    assert_eq!(
        state
            .snapshot
            .pending_permission
            .as_ref()
            .unwrap()
            .request_id,
        "42"
    );
    rx.recv().unwrap();
    assert!(
        state
            .respond_permission(&writer, "second", Some("allow"))
            .is_err()
    );
    assert!(
        state
            .respond_permission(&writer, "42", Some("invented"))
            .is_err()
    );
    state
        .respond_permission(&writer, "42", Some("allow"))
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&rx.recv().unwrap()).unwrap();
    assert_eq!(response["id"], 42);
    assert_eq!(response["result"]["outcome"]["optionId"], "allow");
    assert_eq!(
        state
            .snapshot
            .pending_permission
            .as_ref()
            .unwrap()
            .request_id,
        "second"
    );
    state.respond_permission(&writer, "second", None).unwrap();
    let response: serde_json::Value = serde_json::from_str(&rx.recv().unwrap()).unwrap();
    assert_eq!(response["id"], "second");
    assert_eq!(response["result"]["outcome"]["outcome"], "cancelled");
    assert!(state.snapshot.pending_permission.is_none());
}

#[test]
fn permission_overflow_and_finished_turn_get_explicit_cancellations() {
    let mut state = AcpState::new("dsh", "/project", None, None);
    for id in 0..super::MAX_PENDING_PERMISSIONS {
        assert!(
            apply_server_message(&mut state, &permission_request(json!(id)))
                .outgoing
                .is_empty()
        );
    }
    let overflow = apply_server_message(&mut state, &permission_request(json!(1000)));
    assert_eq!(overflow.outgoing, vec![permission_cancelled(json!(1000))]);
    assert_eq!(
        state
            .snapshot
            .pending_permission
            .as_ref()
            .unwrap()
            .request_id,
        "0"
    );
    state.active_prompt_id = Some(1001);
    let finished = apply_server_message(
        &mut state,
        &json!({"id":1001, "result":{"stopReason":"cancelled"}}),
    );
    assert_eq!(finished.outgoing.len(), super::MAX_PENDING_PERMISSIONS);
    assert!(state.snapshot.pending_permission.is_none());
    assert!(state.queued_permissions.is_empty());
}

#[test]
fn handshake_session_open_stream_and_permission_roundtrip() {
    let mut state = AcpState::new("dsh", "E:\\AgentTerm", None, None);

    // 1. initialize response triggers session/new
    let init_ok = apply_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1}}),
    );
    assert_eq!(init_ok.outgoing.len(), 1);
    assert_eq!(init_ok.outgoing[0]["method"], "session/new");
    assert_eq!(init_ok.outgoing[0]["params"]["cwd"], "E:\\AgentTerm");
    let setup_id = init_ok.outgoing[0]["id"].as_u64().unwrap();

    // 2. session/new response binds cliSessionId and enters Ready
    let open_ok = apply_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": setup_id, "result": {"sessionId": "sess_abc123"}}),
    );
    assert_eq!(open_ok.bound_cli_session.as_deref(), Some("sess_abc123"));
    let snap = open_ok.emitted_snapshot.unwrap();
    assert_eq!(snap.phase, AcpPhase::Ready);
    assert_eq!(snap.cli_session_id.as_deref(), Some("sess_abc123"));

    // 3. streaming assistant chunks merge cleanly per messageId
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "sess_abc123",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": "m-1",
                    "content": { "type": "text", "text": "你好" }
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "sess_abc123",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": "m-1",
                    "content": { "type": "text", "text": "，正在检查。" }
                }
            }
        }),
    );
    assert_eq!(state.snapshot.messages.len(), 1);
    assert_eq!(state.snapshot.messages[0].text, "你好，正在检查。");

    // 4. tool_call + tool_call_update
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "sess_abc123",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "call-1",
                    "title": "读取 package.json",
                    "name": "read_file",
                    "kind": "read",
                    "status": "pending"
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "sess_abc123",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "call-1",
                    "status": "completed",
                    "rawOutput": "ok"
                }
            }
        }),
    );
    assert_eq!(state.snapshot.tool_calls.len(), 1);
    assert_eq!(state.snapshot.tool_calls[0].status, "completed");
    assert_eq!(state.snapshot.tool_calls[0].detail.as_deref(), Some("ok"));

    // 5. permission request captures raw id and options
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "id": 42,
            "method": "session/request_permission",
            "params": {
                "sessionId": "sess_abc123",
                "title": "允许运行命令？",
                "toolCall": { "toolCallId": "call-2" },
                "options": [
                    { "optionId": "allow-once", "name": "允许一次", "kind": "allow_once" },
                    { "optionId": "reject-once", "name": "拒绝", "kind": "reject_once" }
                ]
            }
        }),
    );
    let perm = state.snapshot.pending_permission.as_ref().unwrap();
    assert_eq!(perm.request_id, "42");
    assert_eq!(perm.options.len(), 2);

    // 6. unknown server request gets JSON-RPC method not found reply
    let unknown = apply_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": 99, "method": "fs/read_text_file", "params": {}}),
    );
    assert_eq!(unknown.outgoing.len(), 1);
    assert_eq!(unknown.outgoing[0]["error"]["code"], -32601);
}

#[test]
fn parses_config_options_and_handles_updates() {
    let (project, expected) = if cfg!(windows) {
        (r"\\?\E:\AgentTerm", r"E:\AgentTerm")
    } else {
        ("/tmp/AgentTerm", "/tmp/AgentTerm")
    };
    let mut state = AcpState::new("dsh", project, None, None);
    assert_eq!(state.project_path, expected);

    let init_ok = apply_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1}}),
    );
    let setup_id = init_ok.outgoing[0]["id"].as_u64().unwrap();
    assert_eq!(init_ok.outgoing[0]["params"]["cwd"], expected);

    let open_ok = apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "id": setup_id,
            "result": {
                "sessionId": "sess_cfg_1",
                "configOptions": [{
                    "id": "model",
                    "name": "Model",
                    "category": "model",
                    "currentValue": "[\"deepseek-official\",\"deepseek-v4-flash\"]",
                    "options": [{
                        "group": "magpie",
                        "name": "Magpie",
                        "options": [{
                            "value": "[\"magpie\",\"dsh-fe/deepseek-v4-flash\"]",
                            "name": "DeepSeek V4 Flash · dsh-fe"
                        }]
                    }]
                }]
            }
        }),
    );
    let snap = open_ok.emitted_snapshot.unwrap();
    assert_eq!(snap.config_options.len(), 1);
    assert_eq!(snap.config_options[0].choices.len(), 1);
    assert_eq!(
        snap.config_options[0].choices[0].group.as_deref(),
        Some("Magpie")
    );

    state.pending_config_requests.insert(10);
    let set_ok = apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "result": {
                "configOptions": [{
                    "id": "model",
                    "name": "Model",
                    "category": "model",
                    "currentValue": "[\"magpie\",\"dsh-fe/deepseek-v4-flash\"]",
                    "options": []
                }]
            }
        }),
    );
    assert_eq!(
        set_ok.emitted_snapshot.unwrap().config_options[0].current_value,
        "[\"magpie\",\"dsh-fe/deepseek-v4-flash\"]"
    );

    // config_option_update notification updates configOptions in snapshot
    let updated = apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "config_option_update",
                    "configOptions": [{
                        "id": "reasoning_effort",
                        "name": "Reasoning effort",
                        "category": "thought_level",
                        "currentValue": "max",
                        "options": [{"value": "max", "name": "Max"}]
                    }]
                }
            }
        }),
    );
    assert_eq!(
        updated.emitted_snapshot.unwrap().config_options[0].current_value,
        "max"
    );

    // config option error updates snapshot.error and clears pending request id
    state.pending_config_requests.insert(11);
    let set_err = apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "error": { "code": -32602, "message": "invalid model" }
        }),
    );
    assert!(
        set_err
            .emitted_snapshot
            .unwrap()
            .error
            .unwrap()
            .contains("切换配置失败")
    );
    assert!(!state.pending_config_requests.contains(&11));

    let handle_state = std::sync::Arc::new(std::sync::Mutex::new(state));
    let (tx, _rx) = std::sync::mpsc::sync_channel(4);
    let dummy_child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .args(if cfg!(windows) {
            &["/C", "exit 0"][..]
        } else {
            &[]
        })
        .spawn()
        .unwrap();
    let handle = super::AcpSessionHandle {
        info: crate::sessions::SessionInfo {
            id: "s-cfg".into(),
            tool_id: "dsh".into(),
            tool_name: "DeepSeek Harness".into(),
            project_path: r"E:\AgentTerm".into(),
            title: None,
            cli_session_id: Some("sess_cfg_1".into()),
        },
        #[cfg(unix)]
        pgid: None,
        #[cfg(windows)]
        job: None,
        child: std::sync::Arc::new(std::sync::Mutex::new(dummy_child)),
        resource_started_at: None,
        writer: AcpWriter::from_channel(tx),
        state: std::sync::Arc::clone(&handle_state),
        closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        emit_warning: std::sync::Mutex::new(super::AcpEmitWarningThrottle::default()),
        stop_reason: std::sync::Arc::new(std::sync::Mutex::new(None)),
    };
    assert!(handle.set_config_option("", "x").is_err());
    handle_state.lock().unwrap().snapshot.busy = true;
    assert!(handle.set_config_option("model", "x").is_err());
    handle_state.lock().unwrap().snapshot.busy = false;
    handle_state.lock().unwrap().snapshot.phase = AcpPhase::Connecting;
    assert!(handle.set_config_option("model", "x").is_err());
    let _ = handle.terminate();
}

#[test]
fn resume_sends_session_resume_with_existing_cli_id() {
    let mut state = AcpState::new(
        "dsh",
        "E:\\AgentTerm",
        Some("sess_existing_1".to_string()),
        None,
    );
    let outcome = apply_server_message(
        &mut state,
        &json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1}}),
    );
    assert_eq!(outcome.outgoing[0]["method"], "session/resume");
    assert_eq!(
        outcome.outgoing[0]["params"]["sessionId"],
        "sess_existing_1"
    );
}

#[test]
fn bounds_messages_and_tool_calls() {
    let mut state = AcpState::new("dsh", "E:\\AgentTerm", None, None);
    for index in 0..(MAX_MESSAGES + 25) {
        state.push_message("user", format!("msg-{index}"));
    }
    assert_eq!(state.snapshot.messages.len(), MAX_MESSAGES);

    for index in 0..(MAX_TOOL_CALLS + 25) {
        apply_server_message(
            &mut state,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": format!("call-{index}"),
                        "title": "op",
                        "status": "pending"
                    }
                }
            }),
        );
    }
    assert_eq!(state.snapshot.tool_calls.len(), MAX_TOOL_CALLS);
}

#[test]
fn streams_thoughts_usage_and_interleaved_timeline() {
    let mut state = AcpState::new("dsh", "E:\\AgentTerm", None, None);
    state.push_message("user", "检查配置".into());

    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "agent_thought_chunk",
                    "messageId": "m-t1",
                    "content": { "type": "text", "text": "先看" }
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "agent_thought_chunk",
                    "messageId": "m-t1",
                    "content": { "type": "text", "text": "目录" }
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "call-bash",
                    "title": "bash",
                    "status": "in_progress",
                    "rawInput": { "command": "dir" }
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "call-bash",
                    "status": "completed",
                    "content": [{ "type": "text", "text": "ok.txt" }]
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": "m-a1",
                    "content": { "type": "text", "text": "已查看完成" }
                }
            }
        }),
    );
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "usage_update",
                    "used": 12400,
                    "size": 1000000
                }
            }
        }),
    );

    assert_eq!(state.snapshot.messages.len(), 3);
    assert_eq!(state.snapshot.messages[1].role, "thought");
    assert_eq!(state.snapshot.messages[1].text, "先看目录");
    assert_eq!(state.snapshot.messages[2].role, "assistant");
    assert_eq!(
        state.snapshot.tool_calls[0].input.as_deref(),
        Some("{\n  \"command\": \"dir\"\n}")
    );
    assert_eq!(
        state.snapshot.tool_calls[0].detail.as_deref(),
        Some("ok.txt")
    );
    let kinds: Vec<&str> = state
        .snapshot
        .timeline
        .iter()
        .map(|e| e.kind.as_str())
        .collect();
    assert_eq!(kinds, vec!["message", "message", "tool", "message"]);
    assert_eq!(state.snapshot.usage.as_ref().map(|u| u.used), Some(12400));
    assert_eq!(state.snapshot.usage.as_ref().map(|u| u.size), Some(1000000));

    // Leading whitespace-only message chunks do not spawn empty bubbles.
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "messageId": "m-ws",
                    "content": { "type": "text", "text": "   \n\t" }
                }
            }
        }),
    );
    assert_eq!(state.snapshot.messages.len(), 3);
}

#[test]
fn parses_available_commands_and_searches_project_files_and_images() {
    let mut state = AcpState::new("dsh", "E:\\AgentTerm", None, None);
    apply_server_message(
        &mut state,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "available_commands_update",
                    "availableCommands": [{
                        "name": "review",
                        "description": "审查改动",
                        "input": { "hint": "[path]" }
                    }]
                }
            }
        }),
    );
    assert_eq!(state.snapshot.available_commands.len(), 1);
    assert_eq!(state.snapshot.available_commands[0].name, "review");
    assert_eq!(
        state.snapshot.available_commands[0].input_hint.as_deref(),
        Some("[path]")
    );

    let ok_img = vec![super::AcpImageInput {
        mime_type: "image/png".to_string(),
        data: "AAAA".to_string(),
        name: Some("shot.png".to_string()),
    }];
    let blocks = super::validate_acp_images(&ok_img).unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["type"], "image");
    assert_eq!(
        super::format_user_prompt_display("看图", &ok_img),
        "[图片: shot.png]\n看图"
    );

    assert!(
        super::validate_acp_images(&[super::AcpImageInput {
            mime_type: "image/svg+xml".to_string(),
            data: "AAAA".to_string(),
            name: None,
        }])
        .is_err()
    );
    assert!(
        super::validate_acp_images(&[super::AcpImageInput {
            mime_type: "image/png".to_string(),
            data: "not-valid!".to_string(),
            name: None,
        }])
        .is_err()
    );

    let root = std::env::temp_dir().join(format!("agentterm-acp-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::write(root.join("src/App.tsx"), "").unwrap();
    std::fs::write(root.join("node_modules/pkg/ignored.ts"), "").unwrap();
    let found = super::search_project_files_in_dir(&root, "app").unwrap();
    assert_eq!(found, vec!["src/App.tsx"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn acp_notification_failure_warnings_are_throttled() {
    use std::time::{Duration, Instant};

    let start = Instant::now();
    let mut throttle = AcpEmitWarningThrottle::default();
    assert_eq!(
        throttle.record_failure(start).as_deref(),
        Some("AgentTerm ACP state notification failed")
    );
    assert!(
        throttle
            .record_failure(start + Duration::from_secs(1))
            .is_none()
    );
    assert!(
        throttle
            .record_failure(start + Duration::from_secs(59))
            .is_none()
    );
    let second = throttle
        .record_failure(start + Duration::from_secs(60))
        .expect("one warning per interval");
    assert!(second.contains("2 similar failures suppressed"), "{second}");
    assert!(
        !second.contains("acp-state") && !second.contains("sess_"),
        "{second}"
    );
    assert!(
        throttle
            .record_failure(start + Duration::from_secs(61))
            .is_none()
    );
    let third = throttle
        .record_failure(start + Duration::from_secs(121))
        .expect("next interval warns");
    assert!(third.contains("1 similar failures suppressed"), "{third}");
}

/// Terminates an ACP handle when a test ends, including on assertion failure.
struct AcpStopGuard<'a>(&'a super::AcpSessionHandle);

impl Drop for AcpStopGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.terminate();
    }
}

#[test]
fn explicit_stop_reason_survives_the_acp_exit_watcher() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let (reason_tx, reason_rx) = mpsc::channel();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "acp::tests::acp_process_fixture",
            "--ignored",
            "--nocapture",
            "--quiet",
        ])
        .env("AGENTTERM_ACP_TEST_MODE", "hold")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let handle = super::spawn_acp_with_command(
        crate::sessions::SessionInfo {
            id: "acp-stop-reason".into(),
            tool_id: "dsh".into(),
            tool_name: "DSH".into(),
            project_path: std::env::current_dir()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            title: None,
            cli_session_id: None,
        },
        command,
        None,
        None,
        super::AcpHooks {
            on_emit: Box::new(|_| {}),
            on_cli_session: Box::new(|_| {}),
            on_exit: Box::new(move |reason, _, _| {
                let _ = reason_tx.send(reason);
            }),
        },
    )
    .unwrap();
    let _stop_guard = AcpStopGuard(&handle);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ready = false;
    while Instant::now() < deadline {
        ready = handle
            .snapshot()
            .is_ok_and(|snapshot| snapshot.cli_session_id.is_some());
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if !ready {
        let _ = handle.terminate();
        let _ = reason_rx.recv_timeout(Duration::from_secs(5));
        panic!("the hold fixture never completed its handshake");
    }
    assert!(handle.request_stop("已停止"));
    handle.terminate().unwrap();
    let reason = reason_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the exit watcher should report an exit reason");
    assert_eq!(reason, "已停止");
}

#[test]
fn emit_warning_recovers_a_poisoned_throttle_lock() {
    let throttle = std::sync::Mutex::new(super::AcpEmitWarningThrottle::default());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = throttle.lock().unwrap();
        panic!("poison the ACP emit warning throttle");
    }));
    assert!(throttle.is_poisoned());
    super::warn_acp_emit_failure(&throttle);
    let mut state = throttle
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(
        state.record_failure(std::time::Instant::now()).is_none(),
        "the poisoned throttle should still have recorded the warning"
    );
}

#[test]
fn failed_acp_terminate_rolls_back_the_stop_reason() {
    let dummy_child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .args(if cfg!(windows) {
            &["/C", "exit 0"][..]
        } else {
            &[]
        })
        .spawn()
        .unwrap();
    let (tx, _rx) = std::sync::mpsc::sync_channel(4);
    let handle = super::AcpSessionHandle {
        info: crate::sessions::SessionInfo {
            id: "acp-stop-rollback".into(),
            tool_id: "dsh".into(),
            tool_name: "DeepSeek Harness".into(),
            project_path: r"E:\AgentTerm".into(),
            title: None,
            cli_session_id: Some("sess_rollback".into()),
        },
        #[cfg(unix)]
        pgid: None,
        #[cfg(windows)]
        job: None,
        child: std::sync::Arc::new(std::sync::Mutex::new(dummy_child)),
        resource_started_at: None,
        writer: AcpWriter::from_channel(tx),
        state: std::sync::Arc::new(std::sync::Mutex::new(AcpState::new(
            "dsh",
            "E:\\AgentTerm",
            None,
            None,
        ))),
        closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        emit_warning: std::sync::Mutex::new(super::AcpEmitWarningThrottle::default()),
        stop_reason: std::sync::Arc::new(std::sync::Mutex::new(None)),
    };
    let child = std::sync::Arc::clone(&handle.child);
    let _ = std::thread::spawn(move || {
        let _guard = child.lock().unwrap();
        panic!("poison the ACP child handle");
    })
    .join();
    assert!(handle.child.is_poisoned());
    assert!(handle.terminate_with_reason("已停止").is_err());
    assert!(handle.stop_reason.lock().unwrap().is_none());
    assert!(handle.request_stop("已停止"));
    assert!(!handle.request_stop("应用退出"));
    assert!(handle.terminate_with_reason("应用退出").is_err());
    assert_eq!(
        handle.stop_reason.lock().unwrap().as_deref(),
        Some("已停止"),
        "a failed stop that did not write the reason must keep the earlier one"
    );
    handle.clear_stop_reason();
    assert!(handle.request_stop("应用退出"));
    let mut child = handle
        .child
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = child.wait();
}

#[test]
fn writer_flushes_queued_close_frame_after_closed_is_set() {
    // A queued session/close frame must still reach stdin even though the
    // handle has already been marked closed by terminate().
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let closed = std::sync::atomic::AtomicBool::new(true);
    tx.send("{\"method\":\"session/close\"}".to_string())
        .unwrap();
    drop(tx);
    let mut written: Vec<u8> = Vec::new();
    super::writer::write_queued_lines(&mut written, &rx, &closed);
    assert_eq!(
        String::from_utf8(written).unwrap(),
        "{\"method\":\"session/close\"}\n"
    );
}

#[test]
fn writer_drains_every_frame_enqueued_before_block() {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let closed = std::sync::atomic::AtomicBool::new(false);
    tx.send("first".to_string()).unwrap();
    tx.send("second".to_string()).unwrap();
    closed.store(true, std::sync::atomic::Ordering::SeqCst);
    tx.send("close".to_string()).unwrap();
    drop(tx);
    let mut written: Vec<u8> = Vec::new();
    super::writer::write_queued_lines(&mut written, &rx, &closed);
    assert_eq!(
        String::from_utf8(written).unwrap(),
        "first\nsecond\nclose\n"
    );
}

struct TestSink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for TestSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn block_and_flush_waits_until_every_queued_frame_reaches_the_sink() {
    let buffer = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = AcpWriter::spawn_writer(TestSink(std::sync::Arc::clone(&buffer)));
    writer
        .send_json(&json!({"jsonrpc":"2.0","method":"session/close"}))
        .unwrap();
    assert!(writer.block_and_flush(std::time::Duration::from_millis(250)));
    let written = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
    assert_eq!(
        written,
        "{\"jsonrpc\":\"2.0\",\"method\":\"session/close\"}\n"
    );
    assert!(writer.send_json(&json!({"method":"late"})).is_err());
}

#[test]
fn terminate_flushes_session_close_before_killing_the_child() {
    let buffer = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = AcpWriter::spawn_writer(TestSink(std::sync::Arc::clone(&buffer)));
    let dummy_child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .args(if cfg!(windows) {
            &["/C", "exit 0"][..]
        } else {
            &[]
        })
        .spawn()
        .unwrap();
    let mut state = AcpState::new("dsh", "E:\\AgentTerm", None, None);
    state.snapshot.cli_session_id = Some("sess_close".into());
    let handle = AcpSessionHandle {
        info: crate::sessions::SessionInfo {
            id: "acp-close-flush".into(),
            tool_id: "dsh".into(),
            tool_name: "DeepSeek Harness".into(),
            project_path: r"E:\AgentTerm".into(),
            title: None,
            cli_session_id: Some("sess_close".into()),
        },
        #[cfg(unix)]
        pgid: None,
        #[cfg(windows)]
        job: None,
        child: std::sync::Arc::new(std::sync::Mutex::new(dummy_child)),
        resource_started_at: None,
        writer,
        state: std::sync::Arc::new(std::sync::Mutex::new(state)),
        closed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        emit_warning: std::sync::Mutex::new(AcpEmitWarningThrottle::default()),
        stop_reason: std::sync::Arc::new(std::sync::Mutex::new(None)),
    };
    handle.terminate().unwrap();
    let written = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
    assert!(
        written.contains("\"session/close\"") && written.contains("sess_close"),
        "the close frame must reach the child stdin before the kill: {written}"
    );
}
