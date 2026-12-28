use super::*;
use std::path::Path;
use std::time::Duration;

#[test]
#[ignore = "requires real Claude Code and an isolated Messages fixture"]
fn native_claude_resume() {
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
    let output = run_claude(&binary, &project, args, "agentterm-claude-first", &session).unwrap();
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
    let output = run_claude(&binary, &project, args, "agentterm-claude-resume", &session).unwrap();
    assert!(
        output.contains("AT-CLAUDE-CONTEXT-RESTORED"),
        "resumed response missing"
    );
    println!("Claude verified the original project transcript and resumed the same conversation");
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
