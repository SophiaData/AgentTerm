use super::{
    BoardService, BotCommsQuery, WorkerKey, WorkerRole, WorkflowDispatch, WorkflowRunStatus,
    add_approval, handle_mobile_request, handle_with_board, new_state, sync_approval,
};
use agentterm_core::model::{ApprovalOption, ApprovalRequest, SessionSnapshot, SessionState};
use agentterm_core::protocol::{self, RpcRequest, RpcResponse};
use agentterm_core::repository::{
    AttemptRecord, AttemptRole, AttemptStatus, BoardSnapshot, BoardStatus, BoardTask,
    ReviewComment, WorktreeRecord,
};
use agentterm_core::workflow::{
    DirectionPermission, WorkflowEdge, WorkflowEdgeType, WorkflowGraph, WorkflowNode,
    WorkflowNodeKind, WorkflowRole,
};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn board_fixture(label: &str) -> (PathBuf, BoardService) {
    let root = std::env::temp_dir().join(format!(
        "agenttermd-board-{label}-{}-{}",
        std::process::id(),
        super::now_millis()
    ));
    fs::create_dir_all(root.join("worktree")).unwrap();
    let board = BoardService::open_for_test(
        &root.join("agentterm-board.sqlite3"),
        &root.join("agentterm-board-snapshot.json"),
        "daemon-test",
    )
    .unwrap();
    (root, board)
}

fn temp_board_project(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "agenttermd-board-project-{label}-{}-{}",
        std::process::id(),
        super::now_millis()
    ));
    fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}

fn worker_key(run_id: &str, loop_index: u32, lease_epoch: u64, role: WorkerRole) -> WorkerKey {
    WorkerKey::new(run_id, loop_index, lease_epoch, role)
}

fn board_request(board: &BoardService, method: &str, params: serde_json::Value) -> RpcResponse {
    handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: method.into(),
            method: method.into(),
            params,
        },
        &new_state(),
        Some(board),
        "daemon-test",
    )
}

#[test]
fn background_pty_rpc_is_hidden_until_the_service_is_configured() {
    let state = new_state();
    let disabled_features = super::capabilities("daemon-test".into()).features;
    for hidden in [
        protocol::FEATURE_BACKGROUND_PTY,
        protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN,
    ] {
        assert!(
            !disabled_features.contains(&hidden.to_string()),
            "disabled background PTY capability must not advertise {hidden}: {disabled_features:?}"
        );
    }
    let disabled = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-list-disabled".into(),
            method: protocol::BACKGROUND_PTY_LIST.into(),
            params: json!({}),
        },
        &state,
        None,
        "daemon-test",
    );
    assert_eq!(disabled.error.unwrap().code, "METHOD_NOT_FOUND");

    state.lock().unwrap().background_pty = Some(std::sync::Arc::new(
        crate::background_pty::BackgroundPtyService::new(),
    ));
    let capabilities = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "caps".into(),
            method: "capabilities".into(),
            params: json!({}),
        },
        &state,
        None,
        "daemon-test",
    );
    let value = capabilities.result.unwrap()["value"].clone();
    let features = value["features"].as_array().unwrap();
    for expected in [
        protocol::FEATURE_BACKGROUND_PTY,
        protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN,
        protocol::BACKGROUND_PTY_START,
        protocol::BACKGROUND_PTY_LIST,
        protocol::BACKGROUND_PTY_SNAPSHOT,
        protocol::BACKGROUND_PTY_ATTACH,
        protocol::BACKGROUND_PTY_INPUT,
        protocol::BACKGROUND_PTY_RESIZE,
        protocol::BACKGROUND_PTY_STOP,
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        protocol::BACKGROUND_PTY_FORGET,
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        protocol::BACKGROUND_PTY_UNSUBSCRIBE,
    ] {
        assert!(
            features
                .iter()
                .any(|feature| feature.as_str() == Some(expected)),
            "missing capability {expected}: {features:?}"
        );
    }

    let enabled = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-list-enabled".into(),
            method: protocol::BACKGROUND_PTY_LIST.into(),
            params: json!({}),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(enabled.error.is_none(), "{:?}", enabled.error);
    assert_eq!(enabled.result.unwrap()["kind"], "BackgroundPtySessions");

    let unknown_field = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-list-unknown-field".into(),
            method: protocol::BACKGROUND_PTY_LIST.into(),
            params: json!({"unexpected": true}),
        },
        &state,
        None,
        "daemon-test",
    );
    assert_eq!(unknown_field.error.unwrap().code, "INVALID_PARAMS");

    let unknown_start_field = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-start-unknown-field".into(),
            method: protocol::BACKGROUND_PTY_START.into(),
            params: json!({
                "program": "unused",
                "cwd": "unused",
                "unexpected": true
            }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert_eq!(unknown_start_field.error.unwrap().code, "INVALID_PARAMS");

    let invalid_schedule_token = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-start-invalid-schedule-token".into(),
            method: protocol::BACKGROUND_PTY_START.into(),
            params: json!({
                "program": "unused",
                "cwd": "unused",
                "scheduleToken": "a".repeat(63)
            }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert_eq!(invalid_schedule_token.error.unwrap().code, "INVALID_PARAMS");

    let arbitrary_environment = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "pty-start-arbitrary-environment".into(),
            method: protocol::BACKGROUND_PTY_START.into(),
            params: json!({
                "program": "unused",
                "cwd": "unused",
                "env": {"AGENTTERM_SCHEDULE_TOKEN": "a".repeat(64)}
            }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert_eq!(arbitrary_environment.error.unwrap().code, "INVALID_PARAMS");

    for (method, params) in [
        (
            protocol::BACKGROUND_PTY_SUBSCRIBE,
            json!({"sessionId": "pty-test", "afterOffset": 0}),
        ),
        (
            protocol::BACKGROUND_PTY_UNSUBSCRIBE,
            json!({"sessionId": "pty-test", "subscriptionId": "pty-sub-test"}),
        ),
    ] {
        let websocket_only = handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: format!("{method}-http"),
                method: method.into(),
                params,
            },
            &state,
            None,
            "daemon-test",
        );
        assert_eq!(websocket_only.error.unwrap().code, "INVALID_REQUEST");
    }
}

/// A temporary diagnostic log removed on drop, including when an assertion
/// panics or the test returns early via `?`, so a failed test cannot leave
/// stderr files behind in the shared temp directory.
struct TempStderrLog(PathBuf);

/// Process-wide sequence so two tests creating a log for the same label within
/// the same millisecond never race for one file name.
static STDERR_LOG_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl TempStderrLog {
    fn create(label: &str) -> Self {
        let sequence = STDERR_LOG_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "agentterm-thread-start-{label}-{}-{}-{sequence}.log",
            std::process::id(),
            super::now_millis()
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .expect("create a unique temporary stderr log");
        std::io::Write::write_all(&mut file, b"monitor thread output").unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStderrLog {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn dispatch_failure_reports_closed_board_writer() {
    let (_root, board) = board_fixture("dispatch-closed");
    board.shutdown();
    let error =
        super::tasks::record_dispatch_failure(&board, "task".into(), "failed".into()).unwrap_err();
    assert_eq!(error.code, "INTERNAL");
}

#[test]
fn task_assignment_rejects_a_stale_revision_and_another_project() {
    let (_root, board) = board_fixture("task-assignment");
    let mut task = new_task("task-assignment-project");
    task.source_system = Some("fixture".into());
    task.source_task_id = Some("task-assignment-source".into());
    let first = board_snapshot(board_request(
        &board,
        protocol::BOARD_TASK_IMPORT,
        json!({ "task": task }),
    ));
    let update = |project: &str, revision| {
        board_request(
            &board,
            protocol::BOARD_TASK_ASSIGNMENT,
            json!({
                "taskId": task.id, "projectId": project, "expectedRevision": revision,
                "priority": "high", "assignee": { "kind": "person", "name": "Operator" },
            }),
        )
    };
    assert!(update("another-project", first.revision).error.is_some());
    let stale = update(&task.project_id, first.revision - 1);
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
    let saved = board_snapshot(update(&task.project_id, first.revision));
    assert_eq!(saved.revision, first.revision + 1);
    assert_eq!(saved.tasks[0].assignee.as_ref().unwrap().name, "Operator");
    assert_eq!(
        saved.tasks[0].priority,
        agentterm_core::repository::TaskPriority::High
    );
    assert!(!saved.tasks[0].human_approved);
}

#[test]
fn task_import_is_idempotent_and_keeps_external_identity() {
    let (_root, board) = board_fixture("task-import");
    let task = BoardTask {
        id: "task-teambition-42".into(),
        project_id: temp_board_project("task-import-project")
            .to_string_lossy()
            .into_owned(),
        title: "只读异常排查".into(),
        source_system: Some("teambition".into()),
        source_task_id: Some("tb-42".into()),
        source_description: Some("核对订单异常".into()),
        source_url: Some("https://example.invalid/tb-42".into()),
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Todo,
        max_review_rounds: 3,
        review_round: 0,
        human_approved: false,
        active_attempt_id: None,
        writer_lease_id: None,
        created_at: 0,
        updated_at: 0,
    };
    let first = board_request(&board, protocol::BOARD_TASK_IMPORT, json!({ "task": task }));
    assert!(first.error.is_none(), "{:?}", first.error);
    let first_snapshot = board_snapshot(first);
    let revision = first_snapshot.revision;
    assert_eq!(first_snapshot.tasks.len(), 1);
    assert_eq!(
        first_snapshot.tasks[0].source_task_id.as_deref(),
        Some("tb-42")
    );

    let mut retry = first_snapshot.tasks[0].clone();
    retry.id = "different-local-id".into();
    let duplicate = board_request(
        &board,
        protocol::BOARD_TASK_IMPORT,
        json!({ "task": retry }),
    );
    assert!(duplicate.error.is_none(), "{:?}", duplicate.error);
    let duplicate_snapshot = board_snapshot(duplicate);
    assert_eq!(duplicate_snapshot.tasks.len(), 1);
    assert_eq!(duplicate_snapshot.revision, revision);
    board.shutdown();
}

#[test]
fn todo_creation_allocates_a_worktree_and_dispatches_idempotently() {
    let project = temp_board_project("todo-auto");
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
    fs::write(project.join("README.md"), "test\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "initial"]);

    let (_root, board) = board_fixture("todo-auto");
    let mut task = new_task(&project.to_string_lossy());
    task.id = "task-auto".into();
    let response = board_request(&board, protocol::BOARD_TASK_CREATE, json!({ "task": task }));
    assert!(response.error.is_none(), "{:?}", response.error);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let listed = loop {
        let snapshot = board.snapshot().unwrap();
        let listed = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery {
                issue_id: Some("task-auto".into()),
                ..Default::default()
            })
            .unwrap();
        if snapshot.worktrees.len() == 1 && listed.runs.len() == 1 {
            break listed;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            snapshot.task_events
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(listed.runs.len(), 1);
}

#[test]
fn automation_rpc_is_idempotent_and_broadcasts_only_committed_changes() {
    let (_root, board) = board_fixture("automation-rpc");
    let mut task = new_task("project");
    task.id = "task-1".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-1".into(),
            task_id: "task-1".into(),
            path: "/tmp/automation-worktree".into(),
            branch: "automation".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    board.revision.store(2, std::sync::atomic::Ordering::SeqCst);
    let events = board.subscribe();
    let dispatch = json!({
        "dispatch": {
            "issueId": "issue-1",
            "taskId": "task-1",
            "worktreeId": "worktree-1",
            "daemonInstanceId": "daemon-test",
            "now": 1000
        }
    });
    let first = board_request(&board, protocol::WORKFLOW_DISPATCH, dispatch.clone());
    assert!(first.error.is_none(), "{:?}", first.error);
    assert_eq!(first.result.unwrap()["value"]["created"], true);
    let duplicate = board_request(&board, protocol::WORKFLOW_DISPATCH, dispatch);
    assert_eq!(duplicate.result.unwrap()["value"]["created"], false);

    let policy = board_request(
        &board,
        protocol::WORKFLOW_SET_COMM_POLICY,
        json!({
            "update": {
                "fromRole": "REVIEWER_SNAPSHOT",
                "toRole": "CODER",
                "edgeType": "review_loop",
                "allowed": false
            }
        }),
    );
    assert!(policy.error.is_none(), "{:?}", policy.error);
    let listed = board_request(
        &board,
        protocol::BOT_COMMS_LIST,
        json!({ "issueId": "issue-1" }),
    );
    let value = listed.result.unwrap()["value"].clone();
    assert_eq!(value["runs"].as_array().unwrap().len(), 1);
    assert_eq!(value["comms"].as_array().unwrap().len(), 1);
    assert_eq!(value["seq"].as_u64(), Some(1));
    assert_eq!(
        value["policies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["fromRole"] == "REVIEWER_SNAPSHOT" && item["toRole"] == "CODER")
            .unwrap()["allowed"],
        false
    );

    let events = events.try_iter().collect::<Vec<_>>();
    let sequences = events
        .iter()
        .filter(|event| event.method != protocol::BOT_COMMS_APPENDED)
        .map(|event| event.params["seq"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert!(sequences.windows(2).all(|pair| pair[1] > pair[0]));
    let bot_comms_sequences = events
        .iter()
        .filter(|event| event.method == protocol::BOT_COMMS_APPENDED)
        .map(|event| event.params["seq"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bot_comms_sequences, vec![1]);
}

#[test]
fn approval_rpc_blocks_stale_epochs_and_releases_the_inbox_item() {
    let (_root, board) = board_fixture("approval-rpc");
    let mut task = new_task("project");
    task.id = "task-approval".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-approval".into(),
            task_id: task.id.clone(),
            path: "/tmp/approval-worktree".into(),
            branch: "approval".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatch = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        json!({
            "dispatch": {
                "issueId": "issue-approval",
                "taskId": task.id,
                "worktreeId": "worktree-approval",
                "daemonInstanceId": "daemon-test",
                "now": super::now_millis()
            }
        }),
    );
    assert!(dispatch.error.is_none(), "{:?}", dispatch.error);
    let dispatch_value = dispatch.result.unwrap()["value"].clone();
    let lease_epoch = dispatch_value["lease"]["leaseEpoch"].as_u64().unwrap();
    let run_id = dispatch_value["run"]["id"].as_str().unwrap().to_owned();
    let requested = board_request(
        &board,
        protocol::WORKFLOW_REQUEST_APPROVAL,
        json!({
            "runId": run_id,
            "actionType": "git_push",
            "command": "git push origin feat/pr3",
            "leaseEpoch": lease_epoch,
            "idempotencyKey": "approval-rpc-1",
            "now": super::now_millis()
        }),
    );
    assert!(requested.error.is_none(), "{:?}", requested.error);

    let inbox = board_request(&board, protocol::INBOX_SNAPSHOT, serde_json::Value::Null);
    let inbox_value = inbox.result.unwrap()["value"].clone();
    assert_eq!(inbox_value["items"][0]["kind"], "PENDING_HIGH_RISK_ACTION");
    let approval_id = inbox_value["approvals"][0]["approvalId"]
        .as_str()
        .unwrap()
        .to_owned();
    let pending_epoch = inbox_value["approvals"][0]["leaseEpoch"].as_u64().unwrap();

    let stale = board_request(
        &board,
        protocol::WORKFLOW_DECIDE_APPROVAL,
        json!({
            "approvalId": approval_id,
            "approve": true,
            "leaseEpoch": lease_epoch,
            "idempotencyKey": "approval-decision-stale",
            "now": super::now_millis()
        }),
    );
    assert_eq!(stale.error.unwrap().code, protocol::ERR_STALE_LEASE);

    let approved = board_request(
        &board,
        protocol::WORKFLOW_DECIDE_APPROVAL,
        json!({
            "approvalId": approval_id,
            "approve": true,
            "leaseEpoch": pending_epoch,
            "idempotencyKey": "approval-decision-1",
            "now": super::now_millis()
        }),
    );
    assert!(approved.error.is_none(), "{:?}", approved.error);
    assert_eq!(
        approved.result.unwrap()["value"]["run"]["status"],
        "RUNNING"
    );

    let inbox = board_request(&board, protocol::INBOX_SNAPSHOT, serde_json::Value::Null);
    let inbox_value = inbox.result.unwrap()["value"].clone();
    assert!(inbox_value["approvals"].as_array().unwrap().is_empty());
    assert!(inbox_value["items"].as_array().unwrap().is_empty());
}

#[test]
fn rejected_approval_keeps_lease_when_worker_termination_fails() {
    let (_root, board) = board_fixture("approval-termination");
    let mut task = new_task("project");
    task.id = "task-approval-termination".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-approval-termination".into(),
            task_id: task.id.clone(),
            path: "/tmp/approval-termination-worktree".into(),
            branch: "approval-termination".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatch = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        json!({
            "dispatch": {
                "issueId": "issue-approval-termination",
                "taskId": task.id,
                "worktreeId": "worktree-approval-termination",
                "daemonInstanceId": "daemon-test",
                "now": super::now_millis()
            }
        }),
    );
    assert!(dispatch.error.is_none(), "{:?}", dispatch.error);
    let dispatch_value = dispatch.result.unwrap()["value"].clone();
    let lease_epoch = dispatch_value["lease"]["leaseEpoch"].as_u64().unwrap();
    let run_id = dispatch_value["run"]["id"].as_str().unwrap().to_owned();
    let requested = board_request(
        &board,
        protocol::WORKFLOW_REQUEST_APPROVAL,
        json!({
            "runId": run_id,
            "actionType": "git_push",
            "command": "git push origin feat/pr3",
            "leaseEpoch": lease_epoch,
            "idempotencyKey": "approval-termination-request",
            "now": super::now_millis()
        }),
    );
    assert!(requested.error.is_none(), "{:?}", requested.error);
    let inbox = board.inbox_snapshot().unwrap();
    let pending = inbox.approvals.first().expect("pending approval");
    let approval_id = pending.approval_id.clone();
    let pending_epoch = pending.lease_epoch;

    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
    let worker = std::sync::Arc::new(std::sync::Mutex::new(child));
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, pending_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), worker);

    let decision = |key: &str| {
        board_request(
            &board,
            protocol::WORKFLOW_DECIDE_APPROVAL,
            json!({
                "approvalId": approval_id,
                "approve": false,
                "leaseEpoch": pending_epoch,
                "idempotencyKey": key,
                "now": super::now_millis()
            }),
        )
    };
    let failed = decision("approval-termination-reject");
    let error = failed.error.expect("termination failure must fail");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease("worktree-approval-termination", &run_id, pending_epoch, 0)
        .expect("lease must remain while the old worker is not terminated");
    board.unregister_worker(&worker_key);
    let retried = decision("approval-termination-reject");
    assert!(retried.error.is_none(), "{:?}", retried.error);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease("worktree-approval-termination", &run_id, pending_epoch, 0)
            .is_err()
    );
}

#[test]
fn runtime_status_routes_round_trip_and_orchestrator_plans() {
    let (_root, board) = board_fixture("runtime-routes");
    let initial = board_request(&board, protocol::RUNTIME_STATUS, json!({}));
    assert!(initial.error.is_none(), "{:?}", initial.error);
    let initial = initial.result.unwrap();
    assert_eq!(initial["kind"], "RuntimeStatus");
    assert_eq!(initial["value"]["activeWorkers"], 0);
    assert_eq!(initial["value"]["daemonPid"], std::process::id());
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    assert!(initial["value"]["daemonStartedAt"].as_u64().unwrap() > 0);
    let reported = board_request(
        &board,
        protocol::RUNTIME_REPORT_RATE_LIMIT,
        json!({ "provider": "codex", "httpStatus": 429, "reason": "429 too many requests" }),
    );
    assert!(reported.error.is_none(), "{:?}", reported.error);
    assert_eq!(reported.result.unwrap()["kind"], "ProviderRateLimit");
    let listed = board_request(&board, protocol::RUNTIME_STATUS, json!({}));
    let listed = listed.result.unwrap();
    assert_eq!(listed["value"]["rateLimits"][0]["state"], "RATE_LIMITED");
    assert_eq!(listed["value"]["rateLimits"][0]["provider"], "codex");
    let cleared = board_request(
        &board,
        protocol::RUNTIME_CLEAR_RATE_LIMIT,
        json!({ "provider": "codex" }),
    );
    assert!(cleared.error.is_none(), "{:?}", cleared.error);
    assert_eq!(cleared.result.unwrap()["value"].as_bool(), Some(true));
    let plan = board_request(
        &board,
        protocol::ORCHESTRATOR_PLAN,
        json!({
            "input": "派发：修复登录页回归",
            "projects": [{ "id": "project-1", "name": "AgentTerm" }]
        }),
    );
    assert!(plan.error.is_none(), "{:?}", plan.error);
    let plan = plan.result.unwrap();
    assert_eq!(plan["kind"], "OrchestratorPlan");
    assert_eq!(plan["value"]["intent"], "DISPATCH_TASK");
    assert_eq!(plan["value"]["dispatch"]["projectId"], "project-1");
}

#[test]
fn worker_slot_register_and_unregister_emit_runtime_changed() {
    let (_root, board) = board_fixture("runtime-worker-broadcast");
    let events = board.subscribe();
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping", "-n", "20", "127.0.0.1 >NUL"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 20"]);
        command
    };
    let child = std::sync::Arc::new(std::sync::Mutex::new(
        crate::process::ManagedChild::spawn(&mut command).unwrap(),
    ));
    let key = worker_key("run-broadcast", 1, 1, WorkerRole::Coder);
    board.register_worker(key.clone(), std::sync::Arc::clone(&child));
    let registered = events.try_iter().collect::<Vec<_>>();
    let runtime = registered
        .iter()
        .find(|event| event.method == protocol::RUNTIME_CHANGED)
        .expect("register must emit runtime_changed");
    assert!(runtime.params["seq"].as_u64().unwrap() >= 1);
    assert_eq!(board.runtime_status().unwrap().active_workers, 1);

    board.unregister_worker(&key);
    let unregistered = events.try_iter().collect::<Vec<_>>();
    assert!(
        unregistered
            .iter()
            .any(|event| event.method == protocol::RUNTIME_CHANGED),
        "unregister must emit runtime_changed"
    );
    assert_eq!(board.runtime_status().unwrap().active_workers, 0);

    board.unregister_worker(&key);
    assert!(
        events.try_iter().next().is_none(),
        "no event for a missing worker"
    );
    if let Ok(mut child) = child.lock() {
        let _ = child.terminate();
    }
    board.shutdown();
}

#[test]
fn structured_worker_keys_scope_termination_to_run_and_lease_epoch() {
    let (_root, board) = board_fixture("typed-worker-keys");
    let old_coder = worker_key("run-typed", 3, 4, WorkerRole::Coder);
    let old_reviewer = worker_key("run-typed", 3, 4, WorkerRole::Reviewer);
    let boundary_coder = worker_key("run-typed", 2, 5, WorkerRole::Coder);
    let newer_coder = worker_key("run-typed", 3, 6, WorkerRole::Coder);
    let other_run_coder = worker_key("run-typed-other", 3, 4, WorkerRole::Coder);
    let old_coder_child = spawn_pause_sleeper();
    let old_reviewer_child = spawn_pause_sleeper();
    let boundary_child = spawn_pause_sleeper();
    let newer_child = spawn_pause_sleeper();
    let other_run_child = spawn_pause_sleeper();
    board.register_worker(old_coder.clone(), std::sync::Arc::clone(&old_coder_child));
    board.register_worker(
        old_reviewer.clone(),
        std::sync::Arc::clone(&old_reviewer_child),
    );
    board.register_worker(
        boundary_coder.clone(),
        std::sync::Arc::clone(&boundary_child),
    );
    board.register_worker(newer_coder.clone(), std::sync::Arc::clone(&newer_child));
    board.register_worker(
        other_run_coder.clone(),
        std::sync::Arc::clone(&other_run_child),
    );

    let runtime = board.runtime_status().unwrap();
    assert_eq!(runtime.active_workers, 5);
    let reviewer_slot = runtime
        .workers
        .iter()
        .find(|slot| slot.run_id == "run-typed" && slot.role == "reviewer")
        .expect("the reviewer slot keeps its role");
    assert_eq!(reviewer_slot.loop_index, 3);
    assert_eq!(reviewer_slot.lease_epoch, 4);
    assert_eq!(reviewer_slot.pid, old_reviewer_child.lock().unwrap().pid());

    assert!(board.terminate_run_workers_up_to("run-typed", 5));

    let remaining = board
        .workers
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(remaining.len(), 2, "{remaining:?}");
    assert!(remaining.contains(&newer_coder), "{remaining:?}");
    assert!(remaining.contains(&other_run_coder), "{remaining:?}");
    assert!(!remaining.contains(&old_coder));
    assert!(!remaining.contains(&old_reviewer));
    assert!(!remaining.contains(&boundary_coder));
    assert_eq!(board.runtime_status().unwrap().active_workers, 2);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    for child in [&old_coder_child, &old_reviewer_child, &boundary_child] {
        loop {
            match child.lock().unwrap().try_wait().unwrap() {
                Some(_) => break,
                None if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                None => panic!("terminated worker is still running"),
            }
        }
    }
    for child in [&newer_child, &other_run_child] {
        assert!(
            child.lock().unwrap().try_wait().unwrap().is_none(),
            "workers outside the run and epoch bound must stay alive"
        );
    }

    assert!(
        board.terminate_run_workers_up_to("run-typed", 5),
        "a second bounded termination with nothing left in range is still success"
    );
    assert_eq!(board.runtime_status().unwrap().active_workers, 2);
    board.shutdown();
}

#[test]
fn approved_approval_pauses_and_does_not_spawn_second_worker_when_termination_fails() {
    let root = std::env::temp_dir().join(format!(
        "agenttermd-approved-termination-{}-{}",
        std::process::id(),
        super::now_millis()
    ));
    fs::create_dir_all(root.join("worktree")).unwrap();
    let board = BoardService::open_for_test_with_runtime(
        &root.join("agentterm-board.sqlite3"),
        &root.join("agentterm-board-snapshot.json"),
        "daemon-test",
        true,
    )
    .unwrap();
    let mut task = new_task("project");
    task.id = "task-approved-termination".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-approved-termination".into(),
            task_id: task.id.clone(),
            path: root.join("worktree").to_string_lossy().into_owned(),
            branch: "approved-termination".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatch = board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-approved-termination".into(),
            task_id: task.id.clone(),
            worktree_id: "worktree-approved-termination".into(),
            daemon_instance_id: "daemon-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: super::now_millis(),
        })
        .unwrap();
    let run_id = dispatch.run.id.clone();
    let lease_epoch = dispatch.lease.lease_epoch;
    let requested = board_request(
        &board,
        protocol::WORKFLOW_REQUEST_APPROVAL,
        json!({
            "runId": run_id,
            "actionType": "git_push",
            "command": "git push origin feat/pr3",
            "leaseEpoch": lease_epoch,
            "idempotencyKey": "approved-termination-request",
            "now": super::now_millis()
        }),
    );
    assert!(requested.error.is_none(), "{:?}", requested.error);
    let inbox = board.inbox_snapshot().unwrap();
    let pending = inbox.approvals.first().expect("pending approval");
    let approval_id = pending.approval_id.clone();
    let pending_epoch = pending.lease_epoch;

    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let child = crate::process::ManagedChild::spawn(&mut command).unwrap();
    let worker = std::sync::Arc::new(std::sync::Mutex::new(child));
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, pending_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), worker);
    let workers_before = board.workers.lock().unwrap().len();

    let decided = board_request(
        &board,
        protocol::WORKFLOW_DECIDE_APPROVAL,
        json!({
            "approvalId": approval_id,
            "approve": true,
            "leaseEpoch": pending_epoch,
            "idempotencyKey": "approved-termination-approve",
            "now": super::now_millis()
        }),
    );
    let error = decided
        .error
        .expect("termination failure must fail the approval");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    let workers = board.workers.lock().unwrap();
    assert_eq!(workers.len(), workers_before);
    assert!(workers.contains_key(&worker_key));
    assert!(
        workers.keys().all(|key| key.run_id == run_id),
        "the approved path must not spawn a second worker while the old one is alive"
    );
    drop(workers);
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .expect("run remains");
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    let approved_epoch = pending_epoch + 1;
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease("worktree-approved-termination", &run_id, approved_epoch, 0)
        .expect("the bumped lease must remain while the old worker is still alive");
    board.unregister_worker(&worker_key);
    let paused = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": approved_epoch,
            "reason": "CLEANUP_AFTER_APPROVAL"
        }),
    );
    assert!(paused.error.is_none(), "{:?}", paused.error);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease("worktree-approved-termination", &run_id, approved_epoch, 0,)
            .is_err(),
        "retrying workflow.pause with the current epoch must release the retained lease"
    );
}
fn pause_test_run(label: &str) -> (BoardService, String, u64, String) {
    let (_root, board) = board_fixture(label);
    let mut task = new_task("project");
    task.id = format!("task-{label}");
    let task_id = task.id.clone();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    let worktree_id = format!("worktree-{label}");
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: worktree_id.clone(),
            task_id,
            path: "/tmp/pause-worktree".into(),
            branch: "pause".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatched = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        json!({
            "dispatch": {
                "issueId": format!("issue-{label}"),
                "taskId": format!("task-{label}"),
                "worktreeId": worktree_id,
                "daemonInstanceId": "daemon-test",
                "now": super::now_millis()
            }
        }),
    );
    assert!(dispatched.error.is_none(), "{:?}", dispatched.error);
    let value = dispatched.result.unwrap()["value"].clone();
    let run_id = value["run"]["id"].as_str().unwrap().to_owned();
    let lease_epoch = value["lease"]["leaseEpoch"].as_u64().unwrap();
    (board, run_id, lease_epoch, worktree_id)
}

fn spawn_pause_sleeper() -> std::sync::Arc<std::sync::Mutex<crate::process::ManagedChild>> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    std::sync::Arc::new(std::sync::Mutex::new(
        crate::process::ManagedChild::spawn(&mut command).unwrap(),
    ))
}

#[test]
fn workflow_pause_terminates_active_workers_before_releasing_the_lease() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-terminates");
    let coder = spawn_pause_sleeper();
    let reviewer = spawn_pause_sleeper();
    let coder_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    let reviewer_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Reviewer);
    board.register_worker(coder_key, std::sync::Arc::clone(&coder));
    board.register_worker(reviewer_key, std::sync::Arc::clone(&reviewer));
    assert_eq!(board.runtime_status().unwrap().active_workers, 2);

    let paused = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": "TEST_PAUSE"
        }),
    );
    assert!(paused.error.is_none(), "{:?}", paused.error);
    let result = paused.result.unwrap();
    assert_eq!(result["kind"], "WorkflowPaused");
    assert_eq!(result["value"]["run"]["status"], "PAUSED");
    assert_eq!(result["value"]["run"]["pauseReason"], "TEST_PAUSE");

    {
        let workers = board.workers.lock().unwrap();
        assert!(
            workers.keys().all(|key| key.run_id != run_id),
            "terminated workers must be removed from the registry: {:?}",
            workers.keys().collect::<Vec<_>>()
        );
    }
    assert_eq!(board.runtime_status().unwrap().active_workers, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    for worker in [&coder, &reviewer] {
        loop {
            match worker.lock().unwrap().try_wait().unwrap() {
                Some(_) => break,
                None if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                None => panic!("workflow.pause returned while a worker was still alive"),
            }
        }
    }
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
            .is_err(),
        "the lease must be released only after the workers are gone"
    );
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(run.pause_reason.as_deref(), Some("TEST_PAUSE"));
    board.shutdown();
}

#[test]
fn workflow_pause_rejects_a_blank_reason_before_signalling_workers() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-blank-reason");
    let worker = spawn_pause_sleeper();
    let key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(key.clone(), std::sync::Arc::clone(&worker));

    let rejected = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": "   "
        }),
    );
    let error = rejected
        .error
        .expect("a blank pause reason must be rejected");
    assert_eq!(error.code, "INVALID_PARAMS");
    assert!(
        board.workers.lock().unwrap().contains_key(&key),
        "a blank reason must be rejected before any termination signal is sent"
    );
    assert!(
        worker.lock().unwrap().try_wait().unwrap().is_none(),
        "a blank reason must not terminate the Worker"
    );
    let snapshot = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Running);
    assert_eq!(snapshot.leases.len(), 1);
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
        .expect("a blank reason must not release the lease");
    board.unregister_worker(&key);
    let _ = worker.lock().unwrap().terminate();
    board.shutdown();
}

#[test]
fn workflow_pause_rejects_an_oversized_or_nul_reason_before_signalling_workers() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-invalid-reason");
    let worker = spawn_pause_sleeper();
    let key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(key.clone(), std::sync::Arc::clone(&worker));

    let reasons = ["a".repeat(513), "bad\0reason".to_string()];
    for reason in &reasons {
        let rejected = board_request(
            &board,
            protocol::WORKFLOW_PAUSE,
            json!({
                "runId": run_id,
                "leaseEpoch": lease_epoch,
                "reason": reason
            }),
        );
        let error = rejected
            .error
            .unwrap_or_else(|| panic!("an invalid pause reason must be rejected: {reason:?}"));
        assert_eq!(error.code, "INVALID_PARAMS", "{reason:?}");
        assert!(
            board.workers.lock().unwrap().contains_key(&key),
            "an invalid reason must be rejected before any termination signal is sent"
        );
        assert!(
            worker.lock().unwrap().try_wait().unwrap().is_none(),
            "an invalid reason must not terminate the Worker"
        );
        let snapshot = board
            .list_bot_comms(BotCommsQuery {
                run_id: Some(run_id.clone()),
                ..BotCommsQuery::default()
            })
            .unwrap();
        assert_eq!(
            snapshot.runs[0].status,
            WorkflowRunStatus::Running,
            "{reason:?}"
        );
        assert_eq!(snapshot.leases.len(), 1, "{reason:?}");
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
            .expect("an invalid reason must not release the lease");
    }
    board.unregister_worker(&key);
    let _ = worker.lock().unwrap().terminate();
    board.shutdown();
}

#[test]
fn workflow_pause_refuses_to_release_the_lease_when_a_worker_cannot_be_terminated() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-refuses");
    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));

    let pause = || {
        board_request(
            &board,
            protocol::WORKFLOW_PAUSE,
            json!({
                "runId": run_id,
                "leaseEpoch": lease_epoch,
                "reason": "TEST_PAUSE"
            }),
        )
    };
    let refused = pause();
    let error = refused
        .error
        .expect("a failed worker termination must fail workflow.pause");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
        .expect("the lease must remain while the old worker is still alive");
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(
        snapshot
            .leases
            .iter()
            .any(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch),
        "the snapshot must expose the retained lease with its epoch for the operator retry"
    );
    let keep_lease_comm_id = snapshot
        .comms
        .iter()
        .find(|comm| {
            comm.idempotency_key
                == format!("pause-keep-lease:WORKER_TERMINATION_FAILED:{run_id}:{lease_epoch}")
        })
        .expect("the retained-lease pause must use its own idempotency key")
        .comm_id
        .clone();
    assert!(
        snapshot.comms.iter().any(|comm| {
            comm.comm_id == keep_lease_comm_id
                && comm.payload_json.contains("\"leaseRetained\":true")
        }),
        "the keep-lease comm must state leaseRetained"
    );

    board.unregister_worker(&worker_key);
    drop(worker);
    let paused = pause();
    assert!(paused.error.is_none(), "{:?}", paused.error);
    let retried = paused
        .result
        .expect("the retried pause returns a transition");
    assert_eq!(retried["kind"], "WorkflowPaused");
    let retried_comm = &retried["value"]["comms"][0];
    assert_ne!(
        retried_comm["commId"].as_str().unwrap_or_default(),
        keep_lease_comm_id,
        "retrying workflow.pause with the same reason must return a new comm"
    );
    assert!(
        retried_comm["idempotencyKey"]
            .as_str()
            .unwrap_or_default()
            .starts_with("pause:"),
        "{retried_comm:?}"
    );
    assert!(
        !retried_comm["payloadJson"]
            .as_str()
            .unwrap_or_default()
            .contains("leaseRetained"),
        "the release retry must not claim the lease is still retained"
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
            .is_err()
    );
    let released = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert!(
        released.leases.iter().all(|lease| lease.run_id != run_id),
        "the snapshot must stop reporting the released lease"
    );
    board.shutdown();
}

#[test]
fn a_failed_monitor_thread_start_that_cannot_stop_the_worker_keeps_the_lease() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("thread-start-retained");
    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));
    let stderr_log = TempStderrLog::create("failure");
    let error = std::io::Error::other("monitor thread unavailable");

    let rpc_error = crate::workflow_runtime::handle_thread_start_failure(
        &board,
        &run_id,
        lease_epoch,
        &worker_key,
        &worker,
        &error,
        stderr_log.path(),
    );

    assert_eq!(rpc_error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    assert!(rpc_error.retryable);
    assert!(
        stderr_log.path().exists(),
        "the stderr log must stay while the child may still be writing"
    );
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, 0)
        .expect("the lease must stay held while the child may still be writing");
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..Default::default()
        })
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(
        snapshot
            .leases
            .iter()
            .any(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch),
        "the lease row must remain for the operator retry"
    );
    let keep_lease_comm = snapshot
        .comms
        .iter()
        .find(|comm| {
            comm.idempotency_key
                == format!("pause-keep-lease:WORKER_TERMINATION_FAILED:{run_id}:{lease_epoch}")
        })
        .expect("the retained-lease pause must use its own idempotency key");
    assert!(
        keep_lease_comm
            .payload_json
            .contains("\"leaseRetained\":true")
    );

    board.unregister_worker(&worker_key);
    drop(worker);
    drop(stderr_log);
}

#[test]
fn a_failed_monitor_thread_start_reports_a_rejected_pause_write_with_the_real_error() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("thread-start-pause-failed");
    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));
    // Expire the retained lease so the keeping-lease pause is rejected with
    // the real StaleLease RPC error instead of being persisted.
    board
        .repository
        .lock()
        .unwrap()
        .heartbeat_worktree_lease(&worktree_id, &run_id, lease_epoch, 0, 0)
        .expect("a zero-second heartbeat leaves the retained lease expired");
    let stderr_log = TempStderrLog::create("pause-failed");
    let error = std::io::Error::other("monitor thread unavailable");

    let rpc_error = crate::workflow_runtime::handle_thread_start_failure(
        &board,
        &run_id,
        lease_epoch,
        &worker_key,
        &worker,
        &error,
        stderr_log.path(),
    );

    assert_eq!(rpc_error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    assert!(rpc_error.retryable);
    assert!(
        rpc_error.message.contains("未能写入暂停状态，租约仍保留"),
        "{}",
        rpc_error.message
    );
    assert!(
        rpc_error.message.contains("Worktree 租约 epoch 已过期"),
        "the real pause error message must be included: {}",
        rpc_error.message
    );
    assert!(
        !rpc_error.message.contains("运行已暂停"),
        "a rejected pause write must not claim the run is paused: {}",
        rpc_error.message
    );
    assert!(
        rpc_error.message.contains("monitor thread unavailable"),
        "the original thread start error must stay in the message: {}",
        rpc_error.message
    );
    assert!(
        rpc_error.message.contains("租约已过期但仍保留"),
        "an expired same-epoch lease must point at the workflow.pause retry: {}",
        rpc_error.message
    );
    assert!(
        rpc_error.message.contains("重试 workflow.pause"),
        "the guidance must name the retryable RPC: {}",
        rpc_error.message
    );
    assert!(
        stderr_log.path().exists(),
        "the stderr log must stay while the child may still be writing"
    );
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..Default::default()
        })
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(
        run.status,
        WorkflowRunStatus::Running,
        "the rejected pause write must not change the run status"
    );
    assert!(
        snapshot
            .leases
            .iter()
            .any(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch),
        "the lease row must stay while the child may still be writing"
    );
    board.unregister_worker(&worker_key);
    drop(worker);
    drop(stderr_log);
}

#[test]
fn retained_lease_pause_guidance_matches_the_observed_lease_state() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("lease-guidance");

    // The same epoch is still stored and unexpired: a failed pause write is
    // not explained by a stale lease and stays retryable as a storage issue.
    let active = board.retained_lease_pause_guidance(&run_id, lease_epoch);
    assert_eq!(
        active.state,
        crate::rpc::workflow::RetainedLeaseState::ActiveSameEpoch
    );
    assert!(active.retryable);
    assert!(active.message.contains("仍然有效"), "{}", active.message);
    assert!(
        active.message.contains("重试 workflow.pause"),
        "{}",
        active.message
    );

    board
        .repository
        .lock()
        .unwrap()
        .pause_workflow_keeping_lease(
            &run_id,
            lease_epoch,
            protocol::ERR_WORKER_TERMINATION_FAILED,
            super::now_millis(),
        )
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .heartbeat_worktree_lease(&worktree_id, &run_id, lease_epoch, 0, 0)
        .unwrap();

    // The same epoch expired but is still retained: retrying workflow.pause
    // with this epoch is the documented operator recovery.
    let expired = board.retained_lease_pause_guidance(&run_id, lease_epoch);
    assert_eq!(
        expired.state,
        crate::rpc::workflow::RetainedLeaseState::ExpiredSameEpoch
    );
    assert!(expired.retryable);
    assert!(
        expired.message.contains("已过期但仍保留"),
        "{}",
        expired.message
    );

    // Another run takes over the worktree after expiry; the old epoch is gone.
    let takeover = board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow(&WorkflowDispatch {
            run_id: "run-takeover-guidance".into(),
            issue_id: "issue-takeover-guidance".into(),
            task_id: "task-lease-guidance".into(),
            worktree_id,
            daemon_instance_id: "daemon-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: super::now_millis(),
        })
        .unwrap();
    assert!(takeover.created);
    let superseded = board.retained_lease_pause_guidance(&run_id, lease_epoch);
    assert_eq!(
        superseded.state,
        crate::rpc::workflow::RetainedLeaseState::SupersededOrMissing
    );
    assert!(
        !superseded.retryable,
        "a superseded epoch must not advertise the workflow.pause retry as retryable"
    );
    assert!(
        superseded
            .message
            .contains("不要用旧 epoch 重试 workflow.pause"),
        "{}",
        superseded.message
    );

    // A read-back failure is reported as unavailable with storage-focused,
    // retryable guidance instead of a stale-epoch claim. Closing the board's
    // write queue makes list_bot_comms return Err, the same Err(_) arm as a
    // missing or unreadable lease table.
    board.shutdown();
    let unavailable = board.retained_lease_pause_guidance(&run_id, lease_epoch);
    assert_eq!(
        unavailable.state,
        crate::rpc::workflow::RetainedLeaseState::Unavailable
    );
    assert!(unavailable.retryable);
    assert!(
        unavailable.message.contains("无法回读租约状态"),
        "{}",
        unavailable.message
    );
    assert!(
        unavailable.message.contains("重试 workflow.pause"),
        "{}",
        unavailable.message
    );
}

#[test]
fn workflow_pause_releases_an_expired_retained_lease_for_the_same_epoch() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-expired-retry");
    let kept = board
        .repository
        .lock()
        .unwrap()
        .pause_workflow_keeping_lease(
            &run_id,
            lease_epoch,
            protocol::ERR_WORKER_TERMINATION_FAILED,
            super::now_millis(),
        )
        .unwrap();
    assert_eq!(kept.run.status, WorkflowRunStatus::Paused);
    assert_eq!(kept.lease.lease_epoch, lease_epoch);
    board
        .repository
        .lock()
        .unwrap()
        .heartbeat_worktree_lease(&worktree_id, &run_id, lease_epoch, 0, 0)
        .expect("a zero-second heartbeat leaves the retained lease expired");

    let before = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    let retained = before
        .leases
        .iter()
        .find(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch)
        .expect("the expired retained lease is still reported before the retry");
    assert!(
        retained.expires_at <= super::now_millis(),
        "the retained lease must be expired for this test: {retained:?}"
    );

    let worker = spawn_pause_sleeper();
    let key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(key.clone(), std::sync::Arc::clone(&worker));
    assert_eq!(board.runtime_status().unwrap().active_workers, 1);

    let retried = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": "OPERATOR_RETRY_RELEASE_LEASE"
        }),
    );
    assert!(retried.error.is_none(), "{:?}", retried.error);
    let result = retried
        .result
        .expect("the same-epoch retry returns a transition");
    assert_eq!(result["kind"], "WorkflowPaused");
    {
        let workers = board.workers.lock().unwrap();
        assert!(
            !workers.contains_key(&key),
            "the matching same-epoch Worker must be unregistered by the expired retry"
        );
    }
    assert_eq!(board.runtime_status().unwrap().active_workers, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match worker.lock().unwrap().try_wait().unwrap() {
            Some(_) => break,
            None if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            None => panic!("the expired retry must terminate the matching Worker"),
        }
    }

    let after = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(
        after.leases.iter().all(|lease| lease.run_id != run_id),
        "the expired retained lease must be released after the same-epoch retry: {:?}",
        after.leases
    );
    let run = after
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .expect("the run is still listed");
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some("OPERATOR_RETRY_RELEASE_LEASE")
    );
    board.shutdown();
}

#[test]
fn workflow_pause_rejects_a_mismatched_or_taken_over_lease_after_expiry() {
    let (board, run_id, lease_epoch, worktree_id) = pause_test_run("pause-expired-stale");
    board
        .repository
        .lock()
        .unwrap()
        .pause_workflow_keeping_lease(
            &run_id,
            lease_epoch,
            protocol::ERR_WORKER_TERMINATION_FAILED,
            super::now_millis(),
        )
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .heartbeat_worktree_lease(&worktree_id, &run_id, lease_epoch, 0, 0)
        .unwrap();

    let old_worker = spawn_pause_sleeper();
    let old_key = worker_key(&run_id, 1, lease_epoch, WorkerRole::Coder);
    board.register_worker(old_key.clone(), std::sync::Arc::clone(&old_worker));

    let wrong_epoch = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch + 1,
            "reason": "OPERATOR_RETRY_RELEASE_LEASE"
        }),
    );
    assert_eq!(
        wrong_epoch
            .error
            .expect("a different epoch must be rejected")
            .code,
        protocol::ERR_STALE_LEASE
    );
    let snapshot = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(
        snapshot
            .leases
            .iter()
            .any(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch),
        "rejecting a wrong epoch must not delete the expired retained lease"
    );
    assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Paused);
    assert_eq!(
        snapshot.runs[0].pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(
        board.workers.lock().unwrap().contains_key(&old_key),
        "a mismatched epoch must not unregister the old epoch Worker"
    );
    assert!(
        old_worker.lock().unwrap().try_wait().unwrap().is_none(),
        "a mismatched epoch must not terminate the old epoch Worker"
    );

    // Another run takes over the same worktree after the retained lease expired.
    let takeover = board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow(&WorkflowDispatch {
            run_id: "run-takeover".into(),
            issue_id: "issue-takeover".into(),
            task_id: "task-pause-expired-stale".into(),
            worktree_id: worktree_id.clone(),
            daemon_instance_id: "daemon-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: super::now_millis(),
        })
        .unwrap();
    assert!(takeover.created);
    let takeover_epoch = takeover.lease.lease_epoch;
    assert!(takeover_epoch > lease_epoch);
    let takeover_worker = spawn_pause_sleeper();
    let takeover_key = worker_key("run-takeover", 1, takeover_epoch, WorkerRole::Coder);
    board.register_worker(
        takeover_key.clone(),
        std::sync::Arc::clone(&takeover_worker),
    );

    let stale_run = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": "OPERATOR_RETRY_RELEASE_LEASE"
        }),
    );
    assert_eq!(
        stale_run
            .error
            .expect("an old run must not release another run's lease")
            .code,
        protocol::ERR_STALE_LEASE
    );
    {
        let workers = board.workers.lock().unwrap();
        assert!(
            workers.contains_key(&old_key),
            "a stale pause must not unregister the old epoch Worker"
        );
        assert!(
            workers.contains_key(&takeover_key),
            "a stale pause must not unregister the new owner's Worker"
        );
    }
    assert!(
        old_worker.lock().unwrap().try_wait().unwrap().is_none(),
        "a stale pause must not terminate the old epoch Worker"
    );
    assert!(
        takeover_worker
            .lock()
            .unwrap()
            .try_wait()
            .unwrap()
            .is_none(),
        "a stale pause must not terminate the new owner's Worker"
    );
    let old_view = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(
        old_view.leases.is_empty(),
        "the old run no longer owns a lease: {:?}",
        old_view.leases
    );
    assert_eq!(old_view.runs[0].status, WorkflowRunStatus::Paused);
    assert_eq!(
        old_view.runs[0].pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    let takeover_view = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some("run-takeover".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(takeover_view.runs.len(), 1);
    assert_eq!(takeover_view.runs[0].status, WorkflowRunStatus::Running);
    assert_eq!(takeover_view.leases.len(), 1);
    assert_eq!(takeover_view.leases[0].run_id, "run-takeover");
    assert_eq!(takeover_view.leases[0].lease_epoch, takeover_epoch);
    board.unregister_worker(&old_key);
    board.unregister_worker(&takeover_key);
    let _ = old_worker.lock().unwrap().terminate();
    let _ = takeover_worker.lock().unwrap().terminate();
    board.shutdown();
}

#[test]
fn list_bot_comms_reports_run_truncation_and_honours_run_filters() {
    let (board, first_run_id, _first_epoch, _) = pause_test_run("comms-window");
    let base_now = super::now_millis().saturating_add(60_000);
    let task_template = new_task("project");
    for index in 0..205_u64 {
        let run_id = format!("run-window-{index:03}");
        let task_id = format!("task-comms-window-{index:03}");
        let worktree_id = format!("worktree-comms-window-{index:03}");
        let mut task = task_template.clone();
        task.id = task_id.clone();
        let dispatched = {
            let repository = board.repository.lock().unwrap();
            repository.create_task(&task).unwrap();
            repository
                .attach_worktree(&WorktreeRecord {
                    id: worktree_id.clone(),
                    task_id: task_id.clone(),
                    path: format!("/tmp/{worktree_id}"),
                    branch: worktree_id.clone(),
                    writer_lease_id: None,
                    archived: false,
                })
                .unwrap();
            repository
                .dispatch_workflow(&WorkflowDispatch {
                    run_id: run_id.clone(),
                    issue_id: format!("issue-window-{index:03}"),
                    task_id: task_id.clone(),
                    worktree_id: worktree_id.clone(),
                    daemon_instance_id: "daemon-test".into(),
                    budgets: agentterm_core::automation::WorkflowBudgets::default(),
                    initial_instruction: None,
                    verification_argv: Vec::new(),
                    coder_cli: None,
                    reviewer_cli: None,
                    child_pid: None,
                    child_start_ts: None,
                    now: base_now + index * 40_000,
                })
                .unwrap()
        };
        assert!(dispatched.created, "{run_id}");
    }
    // 206 runs exist; the default limit of 200 hides the first run and
    // run-window-000..004.
    let hidden_oldest = "run-window-004".to_string();

    let page = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert!(
        page.runs_truncated,
        "206 runs with limit 200 must be flagged"
    );
    assert_eq!(page.runs.len(), 200);
    assert_eq!(page.runs[0].id, "run-window-204");
    assert!(page.runs.iter().all(|run| run.id != hidden_oldest));
    assert!(page.runs.iter().all(|run| run.id != first_run_id));

    let exact = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(hidden_oldest.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(exact.runs.len(), 1);
    assert_eq!(exact.runs[0].id, hidden_oldest);
    assert!(!exact.runs_truncated);

    let by_issue = board
        .list_bot_comms(BotCommsQuery {
            issue_id: Some("issue-window-004".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(by_issue.runs.len(), 1);
    assert_eq!(by_issue.runs[0].id, hidden_oldest);

    // A second worktree acquires a newer lease; list_bot_comms orders leases
    // by acquired_at DESC and still applies the run/issue filters.
    let secondary_task_id = "task-comms-window-secondary";
    let mut secondary_task = task_template.clone();
    secondary_task.id = secondary_task_id.into();
    board
        .repository
        .lock()
        .unwrap()
        .create_task(&secondary_task)
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-comms-window-b".into(),
            task_id: secondary_task_id.into(),
            path: "/tmp/comms-window-b".into(),
            branch: "comms-window-b".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let secondary = board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow(&WorkflowDispatch {
            run_id: "run-secondary".into(),
            issue_id: "issue-secondary".into(),
            task_id: secondary_task_id.into(),
            worktree_id: "worktree-comms-window-b".into(),
            daemon_instance_id: "daemon-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: base_now + 300 * 40_000,
        })
        .unwrap();
    assert!(secondary.created);

    let all = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert_eq!(all.leases.len(), 207, "{:?}", all.leases);
    assert_eq!(
        all.leases[0].run_id, "run-secondary",
        "newest acquired_at first: {:?}",
        all.leases
    );
    assert_eq!(all.leases[1].run_id, "run-window-204");
    assert!(all.leases[0].acquired_at >= all.leases[1].acquired_at);

    let filtered_by_issue = board
        .list_bot_comms(BotCommsQuery {
            issue_id: Some("issue-secondary".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(filtered_by_issue.leases.len(), 1);
    assert_eq!(filtered_by_issue.leases[0].run_id, "run-secondary");
    assert_eq!(filtered_by_issue.runs.len(), 1);
    assert_eq!(filtered_by_issue.runs[0].id, "run-secondary");

    let filtered_by_run = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some("run-window-204".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(filtered_by_run.leases.len(), 1);
    assert_eq!(filtered_by_run.leases[0].run_id, "run-window-204");
    assert_eq!(filtered_by_run.runs.len(), 1);
    assert_eq!(filtered_by_run.runs[0].id, "run-window-204");
    board.shutdown();
}

#[test]
fn workflow_dispatch_counts_active_runs_beyond_the_bounded_snapshot_window() {
    let (_root, mut board) = board_fixture("dispatch-window");
    board.set_max_concurrent_workers(1);
    let task_template = new_task("project");
    let hidden_task_id = "task-dispatch-window-hidden";
    let hidden_worktree_id = "worktree-dispatch-window-hidden";
    let mut hidden_task = task_template.clone();
    hidden_task.id = hidden_task_id.into();
    {
        let repository = board.repository.lock().unwrap();
        repository.create_task(&hidden_task).unwrap();
        repository
            .attach_worktree(&WorktreeRecord {
                id: hidden_worktree_id.into(),
                task_id: hidden_task_id.into(),
                path: format!("/tmp/{hidden_worktree_id}"),
                branch: hidden_worktree_id.into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let dispatch_request = |issue_id: &str, task_id: &str, worktree_id: &str, now: u64| {
        json!({
            "dispatch": {
                "issueId": issue_id,
                "taskId": task_id,
                "worktreeId": worktree_id,
                "daemonInstanceId": "daemon-test",
                "now": now
            }
        })
    };
    let base_now = super::now_millis();
    let hidden_issue = "issue-hidden-active";
    let hidden = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch_request(hidden_issue, hidden_task_id, hidden_worktree_id, base_now),
    );
    assert!(hidden.error.is_none(), "{:?}", hidden.error);
    let hidden_value = hidden.result.unwrap()["value"].clone();
    assert_eq!(hidden_value["created"], true);
    let hidden_run_id = hidden_value["run"]["id"].as_str().unwrap().to_owned();

    // 205 newer finished runs on independent task/worktree pairs push the
    // still-RUNNING hidden run out of the newest-200 window.
    for index in 0..205_u64 {
        let now = base_now + (index + 1) * 40_000;
        let run_id = format!("run-dispatch-history-{index:03}");
        let task_id = format!("task-dispatch-history-{index:03}");
        let worktree_id = format!("worktree-dispatch-history-{index:03}");
        let mut task = task_template.clone();
        task.id = task_id.clone();
        let dispatched = {
            let repository = board.repository.lock().unwrap();
            repository.create_task(&task).unwrap();
            repository
                .attach_worktree(&WorktreeRecord {
                    id: worktree_id.clone(),
                    task_id: task_id.clone(),
                    path: format!("/tmp/{worktree_id}"),
                    branch: worktree_id.clone(),
                    writer_lease_id: None,
                    archived: false,
                })
                .unwrap();
            let dispatched = repository
                .dispatch_workflow(&WorkflowDispatch {
                    run_id: run_id.clone(),
                    issue_id: format!("issue-dispatch-history-{index:03}"),
                    task_id: task_id.clone(),
                    worktree_id: worktree_id.clone(),
                    daemon_instance_id: "daemon-test".into(),
                    budgets: agentterm_core::automation::WorkflowBudgets::default(),
                    initial_instruction: None,
                    verification_argv: Vec::new(),
                    coder_cli: None,
                    reviewer_cli: None,
                    child_pid: None,
                    child_start_ts: None,
                    now,
                })
                .unwrap();
            repository
                .pause_workflow(
                    &run_id,
                    dispatched.lease.lease_epoch,
                    "DISPATCH_TEST_HISTORY",
                    now,
                )
                .unwrap();
            dispatched
        };
        assert!(dispatched.created, "{run_id}");
    }

    let window = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert!(window.runs_truncated);
    assert_eq!(window.runs.len(), 200);
    assert!(
        window.runs.iter().all(|run| run.id != hidden_run_id),
        "the RUNNING run must be outside the newest-200 window for this test"
    );
    assert!(
        window
            .runs
            .iter()
            .all(|run| run.status == WorkflowRunStatus::Paused),
        "the bounded snapshot must not show the hidden RUNNING run"
    );
    assert_eq!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_dispatch_counts(hidden_issue)
            .unwrap(),
        (1, true),
        "dispatch counts cover the whole repository, not the UI window"
    );

    // The hidden RUNNING run still counts toward max_concurrent_workers (1),
    // although the bounded snapshot reports zero running runs.
    let capped_task_id = "task-dispatch-capped";
    let capped_worktree_id = "worktree-dispatch-capped";
    let mut capped_task = task_template.clone();
    capped_task.id = capped_task_id.into();
    {
        let repository = board.repository.lock().unwrap();
        repository.create_task(&capped_task).unwrap();
        repository
            .attach_worktree(&WorktreeRecord {
                id: capped_worktree_id.into(),
                task_id: capped_task_id.into(),
                path: format!("/tmp/{capped_worktree_id}"),
                branch: capped_worktree_id.into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let capped = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch_request(
            "issue-dispatch-new",
            capped_task_id,
            capped_worktree_id,
            base_now + 206 * 40_000,
        ),
    );
    assert_eq!(
        capped
            .error
            .expect("a hidden RUNNING run must exhaust the concurrency cap")
            .code,
        protocol::ERR_LIMIT_EXCEEDED
    );
    // Admit a second main slot before creating the visible active task via RPC.
    board.set_max_concurrent_workers(2);

    // A visible RUNNING run brings the bounded snapshot to its cap, while the
    // same-issue active run is still only visible to the full-store counts.
    let visible_task_id = "task-dispatch-visible";
    let visible_worktree_id = "worktree-dispatch-visible";
    let mut visible_task = task_template.clone();
    visible_task.id = visible_task_id.into();
    board
        .repository
        .lock()
        .unwrap()
        .create_task(&visible_task)
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: visible_worktree_id.into(),
            task_id: visible_task_id.into(),
            path: format!("/tmp/{visible_worktree_id}"),
            branch: visible_worktree_id.into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let visible = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch_request(
            "issue-dispatch-visible",
            visible_task_id,
            visible_worktree_id,
            base_now + 207 * 40_000,
        ),
    );
    assert!(visible.error.is_none(), "{:?}", visible.error);
    assert_eq!(visible.result.unwrap()["value"]["created"], true);
    let window = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert_eq!(window.runs.len(), 200);
    assert!(window.runs.iter().all(|run| run.id != hidden_run_id));
    assert_eq!(
        window
            .runs
            .iter()
            .filter(|run| run.status == WorkflowRunStatus::Running)
            .count(),
        1,
        "only the visible RUNNING run is inside the bounded snapshot"
    );
    assert_eq!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_dispatch_counts(hidden_issue)
            .unwrap(),
        (2, true)
    );

    // Idempotent re-dispatch of the hidden active issue must return the
    // existing run (created: false), not be rejected by the concurrency cap.
    let retried = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch_request(
            hidden_issue,
            hidden_task_id,
            hidden_worktree_id,
            base_now + 208 * 40_000,
        ),
    );
    assert!(retried.error.is_none(), "{:?}", retried.error);
    let retried_value = retried.result.unwrap()["value"].clone();
    assert_eq!(retried_value["created"], false);
    assert_eq!(
        retried_value["run"]["id"].as_str(),
        Some(hidden_run_id.as_str())
    );
    assert_eq!(retried_value["run"]["status"], "RUNNING");

    let hidden_view = board
        .list_bot_comms(BotCommsQuery {
            run_id: Some(hidden_run_id.clone()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(hidden_view.runs.len(), 1);
    assert_eq!(hidden_view.runs[0].status, WorkflowRunStatus::Running);

    // A visible active issue is idempotent for the same reason.
    let visible_retry = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch_request(
            "issue-dispatch-visible",
            visible_task_id,
            visible_worktree_id,
            base_now + 209 * 40_000,
        ),
    );
    assert!(visible_retry.error.is_none(), "{:?}", visible_retry.error);
    assert_eq!(visible_retry.result.unwrap()["value"]["created"], false);
    board.shutdown();
}

#[test]
fn daemon_dispatch_rejects_a_reserved_legacy_task() {
    let (root, board) = board_fixture("legacy-occupied");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    ledger.initialize().unwrap();
    ledger.claim("legacy", "project", "owner").unwrap();
    let task = new_task("project");
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree".into(),
            task_id: task.id.clone(),
            path: root.join("worktree").to_string_lossy().into_owned(),
            branch: "branch".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let rejected = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        json!({"dispatch":{"issueId":task.id,"taskId":task.id,"worktreeId":"worktree"}}),
    );
    assert_eq!(rejected.error.unwrap().code, protocol::ERR_LIMIT_EXCEEDED);
    assert!(
        board
            .list_bot_comms(BotCommsQuery::default())
            .unwrap()
            .runs
            .is_empty()
    );
    board.shutdown();
}

#[test]
fn workflow_dispatch_limit_rejection_leaves_no_run_lease_or_revision_delta() {
    let (_root, mut board) = board_fixture("dispatch-limit-rpc");
    board.set_max_concurrent_workers(1);
    let mut first_task = new_task("project");
    first_task.id = "task-dispatch-limit-a".into();
    let mut second_task = new_task("project");
    second_task.id = "task-dispatch-limit-b".into();
    board
        .repository
        .lock()
        .unwrap()
        .create_task(&first_task)
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .create_task(&second_task)
        .unwrap();
    for (task_id, worktree_id) in [
        ("task-dispatch-limit-a", "worktree-dispatch-limit-a"),
        ("task-dispatch-limit-b", "worktree-dispatch-limit-b"),
    ] {
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: worktree_id.into(),
                task_id: task_id.into(),
                path: format!("/tmp/{worktree_id}"),
                branch: worktree_id.into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let dispatch = |issue: &str, task: &str, worktree: &str, now: u64| {
        json!({
            "dispatch": {
                "issueId": issue,
                "taskId": task,
                "worktreeId": worktree,
                "daemonInstanceId": "daemon-test",
                "now": now
            }
        })
    };
    let base_now = super::now_millis();
    let first = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch(
            "issue-limit-a",
            "task-dispatch-limit-a",
            "worktree-dispatch-limit-a",
            base_now,
        ),
    );
    assert!(first.error.is_none(), "{:?}", first.error);
    let before = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    let rejected = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch(
            "issue-limit-b",
            "task-dispatch-limit-b",
            "worktree-dispatch-limit-b",
            base_now + 1_000,
        ),
    );
    assert_eq!(
        rejected
            .error
            .expect("a second new issue must be rejected by the global cap")
            .code,
        protocol::ERR_LIMIT_EXCEEDED
    );
    let after = board.list_bot_comms(BotCommsQuery::default()).unwrap();
    assert_eq!(
        after.revision, before.revision,
        "the rejected dispatch must not bump the revision"
    );
    assert_eq!(after.runs.len(), 1);
    assert_eq!(after.comms.len(), before.comms.len());
    assert_eq!(after.leases.len(), 1);
    assert_eq!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_dispatch_counts("issue-limit-b")
            .unwrap(),
        (1, false)
    );
    let retry = board_request(
        &board,
        protocol::WORKFLOW_DISPATCH,
        dispatch(
            "issue-limit-a",
            "task-dispatch-limit-a",
            "worktree-dispatch-limit-a",
            base_now + 2_000,
        ),
    );
    assert!(retry.error.is_none(), "{:?}", retry.error);
    assert_eq!(retry.result.unwrap()["value"]["created"], false);
    board.shutdown();
}

#[test]
fn worker_unregistration_only_removes_the_same_child_registration() {
    let (_root, board) = board_fixture("worker-unregister-identity");
    let first = spawn_pause_sleeper();
    let replacement = spawn_pause_sleeper();
    let key = worker_key("run-registry-identity", 1, 7, WorkerRole::Coder);
    board.register_worker(key.clone(), std::sync::Arc::clone(&first));
    board.register_worker(key.clone(), std::sync::Arc::clone(&replacement));
    board.unregister_worker_if_same(&key, &first);
    assert!(
        board
            .workers
            .lock()
            .unwrap()
            .get(&key)
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, &replacement)),
        "an old thread must not unregister a replacement Worker at the same key"
    );
    assert_eq!(board.runtime_status().unwrap().active_workers, 1);
    board.unregister_worker_if_same(&key, &replacement);
    assert_eq!(board.runtime_status().unwrap().active_workers, 0);
    let _ = first.lock().unwrap().terminate();
    let _ = replacement.lock().unwrap().terminate();
    board.shutdown();
}

#[test]
fn workflow_pause_with_stale_lease_epoch_does_not_terminate_new_epoch_workers() {
    let (board, run_id, old_epoch, worktree_id) = pause_test_run("pause-stale-epoch");
    let interjected = board_request(
        &board,
        protocol::WORKFLOW_INTERJECT,
        json!({
            "runId": run_id,
            "instruction": "steer the run",
            "mode": "INTERRUPT_AND_STEER",
            "idempotencyKey": "pause-stale-epoch-interject",
            "leaseEpoch": old_epoch,
            "now": super::now_millis()
        }),
    );
    assert!(interjected.error.is_none(), "{:?}", interjected.error);
    let new_epoch = old_epoch + 1;
    assert_eq!(
        interjected.result.unwrap()["value"]["leaseEpoch"].as_u64(),
        Some(new_epoch)
    );

    let worker = spawn_pause_sleeper();
    let worker_key = worker_key(&run_id, 1, new_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));

    let stale = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": old_epoch,
            "reason": "STALE_CALLER"
        }),
    );
    let error = stale.error.expect("a stale lease epoch must be rejected");
    assert_eq!(error.code, protocol::ERR_STALE_LEASE);
    assert!(
        board.workers.lock().unwrap().contains_key(&worker_key),
        "a stale workflow.pause must not terminate the new epoch Worker"
    );
    assert!(
        worker.lock().unwrap().try_wait().unwrap().is_none(),
        "the new epoch Worker must still be running"
    );
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, new_epoch, 0)
        .expect("the new epoch lease must remain active");
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Running);

    let missing = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": "run-does-not-exist",
            "leaseEpoch": new_epoch,
            "reason": "MISSING_RUN"
        }),
    );
    assert_eq!(
        missing.error.expect("an unknown run must be rejected").code,
        "NOT_FOUND"
    );
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));

    board.unregister_worker(&worker_key);
    let _ = worker.lock().unwrap().terminate();
    board.shutdown();
}

#[test]
fn epoch_bounded_termination_spares_a_newer_epoch_worker() {
    let (board, run_id, old_epoch, worktree_id) = pause_test_run("pause-epoch-bound");
    let interjected = board_request(
        &board,
        protocol::WORKFLOW_INTERJECT,
        json!({
            "runId": run_id,
            "instruction": "steer after the pause precheck",
            "mode": "INTERRUPT_AND_STEER",
            "idempotencyKey": "pause-epoch-bound-interject",
            "leaseEpoch": old_epoch,
            "now": super::now_millis()
        }),
    );
    assert!(interjected.error.is_none(), "{:?}", interjected.error);
    let new_epoch = old_epoch + 1;
    let old_worker = spawn_pause_sleeper();
    let new_worker = spawn_pause_sleeper();
    let old_key = worker_key(&run_id, 1, old_epoch, WorkerRole::Coder);
    let new_key = worker_key(&run_id, 1, new_epoch, WorkerRole::Coder);
    board.register_worker(old_key.clone(), std::sync::Arc::clone(&old_worker));
    board.register_worker(new_key.clone(), std::sync::Arc::clone(&new_worker));

    assert!(
        board.terminate_run_workers_up_to(&run_id, old_epoch),
        "workers at or below the bound must be terminated"
    );
    {
        let workers = board.workers.lock().unwrap();
        assert!(!workers.contains_key(&old_key));
        assert!(
            workers.contains_key(&new_key),
            "the bound must not terminate a worker registered under a newer epoch"
        );
    }
    // Windows delivers the job-object termination asynchronously; wait for
    // the bounded worker to exit instead of assuming it is already reaped.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match old_worker.lock().unwrap().try_wait().unwrap() {
            Some(_) => break,
            None if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            None => panic!("the old epoch worker must be terminated by the bound"),
        }
    }
    assert!(
        new_worker.lock().unwrap().try_wait().unwrap().is_none(),
        "the new epoch worker must still be running"
    );

    // The stale caller then reaches the database and is rejected, but the new
    // epoch worker and its lease remain untouched.
    let stale = board_request(
        &board,
        protocol::WORKFLOW_PAUSE,
        json!({
            "runId": run_id,
            "leaseEpoch": old_epoch,
            "reason": "STALE_CALLER_AFTER_BUMP"
        }),
    );
    assert_eq!(
        stale
            .error
            .expect("a stale lease epoch must be rejected")
            .code,
        protocol::ERR_STALE_LEASE
    );
    assert!(board.workers.lock().unwrap().contains_key(&new_key));
    assert!(new_worker.lock().unwrap().try_wait().unwrap().is_none());
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, new_epoch, 0)
        .expect("the new epoch lease must remain active");

    board.unregister_worker(&new_key);
    drop(new_worker);
    drop(old_worker);
    board.shutdown();
}

#[test]
fn workflow_interject_termination_failure_pauses_and_keeps_the_bumped_lease() {
    let (board, run_id, old_epoch, worktree_id) = pause_test_run("interject-termination");
    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, old_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));

    let interjected = board_request(
        &board,
        protocol::WORKFLOW_INTERJECT,
        json!({
            "runId": run_id,
            "instruction": "steer the run",
            "mode": "INTERRUPT_AND_STEER",
            "idempotencyKey": "interject-termination-failure",
            "leaseEpoch": old_epoch,
            "now": super::now_millis()
        }),
    );
    let error = interjected
        .error
        .expect("a failed worker termination must fail the interjection");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    let new_epoch = old_epoch + 1;
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));
    board
        .repository
        .lock()
        .unwrap()
        .assert_worktree_lease(&worktree_id, &run_id, new_epoch, 0)
        .expect("the bumped lease must remain while the old worker is still alive");
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(
        snapshot.comms.iter().any(|comm| {
            comm.idempotency_key
                == format!("pause-keep-lease:WORKER_TERMINATION_FAILED:{run_id}:{new_epoch}")
                && comm.payload_json.contains("\"leaseRetained\":true")
        }),
        "the interjection failure must record a retain-lease pause comm for the bumped epoch"
    );

    board.unregister_worker(&worker_key);
    drop(worker);
    board.shutdown();
}

#[test]
fn approved_action_with_an_expired_lease_after_termination_failure_pauses_and_keeps_the_lease() {
    let root = std::env::temp_dir().join(format!(
        "agenttermd-approved-expired-termination-{}-{}",
        std::process::id(),
        super::now_millis()
    ));
    fs::create_dir_all(root.join("worktree")).unwrap();
    let board = BoardService::open_for_test_with_runtime(
        &root.join("agentterm-board.sqlite3"),
        &root.join("agentterm-board-snapshot.json"),
        "daemon-test",
        true,
    )
    .unwrap();
    let mut task = new_task("project");
    task.id = "task-approved-expired".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-approved-expired".into(),
            task_id: task.id.clone(),
            path: root.join("worktree").to_string_lossy().into_owned(),
            branch: "approved-expired".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatch = board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-approved-expired".into(),
            task_id: task.id.clone(),
            worktree_id: "worktree-approved-expired".into(),
            daemon_instance_id: "daemon-test".into(),
            budgets: agentterm_core::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: super::now_millis(),
        })
        .unwrap();
    let run_id = dispatch.run.id.clone();
    let requested = board_request(
        &board,
        protocol::WORKFLOW_REQUEST_APPROVAL,
        json!({
            "runId": run_id,
            "actionType": "git_push",
            "command": "git push origin feat/expired",
            "leaseEpoch": dispatch.lease.lease_epoch,
            "idempotencyKey": "approved-expired-request",
            "now": super::now_millis()
        }),
    );
    assert!(requested.error.is_none(), "{:?}", requested.error);
    let inbox = board.inbox_snapshot().unwrap();
    let pending = inbox.approvals.first().expect("pending approval");
    let approval_id = pending.approval_id.clone();
    let pending_epoch = pending.lease_epoch;

    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, pending_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), worker);

    // Decide at an old timestamp: the approved decision checks the lease at
    // `now` (still valid there) and renews it to `now + 30s`, which is already
    // in the past for the real clock used by the keeping-lease pause write.
    let decided = board_request(
        &board,
        protocol::WORKFLOW_DECIDE_APPROVAL,
        json!({
            "approvalId": approval_id,
            "approve": true,
            "leaseEpoch": pending_epoch,
            "idempotencyKey": "approved-expired-approve",
            "now": 1_000u64
        }),
    );
    let error = decided
        .error
        .expect("termination failure must fail the approval");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    assert!(error.retryable);
    assert!(
        error.message.contains("运行已暂停但租约仍保留"),
        "an expired lease during termination must still reach the paused state: {}",
        error.message
    );
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));

    let approved_epoch = pending_epoch + 1;
    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .expect("run remains");
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert!(
        snapshot.comms.iter().any(|comm| {
            comm.idempotency_key
                == format!(
                    "pause-keep-lease:{}:{run_id}:{approved_epoch}",
                    protocol::ERR_WORKER_TERMINATION_FAILED
                )
                && comm.payload_json.contains("\"leaseRetained\":true")
        }),
        "the approved path must record the expired-lease keeping pause comm"
    );
    let lease = snapshot
        .leases
        .iter()
        .find(|lease| lease.run_id == run_id && lease.lease_epoch == approved_epoch)
        .expect("the bumped lease must remain while the old worker is still alive");
    assert!(
        lease.expires_at <= super::now_millis(),
        "the lease is past its expiry but retained: {lease:?}"
    );

    board.unregister_worker(&worker_key);
    board.shutdown();
}

#[test]
fn interject_with_an_expired_lease_after_termination_failure_pauses_and_keeps_the_lease() {
    let (board, run_id, old_epoch, _worktree_id) = pause_test_run("interject-expired-termination");
    let worker = spawn_pause_sleeper();
    let poisoned = std::sync::Arc::clone(&worker);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock worker to poison it");
        panic!("poison worker mutex");
    })
    .join();
    let worker_key = worker_key(&run_id, 1, old_epoch, WorkerRole::Coder);
    board.register_worker(worker_key.clone(), std::sync::Arc::clone(&worker));

    // Interjecting at an old timestamp passes the lease check there but renews
    // the bumped lease to `now + 30s`, already expired for the real clock the
    // keeping-lease pause write uses.
    let interjected = board_request(
        &board,
        protocol::WORKFLOW_INTERJECT,
        json!({
            "runId": run_id,
            "instruction": "steer the expired run",
            "mode": "INTERRUPT_AND_STEER",
            "idempotencyKey": "interject-expired-termination",
            "leaseEpoch": old_epoch,
            "now": 1_000u64
        }),
    );
    let error = interjected
        .error
        .expect("a failed worker termination must fail the interjection");
    assert_eq!(error.code, protocol::ERR_WORKER_TERMINATION_FAILED);
    assert!(
        error.message.contains("运行已暂停但租约仍保留"),
        "an expired lease during termination must still reach the paused state: {}",
        error.message
    );
    let new_epoch = old_epoch + 1;
    assert!(board.workers.lock().unwrap().contains_key(&worker_key));

    let snapshot = board
        .repository
        .lock()
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .expect("run remains");
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    let lease = snapshot
        .leases
        .iter()
        .find(|lease| lease.run_id == run_id && lease.lease_epoch == new_epoch)
        .expect("the bumped lease must remain while the old worker is still alive");
    assert!(
        lease.expires_at <= super::now_millis(),
        "the lease is past its expiry but retained: {lease:?}"
    );
    assert!(
        snapshot.comms.iter().any(|comm| {
            comm.idempotency_key
                == format!(
                    "pause-keep-lease:{}:{run_id}:{new_epoch}",
                    protocol::ERR_WORKER_TERMINATION_FAILED
                )
                && comm.payload_json.contains("\"leaseRetained\":true")
        }),
        "the interjection must record the expired-lease keeping pause comm"
    );

    board.unregister_worker(&worker_key);
    drop(worker);
    board.shutdown();
}

#[test]
fn wall_clock_timeout_terminates_worker_and_releases_the_run() {
    let _env_lock = crate::workflow_runtime::TEST_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let root = std::env::temp_dir().join(format!(
        "agentterm-wall-timeout-{}-{}",
        std::process::id(),
        super::now_millis()
    ));
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&project)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(project.join("README.md"), "test\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "initial"]);

    let previous = ["AGENTTERM_CODER_BIN", "AGENTTERM_CODER_ARGS_JSON"]
        .map(|key| (key, std::env::var_os(key)));
    if cfg!(windows) {
        let script = root.join("slow.cmd");
        fs::write(&script, "@echo off\r\nping -n 30 127.0.0.1 >NUL\r\n").unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", &script);
            std::env::set_var("AGENTTERM_CODER_ARGS_JSON", "[]");
        }
    } else {
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", "/bin/sh");
            std::env::set_var("AGENTTERM_CODER_ARGS_JSON", r#"["-c","sleep 30"]"#);
        }
    }
    let board = BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("snapshot.json"),
        "daemon-wall-timeout",
    )
    .unwrap();
    let mut task = new_task(&project.canonicalize().unwrap().to_string_lossy());
    task.id = "task-wall".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "worktree-wall".into(),
            task_id: task.id.clone(),
            path: project
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            branch: "wall-timeout".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let dispatch = board
        .dispatch_workflow(agentterm_core::automation::WorkflowDispatch {
            run_id: String::new(),
            issue_id: task.id.clone(),
            task_id: task.id.clone(),
            worktree_id: "worktree-wall".into(),
            daemon_instance_id: "daemon-wall-timeout".into(),
            budgets: agentterm_core::automation::WorkflowBudgets {
                max_wall_secs: 1,
                ..Default::default()
            },
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: super::now_millis(),
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let snapshot = board
            .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
            .unwrap();
        if snapshot.runs.first().is_some_and(|run| {
            run.status == agentterm_core::automation::WorkflowRunStatus::Paused
                && run.pause_reason.as_deref() == Some("MAX_WALL_SECS")
        }) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{snapshot:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .assert_worktree_lease(
                "worktree-wall",
                &dispatch.run.id,
                dispatch.lease.lease_epoch,
                0,
            )
            .is_err(),
        "a MAX_WALL_SECS pause releases the worktree lease"
    );
    board.shutdown();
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
fn writer_survives_panics_and_drops_slow_subscribers() {
    let (_root, board) = board_fixture("writer-panic");
    let error = board
        .execute::<()>(
            None,
            super::ChangeKind::None,
            |_| Vec::new(),
            |_| panic!("simulated writer panic"),
        )
        .unwrap_err();
    assert_eq!(error.code, "INTERNAL");
    board.snapshot().unwrap();

    let subscribers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    subscribers.lock().unwrap().push(sender);
    super::broadcast(&subscribers, protocol::board_changed_seq(1, 1));
    super::broadcast(&subscribers, protocol::board_changed_seq(2, 2));
    assert!(subscribers.lock().unwrap().is_empty());
    drop(receiver);
}

fn board_snapshot(response: RpcResponse) -> BoardSnapshot {
    let response_error = response.error;
    assert!(response_error.is_none(), "{response_error:?}");
    let result = response.result.unwrap();
    assert_eq!(result["kind"], "Board");
    serde_json::from_value(result["value"].clone()).unwrap()
}

fn workflow_graph(current_node_id: &str) -> WorkflowGraph {
    WorkflowGraph {
        id: "graph-rpc".into(),
        project_id: "project".into(),
        task_id: "task-1".into(),
        worktree_id: "w1".into(),
        owner_session_id: "session-1".into(),
        current_node_id: current_node_id.into(),
        nodes: vec![
            WorkflowNode {
                id: "coder".into(),
                kind: WorkflowNodeKind::Bot,
                role: WorkflowRole::Coder,
                project_id: "project".into(),
                task_id: "task-1".into(),
                worktree_id: "w1".into(),
                session_id: "session-1".into(),
            },
            WorkflowNode {
                id: "reviewer".into(),
                kind: WorkflowNodeKind::Bot,
                role: WorkflowRole::Reviewer,
                project_id: "project".into(),
                task_id: "task-1".into(),
                worktree_id: "w1".into(),
                session_id: "session-2".into(),
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "review".into(),
                from_node_id: "coder".into(),
                to_node_id: "reviewer".into(),
                edge_type: WorkflowEdgeType::ReviewLoop,
                direction_permission: DirectionPermission::ReadOnly,
                requires_human_approval: false,
                authorized: true,
            },
            WorkflowEdge {
                id: "merge".into(),
                from_node_id: "reviewer".into(),
                to_node_id: "coder".into(),
                edge_type: WorkflowEdgeType::Merge,
                direction_permission: DirectionPermission::HumanGate,
                requires_human_approval: true,
                authorized: true,
            },
        ],
    }
}

#[test]
fn workflow_rpc_cas_events_and_human_gate_use_stable_errors() {
    let (_root, board) = board_fixture("workflow-rpc");
    let mut task = new_task("project");
    task.id = "task-1".into();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: "w1".into(),
            task_id: "task-1".into(),
            path: "/tmp/workflow-w1".into(),
            branch: "workflow".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    board.revision.store(2, std::sync::atomic::Ordering::SeqCst);
    let events = board.subscribe();
    let binding = |session_id: &str, expected_revision: u64| {
        json!({
            "projectId": "project",
            "taskId": "task-1",
            "worktreeId": "w1",
            "sessionId": session_id,
            "expectedRevision": expected_revision
        })
    };
    let upsert = board_request(
        &board,
        protocol::WORKFLOW_UPSERT,
        json!({
            "binding": binding("session-1", 2),
            "graph": workflow_graph("coder")
        }),
    );
    assert!(upsert.error.is_none(), "{:?}", upsert.error);
    assert_eq!(upsert.result.as_ref().unwrap()["kind"], "Workflow");
    let event = events.try_recv().unwrap();
    assert_eq!(event.method, protocol::WORKFLOW_CHANGED);
    assert_eq!(event.params["revision"], 3);
    let resync = events.try_recv().unwrap();
    assert_eq!(resync.method, protocol::BOARD_CHANGED);
    assert_eq!(resync.params["revision"], 3);

    let advance = board_request(
        &board,
        protocol::WORKFLOW_ADVANCE,
        json!({
            "binding": binding("session-1", 3),
            "graphId": "graph-rpc",
            "edgeId": "review"
        }),
    );
    assert!(advance.error.is_none());
    let stale = board_request(
        &board,
        protocol::WORKFLOW_ADVANCE,
        json!({
            "binding": binding("session-1", 3),
            "graphId": "graph-rpc",
            "edgeId": "review"
        }),
    );
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");

    let mut merge_graph = workflow_graph("reviewer");
    merge_graph.id = "graph-merge".into();
    let upsert_merge = board_request(
        &board,
        protocol::WORKFLOW_UPSERT,
        json!({
            "binding": binding("session-1", 4),
            "graph": merge_graph
        }),
    );
    assert!(upsert_merge.error.is_none());
    let human_gate = board_request(
        &board,
        protocol::WORKFLOW_ADVANCE,
        json!({
            "binding": binding("session-2", 5),
            "graphId": "graph-merge",
            "edgeId": "merge"
        }),
    );
    assert_eq!(human_gate.error.unwrap().code, "HUMAN_APPROVAL_REQUIRED");
}

fn new_task(project_id: &str) -> BoardTask {
    BoardTask {
        id: "task-project-id".into(),
        project_id: project_id.into(),
        title: "项目路径校验".into(),
        source_system: None,
        source_task_id: None,
        source_description: None,
        source_url: None,
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Todo,
        max_review_rounds: 1,
        review_round: 0,
        human_approved: false,
        active_attempt_id: None,
        writer_lease_id: None,
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
fn board_task_create_rejects_empty_or_parent_project_id() {
    let (_root, board) = board_fixture("task-project-id");
    for project_id in ["", "   ", "..", "../outside", "project/../outside"] {
        let response = board_request(
            &board,
            protocol::BOARD_TASK_CREATE,
            json!({ "task": new_task(project_id) }),
        );
        assert_eq!(
            response.error.expect("invalid project id must fail").code,
            "INVALID_PARAMS",
            "project_id={project_id:?}"
        );
    }
    assert!(board.snapshot().unwrap().tasks.is_empty());
}

#[test]
fn worktree_link_check_accepts_plain_descendants_below_project_root() {
    let project = temp_board_project("worktree-plain-descendant");
    fs::create_dir_all(project.join("worktrees").join("feature")).unwrap();
    assert!(super::path_has_no_links(&project, std::path::Path::new("worktrees/feature")).unwrap());
}

#[cfg(unix)]
#[test]
fn worktree_link_check_ignores_project_ancestors_and_rejects_linked_children() {
    use std::os::unix::fs::symlink;

    let base = temp_board_project("worktree-link-boundary");
    let outside = temp_board_project("worktree-link-outside");
    let project_under_link = base.join("linked-ancestor");
    symlink(&outside, &project_under_link).unwrap();
    fs::create_dir_all(project_under_link.join("child")).unwrap();
    assert!(super::path_has_no_links(&project_under_link, std::path::Path::new("child")).unwrap());

    let project = base.join("plain-project");
    fs::create_dir_all(&project).unwrap();
    symlink(&outside, project.join("linked-child")).unwrap();
    assert!(!super::path_has_no_links(&project, std::path::Path::new("linked-child")).unwrap());
}

#[test]
fn board_rpc_runs_the_complete_state_machine_and_maps_stable_errors() {
    let (root, board) = board_fixture("state-machine");
    let project_root = root.canonicalize().unwrap();
    let task = BoardTask {
        id: "task-1".into(),
        project_id: project_root.to_string_lossy().into_owned(),
        title: "完整评审闭环".into(),
        source_system: None,
        source_task_id: None,
        source_description: None,
        source_url: None,
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Done,
        max_review_rounds: 2,
        review_round: 2,
        human_approved: true,
        active_attempt_id: Some("forged".into()),
        writer_lease_id: Some("forged".into()),
        created_at: 1,
        updated_at: 1,
    };

    let stale = board_request(
        &board,
        protocol::BOARD_TASK_CREATE,
        json!({ "task": task, "expectedRevision": 99 }),
    );
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
    let created = board_snapshot(board_request(
        &board,
        protocol::BOARD_TASK_CREATE,
        json!({ "task": task }),
    ));
    assert_eq!(created.tasks[0].status, BoardStatus::Todo);
    assert_eq!(created.tasks[0].review_round, 0);
    assert!(!created.tasks[0].human_approved);
    assert_eq!(created.tasks[0].active_attempt_id, None);
    assert_eq!(created.tasks[0].writer_lease_id, None);

    let relative = board_request(
        &board,
        protocol::BOARD_WORKTREE_ATTACH,
        json!({
            "worktree": WorktreeRecord {
                id: "bad".into(),
                task_id: "task-1".into(),
                path: "worktree".into(),
                branch: "bad".into(),
                writer_lease_id: None,
                archived: false,
            }
        }),
    );
    assert_eq!(relative.error.unwrap().code, "INVALID_PARAMS");

    let worktree_path = root.join("worktree").canonicalize().unwrap();
    board_snapshot(board_request(
        &board,
        protocol::BOARD_WORKTREE_ATTACH,
        json!({
            "worktree": WorktreeRecord {
                id: "worktree-1".into(),
                task_id: "task-1".into(),
                path: worktree_path.to_string_lossy().into_owned(),
                branch: "review-loop".into(),
                writer_lease_id: Some("forged".into()),
                archived: true,
            }
        }),
    ));
    let outside = temp_board_project("outside-project");
    let cross_project = board_request(
        &board,
        protocol::BOARD_WORKTREE_ATTACH,
        json!({
            "worktree": WorktreeRecord {
                id: "outside".into(),
                task_id: "task-1".into(),
                path: outside.to_string_lossy().into_owned(),
                branch: "outside".into(),
                writer_lease_id: None,
                archived: false,
            }
        }),
    );
    assert_eq!(cross_project.error.unwrap().code, "INVALID_PARAMS");
    board_snapshot(board_request(
        &board,
        protocol::BOARD_LEASE_ACQUIRE,
        json!({ "worktreeId": "worktree-1", "leaseId": "lease-1" }),
    ));
    let conflict = board_request(
        &board,
        protocol::BOARD_LEASE_ACQUIRE,
        json!({ "worktreeId": "worktree-1", "leaseId": "lease-2" }),
    );
    assert_eq!(conflict.error.unwrap().code, "CONFLICT");

    let coder = |id: &str| AttemptRecord {
        id: id.into(),
        task_id: "task-1".into(),
        worktree_id: "worktree-1".into(),
        role: AttemptRole::Coder,
        status: AttemptStatus::Running,
        session_id: None,
        summary: "编码自测".into(),
        started_at: 1,
        ended_at: None,
    };
    board_snapshot(board_request(
        &board,
        protocol::BOARD_ATTEMPT_START,
        json!({ "attempt": coder("coder-1"), "leaseId": "lease-1" }),
    ));
    board_snapshot(board_request(
        &board,
        protocol::BOARD_STEER,
        json!({
            "input": {
                "taskId": "task-1",
                "worktreeId": "worktree-1",
                "attemptId": "coder-1",
                "leaseId": "lease-1",
                "instruction": "补边界测试"
            }
        }),
    ));

    let reviewer = |id: &str| AttemptRecord {
        id: id.into(),
        task_id: "task-1".into(),
        worktree_id: "worktree-1".into(),
        role: AttemptRole::Reviewer,
        status: AttemptStatus::Running,
        session_id: None,
        summary: "异构评审".into(),
        started_at: 1,
        ended_at: None,
    };
    let first_reviewer = reviewer("reviewer-1");
    board_snapshot(board_request(
        &board,
        protocol::BOARD_ATTEMPT_START,
        json!({ "attempt": first_reviewer, "leaseId": null }),
    ));
    board_snapshot(board_request(
        &board,
        protocol::BOARD_COMMENT_ADD,
        json!({
            "comment": ReviewComment {
                id: None,
                task_id: "task-1".into(),
                worktree_id: "worktree-1".into(),
                attempt_id: Some(first_reviewer.id.clone()),
                file_path: "src/lib.rs".into(),
                line: 8,
                side: "new".into(),
                body: "请补测试".into(),
                author_role: AttemptRole::Reviewer,
                created_at: 1,
            }
        }),
    ));
    let after_reject = board_snapshot(board_request(
        &board,
        protocol::BOARD_REVIEWER_DECISION,
        json!({
            "input": {
                "taskId": "task-1",
                "passed": false,
                "summary": "第一轮打回"
            }
        }),
    ));
    assert_eq!(after_reject.tasks[0].status, BoardStatus::InProgress);
    assert_eq!(after_reject.tasks[0].review_round, 1);

    board_snapshot(board_request(
        &board,
        protocol::BOARD_ATTEMPT_START,
        json!({ "attempt": coder("coder-2"), "leaseId": "lease-1" }),
    ));
    let second_reviewer = reviewer("reviewer-2");
    board_snapshot(board_request(
        &board,
        protocol::BOARD_ATTEMPT_START,
        json!({ "attempt": second_reviewer, "leaseId": null }),
    ));
    let blocked = board_snapshot(board_request(
        &board,
        protocol::BOARD_REVIEWER_DECISION,
        json!({
            "input": {
                "taskId": "task-1",
                "passed": false,
                "summary": "达到轮次上限"
            }
        }),
    ));
    assert_eq!(blocked.tasks[0].status, BoardStatus::Blocked);
    assert_eq!(blocked.tasks[0].review_round, 2);

    let stale = board_request(
        &board,
        protocol::BOARD_HUMAN_FINALIZE,
        json!({
            "taskId": "task-1",
            "reviewedRunId": "stale-run",
            "reviewedCommitSha": "obsolete-commit"
        }),
    );
    assert!(stale.error.is_some());
    let done = board_snapshot(board_request(
        &board,
        protocol::BOARD_HUMAN_FINALIZE,
        json!({ "taskId": "task-1" }),
    ));
    assert_eq!(done.tasks[0].status, BoardStatus::Done);
    assert!(done.tasks[0].human_approved);
    assert_eq!(done.review_comments.len(), 1);
    assert!(done.task_events.iter().any(|event| event.kind == "Steer"));
    assert!(
        done.task_events
            .iter()
            .any(|event| event.kind == "HumanApproval")
    );
}

#[test]
fn board_changed_events_are_emitted_after_successful_mutations_only() {
    let (_root, board) = board_fixture("events");
    let events = board.subscribe();
    let invalid = board_request(
        &board,
        protocol::BOARD_LEASE_ACQUIRE,
        json!({ "worktreeId": "missing", "leaseId": "lease" }),
    );
    assert!(invalid.error.is_some());
    assert!(events.try_recv().is_err());

    let task = BoardTask {
        id: "task-event".into(),
        project_id: "project".into(),
        title: "事件".into(),
        source_system: None,
        source_task_id: None,
        source_description: None,
        source_url: None,
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Todo,
        max_review_rounds: 1,
        review_round: 0,
        human_approved: false,
        active_attempt_id: None,
        writer_lease_id: None,
        created_at: 1,
        updated_at: 1,
    };
    board_snapshot(board_request(
        &board,
        protocol::BOARD_TASK_CREATE,
        json!({ "task": task }),
    ));
    let event = events.try_recv().unwrap();
    assert_eq!(event.method, protocol::BOARD_CHANGED);
    assert_eq!(event.params["revision"], 1);
    assert_eq!(board.snapshot().unwrap().tasks.len(), 1);
}

#[test]
fn mobile_permission_response_updates_the_same_session_state() {
    let state = new_state();
    state.lock().unwrap().sessions.push(SessionSnapshot {
        id: "s1".into(),
        project_id: None,
        tool_id: "codex".into(),
        title: None,
        state: SessionState::WaitingApproval,
        revision: 3,
    });
    add_approval(
        &state,
        ApprovalRequest {
            request_id: "a1".into(),
            session_id: "s1".into(),
            prompt: "确认".into(),
            options: vec![ApprovalOption {
                id: "allow".into(),
                label: "允许".into(),
            }],
            revision: 3,
        },
    )
    .unwrap();
    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "r1".into(),
            method: "acp/permissionRespond".into(),
            params: serde_json::json!({ "sessionId": "s1", "requestId": "a1", "optionId": "allow", "expectedRevision": 3 }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(response.error.is_none());
    assert!(state.lock().unwrap().approvals.is_empty());
    assert_eq!(
        state.lock().unwrap().approval_responses[0]
            .session_id
            .as_deref(),
        Some("s1")
    );
    assert_eq!(
        state.lock().unwrap().sessions[0].state,
        SessionState::Running
    );
}

#[test]
fn mobile_approval_receipt_matches_request_and_uses_backend_revision() {
    let state = new_state();
    let pairing_digest = [0x63; 32];
    let expected_revision = 7;
    {
        let mut guard = state.lock().unwrap();
        guard.mobile_pairing = Some((
            pairing_digest,
            std::time::Instant::now() + std::time::Duration::from_secs(60),
        ));
        guard.sessions.push(SessionSnapshot {
            id: "s1".into(),
            project_id: None,
            tool_id: "codex".into(),
            title: None,
            state: SessionState::WaitingApproval,
            revision: expected_revision,
        });
    }
    add_approval(
        &state,
        ApprovalRequest {
            request_id: "a1".into(),
            session_id: "s1".into(),
            prompt: "确认".into(),
            options: vec![ApprovalOption {
                id: "allow".into(),
                label: "允许".into(),
            }],
            revision: expected_revision,
        },
    )
    .unwrap();
    let response = handle_mobile_request(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "mobile-receipt".into(),
            method: "acp/permissionRespond".into(),
            params: json!({
                "sessionId": "s1",
                "requestId": "a1",
                "optionId": "allow",
                "expectedRevision": expected_revision,
            }),
        },
        &state,
        pairing_digest,
    );
    assert!(response.error.is_none());
    let result = response.result.expect("Approval result");
    assert_eq!(result["kind"], "Approval");
    let receipt = &result["value"];
    assert_eq!(receipt["requestId"], "a1");
    assert_eq!(receipt["sessionId"], "s1");
    assert_eq!(receipt["optionId"], "allow");
    let revision = receipt["revision"].as_u64().expect("backend revision");
    assert!(revision > 0);
    assert_ne!(revision, expected_revision);
    assert_eq!(state.lock().unwrap().revision, revision);
}

#[test]
fn syncing_permission_replaces_old_session_pending_without_losing_current_response() {
    let state = new_state();
    state.lock().unwrap().sessions.push(SessionSnapshot {
        id: "s1".into(),
        project_id: None,
        tool_id: "dsh".into(),
        title: None,
        state: SessionState::WaitingApproval,
        revision: 3,
    });
    let approval = |request_id: &str, revision: u64| ApprovalRequest {
        request_id: request_id.into(),
        session_id: "s1".into(),
        prompt: "确认".into(),
        options: vec![ApprovalOption {
            id: "allow".into(),
            label: "允许".into(),
        }],
        revision,
    };

    sync_approval(&state, approval("old", 5)).unwrap();
    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "r-old".into(),
            method: "acp/permissionRespond".into(),
            params: serde_json::json!({
                "sessionId": "s1",
                "requestId": "old",
                "optionId": "allow",
                "expectedRevision": 5
            }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(response.error.is_none());
    sync_approval(&state, approval("new", 7)).unwrap();
    {
        let guard = state.lock().unwrap();
        assert_eq!(guard.approvals.len(), 1);
        assert!(guard.approvals.contains_key("new"));
        assert_eq!(guard.approval_responses.len(), 1);
        assert_eq!(guard.approval_responses[0].request_id, "old");
    }
    sync_approval(&state, approval("old", 5)).unwrap();
    assert!(state.lock().unwrap().approvals.contains_key("new"));

    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "r2".into(),
            method: "acp/permissionRespond".into(),
            params: serde_json::json!({
                "sessionId": "s1",
                "requestId": "new",
                "optionId": "allow",
                "expectedRevision": 7
            }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(response.error.is_none());
    sync_approval(&state, approval("old", 5)).unwrap();
    sync_approval(&state, approval("new", 7)).unwrap();
    let guard = state.lock().unwrap();
    assert!(guard.approvals.is_empty());
    assert_eq!(guard.approval_responses.len(), 2);
    assert_eq!(guard.approval_responses[0].request_id, "old");
    assert_eq!(guard.approval_responses[1].request_id, "new");
    drop(guard);

    let drained = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "drain".into(),
            method: "acp/drainPermissionResponses".into(),
            params: serde_json::json!({ "sessionId": "s1" }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(drained.error.is_none());
    let result = drained.result.unwrap();
    assert_eq!(result["kind"], "ApprovalResponses");
    assert_eq!(result["value"].as_array().unwrap().len(), 2);
    assert_eq!(result["value"][0]["requestId"], "old");
    assert_eq!(result["value"][1]["requestId"], "new");
    assert!(state.lock().unwrap().approval_responses.is_empty());
}

#[test]
fn permission_request_id_cannot_be_rebound_across_sessions() {
    let state = new_state();
    for session_id in ["s1", "s2"] {
        state.lock().unwrap().sessions.push(SessionSnapshot {
            id: session_id.into(),
            project_id: None,
            tool_id: "dsh".into(),
            title: None,
            state: SessionState::WaitingApproval,
            revision: 1,
        });
    }
    let approval = |session_id: &str| ApprovalRequest {
        request_id: "shared-id".into(),
        session_id: session_id.into(),
        prompt: "确认".into(),
        options: vec![ApprovalOption {
            id: "allow".into(),
            label: "允许".into(),
        }],
        revision: 1,
    };
    sync_approval(&state, approval("s1")).unwrap();
    let error = sync_approval(&state, approval("s2")).unwrap_err();
    assert_eq!(error.code, "CONFLICT");
    let guard = state.lock().unwrap();
    assert_eq!(guard.approvals.len(), 1);
    assert_eq!(guard.approvals["shared-id"].session_id, "s1");
}

#[test]
fn stale_permission_clear_cannot_remove_newer_approval() {
    let state = new_state();
    state.lock().unwrap().sessions.push(SessionSnapshot {
        id: "s1".into(),
        project_id: None,
        tool_id: "dsh".into(),
        title: None,
        state: SessionState::WaitingApproval,
        revision: 1,
    });
    sync_approval(
        &state,
        ApprovalRequest {
            request_id: "current".into(),
            session_id: "s1".into(),
            prompt: "确认".into(),
            options: vec![ApprovalOption {
                id: "allow".into(),
                label: "允许".into(),
            }],
            revision: 7,
        },
    )
    .unwrap();
    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "clear-stale".into(),
            method: "acp/permissionClear".into(),
            params: serde_json::json!({ "sessionId": "s1", "revision": 6 }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(response.error.is_none());
    let guard = state.lock().unwrap();
    assert!(guard.approvals.contains_key("current"));
    drop(guard);

    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "clear-current".into(),
            method: "acp/permissionClear".into(),
            params: serde_json::json!({ "sessionId": "s1", "revision": 8 }),
        },
        &state,
        None,
        "daemon-test",
    );
    assert!(response.error.is_none());
    assert!(state.lock().unwrap().approvals.is_empty());
}

#[test]
fn lan_host_requires_an_explicit_user_switch() {
    let response = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "r1".into(),
            method: "host/register".into(),
            params: serde_json::json!({ "id": "host-1", "name": "LAN", "address": "192.168.1.4:0", "transport": "lan" }),
        },
        &new_state(),
        None,
        "daemon-test",
    );
    assert_eq!(response.error.unwrap().code, "HOST_DISABLED");
}

#[test]
fn closing_and_reopening_a_client_keeps_the_daemon_session_snapshot() {
    let state = new_state();
    let register = RpcRequest {
        jsonrpc: "2.0".into(),
        id: "register".into(),
        method: "session/register".into(),
        params: serde_json::json!({ "id": "s-reconnect", "toolId": "codex", "title": "持续会话" }),
    };
    assert!(
        handle_with_board(register, &state, None, "daemon-test")
            .error
            .is_none()
    );
    let reopened = handle_with_board(
        RpcRequest {
            jsonrpc: "2.0".into(),
            id: "list".into(),
            method: "session/list".into(),
            params: serde_json::Value::Null,
        },
        &state,
        None,
        "daemon-test",
    );
    let result = reopened.result.unwrap();
    let sessions = result.get("value").unwrap().as_array().unwrap();
    assert_eq!(
        sessions[0].get("id").and_then(serde_json::Value::as_str),
        Some("s-reconnect")
    );
}

#[test]
fn bot_comms_list_filters_active_runs_and_worktrees_over_the_wire() {
    let (root, board) = board_fixture("bot-comms-run-filter-rpc");
    let task_template = new_task("project");
    for suffix in ["a", "b", "c"] {
        let task_id = format!("task-bot-comms-filter-{suffix}");
        let worktree_id = format!("worktree-filter-{suffix}");
        let mut task = task_template.clone();
        task.id = task_id.clone();
        board.repository.lock().unwrap().create_task(&task).unwrap();
        board
            .repository
            .lock()
            .unwrap()
            .attach_worktree(&WorktreeRecord {
                id: worktree_id.clone(),
                task_id,
                path: root.join(&worktree_id).to_string_lossy().into_owned(),
                branch: worktree_id,
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let dispatch = |issue_id: &str, task_id: &str, worktree_id: &str, now: u64| {
        board
            .repository
            .lock()
            .unwrap()
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: issue_id.into(),
                task_id: task_id.into(),
                worktree_id: worktree_id.into(),
                daemon_instance_id: "daemon-test".into(),
                budgets: agentterm_core::automation::WorkflowBudgets::default(),
                initial_instruction: None,
                verification_argv: Vec::new(),
                coder_cli: None,
                reviewer_cli: None,
                child_pid: None,
                child_start_ts: None,
                now,
            })
            .unwrap()
    };
    let older_active = dispatch(
        "issue-filter-a",
        "task-bot-comms-filter-a",
        "worktree-filter-a",
        1_000,
    );
    let newer_active = dispatch(
        "issue-filter-b",
        "task-bot-comms-filter-b",
        "worktree-filter-b",
        1_100,
    );
    let newer_paused = dispatch(
        "issue-filter-c",
        "task-bot-comms-filter-c",
        "worktree-filter-c",
        2_000,
    );
    board
        .repository
        .lock()
        .unwrap()
        .pause_workflow(
            &newer_paused.run.id,
            newer_paused.lease.lease_epoch,
            "BOT_COMMS_FILTER_TEST",
            3_000,
        )
        .unwrap();

    // The historical `{ limit: 1 }` shape (what AskOrchestrator used to send)
    // silently returns only the newest PAUSED run.
    let bounded = board_request(&board, protocol::BOT_COMMS_LIST, json!({ "limit": 1 }));
    assert!(bounded.error.is_none(), "{:?}", bounded.error);
    let bounded = bounded.result.unwrap()["value"].clone();
    assert_eq!(bounded["runs"].as_array().unwrap().len(), 1);
    assert_eq!(
        bounded["runs"][0]["id"].as_str(),
        Some(newer_paused.run.id.as_str())
    );
    assert_eq!(bounded["runsTruncated"], true);
    assert_eq!(bounded["comms"].as_array().unwrap().len(), 1);

    // AskOrchestrator's camelCase query: server-side RUNNING filter with its
    // own runs window, while `limit` still caps the comms page at one row.
    let active = board_request(
        &board,
        protocol::BOT_COMMS_LIST,
        json!({ "limit": 1, "runStatus": "RUNNING", "runLimit": 200 }),
    );
    assert!(active.error.is_none(), "{:?}", active.error);
    let active = active.result.unwrap()["value"].clone();
    let active_ids = active["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        active_ids,
        vec![newer_active.run.id.as_str(), older_active.run.id.as_str()]
    );
    assert_eq!(active["runsTruncated"], false);
    assert_eq!(active["comms"].as_array().unwrap().len(), 1);

    // WorktreeReviewPanel's camelCase query: the worktree scope applies to
    // runs and leases server-side.
    let scoped = board_request(
        &board,
        protocol::BOT_COMMS_LIST,
        json!({ "limit": 200, "worktreeId": "worktree-filter-a" }),
    );
    assert!(scoped.error.is_none(), "{:?}", scoped.error);
    let scoped = scoped.result.unwrap()["value"].clone();
    assert_eq!(scoped["runs"].as_array().unwrap().len(), 1);
    assert_eq!(
        scoped["runs"][0]["id"].as_str(),
        Some(older_active.run.id.as_str())
    );
    let scoped_leases = scoped["leases"].as_array().unwrap();
    assert_eq!(scoped_leases.len(), 1);
    assert_eq!(
        scoped_leases[0]["worktreeId"].as_str(),
        Some("worktree-filter-a")
    );
    assert_eq!(
        scoped_leases[0]["runId"].as_str(),
        Some(older_active.run.id.as_str())
    );
    board.shutdown();
}

fn exited_workflow_owner() -> String {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "exit", "0"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exit 0"]);
        command
    };
    let mut child = command.spawn().unwrap();
    let pid = child.id();
    assert!(child.wait().unwrap().success());
    let owner = format!("{pid}-1");
    assert!(agentterm_core::task_ledger::owner_has_exited(&owner));
    owner
}

fn workflow_crash_fixture(label: &str) -> (PathBuf, BoardService, String, String) {
    let (root, board) = board_fixture(label);
    let project_id = temp_board_project(&format!("{label}-project"))
        .to_string_lossy()
        .into_owned();
    let task_id = format!("task-{label}");
    let mut task = new_task(&project_id);
    task.id = task_id.clone();
    board.repository.lock().unwrap().create_task(&task).unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .attach_worktree(&WorktreeRecord {
            id: format!("worktree-{label}"),
            task_id: task_id.clone(),
            path: root.join("worktree").to_string_lossy().into_owned(),
            branch: format!("branch-{label}"),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    (root, board, project_id, task_id)
}

fn workflow_crash_dispatch(
    task_id: &str,
    worktree_id: &str,
    issue_id: &str,
    now: u64,
) -> WorkflowDispatch {
    WorkflowDispatch {
        run_id: agentterm_core::automation::workflow_default_run_id(issue_id, now),
        issue_id: issue_id.into(),
        task_id: task_id.into(),
        worktree_id: worktree_id.into(),
        daemon_instance_id: "dead-daemon".into(),
        budgets: agentterm_core::automation::WorkflowBudgets::default(),
        initial_instruction: None,
        verification_argv: Vec::new(),
        coder_cli: None,
        reviewer_cli: None,
        child_pid: None,
        child_start_ts: None,
        now,
    }
}

fn seed_workflow_queue(
    board: &BoardService,
    ledger: &agentterm_core::task_ledger::Ledger,
    project_id: &str,
    dispatch: &WorkflowDispatch,
) -> (i64, String) {
    let sequence = board
        .repository
        .lock()
        .unwrap()
        .enqueue_workflow(dispatch)
        .unwrap()[0]
        .sequence;
    let request_id = agentterm_core::automation::workflow_queue_request_id(dispatch).unwrap();
    ledger
        .enqueue_with_source(
            &dispatch.task_id,
            project_id,
            &request_id,
            &format!("workflow:{}", dispatch.issue_id),
            None,
        )
        .unwrap();
    (sequence, request_id)
}

fn save_workflow_intent(
    board: &BoardService,
    intent: &agentterm_core::automation::WorkflowMainIntent,
) {
    board
        .repository
        .lock()
        .unwrap()
        .save_workflow_main_intent(intent, super::now_millis())
        .unwrap();
}

#[test]
fn workflow_claim_intent_before_ledger_claim_is_cleaned_idempotently() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("claim-intent-only-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let before = ledger.queue_snapshot().unwrap();
    let intent = agentterm_core::automation::WorkflowMainIntent {
        task_id,
        kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
        project_id,
        owner_id: exited_workflow_owner(),
        min_generation: before.generation + 1,
        generation: None,
        request_id: None,
        sequence: None,
        dispatch_json: None,
    };
    save_workflow_intent(&board, &intent);

    board.reconcile_workflow_state_locked().unwrap();
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&intent.task_id)
            .unwrap()
            .is_none()
    );
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());

    board.reconcile_workflow_state_locked().unwrap();
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());
    board.shutdown();
}

#[test]
fn workflow_task_reconcile_recovers_its_own_stale_claim_intent() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("claim-current-owner-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let owner = board.workflow_owner_id.clone();
    let claimed = ledger.claim(&task_id, &project_id, &owner).unwrap();
    let generation = claimed.generation;
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
            project_id,
            owner_id: owner,
            min_generation: generation,
            generation: Some(generation),
            request_id: None,
            sequence: None,
            dispatch_json: None,
        },
    );

    board.reconcile_workflow_task_slot(&task_id).unwrap();
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_claim_intent_after_ledger_claim_cancels_an_exited_reservation() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("claim-ledger-only-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let owner = exited_workflow_owner();
    let claimed = ledger.claim(&task_id, &project_id, &owner).unwrap();
    let generation = claimed.generation;
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
            project_id: project_id.clone(),
            owner_id: owner.clone(),
            min_generation: generation,
            generation: None,
            request_id: None,
            sequence: None,
            dispatch_json: None,
        },
    );
    board
        .repository
        .lock()
        .unwrap()
        .save_workflow_main_slot(
            &agentterm_core::automation::WorkflowMainSlot {
                task_id: task_id.clone(),
                project_id,
                owner_id: owner,
                generation,
            },
            super::now_millis(),
        )
        .unwrap();

    board.reconcile_workflow_state_locked().unwrap();
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_slot(&task_id)
            .unwrap()
            .is_none()
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_claim_intent_after_sqlite_run_rebinds_the_exited_slot() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("claim-sqlite-only-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let owner = exited_workflow_owner();
    let claimed = ledger.claim(&task_id, &project_id, &owner).unwrap();
    let generation = claimed.generation;
    let dispatch = workflow_crash_dispatch(
        &task_id,
        "worktree-claim-sqlite-only-recovery",
        "issue-claim-sqlite-only-recovery",
        super::now_millis(),
    );
    board
        .repository
        .lock()
        .unwrap()
        .dispatch_workflow_with_main_ledger_admission(&dispatch)
        .unwrap();
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
            project_id: project_id.clone(),
            owner_id: owner,
            min_generation: generation,
            generation: Some(generation),
            request_id: None,
            sequence: None,
            dispatch_json: None,
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    let snapshot = ledger.queue_snapshot().unwrap();
    let active = snapshot.active_tasks.first().unwrap();
    assert_eq!(active.generation, generation);
    assert_eq!(active.task.owner_id, board.workflow_owner_id);
    assert_eq!(
        active.task.phase,
        agentterm_core::task_ledger::Phase::RecoveredReserved
    );
    let mapping = board
        .repository
        .lock()
        .unwrap()
        .workflow_main_slot(&task_id)
        .unwrap()
        .unwrap();
    assert_eq!(mapping.owner_id, board.workflow_owner_id);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_run_exists(&dispatch.run_id)
            .unwrap()
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_promote_intent_before_ledger_promotion_keeps_the_queue_entry() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("promote-intent-only-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let dispatch = workflow_crash_dispatch(
        &task_id,
        "worktree-promote-intent-only-recovery",
        "issue-promote-intent-only-recovery",
        super::now_millis(),
    );
    let (sequence, request_id) = seed_workflow_queue(&board, &ledger, &project_id, &dispatch);
    let before = ledger.queue_snapshot().unwrap();
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id,
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_PROMOTE.into(),
            project_id,
            owner_id: exited_workflow_owner(),
            min_generation: before.generation + 1,
            generation: None,
            request_id: Some(request_id.clone()),
            sequence: Some(sequence),
            dispatch_json: Some(serde_json::to_string(&dispatch).unwrap()),
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    let snapshot = ledger.queue_snapshot().unwrap();
    assert!(snapshot.active_tasks.is_empty());
    assert_eq!(snapshot.queue.len(), 1);
    assert_eq!(snapshot.queue[0].request_id, request_id);
    assert_eq!(board.workflow_queue_projections().unwrap().len(), 1);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&dispatch.task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_promote_intent_recovers_after_ledger_promotion_before_sqlite_run() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("promote-ledger-only-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let dispatch = workflow_crash_dispatch(
        &task_id,
        "worktree-promote-ledger-only-recovery",
        "issue-promote-ledger-only-recovery",
        super::now_millis(),
    );
    let (sequence, request_id) = seed_workflow_queue(&board, &ledger, &project_id, &dispatch);
    let before = ledger.queue_snapshot().unwrap();
    let min_generation = before.generation + 1;
    let promoted = ledger
        .promote_next(
            &exited_workflow_owner(),
            before.revision,
            &before.queue[0],
            |_, _| Ok(()),
        )
        .unwrap();
    let active = promoted.active_tasks.first().unwrap();
    assert_eq!(active.generation, min_generation);
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_PROMOTE.into(),
            project_id: project_id.clone(),
            owner_id: active.task.owner_id.clone(),
            min_generation,
            generation: None,
            request_id: Some(request_id),
            sequence: Some(sequence),
            dispatch_json: Some(serde_json::to_string(&dispatch).unwrap()),
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    let snapshot = ledger.queue_snapshot().unwrap();
    let active = snapshot.active_tasks.first().unwrap();
    assert_eq!(active.task.owner_id, board.workflow_owner_id);
    assert_eq!(
        active.task.phase,
        agentterm_core::task_ledger::Phase::RecoveredReserved
    );
    assert!(snapshot.queue.is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_run_exists(&dispatch.run_id)
            .unwrap()
    );
    assert!(board.workflow_queue_projections().unwrap().is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_promote_intent_after_sqlite_run_removes_the_remaining_projection() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("promote-sqlite-run-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let dispatch = workflow_crash_dispatch(
        &task_id,
        "worktree-promote-sqlite-run-recovery",
        "issue-promote-sqlite-run-recovery",
        super::now_millis(),
    );
    let (sequence, request_id) = seed_workflow_queue(&board, &ledger, &project_id, &dispatch);
    let before = ledger.queue_snapshot().unwrap();
    let min_generation = before.generation + 1;
    let owner = exited_workflow_owner();
    let promoted = ledger
        .promote_next(&owner, before.revision, &before.queue[0], |_, _| Ok(()))
        .unwrap();
    let generation = promoted.active_tasks[0].generation;
    board
        .repository
        .lock()
        .unwrap()
        .promote_workflow_with_main_ledger_admission(&dispatch, sequence)
        .unwrap();
    board
        .repository
        .lock()
        .unwrap()
        .save_workflow_main_slot(
            &agentterm_core::automation::WorkflowMainSlot {
                task_id: task_id.clone(),
                project_id: project_id.clone(),
                owner_id: owner.clone(),
                generation,
            },
            super::now_millis(),
        )
        .unwrap();
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_PROMOTE.into(),
            project_id,
            owner_id: owner,
            min_generation,
            generation: Some(generation),
            request_id: Some(request_id),
            sequence: Some(sequence),
            dispatch_json: Some(serde_json::to_string(&dispatch).unwrap()),
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    let snapshot = ledger.queue_snapshot().unwrap();
    let active = snapshot.active_tasks.first().unwrap();
    assert_eq!(active.generation, generation);
    assert_eq!(active.task.owner_id, board.workflow_owner_id);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_run_exists(&dispatch.run_id)
            .unwrap()
    );
    assert!(board.workflow_queue_projections().unwrap().is_empty());
    let mapping = board
        .repository
        .lock()
        .unwrap()
        .workflow_main_slot(&task_id)
        .unwrap()
        .unwrap();
    assert_eq!(mapping.owner_id, board.workflow_owner_id);
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_promote_intent_is_removed_after_projection_and_run_are_already_consumed() {
    let (root, board, project_id, task_id) =
        workflow_crash_fixture("promote-consumed-projection-recovery");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let dispatch = workflow_crash_dispatch(
        &task_id,
        "worktree-promote-consumed-projection-recovery",
        "issue-promote-consumed-projection-recovery",
        super::now_millis(),
    );
    let (sequence, request_id) = seed_workflow_queue(&board, &ledger, &project_id, &dispatch);
    let before = ledger.queue_snapshot().unwrap();
    let min_generation = before.generation + 1;
    let owner = exited_workflow_owner();
    let promoted = ledger
        .promote_next(&owner, before.revision, &before.queue[0], |_, _| Ok(()))
        .unwrap();
    let generation = promoted.active_tasks[0].generation;
    board
        .repository
        .lock()
        .unwrap()
        .promote_workflow_with_main_ledger_admission(&dispatch, sequence)
        .unwrap();
    assert!(
        board
            .remove_workflow_queue_projection_if_present(&task_id, sequence)
            .unwrap()
    );
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_PROMOTE.into(),
            project_id,
            owner_id: owner,
            min_generation,
            generation: Some(generation),
            request_id: Some(request_id),
            sequence: Some(sequence),
            dispatch_json: Some(serde_json::to_string(&dispatch).unwrap()),
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_run_exists(&dispatch.run_id)
            .unwrap()
    );
    assert!(board.workflow_queue_projections().unwrap().is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    let snapshot = ledger.queue_snapshot().unwrap();
    assert_eq!(
        snapshot.active_tasks[0].task.owner_id,
        board.workflow_owner_id
    );
    board.shutdown();
}

#[test]
fn workflow_promote_accepts_preview_derived_worktree_for_empty_queue_entry() {
    let label = "promote-derived-worktree";
    let (_root, board, _project_id, task_id) = workflow_crash_fixture(label);
    let queued = workflow_crash_dispatch(&task_id, "", "issue-promote-derived-worktree", 1_000);
    let original_request_id =
        agentterm_core::automation::workflow_queue_request_id(&queued).unwrap();
    let sequence = board.enqueue_workflow(queued.clone()).unwrap()[0].sequence;
    let ledger = board.main_task_ledger().unwrap();
    assert_eq!(
        ledger.queue_snapshot().unwrap().queue[0].request_id,
        original_request_id
    );

    let mut bound = queued;
    bound.worktree_id = format!("worktree-{label}");
    bound.run_id = "remote-promote-derived-run".into();
    bound.daemon_instance_id = "daemon-test".into();
    bound.now = 2_000;
    let result = board.promote_workflow(bound.clone(), sequence).unwrap();
    assert!(result.created);
    assert_eq!(result.run.id, bound.run_id);
    assert_eq!(
        result.run.worktree_id.as_deref(),
        Some(bound.worktree_id.as_str())
    );
    assert!(ledger.queue_snapshot().unwrap().queue.is_empty());
    assert!(board.workflow_queue_projections().unwrap().is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_promote_rejects_rebinding_explicit_worktree_or_changed_params() {
    let label = "promote-explicit-binding";
    let (_root, board, _project_id, task_id) = workflow_crash_fixture(label);
    let original = workflow_crash_dispatch(
        &task_id,
        &format!("worktree-{label}"),
        "issue-promote-explicit-binding",
        1_000,
    );
    let sequence = board.enqueue_workflow(original.clone()).unwrap()[0].sequence;
    let ledger = board.main_task_ledger().unwrap();

    let mut rebound = original.clone();
    rebound.worktree_id = format!("worktree-{label}-rebound");
    rebound.run_id = "remote-rebound-run".into();
    rebound.daemon_instance_id = "daemon-test".into();
    rebound.now = 2_000;
    let error = board.promote_workflow(rebound, sequence).unwrap_err();
    assert_eq!(error.code, "CONFLICT");
    assert_eq!(ledger.queue_snapshot().unwrap().queue.len(), 1);
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());

    let mut changed = original;
    changed.budgets.max_loops += 1;
    changed.run_id = "remote-changed-run".into();
    changed.daemon_instance_id = "daemon-test".into();
    changed.now = 2_000;
    let error = board.promote_workflow(changed, sequence).unwrap_err();
    assert_eq!(error.code, "CONFLICT");
    assert_eq!(ledger.queue_snapshot().unwrap().queue.len(), 1);
    assert!(ledger.queue_snapshot().unwrap().active_tasks.is_empty());
    board.shutdown();
}

#[test]
fn workflow_promote_intent_recovers_with_preview_derived_worktree() {
    let label = "promote-derived-intent-recovery";
    let (root, board, project_id, task_id) = workflow_crash_fixture(label);
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let queued = workflow_crash_dispatch(
        &task_id,
        "",
        "issue-promote-derived-intent-recovery",
        1_000,
    );
    let (sequence, request_id) = seed_workflow_queue(&board, &ledger, &project_id, &queued);
    let before = ledger.queue_snapshot().unwrap();
    let min_generation = before.generation + 1;
    let owner = exited_workflow_owner();
    let promoted = ledger
        .promote_next(&owner, before.revision, &before.queue[0], |_, _| Ok(()))
        .unwrap();
    let active = promoted.active_tasks.first().unwrap();
    assert_eq!(active.generation, min_generation);

    let mut dispatch = queued;
    dispatch.worktree_id = format!("worktree-{label}");
    dispatch.run_id = "remote-derived-recovery-run".into();
    dispatch.daemon_instance_id = "daemon-test".into();
    dispatch.now = 2_000;
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_PROMOTE.into(),
            project_id,
            owner_id: active.task.owner_id.clone(),
            min_generation,
            generation: None,
            request_id: Some(request_id),
            sequence: Some(sequence),
            dispatch_json: Some(serde_json::to_string(&dispatch).unwrap()),
        },
    );

    board.reconcile_workflow_state_locked().unwrap();
    let snapshot = ledger.queue_snapshot().unwrap();
    assert!(snapshot.queue.is_empty());
    assert_eq!(
        snapshot.active_tasks.first().unwrap().task.owner_id,
        board.workflow_owner_id
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_run_exists(&dispatch.run_id)
            .unwrap()
    );
    assert!(board.workflow_queue_projections().unwrap().is_empty());
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_none()
    );
    board.shutdown();
}

#[test]
fn workflow_intent_recovery_fails_closed_for_a_live_other_owner() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("intent-recovery-live-owner");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let live_child = spawn_pause_sleeper();
    let live_owner = format!("{}-1", live_child.lock().unwrap().pid());
    let claimed = ledger.claim(&task_id, &project_id, &live_owner).unwrap();
    let generation = claimed.generation;
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
            project_id: project_id.clone(),
            owner_id: exited_workflow_owner(),
            min_generation: generation,
            generation: Some(generation),
            request_id: None,
            sequence: None,
            dispatch_json: None,
        },
    );
    let live_error = board.reconcile_workflow_state_locked().unwrap_err();
    assert_eq!(live_error.code, "RECOVERY_REQUIRED");
    assert_eq!(
        ledger.queue_snapshot().unwrap().active_tasks[0]
            .task
            .owner_id,
        live_owner
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_some()
    );
    if let Ok(mut child) = live_child.lock() {
        let _ = child.terminate();
    }
    board.shutdown();
}

#[test]
fn workflow_intent_recovery_fails_closed_for_a_generation_mismatch() {
    let (root, board, project_id, task_id) =
        workflow_crash_fixture("intent-recovery-generation-mismatch");
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    let owner = exited_workflow_owner();
    let claimed = ledger.claim(&task_id, &project_id, &owner).unwrap();
    let generation = claimed.generation;
    save_workflow_intent(
        &board,
        &agentterm_core::automation::WorkflowMainIntent {
            task_id: task_id.clone(),
            kind: agentterm_core::automation::WORKFLOW_MAIN_INTENT_CLAIM.into(),
            project_id,
            owner_id: owner,
            min_generation: generation + 1,
            generation: Some(generation + 1),
            request_id: None,
            sequence: None,
            dispatch_json: None,
        },
    );
    let mismatch_error = board.reconcile_workflow_state_locked().unwrap_err();
    assert_eq!(mismatch_error.code, "CONFLICT");
    assert_eq!(
        ledger.queue_snapshot().unwrap().active_tasks[0].generation,
        generation
    );
    assert!(
        board
            .repository
            .lock()
            .unwrap()
            .workflow_main_intent(&task_id)
            .unwrap()
            .is_some()
    );
    board.shutdown();
}

#[test]
fn main_task_capacity_rpc_cas_persists_and_rejects_invalid_changes() {
    let (root, board, project_id, task_id) = workflow_crash_fixture("main-task-capacity-rpc");
    let initial = board_request(&board, protocol::MAIN_TASK_CAPACITY, json!({}));
    assert!(initial.error.is_none(), "{:?}", initial.error);
    let initial = initial.result.unwrap()["value"].clone();
    assert_eq!(initial["capacity"].as_u64(), Some(1));
    assert_eq!(initial["activeCount"].as_u64(), Some(0));
    assert_eq!(initial["queueCount"].as_u64(), Some(0));
    let initial_revision = initial["revision"].as_u64().unwrap();

    let updated = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": initial_revision, "capacity": 2 }),
    );
    assert!(updated.error.is_none(), "{:?}", updated.error);
    let updated = updated.result.unwrap()["value"].clone();
    assert_eq!(updated["capacity"].as_u64(), Some(2));
    assert_eq!(updated["revision"].as_u64(), Some(initial_revision + 1));
    let readback = board_request(&board, protocol::MAIN_TASK_CAPACITY, json!({}));
    assert_eq!(
        readback.result.unwrap()["value"]["capacity"].as_u64(),
        Some(2)
    );

    let stale = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": initial_revision, "capacity": 3 }),
    );
    assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
    let offset = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": initial_revision + 7, "capacity": 3 }),
    );
    assert_eq!(offset.error.unwrap().code, "STALE_REVISION");
    let zero = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": updated["revision"].clone(), "capacity": 0 }),
    );
    assert_eq!(zero.error.unwrap().code, "INVALID_PARAMS");
    let too_large = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": updated["revision"].clone(), "capacity": 65 }),
    );
    assert_eq!(too_large.error.unwrap().code, "INVALID_PARAMS");

    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    ledger
        .claim(&task_id, &project_id, &board.workflow_owner_id)
        .unwrap();
    let current = board_request(&board, protocol::MAIN_TASK_CAPACITY, json!({}));
    let current = current.result.unwrap()["value"].clone();
    assert_eq!(current["activeCount"].as_u64(), Some(1));
    let resized = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": current["revision"].clone(), "capacity": 2 }),
    );
    assert!(resized.error.is_none(), "{:?}", resized.error);
    let restarted = BoardService::open_for_test(
        &root.join("agentterm-board.sqlite3"),
        &root.join("agentterm-board-snapshot.json"),
        "daemon-test",
    )
    .unwrap();
    let restarted_capacity = board_request(&restarted, protocol::MAIN_TASK_CAPACITY, json!({}));
    assert_eq!(
        restarted_capacity.result.unwrap()["value"]["capacity"].as_u64(),
        Some(2)
    );
    restarted.shutdown();
    board.shutdown();
}

#[test]
fn main_task_capacity_rpc_rejects_capacity_below_active() {
    let (root, board, project_id, task_id) =
        workflow_crash_fixture("main-task-capacity-below-active");
    let initial = board_request(&board, protocol::MAIN_TASK_CAPACITY, json!({}));
    let initial = initial.result.unwrap()["value"].clone();
    let resized = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": initial["revision"].clone(), "capacity": 2 }),
    );
    assert!(resized.error.is_none(), "{:?}", resized.error);
    let ledger =
        agentterm_core::task_ledger::Ledger::at(&root.join("agentterm-main-task-ledger.log"))
            .unwrap();
    ledger
        .claim(&task_id, &project_id, &board.workflow_owner_id)
        .unwrap();
    let second_task = format!("{task_id}-second");
    ledger
        .claim(&second_task, &project_id, &board.workflow_owner_id)
        .unwrap();
    let current = board_request(&board, protocol::MAIN_TASK_CAPACITY, json!({}));
    let current = current.result.unwrap()["value"].clone();
    assert_eq!(current["activeCount"].as_u64(), Some(2));
    let error = board_request(
        &board,
        protocol::MAIN_TASK_SET_CAPACITY,
        json!({ "expectedRevision": current["revision"].clone(), "capacity": 1 }),
    )
    .error
    .unwrap();
    assert_eq!(error.code, "CAPACITY_BELOW_ACTIVE");
    board.shutdown();
}
