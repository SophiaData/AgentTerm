use super::common::{backoff_context, backoff_fixture, restore_env};
use crate::workflow_runtime::{self as runtime, now_millis};
use agentterm_core::protocol::{self, RpcRequest};
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn high_risk_worker_command_waits_for_approval_and_resumes_after_decision() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
                 call git add . || exit /b 1\r\n\
                 call git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m approved || exit /b 1\r\n\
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
            && snapshot.runs.iter().any(|run| {
                run.status == agentterm_core::automation::WorkflowRunStatus::WaitingApproval
            })
        {
            break;
        }
        assert!(Instant::now() < deadline, "{snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    }
    board.shutdown();
    restore_env(previous);
}

#[test]
fn unattended_autopilot_runs_fail_closed_without_an_approval_gate() {
    let error = match runtime::ApprovalGate::require_unattended_gate(
        "autopilot:task-1:1700000000000",
        None,
    ) {
        Err(error) => error,
        Ok(_) => panic!("an unattended Autopilot run without a gate must be refused"),
    };
    assert!(error.contains("无人值守"), "{error}");
    assert!(error.contains("已拒绝启动 Coder"), "{error}");

    // Leading whitespace must not be used to slip past the unattended marker.
    assert!(runtime::ApprovalGate::require_unattended_gate("  autopilot:task-1:1", None).is_err());

    // The marker is matched ASCII case-insensitively.
    for issue_id in [
        "Autopilot:task-1:1",
        "AUTOPILOT:task-1:2",
        "  aUtOpIlOt:task-1:3",
    ] {
        assert!(
            runtime::ApprovalGate::require_unattended_gate(issue_id, None).is_err(),
            "{issue_id}"
        );
    }

    // Human-driven runs and approved-action restarts keep the previous
    // best-effort gate behavior.
    assert!(runtime::ApprovalGate::require_unattended_gate("issue-1", None).is_ok());
    assert!(runtime::ApprovalGate::require_unattended_gate("issue-autopilot:1", None).is_ok());
}

#[test]
fn unattended_coder_env_strips_publish_credentials_and_keeps_other_variables() {
    let _env_lock = runtime::TEST_ENV_LOCK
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
    runtime::apply_unattended_env_sanitization(&mut command);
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

    assert!(runtime::is_unattended_issue("autopilot:task-1:1"));
    assert!(runtime::is_unattended_issue("  AuToPiLoT:task-1:1"));
    assert!(!runtime::is_unattended_issue("issue-1"));
}

#[test]
fn unattended_reviewer_spawn_strips_publish_credentials_and_keeps_other_variables() {
    let _env_lock = runtime::TEST_ENV_LOCK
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

    let mut child = runtime::spawn_reviewer(
        &context,
        &snapshot,
        &output_path,
        &stderr_path,
        1,
        context.lease_epoch,
        (0, None),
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
    runtime::approval_gate::remove_empty_gate_dirs(&root, &bin, &hooks, &requests);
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
    runtime::approval_gate::remove_empty_gate_dirs(&kept, &kept_bin, &kept_hooks, &kept_requests);
    assert!(kept_bin.join("git").is_file());
    assert!(kept.exists());
}
