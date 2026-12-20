use serde::{Deserialize, Serialize};
use tauri::State;

use crate::projects::ProjectStore;
use crate::scheduled_tasks::{
    AutopilotPayload, ScheduleSpec, ScheduledRun, ScheduledTask, ScheduledTaskDraft, Scheduler,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutopilotRuleDraft {
    pub name: String,
    pub project_id: String,
    pub schedule: ScheduleSpec,
    pub prompt: String,
    pub max_loops: u32,
    pub max_wall_secs: u64,
    pub concurrency_limit: usize,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutopilotRule {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub schedule: ScheduleSpec,
    pub prompt: String,
    pub max_loops: u32,
    pub max_wall_secs: u64,
    pub concurrency_limit: usize,
    pub enabled: bool,
    pub next_run_at_ms: u64,
    pub last_run: Option<ScheduledRun>,
    pub last_idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutopilotDryRun {
    pub accepted: bool,
    pub idempotency_key: String,
    pub summary: String,
}

fn payload(task: &ScheduledTask) -> Result<AutopilotPayload, String> {
    if task.tool_id != "autopilot" {
        return Err("不是 Autopilot 规则".into());
    }
    serde_json::from_str(&task.prompt).map_err(|error| format!("Autopilot 规则无效：{error}"))
}

fn to_rule(task: ScheduledTask) -> Result<AutopilotRule, String> {
    let data = payload(&task)?;
    let schedule = task.schedule.clone().ok_or("Autopilot 规则缺少 schedule")?;
    let last_run = task.runs.first().cloned();
    let last_idempotency_key = last_run.as_ref().and_then(|run| {
        run.output
            .split("idempotencyKey=")
            .nth(1)
            .map(str::to_owned)
    });
    Ok(AutopilotRule {
        id: task.id,
        name: task.name,
        project_id: data.project_id,
        schedule,
        prompt: data.prompt,
        max_loops: data.max_loops,
        max_wall_secs: data.max_wall_secs,
        concurrency_limit: data.concurrency_limit,
        enabled: task.enabled,
        next_run_at_ms: task.next_run_at_ms,
        last_run,
        last_idempotency_key,
    })
}

fn make_draft(draft: AutopilotRuleDraft) -> Result<ScheduledTaskDraft, String> {
    if draft.concurrency_limit != 1 {
        return Err("当前单写者调度器只允许并发上限为 1".into());
    }
    if !(1..=8).contains(&draft.max_loops) {
        return Err("max_loops 需在 1 到 8 之间".into());
    }
    if !(60..=10_800).contains(&draft.max_wall_secs) {
        return Err("max_wall_secs 需在 60 到 10800 之间".into());
    }
    let payload = AutopilotPayload {
        project_id: draft.project_id.clone(),
        prompt: draft.prompt,
        max_loops: draft.max_loops,
        max_wall_secs: draft.max_wall_secs,
        concurrency_limit: draft.concurrency_limit,
    };
    Ok(ScheduledTaskDraft {
        name: draft.name,
        project_path: draft.project_id,
        tool_id: "autopilot".into(),
        model: None,
        prompt: serde_json::to_string(&payload).map_err(|error| error.to_string())?,
        schedule: draft.schedule,
        timeout_minutes: (payload.max_wall_secs / 60).clamp(1, 180),
        enabled: draft.enabled,
        approval_pending: false,
        source_session_id: None,
    })
}

#[tauri::command(async)]
pub fn autopilot_list(state: State<'_, Scheduler>) -> Result<Vec<AutopilotRule>, String> {
    state
        .list()?
        .into_iter()
        .filter(|task| task.tool_id == "autopilot")
        .map(to_rule)
        .collect()
}

#[tauri::command(async)]
pub fn autopilot_create(
    projects: State<'_, ProjectStore>,
    state: State<'_, Scheduler>,
    draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    projects.with_registered_project(&draft.project_id, |_, _| Ok(()))?;
    to_rule(state.save(make_draft(draft)?)?)
}

#[tauri::command(async)]
pub fn autopilot_update(
    projects: State<'_, ProjectStore>,
    state: State<'_, Scheduler>,
    id: String,
    draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    projects.with_registered_project(&draft.project_id, |_, _| Ok(()))?;
    to_rule(state.update(&id, make_draft(draft)?)?)
}

#[tauri::command(async)]
pub fn autopilot_set_enabled(
    state: State<'_, Scheduler>,
    id: String,
    enabled: bool,
) -> Result<AutopilotRule, String> {
    to_rule(state.set_enabled(&id, enabled)?)
}

#[tauri::command(async)]
pub fn autopilot_dry_run(
    state: State<'_, Scheduler>,
    id: String,
) -> Result<AutopilotDryRun, String> {
    let task = state
        .list()?
        .into_iter()
        .find(|task| task.id == id)
        .ok_or("Autopilot 规则不存在")?;
    let data = payload(&task)?;
    Ok(AutopilotDryRun {
        accepted: true,
        idempotency_key: format!("dry-run:{}:{}", id, task.next_run_at_ms),
        summary: format!(
            "将以 max_loops={}、max_wall_secs={} 通过 workflow.dispatch 进入现有 review_loop，所有高危动作仍需 Inbox 人工审批。",
            data.max_loops, data.max_wall_secs
        ),
    })
}
