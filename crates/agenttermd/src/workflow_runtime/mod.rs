//! Workflow run runtime: public entry points, run context and coordination.
//!
//! The drive loop and Reviewer loop live in `driver`, worker process
//! construction/waiting in `worker`, Reviewer envelope parsing in `review`,
//! rate-limit retry policy in `rate_limit`, approval shims in `approval_gate`
//! and git checkpoints/snapshots in `checkpoint`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agentterm_core::automation::{
    ApprovalActionRequest, CoderResult, ManagedCli, ProviderRateLimitReport,
    RUNTIME_RATE_LIMIT_RETRY_ATTEMPTS, ReviewDecision, ReviewerResult, WorkflowDispatchResult,
    WorkflowRun, detect_rate_limit, high_risk_action_type,
};
use agentterm_core::protocol::{self, RpcError};
use serde::Deserialize;

use crate::process::ManagedChild;
use crate::rpc::{BoardService, WorkerKey, WorkerRole};

mod approval_gate;
mod checkpoint;
pub(crate) use checkpoint::{verify_resume_worktree, verify_snapshot};
mod driver;
mod rate_limit;
mod review;
mod usage;
mod verification;
mod worker;

use approval_gate::*;
use checkpoint::{coder_checkpoint, git_text, reviewer_snapshot, short_hash};
use driver::*;
use rate_limit::*;
use review::*;
pub(crate) use usage::CliOutput;
use usage::{collect_output, finish_usage, register_usage};
use verification::run_project_check;
use worker::*;

const REVIEW_OUTPUT_LIMIT: u64 = 64 * 1024;
const DIAGNOSTIC_LIMIT: u64 = 8 * 1024;

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: Mutex<()> = Mutex::new(());

struct RunContext {
    service: BoardService,
    run_id: String,
    task_id: String,
    task_title: String,
    task_description: Option<String>,
    coder_cli: Option<ManagedCli>,
    reviewer_cli: Option<ManagedCli>,
    issue_id: String,
    worktree_id: String,
    worktree_path: PathBuf,
    worktree_branch: String,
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

pub(crate) fn shared_git_directory(path: &std::path::Path) -> Result<PathBuf, String> {
    let directory = git_text(
        path,
        true,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    fs::canonicalize(directory).map_err(|_| "Git 共享目录不可访问".into())
}

pub(crate) fn remote_base(path: &std::path::Path, branch: &str) -> Result<String, String> {
    let sha = git_text(path, true, &["rev-parse", "HEAD"])?;
    checkpoint::verify_coder_start(path, branch, &sha)?;
    Ok(sha)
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
    let (coder_cli, reviewer_cli) = service.cli_binding(run.id.clone())?;
    if coder_cli == Some(ManagedCli::Claude) {
        checkpoint::verify_coder_start(&worktree_path, &worktree.branch, &base_sha)
            .map_err(|reason| fail_start(service, run, lease_epoch, &reason))?;
    }
    let context = RunContext {
        service: service.clone(),
        run_id: run.id.clone(),
        task_id: run.task_id.clone(),
        task_title: task.title.clone(),
        task_description: task.source_description.clone(),
        coder_cli,
        reviewer_cli,
        issue_id: run.issue_id.clone(),
        worktree_id,
        worktree_path,
        worktree_branch: worktree.branch.clone(),
        project_root,
        thread_id: format!("thread-{}", short_hash(&run.id)),
        loop_index: run.current_loop,
        lease_epoch,
        started_at: run.started_at,
        max_wall_secs: run.max_wall_secs,
        initial_instruction: initial_instruction.map(str::to_owned),
    };
    let mut spawned = spawn_coder(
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
        pause(&context, context.lease_epoch, "LEASE_ATTACH_FAILED");
        let _ = fs::remove_file(&spawned.stderr_path);
        return Err(error);
    }
    register_usage(
        &context,
        &mut spawned.child,
        context.loop_index,
        context.lease_epoch,
        false,
    );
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
        if let Err(error) = service.pause_running_workflow(
            run_id.to_owned(),
            lease_epoch,
            "CODER_THREAD_START_FAILED".into(),
        ) {
            eprintln!(
                "AgentTerm internal pause skipped (CODER_THREAD_START_FAILED): {}",
                error.code
            );
        }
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
    if let Err(error) =
        service.pause_running_workflow(run.id.clone(), lease_epoch, "CODER_START_FAILED".into())
    {
        eprintln!(
            "AgentTerm internal pause skipped (CODER_START_FAILED): {}",
            error.code
        );
    }
    protocol::error(
        "CODER_START_FAILED",
        format!("无法启动 Coder：{reason}"),
        false,
    )
}

#[cfg(test)]
mod tests;
