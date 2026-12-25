use super::common::{backoff_context, backoff_fixture, restore_env};
use crate::workflow_runtime::{self as runtime, now_millis};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn coder_rate_limit_backoff_counts_attempts_and_clears_after_success() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
             git add progress.txt count.txt\r\n\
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
             git add progress.txt count.txt\n\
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
        agentterm_core::automation::WorkflowRunStatus::WaitingApproval,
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
    let exit = runtime::wait_rate_limit_backoff(
        &board,
        &context,
        epoch,
        now_millis().saturating_add(60_000),
        now_millis().saturating_sub(1),
    );
    assert!(matches!(exit, runtime::BackoffExit::WallDeadline));
    // Normal retry window elapses quickly without a long blocking sleep.
    let started = Instant::now();
    let retry_at = now_millis().saturating_add(200);
    let exit = runtime::wait_rate_limit_backoff(
        &board,
        &context,
        epoch,
        retry_at,
        now_millis().saturating_add(60_000),
    );
    assert!(matches!(exit, runtime::BackoffExit::Elapsed));
    assert!(started.elapsed() < Duration::from_secs(3));

    // A pause/takeover while waiting must abort the wait, not respawn later.
    let worker_board = board.clone();
    let worker = thread::spawn(move || {
        runtime::wait_rate_limit_backoff(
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
    assert!(matches!(exit, runtime::BackoffExit::LeaseLost));
    assert!(started.elapsed() < Duration::from_secs(3));
    board.shutdown();

    // Shutdown during a long window returns promptly instead of sleeping it out.
    let (board, dispatched) = backoff_fixture(&root, "stop");
    let context = backoff_context(&board, &dispatched);
    let epoch = context.lease_epoch;
    let worker_board = board.clone();
    let worker = thread::spawn(move || {
        runtime::wait_rate_limit_backoff(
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
    assert!(matches!(exit, runtime::BackoffExit::Stopping));
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn first_coder_turn_rate_limit_retry_keeps_the_initial_instruction() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
                 git add progress.txt count.txt\r\n\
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
                 git add progress.txt count.txt\n\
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
                    "verificationArgv": ["git", "log", "-1", "--format=%H"],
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
    let evidence = board.snapshot().unwrap();
    assert_eq!(
        evidence
            .task_events
            .iter()
            .filter(|event| event.kind == "ProjectVerification"
                && event.payload.contains("\"exitCode\":0"))
            .count(),
        2
    );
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
        agentterm_core::automation::WorkflowRunStatus::WaitingApproval,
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
