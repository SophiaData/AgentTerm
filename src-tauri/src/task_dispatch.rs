use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::sessions::SessionInfo;
use crate::task_commands::{TaskLedgerState, WorkbenchView};
use crate::task_document::{AttemptState, Document, DocumentStore, document_involves_diagnostics};
use crate::task_ledger::{ActiveTask, Ledger, LedgerError, Phase, Snapshot};
use crate::task_relay::{Cli, Plan as RelayPlan, Ticket};

pub(crate) struct ActiveDispatch {
    pub(crate) token: u128,
    pub(crate) task_id: String,
    pub(crate) project_id: String,
    pub(crate) generation: u64,
    pub(crate) control: crate::task_process::ProcessControl,
}

#[derive(Clone)]
pub(crate) struct DispatchRuntime {
    pub(crate) active: Arc<Mutex<HashMap<String, ActiveDispatch>>>,
    change_notifier: Option<SyncSender<()>>,
}

impl Default for DispatchRuntime {
    fn default() -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
            change_notifier: None,
        }
    }
}

impl DispatchRuntime {
    pub(crate) fn with_change_notifier(sender: SyncSender<()>) -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
            change_notifier: Some(sender),
        }
    }

    pub(crate) fn lock_active(&self) -> std::sync::MutexGuard<'_, HashMap<String, ActiveDispatch>> {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn notify_change(&self) {
        if let Some(sender) = &self.change_notifier {
            let _ = sender.try_send(());
        }
    }

    fn activate_holding(
        &self,
        active: &mut HashMap<String, ActiveDispatch>,
        dispatch: ActiveDispatch,
    ) -> Result<(), String> {
        if active.contains_key(&dispatch.task_id) {
            return Err("该任务已有受控派发正在运行，请先核对当前状态".into());
        }
        active.insert(dispatch.task_id.clone(), dispatch);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn activate(&self, dispatch: ActiveDispatch) -> Result<(), String> {
        {
            let mut active = self.lock_active();
            self.activate_holding(&mut active, dispatch)?;
        }
        self.notify_change();
        Ok(())
    }

    fn clear_active(&self, token: u128, task_id: &str, generation: u64) -> bool {
        let cleared = {
            let mut active = self.lock_active();
            if active
                .get(task_id)
                .is_some_and(|item| item.token == token && item.generation == generation)
            {
                active.remove(task_id);
                true
            } else {
                false
            }
        };
        if cleared {
            self.notify_change();
        }
        cleared
    }
}

struct DispatchLease {
    runtime: DispatchRuntime,
    token: u128,
    task_id: String,
    generation: u64,
}

impl Drop for DispatchLease {
    fn drop(&mut self) {
        self.runtime
            .clear_active(self.token, &self.task_id, self.generation);
    }
}

impl TaskLedgerState {
    pub(crate) fn is_dispatch_active(&self) -> bool {
        !self.runtime.lock_active().is_empty()
    }

    pub(crate) fn stop_controlled_dispatches(&self, timeout: Duration) -> Result<(), String> {
        let controls = {
            let active = self.runtime.lock_active();
            active
                .values()
                .map(|dispatch| dispatch.control.clone())
                .collect::<Vec<_>>()
        };
        if controls.is_empty() {
            return Ok(());
        }
        for control in controls {
            control.request_stop();
        }
        let started = std::time::Instant::now();
        while started.elapsed() < timeout {
            if self.runtime.lock_active().is_empty() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Err("无法确认受控派发进程树已经停止，应用继续保持运行".into())
    }

    pub(crate) fn prepare_controlled_dispatch_holding_runtime(
        &self,
        runtime: &std::sync::MutexGuard<'_, HashMap<String, ActiveDispatch>>,
        sessions: &crate::sessions::SessionManager,
        task_id: &str,
        generation: u64,
        revision: u64,
        session_id: &str,
    ) -> Result<(Ticket, RelayPlan, DocumentStore), String> {
        if runtime.contains_key(task_id) {
            return Err("该任务已有受控派发正在运行，请先核对当前状态".into());
        }
        let (snapshot, store) = self.current_dispatch_store(task_id, generation)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        let document = store.snapshot()?;
        if !document.events.is_empty() {
            return Err("任务已有执行记录，不能启动旧式受控接力".into());
        }
        ensure_legacy_controlled_dispatch_allowed(&document)?;
        let info = sessions
            .session_info(session_id)
            .map_err(|_| "关联的 CLI 会话不存在或已经结束，不能受控派发".to_string())?;
        if document.events.iter().any(|event| event.team.is_some()) {
            return Err("任务已进入自动团队流程，不能切换到旧式受控接力".into());
        }
        let cli = validate_controlled_dispatch(
            &snapshot, &document, &info, session_id, task_id, generation,
        )?;
        let project_dir = PathBuf::from(&info.project_path)
            .canonicalize()
            .map_err(|_| "项目目录不可用，不能受控派发".to_string())?;
        let ticket = Ticket {
            task_id: task_id.into(),
            project_id: active.project_id.clone(),
            owner_id: self.owner_id.clone(),
            generation,
            revision,
        };
        let plan = RelayPlan {
            project_dir,
            goal: document.plan.goal,
            worker: cli,
            reviewer: cli,
            timeout: Duration::from_secs(300),
        };
        Ok((ticket, plan, store))
    }

    pub(crate) fn activate_dispatch_holding_runtime<F>(
        &self,
        mut runtime: std::sync::MutexGuard<'_, HashMap<String, ActiveDispatch>>,
        ticket: &Ticket,
        store: &DocumentStore,
        validate: F,
    ) -> Result<(Ledger, u128, crate::task_process::ProcessControl), String>
    where
        F: FnOnce(&ActiveTask, &Document) -> Result<(), String>,
    {
        if runtime.contains_key(&ticket.task_id) {
            return Err("该任务已有受控派发正在运行，请先核对当前状态".into());
        }
        let ledger = self.ledger()?;
        let control = crate::task_process::ProcessControl::new();
        let token = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut failure = None;
        let checked = ledger.with_owned_active_task_slot(
            &ticket.project_id,
            &self.owner_id,
            &ticket.task_id,
            ticket.generation,
            |active| {
                let document = match store.snapshot() {
                    Ok(document) => document,
                    Err(message) => {
                        failure = Some(message);
                        return Err(LedgerError::DocumentGate);
                    }
                };
                if let Err(message) = validate(active, &document) {
                    failure = Some(message);
                    return Err(LedgerError::DocumentGate);
                }
                if let Err(message) = self.runtime.activate_holding(
                    &mut runtime,
                    ActiveDispatch {
                        token,
                        task_id: ticket.task_id.clone(),
                        project_id: ticket.project_id.clone(),
                        generation: ticket.generation,
                        control: control.clone(),
                    },
                ) {
                    failure = Some(message);
                    return Err(LedgerError::DocumentGate);
                }
                Ok(())
            },
        );
        if let Err(error) = checked {
            return Err(failure.unwrap_or_else(|| error.to_string()));
        }
        drop(runtime);
        self.runtime.notify_change();
        Ok((ledger, token, control))
    }

    pub(crate) fn start_controlled_dispatch_holding_runtime(
        &self,
        runtime: std::sync::MutexGuard<'_, HashMap<String, ActiveDispatch>>,
        ticket: Ticket,
        plan: RelayPlan,
        store: DocumentStore,
    ) -> Result<WorkbenchView, String> {
        let task_id = ticket.task_id.clone();
        let generation = ticket.generation;
        let (ledger, token, control) = self.activate_dispatch_holding_runtime(
            runtime,
            &ticket,
            &store,
            |active, document| {
                if !active.phase.is_reserved() {
                    return Err("任务阶段已变化，不能启动旧式受控接力".into());
                }
                if !document.events.is_empty() {
                    return Err("任务已有执行记录，不能启动旧式受控接力".into());
                }
                ensure_legacy_controlled_dispatch_allowed(document)?;
                ensure_dispatch_document(active, document, &task_id, generation)
            },
        )?;
        // The background thread may advance the ledger immediately after spawn.
        // Capture the accepted dispatch view before that race can make it stale.
        let view = match self.workbench_selected(Some(&task_id)) {
            Ok(view) => view,
            Err(error) => {
                self.runtime.clear_active(token, &task_id, generation);
                return Err(error);
            }
        };
        let lease = DispatchLease {
            runtime: self.runtime.clone(),
            token,
            task_id: task_id.clone(),
            generation,
        };
        std::thread::Builder::new()
            .name("agentterm-controlled-relay".into())
            .spawn(move || {
                let _lease = lease;
                if crate::task_relay::run_recorded_with_control(
                    &ledger, &ticket, &plan, &store, control,
                )
                .is_err()
                {
                    eprintln!("AgentTerm controlled dispatch failed; check ledger before retry");
                }
            })
            .map_err(|_| {
                self.runtime.clear_active(token, &task_id, generation);
                "无法启动受控派发线程，任务继续占用".to_string()
            })?;
        Ok(view)
    }

    pub(crate) fn start_team_dispatch_holding_runtime(
        &self,
        runtime: std::sync::MutexGuard<'_, HashMap<String, ActiveDispatch>>,
        ticket: Ticket,
        plan: RelayPlan,
        store: DocumentStore,
        reply: Option<String>,
    ) -> Result<WorkbenchView, String> {
        let task_id = ticket.task_id.clone();
        let generation = ticket.generation;
        let (ledger, token, control) = self.activate_dispatch_holding_runtime(
            runtime,
            &ticket,
            &store,
            |active, document| {
                if !matches!(
                    active.phase,
                    Phase::Reserved | Phase::RecoveredReserved | Phase::WaitingInput
                ) {
                    return Err("当前任务阶段不能继续派发团队步骤".into());
                }
                ensure_dispatch_document(active, document, &task_id, generation)
            },
        )?;
        // The background thread may advance the ledger immediately after spawn.
        // Capture the accepted dispatch view before that race can make it stale.
        let view = match self.workbench_selected(Some(&task_id)) {
            Ok(view) => view,
            Err(error) => {
                self.runtime.clear_active(token, &task_id, generation);
                return Err(error);
            }
        };
        let lease = DispatchLease {
            runtime: self.runtime.clone(),
            token,
            task_id: task_id.clone(),
            generation,
        };
        std::thread::Builder::new()
            .name("agentterm-team-relay".into())
            .spawn(move || {
                let _lease = lease;
                if crate::task_relay::run_team_recorded_with_control(
                    &ledger, &ticket, &plan, &store, control, reply,
                )
                .is_err()
                {
                    eprintln!("AgentTerm team dispatch failed; check ledger before retry");
                }
            })
            .map_err(|_| {
                self.runtime.clear_active(token, &task_id, generation);
                "无法启动受控团队派发线程，任务继续占用".to_string()
            })?;
        Ok(view)
    }

    pub(crate) fn request_controlled_stop(
        &self,
        task_id: &str,
        generation: u64,
        revision: u64,
    ) -> Result<WorkbenchView, String> {
        let control = {
            let active = self.runtime.lock_active();
            let dispatch = active
                .get(task_id)
                .ok_or_else(|| "当前任务没有可停止的受控派发".to_string())?;
            if dispatch.generation != generation {
                return Err("当前受控派发已变化，请刷新后重试".into());
            }
            dispatch.control.clone()
        };
        let (snapshot, store) = self.current_store(task_id, generation, revision, true)?;
        let active = snapshot
            .active
            .as_ref()
            .ok_or_else(|| "没有当前主任务".to_string())?;
        if !matches!(
            active.phase,
            Phase::Running | Phase::Verifying | Phase::Pausing
        ) {
            return Err("当前任务不在可停止的受控执行阶段".into());
        }
        let document = store.snapshot()?;
        let running = document
            .events
            .iter()
            .rev()
            .find(|event| event.state == AttemptState::Running)
            .ok_or_else(|| "尚未找到可停止的执行尝试，请刷新核对".to_string())?;
        store.record_stop_request(&running.id, "用户请求停止受控派发")?;
        control.request_stop();
        if active.phase != Phase::Pausing {
            let latest = self
                .ledger()?
                .active_snapshot_exact(&active.project_id, task_id, generation)
                .map_err(|error| error.to_string())?;
            let latest_active = latest
                .active
                .as_ref()
                .ok_or_else(|| "任务在停止请求期间已变化，请重新核对".to_string())?;
            if latest.generation != generation
                || latest_active.task_id != task_id
                || latest_active.project_id != active.project_id
                || latest_active.owner_id != self.owner_id
                || !matches!(
                    latest_active.phase,
                    Phase::Running | Phase::Verifying | Phase::Pausing
                )
            {
                return self.workbench_selected(Some(task_id));
            }
            if latest_active.phase != Phase::Pausing {
                self.ledger()?
                    .set_phase_exact(
                        &latest_active.project_id,
                        &self.owner_id,
                        task_id,
                        generation,
                        latest.revision,
                        Phase::Pausing,
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
        self.workbench_selected(Some(task_id))
    }
}

fn controlled_cli(tool_id: &str) -> Result<Cli, String> {
    match tool_id {
        "claude" => Ok(Cli::Claude),
        "codex" | "codex-cli" => Ok(Cli::Codex),
        _ => Err("当前 CLI 暂不支持受控派发；请先使用 Claude Code 或 Codex 会话".into()),
    }
}

pub(crate) fn validate_controlled_dispatch(
    snapshot: &Snapshot,
    document: &Document,
    info: &SessionInfo,
    session_id: &str,
    task_id: &str,
    generation: u64,
) -> Result<Cli, String> {
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务，不能受控派发".to_string())?;
    let team_resume = document.events.iter().any(|event| event.team.is_some())
        && matches!(active.phase, Phase::WaitingInput | Phase::RecoveredReserved);
    if snapshot.generation != generation
        || active.task_id != task_id
        || (!active.phase.is_reserved() && !team_resume)
    {
        return Err("任务代次或版本已变化，不能重复派发，请刷新".into());
    }
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能受控派发".into());
    }
    ensure_no_unresolved_dispatch_receipt(document)?;
    if active.project_id != info.project_path {
        return Err("只能在任务所属项目的 CLI 会话中受控派发".into());
    }
    let link = document
        .session_link
        .as_ref()
        .ok_or_else(|| "请先把当前运行中的 CLI 会话关联到任务记录".to_string())?;
    if link.id != session_id
        || link.id != info.id
        || link.tool_id != info.tool_id
        || link.tool_name != info.tool_name
        || link.project_path != info.project_path
    {
        return Err("当前 CLI 会话不是任务记录已关联的会话".into());
    }
    controlled_cli(&info.tool_id)
}

fn ensure_dispatch_document(
    active: &ActiveTask,
    document: &Document,
    task_id: &str,
    generation: u64,
) -> Result<(), String> {
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划或账本版本已变化，不能派发".into());
    }
    ensure_no_unresolved_dispatch_receipt(document)
}

fn ensure_legacy_controlled_dispatch_allowed(document: &Document) -> Result<(), String> {
    if document_involves_diagnostics(document) {
        return Err(
            "任务已登记排障报告或查询证据，不能使用旧式受控执行；请选择“自动拆解并派发”完成最终审查"
                .into(),
        );
    }
    Ok(())
}

fn ensure_no_unresolved_dispatch_receipt(document: &Document) -> Result<(), String> {
    if let Some(receipt) = document
        .external_receipts
        .iter()
        .find(|receipt| receipt.is_unresolved())
    {
        return Err(format!(
            "外部回执 {} 尚未人工核实，不能派发；请先核对并登记结果",
            receipt.receipt_id
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ActiveDispatch, DispatchLease, DispatchRuntime};
    use crate::task_process::ProcessControl;

    #[test]
    fn dispatch_lock_recovers_after_poison() {
        let runtime = DispatchRuntime::default();
        let active = runtime.active.clone();
        let _ = std::thread::spawn(move || {
            let _guard = active.lock().expect("lock active dispatch");
            panic!("poison active dispatch lock");
        })
        .join();

        assert!(runtime.active.is_poisoned());
        assert!(runtime.lock_active().is_empty());
    }

    #[test]
    fn dispatch_runtime_notifies_on_acquire_and_terminal_release() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let runtime = DispatchRuntime::with_change_notifier(sender);
        let dispatch = |token| ActiveDispatch {
            token,
            task_id: "task-1".into(),
            project_id: "project-1".into(),
            generation: 1,
            control: ProcessControl::new(),
        };

        runtime.activate(dispatch(1)).unwrap();
        assert!(receiver.try_recv().is_ok());
        assert!(runtime.activate(dispatch(2)).is_err());
        assert!(receiver.try_recv().is_err());

        let wrong = DispatchLease {
            runtime: runtime.clone(),
            token: 2,
            task_id: "task-1".into(),
            generation: 1,
        };
        drop(wrong);
        assert!(runtime.lock_active().len() == 1);
        assert!(receiver.try_recv().is_err());

        let lease = DispatchLease {
            runtime: runtime.clone(),
            token: 1,
            task_id: "task-1".into(),
            generation: 1,
        };
        drop(lease);
        assert!(runtime.lock_active().is_empty());
        assert!(receiver.try_recv().is_ok());
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn dispatch_notifications_do_not_block_terminal_cleanup() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        drop(receiver);
        let runtime = DispatchRuntime::with_change_notifier(sender);
        runtime
            .activate(ActiveDispatch {
                token: 1,
                task_id: "task-1".into(),
                project_id: "project-1".into(),
                generation: 1,
                control: ProcessControl::new(),
            })
            .unwrap();
        let lease = DispatchLease {
            runtime: runtime.clone(),
            token: 1,
            task_id: "task-1".into(),
            generation: 1,
        };
        drop(lease);
        assert!(runtime.lock_active().is_empty());
    }
}
