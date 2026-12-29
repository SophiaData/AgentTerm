//! Workflow run state-machine driver: the Coder drive loop, the Reviewer
//! loop, the retained-lease-aware internal pause and the worker key helpers.
//!
//! Moved verbatim from `workflow_runtime/mod.rs`; the public entry points and
//! the run context stay in the parent module.

use super::*;

fn provider_limit_reason(status: Option<u16>, quota: bool) -> &'static str {
    match (status, quota) {
        (_, true) => "PROVIDER_QUOTA_EXHAUSTED",
        (Some(529), false) => "PROVIDER_OVERLOADED",
        _ => "PROVIDER_RATE_LIMITED",
    }
}

struct ReviewArtifacts {
    repository_worktree: PathBuf,
    snapshot: PathBuf,
    outputs: Vec<PathBuf>,
    stderr: Vec<PathBuf>,
}

impl Drop for ReviewArtifacts {
    fn drop(&mut self) {
        for path in self.outputs.iter().chain(&self.stderr) {
            let _ = fs::remove_file(path);
        }
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repository_worktree)
            .args([
                "-c",
                "core.longpaths=true",
                "worktree",
                "remove",
                "--force",
                "--",
            ])
            .arg(&self.snapshot)
            .output();
    }
}

pub(super) fn drive_run(
    context: RunContext,
    base_sha: String,
    first_child: Arc<Mutex<ManagedChild>>,
    mut stderr_path: PathBuf,
    mut gate: Option<ApprovalGate>,
) {
    let mut loop_index = context.loop_index;
    let mut lease_epoch = context.lease_epoch;
    let mut child = first_child;
    let mut rate_limit_attempts = 0_u32;
    let mut initial_instruction_pending =
        context.loop_index == 1 && context.initial_instruction.is_some();
    let wall_deadline = context
        .started_at
        .saturating_add(context.max_wall_secs.saturating_mul(1_000));
    loop {
        let key = worker_key(&context, loop_index, lease_epoch, WorkerRole::Coder);
        let gate_wait = gate.as_ref().map(|gate| GateWait {
            request_dir: &gate.request_dir,
            run_id: &context.run_id,
            lease_epoch,
        });
        let status = match wait_worker(&context.service, &key, &child, wall_deadline, gate_wait) {
            WorkerWait::Exited(status) => status,
            WorkerWait::Stopping => {
                let _ = fs::remove_file(&stderr_path);
                return;
            }
            WorkerWait::TimedOut => {
                let _ = fs::remove_file(&stderr_path);
                pause(&context, lease_epoch, "MAX_WALL_SECS");
                return;
            }
            WorkerWait::ApprovalRequested => {
                let _ = fs::remove_file(&stderr_path);
                return;
            }
        };
        drop(gate.take());
        let output_category = child
            .lock()
            .ok()
            .map(|mut c| {
                c.finish_output();
                c.finish_stderr();
                finish_usage(&context.service, &mut c)
            })
            .and_then(|output| output.category);
        drop(child);
        // The run may have been paused while keeping this lease epoch alive
        // (WORKER_TERMINATION_FAILED). Stop driving before any rate-limit
        // bookkeeping, internal pause or Reviewer spawn can escape Paused.
        if let Err(error) = context.service.assert_running_worktree_lease(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
        ) {
            let _ = fs::remove_file(&stderr_path);
            eprintln!("AgentTerm coder turn no longer advances: {}", error.code);
            return;
        }
        let stderr = if status.success() {
            String::new()
        } else {
            read_bounded_tail(&stderr_path, DIAGNOSTIC_LIMIT).unwrap_or_default()
        };
        let _ = fs::remove_file(&stderr_path);
        if !status.success()
            && let Some((http_status, quota)) = detect_rate_limit(&stderr)
        {
            let reported = context
                .service
                .report_provider_rate_limit(ProviderRateLimitReport {
                    provider: provider_label(&context, "coder"),
                    http_status,
                    reason: provider_limit_reason(http_status, quota).into(),
                    retry_after_ms: parse_retry_after_ms(&stderr),
                    now: 0,
                });
            if quota {
                pause(&context, lease_epoch, "PROVIDER_QUOTA_EXHAUSTED");
                return;
            }
            if let Ok(limit) = reported
                && rate_limit_attempts < RUNTIME_RATE_LIMIT_RETRY_ATTEMPTS
            {
                // The exited child is gone: detach it so the lease heartbeat
                // keeps renewing the lease for the whole backoff window.
                if let Err(error) = context.service.detach_lease_child(
                    context.worktree_id.clone(),
                    context.run_id.clone(),
                    lease_epoch,
                ) {
                    eprintln!(
                        "AgentTerm coder rate-limit lease detach failed: {}",
                        error.code
                    );
                    return;
                }
                match wait_rate_limit_backoff(
                    &context.service,
                    &context,
                    lease_epoch,
                    limit.retry_at,
                    wall_deadline,
                ) {
                    BackoffExit::Elapsed => {}
                    BackoffExit::Stopping => return,
                    BackoffExit::WallDeadline => {
                        pause(&context, lease_epoch, "MAX_WALL_SECS");
                        return;
                    }
                    BackoffExit::LeaseLost => {
                        eprintln!("AgentTerm stale coder lease during rate-limit backoff");
                        return;
                    }
                }
                // Re-check right before respawning so an interrupt/takeover
                // that bumped the lease epoch cannot run an old Coder twice.
                if let Err(error) = context.service.assert_running_worktree_lease(
                    context.worktree_id.clone(),
                    context.run_id.clone(),
                    lease_epoch,
                ) {
                    eprintln!(
                        "AgentTerm coder is no longer running before rate-limit respawn: {}",
                        error.code
                    );
                    return;
                }
                rate_limit_attempts += 1;
                // A retry of the first Coder turn is still the same turn, so
                // it keeps the scheduled directive. Later loops and review
                // continuations must not inject it again.
                let retry_instruction = if loop_index == 1 && initial_instruction_pending {
                    context.initial_instruction.as_deref()
                } else {
                    None
                };
                match spawn_coder(
                    &context,
                    loop_index,
                    lease_epoch,
                    None,
                    None,
                    retry_instruction,
                ) {
                    Ok(mut spawned) => {
                        if let Err(error) = context.service.attach_lease_child(
                            context.worktree_id.clone(),
                            context.run_id.clone(),
                            lease_epoch,
                            spawned.child.pid(),
                            spawned.child.start_ts(),
                        ) {
                            eprintln!(
                                "AgentTerm coder respawn lease attach failed: {}",
                                error.code
                            );
                            pause(&context, lease_epoch, "LEASE_ATTACH_FAILED");
                            return;
                        }
                        register_usage(
                            &context,
                            &mut spawned.child,
                            loop_index,
                            lease_epoch,
                            false,
                        );
                        stderr_path = spawned.stderr_path;
                        gate = spawned.gate;
                        child = Arc::new(Mutex::new(spawned.child));
                        context.service.register_worker(
                            worker_key(&context, loop_index, lease_epoch, WorkerRole::Coder),
                            Arc::clone(&child),
                        );
                        continue;
                    }
                    Err(_) => {
                        pause(&context, lease_epoch, "CODER_START_FAILED");
                        return;
                    }
                }
            }
        }
        if status.success() && rate_limit_attempts > 0 {
            rate_limit_attempts = 0;
            if let Err(error) = context
                .service
                .clear_provider_rate_limit(provider_label(&context, "coder"))
            {
                eprintln!("AgentTerm coder rate-limit clear failed: {}", error.code);
            }
        }
        if let Err(error) = context.service.assert_running_worktree_lease(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
        ) {
            eprintln!("AgentTerm coder is no longer running: {}", error.code);
            return;
        }
        let exit_code = status.code().unwrap_or(1);
        if status.success() && context.coder_cli == Some(ManagedCli::Claude) {
            let result = checkpoint::commit_file_edits(
                &context.worktree_path,
                &context.worktree_branch,
                &base_sha,
            );
            if let Err(reason) = result {
                pause(&context, lease_epoch, &reason);
                return;
            }
        }
        let checkpoint = match coder_checkpoint(&context, loop_index, &base_sha) {
            Ok(checkpoint) => checkpoint,
            Err(reason) => {
                pause(&context, lease_epoch, &reason);
                return;
            }
        };
        let transition = match context.service.record_coder_result(CoderResult {
            run_id: context.run_id.clone(),
            lease_epoch,
            thread_id: context.thread_id.clone(),
            commit_sha: checkpoint.commit_sha.clone(),
            base_sha: base_sha.clone(),
            diff_sha: checkpoint.diff_sha,
            exit_code,
            stderr_tail: if status.success() {
                String::new()
            } else {
                let category = classify_cli_error(&stderr);
                if category == "CLI_NONZERO_EXIT" {
                    output_category.unwrap_or(category).into()
                } else {
                    category.into()
                }
            },
            now: now_millis(),
        }) {
            Ok(transition) => transition,
            Err(error) => {
                eprintln!("AgentTerm workflow coder result failed: {}", error.code);
                return;
            }
        };
        initial_instruction_pending = false;
        if transition.circuit_breaker.is_some() {
            return;
        }

        lease_epoch = transition.lease.lease_epoch;
        let review = match run_reviewer_loop(
            &context,
            loop_index,
            lease_epoch,
            &base_sha,
            &checkpoint.commit_sha,
        ) {
            Ok(review) => review,
            Err(reason) => {
                pause(&context, lease_epoch, &reason);
                return;
            }
        };
        if let Err(reason) = verify_snapshot(&context.worktree_path, &checkpoint.commit_sha) {
            pause(&context, lease_epoch, &reason);
            return;
        }
        if review.0 == ReviewDecision::Approve
            && let Err(error) = context.service.record_checkpoint_verification(
                context.run_id.clone(),
                lease_epoch,
                checkpoint.commit_sha.clone(),
            )
        {
            pause(&context, lease_epoch, &error.code);
            return;
        }
        let transition = match context.service.record_reviewer_decision(ReviewerResult {
            run_id: context.run_id.clone(),
            lease_epoch,
            decision: review.0,
            summary: review.1,
            now: now_millis(),
        }) {
            Ok(transition) => transition,
            Err(error) => {
                eprintln!("AgentTerm workflow reviewer result failed: {}", error.code);
                return;
            }
        };
        if transition.circuit_breaker.is_some()
            || transition.run.status != agentterm_core::automation::WorkflowRunStatus::Running
        {
            return;
        }
        loop_index = transition.run.current_loop;
        lease_epoch = transition.lease.lease_epoch;
        let next = match spawn_coder(&context, loop_index, lease_epoch, None, None, None) {
            Ok(next) => next,
            Err(reason) => {
                pause(&context, lease_epoch, &reason);
                return;
            }
        };
        let mut next_child = next.child;
        stderr_path = next.stderr_path;
        gate = next.gate;
        if let Err(error) = context.service.attach_lease_child(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
            next_child.pid(),
            next_child.start_ts(),
        ) {
            let _ = fs::remove_file(&stderr_path);
            pause(&context, lease_epoch, "LEASE_ATTACH_FAILED");
            eprintln!("AgentTerm workflow lease attachment failed: {}", error.code);
            return;
        }
        register_usage(&context, &mut next_child, loop_index, lease_epoch, false);
        child = Arc::new(Mutex::new(next_child));
        context.service.register_worker(
            worker_key(&context, loop_index, lease_epoch, WorkerRole::Coder),
            Arc::clone(&child),
        );
    }
}

fn run_reviewer_loop(
    context: &RunContext,
    loop_index: u32,
    lease_epoch: u64,
    base_sha: &str,
    commit_sha: &str,
) -> Result<(ReviewDecision, String), String> {
    context
        .service
        .assert_running_worktree_lease(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
        )
        .map_err(|error| error.code)?;
    let snapshot = reviewer_snapshot(context, loop_index, commit_sha)?;
    let mut artifacts = ReviewArtifacts {
        repository_worktree: context.worktree_path.clone(),
        snapshot: snapshot.clone(),
        outputs: Vec::new(),
        stderr: Vec::new(),
    };
    let checked = run_project_check(
        context,
        &snapshot,
        loop_index,
        lease_epoch,
        base_sha,
        commit_sha,
    )?;
    let evidence = context
        .reviewer_cli
        .map(|_| review_evidence(&snapshot, base_sha, commit_sha, checked));
    let mut repair_attempts = 0_u32;
    let mut reviewer_rate_limit_attempts = 0_u32;
    loop {
        // A backoff retry or a repair attempt may follow an interrupt/takeover
        // or an operator pause that kept the lease; never spawn a Reviewer for
        // an epoch that lost the lease or for a run that is no longer Running.
        context
            .service
            .assert_running_worktree_lease(
                context.worktree_id.clone(),
                context.run_id.clone(),
                lease_epoch,
            )
            .map_err(|error| error.code)?;
        let output_path =
            reviewer_output_path(&context.run_id, loop_index, lease_epoch, repair_attempts)?;
        let stderr_path =
            reviewer_stderr_path(&context.run_id, loop_index, lease_epoch, repair_attempts)?;
        artifacts.outputs.push(output_path.clone());
        artifacts.stderr.push(stderr_path.clone());
        let mut child = spawn_reviewer(
            context,
            &snapshot,
            &output_path,
            &stderr_path,
            loop_index,
            lease_epoch,
            (repair_attempts, evidence.as_deref()),
        )?;
        if let Err(error) = context.service.attach_lease_child(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
            child.pid(),
            child.start_ts(),
        ) {
            return Err(error.code);
        }
        register_usage(context, &mut child, loop_index, lease_epoch, true);
        let key = worker_key(context, loop_index, lease_epoch, WorkerRole::Reviewer);
        let child = Arc::new(Mutex::new(child));
        context
            .service
            .register_worker(key.clone(), Arc::clone(&child));
        let status = match wait_worker(
            &context.service,
            &key,
            &child,
            context
                .started_at
                .saturating_add(context.max_wall_secs.saturating_mul(1_000)),
            None,
        ) {
            WorkerWait::Exited(status) => status,
            WorkerWait::Stopping => return Err("INTERRUPTED".into()),
            WorkerWait::TimedOut => return Err("MAX_WALL_SECS".into()),
            WorkerWait::ApprovalRequested => return Err("APPROVAL_REQUESTED".into()),
        };
        let cli_output = child
            .lock()
            .ok()
            .map(|mut c| {
                c.finish_output();
                c.finish_stderr();
                finish_usage(&context.service, &mut c)
            })
            .unwrap_or_default();
        drop(child);
        let stderr = read_bounded_tail(&stderr_path, DIAGNOSTIC_LIMIT).unwrap_or_default();
        let output = read_bounded_tail(&output_path, REVIEW_OUTPUT_LIMIT);
        let diagnostic = if status.success() {
            "CLI_INVALID_REVIEW_DECISION".to_owned()
        } else {
            let mut category = classify_cli_error(&stderr);
            if category == "CLI_NONZERO_EXIT" {
                category = cli_output
                    .category
                    .unwrap_or_else(|| classify_cli_error(output.as_deref().unwrap_or_default()));
            }
            format!("exit={}; {category}", status.code().unwrap_or(-1))
        };
        if status.success() && reviewer_rate_limit_attempts > 0 {
            reviewer_rate_limit_attempts = 0;
            if let Err(error) = context
                .service
                .clear_provider_rate_limit(provider_label(context, "reviewer"))
            {
                eprintln!("AgentTerm reviewer rate-limit clear failed: {}", error.code);
            }
        }
        if !status.success()
            && let Some((http_status, quota)) = detect_rate_limit(&stderr)
        {
            let reported = context
                .service
                .report_provider_rate_limit(ProviderRateLimitReport {
                    provider: provider_label(context, "reviewer"),
                    http_status,
                    reason: provider_limit_reason(http_status, quota).into(),
                    retry_after_ms: parse_retry_after_ms(&stderr),
                    now: 0,
                });
            if quota {
                return Err("PROVIDER_QUOTA_EXHAUSTED".into());
            }
            if let Ok(limit) = reported
                && reviewer_rate_limit_attempts < RUNTIME_RATE_LIMIT_RETRY_ATTEMPTS
            {
                if let Err(error) = context.service.detach_lease_child(
                    context.worktree_id.clone(),
                    context.run_id.clone(),
                    lease_epoch,
                ) {
                    eprintln!(
                        "AgentTerm reviewer rate-limit lease detach failed: {}",
                        error.code
                    );
                    return Err("LEASE_ATTACH_FAILED".into());
                }
                match wait_rate_limit_backoff(
                    &context.service,
                    context,
                    lease_epoch,
                    limit.retry_at,
                    context
                        .started_at
                        .saturating_add(context.max_wall_secs.saturating_mul(1_000)),
                ) {
                    BackoffExit::Elapsed => {}
                    BackoffExit::Stopping => return Err("INTERRUPTED".into()),
                    BackoffExit::WallDeadline => return Err("MAX_WALL_SECS".into()),
                    BackoffExit::LeaseLost => {
                        eprintln!("AgentTerm stale reviewer lease during rate-limit backoff");
                        return Err("LEASE_ATTACH_FAILED".into());
                    }
                }
                reviewer_rate_limit_attempts += 1;
                continue;
            }
        }
        let parsed = if status.success() {
            if context.reviewer_cli.is_some() {
                cli_output.review.ok_or(())
            } else {
                parse_review_envelope(&output?)
            }
        } else {
            Err(())
        };
        match parsed {
            Ok(review) => {
                verify_snapshot(&snapshot, commit_sha)?;
                return Ok(review);
            }
            Err(()) => {
                let transition = context
                    .service
                    .record_invalid_reviewer_output(context.run_id.clone(), lease_epoch, diagnostic)
                    .map_err(|error| error.code)?;
                if transition.circuit_breaker.is_some() {
                    return Err("INVALID_REVIEW_DECISION".into());
                }
                repair_attempts += 1;
            }
        }
    }
}

/// Internal pause for a failure the drive loop itself observed. The run may
/// meanwhile have been paused by an operator RPC while keeping its lease
/// (WORKER_TERMINATION_FAILED); `pause_running_workflow` refuses to touch such
/// a run, so the retained lease is never released by the old loop.
pub(super) fn pause(context: &RunContext, lease_epoch: u64, reason: &str) {
    if let Err(error) = context.service.pause_running_workflow(
        context.run_id.clone(),
        lease_epoch,
        reason.to_owned(),
    ) {
        eprintln!(
            "AgentTerm internal pause skipped ({reason}): {}",
            error.code
        );
    }
}

pub(super) fn worker_key(
    context: &RunContext,
    loop_index: u32,
    lease_epoch: u64,
    role: WorkerRole,
) -> WorkerKey {
    worker_key_for(&context.run_id, loop_index, lease_epoch, role)
}

fn worker_key_for(run_id: &str, loop_index: u32, lease_epoch: u64, role: WorkerRole) -> WorkerKey {
    WorkerKey::new(run_id, loop_index, lease_epoch, role)
}
