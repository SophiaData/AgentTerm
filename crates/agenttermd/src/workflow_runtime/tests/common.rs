use crate::workflow_runtime::{self as runtime, now_millis};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;

pub(super) fn backoff_fixture(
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
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: now_millis(),
        })
        .unwrap();
    assert_eq!(dispatched.run.status.as_str(), "RUNNING");
    (board, dispatched)
}

pub(super) fn backoff_context(
    board: &crate::rpc::BoardService,
    dispatched: &agentterm_core::automation::WorkflowDispatchResult,
) -> runtime::RunContext {
    runtime::RunContext {
        service: board.clone(),
        run_id: dispatched.run.id.clone(),
        task_id: dispatched.run.task_id.clone(),
        task_title: "退避租约测试".into(),
        task_description: None,
        coder_cli: None,
        reviewer_cli: None,
        issue_id: dispatched.run.issue_id.clone(),
        worktree_id: dispatched.run.worktree_id.clone().unwrap(),
        worktree_path: std::path::PathBuf::from("."),
        worktree_branch: String::from("test"),
        project_root: std::path::PathBuf::from("."),
        thread_id: "thread-backoff".into(),
        loop_index: dispatched.run.current_loop,
        lease_epoch: dispatched.lease.lease_epoch,
        started_at: dispatched.run.started_at,
        max_wall_secs: dispatched.run.max_wall_secs,
        initial_instruction: None,
    }
}

pub(super) fn restore_env<const N: usize>(previous: [(&str, Option<std::ffi::OsString>); N]) {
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
