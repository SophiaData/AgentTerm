use super::{
    REVIEW_OUTPUT_LIMIT, now_millis, parse_retry_after_ms, parse_review_envelope,
    read_bounded_tail, read_gate_request,
};
use agentterm_core::automation::{InterjectionMode, ReviewDecision, WorkflowInterjectRequest};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn retry_after_header_seconds_are_parsed_into_milliseconds() {
    assert_eq!(
        parse_retry_after_ms("HTTP 429 retry-after: 12"),
        Some(12_000)
    );
    assert_eq!(
        parse_retry_after_ms("rate limit; try again in 45 seconds"),
        Some(45_000)
    );
    assert_eq!(parse_retry_after_ms("429 too many requests"), None);
}

#[test]
fn reviewer_output_requires_a_strong_decision_and_summary() {
    let parsed =
        parse_review_envelope("result:\n{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"补测试\"}")
            .unwrap();
    assert_eq!(parsed.0, ReviewDecision::RequestChanges);
    assert_eq!(parsed.1, "补测试");
    assert!(parse_review_envelope("looks good").is_err());
    assert!(
        parse_review_envelope("{\"decision\":\"APPROVE\",\"summary\":\"ok\",\"extra\":true}")
            .is_err()
    );
    assert_eq!(
        parse_review_envelope("\u{1b}[32m{\"decision\":\"APPROVE\",\"summary\":\"ansi\"}\u{1b}[0m")
            .unwrap(),
        (ReviewDecision::Approve, "ansi".into())
    );
    assert_eq!(
        parse_review_envelope(
            "{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"old\"}\n\
             {\"decision\":\"APPROVE\",\"summary\":\"latest\"}"
        )
        .unwrap(),
        (ReviewDecision::Approve, "latest".into())
    );
}

#[test]
fn bounded_output_keeps_the_tail_json() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-review-tail-{}-{}.log",
        std::process::id(),
        now_millis()
    ));
    let suffix = "{\"decision\":\"APPROVE\",\"summary\":\"tail\"}";
    fs::write(&path, format!("{}{}", "x".repeat(80 * 1024), suffix)).unwrap();
    let output = read_bounded_tail(&path, REVIEW_OUTPUT_LIMIT).unwrap();
    assert!(output.ends_with(suffix));
    let _ = fs::remove_file(path);
}

#[test]
fn approval_gate_request_is_bounded_and_control_sequences_are_stripped() {
    let directory = std::env::temp_dir().join(format!(
        "agentterm-gate-request-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("request-1.json"),
        serde_json::to_vec(&serde_json::json!({
            "actionType": "git_push",
            "command": "git push origin \u{1b}[31mmain\u{1b}[0m"
        }))
        .unwrap(),
    )
    .unwrap();
    let (request, file) = read_gate_request(&directory).unwrap();
    assert_eq!(request.action_type, "git_push");
    assert_eq!(request.command, "git push origin main");
    assert_eq!(file, "request-1.json");
    let _ = fs::remove_file(directory.join(file));
    let _ = fs::remove_dir(directory);
}

#[cfg(windows)]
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
    let resolved = super::resolve_program(script.as_os_str().to_os_string());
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

#[cfg(windows)]
#[test]
fn batch_agent_prompt_is_not_interpreted_by_cmd() {
    use std::process::Stdio;

    let _env_lock = super::TEST_ENV_LOCK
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
    let resolved = super::resolve_program(script.as_os_str().to_os_string());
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

#[test]
fn real_review_loop_pauses_after_three_request_changes_rounds() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-runtime-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("progress.txt"), "0\n").unwrap();
    git(&["add", "progress.txt"]);
    git(&["commit", "-m", "initial"]);
    let review_output = root.join("review.json");
    fs::write(
        &review_output,
        "{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"need changes\"}",
    )
    .unwrap();

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
    }
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            "@echo off\r\n\
             echo %AGENTTERM_LOOP_INDEX% >>progress.txt\r\n\
             git add progress.txt\r\n\
             git commit -m loop-%AGENTTERM_LOOP_INDEX%\r\n",
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            "@echo off\r\n\
             echo {\"decision\":\"REQUEST_CHANGES\",\"summary\":\"need changes\"}\r\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            "#!/bin/sh\n\
             set -eu\n\
             echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
             git add progress.txt\n\
             git commit -m \"loop $AGENTTERM_LOOP_INDEX\"\n",
        )
        .unwrap();
        let review_script = root.join("reviewer.sh");
        fs::write(
            &review_script,
            format!("#!/bin/sh\ncat '{}'\n", review_output.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &review_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![review_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-runtime-test",
    )
    .unwrap();
    let task = serde_json::json!({
        "task": {
            "id": "task-runtime",
            "projectId": project.canonicalize().unwrap().to_string_lossy(),
            "title": "真实审查回环",
            "status": "Todo",
            "maxReviewRounds": 3,
            "reviewRound": 0,
            "humanApproved": false,
            "activeAttemptId": null,
            "writerLeaseId": null,
            "createdAt": 1,
            "updatedAt": 1
        }
    });
    let response = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: task,
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-runtime-test",
    );
    assert!(response.error.is_none(), "{:?}", response.error);

    let deadline = Instant::now() + Duration::from_secs(25);
    let paused = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if snapshot
            .runs
            .iter()
            .any(|run| run.pause_reason.as_deref() == Some("MAX_LOOPS"))
        {
            break snapshot;
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(100));
    };
    board.shutdown();
    restore_env(previous);

    let run = paused.runs.first().unwrap();
    assert_eq!(run.current_loop, 3);
    assert_eq!(run.current_turns, 3);
    assert_eq!(run.pause_reason.as_deref(), Some("MAX_LOOPS"));
    assert!(paused.comms.iter().any(|comm| {
        comm.delivery_status == agentterm_core::automation::BotCommDeliveryStatus::Delivered
            && comm.edge_type == agentterm_core::automation::BotCommEdgeType::ReviewLoop
    }));
    assert_eq!(
        fs::read_dir(project.join(".agentterm").join("review"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        fs::read_dir(data.join("workflow-review")).unwrap().count(),
        0
    );
    assert_eq!(
        fs::read_dir(data.join("workflow-diagnostics"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn coder_rate_limit_backoff_counts_attempts_and_clears_after_success() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-rate-limit-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("progress.txt"), "0\n").unwrap();
    git(&["add", "progress.txt"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
    }
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            "@echo off\r\n\
             setlocal EnableDelayedExpansion\r\n\
             set attempt=0\r\n\
             if exist count.txt set /p attempt=<count.txt\r\n\
             set /a attempt=attempt+1\r\n\
             >count.txt echo !attempt!\r\n\
             if !attempt! leq 3 (\r\n\
               echo HTTP 429 too many requests retry-after: 1 1>&2\r\n\
               exit /b 1\r\n\
             )\r\n\
             echo %AGENTTERM_LOOP_INDEX%>>progress.txt\r\n\
             git add progress.txt\r\n\
             git commit -m \"coder after 429\" >NUL\r\n",
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            "@echo off\r\n\
             echo {\"decision\":\"APPROVE\",\"summary\":\"recovered after 429\"}\r\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            "#!/bin/sh\n\
             set -eu\n\
             attempt=0\n\
             if [ -f count.txt ]; then attempt=$(cat count.txt); fi\n\
             attempt=$((attempt + 1))\n\
             echo \"$attempt\" > count.txt\n\
             if [ \"$attempt\" -le 3 ]; then\n\
               echo \"HTTP 429 too many requests retry-after: 1\" >&2\n\
               exit 1\n\
             fi\n\
             echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
             git add progress.txt\n\
             git commit -m \"coder after 429\" >/dev/null\n",
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            "#!/bin/sh\n\
             printf '%s\\n' '{\"decision\":\"APPROVE\",\"summary\":\"recovered after 429\"}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-runtime-test",
    )
    .unwrap();
    let task = serde_json::json!({
        "task": {
            "id": "task-rate-limit",
            "projectId": project.canonicalize().unwrap().to_string_lossy(),
            "title": "429 退避与恢复",
            "status": "Todo",
            "maxReviewRounds": 3,
            "reviewRound": 0,
            "humanApproved": false,
            "activeAttemptId": null,
            "writerLeaseId": null,
            "createdAt": 1,
            "updatedAt": 1
        }
    });
    let response = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: task,
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-runtime-test",
    );
    assert!(response.error.is_none(), "{:?}", response.error);

    let deadline = Instant::now() + Duration::from_secs(45);
    let mut seen_attempts = std::collections::BTreeSet::new();
    let run = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        let runtime = board.runtime_status().unwrap();
        for limit in runtime.rate_limits {
            seen_attempts.insert(limit.attempts);
        }
        if let Some(run) = snapshot.runs.first()
            && run.status != agentterm_core::automation::WorkflowRunStatus::Running
        {
            break run.clone();
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    };
    let runtime_after = board.runtime_status().unwrap();
    board.shutdown();
    restore_env(previous);

    assert_eq!(
        run.status,
        agentterm_core::automation::WorkflowRunStatus::Done,
        "pause_reason={:?}",
        run.pause_reason
    );
    assert!(
        seen_attempts.contains(&1) && seen_attempts.contains(&2) && seen_attempts.contains(&3),
        "observed attempts: {seen_attempts:?}"
    );
    assert!(
        runtime_after.rate_limits.is_empty(),
        "successful coder turn clears the provider limit: {:?}",
        runtime_after.rate_limits
    );
}

#[test]
fn wait_worker_enforces_the_wall_clock_deadline() {
    let data = std::env::temp_dir().join(format!(
        "agentterm-wait-timeout-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&data).unwrap();
    let board = crate::rpc::BoardService::open_for_test(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-timeout-test",
    )
    .unwrap();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
    let child = Arc::new(Mutex::new(child));
    let key = crate::rpc::WorkerKey::new("timeout-test", 0, 0, crate::rpc::WorkerRole::Coder);
    board.register_worker(key.clone(), Arc::clone(&child));
    assert_eq!(board.runtime_status().unwrap().active_workers, 1);
    let started = Instant::now();
    let result = super::wait_worker(&board, &key, &child, now_millis().saturating_sub(1), None);
    assert!(matches!(result, super::WorkerWait::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        board.runtime_status().unwrap().active_workers,
        0,
        "a timed-out worker is terminated and unregistered"
    );
    board.shutdown();
}

fn backoff_fixture(
    root: &std::path::Path,
    label: &str,
) -> (
    crate::rpc::BoardService,
    agentterm_core::automation::WorkflowDispatchResult,
) {
    let project = root.join("project");
    let worktree = project.join("worktree");
    let data = root.join("data");
    fs::create_dir_all(&worktree).unwrap();
    fs::create_dir_all(&data).unwrap();
    let project = project.canonicalize().unwrap();
    let worktree = worktree.canonicalize().unwrap();
    let board = crate::rpc::BoardService::open_for_test_with_runtime(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-runtime-test",
        false,
    )
    .unwrap();
    let task_id = format!("task-{label}");
    let worktree_id = format!("worktree-{label}");
    let state = crate::rpc::new_state();
    let created = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": task_id,
                    "projectId": project.to_string_lossy(),
                    "title": "退避租约测试",
                    "status": "Todo",
                    "maxReviewRounds": 3,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &state,
        Some(&board),
        "daemon-runtime-test",
    );
    assert!(created.error.is_none(), "{:?}", created.error);
    let attached = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "attach".into(),
            method: protocol::BOARD_WORKTREE_ATTACH.into(),
            params: serde_json::json!({
                "worktree": {
                    "id": worktree_id,
                    "taskId": task_id,
                    "path": worktree.to_string_lossy(),
                    "branch": format!("agentterm/{label}"),
                    "writerLeaseId": null,
                    "archived": false
                }
            }),
        },
        &state,
        Some(&board),
        "daemon-runtime-test",
    );
    assert!(attached.error.is_none(), "{:?}", attached.error);
    let dispatched = board
        .dispatch_workflow(agentterm_core::automation::WorkflowDispatch {
            run_id: String::new(),
            issue_id: format!("issue-{label}"),
            task_id,
            worktree_id,
            daemon_instance_id: "daemon-runtime-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            child_pid: None,
            child_start_ts: None,
            now: now_millis(),
        })
        .unwrap();
    assert_eq!(dispatched.run.status.as_str(), "RUNNING");
    (board, dispatched)
}

fn backoff_context(
    board: &crate::rpc::BoardService,
    dispatched: &agentterm_core::automation::WorkflowDispatchResult,
) -> super::RunContext {
    super::RunContext {
        service: board.clone(),
        run_id: dispatched.run.id.clone(),
        task_id: dispatched.run.task_id.clone(),
        task_title: "退避租约测试".into(),
        issue_id: dispatched.run.issue_id.clone(),
        worktree_id: dispatched.run.worktree_id.clone().unwrap(),
        worktree_path: std::path::PathBuf::from("."),
        project_root: std::path::PathBuf::from("."),
        thread_id: "thread-backoff".into(),
        loop_index: dispatched.run.current_loop,
        lease_epoch: dispatched.lease.lease_epoch,
        started_at: dispatched.run.started_at,
        max_wall_secs: dispatched.run.max_wall_secs,
        initial_instruction: None,
    }
}

#[test]
fn rate_limit_backoff_wakes_for_elapsed_deadline_lease_loss_and_stop() {
    let root = std::env::temp_dir().join(format!(
        "agentterm-backoff-wait-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let (board, dispatched) = backoff_fixture(&root, "lease");
    let context = backoff_context(&board, &dispatched);
    let epoch = context.lease_epoch;
    // Deadline already reached: do not sleep at all.
    let exit = super::wait_rate_limit_backoff(
        &board,
        &context,
        epoch,
        now_millis().saturating_add(60_000),
        now_millis().saturating_sub(1),
    );
    assert!(matches!(exit, super::BackoffExit::WallDeadline));
    // Normal retry window elapses quickly without a long blocking sleep.
    let started = Instant::now();
    let retry_at = now_millis().saturating_add(200);
    let exit = super::wait_rate_limit_backoff(
        &board,
        &context,
        epoch,
        retry_at,
        now_millis().saturating_add(60_000),
    );
    assert!(matches!(exit, super::BackoffExit::Elapsed));
    assert!(started.elapsed() < Duration::from_secs(3));

    // A pause/takeover while waiting must abort the wait, not respawn later.
    let worker_board = board.clone();
    let worker = thread::spawn(move || {
        super::wait_rate_limit_backoff(
            &worker_board,
            &context,
            epoch,
            now_millis().saturating_add(60_000),
            now_millis().saturating_add(120_000),
        )
    });
    thread::sleep(Duration::from_millis(120));
    board
        .pause_workflow(dispatched.run.id.clone(), epoch, "TEST_TAKEOVER".into())
        .unwrap();
    let started = Instant::now();
    let exit = worker.join().unwrap();
    assert!(matches!(exit, super::BackoffExit::LeaseLost));
    assert!(started.elapsed() < Duration::from_secs(3));
    board.shutdown();

    // Shutdown during a long window returns promptly instead of sleeping it out.
    let (board, dispatched) = backoff_fixture(&root, "stop");
    let context = backoff_context(&board, &dispatched);
    let epoch = context.lease_epoch;
    let worker_board = board.clone();
    let worker = thread::spawn(move || {
        super::wait_rate_limit_backoff(
            &worker_board,
            &context,
            epoch,
            now_millis().saturating_add(60_000),
            now_millis().saturating_add(120_000),
        )
    });
    thread::sleep(Duration::from_millis(120));
    let started = Instant::now();
    board.shutdown();
    let exit = worker.join().unwrap();
    assert!(matches!(exit, super::BackoffExit::Stopping));
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn interrupt_and_steer_terminates_worker_and_restarts_the_same_run() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-interrupt-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("README.md"), "initial\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
    }
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            format!(
                "@echo off\r\n\
                 if exist \"{marker}\" goto second\r\n\
                 echo first>\"{marker}\"\r\n\
                 ping -n 30 127.0.0.1 >NUL\r\n\
                 exit /b 0\r\n\
                 :second\r\n\
                 echo restarted>\"{restarted}\"\r\n\
                 echo redirected>>redirection.txt\r\n\
                 git add .\r\n\
                 git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m restarted\r\n\
                 exit /b 0\r\n",
                marker = root.join("first.marker").display(),
                restarted = root.join("restarted.txt").display(),
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            "@echo off\r\n\
             echo {\"decision\":\"APPROVE\",\"summary\":\"restarted\"}\r\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 if [ -f '{marker}' ]; then\n\
                   echo restarted > '{restarted}'\n\
                   echo redirected >> redirection.txt\n\
                   git add .\n\
                   git -c user.email=agentterm@example.test -c user.name='AgentTerm Test' commit -m restarted\n\
                   exit 0\n\
                 fi\n\
                 echo first > '{marker}'\n\
                 sleep 30\n",
                marker = root.join("first.marker").display(),
                restarted = root.join("restarted.txt").display(),
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            "#!/bin/sh\n\
             echo '{\"decision\":\"APPROVE\",\"summary\":\"restarted\"}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-interrupt-test",
    )
    .unwrap();
    let response = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": "task-interrupt",
                    "projectId": project.canonicalize().unwrap().to_string_lossy(),
                    "title": "中断后重拉",
                    "status": "Todo",
                    "maxReviewRounds": 1,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-interrupt-test",
    );
    assert!(response.error.is_none(), "{:?}", response.error);

    let deadline = Instant::now() + Duration::from_secs(15);
    let run_id = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if let Some(run) = snapshot
            .runs
            .iter()
            .find(|run| run.status == agentterm_core::automation::WorkflowRunStatus::Running)
            && root.join("first.marker").is_file()
        {
            break run.id.clone();
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    };
    thread::sleep(Duration::from_millis(150));
    let interrupted = board
        .interject_workflow(WorkflowInterjectRequest {
            run_id: run_id.clone(),
            instruction: "停止旧 Worker 并继续完成当前任务".into(),
            mode: InterjectionMode::InterruptAndSteer,
            idempotency_key: "runtime-interrupt-1".into(),
            lease_epoch: 0,
            now: 0,
        })
        .unwrap();
    assert!(interrupted.created);
    assert!(interrupted.worker_pid.is_some());

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if root.join("restarted.txt").is_file()
            && snapshot.runs.iter().any(|run| {
                run.id == run_id
                    && run.status == agentterm_core::automation::WorkflowRunStatus::Done
            })
        {
            break;
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    }
    let snapshot = board
        .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
        .unwrap();
    assert!(snapshot.comms.iter().any(
        |comm| comm.edge_type == agentterm_core::automation::BotCommEdgeType::Interjection
    ));
    board.shutdown();
    restore_env(previous);
}

#[test]
fn high_risk_worker_command_waits_for_approval_and_resumes_after_decision() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-approval-e2e-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("README.md"), "initial\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
        "AGENTTERM_APPROVAL_GATE_BIN",
    ]
    .map(|key| (key, std::env::var_os(key)));
    let gate_script = root.join(if cfg!(windows) { "gate.cmd" } else { "gate.sh" });
    #[cfg(windows)]
    {
        fs::write(
            &gate_script,
            format!(
                "@echo off\r\n\"{}\" --exact approval_gate::tests::helper --nocapture -- %*\r\n",
                std::env::current_exe().unwrap().display()
            ),
        )
        .unwrap();
    }
    #[cfg(not(windows))]
    {
        fs::write(
            &gate_script,
            format!(
                "#!/bin/sh\nexec '{}' --exact approval_gate::tests::helper --nocapture -- \"$@\"\n",
                std::env::current_exe().unwrap().display()
            ),
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&gate_script).unwrap().permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&gate_script, permissions).unwrap();
        }
    }
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
        std::env::set_var("AGENTTERM_APPROVAL_GATE_BIN", &gate_script);
    }
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        let marker = root.join("pushed.txt");
        fs::write(
            &coder_script,
            format!(
                "@echo off\r\n\
                 if not exist push.marker goto approval\r\n\
                 echo pushed>\"{marker}\"\r\n\
                 git add .\r\n\
                 git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m approved\r\n\
                 exit /b 0\r\n\
                 :approval\r\n\
                 echo requested>push.marker\r\n\
                 git push origin main\r\n\
                 exit /b 0\r\n",
                marker = marker.display()
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            "@echo off\r\n\
             echo {\"decision\":\"APPROVE\",\"summary\":\"approved\"}\r\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        let marker = root.join("pushed.txt");
        fs::write(
            &coder_script,
            format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 if [ ! -f push.marker ]; then\n\
                   touch push.marker\n\
                   git push origin main\n\
                   exit 0\n\
                 fi\n\
                 echo pushed > '{}'\n\
                 git add .\n\
                 git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m approved\n",
                marker.display()
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            "#!/bin/sh\n\
             echo '{\"decision\":\"APPROVE\",\"summary\":\"approved\"}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-approval-e2e",
    )
    .unwrap();
    let response = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": "task-approval-e2e",
                    "projectId": project.canonicalize().unwrap().to_string_lossy(),
                    "title": "审批后推送",
                    "status": "Todo",
                    "maxReviewRounds": 1,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-approval-e2e",
    );
    assert!(response.error.is_none(), "{:?}", response.error);

    let deadline = Instant::now() + Duration::from_secs(15);
    let pending = loop {
        let inbox = board.inbox_snapshot().unwrap();
        if let Some(approval) = inbox.approvals.first().cloned() {
            break approval;
        }
        assert!(Instant::now() < deadline, "{inbox:?}");
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(pending.action_type, "git_push");
    assert!(pending.command.contains("git push origin main"));
    assert!(!root.join("pushed.txt").exists());

    let approved = board
        .decide_action_approval(agentterm_core::automation::ApprovalDecisionRequest {
            approval_id: pending.approval_id.clone(),
            approve: true,
            lease_epoch: pending.lease_epoch,
            idempotency_key: "approve-e2e".into(),
            decided_by: "HUMAN".into(),
            now: 0,
        })
        .unwrap();
    assert_eq!(
        approved.run.status,
        agentterm_core::automation::WorkflowRunStatus::Running
    );

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if root.join("pushed.txt").is_file()
            && snapshot
                .runs
                .iter()
                .any(|run| run.status == agentterm_core::automation::WorkflowRunStatus::Done)
        {
            break;
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    }
    board.shutdown();
    restore_env(previous);
}

fn restore_env<const N: usize>(previous: [(&str, Option<std::ffi::OsString>); N]) {
    for (key, value) in previous {
        unsafe {
            if let Some(value) = value {
                std::env::set_var(key, value);
            } else {
                std::env::remove_var(key);
            }
        }
    }
}

#[test]
fn unattended_autopilot_runs_fail_closed_without_an_approval_gate() {
    let error = match super::ApprovalGate::require_unattended_gate(
        "autopilot:task-1:1700000000000",
        None,
    ) {
        Err(error) => error,
        Ok(_) => panic!("an unattended Autopilot run without a gate must be refused"),
    };
    assert!(error.contains("无人值守"), "{error}");
    assert!(error.contains("已拒绝启动 Coder"), "{error}");

    // Leading whitespace must not be used to slip past the unattended marker.
    assert!(super::ApprovalGate::require_unattended_gate("  autopilot:task-1:1", None).is_err());

    // The marker is matched ASCII case-insensitively.
    for issue_id in [
        "Autopilot:task-1:1",
        "AUTOPILOT:task-1:2",
        "  aUtOpIlOt:task-1:3",
    ] {
        assert!(
            super::ApprovalGate::require_unattended_gate(issue_id, None).is_err(),
            "{issue_id}"
        );
    }

    // Human-driven runs and approved-action restarts keep the previous
    // best-effort gate behavior.
    assert!(super::ApprovalGate::require_unattended_gate("issue-1", None).is_ok());
    assert!(super::ApprovalGate::require_unattended_gate("issue-autopilot:1", None).is_ok());
}

#[test]
fn unattended_coder_env_strips_publish_credentials_and_keeps_other_variables() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let credentials = [
        ("GH_TOKEN", "gh-secret"),
        ("npm_token", "npm-secret"),
        ("NODE_AUTH_TOKEN", "node-auth-secret"),
        ("NPM_CONFIG__AUTH", "npm-auth-secret"),
        ("NPM_CONFIG__AUTHTOKEN", "npm-authtoken-secret"),
        (
            "NPM_CONFIG_//registry.npmjs.org/:_AUTHTOKEN",
            "npm-scoped-secret",
        ),
        ("NPM_CONFIG_//registry.npmjs.org/:_AUTH", "npm-scoped-auth"),
        ("AWS_SECRET_ACCESS_KEY", "aws-secret"),
        ("AZURE_CLIENT_SECRET", "azure-secret"),
        ("GOOGLE_APPLICATION_CREDENTIALS", "google-secret"),
        ("GOOGLE_OAUTH_ACCESS_TOKEN", "google-oauth-secret"),
        ("CLOUDSDK_AUTH_ACCESS_TOKEN", "cloudsdk-secret"),
        (
            "CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE",
            "cloudsdk-credential-file",
        ),
        ("TWINE_PASSWORD", "twine-secret"),
        ("PYPI_API_TOKEN", "pypi-secret"),
        ("DOCKER_AUTH_CONFIG", "docker-secret"),
        ("CARGO_REGISTRY_TOKEN", "cargo-secret"),
        ("CARGO_REGISTRIES_CRATES_IO_TOKEN", "cargo-crates-secret"),
        ("GIT_ASKPASS", "git-askpass"),
        ("GITLAB_TOKEN", "gitlab-secret"),
        ("GL_TOKEN", "gl-secret"),
    ];
    let config = [
        ("NPM_CONFIG_REGISTRY", "https://registry.npmjs.org/"),
        ("NPM_CONFIG_PROXY", "http://proxy.invalid:8080"),
        ("NPM_CONFIG_HTTPS_PROXY", "http://proxy.invalid:8080"),
        ("NPM_CONFIG_CACHE", "/tmp/npm-cache"),
        ("NPM_CONFIG_CAFILE", "/tmp/ca.pem"),
        ("GOOGLE_CLOUD_PROJECT", "demo-project"),
        ("GOOGLE_API_KEY", "google-api-project-key"),
        ("CARGO_REGISTRIES_CRATES_IO_PROTOCOL", "sparse"),
        ("CLOUDSDK_CORE_PROJECT", "demo-project"),
    ];
    let benign = "AGENTTERM_SANITIZE_TEST_BENIGN";
    let mut previous = Vec::new();
    for (key, value) in credentials
        .iter()
        .copied()
        .chain(config.iter().copied())
        .chain([(benign, "keep")])
    {
        previous.push((key, std::env::var_os(key)));
        unsafe { std::env::set_var(key, value) };
    }

    let mut command = Command::new("cmd");
    super::apply_unattended_env_sanitization(&mut command);
    let envs = command
        .get_envs()
        .map(|(key, value)| {
            (
                key.to_string_lossy().to_ascii_uppercase(),
                value.map(|value| value.to_string_lossy().into_owned()),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    for (key, _) in credentials {
        assert_eq!(
            envs.get(&key.to_ascii_uppercase()),
            Some(&None),
            "{key} must be removed from the unattended Coder child environment"
        );
    }
    for (key, value) in config {
        assert!(
            !envs.contains_key(&key.to_ascii_uppercase()),
            "{key} is ordinary tool configuration and must stay inherited"
        );
        assert_eq!(
            std::env::var(key).ok().as_deref(),
            Some(value),
            "{key} must keep its value in the parent environment"
        );
    }
    assert_eq!(
        envs.get("GIT_TERMINAL_PROMPT")
            .and_then(|value| value.as_deref()),
        Some("0")
    );
    assert!(
        !envs.contains_key(benign),
        "variables outside the credential list must stay inherited"
    );

    for (key, value) in previous {
        unsafe {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }

    assert!(super::is_unattended_issue("autopilot:task-1:1"));
    assert!(super::is_unattended_issue("  AuToPiLoT:task-1:1"));
    assert!(!super::is_unattended_issue("issue-1"));
}

#[test]
fn unattended_reviewer_spawn_strips_publish_credentials_and_keeps_other_variables() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-reviewer-env-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let snapshot = root.join("snapshot");
    fs::create_dir_all(&snapshot).unwrap();
    let output_path = root.join("review-output.txt");
    let stderr_path = root.join("review-stderr.txt");
    let (board, dispatched) = backoff_fixture(&root, "reviewer-env");
    let mut context = backoff_context(&board, &dispatched);
    context.issue_id = "autopilot:reviewer-env".into();

    let previous = [
        "AGENTTERM_REVIEWER_BIN",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "GH_TOKEN",
        "NPM_TOKEN",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "NPM_CONFIG_REGISTRY",
        "GOOGLE_CLOUD_PROJECT",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("GH_TOKEN", "reviewer-gh-secret");
        std::env::set_var("NPM_TOKEN", "reviewer-npm-secret");
        std::env::set_var("GOOGLE_APPLICATION_CREDENTIALS", "reviewer-google.json");
        std::env::set_var("NPM_CONFIG_REGISTRY", "https://registry.npmjs.org/");
        std::env::set_var("GOOGLE_CLOUD_PROJECT", "demo-project");
    }
    #[cfg(windows)]
    {
        let script = root.join("dump-env.cmd");
        fs::write(&script, "@echo off\r\nset\r\n").unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_REVIEWER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
        }
    }
    #[cfg(not(windows))]
    {
        unsafe {
            std::env::set_var("AGENTTERM_REVIEWER_BIN", "/bin/sh");
            std::env::set_var("AGENTTERM_REVIEWER_ARGS_JSON", "[\"-c\",\"env\"]");
        }
    }

    let mut child = super::spawn_reviewer(
        &context,
        &snapshot,
        &output_path,
        &stderr_path,
        1,
        context.lease_epoch,
        0,
    )
    .expect("the unattended reviewer must spawn");
    let status = child.wait().unwrap();
    assert!(status.success(), "reviewer env dump failed: {status:?}");
    let output = String::from_utf8_lossy(&fs::read(&output_path).unwrap_or_default()).into_owned();
    for key in ["GH_TOKEN", "NPM_TOKEN", "GOOGLE_APPLICATION_CREDENTIALS"] {
        assert!(
            !output.contains(&format!("{key}=")),
            "{key} must not reach the unattended Reviewer environment"
        );
    }
    assert!(
        output.to_ascii_uppercase().contains("NPM_CONFIG_REGISTRY="),
        "ordinary npm registry configuration must stay inherited"
    );
    assert!(output.contains("GOOGLE_CLOUD_PROJECT="));

    restore_env(previous);
    board.shutdown();
}

#[test]
fn empty_gate_directories_are_removed_without_touching_files() {
    let root = std::env::temp_dir().join(format!(
        "agentterm-gate-dirs-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let bin = root.join("bin");
    let hooks = root.join("hooks");
    let requests = root.join("requests");
    for directory in [&bin, &hooks, &requests] {
        fs::create_dir_all(directory).unwrap();
    }
    super::approval_gate::remove_empty_gate_dirs(&root, &bin, &hooks, &requests);
    assert!(
        !root.exists(),
        "the empty directories created before finding no wrappable tool must be removed"
    );

    // A directory that still holds a shim is not deleted.
    let kept = root.join("kept");
    let kept_bin = kept.join("bin");
    fs::create_dir_all(&kept_bin).unwrap();
    fs::write(kept_bin.join("git"), b"shim").unwrap();
    let kept_hooks = kept.join("hooks");
    let kept_requests = kept.join("requests");
    fs::create_dir_all(&kept_hooks).unwrap();
    fs::create_dir_all(&kept_requests).unwrap();
    super::approval_gate::remove_empty_gate_dirs(&kept, &kept_bin, &kept_hooks, &kept_requests);
    assert!(kept_bin.join("git").is_file());
    assert!(kept.exists());
}

#[test]
fn first_coder_turn_rate_limit_retry_keeps_the_initial_instruction() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-instruction-retry-{}-{}",
        std::process::id(),
        now_millis()
    ));
    // The project directory is deliberately not a git work tree: creating a
    // task must not auto-dispatch a run without the scheduled directive. The
    // worktree itself is a standalone repository holding the commits.
    let project = root.join("project");
    let data = root.join("data");
    let worktree = project.join("worktree");
    fs::create_dir_all(&worktree).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&worktree)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(worktree.join("progress.txt"), "0\n").unwrap();
    git(&["add", "progress.txt"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
        "AGENTTERM_APPROVAL_GATE_BIN",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
        std::env::remove_var("AGENTTERM_APPROVAL_GATE_BIN");
    }
    let marker = root.join("reviewed.marker");
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            format!(
                "@echo off\r\n\
                 setlocal EnableDelayedExpansion\r\n\
                 set attempt=0\r\n\
                 if exist count.txt set /p attempt=<count.txt\r\n\
                 set /a attempt=attempt+1\r\n\
                 >count.txt echo !attempt!\r\n\
                 more > \"{prompts}\\prompt-!attempt!.txt\"\r\n\
                 if !attempt! leq 1 (\r\n\
                   echo HTTP 429 too many requests retry-after: 1 1>&2\r\n\
                   exit /b 1\r\n\
                 )\r\n\
                 >>progress.txt echo %AGENTTERM_LOOP_INDEX%\r\n\
                 git add progress.txt\r\n\
                 git commit -m \"coder after 429\" >NUL\r\n",
                prompts = root.display()
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            format!(
                "@echo off\r\n\
                 if exist \"{marker}\" goto approved\r\n\
                 echo reviewed>\"{marker}\"\r\n\
                 echo {{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"first pass needs another loop\"}}\r\n\
                 exit /b 0\r\n\
                 :approved\r\n\
                 echo {{\"decision\":\"APPROVE\",\"summary\":\"done after second loop\"}}\r\n",
                marker = marker.display()
            ),
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 attempt=0\n\
                 if [ -f count.txt ]; then attempt=$(cat count.txt); fi\n\
                 attempt=$((attempt + 1))\n\
                 echo \"$attempt\" > count.txt\n\
                 printf '%s' \"$1\" > \"{prompts}/prompt-$attempt.txt\"\n\
                 if [ \"$attempt\" -le 1 ]; then\n\
                   echo \"HTTP 429 too many requests retry-after: 1\" >&2\n\
                   exit 1\n\
                 fi\n\
                 echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
                 git add progress.txt\n\
                 git commit -m \"coder after 429\" >/dev/null\n",
                prompts = root.display()
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            format!(
                "#!/bin/sh\n\
                 if [ -f \"{marker}\" ]; then\n\
                   echo '{{\"decision\":\"APPROVE\",\"summary\":\"done after second loop\"}}'\n\
                   exit 0\n\
                 fi\n\
                 echo reviewed > \"{marker}\"\n\
                 echo '{{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"first pass needs another loop\"}}'\n",
                marker = marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-instruction-retry-test",
    )
    .unwrap();
    let now = now_millis();
    let created = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": "task-instruction-retry",
                    "projectId": project.canonicalize().unwrap().to_string_lossy(),
                    "title": "429 retry keeps directive",
                    "status": "Todo",
                    "maxReviewRounds": 3,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-instruction-retry-test",
    );
    assert!(created.error.is_none(), "{:?}", created.error);
    let attached = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "attach".into(),
            method: protocol::BOARD_WORKTREE_ATTACH.into(),
            params: serde_json::json!({
                "worktree": {
                    "id": "worktree-instruction-retry",
                    "taskId": "task-instruction-retry",
                    "path": worktree.canonicalize().unwrap().to_string_lossy(),
                    "branch": "agentterm/instruction-retry",
                    "writerLeaseId": null,
                    "archived": false
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-instruction-retry-test",
    );
    assert!(attached.error.is_none(), "{:?}", attached.error);
    let instruction = "Directive-marker-429-first-turn";
    let dispatched = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "dispatch".into(),
            method: protocol::WORKFLOW_DISPATCH.into(),
            params: serde_json::json!({
                "dispatch": {
                    "issueId": "issue-instruction-retry",
                    "taskId": "task-instruction-retry",
                    "worktreeId": "worktree-instruction-retry",
                    "budgets": { "maxLoops": 3, "maxTurns": 4, "maxWallSecs": 120 },
                    "initialInstruction": instruction,
                    "now": now
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-instruction-retry-test",
    );
    assert!(dispatched.error.is_none(), "{:?}", dispatched.error);

    let deadline = Instant::now() + Duration::from_secs(60);
    let run = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if let Some(run) = snapshot.runs.first()
            && run.status != agentterm_core::automation::WorkflowRunStatus::Running
        {
            break run.clone();
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    };
    board.shutdown();
    let prompts: Vec<String> = (1..=3)
        .map(|index| {
            fs::read_to_string(root.join(format!("prompt-{index}.txt"))).unwrap_or_else(|error| {
                panic!("coder prompt {index} was not recorded: {error}");
            })
        })
        .collect();
    restore_env(previous);

    assert_eq!(
        run.status,
        agentterm_core::automation::WorkflowRunStatus::Done,
        "pause_reason={:?}",
        run.pause_reason
    );
    let directive = "Scheduled directive for this run:";
    assert!(
        prompts[0].contains(directive) && prompts[0].contains(instruction),
        "the first Coder turn lost the scheduled directive: {:?}",
        prompts[0]
    );
    assert!(
        prompts[1].contains(directive) && prompts[1].contains(instruction),
        "the first-turn 429 retry lost the scheduled directive: {:?}",
        prompts[1]
    );
    assert!(
        !prompts[2].contains(directive) && !prompts[2].contains(instruction),
        "loop 2 must not repeat the scheduled directive: {:?}",
        prompts[2]
    );
    assert_eq!(
        prompts
            .iter()
            .filter(|prompt| prompt.contains(directive))
            .count(),
        2
    );
    assert!(
        marker.is_file(),
        "the reviewer never requested a second loop"
    );
}

/// A run paused while keeping its lease (WORKER_TERMINATION_FAILED) must not
/// record the Coder turn that was already in flight when the pause landed,
/// must not spawn a Reviewer and must not release the retained lease.
#[test]
fn retained_lease_pause_stops_the_drive_loop_before_recording_a_late_result() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-retained-lease-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    let worktree = project.join("worktree");
    fs::create_dir_all(&worktree).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&worktree)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(worktree.join("progress.txt"), "0\n").unwrap();
    git(&["add", "progress.txt"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
        "AGENTTERM_APPROVAL_GATE_BIN",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
        std::env::remove_var("AGENTTERM_APPROVAL_GATE_BIN");
    }
    let started = root.join("coder.started");
    let finished = root.join("coder.finished");
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            format!(
                "@echo off\r\n\
                 echo started>\"{started}\"\r\n\
                 ping -n 5 127.0.0.1 >NUL\r\n\
                 >>progress.txt echo %AGENTTERM_LOOP_INDEX%\r\n\
                 git add progress.txt\r\n\
                 git commit -m \"late coder\" >NUL\r\n\
                 echo finished>\"{finished}\"\r\n",
                started = started.display(),
                finished = finished.display(),
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            "@echo off\r\n\
             echo {\"decision\":\"APPROVE\",\"summary\":\"should never run\"}\r\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 echo started > '{started}'\n\
                 sleep 3\n\
                 echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
                 git add progress.txt\n\
                 git commit -m 'late coder' >/dev/null\n\
                 echo finished > '{finished}'\n",
                started = started.display(),
                finished = finished.display(),
            ),
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            "#!/bin/sh\n\
             echo '{\"decision\":\"APPROVE\",\"summary\":\"should never run\"}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-retained-lease-test",
    )
    .unwrap();
    let created = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": "task-retained-lease",
                    "projectId": project.canonicalize().unwrap().to_string_lossy(),
                    "title": "保留租约暂停",
                    "status": "Todo",
                    "maxReviewRounds": 3,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-retained-lease-test",
    );
    assert!(created.error.is_none(), "{:?}", created.error);
    let attached = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "attach".into(),
            method: protocol::BOARD_WORKTREE_ATTACH.into(),
            params: serde_json::json!({
                "worktree": {
                    "id": "worktree-retained-lease",
                    "taskId": "task-retained-lease",
                    "path": worktree.canonicalize().unwrap().to_string_lossy(),
                    "branch": "agentterm/retained-lease",
                    "writerLeaseId": null,
                    "archived": false
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-retained-lease-test",
    );
    assert!(attached.error.is_none(), "{:?}", attached.error);
    let dispatched = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "dispatch".into(),
            method: protocol::WORKFLOW_DISPATCH.into(),
            params: serde_json::json!({
                "dispatch": {
                    "issueId": "issue-retained-lease",
                    "taskId": "task-retained-lease",
                    "worktreeId": "worktree-retained-lease",
                    "budgets": { "maxLoops": 2, "maxTurns": 2, "maxWallSecs": 120 },
                    "now": now_millis()
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-retained-lease-test",
    );
    assert!(dispatched.error.is_none(), "{:?}", dispatched.error);

    let deadline = Instant::now() + Duration::from_secs(20);
    let lease_epoch = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if started.is_file()
            && let Some(run) = snapshot
                .runs
                .iter()
                .find(|run| run.status == agentterm_core::automation::WorkflowRunStatus::Running)
        {
            let lease = snapshot
                .leases
                .iter()
                .find(|lease| lease.run_id == run.id)
                .expect("a Running run owns a lease");
            break lease.lease_epoch;
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(25));
    };
    let run_id = board
        .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
        .unwrap()
        .runs
        .first()
        .unwrap()
        .id
        .clone();

    // The operator retry that failed to terminate the Worker: the run is
    // paused with its lease kept for a later same-epoch workflow.pause.
    board
        .pause_workflow_keeping_lease(run_id.clone(), lease_epoch)
        .expect("pause while keeping the lease");
    let paused = board
        .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
        .unwrap();
    let paused_run = paused
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .unwrap()
        .clone();
    assert_eq!(
        paused_run.status,
        agentterm_core::automation::WorkflowRunStatus::Paused
    );
    assert_eq!(
        paused_run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(paused.leases.iter().any(|lease| lease.run_id == run_id));

    // Let the already running Coder finish (it exits successfully and made a
    // commit). The drive loop must stop at its pre-result lease/run check.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !finished.is_file() {
        assert!(Instant::now() < deadline, "the coder never finished");
        thread::sleep(Duration::from_millis(25));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while board.runtime_status().unwrap().active_workers > 0 {
        assert!(
            Instant::now() < deadline,
            "the exited coder stayed registered"
        );
        thread::sleep(Duration::from_millis(25));
    }
    thread::sleep(Duration::from_millis(250));

    let after = board
        .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
        .unwrap();
    board.shutdown();
    restore_env(previous);

    let run = after.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(
        run.status,
        agentterm_core::automation::WorkflowRunStatus::Paused
    );
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED),
        "the late Coder exit must not overwrite the retained-lease pause"
    );
    assert_eq!(run.current_loop, paused_run.current_loop);
    assert_eq!(run.current_turns, paused_run.current_turns);
    assert_eq!(run.decision_repair_attempts, 0);
    assert_eq!(run.updated_at, paused_run.updated_at);
    assert!(
        after
            .leases
            .iter()
            .any(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch),
        "the old loop must not release the retained lease"
    );
    assert!(
        !after
            .comms
            .iter()
            .any(|comm| comm.edge_type == agentterm_core::automation::BotCommEdgeType::ReviewLoop),
        "no review round may start after the retained-lease pause"
    );
}

/// A worker whose child lock is poisoned cannot prove the process stopped:
/// its registration must stay so a later termination retry can still reach it.
#[test]
fn stop_worker_registration_keeps_the_registration_when_the_child_lock_is_poisoned() {
    let data = std::env::temp_dir().join(format!(
        "agentterm-poisoned-worker-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&data).unwrap();
    let board = crate::rpc::BoardService::open_for_test(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-poison-test",
    )
    .unwrap();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
    let child = Arc::new(Mutex::new(child));
    let key = crate::rpc::WorkerKey::new("poison-test", 0, 0, crate::rpc::WorkerRole::Coder);
    board.register_worker(key.clone(), Arc::clone(&child));
    assert_eq!(board.runtime_status().unwrap().active_workers, 1);

    let poisoned = Arc::clone(&child);
    let _ = thread::spawn(move || {
        let _held = poisoned.lock().expect("child lock is fresh");
        panic!("poison the child lock on purpose");
    })
    .join();
    assert!(child.is_poisoned());

    let stopped = super::stop_worker_registration(&board, &key, &child);
    assert!(
        !stopped,
        "a poisoned child lock cannot prove the worker stopped"
    );
    assert_eq!(
        board.runtime_status().unwrap().active_workers,
        1,
        "the registration must stay for a later termination retry"
    );

    // Recover the guard only to clean up the test process.
    {
        let mut guard = child.lock().unwrap_or_else(|error| error.into_inner());
        let _ = guard.terminate();
    }
    board.shutdown();
}

/// Shutdown asks registered workers to stop: wait_worker must take that path
/// immediately even when the wall-clock deadline is still far away.
#[test]
fn wait_worker_returns_stopping_after_shutdown_without_waiting_for_the_deadline() {
    let data = std::env::temp_dir().join(format!(
        "agentterm-stopping-worker-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&data).unwrap();
    let board = crate::rpc::BoardService::open_for_test(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-stopping-test",
    )
    .unwrap();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
    let child = Arc::new(Mutex::new(child));
    let key = crate::rpc::WorkerKey::new("stopping-test", 0, 0, crate::rpc::WorkerRole::Coder);
    board.register_worker(key.clone(), Arc::clone(&child));
    board.shutdown();
    let started = Instant::now();
    let result = super::wait_worker(&board, &key, &child, now_millis() + 60_000, None);
    assert!(matches!(result, super::WorkerWait::Stopping));
    assert!(started.elapsed() < Duration::from_secs(2));
}

/// Reviewer output that never parses as a strong decision is repaired once;
/// the second invalid answer trips the circuit breaker and pauses the run with
/// INVALID_REVIEW_DECISION, releasing the lease.
#[test]
fn invalid_reviewer_output_pauses_the_run_after_the_repair_budget() {
    let _env_lock = super::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-invalid-review-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("progress.txt"), "0\n").unwrap();
    git(&["add", "progress.txt"]);
    git(&["commit", "-m", "initial"]);

    let previous = [
        "AGENTTERM_CODER_BIN",
        "AGENTTERM_CODER_ARGS_JSON",
        "AGENTTERM_REVIEWER_ARGS_JSON",
        "AGENTTERM_DAEMON_DATA_DIR",
    ]
    .map(|key| (key, std::env::var_os(key)));
    unsafe {
        std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &data);
    }
    let reviewer_calls = root.join("reviewer.calls");
    if cfg!(windows) {
        let coder_script = root.join("coder.cmd");
        fs::write(
            &coder_script,
            "@echo off\r\n\
             echo %AGENTTERM_LOOP_INDEX%>>progress.txt\r\n\
             git add progress.txt\r\n\
             git commit -m loop-%AGENTTERM_LOOP_INDEX% >NUL\r\n",
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.cmd");
        fs::write(
            &reviewer_script,
            format!(
                "@echo off\r\n\
                 echo call>>\"{calls}\"\r\n\
                 echo this is not a review envelope\r\n",
                calls = reviewer_calls.display()
            ),
        )
        .unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec!["/D", "/C", coder_script.to_string_lossy().as_ref()])
                    .unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![
                    "/D",
                    "/C",
                    reviewer_script.to_string_lossy().as_ref(),
                ])
                .unwrap(),
            );
        }
    } else {
        let coder_script = root.join("coder.sh");
        fs::write(
            &coder_script,
            "#!/bin/sh\n\
             set -eu\n\
             echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
             git add progress.txt\n\
             git commit -m \"loop $AGENTTERM_LOOP_INDEX\" >/dev/null\n",
        )
        .unwrap();
        let reviewer_script = root.join("reviewer.sh");
        fs::write(
            &reviewer_script,
            format!(
                "#!/bin/sh\n\
                 echo call >> '{calls}'\n\
                 echo this is not a review envelope\n",
                calls = reviewer_calls.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for script in [&coder_script, &reviewer_script] {
                let mut permissions = fs::metadata(script).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(script, permissions).unwrap();
            }
        }
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var(
                "AGENTTERM_CODER_ARGS_JSON",
                serde_json::to_string(&vec![coder_script.to_string_lossy().as_ref()]).unwrap(),
            );
            std::env::set_var(
                "AGENTTERM_REVIEWER_ARGS_JSON",
                serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()]).unwrap(),
            );
        }
    }

    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-invalid-review-test",
    )
    .unwrap();
    let created = crate::rpc::handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "create".into(),
            method: protocol::BOARD_TASK_CREATE.into(),
            params: serde_json::json!({
                "task": {
                    "id": "task-invalid-review",
                    "projectId": project.canonicalize().unwrap().to_string_lossy(),
                    "title": "无效审查输出修复预算",
                    "status": "Todo",
                    "maxReviewRounds": 3,
                    "reviewRound": 0,
                    "humanApproved": false,
                    "activeAttemptId": null,
                    "writerLeaseId": null,
                    "createdAt": 1,
                    "updatedAt": 1
                }
            }),
        },
        &crate::rpc::new_state(),
        Some(&board),
        "daemon-invalid-review-test",
    );
    assert!(created.error.is_none(), "{:?}", created.error);

    let deadline = Instant::now() + Duration::from_secs(30);
    let run = loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if let Some(run) = snapshot.runs.first()
            && run.status != agentterm_core::automation::WorkflowRunStatus::Running
        {
            break run.clone();
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    };
    let snapshot = board
        .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
        .unwrap();
    board.shutdown();
    restore_env(previous);

    assert_eq!(
        run.status,
        agentterm_core::automation::WorkflowRunStatus::Paused,
        "pause_reason={:?}",
        run.pause_reason
    );
    assert_eq!(run.pause_reason.as_deref(), Some("INVALID_REVIEW_DECISION"));
    assert_eq!(run.decision_repair_attempts, 2);
    assert_eq!(run.current_loop, 1);
    assert_eq!(run.current_turns, 1);
    let calls = fs::read_to_string(&reviewer_calls).unwrap_or_default();
    assert_eq!(
        calls.lines().count(),
        2,
        "one repair attempt only: {calls:?}"
    );
    assert!(
        snapshot.leases.is_empty(),
        "the circuit breaker releases the lease: {:?}",
        snapshot.leases
    );
    assert!(
        snapshot
            .comms
            .iter()
            .any(|comm| comm.payload_json.contains("decision_repair"))
    );
}
