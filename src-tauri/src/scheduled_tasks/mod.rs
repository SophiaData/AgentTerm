//! Scheduled tasks and Autopilot rules: types and the Scheduler facade here,
//! with cron math in `schedule`, immutable Playbook versions in `playbooks`,
//! run/Autopilot dispatch in `autopilot_dispatch`, journal storage in
//! `storage`, and Tauri commands at the bottom.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::projects::{ProjectStore, normalize_project_dir};

pub(crate) const AUTOPILOT_TOOL_ID: &str = "autopilot";
/// Generic scheduled-task IPC never reads or mutates Autopilot rules; those
/// go through the dedicated autopilot_* commands only.
const AUTOPILOT_GENERIC_REJECTION: &str =
    "Autopilot 规则只能通过 Auto 规则台管理，通用定时任务接口不读写 Autopilot 规则";
const STORE_BYTES: u64 = 1024 * 1024;
const TASK_LIMIT: usize = 50;
const RUN_LIMIT: usize = 10;
const OUTPUT_LIMIT: usize = 12_000;
const MIN_INTERVAL_MINUTES: u64 = 1;
const MAX_INTERVAL_MINUTES: u64 = 10_080;
pub(crate) const MIN_TIMEOUT_MINUTES: u64 = 1;
pub(crate) const MAX_TIMEOUT_MINUTES: u64 = 180;
pub(crate) const TEXT_LIMIT: usize = 2_000;
const MODEL_LIMIT: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ScheduleSpec {
    Interval {
        minutes: u64,
    },
    Daily {
        hour: u8,
        minute: u8,
    },
    Cron {
        expression: String,
    },
    /// Autopilot supports the project HEAD-change event. Legacy generic
    /// tasks retain their named event IPC.
    GitEvent {
        event: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduledTask {
    pub id: String,
    pub name: String,
    pub project_path: String,
    pub tool_id: String,
    pub model: Option<String>,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<ScheduledTaskPlaybook>,
    pub interval_minutes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<ScheduleSpec>,
    pub timeout_minutes: u64,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approval_pending: bool,
    pub next_run_at_ms: u64,
    pub runs: Vec<ScheduledRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_event_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_event_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduledRun {
    pub started_at_ms: u64,
    pub finished_at_ms: u64,
    pub status: String,
    pub exit_code: Option<i32>,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<ScheduledRunPlaybook>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduledTaskDraft {
    pub name: String,
    pub project_path: String,
    pub tool_id: String,
    pub model: Option<String>,
    pub prompt: String,
    #[serde(default)]
    pub playbook: Option<PlaybookTaskBindingDraft>,
    pub schedule: ScheduleSpec,
    pub timeout_minutes: u64,
    pub enabled: bool,
    #[serde(default)]
    pub approval_pending: bool,
    #[serde(default)]
    pub source_session_id: Option<String>,
}

#[derive(Default)]
pub struct Scheduler {
    state: Arc<Mutex<SchedulerInner>>,
}

#[derive(Default)]
struct SchedulerInner {
    path: Option<PathBuf>,
    playbook_path: Option<PathBuf>,
    tasks: Vec<ScheduledTask>,
    playbooks: Vec<Playbook>,
    running: bool,
    /// Empty when idle; otherwise the task id currently executing.
    running_task: String,
    cancel: Arc<AtomicBool>,
    /// Shared project registry used to re-check Autopilot rules at execution
    /// time (the rule may have been saved before a project was removed).
    projects: Option<ProjectStore>,
    /// Frontend refresh callback, set once during app setup. The scheduler
    /// stays free of Tauri types so its unit tests can run without an AppHandle.
    notifier: Option<ChangeNotifier>,
}

type ChangeNotifier = Arc<dyn Fn() + Send + Sync>;

fn notify_changed(notifier: Option<ChangeNotifier>) {
    if let Some(notify) = notifier {
        notify();
    }
}

impl Scheduler {
    pub fn handle(&self) -> Scheduler {
        Scheduler {
            state: Arc::clone(&self.state),
        }
    }

    pub fn configure(&self, path: PathBuf) -> Result<(), String> {
        let mut inner = self.lock()?;
        if inner.path.is_some() {
            return Err("定时任务存储已经配置，不能切换".into());
        }
        inner.path = Some(canonical_store_path(&path, "定时任务")?);
        Ok(())
    }

    pub fn configure_playbooks(&self, path: PathBuf) -> Result<(), String> {
        let mut inner = self.lock()?;
        if inner.playbook_path.is_some() {
            return Err("Playbook 存储已经配置，不能切换".into());
        }
        inner.playbook_path = Some(canonical_store_path(&path, "Playbook")?);
        Ok(())
    }

    /// Registers the shared project store the ticker uses for execution-time
    /// revalidation. Backend-only, fixed once during app setup.
    pub fn attach_projects(&self, projects: ProjectStore) -> Result<(), String> {
        let mut inner = self.lock()?;
        if inner.projects.is_some() {
            return Err("项目登记依赖已经配置，不能切换".into());
        }
        inner.projects = Some(projects);
        Ok(())
    }

    /// Registers the frontend refresh callback that fires after a journal
    /// change or a run start/finish. Backend-only, fixed once during setup.
    pub fn attach_change_notifier(
        &self,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        let mut inner = self.lock()?;
        if inner.notifier.is_some() {
            return Err("定时任务变更通知已经配置，不能切换".into());
        }
        inner.notifier = Some(notify);
        Ok(())
    }

    fn projects_handle(&self) -> Result<Option<ProjectStore>, String> {
        Ok(self.lock()?.projects.clone())
    }

    pub fn list_playbooks(&self) -> Result<Vec<Playbook>, String> {
        let mut inner = self.lock()?;
        load_playbooks_if_configured(&mut inner)?;
        Ok(inner.playbooks.clone())
    }

    pub fn create_playbook(&self, draft: PlaybookDraft) -> Result<Playbook, String> {
        let normalized = normalize_playbook_draft(&draft)?;
        let mut inner = self.lock()?;
        load_playbooks_if_configured(&mut inner)?;
        let id = new_playbook_id(&inner.playbooks)?;
        let version = PlaybookVersion {
            version: 1,
            revision: 1,
            name: normalized.name,
            description: normalized.description,
            template: normalized.template,
            parameters: normalized.parameters,
            created_at_ms: now_ms(),
        };
        let playbook = Playbook {
            id,
            revision: 1,
            versions: vec![version],
        };
        let mut next = inner.playbooks.clone();
        next.push(playbook.clone());
        validate_playbooks(&next)?;
        inner.playbooks = next;
        persist_playbooks(&inner)?;
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(playbook)
    }

    pub fn update_playbook(
        &self,
        id: &str,
        expected_revision: u64,
        draft: PlaybookDraft,
    ) -> Result<Playbook, String> {
        let normalized = normalize_playbook_draft(&draft)?;
        let mut inner = self.lock()?;
        load_playbooks_if_configured(&mut inner)?;
        let index = inner
            .playbooks
            .iter()
            .position(|playbook| playbook.id == id)
            .ok_or_else(|| "Playbook 不存在".to_string())?;
        let current = inner.playbooks[index].clone();
        if current.revision != expected_revision {
            return Err("Playbook revision 已过期，请刷新后再编辑".into());
        }
        if current.versions.len() >= PLAYBOOK_VERSION_LIMIT {
            return Err(format!(
                "每个 Playbook 最多保留 {PLAYBOOK_VERSION_LIMIT} 个版本"
            ));
        }
        let next_version = current
            .versions
            .last()
            .and_then(|version| version.version.checked_add(1))
            .ok_or_else(|| "Playbook 版本号已耗尽".to_string())?;
        let next_revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| "Playbook revision 已耗尽".to_string())?;
        let version = PlaybookVersion {
            version: next_version,
            revision: next_revision,
            name: normalized.name,
            description: normalized.description,
            template: normalized.template,
            parameters: normalized.parameters,
            created_at_ms: now_ms(),
        };
        let mut next = inner.playbooks.clone();
        next[index].revision = next_revision;
        next[index].versions.push(version);
        validate_playbooks(&next)?;
        inner.playbooks = next;
        persist_playbooks(&inner)?;
        let updated = inner.playbooks[index].clone();
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(updated)
    }

    pub fn preview_playbook(
        &self,
        id: &str,
        version: u64,
        revision: u64,
        parameters: &std::collections::BTreeMap<String, String>,
    ) -> Result<PlaybookExpansion, String> {
        let mut inner = self.lock()?;
        load_playbooks_if_configured(&mut inner)?;
        let (playbook, stored) = find_playbook_version(&inner.playbooks, id, version, revision)?;
        render_playbook(playbook, stored, parameters)
    }

    pub fn list(&self) -> Result<Vec<ScheduledTask>, String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        Ok(inner.tasks.clone())
    }

    /// Generic panel list: Autopilot rules never cross this surface.
    pub fn list_generic(&self) -> Result<Vec<ScheduledTask>, String> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|task| !is_autopilot_task(task))
            .collect())
    }

    /// Task list and running marker read under one lock, so the panel never
    /// shows a task list from one instant and a running flag from another.
    pub fn snapshot(&self) -> Result<(Vec<ScheduledTask>, Option<String>), String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        let running = if inner.running && !inner.running_task.is_empty() {
            Some(inner.running_task.clone())
        } else {
            None
        };
        Ok((inner.tasks.clone(), running))
    }

    /// Generic panel snapshot with Autopilot rules and their run marker hidden.
    pub fn snapshot_generic(&self) -> Result<(Vec<ScheduledTask>, Option<String>), String> {
        let (tasks, running) = self.snapshot()?;
        let tasks: Vec<ScheduledTask> = tasks
            .into_iter()
            .filter(|task| !is_autopilot_task(task))
            .collect();
        let running = running.filter(|id| tasks.iter().any(|task| &task.id == id));
        Ok((tasks, running))
    }

    /// Playbook UI direct creation. Free-text tasks still come only from the
    /// Agent MCP path, which keeps its pending-confirmation semantics.
    pub fn create_scheduled_task_ui(
        &self,
        mut draft: ScheduledTaskDraft,
    ) -> Result<ScheduledTask, String> {
        if draft.tool_id == AUTOPILOT_TOOL_ID {
            return Err(AUTOPILOT_GENERIC_REJECTION.into());
        }
        if draft.playbook.is_none() {
            return Err("Playbook 工作台只能创建绑定精确 Playbook 版本的定时任务".into());
        }
        draft.enabled = false;
        draft.approval_pending = false;
        draft.source_session_id = None;
        self.save(draft)
    }

    pub fn save(&self, draft: ScheduledTaskDraft) -> Result<ScheduledTask, String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        if draft.playbook.is_some() {
            load_playbooks_if_configured(&mut inner)?;
        }
        let mut task = normalize_draft_with_playbooks(draft, None, &inner.playbooks)?;
        if inner.tasks.len() >= TASK_LIMIT {
            return Err(format!("定时任务最多 {TASK_LIMIT} 个"));
        }
        if is_head_rule(&task) {
            task.enabled = false;
        }
        task.id = unique_id(&inner.tasks);
        inner.tasks.insert(0, task.clone());
        persist(&inner)?;
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(task)
    }

    pub fn update(&self, id: &str, draft: ScheduledTaskDraft) -> Result<ScheduledTask, String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        if draft.playbook.is_some() {
            load_playbooks_if_configured(&mut inner)?;
        }
        let existing = inner
            .tasks
            .iter()
            .find(|task| task.id == id)
            .cloned()
            .ok_or_else(|| "定时任务不存在".to_string())?;
        if is_head_rule(&existing) && existing.runs.iter().any(|run| run.status == "待核实") {
            return Err("Git 事件存在待核实的派发，请先核对原运行".into());
        }
        let mut updated = normalize_draft_with_playbooks(draft, Some(&existing), &inner.playbooks)?;
        if is_head_rule(&updated) || is_head_rule(&existing) {
            // Any edit of an event rule requires explicit re-enablement.
            updated.enabled = false;
            updated.git_head = None;
            updated.next_run_at_ms = next_run(&effective_schedule(&updated), now_ms())?;
        }
        let task = inner
            .tasks
            .iter_mut()
            .find(|task| task.id == id)
            .ok_or_else(|| "定时任务不存在".to_string())?;
        *task = updated.clone();
        persist(&inner)?;
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(updated)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<ScheduledTask, String> {
        self.set_enabled_scoped(id, enabled, true)
    }

    /// Generic panel entry point: refuses Autopilot rules.
    pub fn set_enabled_generic(&self, id: &str, enabled: bool) -> Result<ScheduledTask, String> {
        self.set_enabled_scoped(id, enabled, false)
    }

    fn set_enabled_scoped(
        &self,
        id: &str,
        enabled: bool,
        allow_autopilot: bool,
    ) -> Result<ScheduledTask, String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        let projects = inner.projects.clone();
        let task = inner
            .tasks
            .iter_mut()
            .find(|task| task.id == id)
            .ok_or_else(|| "定时任务不存在".to_string())?;
        if !allow_autopilot && is_autopilot_task(task) {
            return Err(AUTOPILOT_GENERIC_REJECTION.into());
        }
        if is_head_rule(task) {
            if enabled && task.runs.iter().any(|run| run.status == "待核实") {
                return Err("Git 事件存在待核实的派发，请先核对原运行".into());
            }
            if task.enabled == enabled && (!enabled || task.git_head.is_some()) {
                return Ok(task.clone());
            }
            task.git_head = if enabled {
                Some(registered_head(task, projects.as_ref())?)
            } else {
                None
            };
            task.next_run_at_ms = u64::MAX;
            task.git_event_error = None;
        }
        task.enabled = enabled;
        if enabled {
            task.approval_pending = false;
            task.next_run_at_ms = next_run(&effective_schedule(task), now_ms())?;
        }
        let saved = task.clone();
        persist(&inner)?;
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(saved)
    }

    /// Generic panel entry point: refuses Autopilot rules.
    pub fn remove_generic(&self, id: &str) -> Result<(), String> {
        self.remove_scoped(id, false)
    }

    fn remove_scoped(&self, id: &str, allow_autopilot: bool) -> Result<(), String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        if !allow_autopilot
            && inner
                .tasks
                .iter()
                .any(|task| task.id == id && is_autopilot_task(task))
        {
            return Err(AUTOPILOT_GENERIC_REJECTION.into());
        }
        let before = inner.tasks.len();
        inner.tasks.retain(|task| task.id != id);
        if inner.tasks.len() == before {
            return Err("定时任务不存在".into());
        }
        persist(&inner)?;
        let notify = inner.notifier.clone();
        drop(inner);
        notify_changed(notify);
        Ok(())
    }

    /// Generic panel entry point: refuses Autopilot rules.
    pub fn run_now_generic(&self, id: &str) -> Result<ScheduledTask, String> {
        self.run_now_scoped(id, false)
    }

    fn run_now_scoped(&self, id: &str, allow_autopilot: bool) -> Result<ScheduledTask, String> {
        let (task, notify) = {
            let mut inner = self.lock()?;
            load_if_configured(&mut inner)?;
            if inner.running {
                return Err("已有定时任务正在运行，请等待结束后再试".into());
            }
            let task = inner
                .tasks
                .iter()
                .find(|task| task.id == id)
                .cloned()
                .ok_or_else(|| "定时任务不存在".to_string())?;
            if !allow_autopilot && is_autopilot_task(&task) {
                return Err(AUTOPILOT_GENERIC_REJECTION.into());
            }
            // "Agent 创建的任务必须由用户确认" is a product invariant, so the
            // backend enforces it too: a disabled-by-default draft can never be
            // run through IPC just because a caller skipped the panel button.
            if task.approval_pending {
                return Err("任务尚未确认启用，请先在面板中确认".into());
            }
            inner.running = true;
            inner.running_task = task.id.clone();
            inner.cancel = Arc::new(AtomicBool::new(false));
            (task, inner.notifier.clone())
        };
        notify_changed(notify);
        // Execute on a worker thread so the panel stays responsive and the run
        // can be cancelled. A manual run never advances the schedule, so
        // pressing "run now" shortly before the next slot does not swallow it.
        let scheduler = self.handle();
        let scheduled = task.clone();
        let trigger_ms = now_ms();
        let spawn = std::thread::Builder::new()
            .name("agentterm-scheduled-run".into())
            .spawn(move || {
                let cancel = scheduler.cancel_flag();
                let projects = scheduler.projects_handle().ok().flatten();
                let run =
                    execute_task_with_cancel(&scheduled, &cancel, trigger_ms, projects.as_ref());
                scheduler.complete_run(&scheduled.id, run, false, None);
            });
        if let Err(error) = spawn {
            self.complete_run(
                &task.id,
                failed_run_for_task(&task, &format!("无法启动定时任务：{error}")),
                false,
                None,
            );
            return Err(format!("无法启动定时任务：{error}"));
        }
        Ok(task)
    }

    /// Marks matching Git/event triggers due and wakes the same bounded
    /// scheduler path from a worker thread.
    pub fn trigger_event(&self, event: &str) -> Result<(), String> {
        let event = clean_token(event, "事件名", 120)?;
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        let now = now_ms();
        let mut changed = false;
        for task in &mut inner.tasks {
            if task.enabled
                && !task.approval_pending
                && !is_autopilot_task(task)
                && matches!(effective_schedule(task), ScheduleSpec::GitEvent { event: ref configured } if configured == &event)
            {
                task.next_run_at_ms = now;
                changed = true;
            }
        }
        if changed {
            persist(&inner)?;
        }
        let notify = if changed {
            inner.notifier.clone()
        } else {
            None
        };
        drop(inner);
        notify_changed(notify);
        if changed {
            let scheduler = self.handle();
            std::thread::Builder::new()
                .name("agentterm-event-tick".into())
                .spawn(move || {
                    if let Err(error) = scheduler.tick() {
                        eprintln!("AgentTerm event trigger tick failed: {error}");
                    }
                })
                .map_err(|error| format!("无法启动事件调度线程：{error}"))?;
        }
        Ok(())
    }

    pub fn tick(&self) -> Result<(), String> {
        let projects = self.projects_handle()?;
        if let Some(projects) = projects.as_ref() {
            self.reconcile_event_intents(lookup_event_run)?;
            self.poll_git_events(|task| registered_head(task, Some(projects)))?;
        }
        self.tick_with(move |task, cancel, slot_at_ms| {
            execute_task_with_cancel(task, cancel, slot_at_ms, projects.as_ref())
        })
    }

    fn tick_with(
        &self,
        execute: impl FnOnce(&ScheduledTask, &AtomicBool, u64) -> ScheduledRun,
    ) -> Result<(), String> {
        let due = {
            let mut inner = self.lock()?;
            load_if_configured(&mut inner)?;
            if inner.running {
                return Ok(());
            }
            let now = now_ms();
            let task_id = inner
                .tasks
                .iter()
                .filter(|task| {
                    task.enabled
                        && !task.approval_pending
                        && task.next_run_at_ms <= now
                        && !(is_head_rule(task)
                            && task.runs.iter().any(|run| run.status == "待核实"))
                })
                .min_by_key(|task| task.next_run_at_ms)
                .map(|task| task.id.clone());
            let Some(task_id) = task_id else {
                return Ok(());
            };
            let task = inner
                .tasks
                .iter_mut()
                .find(|task| task.id == task_id)
                .ok_or_else(|| "定时任务不存在".to_string())?;
            let schedule = effective_schedule(task);
            // Advance durably before starting a process with external side
            // effects. If the disk is unavailable, the task is not executed.
            // A crash after this write can skip one occurrence, but can never
            // execute the same occurrence every 30 seconds.
            // The idempotency anchor is the slot that actually fired, captured
            // before the schedule advances to the next occurrence.
            let slot_at_ms = if is_head_rule(task) {
                task.last_event_at_ms.ok_or("Git 事件缺少持久触发身份")?
            } else {
                task.next_run_at_ms
            };
            task.schedule = Some(schedule.clone());
            task.next_run_at_ms = next_run(&schedule, now)?;
            let task_to_run = task.clone();
            if is_head_rule(task) {
                let intent = event_intent(task, slot_at_ms);
                task.runs.insert(0, intent);
                task.runs.truncate(RUN_LIMIT);
            }
            persist(&inner)?;
            inner.running = true;
            inner.running_task = task_to_run.id.clone();
            inner.cancel = Arc::new(AtomicBool::new(false));
            (task_to_run, slot_at_ms, inner.notifier.clone())
        };
        let (task, slot_at_ms, notify) = due;
        notify_changed(notify);
        let cancel = self.cancel_flag();
        // A scheduled run has already advanced its slot, so a cancelled or
        // failed run is recorded but not retried in place.
        let mut run = execute(&task, &cancel, slot_at_ms);
        let event_slot = is_head_rule(&task).then_some(slot_at_ms);
        if let Some(head) = task.git_head.as_ref().filter(|_| event_slot.is_some()) {
            run.output = trim_output(&format!("Git HEAD {head} · {}", run.output));
        }
        self.complete_run(&task.id, run, true, event_slot);
        Ok(())
    }

    fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.state
            .lock()
            .map(|inner| Arc::clone(&inner.cancel))
            .unwrap_or_else(|_| Arc::new(AtomicBool::new(false)))
    }

    /// Persist the finished run and clear the running marker, even when the
    /// underlying call failed. Never leaves the scheduler stuck as "running".
    fn complete_run(
        &self,
        task_id: &str,
        run: ScheduledRun,
        normalize_schedule: bool,
        event_slot: Option<u64>,
    ) {
        let Ok(mut inner) = self.state.lock() else {
            return;
        };
        let notify = inner.notifier.clone();
        inner.running = false;
        inner.running_task.clear();
        if let Err(error) = load_if_configured(&mut inner) {
            eprintln!("AgentTerm could not reload scheduled tasks after a run: {error}");
        } else if let Some(current) = inner.tasks.iter_mut().find(|item| item.id == task_id) {
            if normalize_schedule {
                current.schedule = Some(effective_schedule(current));
            }
            if let Some(slot) = event_slot {
                current
                    .runs
                    .retain(|entry| entry.started_at_ms != slot || entry.status != "待核实");
            }
            current.runs.insert(0, run);
            current.runs.truncate(RUN_LIMIT);
            if let Err(error) = persist(&inner) {
                eprintln!("AgentTerm could not persist a scheduled run result: {error}");
            }
        }
        drop(inner);
        notify_changed(notify);
    }

    /// Id of the task currently executing, or `None` when idle.
    pub fn running_task(&self) -> Result<core::option::Option<String>, String> {
        let mut inner = self.lock()?;
        load_if_configured(&mut inner)?;
        if inner.running && !inner.running_task.is_empty() {
            Ok(Some(inner.running_task.clone()))
        } else {
            Ok(None)
        }
    }

    /// Generic panel view of the run marker: Autopilot ids stay private.
    pub fn running_task_generic(&self) -> Result<core::option::Option<String>, String> {
        let Some(id) = self.running_task()? else {
            return Ok(None);
        };
        let generic = self
            .list()?
            .iter()
            .any(|task| task.id == id && !is_autopilot_task(task));
        Ok(generic.then_some(id))
    }

    /// Ask the specified running task to stop its process tree.
    /// A stale request must not stop another task that has since started.
    pub fn cancel_run(&self, task_id: &str) -> Result<bool, String> {
        let inner = self.lock()?;
        if !inner.running || inner.running_task != task_id {
            return Ok(false);
        }
        inner.cancel.store(true, Ordering::SeqCst);
        Ok(true)
    }

    /// Cancel any in-flight run and wait for its result to be persisted, so a
    /// graceful exit never leaves a run unrecorded or a child process orphaned.
    pub fn shutdown(&self, timeout: Duration) -> Result<(), String> {
        {
            let inner = self.lock()?;
            if !inner.running {
                return Ok(());
            }
            inner.cancel.store(true, Ordering::SeqCst);
        }
        let deadline = Instant::now() + timeout;
        loop {
            {
                let inner = self.lock()?;
                if !inner.running {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Err("定时任务仍在运行，请稍后重试退出".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, SchedulerInner>, String> {
        self.state
            .lock()
            .map_err(|_| "定时任务暂时不可用，请重试".to_string())
    }
}

fn load_if_configured(inner: &mut SchedulerInner) -> Result<(), String> {
    if let Some(path) = inner.path.clone() {
        inner.tasks = read_store(&path)?;
    }
    Ok(())
}

fn load_playbooks_if_configured(inner: &mut SchedulerInner) -> Result<(), String> {
    if let Some(path) = inner.playbook_path.clone() {
        inner.playbooks = read_playbook_store(&path)?;
    }
    Ok(())
}

fn persist(inner: &SchedulerInner) -> Result<(), String> {
    let Some(path) = &inner.path else {
        return Ok(());
    };
    write_store(path, &inner.tasks)
}

fn persist_playbooks(inner: &SchedulerInner) -> Result<(), String> {
    let Some(path) = &inner.playbook_path else {
        return Ok(());
    };
    write_playbook_store(path, &inner.playbooks)
}

fn canonical_store_path(path: &std::path::Path, label: &str) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .filter(|parent| parent.is_dir())
        .ok_or_else(|| format!("{label}存储父目录必须已经存在"))?;
    let parent = parent.canonicalize().map_err(storage_error)?;
    let name = path
        .file_name()
        .ok_or_else(|| format!("{label}存储路径无效"))?;
    Ok(parent.join(name))
}

#[cfg(test)]
fn normalize_draft(
    draft: ScheduledTaskDraft,
    existing: Option<&ScheduledTask>,
) -> Result<ScheduledTask, String> {
    normalize_draft_with_playbooks(draft, existing, &[])
}

fn normalize_draft_with_playbooks(
    mut draft: ScheduledTaskDraft,
    existing: Option<&ScheduledTask>,
    playbooks: &[Playbook],
) -> Result<ScheduledTask, String> {
    let name = clean_text(&draft.name, "任务名称", 80)?;
    let (prompt, playbook) = match draft.playbook.take() {
        Some(binding) => {
            if draft.tool_id == AUTOPILOT_TOOL_ID {
                return Err("Autopilot 规则不支持绑定 Playbook".into());
            }
            let (stored_playbook, stored_version) = find_playbook_version(
                playbooks,
                &binding.playbook_id,
                binding.version,
                binding.revision,
            )?;
            let expansion = render_playbook(stored_playbook, stored_version, &binding.parameters)?;
            if !draft.prompt.trim().is_empty() && draft.prompt != expansion.prompt {
                return Err("Playbook 展开预览已过期，请重新预览后再保存".into());
            }
            (
                expansion.prompt.clone(),
                Some(task_binding_from_expansion(&expansion)),
            )
        }
        None => {
            let prompt = clean_text(&draft.prompt, "任务指令", TEXT_LIMIT)?;
            if prompt.starts_with('-') {
                return Err("任务指令不能以命令选项符号 - 开头".into());
            }
            (prompt, None)
        }
    };
    let model = match draft
        .model
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(value) => Some(clean_token(value, "模型名称", MODEL_LIMIT)?),
        None => None,
    };
    let source_session_id = match draft
        .source_session_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(value) => Some(clean_token(value, "来源会话", 160)?),
        None => existing.and_then(|task| task.source_session_id.clone()),
    };
    if !matches!(
        draft.tool_id.as_str(),
        "claude" | "codex" | "agy" | "autopilot"
    ) {
        return Err("请选择 Claude Code、Codex、Agy 或 Autopilot".into());
    }
    validate_schedule(&draft.schedule)?;
    if draft.tool_id == AUTOPILOT_TOOL_ID
        && matches!(&draft.schedule, ScheduleSpec::GitEvent { event } if event != GIT_HEAD_EVENT)
    {
        return Err("Autopilot 只支持 HEAD 变化 Git 事件".into());
    }
    if !(MIN_TIMEOUT_MINUTES..=MAX_TIMEOUT_MINUTES).contains(&draft.timeout_minutes) {
        return Err("单次超时需在 1 到 180 分钟之间".into());
    }
    let project = normalize_project_dir(&draft.project_path)?;
    let now = now_ms();
    // Keep an existing slot only when the schedule itself is unchanged, so a
    // paused task still reports the time it will run at once enabled instead of
    // "now". A changed schedule always gets a freshly computed slot.
    let next = existing
        .filter(|task| effective_schedule(task) == draft.schedule)
        .map(|task| task.next_run_at_ms)
        .map(Ok)
        .unwrap_or_else(|| next_run(&draft.schedule, now))?;
    let interval_minutes = match draft.schedule {
        ScheduleSpec::Interval { minutes } => minutes,
        ScheduleSpec::Daily { .. } => 1440,
        ScheduleSpec::Cron { .. } | ScheduleSpec::GitEvent { .. } => 1,
    };
    Ok(ScheduledTask {
        id: existing.map(|task| task.id.clone()).unwrap_or_default(),
        name,
        project_path: project.display().to_string(),
        tool_id: draft.tool_id,
        model,
        prompt,
        playbook,
        interval_minutes,
        schedule: Some(draft.schedule),
        timeout_minutes: draft.timeout_minutes,
        enabled: draft.enabled,
        approval_pending: draft.approval_pending,
        next_run_at_ms: next,
        runs: existing.map(|task| task.runs.clone()).unwrap_or_default(),
        source_session_id,
        git_head: None,
        last_event_at_ms: existing.and_then(|task| task.last_event_at_ms),
        git_event_error: None,
    })
}

mod autopilot_dispatch;
mod git_events;
pub(crate) mod playbooks;
mod schedule;
mod storage;

pub(crate) use autopilot_dispatch::*;
use git_events::{GIT_HEAD_EVENT, event_intent, lookup_event_run, valid_head};
pub(crate) use git_events::{is_head_rule, registered_head};
pub(crate) use playbooks::{
    PLAYBOOK_VERSION_LIMIT, find_playbook_version, new_playbook_id, normalize_playbook_draft,
    read_playbook_store, render_playbook, run_playbook_source, task_binding_from_expansion,
    validate_playbooks, validate_run_playbook, validate_task_playbook, write_playbook_store,
};
pub use playbooks::{
    Playbook, PlaybookDraft, PlaybookExpansion, PlaybookTaskBindingDraft, PlaybookVersion,
    ScheduledRunPlaybook, ScheduledTaskPlaybook,
};
pub(crate) use schedule::*;
pub(crate) use storage::*;

#[cfg(test)]
mod tests;

#[tauri::command(async)]
pub fn list_scheduled_tasks(
    state: tauri::State<'_, Scheduler>,
) -> Result<Vec<ScheduledTask>, String> {
    state.list_generic()
}

#[tauri::command(async)]
pub fn scheduled_tasks_snapshot(
    state: tauri::State<'_, Scheduler>,
) -> Result<(Vec<ScheduledTask>, Option<String>), String> {
    state.snapshot_generic()
}

#[tauri::command(async)]
pub fn playbook_list(state: tauri::State<'_, Scheduler>) -> Result<Vec<Playbook>, String> {
    state.list_playbooks()
}

#[tauri::command(async)]
pub fn playbook_create(
    state: tauri::State<'_, Scheduler>,
    draft: PlaybookDraft,
) -> Result<Playbook, String> {
    state.create_playbook(draft)
}

#[tauri::command(async)]
pub fn playbook_update(
    state: tauri::State<'_, Scheduler>,
    id: String,
    expected_revision: u64,
    draft: PlaybookDraft,
) -> Result<Playbook, String> {
    state.update_playbook(&id, expected_revision, draft)
}

#[tauri::command(async)]
pub fn playbook_preview(
    state: tauri::State<'_, Scheduler>,
    id: String,
    version: u64,
    revision: u64,
    parameters: std::collections::BTreeMap<String, String>,
) -> Result<PlaybookExpansion, String> {
    state.preview_playbook(&id, version, revision, &parameters)
}

#[tauri::command(async)]
pub fn create_scheduled_task(
    state: tauri::State<'_, Scheduler>,
    draft: ScheduledTaskDraft,
) -> Result<ScheduledTask, String> {
    state.create_scheduled_task_ui(draft)
}

#[tauri::command(async)]
pub fn set_scheduled_task_enabled(
    state: tauri::State<'_, Scheduler>,
    id: String,
    enabled: bool,
) -> Result<ScheduledTask, String> {
    state.set_enabled_generic(&id, enabled)
}

#[tauri::command(async)]
pub fn remove_scheduled_task(state: tauri::State<'_, Scheduler>, id: String) -> Result<(), String> {
    state.remove_generic(&id)
}

/// Starts the run and returns immediately; the panel polls for progress and
/// offers "停止运行" while the task is executing.
#[tauri::command(async)]
pub fn run_scheduled_task_now(
    state: tauri::State<'_, Scheduler>,
    id: String,
) -> Result<ScheduledTask, String> {
    state.run_now_generic(&id)
}

#[tauri::command(async)]
pub fn scheduled_task_running(
    state: tauri::State<'_, Scheduler>,
) -> Result<core::option::Option<String>, String> {
    state.running_task_generic()
}

#[tauri::command(async)]
pub fn cancel_scheduled_task(
    state: tauri::State<'_, Scheduler>,
    id: String,
) -> Result<bool, String> {
    state.cancel_run(&id)
}

#[tauri::command(async)]
pub fn trigger_scheduled_event(
    state: tauri::State<'_, Scheduler>,
    event: String,
) -> Result<(), String> {
    state.trigger_event(&event)
}
