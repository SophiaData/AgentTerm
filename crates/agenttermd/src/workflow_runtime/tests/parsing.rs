use crate::workflow_runtime::{
    REVIEW_OUTPUT_LIMIT, now_millis, parse_retry_after_ms, parse_review_envelope,
    read_bounded_tail, read_gate_request,
};
use agentterm_core::automation::ReviewDecision;
use std::fs;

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
fn coder_diagnostic_drains_large_replies_and_returns_only_a_category() {
    use crate::workflow_runtime::worker::classify_cli_stream;

    let mut data = vec![b'x'; 8190];
    data.extend_from_slice(b"Not logged in: test detail");
    data.resize(128 * 1024, b'y');
    let mut stream = data.as_slice();
    assert_eq!(classify_cli_stream(&mut stream), "CLI_AUTH_REQUIRED");
    assert!(stream.is_empty());
    assert_eq!(
        classify_cli_stream(&b"private text"[..]),
        "CLI_NONZERO_EXIT"
    );
    assert_eq!(classify_cli_stream(&b""[..]), "CLI_NONZERO_EXIT");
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

#[test]
fn checkpoint_verification_rejects_dirty_or_replaced_git_tree() {
    use crate::workflow_runtime::checkpoint::{
        commit_file_edits, forbidden_checkpoint_component, verify_coder_start,
    };
    use crate::workflow_runtime::verification::verify_script_binding;

    let root = std::env::temp_dir().join(format!(
        "agentterm-checkpoint-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&root).unwrap();
    let run_git = |path: &std::path::Path, args: &[&str]| {
        let result = std::process::Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap().trim().to_string()
    };
    let git = |args: &[&str]| run_git(&root, args);
    git(&["init"]);
    git(&["config", "user.email", "agentterm@example.test"]);
    git(&["config", "user.name", "AgentTerm Test"]);
    fs::write(root.join("output.txt"), "one").unwrap();
    git(&["add", "output.txt"]);
    git(&["commit", "-m", "one"]);
    let sha = git(&["rev-parse", "HEAD"]);
    assert!(crate::workflow_runtime::verify_snapshot(&root, &sha).is_ok());
    let branch = "agent/checkpoint-fixture";
    assert!(verify_coder_start(&root, branch, &sha).is_err());
    let worktree = root.join(".agentterm").join("wt").join("fixture");
    let dest = worktree.to_str().unwrap();
    git(&["worktree", "add", "-b", branch, dest, &sha]);
    let root = worktree;
    let git = |args: &[&str]| run_git(&root, args);
    assert!(verify_coder_start(&root, branch, &sha).is_ok());
    assert!(commit_file_edits(&root, branch, &sha).is_ok());
    assert_eq!(git(&["rev-parse", "HEAD"]), sha);
    let argv = [String::from("python"), String::from("./output.txt")];
    assert!(verify_script_binding(&root, &sha, &sha, &argv).is_ok());
    for path in ["missing.py", "../outside.py", "-c"] {
        let unbound = [String::from("python"), path.to_owned()];
        let error = verify_script_binding(&root, &sha, &sha, &unbound).unwrap_err();
        assert_eq!(error, "VERIFICATION_SCRIPT_UNBOUND");
    }
    fs::write(root.join("output.txt"), "two").unwrap();
    assert_eq!(
        crate::workflow_runtime::verify_snapshot(&root, &sha).unwrap_err(),
        "CHECKPOINT_WORKTREE_DIRTY"
    );
    assert!(verify_coder_start(&root, branch, &sha).is_err());
    assert!(commit_file_edits(&root, "agentterm/other", &sha).is_err());
    fs::write(root.join("new.txt"), "new").unwrap();
    commit_file_edits(&root, branch, &sha).unwrap();
    assert_eq!(git(&["show", "HEAD:new.txt"]), "new");
    assert_eq!(git(&["rev-parse", "HEAD^"]), sha);
    assert!(commit_file_edits(&root, branch, &sha).is_err());
    let changed = git(&["rev-parse", "HEAD"]);
    let evidence = crate::workflow_runtime::review_evidence(&root, &sha, &changed, true);
    assert!(evidence.contains(&format!("snapshot={changed} project_check=exit=0")));
    assert!(evidence.contains("+new"));
    let absent = crate::workflow_runtime::review_evidence(&root, &sha, &sha, false);
    assert!(absent.contains("not configured"));
    assert!(!absent.contains("exit=0"));
    fs::write(root.join("large.txt"), "sample".repeat(3000)).unwrap();
    git(&["add", "large.txt"]);
    git(&["commit", "-m", "oversize"]);
    let changed = git(&["rev-parse", "HEAD"]);
    let withheld = crate::workflow_runtime::review_evidence(&root, &sha, &changed, true);
    assert!(withheld.contains("Patch withheld"));
    assert!(!withheld.contains("sample"));
    fs::write(root.join("staged.txt"), "unrelated").unwrap();
    git(&["add", "staged.txt"]);
    let err = commit_file_edits(&root, branch, &changed).unwrap_err();
    assert_eq!(err, "CHECKPOINT_UNEXPECTED_INDEX");
    assert!(forbidden_checkpoint_component(".env.local"));
    assert_eq!(git(&["rev-parse", "HEAD"]), changed);
    let error = verify_script_binding(&root, &sha, &changed, &argv).unwrap_err();
    assert_eq!(error, "VERIFICATION_SCRIPT_CHANGED");
    assert_eq!(
        crate::workflow_runtime::verify_snapshot(&root, &sha).unwrap_err(),
        "CHECKPOINT_SHA_CHANGED"
    );
}

#[test]
fn managed_cli_arguments_define_distinct_review_permissions() {
    use agentterm_core::automation::ManagedCli;
    let codex = crate::workflow_runtime::worker::managed_cli_args(ManagedCli::Codex, true);
    assert!(
        codex
            .windows(2)
            .any(|pair| pair == ["--sandbox", "read-only"])
    );
    let claude = crate::workflow_runtime::worker::managed_cli_args(ManagedCli::Claude, true);
    assert!(
        claude
            .windows(2)
            .any(|pair| pair == ["--tools", "Read,Glob,Grep"])
    );
    assert!(
        claude
            .windows(2)
            .any(|pair| pair == ["--permission-mode", "plan"])
    );
    assert!(claude.iter().any(|arg| arg == "--strict-mcp-config"));
    let coder = crate::workflow_runtime::worker::managed_cli_args(ManagedCli::Claude, false);
    for args in [&claude, &coder] {
        assert!(args.iter().any(|arg| arg == "--safe-mode"));
        let sources = ["--setting-sources", "user"];
        assert!(args.windows(2).any(|p| p == sources));
        let prompts = ["--permission-prompts", "none"];
        assert!(args.windows(2).any(|p| p == prompts));
        assert!(!args.iter().any(|arg| arg.contains("bypassPermissions")));
        assert!(!args.iter().any(|arg| arg.contains("skip-permissions")));
    }
    let mode = ["--permission-mode", "dontAsk"];
    assert!(coder.windows(2).any(|p| p == mode));
    for args in [&claude, &coder] {
        assert!(!args.iter().any(|arg| arg.contains("Bash")));
    }
}

#[test]
fn persisted_cli_roles_select_the_real_coder_and_reviewer_commands() {
    use agentterm_core::automation::ManagedCli;

    let root = std::env::temp_dir().join(format!(
        "agentterm-role-command-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&root).unwrap();
    let (board, dispatch) = super::common::backoff_fixture(&root, "role-command");
    let mut context = super::common::backoff_context(&board, &dispatch);
    context.coder_cli = Some(ManagedCli::Codex);
    context.reviewer_cli = Some(ManagedCli::Claude);

    let coder = crate::workflow_runtime::worker::role_command(
        "coder",
        &context.worktree_path,
        "coder prompt",
        &context,
        1,
        1,
        false,
    );
    assert!(coder.stdin_prompt.is_some());
    let coder_args = coder.command.get_args().collect::<Vec<_>>();
    let coder_command = std::iter::once(coder.command.get_program())
        .chain(coder_args.iter().copied())
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(coder_command.contains("codex"));
    assert!(coder_args.windows(2).any(|pair| {
        pair[0] == std::ffi::OsStr::new("--sandbox")
            && pair[1] == std::ffi::OsStr::new("workspace-write")
    }));
    assert!(
        coder_args
            .last()
            .is_some_and(|arg| *arg == std::ffi::OsStr::new("-"))
    );

    let reviewer = crate::workflow_runtime::worker::role_command(
        "reviewer",
        &context.worktree_path,
        "reviewer prompt",
        &context,
        1,
        1,
        true,
    );
    assert!(reviewer.stdin_prompt.is_some());
    assert!(
        reviewer
            .command
            .get_program()
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("claude")
    );
    let reviewer_args = reviewer.command.get_args().collect::<Vec<_>>();
    assert!(reviewer_args.windows(2).any(|pair| {
        pair[0] == std::ffi::OsStr::new("--permission-mode")
            && pair[1] == std::ffi::OsStr::new("plan")
    }));
    assert!(reviewer_args.windows(2).any(|pair| {
        pair[0] == std::ffi::OsStr::new("--tools")
            && pair[1] == std::ffi::OsStr::new("Read,Glob,Grep")
    }));
    board.shutdown();
    let _ = fs::remove_dir_all(root);
}
