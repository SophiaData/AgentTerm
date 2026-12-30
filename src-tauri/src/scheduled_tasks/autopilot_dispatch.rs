use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::task_process::{self, ProcessError};
use crate::tools::{candidate_search_dirs, resolve_binary};

use super::*;

pub(crate) fn is_autopilot_task(task: &ScheduledTask) -> bool {
    task.tool_id == AUTOPILOT_TOOL_ID
}

pub(crate) fn execute_task_with_cancel(
    task: &ScheduledTask,
    cancel: &AtomicBool,
    trigger_ms: u64,
    projects: Option<&ProjectStore>,
) -> ScheduledRun {
    let started = now_ms();
    let result = run_process(task, cancel, trigger_ms, projects);
    let finished = now_ms();
    match result {
        Ok((code, output)) => ScheduledRun {
            started_at_ms: started,
            finished_at_ms: finished,
            status: if code == 0 { "成功" } else { "失败" }.into(),
            exit_code: Some(code),
            output,
            playbook: run_playbook_source(task),
        },
        Err(error) if is_head_rule(task) && error.contains("idempotencyKey=") => ScheduledRun {
            started_at_ms: trigger_ms,
            finished_at_ms: finished,
            status: "待核实".into(),
            exit_code: None,
            output: error,
            playbook: run_playbook_source(task),
        },
        Err(error) => ScheduledRun {
            started_at_ms: started,
            finished_at_ms: finished,
            status: "失败".into(),
            exit_code: None,
            output: error,
            playbook: run_playbook_source(task),
        },
    }
}

pub(crate) fn failed_run(message: &str) -> ScheduledRun {
    let now = now_ms();
    ScheduledRun {
        started_at_ms: now,
        finished_at_ms: now,
        status: "失败".into(),
        exit_code: None,
        output: message.to_string(),
        playbook: None,
    }
}

pub(crate) fn failed_run_for_task(task: &ScheduledTask, message: &str) -> ScheduledRun {
    ScheduledRun {
        playbook: run_playbook_source(task),
        ..failed_run(message)
    }
}

pub(crate) fn run_process(
    task: &ScheduledTask,
    cancel: &AtomicBool,
    trigger_ms: u64,
    projects: Option<&ProjectStore>,
) -> Result<(i32, String), String> {
    if is_autopilot_task(task) {
        return run_autopilot(task, cancel, trigger_ms, projects);
    }
    let binary = resolve_tool(&task.tool_id)?;
    let cwd = normalize_project_dir(&task.project_path)?;
    let (program, mut args) = command_for_tool(&binary, &task.tool_id, task.model.as_deref())?;
    args.push(task.prompt.clone());
    let timeout = Duration::from_secs(task.timeout_minutes.saturating_mul(60));
    let cancelled = || cancel.load(Ordering::SeqCst);
    let captured = task_process::run_scheduler_process_with_cancel(
        program,
        args,
        cwd,
        timeout,
        OUTPUT_LIMIT * 4,
        &cancelled,
    )
    .map_err(|error| process_error_text(error, task.timeout_minutes))?;
    Ok((
        captured.exit_code,
        trim_output(&String::from_utf8_lossy(&captured.output)),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AutopilotPayload {
    pub project_id: String,
    pub prompt: String,
    pub max_loops: u32,
    pub max_wall_secs: u64,
    pub concurrency_limit: usize,
    /// Optional explicit Board task binding. Rules saved before this field
    /// existed deserialize to None and keep the unique-candidate selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

/// The unique key for one Autopilot firing: the rule id plus the slot (scheduled)
/// or trigger timestamp (manual) that actually fired, never the advanced slot.
pub(crate) fn autopilot_idempotency_key(task_id: &str, trigger_ms: u64) -> String {
    format!("autopilot:{task_id}:{trigger_ms}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutopilotTarget {
    pub(crate) task_id: String,
    pub(crate) worktree_id: String,
}

/// Picks the Board task to drive and an idle, materialized Worktree for it.
/// With `task_id` = Some the binding is checked precisely (same project, not
/// Done, and an unarchived lease-free Worktree whose directory exists); with
/// None the legacy behavior requires exactly one dispatchable candidate.
pub(crate) fn select_autopilot_target_for(
    board: &agentterm_core::repository::BoardSnapshot,
    project_id: &str,
    task_id: Option<&str>,
) -> Result<AutopilotTarget, String> {
    let idle_worktree = |task_id: &str| {
        board.worktrees.iter().find(|worktree| {
            worktree.task_id == task_id
                && !worktree.archived
                && worktree
                    .writer_lease_id
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default()
                    .is_empty()
                && !worktree.path.trim().is_empty()
                && Path::new(&worktree.path).is_dir()
        })
    };
    let bound_task_id = task_id.map(str::trim).filter(|id| !id.is_empty());
    // Resolve the Worktree once, together with the task, so the candidate and
    // the final pair can never disagree about which Worktree was idle.
    let (board_task, worktree) = match bound_task_id {
        Some(bound) => {
            let task = board
                .tasks
                .iter()
                .find(|task| task.id == bound)
                .ok_or_else(|| {
                    format!("Autopilot 绑定的 Board 任务 {bound} 不存在，无法安全派发")
                })?;
            if task.project_id != project_id {
                return Err(format!(
                    "Autopilot 绑定的 Board 任务 {bound} 不属于该项目，无法安全派发"
                ));
            }
            if task.status == agentterm_core::repository::BoardStatus::Done {
                return Err(format!(
                    "Autopilot 绑定的 Board 任务 {bound} 已完成，无法安全派发"
                ));
            }
            let worktree = idle_worktree(&task.id).ok_or_else(|| {
                format!(
                    "Autopilot 绑定的 Board 任务 {bound} 没有未归档、无 lease 且目录存在的可用 Worktree，无法安全派发"
                )
            })?;
            (task, worktree)
        }
        None => {
            let mut candidates = board.tasks.iter().filter_map(|task| {
                if task.project_id != project_id
                    || task.status == agentterm_core::repository::BoardStatus::Done
                {
                    return None;
                }
                idle_worktree(&task.id).map(|worktree| (task, worktree))
            });
            let candidate = candidates.next().ok_or_else(|| {
                "Autopilot 项目没有未完成且 Worktree 空闲可用的 Board 任务，无法安全派发"
                    .to_string()
            })?;
            if candidates.next().is_some() {
                return Err(
                    "Autopilot 项目有多个可派发的未完成 Board 任务，无法唯一确定目标；请先收敛为一个"
                        .into(),
                );
            }
            candidate
        }
    };
    Ok(AutopilotTarget {
        task_id: board_task.id.clone(),
        worktree_id: worktree.id.clone(),
    })
}

/// Legacy entry point: no explicit binding, so exactly one dispatchable
/// candidate must exist in the project. Kept for the existing target-selection
/// regression tests; production paths call `select_autopilot_target_for`.
#[cfg(test)]
pub(crate) fn select_autopilot_target(
    board: &agentterm_core::repository::BoardSnapshot,
    project_id: &str,
) -> Result<AutopilotTarget, String> {
    select_autopilot_target_for(board, project_id, None)
}

pub(crate) fn board_snapshot() -> Result<agentterm_core::repository::BoardSnapshot, String> {
    let snapshot = crate::daemon_client::rpc_with_start(
        agentterm_core::protocol::BOARD_SNAPSHOT,
        serde_json::Value::Null,
    )?;
    serde_json::from_value(
        snapshot
            .get("value")
            .cloned()
            .ok_or("daemon 看板响应缺少 value")?,
    )
    .map_err(|error| format!("Autopilot 看板响应解析失败：{error}"))
}

pub(crate) fn pause_autopilot_run(
    run_id: &str,
    lease_epoch: u64,
    reason: &str,
) -> Result<(), String> {
    crate::daemon_client::rpc_with_start(
        agentterm_core::protocol::WORKFLOW_PAUSE,
        serde_json::json!({
            "runId": run_id,
            "leaseEpoch": lease_epoch,
            "reason": reason,
        }),
    )
    .map(|_| ())
}

/// Cancellation observed after dispatch must not leave an untracked run behind.
pub(crate) fn abort_dispatched_run(
    message: &str,
    run_id: &str,
    lease_epoch: u64,
    idempotency_key: &str,
    reason: &str,
) -> String {
    match pause_autopilot_run(run_id, lease_epoch, reason) {
        Ok(()) => {
            format!("{message}（已请求暂停该运行；run={run_id}，idempotencyKey={idempotency_key}）")
        }
        // Dynamic error text goes before the markers: the output parser reads
        // the last `run=` / `idempotencyKey=` occurrence, so error text that
        // itself mentions one of them must never come after our own values.
        Err(error) => format!(
            "{message}（自动暂停失败：{error}；请到运行态人工停止；run={run_id}，idempotencyKey={idempotency_key}）"
        ),
    }
}

pub(crate) fn run_autopilot(
    task: &ScheduledTask,
    cancel: &AtomicBool,
    trigger_ms: u64,
    projects: Option<&ProjectStore>,
) -> Result<(i32, String), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("Autopilot 运行已取消".into());
    }
    let payload: AutopilotPayload = serde_json::from_str(&task.prompt)
        .map_err(|error| format!("Autopilot 规则内容无效：{error}"))?;
    // Re-check budgets at execution time: the stored payload is the source of
    // truth for the run, regardless of what the form or an older build allowed.
    crate::autopilot::validate_rule_budget(
        payload.max_loops,
        payload.max_wall_secs,
        payload.concurrency_limit,
    )?;
    let projects =
        projects.ok_or_else(|| "Autopilot 项目登记尚未就绪，无法安全派发".to_string())?;
    let project_id = projects
        .with_registered_project(&payload.project_id, |_, text| Ok(text))
        .map_err(|error| format!("Autopilot 项目未登记或已移除：{error}"))?;
    if is_head_rule(task) {
        if payload.task_id.as_deref().is_none_or(str::is_empty) {
            return Err("Git 事件规则必须绑定具体看板任务".into());
        }
        let current_head = registered_head(task, Some(projects))?;
        if task.project_path != project_id
            || task.git_head.as_deref() != Some(current_head.as_str())
        {
            return Err("Git 事件项目或 HEAD 已变化，请等待新的观察".into());
        }
    }
    let board = board_snapshot()?;
    let target = select_autopilot_target_for(&board, &project_id, payload.task_id.as_deref())?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Autopilot 运行已取消".into());
    }
    let idempotency_key = autopilot_idempotency_key(&task.id, trigger_ms);
    let dispatch = serde_json::json!({
        "dispatch": {
            "issueId": idempotency_key.clone(),
            "taskId": target.task_id,
            "worktreeId": target.worktree_id,
            "budgets": {
                "maxLoops": payload.max_loops,
                "maxTurns": crate::autopilot::AUTOPILOT_MAX_TURNS,
                "maxWallSecs": payload.max_wall_secs
            },
            "initialInstruction": payload.prompt,
            "now": now_ms()
        }
    });
    let result =
        crate::daemon_client::rpc_with_start(agentterm_core::protocol::WORKFLOW_DISPATCH, dispatch)
            .map_err(|error| {
                format!(
                    "Autopilot workflow.dispatch 失败：{error}（idempotencyKey={idempotency_key}）"
                )
            })?;
    let workflow: agentterm_core::automation::WorkflowDispatchResult =
        serde_json::from_value(result.get("value").cloned().ok_or_else(|| {
            format!(
                "Autopilot workflow.dispatch 响应缺少 value（idempotencyKey={idempotency_key}）"
            )
        })?)
        .map_err(|error| {
            format!("Autopilot 派发响应解析失败：{error}（idempotencyKey={idempotency_key}）")
        })?;
    if cancel.load(Ordering::SeqCst) {
        return Err(abort_dispatched_run(
            "Autopilot 运行在派发后被取消",
            &workflow.run.id,
            workflow.lease.lease_epoch,
            &idempotency_key,
            "AUTOPILOT_CANCELLED",
        ));
    }
    if workflow.run.status != agentterm_core::automation::WorkflowRunStatus::Running {
        return Err(format!(
            "Autopilot 派发后运行未进入 RUNNING（状态={}，暂停原因={}，run={}，idempotencyKey={idempotency_key}）",
            workflow.run.status.as_str(),
            workflow.run.pause_reason.as_deref().unwrap_or("无"),
            workflow.run.id,
        ));
    }
    Ok((
        0,
        format!(
            "Autopilot 已派发 workflow.dispatch，run={}，idempotencyKey={idempotency_key}",
            workflow.run.id
        ),
    ))
}

pub(crate) fn process_error_text(error: ProcessError, timeout_minutes: u64) -> String {
    match error {
        ProcessError::Start => "无法安全启动任务 CLI".into(),
        ProcessError::Input => "无法向任务 CLI 写入输入".into(),
        ProcessError::Timeout => {
            format!("任务超时（{timeout_minutes} 分钟），已停止整个进程树")
        }
        ProcessError::OutputLimit => "任务输出超过限制".into(),
        ProcessError::OutputRead => "无法读取任务输出".into(),
        ProcessError::NonZero => "任务 CLI 返回失败状态".into(),
        ProcessError::Descendants => "任务退出后仍有子进程，已停止整个进程树".into(),
        ProcessError::StopUnconfirmed => "无法确认任务进程树已经停止".into(),
        ProcessError::StopRequested => "任务已被停止".into(),
        ProcessError::StopRequestUnconfirmed => "无法确认任务进程树已经停止".into(),
        ProcessError::StopRequestUnrecorded => "任务停止状态未能记录".into(),
        ProcessError::StartIdentityUnrecorded => "任务启动身份无法记录".into(),
    }
}

pub(crate) fn resolve_tool(tool_id: &str) -> Result<PathBuf, String> {
    let binaries = match tool_id {
        "claude" => &["claude"][..],
        "codex" => &["codex"][..],
        "agy" => &["agy"][..],
        _ => return Err("不支持的工具".into()),
    };
    match resolve_binary(binaries, &candidate_search_dirs()) {
        crate::tools::ResolveResult::Found(path) => Ok(path),
        crate::tools::ResolveResult::NotExecutable(path) => {
            Err(format!("工具没有执行权限：{}", path.display()))
        }
        crate::tools::ResolveResult::Missing => Err("未安装所选工具".into()),
    }
}

pub(crate) fn command_for_tool(
    binary: &Path,
    tool_id: &str,
    model: Option<&str>,
) -> Result<(PathBuf, Vec<String>), String> {
    let mut args = Vec::new();
    #[cfg(windows)]
    if !binary
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return Err("Windows 定时任务只允许直接启动 .exe CLI".into());
    }
    let program = binary.to_path_buf();
    match tool_id {
        "claude" => {
            args.push("--print".into());
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
        }
        "codex" => {
            args.push("exec".into());
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
        }
        "agy" => {
            args.push("--print".into());
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
        }
        _ => return Err("不支持的工具".into()),
    }
    Ok((program, args))
}

pub(crate) fn trim_output(value: &str) -> String {
    let text = value.trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= OUTPUT_LIMIT {
        return text.to_string();
    }
    chars[chars.len() - OUTPUT_LIMIT..].iter().collect()
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}
