use super::*;
use std::path::Path;
use std::time::Duration;

#[test]
#[ignore = "requires real Claude Code and an isolated Messages fixture"]
fn native_claude_resume() {
    verify_claude_resume(false);
}

#[test]
#[ignore = "requires real Claude Code and an isolated interactive Messages fixture"]
fn native_claude_interactive_resume() {
    verify_claude_resume(true);
}

fn verify_claude_resume(interactive: bool) {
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
    let output = if interactive {
        run_interactive_claude(
            &binary,
            &project,
            args,
            "agentterm-claude-first",
            "AT-CLAUDE-FIRST-OK",
        )
    } else {
        run_claude(&binary, &project, args, "agentterm-claude-first", &session)
    }
    .unwrap();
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
    let output = if interactive {
        run_interactive_claude(
            &binary,
            &project,
            args,
            "agentterm-claude-resume",
            "AT-CLAUDE-CONTEXT-RESTORED",
        )
    } else {
        run_claude(&binary, &project, args, "agentterm-claude-resume", &session)
    }
    .unwrap();
    assert!(
        output.contains("AT-CLAUDE-CONTEXT-RESTORED"),
        "resumed response missing"
    );
    println!("Claude verified the original project transcript and resumed the same conversation");
}

fn run_interactive_claude(
    binary: &Path,
    project: &Path,
    mut args: Vec<String>,
    prompt: &str,
    answer: &str,
) -> Result<String, String> {
    use std::time::Instant;
    args.extend(
        [
            "--model",
            "claude-sonnet-4-6",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--tools",
            "",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    let mut pty = spawn_pty(binary, project, 42, 130, &args, &[])?;
    #[cfg(unix)]
    let pgid = pty.master.process_group_leader();
    let (send, receive) = mpsc::sync_channel(64);
    let mut reader = pty.reader;
    let drain = std::thread::spawn(move || {
        let mut data = [0; 8192];
        let mut decoder = Utf8Stream::default();
        while let Ok(n) = reader.read(&mut data) {
            if n == 0 || send.send(decoder.push(&data[..n])).is_err() {
                break;
            }
        }
    });
    let result = (|| {
        let mut output = String::new();
        let mut screen = String::new();
        let mut ansi = 0;
        let mut answers_sent = 0;
        let mut wait_for = |writer: &mut dyn std::io::Write,
                            markers: &[&str]|
         -> Result<String, String> {
            let deadline = Instant::now() + Duration::from_secs(35);
            while Instant::now() < deadline {
                match receive.recv_timeout(Duration::from_millis(100)) {
                    Ok(text) => {
                        output.push_str(&text);
                        append_terminal_text(&mut screen, &mut ansi, &text);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if output.len() > 512 * 1024 {
                    return Err("Claude PTY output limit reached".into());
                }
                // The desktop xterm answers terminal capability and cursor queries.
                // Provide the same minimum responses when the probe owns the PTY.
                for (query, response) in [
                    ("\x1b[6n", "\x1b[1;1R"),
                    ("\x1b[c", "\x1b[?1;2c"),
                    ("\x1b[>c", "\x1b[>0;0;0c"),
                ] {
                    while let Some(index) = output.find(query) {
                        output.replace_range(index..index + query.len(), "");
                        writer
                            .write_all(response.as_bytes())
                            .map_err(|error| error.to_string())?;
                        answers_sent += 1;
                    }
                }
                for marker in markers {
                    if screen.contains(marker) {
                        if *marker == "enter to confirm"
                            && !(screen.contains("Trust this folder?")
                                && screen.contains("No, exit"))
                        {
                            continue;
                        }
                        output.clear();
                        screen.clear();
                        return Ok((*marker).into());
                    }
                }
            }
            let markers_seen: Vec<_> = [
                "Welcome",
                "Claude Code",
                "onboarding",
                "Choose",
                "theme",
                "Login",
                "Sign in",
                "API key",
                "API Key",
                "trust",
                "Safety",
                "Continue",
                "Press Enter",
                "permission",
                "unknown option",
                "error",
                "shortcuts",
                "help",
            ]
            .into_iter()
            .filter(|marker| screen.contains(marker))
            .collect();
            Err(format!(
                "Claude PTY did not reach {markers:?}. Output bytes: {}, terminal replies: {answers_sent}, screen markers: {markers_seen:?}",
                output.len(),
            ))
        };
        let ready = wait_for(
            pty.writer.as_mut(),
            &[
                "enter to confirm",
                "bypass permissions",
                "for shortcuts",
                "for help",
                "? for",
                "Try \"",
            ],
        )?;
        if ready == "enter to confirm" {
            // This directory is a synthetic test fixture with no user files.
            // The pinned CLI opens directory trust on No, followed by Yes.
            pty.writer
                .write_all(b"\x1b[B")
                .map_err(|error| error.to_string())?;
            std::thread::sleep(Duration::from_millis(120));
            pty.writer
                .write_all(b"\r")
                .map_err(|error| error.to_string())?;
            wait_for(
                pty.writer.as_mut(),
                &["for shortcuts", "for help", "? for", "Try \""],
            )?;
        } else if ready == "bypass permissions" {
            return Err("Unexpected Claude permission policy".into());
        }
        pty.writer
            .write_all(prompt.as_bytes())
            .map_err(|error| error.to_string())?;
        std::thread::sleep(Duration::from_millis(160));
        pty.writer
            .write_all(b"\r")
            .map_err(|error| error.to_string())?;
        pty.writer.flush().map_err(|error| error.to_string())?;
        wait_for(pty.writer.as_mut(), &[answer])?;
        std::thread::sleep(Duration::from_millis(700));
        // Let Claude flush its native transcript through the normal exit path.
        pty.writer
            .write_all(b"\x04")
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = receive.recv_timeout(Duration::from_millis(100));
            if let Some(status) = pty.child.try_wait().map_err(|error| error.to_string())? {
                return if status.success() {
                    Ok(answer.to_owned())
                } else {
                    Err("Claude exited unsuccessfully".into())
                };
            }
        }
        Err("Claude interactive exit was not confirmed".into())
    })();
    let stopped = terminate_child(pty.child.as_mut());
    #[cfg(unix)]
    kill_process_group(pgid);
    #[cfg(windows)]
    drop(pty.job.take());
    drop(pty.writer);
    drop(pty.master);
    drop(receive);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !drain.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !drain.is_finished() {
        return Err("Claude PTY output did not close".into());
    }
    drain.join().map_err(|_| "Claude reader failed")?;
    stopped?;
    if pty
        .child
        .try_wait()
        .map_err(|error| error.to_string())?
        .is_none()
    {
        return Err("Claude PTY process did not stop".into());
    }
    result
}

fn append_terminal_text(screen: &mut String, escape: &mut u8, chunk: &str) {
    for character in chunk.chars() {
        *escape = match (*escape, character) {
            (0, '\x1b') => 1,
            (1, '[') => 2,
            (1, ']') => 3,
            (2, '\x40'..='\x7e') | (3, '\x07') | (4, '\\') | (1, _) => 0,
            (3, '\x1b') => 4,
            (0, printable) => {
                if !printable.is_control() {
                    screen.push(printable);
                }
                0
            }
            (state, _) => state,
        };
    }
}

fn run_claude(
    binary: &Path,
    project: &Path,
    mut args: Vec<String>,
    prompt: &str,
    session: &str,
) -> Result<String, String> {
    args.extend(
        [
            "--bare",
            "--print",
            "--output-format",
            "json",
            "--model",
            "claude-sonnet-4-6",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--disable-slash-commands",
            "--tools",
            "",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    let output = crate::task_process::run(
        crate::task_process::ProcessSpec {
            binary: binary.to_path_buf(),
            args,
            cwd: strip_windows_verbatim(project),
            input: prompt.as_bytes().to_vec(),
        },
        Duration::from_secs(30),
    )
    .map_err(|error| format!("Claude print process: {error:?}"))?;
    let envelope: serde_json::Value =
        serde_json::from_slice(&output).map_err(|_| "Claude output was not a JSON result")?;
    if envelope["type"] != "result"
        || envelope["subtype"] != "success"
        || envelope["is_error"] != false
        || envelope["session_id"] != session
    {
        return Err("Claude did not return a successful result envelope".into());
    }
    envelope["result"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Claude output had no text result".into())
}
