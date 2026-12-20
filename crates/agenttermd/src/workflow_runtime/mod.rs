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

use crate::process::ManagedChild;
use crate::rpc::{BoardService, WorkerKey, WorkerRole};

mod approval_gate;
mod checkpoint;
mod rate_limit;

use approval_gate::*;
use checkpoint::*;
use rate_limit::*;

const WORKER_POLL: Duration = Duration::from_millis(80);
const REVIEW_OUTPUT_LIMIT: u64 = 64 * 1024;
const DIAGNOSTIC_LIMIT: u64 = 8 * 1024;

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
    /// The scheduled directive of an Autopilot run. Injected into the first
    /// Coder turn only; kept on the context so a same-turn rate-limit retry
    /// does not silently drop it.
    initial_instruction: Option<String>,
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

pub(crate) fn start_coder(
    service: &BoardService,
    dispatch: &WorkflowDispatchResult,
    initial_instruction: Option<&str>,
) -> Result<(), RpcError> {
    start_coder_run(
        service,
        &dispatch.run,
        dispatch.lease.lease_epoch,
        None,
        None,
        initial_instruction,
    )
}

pub(crate) fn start_coder_run(
    service: &BoardService,
    run: &WorkflowRun,
    lease_epoch: u64,
    prompt_note: Option<&str>,
    approved_command: Option<&str>,
    initial_instruction: Option<&str>,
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
        initial_instruction: initial_instruction.map(str::to_owned),
    };
    let spawned = spawn_coder(
        &context,
        context.loop_index,
        context.lease_epoch,
        prompt_note,
        approved_command,
        initial_instruction,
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
        let _ = service.pause_running_workflow(
            context.run_id.clone(),
            context.lease_epoch,
            "LEASE_ATTACH_FAILED".into(),
        );
        let _ = fs::remove_file(&spawned.stderr_path);
        return Err(error);
    }
    let key = worker_key(
        &context,
        context.loop_index,
        context.lease_epoch,
        WorkerRole::Coder,
    );
    let stderr_path = spawned.stderr_path;
    let gate = spawned.gate;
    let child = Arc::new(Mutex::new(spawned.child));
    service.register_worker(key.clone(), Arc::clone(&child));
    let worker_stderr = stderr_path.clone();
    // Keep the registration reachable when the monitor thread cannot start:
    // dropping the closure alone only drops the child's Arc, so terminate and
    // unregister explicitly through the same path as any other Worker stop.
    let spawn_child = Arc::clone(&child);
    if let Err(error) = thread::Builder::new()
        .name(format!("agentterm-run-{}", short_hash(&context.run_id)))
        .spawn(move || drive_run(context, base_sha, child, worker_stderr, gate))
    {
        return Err(handle_thread_start_failure(
            service,
            &run.id,
            lease_epoch,
            &key,
            &spawn_child,
            &error,
            &stderr_path,
        ));
    }
    Ok(())
}

/// A registered Worker whose monitor thread could not start must still be
/// stopped before its lease can be released. `stop_worker_registration`
/// terminates the child first and only unregisters once that is confirmed;
/// when it returns false the process may still be writing, so the run is
/// paused with its lease retained (the same state the operator retry
/// `workflow.pause` releases) instead of taking the releasing pause path.
pub(crate) fn handle_thread_start_failure(
    service: &BoardService,
    run_id: &str,
    lease_epoch: u64,
    key: &WorkerKey,
    child: &Arc<Mutex<ManagedChild>>,
    error: &std::io::Error,
    stderr_path: &Path,
) -> RpcError {
    let stopped = stop_worker_registration(service, key, child);
    if stopped {
        // Only a confirmed stop makes the log disposable: when the child may
        // still be writing the stderr file stays for diagnosis.
        let _ = fs::remove_file(stderr_path);
        let _ = service.pause_running_workflow(
            run_id.to_owned(),
            lease_epoch,
            "CODER_THREAD_START_FAILED".into(),
        );
        return protocol::error(
            "INTERNAL",
            format!("无法启动 Coder 监控线程：{error}"),
            true,
        );
    }
    // The pause reason is persisted by the keeping-lease path; the trigger is
    // the monitor thread that could not start. Keep `reason` as the old name.
    eprintln!(
        "{}",
        serde_json::json!({
            "event": "worker_termination_failed",
            "component": "workflow_runtime",
            "operation": "start_coder_run",
            "reason": "CODER_THREAD_START_FAILED",
            "triggerReason": "CODER_THREAD_START_FAILED",
            "pauseReason": protocol::ERR_WORKER_TERMINATION_FAILED,
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "leaseRetained": true,
            "detail": error.to_string(),
        })
    );
    match service.pause_workflow_keeping_lease(run_id.to_owned(), lease_epoch) {
        Ok(()) => protocol::error(
            protocol::ERR_WORKER_TERMINATION_FAILED,
            format!(
                "Coder 监控线程启动失败，且子进程未能确认终止；运行已暂停但租约保留，请重试：{error}"
            ),
            true,
        ),
        Err(pause_error) => {
            // The write failed: say whether the same-epoch lease is merely
            // expired (a workflow.pause retry with this epoch still applies),
            // was superseded/missing (that retry cannot work), or cannot be
            // read back because storage itself is failing.
            let guidance = service.retained_lease_pause_guidance(run_id, lease_epoch);
            eprintln!(
                "{}",
                serde_json::json!({
                    "event": "worker_termination_failed_pause_write_failed",
                    "component": "workflow_runtime",
                    "operation": "start_coder_run",
                    "reason": "CODER_THREAD_START_FAILED",
                    "triggerReason": "CODER_THREAD_START_FAILED",
                    "pauseReason": protocol::ERR_WORKER_TERMINATION_FAILED,
                    "runId": run_id,
                    "leaseEpoch": lease_epoch,
                    "leaseRetained": guidance.state != crate::rpc::workflow::RetainedLeaseState::SupersededOrMissing,
                    "leaseState": guidance.state.as_str(),
                    "retryable": guidance.retryable,
                    "guidance": guidance.message,
                    "errorCode": pause_error.code,
                    "errorMessage": pause_error.message,
                })
            );
            let retained =
                guidance.state != crate::rpc::workflow::RetainedLeaseState::SupersededOrMissing;
            let retained_note = if retained { "，租约仍保留" } else { "" };
            protocol::error(
                protocol::ERR_WORKER_TERMINATION_FAILED,
                format!(
                    "Coder 监控线程启动失败，且子进程未能确认终止；未能写入暂停状态{retained_note}：{}（{error}）。{}",
                    pause_error.message, guidance.message
                ),
                guidance.retryable,
            )
        }
    }
}

fn fail_start(
    service: &BoardService,
    run: &WorkflowRun,
    lease_epoch: u64,
    reason: &str,
) -> RpcError {
    let _ =
        service.pause_running_workflow(run.id.clone(), lease_epoch, "CODER_START_FAILED".into());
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
            let _ = context
                .service
                .clear_provider_rate_limit(provider_label("coder"));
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
        initial_instruction_pending = false;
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
        let next = match spawn_coder(&context, loop_index, lease_epoch, None, None, None) {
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
            worker_key(&context, loop_index, lease_epoch, WorkerRole::Coder),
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
    initial_instruction: Option<&str>,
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
    if let Some(instruction) = initial_instruction {
        prompt.push_str("\n\nScheduled directive for this run:\n");
        prompt.push_str(instruction);
    }
    if let Some(interjection) = queued {
        prompt.push_str("\n\nQueued human interjection for this turn:\n");
        prompt.push_str(&interjection.instruction);
    }
    let gate = ApprovalGate::prepare(&context.run_id, lease_epoch)?;
    let gate = ApprovalGate::require_unattended_gate(&context.issue_id, gate)?;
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
    if is_unattended_issue(&context.issue_id) {
        apply_unattended_env_sanitization(&mut command);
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
    // The Reviewer inherits the Coder's binary fallback and args override, so
    // an unattended Autopilot run must give it the same minimal environment.
    if is_unattended_issue(&context.issue_id) {
        apply_unattended_env_sanitization(&mut command);
    }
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

fn wait_worker(
    service: &BoardService,
    key: &WorkerKey,
    child: &Arc<Mutex<ManagedChild>>,
    wall_deadline: u64,
    gate: Option<GateWait<'_>>,
) -> WorkerWait {
    loop {
        if service.workers_stopping() {
            stop_worker_registration(service, key, child);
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
                let _ = service.pause_running_workflow(
                    gate.run_id.to_owned(),
                    gate.lease_epoch,
                    "APPROVAL_REQUEST_FAILED".into(),
                );
            }
            stop_worker_registration(service, key, child);
            return WorkerWait::ApprovalRequested;
        }
        let status = child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten());
        if let Some(status) = status {
            service.unregister_worker_if_same(key, child);
            return WorkerWait::Exited(status);
        }
        if now_millis() >= wall_deadline {
            stop_worker_registration(service, key, child);
            return WorkerWait::TimedOut;
        }
        thread::sleep(WORKER_POLL);
    }
}

fn stop_worker_registration(
    service: &BoardService,
    key: &WorkerKey,
    child: &Arc<Mutex<ManagedChild>>,
) -> bool {
    let stopped = match child.lock() {
        Ok(mut child) => match child.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => child.terminate().is_ok(),
            Err(error) => {
                eprintln!("AgentTerm worker status check failed: {error}");
                false
            }
        },
        Err(error) => {
            eprintln!("AgentTerm worker lock failed: {error}");
            false
        }
    };
    if stopped {
        service.unregister_worker_if_same(key, child);
    }
    stopped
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

/// Internal pause for a failure the drive loop itself observed. The run may
/// meanwhile have been paused by an operator RPC while keeping its lease
/// (WORKER_TERMINATION_FAILED); `pause_running_workflow` refuses to touch such
/// a run, so the retained lease is never released by the old loop.
fn pause(context: &RunContext, lease_epoch: u64, reason: &str) {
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

fn worker_key(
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

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests;
