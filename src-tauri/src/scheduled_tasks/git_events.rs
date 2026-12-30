//! Project-scoped Git HEAD observations for approved Autopilot rules.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use crate::task_process::{self, ProcessSpec};
use crate::tools::{ResolveResult, candidate_search_dirs, resolve_binary};

use super::{
    ProjectStore, ScheduleSpec, ScheduledRun, ScheduledTask, Scheduler, autopilot_idempotency_key,
    is_autopilot_task, load_if_configured, notify_changed, now_ms, persist,
};

pub(super) const GIT_HEAD_EVENT: &str = "head-changed";

pub(crate) fn is_head_rule(task: &ScheduledTask) -> bool {
    is_autopilot_task(task)
        && matches!(task.schedule.as_ref(), Some(ScheduleSpec::GitEvent { event }) if event == GIT_HEAD_EVENT)
}

pub(super) fn valid_head(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn git_read(root: &Path, args: &[&str]) -> Result<String, String> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    let ResolveResult::Found(binary) = resolve_binary(&[name], &candidate_search_dirs()) else {
        return Err("未找到 Git 可执行文件".into());
    };
    let output = task_process::run(
        ProcessSpec {
            binary,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: root.to_path_buf(),
            input: Vec::new(),
        },
        Duration::from_secs(3),
    )
    .map_err(|_| "无法读取项目 Git HEAD".to_string())?;
    String::from_utf8(output)
        .map(|text| text.trim().to_owned())
        .map_err(|_| "项目 Git 输出无效".into())
}

pub(crate) fn registered_head(
    task: &ScheduledTask,
    projects: Option<&ProjectStore>,
) -> Result<String, String> {
    let projects = projects.ok_or("项目登记尚未就绪")?;
    projects.with_registered_project(&task.project_path, |root, _| {
        let top = git_read(&root, &["rev-parse", "--show-toplevel"])?;
        if Path::new(&top).canonicalize().ok().as_ref() != Some(&root) {
            return Err("Git 事件规则要求登记仓库根目录".into());
        }
        let head = git_read(&root, &["rev-parse", "--verify", "HEAD^{commit}"])?;
        if !valid_head(&head) {
            return Err("项目 Git HEAD 无效".into());
        }
        Ok(head.to_ascii_lowercase())
    })
}

pub(super) fn event_intent(task: &ScheduledTask, slot: u64) -> ScheduledRun {
    ScheduledRun {
        started_at_ms: slot,
        finished_at_ms: slot,
        status: "待核实".into(),
        exit_code: None,
        output: format!(
            "Git HEAD {} · 已记录派发意图，请核对工作流状态。idempotencyKey={}",
            task.git_head.as_deref().unwrap_or_default(),
            autopilot_idempotency_key(&task.id, slot)
        ),
        playbook: None,
    }
}

pub(super) fn lookup_event_run(key: &str) -> Result<Option<String>, String> {
    let response = crate::daemon_client::rpc_with_start(
        agentterm_core::protocol::BOT_COMMS_LIST,
        serde_json::json!({"issueId": key, "limit": 1, "runLimit": 2}),
    )?;
    let snapshot: agentterm_core::automation::BotCommsSnapshot =
        serde_json::from_value(response.get("value").cloned().ok_or("运行回执缺失")?)
            .map_err(|_| "运行回执无效".to_string())?;
    match snapshot.runs.as_slice() {
        [] if !snapshot.runs_truncated => Ok(None),
        [run] if !snapshot.runs_truncated && run.issue_id == key => Ok(Some(run.id.clone())),
        _ => Err("运行回执无法唯一核实".into()),
    }
}

impl Scheduler {
    /// Resolve a saved uncertain dispatch by its original issue identity. No
    /// dispatch request is sent here, even if the daemon has no matching run.
    pub(super) fn reconcile_event_intents(
        &self,
        lookup: impl Fn(&str) -> Result<Option<String>, String>,
    ) -> Result<(), String> {
        let pending = {
            let mut inner = self.lock()?;
            load_if_configured(&mut inner)?;
            if inner.running {
                return Ok(());
            }
            inner
                .tasks
                .iter()
                .filter(|task| is_head_rule(task))
                .filter_map(|task| {
                    task.runs
                        .iter()
                        .find(|run| run.status == "待核实")
                        .map(|run| (task.id.clone(), run.clone()))
                })
                .collect::<Vec<_>>()
        };
        for (id, intent) in pending {
            let key = autopilot_idempotency_key(&id, intent.started_at_ms);
            let Ok(found) = lookup(&key) else {
                continue;
            };
            let mut inner = self.lock()?;
            load_if_configured(&mut inner)?;
            if inner.running {
                return Ok(());
            }
            let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id) else {
                continue;
            };
            let Some(run) = task.runs.iter_mut().find(|run| **run == intent) else {
                continue;
            };
            run.finished_at_ms = now_ms();
            match found {
                Some(run_id) => {
                    run.status = "已核实派发".into();
                    run.output.push_str(&format!(" · run={run_id}"));
                }
                None => {
                    // The authoritative ledger has no run for this consumed
                    // event. Require a fresh enable before processing new events.
                    run.status = "未找到运行".into();
                    task.enabled = false;
                    task.git_head = None;
                    task.next_run_at_ms = u64::MAX;
                }
            }
            persist(&inner)?;
            let notify = inner.notifier.clone();
            drop(inner);
            notify_changed(notify);
        }
        Ok(())
    }

    /// Observe each registered project once per tick without holding the scheduler
    /// lock. Recheck the entire saved rule before accepting an observation.
    pub(super) fn poll_git_events(
        &self,
        observe: impl Fn(&ScheduledTask) -> Result<String, String>,
    ) -> Result<(), String> {
        let candidates = {
            let mut inner = self.lock()?;
            load_if_configured(&mut inner)?;
            if inner.running {
                return Ok(());
            }
            inner
                .tasks
                .iter()
                .filter(|task| {
                    is_head_rule(task)
                        && task.enabled
                        && !task.approval_pending
                        && task.next_run_at_ms == u64::MAX
                        && !task.runs.iter().any(|run| run.status == "待核实")
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if candidates.is_empty() {
            return Ok(());
        }
        let mut observations = HashMap::new();
        for task in &candidates {
            observations
                .entry(task.project_path.clone())
                .or_insert_with(|| observe(task));
        }
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        if inner.running {
            return Ok(());
        }
        let now = now_ms();
        let mut changed = false;
        for candidate in candidates {
            let Some(task) = inner.tasks.iter_mut().find(|task| **task == candidate) else {
                continue;
            };
            let observation = &observations[&task.project_path];
            let error = observation.as_ref().err().cloned();
            if task.git_event_error != error {
                task.git_event_error = error;
                changed = true;
            }
            let Ok(head) = observation else {
                continue;
            };
            if !valid_head(head) || task.git_head.as_ref() == Some(head) {
                continue;
            }
            if task.git_head.is_some() {
                let slot = now.max(task.last_event_at_ms.unwrap_or_default().saturating_add(1));
                task.last_event_at_ms = Some(slot);
                task.next_run_at_ms = now;
            }
            task.git_head = Some(head.clone());
            changed = true;
        }
        if changed {
            persist(&inner)?;
            let notify = inner.notifier.clone();
            drop(inner);
            notify_changed(notify);
        }
        Ok(())
    }
}
