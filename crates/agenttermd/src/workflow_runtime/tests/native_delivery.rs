use agentterm_core::automation::{BotCommsQuery, WorkflowRunStatus};
use agentterm_core::protocol::{self, RpcRequest, RpcResponse, RpcResult};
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
        let usage = snapshot
            .run_usage
            .iter()
            .find(|usage| usage.run_id == RUN)
            .expect("native CLI usage summary");
        assert_eq!(usage.attempts, 2);
        assert_eq!(usage.reported_attempts, 2);
        assert_eq!(usage.missing_attempts, 0);
        assert!(usage.coder_input_tokens > 0 && usage.coder_output_tokens > 0);
        assert!(usage.reviewer_input_tokens > 0 && usage.reviewer_output_tokens > 0);
        println!(
            "Native CLI usage: input={}, output={}, reported={}/{}",
            usage.input_tokens, usage.output_tokens, usage.reported_attempts, usage.attempts
        );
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

#[test]
#[ignore = "requires real Claude and Codex CLIs with isolated model fixtures"]
fn native_parallel_delivery() {
    const DAEMON: &str = "parallel-delivery-fixture";
    const TASK: &str = "parallel-delivery-task";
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
    fs::write(
        project.join("verify.py"),
        "import sys\nfrom pathlib import Path\nassert Path('result.txt').read_text(encoding='utf-8').strip() == sys.argv[1]\n",
    )
    .unwrap();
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
        accepted(rpc(
            protocol::BOARD_TASK_IMPORT,
            json!({"task": {
                "id": TASK, "projectId": project.canonicalize().unwrap(), "title": "parallel fixture",
                "sourceSystem": "fixture", "sourceTaskId": TASK, "status": "Todo",
                "maxReviewRounds": 2, "reviewRound": 0, "humanApproved": false,
                "createdAt": 1, "updatedAt": 1,
            }}),
        ));
        let interpreter = if cfg!(windows) { "python" } else { "python3" };
        let sides = ["left", "right"];
        let assignments = sides.map(|side| {
            let worktree = project.join(side);
            let branch = format!("agentterm/native-{side}");
            git(
                &project,
                &[
                    "-c",
                    "core.longpaths=true",
                    "worktree",
                    "add",
                    "-b",
                    &branch,
                    worktree.to_str().unwrap(),
                    &base,
                ],
            );
            accepted(rpc(
                protocol::BOARD_WORKTREE_ATTACH,
                json!({"worktree": {
                    "id": side, "taskId": TASK, "path": worktree.canonicalize().unwrap(),
                    "branch": branch, "archived": false, "writerLeaseId": null,
                }}),
            ));
            let marker = format!("agentterm-managed-delivery-{side}");
            json!({
                "worktreeId": side, "instruction": format!("Write result.txt containing {marker}."),
                "verificationArgv": [interpreter, "verify.py", marker],
                "budgets": {"maxLoops": 1, "maxTurns": 2, "maxWallSecs": 90},
                "coderCli": "claude", "reviewerCli": "codex",
            })
        });
        let response = rpc(
            protocol::WORKFLOW_PARALLEL_DISPATCH,
            json!({"dispatch": {"groupId": "native-parallel", "taskId": TASK, "assignments": assignments}}),
        );
        assert!(response.error.is_none(), "{:?}", response.error);
        let RpcResult::WorkflowParallelDispatch(dispatch) =
            serde_json::from_value(response.result.unwrap()).unwrap()
        else {
            panic!("parallel dispatch result missing");
        };
        assert!(dispatch.created);
        assert_ne!(dispatch.runs[0].id, dispatch.runs[1].id);
        let deadline = Instant::now() + Duration::from_secs(65);
        let snapshot = loop {
            let snapshot = board.snapshot().unwrap();
            let runs = &snapshot.parallel_groups[0].runs;
            if runs
                .iter()
                .all(|run| run.pause_reason.as_deref() == Some("REVIEW_APPROVED_AWAITING_HUMAN"))
            {
                break snapshot;
            }
            assert!(
                Instant::now() < deadline
                    && runs.iter().all(|run| matches!(
                        run.status,
                        WorkflowRunStatus::Running | WorkflowRunStatus::WaitingApproval
                    )),
                "parallel delivery did not reach human review: {:?}",
                runs.iter()
                    .map(|run| (run.status, run.pause_reason.as_deref()))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(160));
        };
        assert_eq!(snapshot.tasks[0].status, BoardStatus::InReview);
        assert!(!snapshot.tasks[0].human_approved);
        let mut deliveries = Vec::new();
        for (side, run) in sides.into_iter().zip(&snapshot.parallel_groups[0].runs) {
            assert_eq!(run.worktree_id.as_deref(), Some(side));
            let worktree = project.join(side);
            let commit = git(&worktree, &["rev-parse", "HEAD"]);
            assert_eq!(git(&worktree, &["rev-parse", "HEAD^"]), base);
            assert!(git(&worktree, &["status", "--porcelain"]).is_empty());
            assert_eq!(
                fs::read_to_string(worktree.join("result.txt"))
                    .unwrap()
                    .trim(),
                format!("agentterm-managed-delivery-{side}")
            );
            for kind in ["ProjectVerification", "ManagedReviewerApproved"] {
                let event = snapshot
                    .task_events
                    .iter()
                    .find(|event| event.kind == kind && event.worktree_id.as_deref() == Some(side))
                    .unwrap();
                let evidence: Value = serde_json::from_str(&event.payload).unwrap();
                assert_eq!(evidence["runId"], run.id);
                assert_eq!(evidence["commitSha"], commit);
                if kind == "ProjectVerification" {
                    assert_eq!(evidence["exitCode"], 0);
                } else {
                    assert_eq!(evidence["scriptRequired"], true);
                }
            }
            deliveries.push(json!({"runId": run.id, "commitSha": commit}));
        }
        assert_ne!(deliveries[0]["commitSha"], deliveries[1]["commitSha"]);
        let finalize = |reviewed: &[Value]| {
            rpc(
                protocol::BOARD_HUMAN_FINALIZE,
                json!({"taskId": TASK, "expectedRevision": snapshot.revision, "reviewedDeliveries": reviewed}),
            )
        };
        assert_eq!(
            finalize(&deliveries[..1]).error.unwrap().code,
            "STALE_REVISION"
        );
        accepted(finalize(&deliveries));
        let delivered = board.snapshot().unwrap();
        assert_eq!(delivered.tasks[0].status, BoardStatus::Done);
        assert!(delivered.tasks[0].human_approved);
        let group = &delivered.parallel_groups[0];
        assert!(group.released);
        for run in &group.runs {
            assert_eq!(run.status, WorkflowRunStatus::Done);
            let state = board
                .list_bot_comms(BotCommsQuery {
                    run_id: Some(run.id.clone()),
                    ..Default::default()
                })
                .unwrap();
            assert!(state.leases.is_empty());
        }
        println!("Parallel delivery: both Codex reviews passed and both SHAs approved");
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
    board.shutdown();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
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
