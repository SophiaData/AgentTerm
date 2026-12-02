use super::{
    agents, discussion,
    external::{self, Sources},
    intake,
    model::*,
    run_trace, workspace,
};
use crate::{
    projects::ProjectStore,
    task_commands::TaskLedgerState,
    task_ledger::{Ledger, LedgerError, Phase, Snapshot},
    task_process::{ProcessError, ProcessObservation, observe_process},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_RECEIPT: u64 = 4096;

pub(super) struct Engine<'a> {
    pub root: &'a Path,
    pub path: &'a Path,
    pub config: &'a Config,
    pub project: &'a Path,
    pub projects: &'a ProjectStore,
    pub state: &'a TaskLedgerState,
    pub now: &'a dyn Fn() -> DateTime<Utc>,
    pub stopping: &'a dyn Fn() -> bool,
    pub changed: &'a dyn Fn(),
    #[cfg(test)]
    pub after_test_receipt: &'a dyn Fn() -> Result<(), String>,
}

impl Engine<'_> {
    pub(super) fn active_window(&self) -> bool {
        !(self.stopping)() && scan_slot((self.now)()).is_some()
    }

    fn verify_reservation(&self, snapshot: &Snapshot, task: &Task) -> Result<(), String> {
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if snapshot.active.as_ref().is_none_or(|active| {
            active.task_id != task.id() || active.project_id != flow.project_id
        }) || (flow.generation != 0 && snapshot.generation != flow.generation)
        {
            return Err("任务与占用账本不一致，保留原执行状态".into());
        }
        Ok(())
    }

    fn save(&self, task: &mut Task) -> Result<(), String> {
        self.save_record(task, false)
    }

    fn save_record(&self, task: &mut Task, record_artifacts: bool) -> Result<(), String> {
        if let Some(flow) = &mut task.flow {
            flow.revision += 1;
        }
        transact(self.path, |db| {
            db.tasks.insert(task.source.id.clone(), task.clone());
            Ok(())
        })?;
        if record_artifacts {
            run_trace::artifacts(self.root, self.config, task, (self.now)());
        }
        (self.changed)();
        Ok(())
    }

    pub(super) fn api<'a>(&'a self, cancel: &'a dyn Fn() -> bool) -> Sources<'a> {
        Sources {
            config: self.config,
            cwd: self.project,
            cancelled: cancel,
        }
    }

    pub(super) fn cycle(&self, slot: i64) -> Result<(), String> {
        if !self.active_window() || scan_slot((self.now)()) != Some(slot) {
            return Ok(());
        }
        let binding = self.config.identity()?;
        let db = load_db(self.path)?;
        if db.binding != binding {
            if !db.tasks.is_empty() {
                return Err("接单来源、负责人或 Issue 仓库与原记录不一致".into());
            }
            transact(self.path, |db| {
                db.binding.clone_from(&binding);
                db.executor_id = None;
                db.scanned_slot = None;
                db.intake_scope.clear();
                db.reconciled_scan_at = None;
                Ok(())
            })?;
        }
        let mut scan_error = None;
        let scope = self.config.intake_scope()?;
        let mut scan_ready = !db.needs_scan(slot) && db.intake_scope == scope;
        let scan = intake::read_scan(&self.root.join(SCAN_FILE))?;
        if let Some(snapshot) =
            scan.filter(|scan| scan.valid_for(&db, &binding, &scope, slot) && !scan.reconciled(&db))
        {
            let scan_cancelled = || !self.active_window() || scan_slot((self.now)()) != Some(slot);
            let api = self.api(&scan_cancelled);
            scan_error = intake::reconcile(self.path, &api, snapshot).err();
            scan_ready = scan_error.is_none();
        }
        if !self.active_window() || scan_slot((self.now)()) != Some(slot) {
            return Ok(());
        }
        let cancelled = || !self.active_window();
        let api = self.api(&cancelled);
        self.progress(&api, scan_ready)
            .and(scan_error.map_or(Ok(()), Err))
    }

    pub(super) fn progress(&self, api: &Sources<'_>, allow_claim: bool) -> Result<(), String> {
        let ledger = self.state.ledger()?;
        let snapshot = match ledger.snapshot() {
            Ok(snapshot) => snapshot,
            Err(LedgerError::NotInitialized) => ledger.initialize().map_err(ledger_error)?,
            Err(error) => return Err(ledger_error(error)),
        };
        let db = load_db(self.path)?;
        match &snapshot.active {
            Some(active) if active.task_id.starts_with(PREFIX) => {
                let id = active.task_id.strip_prefix(PREFIX).unwrap_or_default();
                let mut task = db
                    .tasks
                    .get(id)
                    .cloned()
                    .ok_or("占用账本的接单记录缺失，需核实")?;
                self.advance(&ledger, snapshot, &mut task)
            }
            Some(_) => Ok(()),
            None if !allow_claim => Ok(()),
            None => {
                // A reserved workflow losing its slot must never be recast as
                // a new job. Keep the original state visible for reconciliation.
                if db.tasks.values().any(|task| {
                    task.flow.as_ref().is_some_and(|flow| {
                        flow.generation > 0
                            && !matches!(flow.stage, Stage::Released | Stage::Abandoned)
                    })
                }) {
                    return Err("现有交付任务的账本占用丢失，需核实后再接单".into());
                }
                if let Some(mut task) = db.tasks.into_values().find(|task| {
                    task.eligible
                        && task.issue().is_ok()
                        && task.flow.as_ref().is_none_or(|flow| flow.generation == 0)
                        && !matches!(
                            task.flow.as_ref().map(|flow| &flow.stage),
                            Some(Stage::Released | Stage::Abandoned)
                        )
                }) {
                    self.claim(&ledger, &mut task, api)?;
                }
                Ok(())
            }
        }
    }

    fn claim(&self, ledger: &Ledger, task: &mut Task, api: &Sources<'_>) -> Result<(), String> {
        let identity = api.identity()?;
        if load_db(self.path)?.executor_id.as_ref() != Some(&identity.user_id) {
            return Err("Teambition 登录身份与接单记录不一致".into());
        }
        let Some(source) = api.source(&task.source.id, &identity)? else {
            task.eligible = false;
            return self.save(task);
        };
        if json_digest(&source)? != json_digest(&task.source)? {
            intake::refresh_source(task, source)?;
            self.save(task)?;
        }
        api.verify_issue(task)?;
        let previous = task.flow.as_ref().map(|flow| flow.project_id.as_str());
        let registration = crate::project_context::registered_execution_project(
            self.projects,
            self.project,
            previous,
        )?;
        if task.flow.is_none() {
            task.flow = Some(intake::initialize_task(
                self.config.data_dir.as_deref().unwrap_or(self.root),
                self.config,
                self.project,
                registration.id,
                task,
            )?);
            self.save(task)?;
        }
        if !self.active_window() {
            return Ok(());
        }
        let project_id = &task.flow.as_ref().ok_or("缺少接单流程")?.project_id;
        match ledger.claim(&task.id(), project_id, &self.state.owner_id) {
            Ok(snapshot) => {
                task.flow.as_mut().ok_or("缺少接单流程")?.generation = snapshot.generation;
                self.save(task)
            }
            Err(LedgerError::Occupied) => Ok(()),
            Err(error) => Err(ledger_error(error)),
        }
    }

    fn reown(&self, ledger: &Ledger, snapshot: Snapshot, task: &Task) -> Result<Snapshot, String> {
        let cancelled = || !self.active_window();
        let api = self.api(&cancelled);
        self.reown_with(ledger, snapshot, task, &api)
    }

    pub(super) fn reown_with(
        &self,
        ledger: &Ledger,
        snapshot: Snapshot,
        task: &Task,
        api: &Sources<'_>,
    ) -> Result<Snapshot, String> {
        self.verify_reservation(&snapshot, task)?;
        let active = snapshot.active.as_ref().ok_or("主任务占用不存在")?;
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if active.owner_id == self.state.owner_id {
            return Ok(snapshot);
        }
        intake::verify_link(api, task)?;
        if flow.worktree.exists() {
            workspace::symbolic_head(flow, &task.id())?;
        }
        if active.phase.is_reserved() {
            ledger
                .recover_reservation(
                    &self.state.owner_id,
                    &task.id(),
                    snapshot.generation,
                    snapshot.revision,
                    false,
                )
                .map_err(ledger_error)
        } else {
            ledger
                .resume_after_recovery(
                    &self.state.owner_id,
                    &task.id(),
                    snapshot.generation,
                    snapshot.revision,
                )
                .map_err(ledger_error)
        }
    }

    fn advance(
        &self,
        ledger: &Ledger,
        mut snapshot: Snapshot,
        task: &mut Task,
    ) -> Result<(), String> {
        self.verify_reservation(&snapshot, task)?;
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if matches!(flow.stage, Stage::Released | Stage::Abandoned) {
            return self.release(ledger, snapshot, task);
        }
        if task.issue().is_err() || !task.eligible || flow.hold.is_some() {
            return Ok(());
        }
        if flow.contract != self.config.contract()? {
            return self.hold(
                task,
                "目录、检查命令或写入范围已变更，需恢复当前任务的配置".into(),
            );
        }
        if snapshot
            .active
            .as_ref()
            .is_some_and(|active| active.owner_id != self.state.owner_id)
        {
            snapshot = self.reown(ledger, snapshot, task)?;
        }
        if task.flow.as_ref().is_some_and(|flow| flow.generation == 0) {
            task.flow.as_mut().ok_or("缺少接单流程")?.generation = snapshot.generation;
            self.save(task)?;
        }
        if let Some(attempt) = task
            .flow
            .as_ref()
            .and_then(|flow| flow.attempts.last())
            .filter(|attempt| attempt.outcome.unresolved())
        {
            match attempt.outcome {
                Outcome::Processing => return self.reconcile_processing(task),
                Outcome::Running | Outcome::Uncertain => return self.recover_running(task),
                _ => {}
            }
        }
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        let phase = match flow.stage {
            Stage::PlanApproval | Stage::ReleaseApproval | Stage::Approved => {
                Phase::WaitingApproval
            }
            Stage::Unit | Stage::Review | Stage::Integration => Phase::Verifying,
            _ => Phase::Running,
        };
        let active = snapshot.active.as_ref().ok_or("主任务占用不存在")?;
        if active.phase != phase {
            ledger
                .set_phase(
                    &self.state.owner_id,
                    &task.id(),
                    snapshot.generation,
                    snapshot.revision,
                    phase,
                )
                .map_err(ledger_error)?;
        }
        if !self.active_window() {
            return Ok(());
        }
        if !flow.worktree.exists() && flow.stage == Stage::Plan && flow.attempts.is_empty() {
            workspace::prepare(self.project, &task.id(), flow)?;
        }
        if let Err(error) = workspace::verify(flow, &task.id(), true) {
            return self.hold(task, error);
        }
        match flow.stage {
            Stage::PlanApproval | Stage::ReleaseApproval | Stage::Approved => Ok(()),
            stage => {
                let report = stage == Stage::Report;
                if !self.verify_prerequisites(task)? {
                    return Ok(());
                }
                if report {
                    self.report(task)
                } else {
                    self.run_step(task)
                }
            }
        }
    }

    fn verify_prerequisites(&self, task: &mut Task) -> Result<bool, String> {
        let cancelled = || !self.active_window();
        let api = self.api(&cancelled);
        let identity = api.identity()?;
        if load_db(self.path)?.executor_id.as_ref() != Some(&identity.user_id) {
            return Err("Teambition 登录身份与接单记录不一致".into());
        }
        let Some(source) = api.source(&task.source.id, &identity)? else {
            task.eligible = false;
            self.save(task)?;
            return Ok(false);
        };
        if json_digest(&source)? != json_digest(&task.source)? {
            intake::refresh_source(task, source)?;
            self.save(task)?;
            return Ok(false);
        }
        api.verify_issue(task)?;
        Ok(true)
    }

    fn evidence_dir(&self, task: &Task) -> Result<PathBuf, String> {
        let root = self
            .config
            .data_dir
            .as_deref()
            .unwrap_or(self.root)
            .join("agentterm-delivery-evidence")
            .join(task.id());
        fs::create_dir_all(&root).map_err(|_| "不能创建任务证据目录")?;
        Ok(root)
    }

    fn file(&self, task: &Task, attempt: &Attempt, extension: &str) -> Result<PathBuf, String> {
        Ok(self
            .evidence_dir(task)?
            .join(format!("{}-{}.{}", attempt.step, attempt.number, extension)))
    }

    fn hold(&self, task: &mut Task, reason: String) -> Result<(), String> {
        task.flow.as_mut().ok_or("缺少接单流程")?.hold = Some(reason);
        self.save(task)
    }

    pub(super) fn run_step(&self, task: &mut Task) -> Result<(), String> {
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if flow.stage != Stage::Plan && !flow.plan_is_approved(&task.source) {
            return self.hold(task, "当前需求和方案缺少同版本的人工确认".into());
        }
        let plan = flow.plan.as_ref();
        let item = flow
            .item
            .as_deref()
            .and_then(|id| plan.and_then(|plan| plan.item(id)));
        let (step, agent) = match flow.stage {
            Stage::Plan => ("plan".into(), Some(self.config.agents.planner)),
            Stage::Build => {
                let item = item.ok_or("已确认方案中找不到当前工作项")?;
                (
                    format!("build-{}", item.id),
                    Some(self.config.agent(item.role)),
                )
            }
            Stage::Unit => ("unit".into(), None),
            Stage::Review => {
                let reviewer = self.config.agents.reviewer;
                ("review".into(), Some(reviewer))
            }
            Stage::Integration => ("integration".into(), None),
            _ => return Err("当前阶段不可执行".into()),
        };
        if flow.tries(&step) >= TRIES {
            return self.hold(task, format!("步骤 {step} 已执行三轮，需要人工处理"));
        }
        let planning_context = if flow.stage == Stage::Plan {
            match crate::project_context::read_execution_context(
                self.root,
                self.projects,
                &flow.project_id,
                self.project,
            ) {
                Ok(context) => Some(context),
                Err(error) if crate::project_context::retryable_context_read(&error) => {
                    return Ok(());
                }
                Err(error) => return self.hold(task, error),
            }
        } else {
            None
        };
        let evidence = self.evidence_dir(task)?;
        let number = flow
            .attempts
            .iter()
            .filter(|attempt| attempt.step == step)
            .count()
            + 1;
        let (check, input) = if let Some(agent) = agent {
            let result = match flow.stage {
                Stage::Plan => agents::plan_prompt(self.config, flow, &task.source),
                Stage::Build => agents::build_prompt(flow, item.ok_or("缺少工作项")?, &task.source),
                Stage::Review => agents::review_prompt(flow, &task.source),
                _ => unreachable!("Agent stage validated above"),
            };
            let result = result.and_then(|prompt| {
                let prompt = agents::with_project_context(
                    prompt,
                    planning_context.as_ref().or(flow.project_context.as_ref()),
                )?;
                discussion::prepare_prompt(
                    self.root,
                    &self.config.identity()?,
                    task,
                    &step,
                    number,
                    prompt,
                )
            });
            let prompt = match result {
                Ok(prompt) if prompt.len() <= crate::task_process::OUTPUT_LIMIT => prompt,
                Ok(_) => return self.hold(task, "交接内容超出可验证的输入容量".into()),
                Err(error) => return self.hold(task, error),
            };
            let check = match agents::command(agent, &evidence) {
                Ok(check) => check,
                Err(error) => return self.hold(task, error),
            };
            (check, prompt.into_bytes())
        } else {
            let check = if flow.stage == Stage::Unit {
                &self.config.unit
            } else {
                &self.config.integration
            };
            (check.clone(), vec![])
        };
        if !self.active_window() {
            return Ok(());
        }
        let attempt = Attempt {
            step: step.clone(),
            number,
            runner: agent.map_or("本地测试", Agent::label).into(),
            timestamp: (self.now)(),
            base: flow.head.clone(),
            process: None,
            outcome: Outcome::Running,
            summary: String::new(),
            exit_code: None,
            output_digest: None,
            commit: None,
            patch: None,
            acceptance: Vec::new(),
        };
        let test_dir = self.file(task, &attempt, "checkout")?;
        let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
        if let Some(context) = planning_context {
            flow.project_context = Some(context);
        }
        flow.attempts.push(attempt.clone());
        self.save(task)?;
        let cwd = if agent.is_some() {
            evidence
        } else {
            let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
            match workspace::check_dir(flow, &test_dir) {
                Ok(path) => path,
                Err(error) => {
                    self.interrupt(task, &format!("测试进程尚未启动：{error}"))?;
                    return self.hold(task, error);
                }
            }
        };
        if !self.active_window() {
            return self.interrupt(task, "进入暂停时段前未启动执行程序");
        }
        let trace = run_trace::for_task(self.root, self.config, task);
        if let Some(log) = &trace {
            let version = task
                .flow
                .as_ref()
                .and_then(|flow| flow.plan_version(&task.source).ok());
            log.begin(version, agent);
        }
        let timeout = Duration::from_secs(self.config.timeout_seconds);
        let mut durable_identity = None;
        let mut process_start = None;
        let path = self.path;
        let id = task.source.id.clone();
        let result = external::tracked(
            check,
            &cwd,
            input,
            timeout,
            &|| !self.active_window(),
            |identity| {
                let started = Instant::now();
                let at = (self.now)();
                let saved = transact(path, |db| {
                    let stored = db.tasks.get_mut(&id).ok_or("缺少接单记录")?;
                    let current = last(stored)?;
                    if current.step != attempt.step
                        || current.number != attempt.number
                        || current.timestamp != attempt.timestamp
                        || current.base != attempt.base
                        || current.outcome != Outcome::Running
                    {
                        return Err("尝试已变化".into());
                    }
                    current.process = Some(identity.clone());
                    Ok(())
                });
                process_start = Some(started);
                if let Some(log) = &trace {
                    log.started(at, identity.pid);
                }
                if saved.is_ok() {
                    durable_identity = Some(identity);
                }
                saved.is_ok()
            },
        );
        if let Some(identity) = durable_identity {
            last(task)?.process = Some(identity);
        }
        let captured = match result {
            Ok(captured) => captured,
            Err(error) => {
                if let Some(log) = &trace {
                    log.error((self.now)(), error);
                }
                return match error {
                    ProcessError::StopRequested => {
                        self.interrupt(task, "执行进程树已停止，允许时段内从原阶段接回")
                    }
                    ProcessError::Start if !self.active_window() => {
                        self.interrupt(task, "进入暂停时段前未启动执行程序")
                    }
                    ProcessError::Start if agent.is_none() && last(task)?.process.is_none() => {
                        self.interrupt(task, "测试程序未能启动")?;
                        self.hold(task, "测试程序未能启动，需核对本机命令".into())
                    }
                    ProcessError::Start | ProcessError::Timeout | ProcessError::OutputLimit => {
                        self.fail(task, format!("步骤 {step} 执行失败（{error:?}）"))
                    }
                    _ => self
                        .unresolved(task, format!("步骤 {step} 的进程或回执需核实（{error:?}）")),
                };
            }
        };
        let exit = captured.exit_code;
        let output_digest = digest(&captured.output);
        if let Some(log) = &trace {
            let elapsed_ms =
                process_start.and_then(|start| u64::try_from(start.elapsed().as_millis()).ok());
            log.exited(
                (self.now)(),
                elapsed_ms,
                agent,
                &captured.output,
                exit,
                &output_digest,
            );
        }
        last(task)?.exit_code = Some(exit);
        last(task)?.output_digest = Some(output_digest.clone());
        if let Some(agent) = agent {
            if exit != 0 {
                return self.fail(task, format!("{} 返回退出码 {exit}", agent.label()));
            }
            self.agent_result(task, agent, &captured.output)
        } else {
            let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
            if let Err(error) = workspace::verify_test(flow, &cwd) {
                return self.unresolved(task, error);
            }
            let receipt = TestReceipt {
                commit: flow.head.clone(),
                exit_code: exit,
                digest: output_digest,
                repair_item: repair_item(&captured.output),
            };
            let path = self.file(task, &attempt, "test.json")?;
            let bytes = serde_json::to_vec(&receipt).map_err(|_| "无法保存测试回执")?;
            workspace::persist_receipt(&path, &bytes)?;
            run_trace::test_receipt(self.root, self.config, task, (self.now)(), &bytes);
            #[cfg(test)]
            (self.after_test_receipt)()?;
            self.accept_test(task, receipt)
        }
    }

    fn agent_result(&self, task: &mut Task, agent: Agent, bytes: &[u8]) -> Result<(), String> {
        // A test receipt can only come from the process API; agent output has
        // no path to approval state or test success.
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if let Err(error) = workspace::verify(flow, &task.id(), true) {
            return self.unresolved(task, error);
        }
        match flow.stage {
            Stage::Plan => {
                let plan = match agents::payload::<Plan>(agent, bytes).and_then(|plan| {
                    plan.validate(self.config)?;
                    Ok(plan)
                }) {
                    Ok(plan) => plan,
                    Err(error) => return self.fail(task, error),
                };
                let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
                flow.plan_base = Some(flow.head.clone());
                flow.plan = Some(plan);
                flow.stage = Stage::PlanApproval;
                self.pass(task, "已保存接口约定、任务清单与验收清单".into())
            }
            Stage::Build => {
                let item = flow
                    .item
                    .as_deref()
                    .and_then(|id| flow.plan.as_ref()?.item(id))
                    .ok_or("缺少工作项")?;
                let result =
                    agents::payload::<agents::BuildReport>(agent, bytes).and_then(|result| {
                        result.check(item)?;
                        Ok(result)
                    });
                let report = match result {
                    Ok(report) => report,
                    Err(error) => return self.fail(task, error),
                };
                let edits = match workspace::validate_edits(flow, &item.paths, &report.edits) {
                    Ok(edits) => edits,
                    Err(error) => return self.fail(task, error),
                };
                let saved = task
                    .flow
                    .as_ref()
                    .and_then(|flow| flow.attempts.last())
                    .ok_or("缺少运行记录")?;
                let path = self.file(task, saved, "patch.json")?;
                workspace::save_patch(&path, &report.edits, &edits)?;
                let attempt = last(task)?;
                attempt.patch = Some(edits);
                attempt.summary = report.summary;
                attempt.acceptance = report.self_check;
                attempt.outcome = Outcome::Processing;
                self.save_record(task, true)?;
                self.reconcile_processing(task)
            }
            Stage::Review => {
                let plan = flow.plan.as_ref().ok_or("缺少已确认方案")?;
                let result =
                    agents::payload::<agents::ReviewReport>(agent, bytes).and_then(|result| {
                        result.check(plan, &flow.head)?;
                        Ok(result)
                    });
                let review = match result {
                    Ok(review) => review,
                    Err(error) => return self.fail(task, error),
                };
                let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
                flow.attempts.last_mut().ok_or("缺少复核记录")?.acceptance =
                    review.acceptance.clone();
                if let Some(item) = review.repair_item {
                    flow.repair(&item, review.summary.clone())?;
                    self.fail(task, review.summary)
                } else {
                    flow.review = Some(flow.head.clone());
                    flow.review_notes = review.acceptance;
                    flow.stage = Stage::Integration;
                    self.pass(task, review.summary)
                }
            }
            _ => Err("当前阶段不接受 Agent 回执".into()),
        }
    }

    fn reconcile_processing(&self, task: &mut Task) -> Result<(), String> {
        if !self.active_window() {
            return Ok(());
        }
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if !flow.plan_is_approved(&task.source) {
            return self.unresolved(task, "旧开发结果的方案审批已失效，需人工核实".into());
        }
        let attempt = flow.attempts.last().ok_or("缺少执行尝试")?;
        let changes = attempt.patch.as_deref().ok_or("缺少开发变更摘要")?;
        let receipt = self.file(task, attempt, "patch.json")?;
        let marker = format!(
            "AgentTerm {} {} {}",
            task.id(),
            attempt.step,
            attempt.number
        );
        let summary = attempt.summary.clone();
        let item = flow.item.clone().ok_or("缺少当前工作项")?;
        let id = match workspace::apply_or_recover(flow, &task.id(), &receipt, changes, &marker) {
            Ok(id) => id,
            Err(error) => return self.hold(task, error),
        };
        let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
        flow.head = id.clone();
        flow.invalidate_checks();
        flow.done_items.insert(item);
        flow.feedback = None;
        flow.next_item()?;
        last(task)?.commit = Some(id);
        self.pass(task, summary)
    }

    pub(super) fn recover_running(&self, task: &mut Task) -> Result<(), String> {
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        let attempt = flow.attempts.last().ok_or("缺少执行尝试")?;
        let observation = attempt.process.as_ref().map(observe_process);
        if observation != Some(ProcessObservation::Exited) {
            return self.unresolved(
                task,
                format!("上一执行进程状态为 {observation:?}，保留占用并等待核实"),
            );
        }
        if let Err(error) = workspace::verify(flow, &task.id(), true) {
            return self.unresolved(task, error);
        }
        if matches!(attempt.step.as_str(), "unit" | "integration") {
            let path = self.file(task, attempt, "test.json")?;
            match read_json::<TestReceipt>(&path, MAX_RECEIPT) {
                Ok(Some(receipt)) => {
                    let checkout = self.file(task, attempt, "checkout")?;
                    if let Err(error) = workspace::verify_test(flow, &checkout) {
                        return self.unresolved(task, error);
                    }
                    return self.accept_test(task, receipt);
                }
                Ok(None) => {}
                Err(error) => return self.unresolved(task, format!("测试回执需核实。{error}")),
            }
        }
        self.unresolved(
            task,
            "已确认旧进程退出，未找到可采信的完整回执，需要人工决定是否重试".into(),
        )
    }

    fn accept_test(&self, task: &mut Task, receipt: TestReceipt) -> Result<(), String> {
        let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
        let attempt = flow.attempts.last_mut().ok_or("缺少运行记录")?;
        if !attempt.outcome.unresolved() {
            return Err("执行尝试已有终态，拒绝重复采纳回执".into());
        }
        if receipt.commit != flow.head || attempt.base != flow.head {
            return self.unresolved(task, "测试回执与当前 SHA 不一致".into());
        }
        let step = match flow.stage {
            Stage::Unit => "unit",
            Stage::Integration => "integration",
            _ => return self.unresolved(task, "当前阶段不接受测试回执".into()),
        };
        if attempt.step != step
            || receipt.digest.len() != 64
            || !receipt
                .digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return self.unresolved(task, "测试回执的步骤或输出摘要无法核实".into());
        }
        attempt.exit_code = Some(receipt.exit_code);
        attempt.output_digest = Some(receipt.digest.clone());
        attempt.commit = Some(flow.head.clone());
        if receipt.exit_code != 0 {
            let reason = format!(
                "{} 测试失败，退出码 {}，输出摘要 {}",
                attempt.step, receipt.exit_code, receipt.digest
            );
            if let Some(id) = receipt
                .repair_item
                .filter(|id| flow.plan.as_ref().and_then(|plan| plan.item(id)).is_some())
            {
                flow.repair(&id, reason.clone())?;
                return self.fail(task, reason);
            }
            // Ambiguous test failures stay with the failing test. They never
            // trigger a broad re-implementation of the already accepted items.
            return self.fail(task, reason);
        }
        let unit = flow.stage == Stage::Unit;
        let evidence = CheckEvidence {
            commit: flow.head.clone(),
            command: if unit {
                self.config.unit.clone()
            } else {
                self.config.integration.clone()
            },
            exit_code: receipt.exit_code,
            output_digest: receipt.digest,
        };
        if unit {
            flow.unit = Some(evidence);
            flow.stage = Stage::Review;
        } else {
            if flow.review.as_ref() != Some(&flow.head)
                || flow
                    .unit
                    .as_ref()
                    .is_none_or(|unit| unit.commit != flow.head || unit.exit_code != 0)
            {
                return self.unresolved(task, "集成测试缺少同一 SHA 的自动化测试及复核证据".into());
            }
            flow.integration = Some(evidence);
            flow.stage = Stage::Report;
        }
        self.pass(task, "测试进程退出码 0，工作树与待验收提交一致".into())
    }

    fn report(&self, task: &mut Task) -> Result<(), String> {
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if !flow.tested() || !flow.plan_is_approved(&task.source) {
            return self.hold(task, "当前提交没有完整的测试和复核证据".into());
        }
        let issue = task.issue()?.clone();
        let commit = flow.head.clone();
        let marker = format!("<!-- agentterm-delivery:{}:{} -->", task.source.id, commit);
        let cancelled = || !self.active_window();
        let api = self.api(&cancelled);
        if !api.comment_exists(&issue, &marker)? {
            if flow.report.as_ref().is_some_and(|report| report.posting) {
                return Err("GitHub 交付回写结果待核实，禁止重复发表评论".into());
            }
            let unit = flow.unit.as_ref().ok_or("缺少自动化测试证据")?;
            let integration = flow.integration.as_ref().ok_or("缺少集成测试证据")?;
            let body = format!(
                "{marker}\n\nAgentTerm 已汇总交付证据，等待人工上线审批。\n\n- [Teambition 原任务]({})\n- 本地提交 `{commit}`\n- 已确认方案 `{}`\n- 自动化测试退出码 0，输出摘要 `{}`\n- 独立复核通过，提交 `{commit}`\n- 集成测试退出码 0，输出摘要 `{}`\n",
                task.source.url,
                flow.plan_version(&task.source)?,
                unit.output_digest,
                integration.output_digest
            );
            task.flow.as_mut().ok_or("缺少接单流程")?.report = Some(Report {
                marker: marker.clone(),
                body: body.clone(),
                posting: true,
            });
            self.save(task)?;
            api.comment(&issue, &body)
                .map_err(|error| format!("GitHub 回写回执不明，等待核实。{error}"))?;
        }
        let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
        flow.reported = Some(commit);
        flow.stage = Stage::ReleaseApproval;
        self.save(task)
    }

    fn pass(&self, task: &mut Task, summary: String) -> Result<(), String> {
        let attempt = last(task)?;
        attempt.outcome = Outcome::Passed;
        attempt.summary = summary;
        self.save_record(task, true)
    }

    pub(super) fn fail(&self, task: &mut Task, summary: String) -> Result<(), String> {
        let attempt = last(task)?;
        attempt.outcome = Outcome::Failed;
        attempt.summary = summary.clone();
        let step = attempt.step.clone();
        let flow = task.flow.as_mut().ok_or("缺少接单流程")?;
        if flow.tries(&step) >= TRIES {
            flow.hold = Some(format!("步骤 {step} 已执行三轮。{summary}"));
        } else {
            flow.feedback = Some(summary);
        }
        self.save_record(task, true)
    }

    fn interrupt(&self, task: &mut Task, summary: &str) -> Result<(), String> {
        let attempt = last(task)?;
        attempt.outcome = Outcome::Interrupted;
        attempt.summary = summary.into();
        self.save(task)
    }

    fn unresolved(&self, task: &mut Task, summary: String) -> Result<(), String> {
        let attempt = last(task)?;
        attempt.outcome = Outcome::Uncertain;
        attempt.summary = summary.clone();
        self.hold(task, summary)
    }

    pub(super) fn release(
        &self,
        ledger: &Ledger,
        mut snapshot: Snapshot,
        task: &Task,
    ) -> Result<(), String> {
        self.verify_reservation(&snapshot, task)?;
        let flow = task.flow.as_ref().ok_or("缺少接单流程")?;
        if !matches!(flow.stage, Stage::Released | Stage::Abandoned)
            || flow
                .attempts
                .last()
                .is_some_and(|attempt| attempt.outcome.unresolved())
        {
            return Err("任务尚有待核实执行，不能释放占用".into());
        }
        if snapshot
            .active
            .as_ref()
            .is_some_and(|active| active.owner_id != self.state.owner_id)
        {
            if snapshot.active.as_ref().is_some_and(|active| {
                matches!(active.phase, Phase::WaitingInput | Phase::RecoveryRequired)
            }) {
                ledger
                    .release_completed_or_recovered(
                        &self.state.owner_id,
                        &task.id(),
                        snapshot.generation,
                        snapshot.revision,
                    )
                    .map_err(ledger_error)?;
                return Ok(());
            }
            snapshot = self.reown(ledger, snapshot, task)?;
        }
        let snapshot = if snapshot
            .active
            .as_ref()
            .is_some_and(|active| active.phase == Phase::WaitingInput)
        {
            snapshot
        } else {
            ledger
                .set_phase(
                    &self.state.owner_id,
                    &task.id(),
                    snapshot.generation,
                    snapshot.revision,
                    Phase::WaitingInput,
                )
                .map_err(ledger_error)?
        };
        ledger
            .release_completed_or_recovered(
                &self.state.owner_id,
                &task.id(),
                snapshot.generation,
                snapshot.revision,
            )
            .map_err(ledger_error)?;
        Ok(())
    }
}

fn ledger_error(error: LedgerError) -> String {
    error.to_string()
}

fn last(task: &mut Task) -> Result<&mut Attempt, String> {
    task.flow
        .as_mut()
        .and_then(|flow| flow.attempts.last_mut())
        .ok_or_else(|| "缺少运行记录".into())
}

#[derive(Serialize, Deserialize)]
struct TestReceipt {
    commit: String,
    exit_code: i32,
    digest: String,
    repair_item: Option<String>,
}

fn repair_item(output: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(output).ok()?;
    let mut items = text
        .lines()
        .filter_map(|line| line.strip_prefix("AGENTTERM_REPAIR_ITEM="))
        .map(str::trim);
    let item = items.next()?;
    (items.next().is_none() && item.len() <= 64).then(|| item.to_owned())
}
