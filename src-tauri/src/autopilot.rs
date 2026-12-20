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

fn find_rule(state: &Scheduler, id: &str) -> Result<ScheduledTask, String> {
    state
        .list()?
        .into_iter()
        .find(|task| task.id == id && task.tool_id == "autopilot")
        .ok_or_else(|| "Autopilot 规则不存在".to_string())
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
    find_rule(&state, &id)?;
    projects.with_registered_project(&draft.project_id, |_, _| Ok(()))?;
    to_rule(state.update(&id, make_draft(draft)?)?)
}

#[tauri::command(async)]
pub fn autopilot_set_enabled(
    state: State<'_, Scheduler>,
    id: String,
    enabled: bool,
) -> Result<AutopilotRule, String> {
    find_rule(&state, &id)?;
    to_rule(state.set_enabled(&id, enabled)?)
}

#[tauri::command(async)]
pub fn autopilot_dry_run(
    state: State<'_, Scheduler>,
    id: String,
) -> Result<AutopilotDryRun, String> {
    let task = find_rule(&state, &id)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduled_tasks::run_autopilot;
    use std::sync::atomic::AtomicBool;

    fn rule_draft() -> AutopilotRuleDraft {
        AutopilotRuleDraft {
            name: "每日检查".into(),
            project_id: "project-1".into(),
            schedule: ScheduleSpec::Interval { minutes: 30 },
            prompt: "检查并整理失败的测试".into(),
            max_loops: 3,
            max_wall_secs: 1800,
            concurrency_limit: 1,
            enabled: false,
        }
    }

    fn scheduled_task(tool_id: &str, prompt: &str) -> ScheduledTask {
        ScheduledTask {
            id: "task-1".into(),
            name: "每日检查".into(),
            project_path: "project-1".into(),
            tool_id: tool_id.into(),
            model: None,
            prompt: prompt.into(),
            interval_minutes: 30,
            schedule: Some(ScheduleSpec::Interval { minutes: 30 }),
            timeout_minutes: 30,
            enabled: false,
            approval_pending: false,
            next_run_at_ms: 1_700_000_000_000,
            runs: vec![],
            source_session_id: None,
        }
    }

    #[test]
    fn rule_draft_is_single_writer_and_bounded() {
        let mut draft = rule_draft();
        draft.concurrency_limit = 2;
        assert!(make_draft(draft).unwrap_err().contains("并发上限为 1"));

        for max_loops in [0, 9] {
            let mut draft = rule_draft();
            draft.max_loops = max_loops;
            assert!(make_draft(draft).unwrap_err().contains("max_loops"));
        }
        for max_wall_secs in [59, 10_801] {
            let mut draft = rule_draft();
            draft.max_wall_secs = max_wall_secs;
            assert!(make_draft(draft).unwrap_err().contains("max_wall_secs"));
        }
    }

    #[test]
    fn rule_draft_persists_payload_budget_and_schedule() {
        let draft = make_draft(rule_draft()).unwrap();
        assert_eq!(draft.tool_id, "autopilot");
        assert_eq!(draft.project_path, "project-1");
        assert_eq!(draft.timeout_minutes, 30);
        assert!(!draft.enabled);
        assert_eq!(draft.schedule, ScheduleSpec::Interval { minutes: 30 });
        let payload: AutopilotPayload = serde_json::from_str(&draft.prompt).unwrap();
        assert_eq!(payload.project_id, "project-1");
        assert_eq!(payload.prompt, "检查并整理失败的测试");
        assert_eq!(payload.max_loops, 3);
        assert_eq!(payload.max_wall_secs, 1800);
        assert_eq!(payload.concurrency_limit, 1);
    }

    #[test]
    fn rule_view_exposes_last_run_status_and_idempotency_key() {
        let prompt = make_draft(rule_draft()).unwrap().prompt;
        let mut task = scheduled_task("autopilot", &prompt);
        task.runs.push(ScheduledRun {
            started_at_ms: 100,
            finished_at_ms: 200,
            status: "success".into(),
            exit_code: Some(0),
            output:
                "Autopilot 已派发 workflow.dispatch，idempotencyKey=autopilot:task-1:1700000000000"
                    .into(),
        });
        let rule = to_rule(task).unwrap();
        assert_eq!(rule.id, "task-1");
        assert_eq!(rule.last_run.as_ref().unwrap().status, "success");
        assert_eq!(
            rule.last_idempotency_key.as_deref(),
            Some("autopilot:task-1:1700000000000")
        );
        assert_eq!(rule.max_loops, 3);
        assert_eq!(rule.next_run_at_ms, 1_700_000_000_000);
    }

    #[test]
    fn rule_view_rejects_tasks_from_other_tools() {
        let error = to_rule(scheduled_task("claude", "{}")).unwrap_err();
        assert!(error.contains("不是 Autopilot 规则"), "{error}");
    }

    #[test]
    fn autopilot_run_rejects_invalid_payload_or_non_single_writer_before_dispatch() {
        let cancel = AtomicBool::new(false);
        let invalid = scheduled_task("autopilot", "{not-json}");
        assert!(
            run_autopilot(&invalid, &cancel)
                .unwrap_err()
                .contains("Autopilot 规则内容无效")
        );

        let payload = AutopilotPayload {
            project_id: "project-1".into(),
            prompt: "检查".into(),
            max_loops: 3,
            max_wall_secs: 1800,
            concurrency_limit: 2,
        };
        let parallel = scheduled_task("autopilot", &serde_json::to_string(&payload).unwrap());
        assert!(
            run_autopilot(&parallel, &cancel)
                .unwrap_err()
                .contains("并发上限为 1")
        );

        let valid = scheduled_task("autopilot", &make_draft(rule_draft()).unwrap().prompt);
        let cancelled = AtomicBool::new(true);
        assert!(
            run_autopilot(&valid, &cancelled)
                .unwrap_err()
                .contains("已取消")
        );
    }
}
