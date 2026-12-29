use super::common::restore_env;
use crate::workflow_runtime::{self as runtime, now_millis};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn real_review_loop_pauses_after_three_request_changes_rounds() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
             >>progress.txt echo %AGENTTERM_LOOP_INDEX%\r\n\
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
    assert!(!data.join("workflow-review").exists());
    assert_eq!(
        fs::read_dir(data.join("workflow-diagnostics"))
            .unwrap()
            .count(),
        0
    );
}

/// Reviewer output that never parses as a strong decision is repaired once;
/// the second invalid answer trips the circuit breaker and pauses the run with
/// INVALID_REVIEW_DECISION, releasing the lease.
#[test]
fn invalid_reviewer_output_pauses_the_run_after_the_repair_budget() {
    assert_invalid_review_pauses("not a review envelope");
}

#[test]
fn oversized_approval_cannot_advance_to_human_delivery() {
    let approval = r#"{"decision":"APPROVE","summary":"tail"}"#;
    let output = format!(
        "{}\n{approval}",
        "x".repeat(runtime::REVIEW_OUTPUT_LIMIT as usize)
    );
    assert_invalid_review_pauses(&output);
}

fn assert_invalid_review_pauses(output: &str) {
    let _env_lock = runtime::TEST_ENV_LOCK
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
    let response = root.join("review-response.txt");
    fs::write(&response, output).unwrap();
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
                 type \"{response}\"\r\n",
                calls = reviewer_calls.display(),
                response = response.display()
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
                 cat '{response}'\n",
                calls = reviewer_calls.display(),
                response = response.display()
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
