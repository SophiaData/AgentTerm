//! Explicitly authorized deterministic project commands, executed in the
//! detached checkpoint snapshot before the independent Reviewer starts.
use super::*;

/// For a direct interpreter invocation, a changed script is a new command.
/// Check the committed blob before running anything from the Coder snapshot.
pub(super) fn verify_script_binding(
    snapshot: &Path,
    base_sha: &str,
    commit_sha: &str,
    argv: &[String],
) -> Result<(), String> {
    let [program, script, ..] = argv else {
        return Ok(());
    };
    let stem = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let interpreter = stem.strip_suffix(".exe").unwrap_or(&stem);
    if !matches!(interpreter, "python" | "python3" | "node" | "bash" | "sh") {
        return Ok(());
    }
    if script.starts_with('-') || script.contains(':') {
        return Err("VERIFICATION_SCRIPT_UNBOUND".into());
    }
    let mut relative = PathBuf::new();
    for component in Path::new(script).components() {
        match component {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(name) => relative.push(name),
            _ => return Err("VERIFICATION_SCRIPT_UNBOUND".into()),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err("VERIFICATION_SCRIPT_UNBOUND".into());
    }
    let script_path = relative.to_string_lossy();
    #[cfg(windows)]
    let script_path = script_path.replace('\\', "/");
    let literal = format!(":(literal){script_path}");
    let entry = |sha: &str| {
        git_text(snapshot, true, &["ls-tree", sha, "--", &literal])
            .map_err(|_| "VERIFICATION_SCRIPT_UNBOUND".to_string())
    };
    let original = entry(base_sha)?;
    if !original.starts_with("100644 blob ") && !original.starts_with("100755 blob ") {
        return Err("VERIFICATION_SCRIPT_UNBOUND".into());
    }
    if entry(commit_sha)? != original {
        return Err("VERIFICATION_SCRIPT_CHANGED".into());
    }
    Ok(())
}

pub(super) fn run_project_check(
    context: &RunContext,
    snapshot: &Path,
    loop_index: u32,
    epoch: u64,
    base_sha: &str,
    commit_sha: &str,
) -> Result<bool, String> {
    let argv = context
        .service
        .verification_argv(context.run_id.clone())
        .map_err(|error| error.code)?;
    let Some((program, args)) = argv.split_first() else {
        return Ok(false);
    };
    verify_script_binding(snapshot, base_sha, commit_sha, &argv)?;
    let requested = Path::new(program);
    if high_risk_action_type(&argv.join(" ")).is_some() {
        return Err("VERIFICATION_HIGH_RISK_COMMAND".into());
    }
    // The program must be a native executable on Windows. Shell-script
    // execution is explicit (e.g. python script.py), never inferred from text.
    let binary = if requested.is_absolute() && requested.is_file() {
        requested.to_path_buf()
    } else if requested.components().count() == 1 {
        resolve_on_path(&OsString::from(program)).ok_or("VERIFICATION_PROGRAM_UNAVAILABLE")?
    } else {
        return Err("VERIFICATION_PROGRAM_UNAVAILABLE".into());
    };
    #[cfg(windows)]
    if !binary
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("VERIFICATION_NATIVE_EXECUTABLE_REQUIRED".into());
    }
    context
        .service
        .assert_running_worktree_lease(context.worktree_id.clone(), context.run_id.clone(), epoch)
        .map_err(|error| error.code)?;
    let binary = binary
        .canonicalize()
        .map_err(|_| "VERIFICATION_PROGRAM_UNAVAILABLE")?;
    let mut command = Command::new(binary);
    command
        .args(args)
        .current_dir(snapshot)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_unattended_env_sanitization(&mut command);
    let child = ManagedChild::spawn(&mut command).map_err(|_| "VERIFICATION_START_FAILED")?;
    context
        .service
        .attach_lease_child(
            context.worktree_id.clone(),
            context.run_id.clone(),
            epoch,
            child.pid(),
            child.start_ts(),
        )
        .map_err(|error| error.code)?;
    let child = Arc::new(Mutex::new(child));
    let key = worker_key(context, loop_index, epoch, WorkerRole::Verifier);
    context
        .service
        .register_worker(key.clone(), Arc::clone(&child));
    let deadline = context
        .started_at
        .saturating_add(context.max_wall_secs.saturating_mul(1_000));
    let status = match wait_worker(&context.service, &key, &child, deadline, None) {
        WorkerWait::Exited(status) => status,
        WorkerWait::Stopping => return Err("VERIFICATION_INTERRUPTED".into()),
        WorkerWait::TimedOut => return Err("VERIFICATION_TIMEOUT".into()),
        WorkerWait::ApprovalRequested => return Err("VERIFICATION_APPROVAL_REQUESTED".into()),
    };
    drop(child);
    let code = status.code().unwrap_or(-1);
    context
        .service
        .record_project_check(context.run_id.clone(), epoch, commit_sha.to_owned(), code)
        .map_err(|error| error.code)?;
    if !status.success() {
        return Err("PROJECT_VERIFICATION_FAILED".into());
    }
    verify_snapshot(snapshot, commit_sha)?;
    Ok(true)
}
