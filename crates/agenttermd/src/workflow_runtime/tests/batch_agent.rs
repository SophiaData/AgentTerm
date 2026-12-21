use crate::workflow_runtime::{self as runtime, now_millis};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn batch_agent_is_launched_through_cmd_with_arguments() {
    let root = std::env::temp_dir().join(format!("agentterm batch agent {}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let script = root.join("agent.cmd");
    fs::write(
        &script,
        "@echo off\r\n>result.txt echo %~1\r\n>args.txt echo %*\r\n",
    )
    .unwrap();
    let resolved = runtime::resolve_program(script.as_os_str().to_os_string());
    let status = Command::new(resolved.program)
        .args(resolved.prefix_args)
        .arg("hello world")
        .arg("second")
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        fs::read_to_string(root.join("result.txt"))
            .unwrap()
            .trim()
            .ends_with("hello world")
    );
    assert!(
        fs::read_to_string(root.join("args.txt"))
            .unwrap()
            .contains("second")
    );
}

#[test]
fn batch_agent_prompt_is_not_interpreted_by_cmd() {
    use std::process::Stdio;

    let _env_lock = runtime::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-batch-injection-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&root).unwrap();
    let script = root.join("agent.cmd");
    let output = root.join("prompt.txt");
    let escaped_output = output.to_string_lossy();
    fs::write(
        &script,
        format!(
            "@echo off\r\n\"{}\" --version >nul 2>nul\r\n\"{}\\System32\\findstr.exe\" \"^\" > \"{}\"\r\n",
            std::env::current_exe().unwrap().display(),
            std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()),
            escaped_output
        ),
    )
    .unwrap();
    let binary = std::env::var_os("AGENTTERM_CODER_BIN");
    let args = std::env::var_os("AGENTTERM_CODER_ARGS_JSON");
    let coder_args = std::env::var_os("AGENTTERM_CODER_ARGS_JSON");
    unsafe {
        std::env::set_var("AGENTTERM_CODER_BIN", &script);
        std::env::set_var("AGENTTERM_CODER_ARGS_JSON", "[]");
    }
    let resolved = runtime::resolve_program(script.as_os_str().to_os_string());
    assert!(resolved.batch_wrapper);
    let mut command = Command::new(resolved.program);
    command
        .args(resolved.prefix_args)
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let prompt = "fix & echo injected | calc ^ %TEMP% > escaped";
    let input = format!("{prompt}\r\n");
    let mut child =
        crate::process::ManagedChild::spawn_with_input(&mut command, Some(input.as_bytes()))
            .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && child.try_wait().unwrap().is_none() {
        thread::sleep(Duration::from_millis(20));
    }
    drop(child);
    let written = fs::read_to_string(&output).unwrap();
    assert!(written.trim().contains(prompt), "{written:?}");
    assert!(!root.join("injected").exists());
    unsafe {
        match binary {
            Some(value) => std::env::set_var("AGENTTERM_CODER_BIN", value),
            None => std::env::remove_var("AGENTTERM_CODER_BIN"),
        }
        match args.or(coder_args) {
            Some(value) => std::env::set_var("AGENTTERM_CODER_ARGS_JSON", value),
            None => std::env::remove_var("AGENTTERM_CODER_ARGS_JSON"),
        }
    }
}
