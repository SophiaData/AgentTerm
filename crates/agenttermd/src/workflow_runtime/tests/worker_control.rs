use super::common::restore_env;
use crate::workflow_runtime::{self as runtime, now_millis};
use agentterm_core::automation::{InterjectionMode, WorkflowInterjectRequest};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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
    let result = runtime::wait_worker(&board, &key, &child, now_millis().saturating_sub(1), None);
    assert!(matches!(result, runtime::WorkerWait::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(
        board.runtime_status().unwrap().active_workers,
        0,
        "a timed-out worker is terminated and unregistered"
    );
    board.shutdown();
}

#[test]
fn interrupt_and_steer_terminates_worker_and_restarts_the_same_run() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
                 call git add . || exit /b 1\r\n\
                 call git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m restarted || exit /b 1\r\n\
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
                    && run.status == agentterm_core::automation::WorkflowRunStatus::WaitingApproval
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

/// A run paused while keeping its lease (WORKER_TERMINATION_FAILED) must not
/// record the Coder turn that was already in flight when the pause landed,
/// must not spawn a Reviewer and must not release the retained lease.
#[test]
fn retained_lease_pause_stops_the_drive_loop_before_recording_a_late_result() {
    let _env_lock = runtime::TEST_ENV_LOCK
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

    let stopped = runtime::stop_worker_registration(&board, &key, &child);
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
    let result = runtime::wait_worker(&board, &key, &child, now_millis() + 60_000, None);
    assert!(matches!(result, runtime::WorkerWait::Stopping));
    assert!(started.elapsed() < Duration::from_secs(2));
}
