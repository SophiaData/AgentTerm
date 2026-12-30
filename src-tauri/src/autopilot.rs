use serde::{Deserialize, Serialize};
use tauri::State;

use crate::projects::ProjectStore;
use crate::scheduled_tasks::{
    AutopilotPayload, ScheduleSpec, ScheduledRun, ScheduledTask, ScheduledTaskDraft, Scheduler,
    select_autopilot_target_for,
};

pub(crate) const AUTOPILOT_MAX_LOOPS_LIMIT: u32 = 8;
pub(crate) const AUTOPILOT_MAX_WALL_SECS_MIN: u64 = 60;
pub(crate) const AUTOPILOT_MAX_WALL_SECS_LIMIT: u64 = 10_800;
/// The per-run turn budget the scheduler always dispatches with.
pub(crate) const AUTOPILOT_MAX_TURNS: u32 = 8;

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
    /// Optional explicit Board task binding; omitted or null means the legacy
    /// "unique dispatchable candidate" selection.
    #[serde(default)]
    pub task_id: Option<String>,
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
    pub git_head: Option<String>,
    pub git_event_error: Option<String>,
    pub last_idempotency_key: Option<String>,
    /// The Board task this rule is bound to, when the stored payload has one.
    pub task_id: Option<String>,
    /// The run id parsed from the last run output (`run=...`), when present.
    pub last_run_id: Option<String>,
    /// Present only when the stored rule cannot be parsed. The entry stays
    /// visible so it can be edited and repaired instead of breaking the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutopilotDryRun {
    pub accepted: bool,
    pub idempotency_key: String,
    pub summary: String,
}

/// Budgets and single-writer concurrency are re-checked wherever a rule is
/// accepted or executed, not only in the panel form.
pub(crate) fn validate_rule_budget(
    max_loops: u32,
    max_wall_secs: u64,
    concurrency_limit: usize,
) -> Result<(), String> {
    if concurrency_limit != 1 {
        return Err("当前单写者调度器只允许并发上限为 1".into());
    }
    if !(1..=AUTOPILOT_MAX_LOOPS_LIMIT).contains(&max_loops) {
        return Err(format!(
            "max_loops 需在 1 到 {AUTOPILOT_MAX_LOOPS_LIMIT} 之间"
        ));
    }
    if !(AUTOPILOT_MAX_WALL_SECS_MIN..=AUTOPILOT_MAX_WALL_SECS_LIMIT).contains(&max_wall_secs) {
        return Err(format!(
            "max_wall_secs 需在 {AUTOPILOT_MAX_WALL_SECS_MIN} 到 {AUTOPILOT_MAX_WALL_SECS_LIMIT} 之间"
        ));
    }
    Ok(())
}

fn payload(task: &ScheduledTask) -> Result<AutopilotPayload, String> {
    if task.tool_id != crate::scheduled_tasks::AUTOPILOT_TOOL_ID {
        return Err("不是 Autopilot 规则".into());
    }
    serde_json::from_str(&task.prompt).map_err(|error| format!("Autopilot 规则无效：{error}"))
}

/// Reads the idempotency key the scheduler appends to a dispatched run's
/// output. Takes the last marker and only the legal key characters that follow
/// it (`autopilot:{ruleId}:{triggerMs}`), so error messages that wrap the key in
/// Chinese brackets or punctuation never leak into `lastIdempotencyKey`.
pub(crate) fn idempotency_key_from_output(output: &str) -> Option<String> {
    const MARKER: &str = "idempotencyKey=";
    let start = output.rfind(MARKER)? + MARKER.len();
    let token: String = output[start..]
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_' | '.' | '-'))
        .collect();
    let token = token.trim_end_matches(':');
    (!token.is_empty()).then(|| token.to_owned())
}

/// Reads the run id the scheduler appends to a dispatched run's output
/// (`run={id}`). Scans right-to-left for a `run=` marker at a word boundary
/// (start of output or a preceding byte that is not an ASCII letter, digit or
/// `_`), so `dry_run=true`, `rerun=1` or `overrun=2` cannot be mistaken for
/// a run id; an empty token is skipped and the scan continues leftwards.
pub(crate) fn run_id_from_output(output: &str) -> Option<String> {
    const MARKER: &str = "run=";
    let mut search_end = output.len();
    while let Some(index) = output[..search_end].rfind(MARKER) {
        search_end = index;
        if index > 0 {
            let previous = output.as_bytes()[index - 1];
            if previous.is_ascii_alphanumeric() || previous == b'_' {
                continue;
            }
        }
        let start = index + MARKER.len();
        let token: String = output[start..]
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
            .collect();
        let token = token.trim_end_matches(['.', '-']);
        if !token.is_empty() {
            return Some(token.to_owned());
        }
    }
    None
}

fn to_rule(task: ScheduledTask) -> Result<AutopilotRule, String> {
    let data = payload(&task)?;
    let schedule = task.schedule.clone().ok_or("Autopilot 规则缺少 schedule")?;
    let last_run = task.runs.first().cloned();
    let last_idempotency_key = last_run
        .as_ref()
        .and_then(|run| idempotency_key_from_output(&run.output));
    let last_run_id = last_run
        .as_ref()
        .and_then(|run| run_id_from_output(&run.output));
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
        git_head: task.git_head,
        git_event_error: task.git_event_error,
        last_run,
        last_idempotency_key,
        task_id: data
            .task_id
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        last_run_id,
        error: None,
    })
}

/// Placeholder view for one unreadable rule; other rules still list normally.
fn corrupt_rule(task: ScheduledTask, error: String) -> AutopilotRule {
    let schedule = task.schedule.clone().unwrap_or(ScheduleSpec::Interval {
        minutes: task.interval_minutes.max(1),
    });
    let last_run = task.runs.first().cloned();
    let last_idempotency_key = last_run
        .as_ref()
        .and_then(|run| idempotency_key_from_output(&run.output));
    let last_run_id = last_run
        .as_ref()
        .and_then(|run| run_id_from_output(&run.output));
    AutopilotRule {
        id: task.id,
        name: task.name,
        project_id: task.project_path,
        schedule,
        prompt: String::new(),
        max_loops: agentterm_core::automation::DEFAULT_MAX_LOOPS,
        max_wall_secs: agentterm_core::automation::DEFAULT_MAX_WALL_SECS,
        concurrency_limit: 1,
        enabled: task.enabled,
        next_run_at_ms: task.next_run_at_ms,
        git_head: task.git_head,
        git_event_error: task.git_event_error,
        last_run,
        last_idempotency_key,
        task_id: None,
        last_run_id,
        error: Some(error),
    }
}

fn make_draft(draft: AutopilotRuleDraft) -> Result<ScheduledTaskDraft, String> {
    validate_rule_budget(
        draft.max_loops,
        draft.max_wall_secs,
        draft.concurrency_limit,
    )?;
    let task_id = draft
        .task_id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty());
    if matches!(&draft.schedule, ScheduleSpec::GitEvent { .. }) && task_id.is_none() {
        return Err("Git 事件规则必须绑定具体看板任务".into());
    }
    let payload = AutopilotPayload {
        project_id: draft.project_id.clone(),
        prompt: draft.prompt,
        max_loops: draft.max_loops,
        max_wall_secs: draft.max_wall_secs,
        concurrency_limit: draft.concurrency_limit,
        task_id,
    };
    Ok(ScheduledTaskDraft {
        name: draft.name,
        project_path: draft.project_id,
        tool_id: crate::scheduled_tasks::AUTOPILOT_TOOL_ID.into(),
        model: None,
        prompt: serde_json::to_string(&payload).map_err(|error| error.to_string())?,
        playbook: None,
        schedule: draft.schedule,
        timeout_minutes: (payload.max_wall_secs / 60).clamp(1, 180),
        enabled: draft.enabled,
        approval_pending: false,
        source_session_id: None,
    })
}

/// Existence + tool scope only. The stored payload may be corrupt; editing the
/// rule is how an operator repairs it, so update must not depend on it.
fn find_rule(state: &Scheduler, id: &str) -> Result<ScheduledTask, String> {
    state
        .list()?
        .into_iter()
        .find(|task| task.id == id && task.tool_id == crate::scheduled_tasks::AUTOPILOT_TOOL_ID)
        .ok_or_else(|| "Autopilot 规则不存在".to_string())
}

fn list_rules(state: &Scheduler) -> Result<Vec<AutopilotRule>, String> {
    Ok(state
        .list()?
        .into_iter()
        .filter(|task| task.tool_id == crate::scheduled_tasks::AUTOPILOT_TOOL_ID)
        .map(|task| match to_rule(task.clone()) {
            Ok(rule) => rule,
            Err(error) => corrupt_rule(task, error),
        })
        .collect())
}

/// Canonical project id for both the stored payload and the task path, so the
/// board task's project id always matches what the scheduler saved.
fn registered_project_id(projects: &ProjectStore, raw: &str) -> Result<String, String> {
    projects.with_registered_project(raw, |_, text| Ok(text))
}

fn create_rule(
    projects: &ProjectStore,
    state: &Scheduler,
    mut draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    draft.project_id = registered_project_id(projects, &draft.project_id)?;
    if matches!(&draft.schedule, ScheduleSpec::GitEvent { .. }) {
        draft.enabled = false;
    }
    to_rule(state.save(make_draft(draft)?)?)
}

fn update_rule(
    projects: &ProjectStore,
    state: &Scheduler,
    id: &str,
    mut draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    let existing = find_rule(state, id)?;
    draft.project_id = registered_project_id(projects, &draft.project_id)?;
    // Repairing an unreadable rule must never enable it as a side effect: the
    // operator verifies the rewritten rule, then enables it explicitly.
    if payload(&existing).is_err() {
        draft.enabled = false;
    }
    to_rule(state.update(id, make_draft(draft)?)?)
}

fn set_enabled_rule(state: &Scheduler, id: &str, enabled: bool) -> Result<AutopilotRule, String> {
    let task = find_rule(state, id)?;
    payload(&task).map_err(|error| format!("{error}；请先编辑并重新保存该规则"))?;
    to_rule(state.set_enabled(id, enabled)?)
}

fn rejected_dry_run(key: &str, reason: String) -> AutopilotDryRun {
    AutopilotDryRun {
        accepted: false,
        idempotency_key: key.to_owned(),
        summary: format!("只读预检未通过：{reason}"),
    }
}

/// Read-only preflight: validates the rule, its project registration and the
/// board/worktree match without dispatching or writing anything.
fn dry_run_with(
    projects: &ProjectStore,
    state: &Scheduler,
    id: &str,
    load_board: impl FnOnce() -> Result<agentterm_core::repository::BoardSnapshot, String>,
) -> Result<AutopilotDryRun, String> {
    let task = find_rule(state, id)?;
    let key = format!("dry-run:{id}:{}", task.next_run_at_ms);
    let data = match payload(&task) {
        Ok(data) => data,
        Err(error) => return Ok(rejected_dry_run(&key, error)),
    };
    if let Err(error) =
        validate_rule_budget(data.max_loops, data.max_wall_secs, data.concurrency_limit)
    {
        return Ok(rejected_dry_run(&key, error));
    }
    let project_id = match registered_project_id(projects, &data.project_id) {
        Ok(project_id) => project_id,
        Err(error) => return Ok(rejected_dry_run(&key, format!("项目未登记：{error}"))),
    };
    if crate::scheduled_tasks::is_head_rule(&task)
        && (data.task_id.as_deref().is_none_or(str::is_empty)
            || crate::scheduled_tasks::registered_head(&task, Some(projects)).is_err())
    {
        return Ok(rejected_dry_run(
            &key,
            "Git 事件要求具体任务和有效的仓库 HEAD".into(),
        ));
    }
    let board = match load_board() {
        Ok(board) => board,
        Err(error) => {
            return Ok(rejected_dry_run(
                &key,
                format!("无法读取 Board 快照：{error}"),
            ));
        }
    };
    let target = match select_autopilot_target_for(&board, &project_id, data.task_id.as_deref()) {
        Ok(target) => target,
        Err(error) => return Ok(rejected_dry_run(&key, error)),
    };
    Ok(AutopilotDryRun {
        accepted: true,
        idempotency_key: key,
        summary: format!(
            "只读预检通过：将通过 workflow.dispatch 把任务 {} 的 Worktree {} 交给现有 review_loop，max_loops={}、max_turns={}、max_wall_secs={}；所有高危动作仍需 Inbox 人工审批。",
            target.task_id,
            target.worktree_id,
            data.max_loops,
            AUTOPILOT_MAX_TURNS,
            data.max_wall_secs
        ),
    })
}

#[tauri::command(async)]
pub fn autopilot_list(state: State<'_, Scheduler>) -> Result<Vec<AutopilotRule>, String> {
    list_rules(&state)
}

#[tauri::command(async)]
pub fn autopilot_create(
    projects: State<'_, ProjectStore>,
    state: State<'_, Scheduler>,
    draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    create_rule(&projects, &state, draft)
}

#[tauri::command(async)]
pub fn autopilot_update(
    projects: State<'_, ProjectStore>,
    state: State<'_, Scheduler>,
    id: String,
    draft: AutopilotRuleDraft,
) -> Result<AutopilotRule, String> {
    update_rule(&projects, &state, &id, draft)
}

#[tauri::command(async)]
pub fn autopilot_set_enabled(
    state: State<'_, Scheduler>,
    id: String,
    enabled: bool,
) -> Result<AutopilotRule, String> {
    set_enabled_rule(&state, &id, enabled)
}

#[tauri::command(async)]
pub fn autopilot_dry_run(
    projects: State<'_, ProjectStore>,
    state: State<'_, Scheduler>,
    id: String,
) -> Result<AutopilotDryRun, String> {
    dry_run_with(
        &projects,
        &state,
        &id,
        crate::scheduled_tasks::board_snapshot,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduled_tasks::run_autopilot;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
            task_id: None,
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
            playbook: None,
            interval_minutes: 30,
            schedule: Some(ScheduleSpec::Interval { minutes: 30 }),
            timeout_minutes: 30,
            enabled: false,
            approval_pending: false,
            next_run_at_ms: 1_700_000_000_000,
            runs: vec![],
            source_session_id: None,
            git_head: None,
            last_event_at_ms: None,
            git_event_error: None,
        }
    }

    #[test]
    fn rule_draft_is_single_writer_and_bounded() {
        for concurrency_limit in [0, 2] {
            let mut draft = rule_draft();
            draft.concurrency_limit = concurrency_limit;
            assert!(make_draft(draft).unwrap_err().contains("并发上限为 1"));
        }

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
            playbook: None,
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
            run_autopilot(&invalid, &cancel, 1_700_000_000_000, None)
                .unwrap_err()
                .contains("Autopilot 规则内容无效")
        );

        let payload = AutopilotPayload {
            project_id: "project-1".into(),
            prompt: "检查".into(),
            max_loops: 3,
            max_wall_secs: 1800,
            concurrency_limit: 2,
            task_id: None,
        };
        let parallel = scheduled_task("autopilot", &serde_json::to_string(&payload).unwrap());
        assert!(
            run_autopilot(&parallel, &cancel, 1_700_000_000_000, None)
                .unwrap_err()
                .contains("并发上限为 1")
        );

        let valid = scheduled_task("autopilot", &make_draft(rule_draft()).unwrap().prompt);
        let cancelled = AtomicBool::new(true);
        assert!(
            run_autopilot(&valid, &cancelled, 1_700_000_000_000, None)
                .unwrap_err()
                .contains("已取消")
        );
    }

    static TEST_TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "agentterm-autopilot-{label}-{}-{nanos}-{seq}",
                std::process::id()
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_project(label: &str) -> (TempDir, ProjectStore, crate::projects::Project) {
        let dir = TempDir::new(label);
        let projects = ProjectStore::default();
        let project = projects.add(&dir.0.to_string_lossy()).unwrap();
        (dir, projects, project)
    }

    fn board_with(
        project_id: &str,
        task_status: &str,
        worktree_path: &std::path::Path,
        archived: bool,
    ) -> agentterm_core::repository::BoardSnapshot {
        serde_json::from_value(serde_json::json!({
            "schemaVersion": 1,
            "tasks": [{
                "id": "task-1",
                "projectId": project_id,
                "title": "自动任务",
                "status": task_status,
                "maxReviewRounds": 3,
                "reviewRound": 0,
                "humanApproved": false,
                "activeAttemptId": null,
                "writerLeaseId": null,
                "createdAt": 1,
                "updatedAt": 1
            }],
            "worktrees": [{
                "id": "worktree-1",
                "taskId": "task-1",
                "path": worktree_path.display().to_string(),
                "branch": "branch",
                "writerLeaseId": null,
                "archived": archived
            }],
            "attempts": [],
            "taskEvents": [],
            "reviewComments": []
        }))
        .unwrap()
    }

    #[test]
    fn rule_commands_require_registered_projects_and_store_canonical_ids() {
        let (_dir, projects, project) = temp_project("registered");
        let scheduler = Scheduler::default();
        let raw_with_separator = format!("{}{}", project.path, std::path::MAIN_SEPARATOR);
        let mut draft = rule_draft();
        draft.project_id = raw_with_separator;
        let rule = create_rule(&projects, &scheduler, draft).unwrap();
        assert_eq!(rule.project_id, project.id);
        assert_eq!(rule.error, None);
        let stored = scheduler.list().unwrap().remove(0);
        assert_eq!(stored.project_path, project.id);
        let payload: AutopilotPayload = serde_json::from_str(&stored.prompt).unwrap();
        assert_eq!(payload.project_id, project.id);
        assert_eq!(rule.max_loops, 3);

        // An existing directory that is not registered is refused before saving.
        let other = TempDir::new("unregistered");
        let before = scheduler.list().unwrap().len();
        let mut unregistered = rule_draft();
        unregistered.project_id = other.0.display().to_string();
        let error = create_rule(&projects, &scheduler, unregistered).unwrap_err();
        assert!(error.contains("未登记"), "{error}");
        assert_eq!(scheduler.list().unwrap().len(), before);

        // Editing an enabled rule keeps the enabled flag the caller saves.
        let mut enabled = rule_draft();
        enabled.project_id = project.id.clone();
        enabled.enabled = true;
        enabled.name = "已启用规则".into();
        let updated = update_rule(&projects, &scheduler, &rule.id, enabled).unwrap();
        assert!(updated.enabled);
        assert_eq!(updated.name, "已启用规则");
    }

    #[test]
    fn corrupt_rules_are_isolated_and_can_be_repaired_by_update() {
        let (_dir, projects, project) = temp_project("corrupt");
        let scheduler = Scheduler::default();
        let mut draft = rule_draft();
        draft.project_id = project.id.clone();
        let healthy = create_rule(&projects, &scheduler, draft).unwrap();

        let mut broken = make_draft(AutopilotRuleDraft {
            project_id: project.id.clone(),
            ..rule_draft()
        })
        .unwrap();
        broken.name = "损坏规则".into();
        broken.prompt = "{not-json".into();
        let broken_task = scheduler.save(broken).unwrap();

        let listed = list_rules(&scheduler).unwrap();
        assert_eq!(listed.len(), 2);
        let corrupt = listed
            .iter()
            .find(|rule| rule.id == broken_task.id)
            .unwrap();
        assert!(
            corrupt
                .error
                .as_deref()
                .unwrap()
                .contains("Autopilot 规则无效")
        );
        assert_eq!(corrupt.name, "损坏规则");
        assert_eq!(corrupt.project_id, project.id);
        assert!(corrupt.prompt.is_empty());
        let healthy_view = listed.iter().find(|rule| rule.id == healthy.id).unwrap();
        assert_eq!(healthy_view.error, None);

        // Enabling a corrupt rule is refused with a repair hint.
        let error = set_enabled_rule(&scheduler, &broken_task.id, true).unwrap_err();
        assert!(error.contains("请先编辑并重新保存该规则"), "{error}");
        assert!(
            !scheduler
                .list()
                .unwrap()
                .iter()
                .find(|task| task.id == broken_task.id)
                .unwrap()
                .enabled
        );

        // Editing the same id with a valid draft repairs it.
        let mut repair = rule_draft();
        repair.project_id = project.id.clone();
        repair.name = "修复后的规则".into();
        let repaired = update_rule(&projects, &scheduler, &broken_task.id, repair).unwrap();
        assert_eq!(repaired.error, None);
        assert_eq!(repaired.name, "修复后的规则");
        assert_eq!(
            list_rules(&scheduler)
                .unwrap()
                .iter()
                .filter(|rule| rule.error.is_some())
                .count(),
            0
        );
    }

    #[test]
    fn repairing_a_corrupt_rule_never_enables_it_as_a_side_effect() {
        let (_dir, projects, project) = temp_project("corrupt-repair-enabled");
        let scheduler = Scheduler::default();
        let mut broken = make_draft(AutopilotRuleDraft {
            project_id: project.id.clone(),
            ..rule_draft()
        })
        .unwrap();
        broken.name = "曾启用但损坏".into();
        broken.prompt = "{not-json".into();
        broken.enabled = true;
        let broken_task = scheduler.save(broken).unwrap();
        let listed = list_rules(&scheduler).unwrap();
        let view = listed
            .iter()
            .find(|rule| rule.id == broken_task.id)
            .unwrap();
        assert!(view.error.is_some());
        assert!(view.enabled, "the stored enabled flag stays visible");

        let mut repair = rule_draft();
        repair.project_id = project.id.clone();
        repair.name = "修复后默认停用".into();
        repair.enabled = true;
        let repaired = update_rule(&projects, &scheduler, &broken_task.id, repair).unwrap();
        assert_eq!(repaired.error, None);
        assert!(
            !repaired.enabled,
            "a repair must not enable the rule implicitly"
        );
        let stored = scheduler
            .list()
            .unwrap()
            .into_iter()
            .find(|task| task.id == broken_task.id)
            .unwrap();
        assert!(!stored.enabled);

        let enabled = set_enabled_rule(&scheduler, &broken_task.id, true).unwrap();
        assert!(enabled.enabled);
        assert_eq!(enabled.error, None);
    }

    #[test]
    fn dry_run_performs_read_only_preflight_and_reports_real_budget() {
        let (root, projects, project) = temp_project("dry-run");
        let scheduler = Scheduler::default();
        let mut draft = rule_draft();
        draft.project_id = project.id.clone();
        let rule = create_rule(&projects, &scheduler, draft).unwrap();

        let accepted = dry_run_with(&projects, &scheduler, &rule.id, || {
            Ok(board_with(&project.id, "Todo", &root.0, false))
        })
        .unwrap();
        assert!(accepted.accepted, "{}", accepted.summary);
        assert!(
            accepted.summary.contains("max_turns=8"),
            "{}",
            accepted.summary
        );
        assert!(
            accepted.summary.contains("max_loops=3"),
            "{}",
            accepted.summary
        );
        assert!(
            accepted.summary.contains("max_wall_secs=1800"),
            "{}",
            accepted.summary
        );
        assert!(accepted.idempotency_key.starts_with("dry-run:"));

        let done = dry_run_with(&projects, &scheduler, &rule.id, || {
            Ok(board_with(&project.id, "Done", &root.0, false))
        })
        .unwrap();
        assert!(!done.accepted);
        assert!(done.summary.contains("没有未完成"), "{}", done.summary);

        let archived = dry_run_with(&projects, &scheduler, &rule.id, || {
            Ok(board_with(&project.id, "Todo", &root.0, true))
        })
        .unwrap();
        assert!(!archived.accepted);

        let snapshot_error =
            dry_run_with(
                &projects,
                &scheduler,
                &rule.id,
                || Err("daemon 离线".into()),
            )
            .unwrap();
        assert!(!snapshot_error.accepted);
        assert!(
            snapshot_error.summary.contains("daemon 离线"),
            "{}",
            snapshot_error.summary
        );

        // Dry-run is read-only: the stored rule and its run history are intact.
        let stored = scheduler.list().unwrap().remove(0);
        assert_eq!(stored.runs.len(), 0);
        assert_eq!(stored.enabled, rule.enabled);

        // Removing the project turns the preflight into a clear rejection
        // without asking the daemon for the board.
        projects.remove(&project.id).unwrap();
        let removed = dry_run_with(&projects, &scheduler, &rule.id, || {
            panic!("must not query the board when the project is unregistered")
        })
        .unwrap();
        assert!(!removed.accepted);
        assert!(
            removed.summary.contains("项目未登记"),
            "{}",
            removed.summary
        );
    }

    #[test]
    fn autopilot_execution_revalidates_budget_and_project_before_dispatch() {
        let cancel = AtomicBool::new(false);
        let mut payload = AutopilotPayload {
            project_id: "project-1".into(),
            prompt: "检查".into(),
            max_loops: 9,
            max_wall_secs: 1800,
            concurrency_limit: 1,
            task_id: None,
        };
        let too_many_loops = scheduled_task("autopilot", &serde_json::to_string(&payload).unwrap());
        let error = run_autopilot(&too_many_loops, &cancel, 1, None).unwrap_err();
        assert!(error.contains("max_loops"), "{error}");
        payload.max_loops = 3;
        payload.max_wall_secs = 10_801;
        let too_long = scheduled_task("autopilot", &serde_json::to_string(&payload).unwrap());
        let error = run_autopilot(&too_long, &cancel, 1, None).unwrap_err();
        assert!(error.contains("max_wall_secs"), "{error}");
        payload.max_wall_secs = 1800;
        let valid = scheduled_task("autopilot", &serde_json::to_string(&payload).unwrap());
        let error = run_autopilot(&valid, &cancel, 1, None).unwrap_err();
        assert!(error.contains("项目登记尚未就绪"), "{error}");

        // A project removed after the rule was saved is refused before dispatch.
        let (_dir, projects, project) = temp_project("removed");
        let mut draft = rule_draft();
        draft.project_id = project.id.clone();
        let saved = make_draft(draft).unwrap();
        let task = scheduled_task("autopilot", &saved.prompt);
        projects.remove(&project.id).unwrap();
        let error = run_autopilot(&task, &cancel, 1, Some(&projects)).unwrap_err();
        assert!(error.contains("未登记"), "{error}");
    }

    #[test]
    fn idempotency_key_parser_reads_the_last_marker_token() {
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot 已派发 workflow.dispatch，idempotencyKey=autopilot:task-1:1700000000000"
            )
            .as_deref(),
            Some("autopilot:task-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output(
                "line1\nnoise idempotencyKey=old\nfinal idempotencyKey=autopilot:t:2。"
            )
            .as_deref(),
            Some("autopilot:t:2")
        );
        assert_eq!(idempotency_key_from_output("idempotencyKey="), None);
        assert_eq!(idempotency_key_from_output("nothing"), None);
        assert_eq!(
            idempotency_key_from_output("idempotencyKey=autopilot:t:3 extra").as_deref(),
            Some("autopilot:t:3")
        );
        // Real failure strings wrap the key in full-width brackets and colons.
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot workflow.dispatch 失败：daemon offline（idempotencyKey=autopilot:rule-1:1700000000000）"
            )
            .as_deref(),
            Some("autopilot:rule-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot 派发响应解析失败：missing field `run`（idempotencyKey=autopilot:rule-1:1700000000000）"
            )
            .as_deref(),
            Some("autopilot:rule-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot workflow.dispatch 响应缺少 value（idempotencyKey=autopilot:rule-1:1700000000000）"
            )
            .as_deref(),
            Some("autopilot:rule-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot 派发后运行未进入 RUNNING（状态=PAUSED，暂停原因=CODER_START_FAILED，run=r1，idempotencyKey=autopilot:rule-1:1700000000000）"
            )
            .as_deref(),
            Some("autopilot:rule-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output(
                "Autopilot 运行在派发后被取消（已请求暂停该运行；run=r1，idempotencyKey=autopilot:rule-1:1700000000000）"
            )
            .as_deref(),
            Some("autopilot:rule-1:1700000000000")
        );
        assert_eq!(
            idempotency_key_from_output("idempotencyKey=autopilot:t:4：next").as_deref(),
            Some("autopilot:t:4")
        );
        assert_eq!(idempotency_key_from_output("idempotencyKey=：："), None);
        assert_eq!(
            idempotency_key_from_output("idempotencyKey=autopilot:t:5）").as_deref(),
            Some("autopilot:t:5")
        );
    }

    #[test]
    fn run_id_parser_reads_the_run_marker_from_dispatch_output() {
        assert_eq!(
            run_id_from_output(
                "Autopilot 已派发 workflow.dispatch，run=run-1a2b，idempotencyKey=autopilot:task-1:1"
            )
            .as_deref(),
            Some("run-1a2b")
        );
        assert_eq!(
            run_id_from_output(
                "Autopilot 运行在派发后被取消（已请求暂停该运行；run=r1，idempotencyKey=autopilot:rule-1:1）"
            )
            .as_deref(),
            Some("r1")
        );
        assert_eq!(run_id_from_output("idempotencyKey=autopilot:t:1"), None);
        assert_eq!(run_id_from_output("run="), None);
        // `run=` must start a word: flags such as `dry_run=true`, `rerun=1`
        // or `overrun=2` are not run ids.
        assert_eq!(run_id_from_output("dry_run=true"), None);
        assert_eq!(run_id_from_output("rerun=manual"), None);
        assert_eq!(run_id_from_output("overrun=2"), None);
        assert_eq!(
            run_id_from_output("dry_run=true，run=run-9"),
            Some("run-9".into())
        );
        assert_eq!(run_id_from_output("x run=abc"), Some("abc".into()));
        assert_eq!(
            run_id_from_output("（run=r1，idempotencyKey=autopilot:t:1）"),
            Some("r1".into())
        );
        assert_eq!(run_id_from_output("run=   "), None);
        assert_eq!(run_id_from_output("run=."), None);
        // An empty or punctuation-only marker is skipped; the scan continues left.
        assert_eq!(
            run_id_from_output("run=run-1，run=  "),
            Some("run-1".into())
        );
        assert_eq!(
            run_id_from_output("run=run-1，dry_run=true"),
            Some("run-1".into())
        );
        assert_eq!(
            run_id_from_output("run=run-1，rerun=run-2"),
            Some("run-1".into())
        );
        assert_eq!(
            run_id_from_output("run=run-1，run=run-2"),
            Some("run-2".into())
        );
        assert_eq!(run_id_from_output("run=run-1."), Some("run-1".into()));
    }

    #[test]
    fn task_id_is_optional_and_old_payloads_and_drafts_stay_compatible() {
        let legacy_payload: AutopilotPayload = serde_json::from_str(
            r#"{"projectId":"project-1","prompt":"检查","maxLoops":3,"maxWallSecs":1800,"concurrencyLimit":1}"#,
        )
        .unwrap();
        assert_eq!(legacy_payload.task_id, None);
        let legacy_draft: AutopilotRuleDraft = serde_json::from_value(serde_json::json!({
            "name": "每日检查",
            "projectId": "project-1",
            "schedule": {"kind": "interval", "minutes": 30},
            "prompt": "检查",
            "maxLoops": 3,
            "maxWallSecs": 1800,
            "concurrencyLimit": 1,
            "enabled": false
        }))
        .unwrap();
        assert_eq!(legacy_draft.task_id, None);

        let mut draft = rule_draft();
        draft.task_id = Some("  task-2  ".into());
        let saved = make_draft(draft).unwrap();
        assert!(
            saved.prompt.contains(r#""taskId":"task-2""#),
            "{}",
            saved.prompt
        );
        let payload: AutopilotPayload = serde_json::from_str(&saved.prompt).unwrap();
        assert_eq!(payload.task_id.as_deref(), Some("task-2"));
        let bound: AutopilotRuleDraft = serde_json::from_value(serde_json::json!({
            "name": "每日检查",
            "projectId": "project-1",
            "schedule": {"kind": "interval", "minutes": 30},
            "prompt": "检查",
            "maxLoops": 3,
            "maxWallSecs": 1800,
            "concurrencyLimit": 1,
            "enabled": false,
            "taskId": "task-2"
        }))
        .unwrap();
        assert_eq!(bound.task_id.as_deref(), Some("task-2"));

        // An empty binding is the same as no binding.
        let mut blank = rule_draft();
        blank.task_id = Some("   ".into());
        let payload: AutopilotPayload =
            serde_json::from_str(&make_draft(blank).unwrap().prompt).unwrap();
        assert_eq!(payload.task_id, None);
    }

    #[test]
    fn explicit_task_id_selects_the_bound_task_among_multiple_candidates() {
        let root = TempDir::new("bound");
        let first = root.0.join("first");
        let second = root.0.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let board: agentterm_core::repository::BoardSnapshot =
            serde_json::from_value(serde_json::json!({
                "schemaVersion": 1,
                "tasks": [
                    {
                        "id": "task-1", "projectId": "project-1", "title": "第一个",
                        "status": "Todo", "maxReviewRounds": 3, "reviewRound": 0,
                        "humanApproved": false, "activeAttemptId": null,
                        "writerLeaseId": null, "createdAt": 1, "updatedAt": 1
                    },
                    {
                        "id": "task-2", "projectId": "project-1", "title": "第二个",
                        "status": "InProgress", "maxReviewRounds": 3, "reviewRound": 0,
                        "humanApproved": false, "activeAttemptId": null,
                        "writerLeaseId": null, "createdAt": 1, "updatedAt": 1
                    }
                ],
                "worktrees": [
                    {
                        "id": "worktree-1", "taskId": "task-1",
                        "path": first.display().to_string(), "branch": "a",
                        "writerLeaseId": null, "archived": false
                    },
                    {
                        "id": "worktree-2", "taskId": "task-2",
                        "path": second.display().to_string(), "branch": "b",
                        "writerLeaseId": null, "archived": false
                    }
                ],
                "attempts": [], "taskEvents": [], "reviewComments": []
            }))
            .unwrap();

        // Without a binding two candidates remain ambiguous.
        assert!(
            select_autopilot_target_for(&board, "project-1", None)
                .unwrap_err()
                .contains("多个可派发")
        );
        // With a binding the named task wins even though another candidate exists.
        let target = select_autopilot_target_for(&board, "project-1", Some("task-2")).unwrap();
        assert_eq!(target.task_id, "task-2");
        assert_eq!(target.worktree_id, "worktree-2");

        assert!(
            select_autopilot_target_for(&board, "project-1", Some("task-missing"))
                .unwrap_err()
                .contains("不存在")
        );
        assert!(
            select_autopilot_target_for(&board, "other-project", Some("task-2"))
                .unwrap_err()
                .contains("不属于该项目")
        );

        let mut done = board.clone();
        done.tasks[1].status = agentterm_core::repository::BoardStatus::Done;
        assert!(
            select_autopilot_target_for(&done, "project-1", Some("task-2"))
                .unwrap_err()
                .contains("已完成")
        );

        let mut archived = board.clone();
        archived.worktrees[1].archived = true;
        assert!(
            select_autopilot_target_for(&archived, "project-1", Some("task-2"))
                .unwrap_err()
                .contains("没有未归档")
        );

        let mut leased = board.clone();
        leased.worktrees[1].writer_lease_id = Some("lease-1".into());
        assert!(
            select_autopilot_target_for(&leased, "project-1", Some("task-2"))
                .unwrap_err()
                .contains("没有未归档")
        );

        let mut missing_dir = board.clone();
        missing_dir.worktrees[1].path = root.0.join("missing").display().to_string();
        assert!(
            select_autopilot_target_for(&missing_dir, "project-1", Some("task-2"))
                .unwrap_err()
                .contains("没有未归档")
        );
    }

    #[test]
    fn dry_run_reports_the_explicitly_bound_task() {
        let (root, projects, project) = temp_project("dry-run-bound");
        let scheduler = Scheduler::default();
        let mut draft = rule_draft();
        draft.project_id = project.id.clone();
        draft.task_id = Some("task-1".into());
        let rule = create_rule(&projects, &scheduler, draft).unwrap();
        assert_eq!(rule.task_id.as_deref(), Some("task-1"));

        let accepted = dry_run_with(&projects, &scheduler, &rule.id, || {
            Ok(board_with(&project.id, "Todo", &root.0, false))
        })
        .unwrap();
        assert!(accepted.accepted, "{}", accepted.summary);
        assert!(
            accepted.summary.contains("任务 task-1"),
            "{}",
            accepted.summary
        );
        assert!(
            accepted.summary.contains("Worktree worktree-1"),
            "{}",
            accepted.summary
        );
    }

    #[test]
    fn rule_view_exposes_task_binding_and_run_id_from_the_last_output() {
        let mut draft = rule_draft();
        draft.task_id = Some("task-9".into());
        let prompt = make_draft(draft).unwrap().prompt;
        let mut task = scheduled_task("autopilot", &prompt);
        task.runs.push(ScheduledRun {
            started_at_ms: 100,
            finished_at_ms: 200,
            status: "success".into(),
            exit_code: Some(0),
            output: "Autopilot 已派发 workflow.dispatch，run=run-42，idempotencyKey=autopilot:task-1:1700000000000"
                .into(),
            playbook: None,
        });
        let rule = to_rule(task).unwrap();
        assert_eq!(rule.task_id.as_deref(), Some("task-9"));
        assert_eq!(rule.last_run_id.as_deref(), Some("run-42"));
        assert_eq!(
            rule.last_idempotency_key.as_deref(),
            Some("autopilot:task-1:1700000000000")
        );

        let view = serde_json::to_value(&rule).unwrap();
        assert_eq!(view["taskId"], "task-9");
        assert_eq!(view["lastRunId"], "run-42");

        let legacy = to_rule(scheduled_task(
            "autopilot",
            &make_draft(rule_draft()).unwrap().prompt,
        ))
        .unwrap();
        assert_eq!(legacy.task_id, None);
        assert_eq!(legacy.last_run_id, None);

        // Stored legacy payloads may carry a blank or padded task binding.
        let mut draft = rule_draft();
        draft.task_id = Some("task-9".into());
        let prompt = make_draft(draft).unwrap().prompt;
        let blank = to_rule(scheduled_task(
            "autopilot",
            &prompt.replace(r#""taskId":"task-9""#, r#""taskId":"   ""#),
        ))
        .unwrap();
        assert_eq!(blank.task_id, None);
        let padded = to_rule(scheduled_task(
            "autopilot",
            &prompt.replace(r#""taskId":"task-9""#, r#""taskId":" task-2 ""#),
        ))
        .unwrap();
        assert_eq!(padded.task_id.as_deref(), Some("task-2"));
    }
}
