use agentterm_core::automation::{BotCommsQuery, WorkflowRunStatus};
use agentterm_core::protocol::{self, RpcRequest, RpcResponse};
use agentterm_core::repository::BoardStatus;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires isolated Claude and Codex model fixtures and real CLI executables"]
fn native_managed_delivery() {
    const DAEMON: &str = "managed-delivery-fixture";
    const TASK: &str = "managed-delivery-task";
    const RUN: &str = "managed-delivery-run";
    let root = PathBuf::from(std::env::var_os("AGENTTERM_DELIVERY_PROBE_ROOT").unwrap());
    let project = root.join("project");
    let data = root.join("data");
    for path in [&project, &data] {
        fs::create_dir(path).unwrap();
    }
    git(&project, &["init", "--quiet"]);
    git(
        &project,
        &["config", "user.email", "agentterm@example.invalid"],
    );
    git(&project, &["config", "user.name", "AgentTerm CI"]);
    git(&project, &["config", "commit.gpgsign", "false"]);
    git(&project, &["config", "core.autocrlf", "false"]);
    fs::write(project.join("verify.py"), "from pathlib import Path\npath = Path('result.txt')\nif not path.is_file():\n    raise SystemExit(21)\nif path.read_text(encoding='utf-8') != 'agentterm-managed-delivery\\n':\n    raise SystemExit(22)\n").unwrap();
    git(&project, &["add", "verify.py"]);
    git(&project, &["commit", "--quiet", "-m", "fixture base"]);
    let base = git(&project, &["rev-parse", "HEAD"]);
    let state = crate::rpc::new_state();
    let board = crate::rpc::BoardService::open(
        &data.join("board.sqlite3"),
        &data.join("legacy.json"),
        DAEMON,
    )
    .unwrap();
    let rpc = |method: &str, params: Value| {
        crate::rpc::handle_with_board(
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: method.to_owned(),
                method: method.to_owned(),
                params,
            },
            &state,
            Some(&board),
            DAEMON,
        )
    };
    let check = || {
        let project_path = project.canonicalize().unwrap();
        accepted(rpc(
            protocol::BOARD_TASK_IMPORT,
            json!({ "task": {
                "id": TASK, "projectId": project_path, "title": "agentterm-managed-delivery",
                "sourceSystem": "fixture", "sourceTaskId": "managed-fixture",
                "status": "Todo", "maxReviewRounds": 2, "reviewRound": 0, "humanApproved": false,
                "createdAt": 1, "updatedAt": 1,
            }}),
        ));
        let interpreter = if cfg!(windows) { "python" } else { "python3" };
        accepted(rpc(
            protocol::WORKFLOW_DISPATCH,
            json!({ "dispatch": {
                "runId": RUN, "issueId": "managed-delivery-issue", "taskId": TASK, "worktreeId": "",
                "budgets": { "maxLoops": 1, "maxTurns": 2, "maxWallSecs": 90 },
                "verificationArgv": [interpreter, "verify.py"], "coderCli": "claude", "reviewerCli": "codex",
                "initialInstruction": "Write result.txt with the single line agentterm-managed-delivery.",
            }}),
        ));
        let deadline = Instant::now() + Duration::from_secs(65);
        loop {
            let snapshot = board
                .list_bot_comms(BotCommsQuery {
                    run_id: Some(RUN.into()),
                    ..Default::default()
                })
                .unwrap();
            let run = snapshot
                .runs
                .iter()
                .find(|record| record.id == RUN)
                .unwrap();
            if run.pause_reason.as_deref() == Some("REVIEW_APPROVED_AWAITING_HUMAN") {
                break;
            }
            if !matches!(
                run.status,
                WorkflowRunStatus::Running | WorkflowRunStatus::WaitingApproval
            ) {
                let latest = board.snapshot().unwrap();
                for event in latest
                    .task_events
                    .iter()
                    .filter(|event| event.kind == "ProjectVerification" && event.task_id == TASK)
                {
                    let payload: Value = serde_json::from_str(&event.payload).unwrap();
                    println!("Fixture project check exit code: {}", payload["exitCode"]);
                }
            }
            assert!(
                matches!(
                    run.status,
                    WorkflowRunStatus::Running | WorkflowRunStatus::WaitingApproval
                ) && Instant::now() < deadline,
                "delivery did not reach human review: {}, {:?}",
                run.status.as_str(),
                run.pause_reason
            );
            std::thread::sleep(Duration::from_millis(160));
        }
        let snapshot = board.snapshot().unwrap();
        let task = &snapshot.tasks[0];
        assert_eq!(task.status, BoardStatus::InReview);
        assert!(!task.human_approved);
        let tree = snapshot
            .worktrees
            .iter()
            .find(|tree| tree.task_id == TASK)
            .unwrap();
        let worktree = Path::new(&tree.path);
        let commit = git(worktree, &["rev-parse", "HEAD"]);
        assert_ne!(commit, base);
        assert_eq!(git(worktree, &["rev-parse", "HEAD^"]), base);
        assert!(git(worktree, &["status", "--porcelain"]).is_empty());
        assert_eq!(
            fs::read_to_string(worktree.join("result.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "agentterm-managed-delivery\n"
        );
        let evidence = |kind| -> Value {
            let event = snapshot
                .task_events
                .iter()
                .find(|event| event.kind == kind && event.task_id == TASK)
                .unwrap();
            serde_json::from_str(&event.payload).unwrap()
        };
        assert_eq!(evidence("ProjectVerification")["exitCode"], 0);
        assert_eq!(evidence("ProjectVerification")["commitSha"], commit);
        assert_eq!(evidence("ManagedReviewerApproved")["commitSha"], commit);
        assert_eq!(
            evidence("ManagedReviewerApproved")["checkerVersion"],
            "git-checkpoint-v1"
        );
        let stale = rpc(
            protocol::BOARD_HUMAN_FINALIZE,
            json!({
                "taskId": TASK, "reviewedRunId": RUN, "reviewedCommitSha": base,
                "expectedRevision": snapshot.revision,
            }),
        );
        assert_eq!(stale.error.unwrap().code, "STALE_REVISION");
        accepted(rpc(
            protocol::BOARD_HUMAN_FINALIZE,
            json!({
                "taskId": TASK, "reviewedRunId": RUN, "reviewedCommitSha": commit,
                "expectedRevision": snapshot.revision,
            }),
        ));
        let delivered = board.snapshot().unwrap();
        assert_eq!(delivered.tasks[0].status, BoardStatus::Done);
        assert!(delivered.tasks[0].human_approved);
        let snapshot = board
            .list_bot_comms(BotCommsQuery {
                run_id: Some(RUN.into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Done);
        assert!(snapshot.leases.is_empty());
        println!(
            "Managed delivery: Claude Coder, distinct Codex Reviewer, SHA-bound exit 0, human approval and released lease"
        );
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
    board.shutdown();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

fn accepted(response: RpcResponse) {
    assert!(
        response.error.is_none(),
        "RPC failed: {:?}",
        response.error.map(|error| error.code)
    );
}

fn git(project: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git fixture command failed: {args:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
