use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agentterm_core::automation::{
    ApprovalActionRequest, CoderResult, ProviderRateLimitReport, RUNTIME_RATE_LIMIT_RETRY_ATTEMPTS,
    ReviewDecision, ReviewerResult, WorkflowDispatchResult, WorkflowRun, detect_rate_limit,
    high_risk_action_type,
};
use agentterm_core::protocol::{self, RpcError};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::process::ManagedChild;
use crate::rpc::BoardService;

const WORKER_POLL: Duration = Duration::from_millis(80);
/// Upper bound for one backoff sleep slice so shutdown, the wall-clock budget
/// and lease takeovers are observed while a 429 retry window is pending.
const RATE_LIMIT_BACKOFF_SLICE: Duration = Duration::from_millis(250);
const REVIEW_OUTPUT_LIMIT: u64 = 64 * 1024;
const DIAGNOSTIC_LIMIT: u64 = 8 * 1024;
const GATE_TOOLS: &[&str] = &["git", "gh", "npm", "pnpm", "cargo", "docker"];

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: Mutex<()> = Mutex::new(());

struct RunContext {
    service: BoardService,
    run_id: String,
    task_id: String,
    task_title: String,
    issue_id: String,
    worktree_id: String,
    worktree_path: PathBuf,
    project_root: PathBuf,
    thread_id: String,
    loop_index: u32,
    lease_epoch: u64,
    started_at: u64,
    max_wall_secs: u64,
}

struct CoderCheckpoint {
    commit_sha: String,
    diff_sha: String,
}

struct SpawnedWorker {
    child: ManagedChild,
    stderr_path: PathBuf,
    gate: Option<ApprovalGate>,
}

struct RoleInvocation {
    command: Command,
    stdin_prompt: Option<String>,
}

struct ResolvedProgram {
    program: OsString,
    prefix_args: Vec<OsString>,
    batch_wrapper: bool,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewEnvelope {
    decision: ReviewDecision,
    summary: String,
}

enum WorkerWait {
    Exited(ExitStatus),
    Stopping,
    TimedOut,
    ApprovalRequested,
}

enum BackoffExit {
    Elapsed,
    Stopping,
    WallDeadline,
    LeaseLost,
}

struct ApprovalGate {
    root: PathBuf,
    bin_dir: PathBuf,
    hooks_dir: PathBuf,
    request_dir: PathBuf,
    use_file: PathBuf,
}

struct GateWait<'a> {
    request_dir: &'a Path,
    run_id: &'a str,
    lease_epoch: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GateApprovalRequest {
    action_type: String,
    command: String,
}

pub(crate) fn start_coder(
    service: &BoardService,
    dispatch: &WorkflowDispatchResult,
) -> Result<(), RpcError> {
    start_coder_run(
        service,
        &dispatch.run,
        dispatch.lease.lease_epoch,
        None,
        None,
    )
}

pub(crate) fn start_coder_run(
    service: &BoardService,
    run: &WorkflowRun,
    lease_epoch: u64,
    prompt_note: Option<&str>,
    approved_command: Option<&str>,
) -> Result<(), RpcError> {
    let worktree_id = run
        .worktree_id
        .clone()
        .ok_or_else(|| protocol::error("INVALID_STATE", "运行缺少 Worktree", false))?;
    let snapshot = service.snapshot()?;
    let worktree = snapshot
        .worktrees
        .iter()
        .find(|worktree| worktree.id == worktree_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "Worktree 不存在", false))?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == run.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    let worktree_path = PathBuf::from(&worktree.path);
    let project_root = PathBuf::from(&task.project_id);
    let base_sha = git_text(&worktree_path, false, &["rev-parse", "HEAD"])
        .map_err(|reason| fail_start(service, run, lease_epoch, &reason))?;
    let context = RunContext {
        service: service.clone(),
        run_id: run.id.clone(),
        task_id: run.task_id.clone(),
        task_title: task.title.clone(),
        issue_id: run.issue_id.clone(),
        worktree_id,
        worktree_path,
        project_root,
        thread_id: format!("thread-{}", short_hash(&run.id)),
        loop_index: run.current_loop,
        lease_epoch,
        started_at: run.started_at,
        max_wall_secs: run.max_wall_secs,
    };
    let spawned = spawn_coder(
        &context,
        context.loop_index,
        context.lease_epoch,
        prompt_note,
        approved_command,
    )
    .map_err(|reason| fail_start(service, run, lease_epoch, &reason))?;
    let pid = spawned.child.pid();
    let start_ts = spawned.child.start_ts();
    if let Err(error) = service.attach_lease_child(
        context.worktree_id.clone(),
        context.run_id.clone(),
        context.lease_epoch,
        pid,
        start_ts,
    ) {
        let _ = service.pause_workflow(
            context.run_id.clone(),
            context.lease_epoch,
            "LEASE_ATTACH_FAILED".into(),
        );
        let _ = fs::remove_file(&spawned.stderr_path);
        return Err(error);
    }
    let key = worker_key(&context, context.loop_index, context.lease_epoch, "coder");
    let stderr_path = spawned.stderr_path;
    let gate = spawned.gate;
    let child = Arc::new(Mutex::new(spawned.child));
    service.register_worker(key, Arc::clone(&child));
    let worker = context.service.clone();
    let worker_stderr = stderr_path.clone();
    if let Err(error) = thread::Builder::new()
        .name(format!("agentterm-run-{}", short_hash(&context.run_id)))
        .spawn(move || drive_run(context, base_sha, child, worker_stderr, gate))
    {
        worker.unregister_worker(&worker_key_for(
            &run.id,
            run.current_loop,
            lease_epoch,
            "coder",
        ));
        let _ = service.pause_workflow(
            run.id.clone(),
            lease_epoch,
            "CODER_THREAD_START_FAILED".into(),
        );
        let _ = fs::remove_file(&stderr_path);
        return Err(protocol::error(
            "INTERNAL",
            format!("无法启动 Coder 监控线程：{error}"),
            true,
        ));
    }
    Ok(())
}

fn fail_start(
    service: &BoardService,
    run: &WorkflowRun,
    lease_epoch: u64,
    reason: &str,
) -> RpcError {
    let _ = service.pause_workflow(run.id.clone(), lease_epoch, "CODER_START_FAILED".into());
    protocol::error(
        "CODER_START_FAILED",
        format!("无法启动 Coder：{reason}"),
        false,
    )
}

fn drive_run(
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
    let wall_deadline = context
        .started_at
        .saturating_add(context.max_wall_secs.saturating_mul(1_000));
    loop {
        let key = worker_key(&context, loop_index, lease_epoch, "coder");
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
        drop(child);
        let stderr_tail = if status.success() {
            String::new()
        } else {
            read_bounded_tail(&stderr_path, DIAGNOSTIC_LIMIT).unwrap_or_default()
        };
        let _ = fs::remove_file(&stderr_path);
        if !status.success()
            && let Some((http_status, quota)) = detect_rate_limit(&stderr_tail)
        {
            let reported = context
                .service
                .report_provider_rate_limit(ProviderRateLimitReport {
                    provider: provider_label("coder"),
                    http_status,
                    reason: stderr_tail.chars().take(280).collect(),
                    retry_after_ms: parse_retry_after_ms(&stderr_tail),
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
                if let Err(error) = context.service.assert_worktree_lease(
                    context.worktree_id.clone(),
                    context.run_id.clone(),
                    lease_epoch,
                ) {
                    eprintln!(
                        "AgentTerm stale coder lease before rate-limit respawn: {}",
                        error.code
                    );
                    return;
                }
                rate_limit_attempts += 1;
                match spawn_coder(&context, loop_index, lease_epoch, None, None) {
                    Ok(spawned) => {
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
                        stderr_path = spawned.stderr_path;
                        gate = spawned.gate;
                        child = Arc::new(Mutex::new(spawned.child));
                        context.service.register_worker(
                            worker_key(&context, loop_index, lease_epoch, "coder"),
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
            let _ = context
                .service
                .clear_provider_rate_limit(provider_label("coder"));
        }
        if let Err(error) = context.service.assert_worktree_lease(
            context.worktree_id.clone(),
            context.run_id.clone(),
            lease_epoch,
        ) {
            eprintln!("AgentTerm stale coder lease: {}", error.code);
            return;
        }
        let exit_code = status.code().unwrap_or(1);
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
            stderr_tail,
            now: now_millis(),
        }) {
            Ok(transition) => transition,
            Err(error) => {
                eprintln!("AgentTerm workflow coder result failed: {}", error.code);
                return;
            }
        };
        if transition.circuit_breaker.is_some() {
            return;
        }

        lease_epoch = transition.lease.lease_epoch;
        let review =
            match run_reviewer_loop(&context, loop_index, lease_epoch, &checkpoint.commit_sha) {
                Ok(review) => review,
                Err(reason) => {
                    pause(&context, lease_epoch, &reason);
                    return;
                }
            };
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
        let next = match spawn_coder(&context, loop_index, lease_epoch, None, None) {
            Ok(next) => next,
            Err(reason) => {
                pause(&context, lease_epoch, &reason);
                return;
            }
        };
        let next_child = next.child;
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
        child = Arc::new(Mutex::new(next_child));
        context.service.register_worker(
            worker_key(&context, loop_index, lease_epoch, "coder"),
            Arc::clone(&child),
        );
    }
}

fn run_reviewer_loop(
    context: &RunContext,
    loop_index: u32,
    lease_epoch: u64,
    commit_sha: &str,
) -> Result<(ReviewDecision, String), String> {
    context
        .service
        .assert_worktree_lease(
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
    let mut repair_attempts = 0_u32;
    let mut reviewer_rate_limit_attempts = 0_u32;
    loop {
        // A backoff retry or a repair attempt may follow an interrupt/takeover;
        // never spawn a stale reviewer for an epoch that lost the lease.
        context
            .service
            .assert_worktree_lease(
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
        let child = spawn_reviewer(
            context,
            &snapshot,
            &output_path,
            &stderr_path,
            loop_index,
            lease_epoch,
            repair_attempts,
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
        let key = worker_key(context, loop_index, lease_epoch, "reviewer");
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
        drop(child);
        let stderr = read_bounded_tail(&stderr_path, DIAGNOSTIC_LIMIT).unwrap_or_default();
        let diagnostic = if status.success() {
            stderr.clone()
        } else {
            format!("exit={}; {}", status.code().unwrap_or(-1), stderr.trim())
        };
        if status.success() && reviewer_rate_limit_attempts > 0 {
            reviewer_rate_limit_attempts = 0;
            let _ = context
                .service
                .clear_provider_rate_limit(provider_label("reviewer"));
        }
        if !status.success()
            && let Some((http_status, quota)) = detect_rate_limit(&stderr)
        {
            let reported = context
                .service
                .report_provider_rate_limit(ProviderRateLimitReport {
                    provider: provider_label("reviewer"),
                    http_status,
                    reason: stderr.chars().take(280).collect(),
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
        let output = read_bounded_tail(&output_path, REVIEW_OUTPUT_LIMIT)?;
        let parsed = if status.success() {
            parse_review_envelope(&output)
        } else {
            Err(())
        };
        match parsed {
            Ok(review) => return Ok(review),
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

fn spawn_coder(
    context: &RunContext,
    loop_index: u32,
    lease_epoch: u64,
    prompt_note: Option<&str>,
    approved_command: Option<&str>,
) -> Result<SpawnedWorker, String> {
    let queued = context
        .service
        .take_next_interjection(context.run_id.clone())
        .map_err(|error| format!("无法读取排队中的人工插话：{}", error.code))?;
    let mut prompt = format!(
        "You are the Coder for AgentTerm run {}. Work only in {}. Implement task {} ({}), \
         commit all changes on the current branch, and exit only after the commit is complete. \
         High-risk operations (git push, gh pr create/release, package/image publish) are blocked \
         unless a human approval directive explicitly authorizes the exact command.",
        context.run_id,
        context.worktree_path.display(),
        context.task_title,
        context.task_id
    );
    if let Some(note) = prompt_note {
        prompt.push_str("\n\nHuman directive:\n");
        prompt.push_str(note);
    }
    if let Some(interjection) = queued {
        prompt.push_str("\n\nQueued human interjection for this turn:\n");
        prompt.push_str(&interjection.instruction);
    }
    let gate = ApprovalGate::prepare(&context.run_id, lease_epoch)?;
    let RoleInvocation {
        mut command,
        stdin_prompt,
    } = role_command(
        "coder",
        &context.worktree_path,
        &prompt,
        context,
        loop_index,
        lease_epoch,
        false,
    );
    if let Some(gate) = &gate {
        let original_path = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(
            std::iter::once(gate.bin_dir.clone()).chain(std::env::split_paths(&original_path)),
        ) {
            command.env("PATH", path);
        }
        command.env("AGENTTERM_APPROVAL_REQUEST_DIR", &gate.request_dir);
        command.env("GIT_CONFIG_COUNT", "1");
        command.env("GIT_CONFIG_KEY_0", "core.hooksPath");
        command.env("GIT_CONFIG_VALUE_0", &gate.hooks_dir);
        if let Some(approved) = approved_command {
            command.env("AGENTTERM_APPROVED_COMMAND", approved);
            command.env("AGENTTERM_APPROVAL_USE_FILE", &gate.use_file);
            if let Some(action_type) = high_risk_action_type(approved) {
                command.env("AGENTTERM_APPROVED_ACTION_TYPE", action_type);
            }
            command.env("AGENTTERM_APPROVED_LEASE_EPOCH", lease_epoch.to_string());
        }
        command.env(
            "AGENTTERM_APPROVAL_TIMEOUT_SECS",
            context.max_wall_secs.to_string(),
        );
    }
    let stderr_path = worker_stderr_path(&context.run_id, loop_index, lease_epoch, "coder")?;
    let stderr = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&stderr_path)
        .map_err(|error| format!("无法创建 Coder 诊断输出：{error}"))?;
    command.stderr(Stdio::from(stderr));
    match ManagedChild::spawn_with_input(&mut command, stdin_prompt.as_deref().map(str::as_bytes)) {
        Ok(child) => Ok(SpawnedWorker {
            child,
            stderr_path,
            gate,
        }),
        Err(error) => {
            let _ = fs::remove_file(&stderr_path);
            Err(error.to_string())
        }
    }
}

fn spawn_reviewer(
    context: &RunContext,
    snapshot: &Path,
    output_path: &Path,
    stderr_path: &Path,
    loop_index: u32,
    lease_epoch: u64,
    repair_attempts: u32,
) -> Result<ManagedChild, String> {
    let output = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(output_path)
        .map_err(|error| format!("无法创建 Reviewer 输出：{error}"))?;
    let stderr = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(stderr_path)
        .map_err(|error| format!("无法创建 Reviewer 诊断输出：{error}"))?;
    let prompt = if repair_attempts == 0 {
        format!(
            "You are the read-only Reviewer for AgentTerm run {}. Inspect snapshot {} \
             and return exactly one JSON object with keys decision and summary. decision \
             must be APPROVE, REQUEST_CHANGES, or BLOCKED_NEEDS_HUMAN.",
            context.run_id,
            snapshot.display()
        )
    } else {
        format!(
            "Your previous review for AgentTerm run {} was not valid. Return only \
             JSON: {{\"decision\":\"APPROVE|REQUEST_CHANGES|BLOCKED_NEEDS_HUMAN\",\"summary\":\"...\"}}.",
            context.run_id
        )
    };
    let RoleInvocation {
        mut command,
        stdin_prompt,
    } = role_command(
        "reviewer",
        snapshot,
        &prompt,
        context,
        loop_index,
        lease_epoch,
        true,
    );
    command
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(stderr));
    ManagedChild::spawn_with_input(&mut command, stdin_prompt.as_deref().map(str::as_bytes))
        .map_err(|error| error.to_string())
}

fn role_command(
    role: &str,
    directory: &Path,
    prompt: &str,
    context: &RunContext,
    loop_index: u32,
    lease_epoch: u64,
    read_only: bool,
) -> RoleInvocation {
    let upper = role.to_ascii_uppercase();
    let binary = std::env::var_os(format!("AGENTTERM_{upper}_BIN"))
        .or_else(|| std::env::var_os("AGENTTERM_CODER_BIN"))
        .unwrap_or_else(|| "codex".into());
    let args = std::env::var(format!("AGENTTERM_{upper}_ARGS_JSON"))
        .ok()
        .and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
        .unwrap_or_else(|| {
            if read_only {
                vec!["exec".into(), "--sandbox".into(), "read-only".into()]
            } else {
                vec!["exec".into(), "--full-auto".into()]
            }
        });
    let configured_cmd = is_cmd_program(&binary);
    let resolved = resolve_program(binary);
    let mut command = Command::new(resolved.program);
    command.args(resolved.prefix_args);
    let stdin_prompt = (resolved.batch_wrapper || configured_cmd).then(|| prompt.to_owned());
    command.args(args);
    if stdin_prompt.is_none() {
        command.arg(prompt);
    }
    command
        .current_dir(directory)
        .env("AGENTTERM_ROLE", role.to_ascii_uppercase())
        .env("AGENTTERM_RUN_ID", &context.run_id)
        .env("AGENTTERM_ISSUE_ID", &context.issue_id)
        .env("AGENTTERM_WORKTREE", &context.worktree_path)
        .env("AGENTTERM_LOOP_INDEX", loop_index.to_string())
        .env("AGENTTERM_LEASE_EPOCH", lease_epoch.to_string())
        .stdin(if stdin_prompt.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    if read_only {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    } else {
        command.stdout(Stdio::null());
    }
    RoleInvocation {
        command,
        stdin_prompt,
    }
}

#[cfg(windows)]
fn is_cmd_program(binary: &OsString) -> bool {
    Path::new(binary)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.eq_ignore_ascii_case("cmd"))
}

#[cfg(not(windows))]
fn is_cmd_program(_: &OsString) -> bool {
    false
}

fn resolve_program(binary: OsString) -> ResolvedProgram {
    let path = Path::new(&binary);
    let resolved = if path.components().count() > 1 || path.extension().is_some() {
        path.to_path_buf()
    } else {
        resolve_on_path(&binary).unwrap_or_else(|| path.to_path_buf())
    };
    #[cfg(windows)]
    if resolved
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        })
    {
        return ResolvedProgram {
            program: OsString::from("cmd.exe"),
            prefix_args: vec![
                OsString::from("/D"),
                OsString::from("/S"),
                OsString::from("/C"),
                OsString::from("call"),
                resolved.into_os_string(),
            ],
            batch_wrapper: true,
        };
    }
    ResolvedProgram {
        program: resolved.into_os_string(),
        prefix_args: Vec::new(),
        batch_wrapper: false,
    }
}

fn resolve_on_path(binary: &OsString) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let extensions = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .filter(|extension| !extension.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    #[cfg(not(windows))]
    let extensions = vec![String::new()];
    for directory in std::env::split_paths(&path) {
        for extension in &extensions {
            let candidate = directory.join(format!("{}{}", binary.to_string_lossy(), extension));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn reviewer_snapshot(
    context: &RunContext,
    loop_index: u32,
    commit_sha: &str,
) -> Result<PathBuf, String> {
    let long_review_root = context.project_root.join(".agentterm").join("review");
    ensure_plain_parent(&context.project_root, &long_review_root)?;
    let review_root = crate::process::short_path(&long_review_root);
    let path = review_root.join(format!(
        "{}-{}-loop-{}",
        short_hash(&context.run_id),
        short_hash(commit_sha),
        loop_index
    ));
    if !path.join(".git").exists() {
        let path_text = path.to_string_lossy();
        git_text(
            &context.worktree_path,
            true,
            &["worktree", "add", "--detach", &path_text, commit_sha],
        )?;
    }
    Ok(path)
}

fn coder_checkpoint(
    context: &RunContext,
    loop_index: u32,
    base_sha: &str,
) -> Result<CoderCheckpoint, String> {
    let commit_sha = git_text(&context.worktree_path, false, &["rev-parse", "HEAD"])?;
    let checkpoint_ref = format!(
        "refs/agentterm/checkpoints/{}/loop-{loop_index}",
        context.thread_id
    );
    git_text(
        &context.worktree_path,
        false,
        &["update-ref", &checkpoint_ref, &commit_sha],
    )?;
    let diff = git_bytes(
        &context.worktree_path,
        true,
        &["diff", "--binary", base_sha, &commit_sha],
    )?;
    Ok(CoderCheckpoint {
        commit_sha,
        diff_sha: hex_digest(&diff),
    })
}

fn ensure_plain_parent(root: &Path, target: &Path) -> Result<(), String> {
    let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    let mut current = root.clone();
    let relative = target
        .strip_prefix(root)
        .map_err(|_| "Worktree 根目录超出项目目录".to_string())?;
    for component in relative.components() {
        current.push(component.as_os_str());
        if current.exists() {
            let metadata = fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err("Worktree 根目录不能包含符号链接或 reparse point".into());
            }
        } else {
            fs::create_dir(&current).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

impl ApprovalGate {
    fn prepare(run_id: &str, lease_epoch: u64) -> Result<Option<Self>, String> {
        let Some(gate_binary) = gate_binary() else {
            return Ok(None);
        };
        let root = crate::storage::data_dir()
            .map_err(|error| error.to_string())?
            .join("workflow-approval-gates")
            .join(short_hash(run_id))
            .join(format!("epoch-{lease_epoch}"));
        let bin_dir = root.join("bin");
        let hooks_dir = root.join("hooks");
        let request_dir = root.join("requests");
        fs::create_dir_all(&bin_dir).map_err(|error| error.to_string())?;
        fs::create_dir_all(&hooks_dir).map_err(|error| error.to_string())?;
        fs::create_dir_all(&request_dir).map_err(|error| error.to_string())?;
        let mut wrapped = false;
        for tool in GATE_TOOLS {
            let Some(real) = resolve_on_path(&OsString::from(tool)) else {
                continue;
            };
            write_gate_shim(&bin_dir, tool, &gate_binary, &real)?;
            wrapped = true;
        }
        if !wrapped {
            return Ok(None);
        }
        write_git_pre_push_hook(&hooks_dir, &gate_binary)?;
        Ok(Some(Self {
            use_file: root.join("approval.used"),
            root,
            bin_dir,
            hooks_dir,
            request_dir,
        }))
    }

    fn cleanup(&self) {
        for tool in GATE_TOOLS {
            let _ = fs::remove_file(shim_path(&self.bin_dir, tool));
        }
        let _ = fs::remove_file(self.hooks_dir.join("pre-push"));
        if let Ok(entries) = fs::read_dir(&self.request_dir) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|file_type| file_type.is_file()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let _ = fs::remove_file(&self.use_file);
        let _ = fs::remove_dir(&self.bin_dir);
        let _ = fs::remove_dir(&self.hooks_dir);
        let _ = fs::remove_dir(&self.request_dir);
        let _ = fs::remove_dir(&self.root);
    }
}

impl Drop for ApprovalGate {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn gate_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AGENTTERM_APPROVAL_GATE_BIN") {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let current = std::env::current_exe().ok()?;
    let stem = current.file_stem()?.to_string_lossy();
    (stem == "agenttermd").then_some(current)
}

fn shim_path(directory: &Path, tool: &str) -> PathBuf {
    #[cfg(windows)]
    {
        directory.join(format!("{tool}.cmd"))
    }
    #[cfg(not(windows))]
    {
        directory.join(tool)
    }
}

fn write_gate_shim(directory: &Path, tool: &str, gate: &Path, real: &Path) -> Result<(), String> {
    let path = shim_path(directory, tool);
    #[cfg(windows)]
    {
        let script = format!(
            "@echo off\r\n\"{}\" --approval-gate --real \"{}\" --name {tool} -- %*\r\nexit /b %ERRORLEVEL%\r\n",
            gate.display(),
            real.display()
        );
        fs::write(path, script).map_err(|error| error.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let script = format!(
            "#!/bin/sh\nexec '{}' --approval-gate --real '{}' --name {tool} -- \"$@\"\n",
            shell_quote(&gate.to_string_lossy()),
            shell_quote(&real.to_string_lossy())
        );
        fs::write(&path, script).map_err(|error| error.to_string())?;
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&path)
                .map_err(|error| error.to_string())?
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn write_git_pre_push_hook(directory: &Path, gate: &Path) -> Result<(), String> {
    let gate = gate
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\nif [ -n \"$AGENTTERM_APPROVAL_IN_PROGRESS\" ]; then exit 0; fi\nexec '{gate}' --approval-gate --approval-git-push \"$1\" \"$2\"\n"
    );
    let path = directory.join("pre-push");
    fs::write(&path, script).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&path)
            .map_err(|error| error.to_string())?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(unix)]
fn shell_quote(value: &str) -> String {
    value.replace('\'', "'\\''")
}

fn read_gate_request(directory: &Path) -> Option<(GateApprovalRequest, String)> {
    let mut entries = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|file_type| file_type.is_file())
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let metadata = entry.metadata().ok()?;
        if metadata.len() > 32 * 1024 {
            continue;
        }
        let bytes = fs::read(entry.path()).ok()?;
        let Ok(request) = serde_json::from_slice::<GateApprovalRequest>(&bytes) else {
            continue;
        };
        let command = strip_terminal_sequences(&request.command)
            .trim()
            .chars()
            .take(4_096)
            .collect::<String>();
        if command.is_empty() {
            continue;
        }
        return Some((
            GateApprovalRequest {
                action_type: request.action_type,
                command,
            },
            entry.file_name().to_string_lossy().into_owned(),
        ));
    }
    None
}

/// Waits until `retry_at` while staying responsive to stop requests, the wall
/// deadline and lease takeovers. Never sleeps for a whole backoff window.
fn wait_rate_limit_backoff(
    service: &BoardService,
    context: &RunContext,
    lease_epoch: u64,
    retry_at: u64,
    wall_deadline: u64,
) -> BackoffExit {
    loop {
        if service.workers_stopping() {
            return BackoffExit::Stopping;
        }
        let now = now_millis();
        if now >= wall_deadline {
            return BackoffExit::WallDeadline;
        }
        if service
            .assert_worktree_lease(
                context.worktree_id.clone(),
                context.run_id.clone(),
                lease_epoch,
            )
            .is_err()
        {
            return BackoffExit::LeaseLost;
        }
        if now >= retry_at {
            return BackoffExit::Elapsed;
        }
        let remaining = retry_at.min(wall_deadline).saturating_sub(now).max(1);
        thread::sleep(Duration::from_millis(
            remaining.min(RATE_LIMIT_BACKOFF_SLICE.as_millis() as u64),
        ));
    }
}

fn wait_worker(
    service: &BoardService,
    key: &str,
    child: &Arc<Mutex<ManagedChild>>,
    wall_deadline: u64,
    gate: Option<GateWait<'_>>,
) -> WorkerWait {
    loop {
        if service.workers_stopping() {
            if let Ok(mut child) = child.lock() {
                let _ = child.terminate();
            }
            service.unregister_worker(key);
            return WorkerWait::Stopping;
        }
        if let Some(gate) = gate.as_ref()
            && let Some((request, file_name)) = read_gate_request(gate.request_dir)
        {
            if service
                .request_action_approval(ApprovalActionRequest {
                    run_id: gate.run_id.to_owned(),
                    action_type: request.action_type,
                    command: request.command,
                    lease_epoch: gate.lease_epoch,
                    idempotency_key: format!(
                        "approval-gate:{}:{}:{file_name}",
                        gate.run_id, gate.lease_epoch
                    ),
                    now: now_millis(),
                })
                .is_err()
            {
                let _ = service.pause_workflow(
                    gate.run_id.to_owned(),
                    gate.lease_epoch,
                    "APPROVAL_REQUEST_FAILED".into(),
                );
            }
            if let Ok(mut child) = child.lock() {
                let _ = child.terminate();
            }
            service.unregister_worker(key);
            return WorkerWait::ApprovalRequested;
        }
        let status = child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten());
        if let Some(status) = status {
            service.unregister_worker(key);
            return WorkerWait::Exited(status);
        }
        if now_millis() >= wall_deadline {
            if let Ok(mut child) = child.lock() {
                let _ = child.terminate();
            }
            service.unregister_worker(key);
            return WorkerWait::TimedOut;
        }
        thread::sleep(WORKER_POLL);
    }
}

fn git_bytes(
    directory: &Path,
    disable_optional_locks: bool,
    args: &[&str],
) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    if disable_optional_locks {
        command.arg("--no-optional-locks");
    }
    command
        .arg("-C")
        .arg(directory)
        .args(["-c", "core.longpaths=true"])
        .args(args);
    let output = command
        .output()
        .map_err(|error| format!("无法启动 git：{error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if detail.is_empty() {
            "git 命令失败".into()
        } else {
            detail
        })
    }
}

fn git_text(
    directory: &Path,
    disable_optional_locks: bool,
    args: &[&str],
) -> Result<String, String> {
    String::from_utf8(git_bytes(directory, disable_optional_locks, args)?)
        .map(|text| text.trim().to_owned())
        .map_err(|_| "git 输出不是 UTF-8".into())
}

fn parse_review_envelope(output: &str) -> Result<(ReviewDecision, String), ()> {
    let output = strip_terminal_sequences(output);
    for (start, _) in output.match_indices('{').rev() {
        let mut deserializer = serde_json::Deserializer::from_str(&output[start..]);
        let Ok(envelope) = ReviewEnvelope::deserialize(&mut deserializer) else {
            continue;
        };
        let summary = envelope.summary.trim();
        if !summary.is_empty() {
            return Ok((envelope.decision, truncate_chars(summary, 2_000)));
        }
    }
    Err(())
}

fn strip_terminal_sequences(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek().is_some_and(|next| *next == '[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            } else if chars.peek().is_some_and(|next| *next == ']') {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek().is_some_and(|end| *end == '\\') {
                        chars.next();
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') {
                output.push(' ');
            }
            continue;
        }
        output.push(ch);
    }
    output
}

fn reviewer_output_path(
    run_id: &str,
    loop_index: u32,
    lease_epoch: u64,
    repair_attempts: u32,
) -> Result<PathBuf, String> {
    let directory = crate::storage::data_dir()
        .map_err(|error| error.to_string())?
        .join("workflow-review");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory.join(format!(
        "{}-loop-{loop_index}-epoch-{lease_epoch}-repair-{repair_attempts}.json",
        short_hash(run_id),
    )))
}

fn reviewer_stderr_path(
    run_id: &str,
    loop_index: u32,
    lease_epoch: u64,
    repair_attempts: u32,
) -> Result<PathBuf, String> {
    worker_path(&format!(
        "review-{}-loop-{loop_index}-epoch-{lease_epoch}-repair-{repair_attempts}.stderr",
        short_hash(run_id),
    ))
}

fn worker_stderr_path(
    run_id: &str,
    loop_index: u32,
    lease_epoch: u64,
    role: &str,
) -> Result<PathBuf, String> {
    worker_path(&format!(
        "{}-loop-{loop_index}-epoch-{lease_epoch}-{role}.stderr",
        short_hash(run_id)
    ))
}

fn worker_path(file_name: &str) -> Result<PathBuf, String> {
    let directory = crate::storage::data_dir()
        .map_err(|error| error.to_string())?
        .join("workflow-diagnostics");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory.join(file_name))
}

fn read_bounded_tail(path: &Path, limit: u64) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    if length > limit {
        file.seek(SeekFrom::Start(length - limit))
            .map_err(|error| error.to_string())?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn pause(context: &RunContext, lease_epoch: u64, reason: &str) {
    let _ = context
        .service
        .pause_workflow(context.run_id.clone(), lease_epoch, reason.to_owned());
}

fn worker_key(context: &RunContext, loop_index: u32, lease_epoch: u64, role: &str) -> String {
    worker_key_for(&context.run_id, loop_index, lease_epoch, role)
}

fn worker_key_for(run_id: &str, loop_index: u32, lease_epoch: u64, role: &str) -> String {
    format!("{run_id}:loop-{loop_index}:epoch-{lease_epoch}:{role}")
}

fn short_hash(value: &str) -> String {
    hex_digest(value.as_bytes()).chars().take(12).collect()
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn provider_label(role: &str) -> String {
    let upper = role.to_ascii_uppercase();
    let binary = std::env::var_os(format!("AGENTTERM_{upper}_BIN"))
        .or_else(|| std::env::var_os("AGENTTERM_CODER_BIN"))
        .unwrap_or_else(|| "codex".into());
    let stem = Path::new(&binary)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("provider");
    stem.to_ascii_lowercase().chars().take(40).collect()
}

fn parse_retry_after_ms(stderr: &str) -> Option<u64> {
    let lower = stderr.to_ascii_lowercase();
    for marker in ["retry-after", "retry_after", "retry after", "try again in"] {
        let Some((_, tail)) = lower.split_once(marker) else {
            continue;
        };
        let digits: String = tail
            .chars()
            .skip_while(|ch| !ch.is_ascii_digit())
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        let seconds = digits.parse::<u64>().unwrap_or(0);
        if seconds > 0 {
            return Some(seconds.saturating_mul(1_000));
        }
    }
    None
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::{
        REVIEW_OUTPUT_LIMIT, now_millis, parse_retry_after_ms, parse_review_envelope,
        read_bounded_tail, read_gate_request,
    };
    use agentterm_core::automation::{InterjectionMode, ReviewDecision, WorkflowInterjectRequest};
    use agentterm_core::protocol::{self, RpcRequest};
    use std::fs;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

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
        let parsed = parse_review_envelope(
            "result:\n{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"补测试\"}",
        )
        .unwrap();
        assert_eq!(parsed.0, ReviewDecision::RequestChanges);
        assert_eq!(parsed.1, "补测试");
        assert!(parse_review_envelope("looks good").is_err());
        assert!(
            parse_review_envelope("{\"decision\":\"APPROVE\",\"summary\":\"ok\",\"extra\":true}")
                .is_err()
        );
        assert_eq!(
            parse_review_envelope(
                "\u{1b}[32m{\"decision\":\"APPROVE\",\"summary\":\"ansi\"}\u{1b}[0m"
            )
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

    #[cfg(windows)]
    #[test]
    fn batch_agent_is_launched_through_cmd_with_arguments() {
        let root =
            std::env::temp_dir().join(format!("agentterm batch agent {}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let script = root.join("agent.cmd");
        fs::write(
            &script,
            "@echo off\r\n>result.txt echo %~1\r\n>args.txt echo %*\r\n",
        )
        .unwrap();
        let resolved = super::resolve_program(script.as_os_str().to_os_string());
        let status = Command::new(resolved.program)
            .args(resolved.prefix_args)
            .arg("hello world")
            .arg("second")
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(
            fs::read_to_string(root.join("result.txt"))
                .unwrap()
                .trim()
                .ends_with("hello world")
        );
        assert!(
            fs::read_to_string(root.join("args.txt"))
                .unwrap()
                .contains("second")
        );
    }

    #[cfg(windows)]
    #[test]
    fn batch_agent_prompt_is_not_interpreted_by_cmd() {
        use std::process::Stdio;

        let _env_lock = super::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!(
            "agentterm-batch-injection-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&root).unwrap();
        let script = root.join("agent.cmd");
        let output = root.join("prompt.txt");
        let escaped_output = output.to_string_lossy();
        fs::write(
            &script,
            format!(
                "@echo off\r\n\"{}\" --version >nul 2>nul\r\n\"{}\\System32\\findstr.exe\" \"^\" > \"{}\"\r\n",
                std::env::current_exe().unwrap().display(),
                std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()),
                escaped_output
            ),
        )
        .unwrap();
        let binary = std::env::var_os("AGENTTERM_CODER_BIN");
        let args = std::env::var_os("AGENTTERM_CODER_ARGS_JSON");
        let coder_args = std::env::var_os("AGENTTERM_CODER_ARGS_JSON");
        unsafe {
            std::env::set_var("AGENTTERM_CODER_BIN", &script);
            std::env::set_var("AGENTTERM_CODER_ARGS_JSON", "[]");
        }
        let resolved = super::resolve_program(script.as_os_str().to_os_string());
        assert!(resolved.batch_wrapper);
        let mut command = Command::new(resolved.program);
        command
            .args(resolved.prefix_args)
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let prompt = "fix & echo injected | calc ^ %TEMP% > escaped";
        let input = format!("{prompt}\r\n");
        let mut child =
            crate::process::ManagedChild::spawn_with_input(&mut command, Some(input.as_bytes()))
                .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && child.try_wait().unwrap().is_none() {
            thread::sleep(Duration::from_millis(20));
        }
        drop(child);
        let written = fs::read_to_string(&output).unwrap();
        assert!(written.trim().contains(prompt), "{written:?}");
        assert!(!root.join("injected").exists());
        unsafe {
            match binary {
                Some(value) => std::env::set_var("AGENTTERM_CODER_BIN", value),
                None => std::env::remove_var("AGENTTERM_CODER_BIN"),
            }
            match args.or(coder_args) {
                Some(value) => std::env::set_var("AGENTTERM_CODER_ARGS_JSON", value),
                None => std::env::remove_var("AGENTTERM_CODER_ARGS_JSON"),
            }
        }
    }

    #[test]
    fn real_review_loop_pauses_after_three_request_changes_rounds() {
        let _env_lock = super::TEST_ENV_LOCK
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
                 echo %AGENTTERM_LOOP_INDEX% >>progress.txt\r\n\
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
                    serde_json::to_string(&vec![
                        "/D",
                        "/C",
                        coder_script.to_string_lossy().as_ref(),
                    ])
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
        assert_eq!(
            fs::read_dir(data.join("workflow-review")).unwrap().count(),
            0
        );
        assert_eq!(
            fs::read_dir(data.join("workflow-diagnostics"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn coder_rate_limit_backoff_counts_attempts_and_clears_after_success() {
        let _env_lock = super::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!(
            "agentterm-rate-limit-{}-{}",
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
        if cfg!(windows) {
            let coder_script = root.join("coder.cmd");
            fs::write(
                &coder_script,
                "@echo off\r\n\
                 setlocal EnableDelayedExpansion\r\n\
                 set attempt=0\r\n\
                 if exist count.txt set /p attempt=<count.txt\r\n\
                 set /a attempt=attempt+1\r\n\
                 >count.txt echo !attempt!\r\n\
                 if !attempt! leq 3 (\r\n\
                   echo HTTP 429 too many requests retry-after: 1 1>&2\r\n\
                   exit /b 1\r\n\
                 )\r\n\
                 echo %AGENTTERM_LOOP_INDEX%>>progress.txt\r\n\
                 git add progress.txt\r\n\
                 git commit -m \"coder after 429\" >NUL\r\n",
            )
            .unwrap();
            let reviewer_script = root.join("reviewer.cmd");
            fs::write(
                &reviewer_script,
                "@echo off\r\n\
                 echo {\"decision\":\"APPROVE\",\"summary\":\"recovered after 429\"}\r\n",
            )
            .unwrap();
            unsafe {
                std::env::set_var("AGENTTERM_CODER_BIN", "cmd.exe");
                std::env::set_var(
                    "AGENTTERM_CODER_ARGS_JSON",
                    serde_json::to_string(&vec![
                        "/D",
                        "/C",
                        coder_script.to_string_lossy().as_ref(),
                    ])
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
                 attempt=0\n\
                 if [ -f count.txt ]; then attempt=$(cat count.txt); fi\n\
                 attempt=$((attempt + 1))\n\
                 echo \"$attempt\" > count.txt\n\
                 if [ \"$attempt\" -le 3 ]; then\n\
                   echo \"HTTP 429 too many requests retry-after: 1\" >&2\n\
                   exit 1\n\
                 fi\n\
                 echo \"$AGENTTERM_LOOP_INDEX\" >> progress.txt\n\
                 git add progress.txt\n\
                 git commit -m \"coder after 429\" >/dev/null\n",
            )
            .unwrap();
            let reviewer_script = root.join("reviewer.sh");
            fs::write(
                &reviewer_script,
                "#!/bin/sh\n\
                 printf '%s\\n' '{\"decision\":\"APPROVE\",\"summary\":\"recovered after 429\"}'\n",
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
                    serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()])
                        .unwrap(),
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
                "id": "task-rate-limit",
                "projectId": project.canonicalize().unwrap().to_string_lossy(),
                "title": "429 退避与恢复",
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

        let deadline = Instant::now() + Duration::from_secs(45);
        let mut seen_attempts = std::collections::BTreeSet::new();
        let run = loop {
            let snapshot = board
                .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
                .unwrap();
            let runtime = board.runtime_status().unwrap();
            for limit in runtime.rate_limits {
                seen_attempts.insert(limit.attempts);
            }
            if let Some(run) = snapshot.runs.first()
                && run.status != agentterm_core::automation::WorkflowRunStatus::Running
            {
                break run.clone();
            }
            assert!(Instant::now() < deadline, "{snapshot:?}");
            thread::sleep(Duration::from_millis(50));
        };
        let runtime_after = board.runtime_status().unwrap();
        board.shutdown();
        restore_env(previous);

        assert_eq!(
            run.status,
            agentterm_core::automation::WorkflowRunStatus::Done,
            "pause_reason={:?}",
            run.pause_reason
        );
        assert!(
            seen_attempts.contains(&1) && seen_attempts.contains(&2) && seen_attempts.contains(&3),
            "observed attempts: {seen_attempts:?}"
        );
        assert!(
            runtime_after.rate_limits.is_empty(),
            "successful coder turn clears the provider limit: {:?}",
            runtime_after.rate_limits
        );
    }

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
        let started = Instant::now();
        let result = super::wait_worker(
            &board,
            "timeout-test",
            &child,
            now_millis().saturating_sub(1),
            None,
        );
        assert!(matches!(result, super::WorkerWait::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(2));
        board.shutdown();
    }

    fn backoff_fixture(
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
                child_pid: None,
                child_start_ts: None,
                now: now_millis(),
            })
            .unwrap();
        assert_eq!(dispatched.run.status.as_str(), "RUNNING");
        (board, dispatched)
    }

    fn backoff_context(
        board: &crate::rpc::BoardService,
        dispatched: &agentterm_core::automation::WorkflowDispatchResult,
    ) -> super::RunContext {
        super::RunContext {
            service: board.clone(),
            run_id: dispatched.run.id.clone(),
            task_id: dispatched.run.task_id.clone(),
            task_title: "退避租约测试".into(),
            issue_id: dispatched.run.issue_id.clone(),
            worktree_id: dispatched.run.worktree_id.clone().unwrap(),
            worktree_path: std::path::PathBuf::from("."),
            project_root: std::path::PathBuf::from("."),
            thread_id: "thread-backoff".into(),
            loop_index: dispatched.run.current_loop,
            lease_epoch: dispatched.lease.lease_epoch,
            started_at: dispatched.run.started_at,
            max_wall_secs: dispatched.run.max_wall_secs,
        }
    }

    #[test]
    fn rate_limit_backoff_wakes_for_elapsed_deadline_lease_loss_and_stop() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-backoff-wait-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let (board, dispatched) = backoff_fixture(&root, "lease");
        let context = backoff_context(&board, &dispatched);
        let epoch = context.lease_epoch;
        // Deadline already reached: do not sleep at all.
        let exit = super::wait_rate_limit_backoff(
            &board,
            &context,
            epoch,
            now_millis().saturating_add(60_000),
            now_millis().saturating_sub(1),
        );
        assert!(matches!(exit, super::BackoffExit::WallDeadline));
        // Normal retry window elapses quickly without a long blocking sleep.
        let started = Instant::now();
        let retry_at = now_millis().saturating_add(200);
        let exit = super::wait_rate_limit_backoff(
            &board,
            &context,
            epoch,
            retry_at,
            now_millis().saturating_add(60_000),
        );
        assert!(matches!(exit, super::BackoffExit::Elapsed));
        assert!(started.elapsed() < Duration::from_secs(3));

        // A pause/takeover while waiting must abort the wait, not respawn later.
        let worker_board = board.clone();
        let worker = thread::spawn(move || {
            super::wait_rate_limit_backoff(
                &worker_board,
                &context,
                epoch,
                now_millis().saturating_add(60_000),
                now_millis().saturating_add(120_000),
            )
        });
        thread::sleep(Duration::from_millis(120));
        board
            .pause_workflow(dispatched.run.id.clone(), epoch, "TEST_TAKEOVER".into())
            .unwrap();
        let started = Instant::now();
        let exit = worker.join().unwrap();
        assert!(matches!(exit, super::BackoffExit::LeaseLost));
        assert!(started.elapsed() < Duration::from_secs(3));
        board.shutdown();

        // Shutdown during a long window returns promptly instead of sleeping it out.
        let (board, dispatched) = backoff_fixture(&root, "stop");
        let context = backoff_context(&board, &dispatched);
        let epoch = context.lease_epoch;
        let worker_board = board.clone();
        let worker = thread::spawn(move || {
            super::wait_rate_limit_backoff(
                &worker_board,
                &context,
                epoch,
                now_millis().saturating_add(60_000),
                now_millis().saturating_add(120_000),
            )
        });
        thread::sleep(Duration::from_millis(120));
        let started = Instant::now();
        board.shutdown();
        let exit = worker.join().unwrap();
        assert!(matches!(exit, super::BackoffExit::Stopping));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn interrupt_and_steer_terminates_worker_and_restarts_the_same_run() {
        let _env_lock = super::TEST_ENV_LOCK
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
                     git add .\r\n\
                     git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m restarted\r\n\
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
                    serde_json::to_string(&vec![
                        "/D",
                        "/C",
                        coder_script.to_string_lossy().as_ref(),
                    ])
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
                    serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()])
                        .unwrap(),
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
        let run_id =
            loop {
                let snapshot = board
                    .list_bot_comms(agentterm_core::automation::BotCommsQuery::default())
                    .unwrap();
                if let Some(run) = snapshot.runs.iter().find(|run| {
                    run.status == agentterm_core::automation::WorkflowRunStatus::Running
                }) && root.join("first.marker").is_file()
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
                        && run.status == agentterm_core::automation::WorkflowRunStatus::Done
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

    #[test]
    fn high_risk_worker_command_waits_for_approval_and_resumes_after_decision() {
        let _env_lock = super::TEST_ENV_LOCK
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
                     git add .\r\n\
                     git -c user.email=agentterm@example.test -c user.name=AgentTerm commit -m approved\r\n\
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
                    serde_json::to_string(&vec![
                        "/D",
                        "/C",
                        coder_script.to_string_lossy().as_ref(),
                    ])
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
                    serde_json::to_string(&vec![reviewer_script.to_string_lossy().as_ref()])
                        .unwrap(),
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
                && snapshot
                    .runs
                    .iter()
                    .any(|run| run.status == agentterm_core::automation::WorkflowRunStatus::Done)
            {
                break;
            }
            assert!(Instant::now() < deadline, "{snapshot:?}");
            thread::sleep(Duration::from_millis(50));
        }
        board.shutdown();
        restore_env(previous);
    }

    fn restore_env<const N: usize>(previous: [(&str, Option<std::ffi::OsString>); N]) {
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
}
