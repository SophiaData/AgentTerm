use super::*;
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires real Claude Code and an isolated Messages fixture"]
fn native_claude_pty_resume() {
    let project = PathBuf::from(std::env::var_os("AGENTTERM_CLAUDE_PROBE_PROJECT").unwrap())
        .canonicalize()
        .unwrap();
    let binary = PathBuf::from(std::env::var_os("AGENTTERM_CLAUDE_PROBE_BINARY").unwrap());
    let history_path = project.parent().unwrap().join("session-history.jsonl");
    let history = SessionHistory::configure(history_path.clone()).unwrap();
    let (session, args) = build_tool_launch_args("claude", vec![], None, false).unwrap();
    let session = session.unwrap();
    let project_path = project.to_string_lossy().into_owned();
    let start = now_ms();
    history
        .record_start(SessionRecord {
            id: "claude-probe-first".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: project_path.clone(),
            title: None,
            cli_session_id: Some(session.clone()),
            started_at_ms: start,
            ended_at_ms: None,
            exit_reason: None,
            output_bytes: None,
        })
        .unwrap();
    let output = run_claude(&binary, &project, args, "agentterm-claude-first").unwrap();
    assert!(
        output.contains("AT-CLAUDE-FIRST-OK"),
        "initial response missing"
    );
    history
        .record_end("claude-probe-first", now_ms(), Some("exited".into()), None)
        .unwrap();
    let manager = SessionManager::default();
    manager.configure_history(history_path).unwrap();
    let records = manager.list_history().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].cli_session_id.as_deref(), Some(session.as_str()));
    assert!(
        manager
            .reserve_start("wrong-project", "claude", "unrelated", Some(&session))
            .is_err()
    );
    let _reservation = manager
        .reserve_start(
            "claude-probe-resume",
            "claude",
            &project_path,
            Some(&session),
        )
        .unwrap();
    let (resumed, args) = build_tool_launch_args("claude", vec![], Some(&session), true).unwrap();
    assert_eq!(resumed.as_deref(), Some(session.as_str()));
    let output = run_claude(&binary, &project, args, "agentterm-claude-resume").unwrap();
    assert!(
        output.contains("AT-CLAUDE-CONTEXT-RESTORED"),
        "resumed response missing"
    );
    println!(
        "Claude verified the original project transcript and resumed the same conversation via PTY"
    );
}

fn run_claude(
    binary: &Path,
    project: &Path,
    mut args: Vec<String>,
    prompt: &str,
) -> Result<String, String> {
    // PTY transport and session identity use the same helpers as the desktop.
    // Print mode keeps this test independent of interactive onboarding screens.
    args.extend(
        [
            "--bare",
            "--print",
            "--model",
            "claude-sonnet-4-6",
            "--strict-mcp-config",
            "--disallowed-tools=Bash,Read,Write,Edit,Glob,Grep,WebFetch,WebSearch",
            "--",
            prompt,
        ]
        .into_iter()
        .map(str::to_owned),
    );
    let SpawnedPty {
        master,
        mut child,
        mut reader,
        writer,
        #[cfg(windows)]
        job,
    } = spawn_pty(binary, project, 30, 100, &args, &[])?;
    drop(writer);
    #[cfg(unix)]
    let pgid = master.process_group_leader();
    let (send, receive) = mpsc::sync_channel(1);
    let drain = std::thread::spawn(move || {
        let mut output = Vec::new();
        let mut buf = [0; 4096];
        while let Ok(size) = reader.read(&mut buf) {
            if size == 0 {
                break;
            }
            if output.len() + size <= 256 * 1024 {
                output.extend_from_slice(&buf[..size]);
            }
        }
        let _ = send.send(output);
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            Ok(None) => break Err("Claude print turn timed out".to_string()),
            Err(_) => break Err("Claude process state unavailable".to_string()),
        }
    };
    if status.is_err() {
        let _ = terminate_child(child.as_mut());
        let _ = child.wait();
    }
    #[cfg(unix)]
    kill_process_group(pgid);
    #[cfg(windows)]
    drop(job);
    drop(master);
    let output = receive
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "Claude PTY did not close")?;
    drain.join().map_err(|_| "Claude PTY reader failed")?;
    let rendered = String::from_utf8_lossy(&output);
    if let Err(error) = &status {
        return Err(format!("{error} ({})", classify_output(&rendered)));
    }
    if !status?.success() {
        return Err("Claude print turn returned a nonzero exit status".into());
    }
    Ok(rendered.into_owned())
}

fn classify_output(rendered: &str) -> &'static str {
    if rendered.contains("AT-CLAUDE-") {
        "model output present"
    } else if rendered.is_empty() {
        "no PTY output"
    } else if rendered.contains("Error") || rendered.contains("error") {
        "CLI error present"
    } else {
        "PTY output without model result"
    }
}
