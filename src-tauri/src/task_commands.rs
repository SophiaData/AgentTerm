use crate::projects::ProjectStore;
use crate::scheduled_tasks::{DueAction, ScheduleSpec, ScheduledTaskDraft, Scheduler};
use crate::sessions::SessionManager;
use crate::task_dispatch::DispatchRuntime;
use crate::task_document::{
    ArtifactPreview, Document, DocumentStore, SessionLink, Step, TaskAutomation, TaskPlan,
    WorkflowSpec,
};
use crate::task_ledger::{Ledger, LedgerError, Phase, QueueSnapshot, Snapshot};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct TaskLedgerState {
    path: Mutex<Option<PathBuf>>,
    pub(crate) owner_id: String,
    pub(crate) runtime: DispatchRuntime,
}

impl Default for TaskLedgerState {
    fn default() -> Self {
        Self {
            path: Mutex::new(None),
            // Identifies a backend lifetime, not an authorization credential.
            owner_id: format!(
                "{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            runtime: DispatchRuntime::default(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTaskView {
    pub task_id: String,
    pub project_id: String,
    pub phase: String,
    pub recovery_required: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLedgerView {
    pub revision: u64,
    pub generation: u64,
    pub active: Option<ActiveTaskView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItemView {
    pub position: usize,
    pub state: &'static str,
    pub task_id: String,
    pub request_id: String,
    pub request_source_session_id: Option<String>,
    pub owner: Option<String>,
    pub summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkbenchView {
    pub ledger: TaskLedgerView,
    pub document: Option<Document>,
    pub recovery: Option<RecoveryView>,
    pub dispatch_active: bool,
    pub queue: Vec<QueueItemView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    pub attempts: Vec<RecoveryAttemptView>,
    pub all_exited: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryAttemptView {
    pub attempt_id: String,
    pub step_id: String,
    pub observation: String,
    pub safe_to_resume: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanInput {
    pub project_id: String,
    pub goal: String,
    pub owner: String,
    pub scope: String,
    /// Existing directory relative to the registered project, "." allowed.
    pub output_dir: String,
}

impl TaskLedgerState {
    /// Backend-only; the frontend cannot choose another ledger or owner ID.
    pub fn configure(&self, path: PathBuf) -> Result<(), String> {
        let mut configured = self
            .path
            .lock()
            .map_err(|_| "任务账本配置不可用".to_string())?;
        if configured.is_some() {
            return Err("任务账本路径已经绑定，不能切换".to_string());
        }
        Ledger::at(&path).map_err(|error| error.to_string())?;
        *configured = Some(path);
        Ok(())
    }

    /// Missing state is not this method. Callers must treat `None` as Hold.
    /// A missing ledger path runs. An unreadable ledger holds the slot.
    /// A running primary task defers that occurrence.
    pub(crate) fn schedule_decision(&self) -> DueAction {
        match self.primary_execution_blocks_schedule() {
            Ok(true) => DueAction::Defer,
            Ok(false) => DueAction::Run,
            Err(error) if error.contains("账本位置不可用") => DueAction::Run,
            Err(error) => {
                eprintln!(
                    "AgentTerm could not read the primary task before a scheduled run: {error}"
                );
                DueAction::Hold
            }
        }
    }

    pub(crate) fn primary_execution_blocks_schedule(&self) -> Result<bool, String> {
        let snapshot = self
            .ledger()?
            .snapshot()
            .map_err(|error| error.to_string())?;
        let phase_busy = snapshot.active.as_ref().is_some_and(|active| {
            matches!(
                active.phase,
                Phase::Running | Phase::Verifying | Phase::Pausing
            )
        });
        let dispatch_active = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?
            .as_ref()
            .is_some_and(|dispatch| {
                snapshot.active.as_ref().is_some_and(|task| {
                    dispatch.task_id == task.task_id && dispatch.generation == snapshot.generation
                })
            });
        Ok(phase_busy || dispatch_active)
    }

    pub(crate) fn ledger(&self) -> Result<Ledger, String> {
        let path = self
            .path
            .lock()
            .map_err(|_| "任务账本配置不可用".to_string())?
            .clone()
            .ok_or_else(|| "账本位置不可用，请检查本机数据目录".to_string())?;
        Ledger::at(&path).map_err(|error| error.to_string())
    }

    fn view(&self, snapshot: Snapshot) -> TaskLedgerView {
        TaskLedgerView {
            revision: snapshot.revision,
            generation: snapshot.generation,
            active: snapshot.active.map(|task| {
                let recovery_required =
                    task.owner_id != self.owner_id || task.phase == Phase::RecoveryRequired;
                ActiveTaskView {
                    task_id: task.task_id,
                    project_id: task.project_id,
                    phase: task.phase.name().to_string(),
                    recovery_required,
                }
            }),
        }
    }

    fn queue_items(snapshot: &QueueSnapshot) -> Vec<QueueItemView> {
        snapshot
            .queue
            .iter()
            .enumerate()
            .map(|(index, item)| QueueItemView {
                position: index + 1,
                state: "queued",
                task_id: item.task_id.clone(),
                request_id: item.request_id.clone(),
                request_source_session_id: item.request_source_session_id.clone(),
                // Queue entries are requests, not active ownership claims. The
                // promoting backend becomes the owner only at Reserved.
                owner: None,
                summary: item.summary.clone(),
            })
            .collect()
    }

    fn claim(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        project_id: &str,
    ) -> Result<TaskLedgerView, String> {
        if !projects
            .list()?
            .iter()
            .any(|project| project.id == project_id)
        {
            return Err("项目未登记，请先选择已有项目".to_string());
        }
        self.ledger()?
            .claim(task_id, project_id, &self.owner_id)
            .map(|snapshot| self.view(snapshot))
            .map_err(|error| error.to_string())
    }

    pub(crate) fn document_store(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<DocumentStore, String> {
        let configured = self
            .path
            .lock()
            .map_err(|_| "任务文档位置不可用".to_string())?;
        let directory = configured
            .as_ref()
            .and_then(|path| path.parent())
            .ok_or_else(|| "任务文档位置不可用".to_string())?;
        DocumentStore::at(directory, task_id, generation)
    }

    pub(crate) fn workbench(&self) -> Result<WorkbenchView, String> {
        let ledger = self.ledger()?;
        let queue_snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        let snapshot = Snapshot {
            revision: queue_snapshot.revision,
            generation: queue_snapshot.generation,
            active: queue_snapshot.active.clone(),
        };
        let document = if let Some(task) = &snapshot.active {
            let store = self.document_store(&task.task_id, snapshot.generation)?;
            if store.exists() {
                let document = store.snapshot()?;
                if document.plan.task_id != task.task_id
                    || document.plan.generation != snapshot.generation
                    || document.plan.project_id != task.project_id
                {
                    return Err("任务计划与当前账本不匹配，需核实".into());
                }
                Some(document)
            } else {
                None
            }
        } else {
            None
        };
        // Never combine an old document with a new task from another window.
        if ledger.queue_snapshot().map_err(|error| error.to_string())? != queue_snapshot {
            return Err("任务状态已变化，请刷新".into());
        }
        let dispatch_active = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?
            .as_ref()
            .is_some_and(|dispatch| {
                snapshot.active.as_ref().is_some_and(|task| {
                    dispatch.task_id == task.task_id && dispatch.generation == snapshot.generation
                })
            });
        // A failed relay may be unable to persist its final recovery phase.
        // Reading this state must expose recovery without rewriting the ledger.
        let interrupted = !dispatch_active
            && snapshot.active.as_ref().is_some_and(|active| {
                matches!(
                    active.phase,
                    Phase::Running | Phase::Verifying | Phase::Pausing
                )
            });
        let recovery = match (&snapshot.active, &document) {
            (Some(active), Some(document))
                if active.phase == Phase::RecoveryRequired
                    || interrupted
                    || (active.owner_id != self.owner_id && !document.events.is_empty()) =>
            {
                let attempts = crate::task_relay::assess_recovery(document)
                    .into_iter()
                    .map(|attempt| RecoveryAttemptView {
                        attempt_id: attempt.attempt_id,
                        step_id: attempt.step_id,
                        observation: recovery_observation_name(attempt.observation).into(),
                        safe_to_resume: attempt.observation
                            == crate::task_relay::RecoveryObservation::Exited,
                    })
                    .collect::<Vec<_>>();
                let all_exited =
                    !attempts.is_empty() && attempts.iter().all(|attempt| attempt.safe_to_resume);
                Some(RecoveryView {
                    attempts,
                    all_exited,
                })
            }
            _ => None,
        };
        let mut ledger_view = self.view(snapshot);
        if interrupted && let Some(active) = &mut ledger_view.active {
            active.recovery_required = true;
        }
        Ok(WorkbenchView {
            ledger: ledger_view,
            document,
            recovery,
            dispatch_active,
            queue: Self::queue_items(&queue_snapshot),
        })
    }

    fn resume_after_recovery(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        // Hold the runtime guard through recovery so a new dispatch cannot
        // start between the inactivity check and the ledger CAS.
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.is_some() {
            return Err("受控执行仍在收尾，请稍后重新核对".into());
        }
        let interrupted = active.owner_id == self.owner_id
            && matches!(
                active.phase,
                Phase::Running | Phase::Verifying | Phase::Pausing
            );
        if active.phase != Phase::RecoveryRequired
            && active.owner_id == self.owner_id
            && !interrupted
        {
            return Err("当前任务不在待核实状态，请先刷新".into());
        }
        let document = store.snapshot()?;
        if document.plan.task_id != task_id
            || document.plan.generation != generation
            || document.plan.project_id != active.project_id
        {
            return Err("任务计划与当前账本不匹配，不能接回".into());
        }
        let assessment = crate::task_relay::assess_recovery(&document);
        if assessment.is_empty()
            || assessment.iter().any(|attempt| {
                attempt.observation != crate::task_relay::RecoveryObservation::Exited
            })
        {
            return Err("旧执行尝试尚未全部确认退出，任务继续待核实".into());
        }
        let ledger = self.ledger()?;
        let revision = if interrupted {
            ledger
                .set_phase(
                    &self.owner_id,
                    task_id,
                    generation,
                    revision,
                    Phase::RecoveryRequired,
                )
                .map_err(|error| error.to_string())?
                .revision
        } else {
            revision
        };
        ledger
            .resume_after_recovery(&self.owner_id, task_id, generation, revision)
            .map_err(|error| error.to_string())?;
        drop(runtime);
        self.workbench()
    }

    /// Revise the saved goal and scope after take-back. Does not dispatch.
    pub(crate) fn revise_recovered_plan(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        goal: &str,
        scope: &str,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if active.owner_id != self.owner_id {
            return Err("任务归属待核实，当前仅可查看".into());
        }
        if active.phase != Phase::RecoveredReserved {
            return Err("只有接回后、尚未再次派发的任务可以修订计划".into());
        }
        let dispatch_active = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?
            .as_ref()
            .is_some_and(|dispatch| {
                dispatch.task_id == active.task_id && dispatch.generation == snapshot.generation
            });
        if dispatch_active {
            return Err("受控执行仍在进行，不能修订计划".into());
        }
        store.revise_plan_text(goal, scope)?;
        let view = self.workbench()?;
        if view
            .ledger
            .active
            .as_ref()
            .is_none_or(|active| active.phase != "recoveredReserved")
        {
            return Err("修订计划不能改变任务阶段".into());
        }
        Ok(view)
    }

    fn release_completed(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
    ) -> Result<WorkbenchView, String> {
        let store = self.document_store(task_id, generation)?;
        let runtime = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?;
        if runtime.is_some() {
            return Err("受控执行仍在运行，不能释放任务占用".into());
        }
        const CHECKER_VERSION: &str = "evidence-gate-v1";
        self.ledger()?
            .release_completed_or_recovered_checked(
                &self.owner_id,
                task_id,
                generation,
                revision,
                |active| {
                    let document = store.snapshot().map_err(|_| LedgerError::DocumentGate)?;
                    if document.plan.task_id != task_id
                        || document.plan.generation != generation
                        || document.plan.project_id != active.project_id
                    {
                        return Err(LedgerError::DocumentGate);
                    }
                    if active.phase == Phase::WaitingInput
                        && !store.evidence_valid_document(&document, CHECKER_VERSION)
                    {
                        return Err(LedgerError::DocumentGate);
                    }
                    let assessment = crate::task_relay::assess_recovery(&document);
                    match active.phase {
                        Phase::WaitingInput => {
                            if assessment.is_empty()
                                || assessment.iter().any(|attempt| {
                                    attempt.observation
                                        != crate::task_relay::RecoveryObservation::Exited
                                })
                            {
                                return Err(LedgerError::DocumentGate);
                            }
                        }
                        Phase::RecoveryRequired => {
                            if assessment.iter().any(|attempt| {
                                matches!(
                                    attempt.observation,
                                    crate::task_relay::RecoveryObservation::Alive
                                        | crate::task_relay::RecoveryObservation::Reused
                                        | crate::task_relay::RecoveryObservation::Unknown
                                )
                            }) {
                                return Err(LedgerError::DocumentGate);
                            }
                        }
                        _ => return Err(LedgerError::CannotRelease),
                    }
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
        drop(runtime);
        self.workbench()
    }

    fn plan_input(
        &self,
        projects: &ProjectStore,
        input: PlanInput,
        task_id: String,
        generation: u64,
    ) -> Result<TaskPlan, String> {
        let project = projects
            .list()?
            .into_iter()
            .find(|item| item.id == input.project_id)
            .ok_or_else(|| "项目未登记，请先选择已有项目".to_string())?;
        let relative = std::path::Path::new(&input.output_dir);
        if relative.is_absolute()
            || relative.components().any(|part| {
                !matches!(
                    part,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            })
        {
            return Err("产物目录须是项目内已有的相对目录".into());
        }
        let root = PathBuf::from(&project.path)
            .canonicalize()
            .map_err(|_| "项目目录不可用".to_string())?;
        if root.to_string_lossy() != project.id {
            return Err("项目真实路径已变化，请重新登记".into());
        }
        let output = root
            .join(relative)
            .canonicalize()
            .map_err(|_| "产物目录必须已经存在".to_string())?;
        if !output.is_dir() || !output.starts_with(&root) {
            return Err("产物目录不能超出项目".into());
        }
        let plan = TaskPlan {
            task_id,
            generation,
            project_id: project.id,
            goal: input.goal,
            owner: input.owner,
            scope: input.scope,
            output_dir: output.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行与提交结果".into(),
                    assignee: "执行 Agent".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "独立验收".into(),
                    assignee: "验收 Agent".into(),
                },
            ],
        };
        crate::task_document::validate_new_plan(&plan)?;
        Ok(plan)
    }

    fn create_task(
        &self,
        projects: &ProjectStore,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let task_id = format!(
            "task-{}-{}",
            self.owner_id,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        // Validate all user input and paths before claiming occupancy.
        let mut plan = self.plan_input(projects, input, task_id, 1)?;
        let ledger = self.ledger()?;
        let snapshot = ledger
            .claim(&plan.task_id, &plan.project_id, &self.owner_id)
            .map_err(|error| error.to_string())?;
        plan.generation = snapshot.generation;
        // Failure retains the reservation; attach_task_plan repairs only a
        // missing document, never silently releases or overwrites an existing one.
        self.document_store(&plan.task_id, plan.generation)?
            .create(plan)?;
        self.workbench()
    }

    pub(crate) fn save_paused_automation(
        &self,
        scheduler: &Scheduler,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        name: &str,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if active.owner_id != self.owner_id {
            return Err("任务归属待核实，当前仅可查看".into());
        }
        let document = store.snapshot()?;
        if let Some(existing) = &document.automation {
            if existing.enabled {
                return Err("已有会自动执行的自动化，不能再绑一个".into());
            }
            return self.workbench();
        }
        let prompt = document.plan.goal.trim();
        if prompt.is_empty() || prompt.starts_with('-') {
            return Err("当前任务目标不能作为暂停的自动化指令".into());
        }
        let saved = scheduler.save(ScheduledTaskDraft {
            name: name.trim().to_string(),
            project_path: document.plan.project_id.clone(),
            tool_id: "claude".into(),
            model: None,
            prompt: prompt.to_string(),
            schedule: ScheduleSpec::Interval { minutes: 60 },
            timeout_minutes: 10,
            enabled: false,
            approval_pending: false,
            source_session_id: None,
        })?;
        if saved.enabled || !saved.runs.is_empty() {
            return Err("暂停的自动化不能处于可执行状态".into());
        }
        store.set_automation(TaskAutomation {
            schedule_id: saved.id,
            name: saved.name,
            enabled: false,
        })?;
        self.workbench()
    }

    /// Run the task's saved schedule once. The recurring flag stays off, the
    /// ledger phase stays put, and this does not write an evidence gate.
    pub(crate) fn run_bound_automation_once(
        &self,
        scheduler: &Scheduler,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        self.allow_reopened_idle_write(active, generation)?;
        if matches!(
            active.phase,
            Phase::Running | Phase::Verifying | Phase::Pausing
        ) {
            return Err("主任务还在执行，不能同时跑自动化".into());
        }
        let dispatch_active = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?
            .as_ref()
            .is_some_and(|dispatch| {
                dispatch.task_id == active.task_id && dispatch.generation == snapshot.generation
            });
        if dispatch_active {
            return Err("主任务还在执行，不能同时跑自动化".into());
        }
        let document = store.snapshot()?;
        let automation = document
            .automation
            .as_ref()
            .ok_or_else(|| "当前任务没有暂停的自动化".to_string())?;
        if automation.enabled {
            return Err("已有会自动执行的自动化，不能再跑一次".into());
        }
        let evidence_before = document.evidence.clone();
        scheduler.run_now(&automation.schedule_id)?;
        let saved = scheduler.list()?;
        let scheduled = saved
            .iter()
            .find(|task| task.id == automation.schedule_id)
            .ok_or_else(|| "暂停的自动化不在调度记录里".to_string())?;
        if scheduled.enabled {
            return Err("这一次运行不能打开定时".into());
        }
        let evidence_after = store.snapshot()?.evidence;
        if evidence_after != evidence_before {
            return Err("运行自动化不能改写证据闸门".into());
        }
        self.workbench()
    }

    /// The owner id marks which process reserved the task. It is not a user
    /// credential. After that process has exited, an idle task can still take
    /// a local note, reply, watch change, or one paused automation run. A task
    /// that is executing, pausing, or waiting for recovery stays view-only,
    /// and a still-living process stays view-only too.
    fn allow_reopened_idle_write(
        &self,
        active: &crate::task_ledger::ActiveTask,
        generation: u64,
    ) -> Result<(), String> {
        if active.owner_id == self.owner_id {
            return Ok(());
        }
        let idle = matches!(
            active.phase,
            Phase::Reserved
                | Phase::RecoveredReserved
                | Phase::WaitingInput
                | Phase::WaitingApproval
        );
        if !idle || !crate::task_ledger::previous_process_exited(&active.owner_id) {
            return Err("任务归属待核实，当前仅可查看".into());
        }
        let dispatch_active = self
            .runtime
            .active
            .lock()
            .map_err(|_| "受控派发状态不可用".to_string())?
            .as_ref()
            .is_some_and(|dispatch| {
                dispatch.task_id == active.task_id && dispatch.generation == generation
            });
        if dispatch_active {
            return Err("任务归属待核实，当前仅可查看".into());
        }
        Ok(())
    }

    pub(crate) fn add_local_note(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        body: &str,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        self.allow_reopened_idle_write(active, generation)?;
        store.add_note(body)?;
        self.workbench()
    }

    pub(crate) fn add_local_reply(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        note_id: &str,
        body: &str,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        self.allow_reopened_idle_write(active, generation)?;
        store.add_reply(note_id, body)?;
        self.workbench()
    }

    pub(crate) fn set_local_watch(
        &self,
        task_id: &str,
        generation: u64,
        expected_revision: u64,
        enabled: bool,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) =
            self.current_store(task_id, generation, expected_revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        self.allow_reopened_idle_write(active, generation)?;
        store.set_watch(enabled)?;
        self.workbench()
    }

    pub(crate) fn current_store(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
        require_owner: bool,
    ) -> Result<(Snapshot, DocumentStore), String> {
        let snapshot = self
            .ledger()?
            .snapshot()
            .map_err(|error| error.to_string())?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if active.task_id != task_id
            || snapshot.generation != generation
            || snapshot.revision != revision
        {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        if require_owner
            && (active.owner_id != self.owner_id || active.phase == Phase::RecoveryRequired)
        {
            return Err("任务归属或执行状态待核实，当前仅可查看".into());
        }
        let store = self.document_store(task_id, generation)?;
        Ok((snapshot, store))
    }

    #[cfg(test)]
    fn enqueue(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        project_id: &str,
        request_id: &str,
        summary: &str,
    ) -> Result<WorkbenchView, String> {
        self.enqueue_with_source(projects, None, task_id, project_id, request_id, summary)
    }

    fn enqueue_with_source(
        &self,
        projects: &ProjectStore,
        source_session_id: Option<&str>,
        task_id: &str,
        project_id: &str,
        request_id: &str,
        summary: &str,
    ) -> Result<WorkbenchView, String> {
        if !projects
            .list()?
            .iter()
            .any(|project| project.id == project_id)
        {
            return Err("项目未登记，请先选择已有项目".to_string());
        }
        self.ledger()?
            .enqueue_with_source(task_id, project_id, request_id, summary, source_session_id)
            .map_err(|error| error.to_string())?;
        self.workbench()
    }

    fn attach_queued_plan(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        request_id: &str,
        expected_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let ledger = self.ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        let expected_item = snapshot
            .queue
            .iter()
            .find(|item| item.task_id == task_id && item.request_id == request_id)
            .cloned()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        if expected_item.project_id != input.project_id {
            return Err("排队任务与计划项目不匹配，不能补全计划".into());
        }
        ledger
            .with_queue_front(expected_revision, &expected_item, |item, generation| {
                let plan = self
                    .plan_input(projects, input, item.task_id.clone(), generation)
                    .map_err(|_| LedgerError::DocumentGate)?;
                self.document_store(&item.task_id, generation)
                    .map_err(|_| LedgerError::DocumentGate)?
                    .create(plan)
                    .map_err(|_| LedgerError::DocumentGate)?;
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        self.workbench()
    }

    fn prepare_and_promote(
        &self,
        projects: &ProjectStore,
        expected_revision: u64,
        input: PlanInput,
    ) -> Result<WorkbenchView, String> {
        let snapshot = self
            .ledger()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        if snapshot.revision != expected_revision {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        let item = snapshot
            .queue
            .first()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        self.attach_queued_plan(
            projects,
            &item.task_id,
            &item.request_id,
            expected_revision,
            input,
        )?;
        let after_plan = self
            .ledger()?
            .queue_snapshot()
            .map_err(|error| error.to_string())?;
        self.promote_next(after_plan.revision)
    }

    fn cancel_queued(
        &self,
        task_id: &str,
        request_id: &str,
        expected_revision: u64,
    ) -> Result<WorkbenchView, String> {
        self.ledger()?
            .cancel_queued(task_id, request_id, expected_revision)
            .map_err(|error| error.to_string())?;
        self.workbench()
    }

    fn promote_next(&self, expected_revision: u64) -> Result<WorkbenchView, String> {
        let ledger = self.ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(|error| error.to_string())?;
        if snapshot.revision != expected_revision {
            return Err("任务代次或版本已变化，请刷新".into());
        }
        let expected_item = snapshot
            .queue
            .first()
            .cloned()
            .ok_or_else(|| "排队任务不存在或已被取消".to_string())?;
        let document_directory = {
            let configured = self
                .path
                .lock()
                .map_err(|_| "任务文档位置不可用".to_string())?;
            configured
                .as_ref()
                .and_then(|path| path.parent())
                .ok_or_else(|| "任务文档位置不可用".to_string())?
                .to_owned()
        };
        ledger
            .promote_next(
                &self.owner_id,
                expected_revision,
                &expected_item,
                |queued, generation| {
                    let store = DocumentStore::at(&document_directory, &queued.task_id, generation)
                        .map_err(|_| LedgerError::DocumentGate)?;
                    let document = store.snapshot().map_err(|_| LedgerError::DocumentGate)?;
                    if document.plan.task_id != queued.task_id
                        || document.plan.project_id != queued.project_id
                        || document.plan.generation != generation
                    {
                        return Err(LedgerError::DocumentGate);
                    }
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
        self.workbench()
    }

    fn recover(
        &self,
        projects: &ProjectStore,
        task_id: &str,
        generation: u64,
        revision: u64,
        release: bool,
    ) -> Result<WorkbenchView, String> {
        let (snapshot, store) = self.current_store(task_id, generation, revision, false)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if !active.phase.is_reserved() {
            return Err("已有派发意图，不能使用未派发预留恢复；占用继续保留".into());
        }
        if store.exists() {
            let document = store.snapshot()?;
            if document.plan.task_id != task_id
                || document.plan.generation != generation
                || document.plan.project_id != active.project_id
                || !document.events.is_empty()
            {
                return Err("计划不匹配或已有执行记录；占用继续保留，需核实".into());
            }
        }
        if !release {
            let project = projects
                .list()?
                .into_iter()
                .find(|p| p.id == active.project_id)
                .ok_or_else(|| "请先重新登记该任务的已有项目，再接管预留".to_string())?;
            if crate::projects::normalize_project_dir(&project.path)?.to_string_lossy()
                != project.id
            {
                return Err("项目真实路径已变化，不能接管".into());
            }
        }
        // OS absence proof and ticket CAS run together under the ledger locks.
        // No process starts here; document/plan versions are left unchanged.
        self.ledger()?
            .recover_reservation(&self.owner_id, task_id, generation, revision, release)
            .map_err(|e| e.to_string())?;
        self.workbench()
    }
}

fn recovery_observation_name(observation: crate::task_relay::RecoveryObservation) -> &'static str {
    match observation {
        crate::task_relay::RecoveryObservation::LaunchUncertain => "launchUncertain",
        crate::task_relay::RecoveryObservation::Exited => "exited",
        crate::task_relay::RecoveryObservation::Alive => "alive",
        crate::task_relay::RecoveryObservation::Reused => "reused",
        crate::task_relay::RecoveryObservation::Unknown => "unknown",
    }
}

#[tauri::command(async)]
pub fn recover_main_task_reservation(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    release: bool,
) -> Result<WorkbenchView, String> {
    state.recover(&projects, &task_id, generation, expected_revision, release)
}

#[tauri::command(async)]
pub fn resume_main_task_after_recovery(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.resume_after_recovery(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn revise_recovered_task_plan(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    goal: String,
    scope: String,
) -> Result<WorkbenchView, String> {
    state.revise_recovered_plan(&task_id, generation, expected_revision, &goal, &scope)
}

#[tauri::command(async)]
pub fn release_completed_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.release_completed(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn workbench_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<WorkbenchView, String> {
    state.workbench()
}

#[tauri::command(async)]
pub fn create_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.create_task(&projects, input)
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // Tauri injects state beside the IPC args.
pub fn enqueue_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    project_id: String,
    request_id: String,
    summary: String,
    source_session_id: Option<String>,
) -> Result<WorkbenchView, String> {
    let source_session_id = source_session_id
        .map(|session_id| {
            let info = sessions
                .session_info(&session_id)
                .map_err(|_| "来源会话不存在或已经结束，不能排队".to_string())?;
            if info.project_path != project_id {
                return Err("来源会话不属于当前项目，不能排队".to_string());
            }
            Ok(info.id)
        })
        .transpose()?;
    state.enqueue_with_source(
        &projects,
        source_session_id.as_deref(),
        &task_id,
        &project_id,
        &request_id,
        &summary,
    )
}

#[tauri::command(async)]
pub fn prepare_and_promote_next_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.prepare_and_promote(&projects, expected_revision, input)
}

#[tauri::command(async)]
pub fn attach_queued_task_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    request_id: String,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.attach_queued_plan(&projects, &task_id, &request_id, expected_revision, input)
}

#[tauri::command(async)]
pub fn cancel_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    request_id: String,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.cancel_queued(&task_id, &request_id, expected_revision)
}

#[tauri::command(async)]
pub fn promote_next_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.promote_next(expected_revision)
}

#[tauri::command(async)]
pub fn set_workbench_workflow(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    workflow: WorkflowSpec,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    store.set_workflow(workflow)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn add_task_note(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    body: String,
) -> Result<WorkbenchView, String> {
    state.add_local_note(&task_id, generation, expected_revision, &body)
}

#[tauri::command(async)]
pub fn add_task_note_reply(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    note_id: String,
    body: String,
) -> Result<WorkbenchView, String> {
    state.add_local_reply(&task_id, generation, expected_revision, &note_id, &body)
}

#[tauri::command(async)]
pub fn set_task_watch(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    enabled: bool,
) -> Result<WorkbenchView, String> {
    state.set_local_watch(&task_id, generation, expected_revision, enabled)
}

#[tauri::command(async)]
pub fn save_paused_task_automation(
    state: tauri::State<'_, TaskLedgerState>,
    scheduler: tauri::State<'_, Scheduler>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    name: String,
) -> Result<WorkbenchView, String> {
    state.save_paused_automation(&scheduler, &task_id, generation, expected_revision, &name)
}

#[tauri::command(async)]
pub fn run_bound_task_automation(
    state: tauri::State<'_, TaskLedgerState>,
    scheduler: tauri::State<'_, Scheduler>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.run_bound_automation_once(&scheduler, &task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn attach_task_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if !active.phase.is_reserved() || active.project_id != input.project_id {
        return Err("仅可为当前未派发任务补全计划".into());
    }
    let plan = state.plan_input(&projects, input, task_id, generation)?;
    store.create(plan)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn reference_task_artifact(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    relative_path: String,
    label: String,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    store.reference(&relative_path, &label)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn associate_task_session(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "CLI 会话不存在或已经结束，不能关联".to_string())?;
    let session = SessionLink {
        id: info.id,
        tool_id: info.tool_id,
        tool_name: info.tool_name,
        project_path: info.project_path,
    };
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if active.project_id != session.project_path {
        return Err("只能关联同一项目下的 CLI 会话".into());
    }
    let document = store.snapshot()?;
    if document.plan.project_id != active.project_id
        || document.plan.task_id != task_id
        || document.plan.generation != generation
    {
        return Err("任务计划与当前账本不匹配，不能关联会话".into());
    }
    // The session may have exited while the ledger and document were being
    // validated. Re-check just before persisting so a stale binding is not
    // written; dispatch still revalidates, but the UI must not show a dead link.
    let live = sessions
        .session_info(&session_id)
        .map_err(|_| "CLI 会话已结束，不能关联".to_string())?;
    if live.id != session.id || live.tool_id != session.tool_id {
        return Err("CLI 会话已变化，请重新关联".into());
    }
    store.associate_session(session)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn reassociate_task_session_after_recovery(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    previous_session_id: String,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "当前 CLI 会话不存在或已结束".to_string())?;
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    state
        .ledger()?
        .while_recovered(
            &state.owner_id,
            &task_id,
            generation,
            expected_revision,
            || -> Result<(), String> {
                if previous_session_id != session_id
                    && sessions.session_info(&previous_session_id).is_ok()
                {
                    return Err("原关联会话仍在运行，请继续使用原会话或先结束它".into());
                }
                store.reassociate_session(
                    &previous_session_id,
                    SessionLink {
                        id: info.id,
                        tool_id: info.tool_id,
                        tool_name: info.tool_name,
                        project_path: info.project_path,
                    },
                )?;
                Ok(())
            },
        )
        .map_err(|error| error.to_string())??;
    state.workbench()
}

#[tauri::command(async)]
pub fn dispatch_controlled_task(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let (ticket, plan, store) = state.prepare_controlled_dispatch(
        &sessions,
        &task_id,
        generation,
        expected_revision,
        &session_id,
    )?;
    state.start_controlled_dispatch(ticket, plan, store)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn request_stop_controlled_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.request_controlled_stop(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn preview_task_artifact(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    artifact_id: String,
) -> Result<ArtifactPreview, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, false)?;
    store.preview(&artifact_id)
}

#[tauri::command(async)]
pub fn task_ledger_initialize(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .initialize()
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn task_ledger_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .snapshot()
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn claim_main_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    project_id: String,
) -> Result<TaskLedgerView, String> {
    state.claim(&projects, &task_id, &project_id)
}

#[tauri::command(async)]
pub fn cancel_main_task_reservation(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .cancel_reservation(&state.owner_id, &task_id, generation, expected_revision)
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::SessionInfo;
    use crate::task_dispatch::{ActiveDispatch, validate_controlled_dispatch};
    use crate::task_ledger::ActiveTask;
    use crate::task_relay::Cli;
    use std::io::Write;

    #[test]
    fn restarted_backend_marks_existing_owner_as_needing_recovery() {
        let state = TaskLedgerState::default();
        let result = state.view(Snapshot {
            revision: 1,
            generation: 1,
            active: Some(ActiveTask {
                task_id: "task-1".to_string(),
                project_id: "project-1".to_string(),
                owner_id: "previous-process".to_string(),
                phase: Phase::Reserved,
            }),
        });
        assert!(result.active.unwrap().recovery_required);
    }

    #[test]
    fn backend_cannot_be_rebound_by_another_window() {
        let state = TaskLedgerState::default();
        let path =
            std::env::temp_dir().join(format!("agentterm-config-test-{}.log", state.owner_id));
        state.configure(path.clone()).unwrap();
        assert!(state.configure(path).is_err());
    }

    #[test]
    fn missing_directory_is_not_created() {
        let state = TaskLedgerState::default();
        let root = std::env::temp_dir().join(format!("agentterm-missing-{}", state.owner_id));
        assert!(state.configure(root.join("ledger.log")).is_err());
        assert!(!root.exists());
    }

    #[test]
    fn unregistered_project_cannot_claim_a_task() {
        let state = TaskLedgerState::default();
        assert_eq!(
            state
                .claim(&ProjectStore::default(), "task", "unknown")
                .unwrap_err(),
            "项目未登记，请先选择已有项目"
        );
    }
    fn configured() -> (TaskLedgerState, ProjectStore, String) {
        let state = TaskLedgerState::default();
        let root = std::env::temp_dir().canonicalize().unwrap();
        let directory = root.join(format!("workbench-command-{}", state.owner_id));
        std::fs::create_dir_all(&directory).unwrap();
        state.configure(directory.join("ledger.log")).unwrap();
        state.ledger().unwrap().initialize().unwrap();
        let projects = ProjectStore::default();
        let project = projects.add(&root.to_string_lossy()).unwrap();
        (state, projects, project.id)
    }
    fn input(project: String) -> PlanInput {
        PlanInput {
            project_id: project,
            goal: "检查草稿".into(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: ".".into(),
        }
    }
    #[test]
    fn create_task_saves_plan_and_refuses_another_task() {
        let (state, projects, project) = configured();
        let view = state
            .create_task(&projects, input(project.clone()))
            .unwrap();
        assert_eq!(view.document.as_ref().unwrap().plan.goal, "检查草稿");
        assert_eq!(view.ledger.active.as_ref().unwrap().phase, "reserved");
        let scheduler = Scheduler::default();
        let schedule_path = std::env::temp_dir().join(format!(
            "agentterm-bind-automation-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        scheduler.configure(schedule_path).unwrap();
        let active = view.ledger.active.as_ref().unwrap();
        let bound = state
            .save_paused_automation(
                &scheduler,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                "暂停核对",
            )
            .unwrap();
        let automation = bound
            .document
            .as_ref()
            .unwrap()
            .automation
            .as_ref()
            .unwrap();
        assert!(!automation.enabled);
        assert!(bound.document.as_ref().unwrap().evidence.is_none());
        assert_eq!(bound.ledger.active.as_ref().unwrap().phase, "reserved");
        let tasks = scheduler.list().unwrap();
        assert_eq!(tasks.len(), 1);
        assert!(!tasks[0].enabled);
        assert!(tasks[0].runs.is_empty());
        assert!(state.create_task(&projects, input(project)).is_err());
        assert_eq!(
            state.workbench().unwrap().document.unwrap().plan.goal,
            "检查草稿"
        );
        let current = state.workbench().unwrap();
        let refused = state.revise_recovered_plan(
            &active.task_id,
            current.ledger.generation,
            current.ledger.revision,
            "修订后的目标只留在这项任务",
            "修订范围不派发",
        );
        assert!(refused.is_err());
        assert_eq!(
            state.workbench().unwrap().document.unwrap().plan.goal,
            "检查草稿"
        );
    }

    fn paused_scheduler() -> (Scheduler, std::path::PathBuf) {
        let scheduler = Scheduler::default();
        let schedule_path = std::env::temp_dir().join(format!(
            "agentterm-run-automation-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        scheduler.configure(schedule_path.clone()).unwrap();
        (scheduler, schedule_path)
    }

    #[test]
    fn a_running_primary_task_blocks_a_scheduled_process() {
        let fresh = TaskLedgerState::default();
        assert_eq!(fresh.schedule_decision(), DueAction::Run);
        let (state, projects, project) = configured();
        let view = state.create_task(&projects, input(project)).unwrap();
        let active = view.ledger.active.as_ref().unwrap();
        assert_eq!(state.schedule_decision(), DueAction::Run);
        assert!(!state.primary_execution_blocks_schedule().unwrap());
        *state.runtime.active.lock().unwrap() = Some(crate::task_dispatch::ActiveDispatch {
            token: 1,
            task_id: active.task_id.clone(),
            generation: view.ledger.generation,
            control: crate::task_process::ProcessControl::new(),
        });
        assert_eq!(state.schedule_decision(), DueAction::Defer);
        assert!(state.primary_execution_blocks_schedule().unwrap());
        *state.runtime.active.lock().unwrap() = None;
        assert_eq!(state.schedule_decision(), DueAction::Run);
        assert!(!state.primary_execution_blocks_schedule().unwrap());
        state
            .ledger()
            .unwrap()
            .set_phase(
                &state.owner_id,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                Phase::Running,
            )
            .unwrap();
        assert_eq!(state.schedule_decision(), DueAction::Defer);
        let broken = configured().0;
        let ledger_path = broken.path.lock().unwrap().clone().unwrap();
        std::fs::write(&ledger_path, b"broken").unwrap();
        assert_eq!(broken.schedule_decision(), DueAction::Hold);
    }

    #[test]
    fn reopened_idle_task_keeps_a_local_note_after_the_previous_process_exits() {
        let (mut state, projects, project) = configured();
        let dead = exited_owner();
        assert!(crate::task_ledger::previous_process_exited(&dead));
        let live = std::mem::replace(&mut state.owner_id, dead.clone());
        let view = state.create_task(&projects, input(project)).unwrap();
        let active = state.ledger().unwrap().snapshot().unwrap().active.unwrap();
        assert_eq!(active.owner_id, dead);
        assert_eq!(active.phase, Phase::Reserved);
        state.owner_id = live;
        let noted = state
            .add_local_note(
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                "这条留言写在重新打开前的画布上",
            )
            .unwrap();
        let document = noted.document.unwrap();
        assert_eq!(document.notes[0].body, "这条留言写在重新打开前的画布上");
        assert!(document.evidence.is_none());
        let replied = state
            .add_local_reply(
                &active.task_id,
                noted.ledger.generation,
                noted.ledger.revision,
                &document.notes[0].id,
                "这条回复写在重新打开后的画布上",
            )
            .unwrap();
        assert!(replied.document.as_ref().unwrap().evidence.is_none());
        assert_eq!(
            replied.document.as_ref().unwrap().notes[0].replies[0].body,
            "这条回复写在重新打开后的画布上"
        );
        let watched = state
            .set_local_watch(
                &active.task_id,
                replied.ledger.generation,
                replied.ledger.revision,
                true,
            )
            .unwrap();
        assert_eq!(
            watched
                .document
                .as_ref()
                .unwrap()
                .watch
                .as_ref()
                .map(|watch| watch.watching),
            Some(true)
        );
        let stopped = state
            .set_local_watch(
                &active.task_id,
                watched.ledger.generation,
                watched.ledger.revision,
                false,
            )
            .unwrap();
        let stopped_document = stopped.document.unwrap();
        assert!(stopped_document.evidence.is_none());
        assert!(stopped_document.watch.is_none());
    }

    #[test]
    fn a_live_previous_process_cannot_take_a_note() {
        let (mut state, projects, project) = configured();
        let live = state.owner_id.clone();
        state.owner_id = format!("{}-1", std::process::id());
        let view = state.create_task(&projects, input(project)).unwrap();
        let active = state.ledger().unwrap().snapshot().unwrap().active.unwrap();
        assert!(!crate::task_ledger::previous_process_exited(
            &active.owner_id
        ));
        state.owner_id = live;
        let refused = state.add_local_note(
            &active.task_id,
            view.ledger.generation,
            view.ledger.revision,
            "不该写下",
        );
        assert_eq!(refused.unwrap_err(), "任务归属待核实，当前仅可查看");
        assert!(
            state
                .workbench()
                .unwrap()
                .document
                .unwrap()
                .notes
                .is_empty()
        );
    }

    #[test]
    fn an_exited_process_still_cannot_write_while_the_task_is_running() {
        let (mut state, projects, project) = configured();
        let dead = exited_owner();
        let live = std::mem::replace(&mut state.owner_id, dead.clone());
        let view = state.create_task(&projects, input(project)).unwrap();
        let active = state.ledger().unwrap().snapshot().unwrap().active.unwrap();
        let running = state
            .ledger()
            .unwrap()
            .set_phase(
                &dead,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                Phase::Running,
            )
            .unwrap();
        state.owner_id = live;
        let refused = state.add_local_note(
            &active.task_id,
            running.generation,
            running.revision,
            "执行中不能记",
        );
        assert_eq!(refused.unwrap_err(), "任务归属待核实，当前仅可查看");
        assert!(
            state
                .workbench()
                .unwrap()
                .document
                .unwrap()
                .notes
                .is_empty()
        );
    }

    #[test]
    fn an_exited_process_still_cannot_write_while_dispatch_is_active() {
        let (mut state, projects, project) = configured();
        let dead = exited_owner();
        let live = std::mem::replace(&mut state.owner_id, dead);
        let view = state.create_task(&projects, input(project)).unwrap();
        let active = state.ledger().unwrap().snapshot().unwrap().active.unwrap();
        state.owner_id = live;
        *state.runtime.active.lock().unwrap() = Some(ActiveDispatch {
            token: 1,
            task_id: active.task_id.clone(),
            generation: view.ledger.generation,
            control: crate::task_process::ProcessControl::new(),
        });
        let refused = state.add_local_note(
            &active.task_id,
            view.ledger.generation,
            view.ledger.revision,
            "派发中不能记",
        );
        assert_eq!(refused.unwrap_err(), "任务归属待核实，当前仅可查看");
    }

    #[test]
    fn reopened_idle_task_can_run_a_paused_automation_once() {
        let (mut state, projects, project) = configured();
        let dead = exited_owner();
        let live = std::mem::replace(&mut state.owner_id, dead);
        let view = state.create_task(&projects, input(project)).unwrap();
        let (scheduler, _path) = paused_scheduler();
        let active = state.ledger().unwrap().snapshot().unwrap().active.unwrap();
        let bound = state
            .save_paused_automation(
                &scheduler,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                "暂停核对",
            )
            .unwrap();
        state.owner_id = live;
        let started = state
            .run_bound_automation_once(
                &scheduler,
                &active.task_id,
                bound.ledger.generation,
                bound.ledger.revision,
            )
            .unwrap();
        assert!(started.document.as_ref().unwrap().evidence.is_none());
        assert!(
            !started
                .document
                .as_ref()
                .unwrap()
                .automation
                .as_ref()
                .unwrap()
                .enabled
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut recorded = false;
        while std::time::Instant::now() < deadline {
            let tasks = scheduler.list().unwrap();
            assert!(!tasks[0].enabled);
            if !tasks[0].runs.is_empty() {
                recorded = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(recorded);
        assert!(
            state
                .workbench()
                .unwrap()
                .document
                .unwrap()
                .evidence
                .is_none()
        );
    }

    #[test]
    fn bound_automation_refuses_while_the_main_task_is_running() {
        let (state, projects, project) = configured();
        let view = state
            .create_task(&projects, input(project.clone()))
            .unwrap();
        let (scheduler, _path) = paused_scheduler();
        let active = view.ledger.active.as_ref().unwrap();
        let bound = state
            .save_paused_automation(
                &scheduler,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                "暂停核对",
            )
            .unwrap();
        let running = state
            .ledger()
            .unwrap()
            .set_phase(
                &state.owner_id,
                &active.task_id,
                bound.ledger.generation,
                bound.ledger.revision,
                Phase::Running,
            )
            .unwrap();
        let refused = state.run_bound_automation_once(
            &scheduler,
            &active.task_id,
            running.generation,
            running.revision,
        );
        assert!(refused.is_err());
        let tasks = scheduler.list().unwrap();
        assert_eq!(tasks.len(), 1);
        assert!(!tasks[0].enabled);
        assert!(tasks[0].runs.is_empty());
        assert!(
            state
                .workbench()
                .unwrap()
                .document
                .unwrap()
                .evidence
                .is_none()
        );
    }

    #[test]
    fn bound_automation_records_one_run_and_stays_disabled() {
        let (state, projects, project) = configured();
        let view = state.create_task(&projects, input(project)).unwrap();
        let (scheduler, _path) = paused_scheduler();
        let active = view.ledger.active.as_ref().unwrap();
        let bound = state
            .save_paused_automation(
                &scheduler,
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                "暂停核对",
            )
            .unwrap();
        let started = state
            .run_bound_automation_once(
                &scheduler,
                &active.task_id,
                bound.ledger.generation,
                bound.ledger.revision,
            )
            .unwrap();
        assert_eq!(started.ledger.active.as_ref().unwrap().phase, "reserved");
        assert!(started.document.as_ref().unwrap().evidence.is_none());
        assert!(
            !started
                .document
                .as_ref()
                .unwrap()
                .automation
                .as_ref()
                .unwrap()
                .enabled
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut recorded = None;
        while std::time::Instant::now() < deadline {
            let tasks = scheduler.list().unwrap();
            assert!(!tasks[0].enabled);
            if !tasks[0].runs.is_empty() {
                recorded = Some(tasks[0].runs[0].clone());
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let run = recorded.expect("调度器没有记下这一次运行");
        assert_eq!(run.status, "失败");
        assert!(run.output.contains("未安装"));
        assert!(run.exit_code.is_none());
        let after = state.workbench().unwrap();
        assert_eq!(after.ledger.active.as_ref().unwrap().phase, "reserved");
        assert!(after.document.unwrap().evidence.is_none());
        assert!(!scheduler.list().unwrap()[0].enabled);
    }

    #[test]
    fn queued_plan_attach_allows_explicit_promotion_without_starting_cli() {
        let (state, projects, project) = configured();
        let task_id = "queued-task";
        state
            .enqueue(&projects, task_id, &project, "request-1", "queued")
            .unwrap();
        let view = state
            .prepare_and_promote(&projects, 1, input(project.clone()))
            .unwrap();
        assert_eq!(view.ledger.active.as_ref().unwrap().task_id, task_id);
        assert_eq!(view.ledger.active.as_ref().unwrap().phase, "reserved");
        assert!(!view.dispatch_active);
        assert!(view.document.is_some());
    }

    #[test]
    fn queued_prepare_rejects_stale_revision_without_creating_document() {
        let (state, projects, project) = configured();
        state
            .enqueue(&projects, "queued-task", &project, "request-1", "queued")
            .unwrap();
        let before = state.ledger().unwrap().queue_snapshot().unwrap();
        assert!(
            state
                .prepare_and_promote(&projects, before.revision - 1, input(project))
                .is_err()
        );
        assert!(!state.document_store("queued-task", 1).unwrap().exists());
        assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
    }

    #[test]
    fn queued_prepare_is_idempotent_for_the_same_plan_after_retry() {
        let (state, projects, project) = configured();
        state
            .enqueue(&projects, "queued-task", &project, "request-1", "queued")
            .unwrap();
        let plan = input(project.clone());
        let first = state
            .attach_queued_plan(&projects, "queued-task", "request-1", 1, plan)
            .unwrap();
        let revision = first.ledger.revision;
        let second = state.attach_queued_plan(
            &projects,
            "queued-task",
            "request-1",
            revision,
            input(project),
        );
        assert!(second.is_ok());
        assert_eq!(second.unwrap().ledger.revision, revision);
    }

    #[test]
    fn queued_promotion_requires_a_matching_task_document() {
        let (state, projects, project) = configured();
        let task_id = "queued-task";
        state
            .enqueue(&projects, task_id, &project, "request-1", "queued")
            .unwrap();
        let before = state.ledger().unwrap().queue_snapshot().unwrap();
        let bytes = std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap();
        assert!(state.promote_next(before.revision).is_err());
        assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
        assert_eq!(
            std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap(),
            bytes
        );
    }

    #[test]
    fn queued_promotion_accepts_a_matching_document_and_binds_new_generation() {
        let (state, projects, project) = configured();
        let task_id = "queued-task";
        state
            .enqueue(&projects, task_id, &project, "request-1", "queued")
            .unwrap();
        let plan = state
            .plan_input(&projects, input(project.clone()), task_id.into(), 1)
            .unwrap();
        state
            .document_store(task_id, 1)
            .unwrap()
            .create(plan)
            .unwrap();

        let view = state.promote_next(1).unwrap();
        let active = view.ledger.active.unwrap();
        assert_eq!(active.task_id, task_id);
        assert_eq!(view.ledger.generation, 1);
        assert_eq!(view.document.unwrap().plan.generation, 1);
    }

    #[test]
    fn queued_promotion_rejects_document_identity_generation_and_checksum_damage() {
        for damage in ["task", "generation", "checksum"] {
            let (state, projects, project) = configured();
            let task_id = "queued-task";
            state
                .enqueue(&projects, task_id, &project, "request-1", "queued")
                .unwrap();
            let mut plan = state
                .plan_input(&projects, input(project.clone()), task_id.into(), 1)
                .unwrap();
            if damage == "task" {
                plan.task_id = "different-task".into();
            } else if damage == "generation" {
                plan.generation = 2;
            }
            let store = state.document_store(task_id, 1).unwrap();
            store.create(plan).unwrap();
            if damage == "checksum" {
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(store.path_for_test())
                    .unwrap()
                    .write_all(b"broken")
                    .unwrap();
            }
            let before = state.ledger().unwrap().queue_snapshot().unwrap();
            let bytes = std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap();
            assert!(state.promote_next(before.revision).is_err());
            assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
            assert_eq!(
                std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap(),
                bytes
            );
        }
    }

    #[test]
    fn invalid_plan_or_output_directory_does_not_claim_occupancy() {
        let (state, projects, project) = configured();
        let mut request = input(project.clone());
        request.goal = "".into();
        assert!(state.create_task(&projects, request).is_err());
        let mut request = input(project);
        request.output_dir = "../outside".into();
        assert!(state.create_task(&projects, request).is_err());
        assert!(state.ledger().unwrap().snapshot().unwrap().active.is_none());
    }
    #[test]
    fn restart_can_read_metadata_but_cannot_write_with_old_owner() {
        let (state, projects, project) = configured();
        let view = state.create_task(&projects, input(project)).unwrap();
        let restarted = TaskLedgerState::default();
        restarted
            .configure(state.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let recovered = restarted.workbench().unwrap();
        assert!(recovered.ledger.active.as_ref().unwrap().recovery_required);
        let active = view.ledger.active.unwrap();
        assert!(
            restarted
                .current_store(
                    &active.task_id,
                    view.ledger.generation,
                    view.ledger.revision,
                    true
                )
                .is_err()
        );
        assert!(
            restarted
                .current_store(
                    &active.task_id,
                    view.ledger.generation,
                    view.ledger.revision,
                    false
                )
                .is_ok()
        );
        assert!(
            state
                .current_store(
                    &active.task_id,
                    view.ledger.generation,
                    view.ledger.revision + 1,
                    true
                )
                .is_err()
        );
    }

    fn exited_owner() -> String {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(child.wait().unwrap().success());
        format!("{pid}-1")
    }

    #[test]
    fn restart_recovery_preserves_plan_and_rejects_old_tickets() {
        let (mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        let new = TaskLedgerState::default();
        new.configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let recovered = new.recover(&projects, &task, 1, 1, false).unwrap();
        assert_eq!(recovered.document, view.document);
        assert_eq!(recovered.ledger.revision, 2);
        let active = recovered.ledger.active.unwrap();
        assert!(!active.recovery_required);
        assert_eq!(active.phase, "recoveredReserved");
        assert!(old.current_store(&task, 1, 1, true).is_err());
        assert!(old.current_store(&task, 1, 2, true).is_err());
        assert!(new.recover(&projects, &task, 1, 1, true).is_err());
        new.ledger()
            .unwrap()
            .cancel_reservation(&new.owner_id, &task, 1, 2)
            .unwrap();
        assert!(new.workbench().unwrap().ledger.active.is_none());
    }

    #[test]
    fn live_owner_unknown_identity_and_dispatched_tasks_stay_occupied() {
        for owner in [format!("{}-1", std::process::id()), "legacy-unknown".into()] {
            let (mut old, projects, project) = configured();
            old.owner_id = owner;
            let view = old.create_task(&projects, input(project)).unwrap();
            let task = view.ledger.active.unwrap().task_id;
            let new = TaskLedgerState::default();
            new.configure(old.path.lock().unwrap().clone().unwrap())
                .unwrap();
            assert!(new.recover(&projects, &task, 1, 1, false).is_err());
            assert!(new.recover(&projects, &task, 1, 1, true).is_err());
            assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 1);
            old.ledger()
                .unwrap()
                .set_phase(&old.owner_id, &task, 1, 1, Phase::Running)
                .unwrap();
            assert!(new.recover(&projects, &task, 1, 2, true).is_err());
        }
    }

    #[test]
    fn recovery_needs_registered_project_but_release_does_not_remove_documents() {
        let (mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        let new = TaskLedgerState::default();
        new.configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let empty = ProjectStore::default();
        assert!(
            new.recover(&empty, &task, 1, 1, false)
                .unwrap_err()
                .contains("重新登记")
        );
        let released = new.recover(&empty, &task, 1, 1, true).unwrap();
        assert!(released.ledger.active.is_none());
        assert_eq!(
            old.document_store(&task, 1).unwrap().snapshot().unwrap(),
            view.document.unwrap()
        );
    }

    #[test]
    fn a_document_execution_event_blocks_reservation_recovery() {
        let (mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        old.document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                started_at_ms: None,
                finished_at_ms: None,
                process_identity: None,
                stop: None,
            })
            .unwrap();
        let new = TaskLedgerState::default();
        new.configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        assert!(
            new.recover(&projects, &task, 1, 1, true)
                .unwrap_err()
                .contains("执行记录")
        );
        assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 1);
    }

    #[test]
    fn dispatched_recovery_exposes_process_evidence_without_releasing_occupancy() {
        let (state, projects, project) = configured();
        let view = state.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.as_ref().unwrap().task_id.clone();
        state
            .ledger()
            .unwrap()
            .set_phase(&state.owner_id, &task, 1, 1, Phase::RecoveryRequired)
            .unwrap();
        state
            .document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                started_at_ms: None,
                finished_at_ms: None,
                process_identity: None,
                stop: None,
            })
            .unwrap();

        let current = state.workbench().unwrap();
        let recovery = current.recovery.unwrap();
        assert_eq!(recovery.attempts[0].observation, "launchUncertain");
        assert!(!recovery.all_exited);
        assert_eq!(current.ledger.active.unwrap().phase, "recoveryRequired");
        assert!(state.resume_after_recovery(&task, 1, 2).is_err());
    }

    #[test]
    fn idle_dispatch_exposes_and_recovers_same_owner_interruption() {
        for phase in [Phase::Running, Phase::Verifying, Phase::Pausing] {
            let (state, projects, project) = configured();
            let view = state.create_task(&projects, input(project)).unwrap();
            let task = view.ledger.active.unwrap().task_id;
            let ledger = state.ledger().unwrap();
            ledger
                .set_phase(&state.owner_id, &task, 1, 1, phase)
                .unwrap();
            let pid = exited_owner().split('-').next().unwrap().parse().unwrap();
            state
                .document_store(&task, 1)
                .unwrap()
                .record(crate::task_document::AttemptEvent {
                    id: "1:2:0:start".into(),
                    sequence: 4,
                    attempt_id: "1:2:0".into(),
                    step_id: "worker".into(),
                    state: crate::task_document::AttemptState::Running,
                    summary: "intent".into(),
                    started_at_ms: None,
                    finished_at_ms: None,
                    process_identity: Some(crate::task_document::ProcessIdentity {
                        pid,
                        executable: "fixture".into(),
                        start_token: None,
                    }),
                    stop: None,
                })
                .unwrap();

            // An active relay must not be mistaken for an interrupted one.
            *state.runtime.active.lock().unwrap() = Some(ActiveDispatch {
                token: 1,
                task_id: task.clone(),
                generation: 1,
                control: crate::task_process::ProcessControl::new(),
            });
            let running = state.workbench().unwrap();
            assert!(running.dispatch_active);
            assert!(!running.ledger.active.unwrap().recovery_required);
            assert!(running.recovery.is_none());
            assert!(state.resume_after_recovery(&task, 1, 2).is_err());
            *state.runtime.active.lock().unwrap() = None;

            let before = ledger.snapshot().unwrap();
            let interrupted = state.workbench().unwrap();
            assert!(!interrupted.dispatch_active);
            assert!(interrupted.ledger.active.unwrap().recovery_required);
            assert!(interrupted.recovery.unwrap().all_exited);
            assert_eq!(ledger.snapshot().unwrap(), before);
            let resumed = state.resume_after_recovery(&task, 1, 2).unwrap();
            assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
            assert_eq!(resumed.ledger.revision, 4);
            assert!(state.resume_after_recovery(&task, 1, 2).is_err());
        }
    }

    #[test]
    fn idle_dispatch_with_unconfirmed_launch_remains_occupied() {
        let (state, projects, project) = configured();
        let view = state.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        let ledger = state.ledger().unwrap();
        ledger
            .set_phase(&state.owner_id, &task, 1, 1, Phase::Pausing)
            .unwrap();
        state
            .document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                started_at_ms: None,
                finished_at_ms: None,
                process_identity: None,
                stop: None,
            })
            .unwrap();
        let before = ledger.snapshot().unwrap();
        assert!(!state.workbench().unwrap().recovery.unwrap().all_exited);
        assert!(state.resume_after_recovery(&task, 1, 2).is_err());
        assert_eq!(ledger.snapshot().unwrap(), before);
    }

    #[test]
    fn restart_during_running_exposes_recovery_without_rewriting_the_ledger() {
        let (mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        old.ledger()
            .unwrap()
            .set_phase(&old.owner_id, &task, 1, 1, Phase::Running)
            .unwrap();
        old.document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                started_at_ms: None,
                finished_at_ms: None,
                process_identity: None,
                stop: None,
            })
            .unwrap();
        let restarted = TaskLedgerState::default();
        restarted
            .configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let current = restarted.workbench().unwrap();
        assert!(current.ledger.active.unwrap().recovery_required);
        let recovery = current
            .recovery
            .expect("crashed running tasks need a recovery assessment");
        assert_eq!(recovery.attempts[0].observation, "launchUncertain");
        assert!(!recovery.all_exited);
        assert!(restarted.resume_after_recovery(&task, 1, 2).is_err());
        assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 2);
    }

    #[test]
    fn dispatched_recovery_can_be_reclaimed_once_all_old_attempts_exited() {
        let (mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.as_ref().unwrap().task_id.clone();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        old.ledger()
            .unwrap()
            .set_phase(&old.owner_id, &task, 1, 1, Phase::RecoveryRequired)
            .unwrap();
        old.document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                started_at_ms: None,
                finished_at_ms: None,
                process_identity: Some(crate::task_document::ProcessIdentity {
                    pid,
                    executable: std::env::current_exe().unwrap().to_string_lossy().into(),
                    start_token: None,
                }),
                stop: None,
            })
            .unwrap();
        let recovered = TaskLedgerState::default();
        recovered
            .configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let current = recovered.workbench().unwrap();
        assert!(current.recovery.unwrap().all_exited);
        let resumed = recovered.resume_after_recovery(&task, 1, 2).unwrap();
        assert_eq!(resumed.ledger.revision, 3);
        assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
        assert!(recovered.resume_after_recovery(&task, 1, 2).is_err());
    }

    #[test]
    fn crashed_coordinator_can_be_reclaimed_from_running_verifying_or_pausing() {
        for phase in [
            Phase::Running,
            Phase::Verifying,
            Phase::Pausing,
            Phase::WaitingInput,
        ] {
            let (mut old, projects, project) = configured();
            old.owner_id = exited_owner();
            let view = old.create_task(&projects, input(project)).unwrap();
            let task = view.ledger.active.unwrap().task_id;
            old.ledger()
                .unwrap()
                .set_phase(&old.owner_id, &task, 1, 1, phase)
                .unwrap();
            let pid = old.owner_id.split('-').next().unwrap().parse().unwrap();
            let store = old.document_store(&task, 1).unwrap();
            store
                .record(crate::task_document::AttemptEvent {
                    id: "1:2:0:start".into(),
                    sequence: 4,
                    attempt_id: "1:2:0".into(),
                    step_id: "worker".into(),
                    state: crate::task_document::AttemptState::Running,
                    summary: "intent".into(),
                    started_at_ms: None,
                    finished_at_ms: None,
                    process_identity: Some(crate::task_document::ProcessIdentity {
                        pid,
                        executable: "fixture".into(),
                        start_token: None,
                    }),
                    stop: None,
                })
                .unwrap();
            let before = store.snapshot().unwrap();
            let restarted = TaskLedgerState::default();
            restarted
                .configure(old.path.lock().unwrap().clone().unwrap())
                .unwrap();
            assert!(restarted.workbench().unwrap().recovery.unwrap().all_exited);
            let resumed = restarted.resume_after_recovery(&task, 1, 2).unwrap();
            assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
            assert_eq!(resumed.ledger.revision, 3);
            assert_eq!(store.snapshot().unwrap(), before);
            assert!(
                old.ledger()
                    .unwrap()
                    .set_phase(&old.owner_id, &task, 1, 2, Phase::Running)
                    .is_err()
            );
            assert!(restarted.resume_after_recovery(&task, 1, 2).is_err());
        }
    }

    fn controlled_dispatch_fixture(link: Option<SessionLink>) -> (Snapshot, Document, SessionInfo) {
        let project = std::env::temp_dir().canonicalize().unwrap();
        let project_path = project.to_string_lossy().into_owned();
        (
            Snapshot {
                revision: 2,
                generation: 1,
                active: Some(ActiveTask {
                    task_id: "task-controlled".into(),
                    project_id: project_path.clone(),
                    owner_id: "owner".into(),
                    phase: Phase::Reserved,
                }),
            },
            Document {
                revision: 1,
                plan: TaskPlan {
                    task_id: "task-controlled".into(),
                    generation: 1,
                    project_id: project_path.clone(),
                    goal: "核对本地材料".into(),
                    owner: "owner".into(),
                    scope: "只读".into(),
                    output_dir: project_path.clone(),
                    steps: vec![
                        Step {
                            id: "worker".into(),
                            title: "Worker".into(),
                            assignee: "worker".into(),
                        },
                        Step {
                            id: "reviewer".into(),
                            title: "Reviewer".into(),
                            assignee: "reviewer".into(),
                        },
                    ],
                },
                workflow: None,
                events: vec![],
                artifacts: vec![],
                evidence: None,
                session_link: link,
                session_link_history: Vec::new(),
                notes: Vec::new(),
                watch: None,
                automation: None,
            },
            SessionInfo {
                id: "session-controlled".into(),
                tool_id: "claude".into(),
                tool_name: "Claude Code".into(),
                project_path,
                title: None,
                cli_session_id: None,
            },
        )
    }

    #[test]
    fn controlled_dispatch_requires_a_matching_live_session_link() {
        let (snapshot, document, info) = controlled_dispatch_fixture(None);
        let error = validate_controlled_dispatch(
            &snapshot,
            &document,
            &info,
            &info.id,
            "task-controlled",
            1,
            2,
        )
        .unwrap_err();
        assert!(error.contains("关联"));

        let link = SessionLink {
            id: info.id.clone(),
            tool_id: info.tool_id.clone(),
            tool_name: info.tool_name.clone(),
            project_path: info.project_path.clone(),
        };
        let (snapshot, document, info) = controlled_dispatch_fixture(Some(link));
        assert_eq!(
            validate_controlled_dispatch(
                &snapshot,
                &document,
                &info,
                &info.id,
                "task-controlled",
                1,
                2,
            )
            .unwrap(),
            Cli::Claude
        );
    }

    #[test]
    fn controlled_dispatch_rejects_stale_revision_cross_project_and_unsupported_tool() {
        let link = SessionLink {
            id: "session-controlled".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into(),
        };
        let (mut snapshot, document, info) = controlled_dispatch_fixture(Some(link));
        assert!(
            validate_controlled_dispatch(
                &snapshot,
                &document,
                &info,
                &info.id,
                "task-controlled",
                1,
                1,
            )
            .unwrap_err()
            .contains("版本")
        );

        snapshot.revision = 2;
        let mut other = info.clone();
        other.project_path = "C:\\other-project".into();
        assert!(
            validate_controlled_dispatch(
                &snapshot,
                &document,
                &other,
                &other.id,
                "task-controlled",
                1,
                2,
            )
            .unwrap_err()
            .contains("所属项目")
        );

        let mut unsupported = info;
        unsupported.tool_id = "codex".into();
        unsupported.tool_name = "Codex".into();
        let mut unsupported_document = document;
        unsupported_document.session_link.as_mut().unwrap().tool_id = "codex".into();
        unsupported_document
            .session_link
            .as_mut()
            .unwrap()
            .tool_name = "Codex".into();
        assert!(
            validate_controlled_dispatch(
                &snapshot,
                &unsupported_document,
                &unsupported,
                &unsupported.id,
                "task-controlled",
                1,
                2,
            )
            .unwrap_err()
            .contains("暂不支持")
        );
    }
}
