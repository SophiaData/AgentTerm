//! Main-task ledger integration for daemon-owned workflows.
//!
//! The main ledger is the only source of capacity and FIFO order. SQLite keeps
//! workflow payloads and a projection of the queue only so the daemon can
//! resume after a crash and validate request identity.

use super::*;
use agentterm_core::automation::{
    WORKFLOW_MAIN_INTENT_CLAIM, WORKFLOW_MAIN_INTENT_PROMOTE, WorkflowDispatch, WorkflowMainIntent,
    WorkflowMainSlot, workflow_default_run_id, workflow_queue_request_id,
};
use agentterm_core::protocol::MainTaskCapacity;
use agentterm_core::task_ledger::{
    ActiveTaskSlot, Ledger, LedgerError, Phase, QueueSnapshot, owner_has_exited,
};

const LEDGER_RETRY_LIMIT: usize = 32;
pub(super) const WORKFLOW_LEDGER_LOCK: &str = "workflow-ledger";

pub(super) struct ClaimedWorkflowSlot {
    pub(super) slot: WorkflowMainSlot,
    pub(super) intent: WorkflowMainIntent,
}

struct WorkflowMainSlotReconcileData {
    mappings: Vec<WorkflowMainSlot>,
    occupied_tasks: Vec<(String, String)>,
    task_occupied: Vec<(String, bool)>,
}

impl BoardService {
    pub(super) fn main_task_ledger(&self) -> Result<Ledger, RpcError> {
        let ledger = Ledger::at(&self.main_ledger_path).map_err(ledger_rpc_error)?;
        match ledger.queue_snapshot() {
            Ok(_) => Ok(ledger),
            Err(LedgerError::NotInitialized) => {
                ledger.initialize().map_err(ledger_rpc_error)?;
                Ok(ledger)
            }
            Err(error) => Err(ledger_rpc_error(error)),
        }
    }

    pub(super) fn main_task_capacity_snapshot(&self) -> Result<MainTaskCapacity, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let snapshot = self
            .main_task_ledger()?
            .queue_snapshot()
            .map_err(ledger_rpc_error)?;
        Ok(capacity_view(&snapshot))
    }

    pub(super) fn set_main_task_capacity(
        &self,
        expected_revision: u64,
        capacity: u8,
    ) -> Result<MainTaskCapacity, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let snapshot = self
            .main_task_ledger()?
            .set_max_active_main_tasks(expected_revision, capacity)
            .map_err(ledger_rpc_error)?;
        Ok(capacity_view(&snapshot))
    }

    pub(super) fn reconcile_workflow_state_locked(&self) -> Result<(), RpcError> {
        self.recover_workflow_main_intents()?;
        self.reconcile_workflow_main_slots()?;
        self.sync_workflow_queue_projections()?;
        Ok(())
    }

    pub(super) fn reconcile_workflow_state_after_open(&self) -> Result<(), RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()
    }

    /// Claim one main slot for a workflow task. The persisted intent stays
    /// present until the caller has committed its SQLite workflow projection
    /// and calls `complete_workflow_claim`.
    pub(super) fn claim_workflow_main_slot(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> Result<ClaimedWorkflowSlot, RpcError> {
        let ledger = self.main_task_ledger()?;
        let before = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
        let min_generation = before
            .generation
            .checked_add(1)
            .ok_or_else(|| protocol::error("INTERNAL", "主账本代次已耗尽", false))?;
        let mut intent = WorkflowMainIntent {
            task_id: task_id.to_owned(),
            kind: WORKFLOW_MAIN_INTENT_CLAIM.to_owned(),
            project_id: project_id.to_owned(),
            owner_id: self.workflow_owner_id.clone(),
            min_generation,
            generation: None,
            request_id: None,
            sequence: None,
            dispatch_json: None,
        };
        self.save_workflow_main_intent(&intent)?;
        let snapshot = ledger
            .claim_checked(task_id, project_id, &self.workflow_owner_id, || Ok(()))
            .map_err(|error| {
                let _ = self.delete_workflow_main_intent(&intent);
                ledger_rpc_error(error)
            })?;
        let slot = WorkflowMainSlot {
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
            owner_id: self.workflow_owner_id.clone(),
            generation: snapshot.generation,
        };
        intent.generation = Some(slot.generation);
        if let Err(error) = self.save_workflow_main_intent(&intent) {
            let _ = self.cancel_reserved_workflow_main_slot(&slot);
            return Err(error);
        }
        if let Err(error) = self.save_workflow_main_slot(&slot) {
            if self.cancel_reserved_workflow_main_slot(&slot).is_ok() {
                let _ = self.delete_workflow_main_intent(&intent);
            }
            return Err(error);
        }
        Ok(ClaimedWorkflowSlot { slot, intent })
    }

    pub(super) fn complete_workflow_claim(
        &self,
        claimed: &ClaimedWorkflowSlot,
    ) -> Result<(), RpcError> {
        self.delete_workflow_main_intent(&claimed.intent)?;
        Ok(())
    }

    pub(super) fn abort_workflow_claim(
        &self,
        claimed: &ClaimedWorkflowSlot,
    ) -> Result<(), RpcError> {
        self.cancel_reserved_workflow_main_slot(&claimed.slot)?;
        let _ = self.delete_workflow_main_intent(&claimed.intent)?;
        Ok(())
    }

    fn workflow_main_intents(&self) -> Result<Vec<WorkflowMainIntent>, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.workflow_main_intents(),
        )
    }

    fn workflow_main_intent(&self, task_id: &str) -> Result<Option<WorkflowMainIntent>, RpcError> {
        let task_id = task_id.to_owned();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_main_intent(&task_id),
        )
    }

    fn save_workflow_main_intent(&self, intent: &WorkflowMainIntent) -> Result<(), RpcError> {
        let intent = intent.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.save_workflow_main_intent(&intent, now_millis()),
        )
    }

    fn delete_workflow_main_intent(&self, intent: &WorkflowMainIntent) -> Result<bool, RpcError> {
        let intent = intent.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.delete_workflow_main_intent(&intent),
        )
    }

    pub(super) fn workflow_main_slot_for_task(
        &self,
        task_id: &str,
    ) -> Result<Option<WorkflowMainSlot>, RpcError> {
        self.execute(None, ChangeKind::None, |_| Vec::new(), {
            let task_id = task_id.to_owned();
            move |repository| repository.workflow_main_slot(&task_id)
        })
    }

    pub(super) fn save_workflow_main_slot(&self, slot: &WorkflowMainSlot) -> Result<(), RpcError> {
        let slot = slot.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.save_workflow_main_slot(&slot, now_millis()),
        )
    }

    pub(super) fn delete_workflow_main_slot(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<bool, RpcError> {
        let task_id = task_id.to_owned();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.delete_workflow_main_slot(&task_id, generation),
        )
    }

    /// Promote the authoritative main-ledger queue front for one explicit
    /// workflow promotion. The durable intent is written before `promote_next`
    /// and retained until the SQLite projection has been materialized.
    pub(super) fn promote_workflow_main_slot(
        &self,
        request: &WorkflowDispatch,
        project_id: &str,
        expected_sequence: Option<i64>,
    ) -> Result<ClaimedWorkflowSlot, RpcError> {
        let mut request = request.clone();
        if request.now == 0 {
            request.now = now_millis();
        }
        if request.daemon_instance_id.trim().is_empty() {
            request.daemon_instance_id = self.daemon_instance_id.clone();
        }
        if request.run_id.trim().is_empty() {
            request.run_id = workflow_default_run_id(&request.issue_id, request.now);
        }
        let ledger = self.main_task_ledger()?;
        let first = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
        let min_generation = first
            .generation
            .checked_add(1)
            .ok_or_else(|| protocol::error("INTERNAL", "主账本代次已耗尽", false))?;
        let dispatch_json = serde_json::to_string(&request)
            .map_err(|_| protocol::error("INVALID_PARAMS", "工作流派发参数无法序列化", false))?;
        let projections = self.workflow_queue_projections()?;
        let (sequence, request_id) = match expected_sequence {
            Some(expected_sequence) => {
                let Some((sequence, cancelled, stored_request_id, queued)) =
                    projections.into_iter().find(|(sequence, _, _, queued)| {
                        *sequence == expected_sequence && queued.dispatch.task_id == request.task_id
                    })
                else {
                    return Err(protocol::error(
                        "CONFLICT",
                        "promotion 请求的 SQLite 队列投影已变化",
                        false,
                    ));
                };
                if cancelled {
                    return Err(protocol::error(
                        "CONFLICT",
                        "promotion 请求的 SQLite 队列投影已取消",
                        false,
                    ));
                }
                let original_request_id =
                    Self::projection_request_id(stored_request_id.as_deref(), &queued.dispatch)?;
                let mut validation_request = request.clone();
                if queued.dispatch.worktree_id.is_empty() {
                    validation_request.worktree_id.clear();
                }
                if Self::main_queue_request_id(&validation_request)? != original_request_id {
                    return Err(protocol::error(
                        "CONFLICT",
                        "工作流排队项或绑定参数已变化",
                        false,
                    ));
                }
                (sequence, original_request_id)
            }
            None => {
                let request_id = Self::main_queue_request_id(&request)?;
                let Some((sequence, _, _, _)) =
                    projections
                        .into_iter()
                        .find(|(_, cancelled, stored_request_id, queued)| {
                            !*cancelled
                                && queued.dispatch.task_id == request.task_id
                                && stored_request_id.as_deref() == Some(request_id.as_str())
                        })
                else {
                    return Err(protocol::error(
                        "CONFLICT",
                        "主账本队首缺少匹配的 SQLite 载荷投影",
                        false,
                    ));
                };
                (sequence, request_id)
            }
        };
        let mut intent = WorkflowMainIntent {
            task_id: request.task_id.clone(),
            kind: WORKFLOW_MAIN_INTENT_PROMOTE.to_owned(),
            project_id: project_id.to_owned(),
            owner_id: self.workflow_owner_id.clone(),
            min_generation,
            generation: None,
            request_id: Some(request_id.clone()),
            sequence: Some(sequence),
            dispatch_json: Some(dispatch_json),
        };
        if !first.queue.first().is_some_and(|front| {
            front.task_id == request.task_id
                && front.project_id == project_id
                && front.request_id == request_id
        }) {
            return Err(protocol::error(
                "CONFLICT",
                "主账本队首已变化，不能越过 FIFO",
                false,
            ));
        }
        self.save_workflow_main_intent(&intent)?;
        for attempt in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            let Some(front) = snapshot.queue.first().cloned() else {
                return Err(protocol::error(
                    "CONFLICT",
                    "主账本队列已空，无法晋升",
                    false,
                ));
            };
            if front.task_id != request.task_id
                || front.project_id != project_id
                || front.request_id != request_id
            {
                return Err(protocol::error(
                    "CONFLICT",
                    "主账本队首已变化，不能越过 FIFO",
                    false,
                ));
            }
            match ledger.promote_next(
                &self.workflow_owner_id,
                snapshot.revision,
                &front,
                |_, _| Ok(()),
            ) {
                Ok(after) => {
                    let active = after
                        .active_tasks
                        .iter()
                        .find(|slot| {
                            slot.task.task_id == request.task_id
                                && slot.task.project_id == project_id
                                && slot.task.owner_id == self.workflow_owner_id
                        })
                        .cloned()
                        .ok_or_else(|| {
                            protocol::error("INTERNAL", "主账本晋升后缺少精确 active 槽位", false)
                        })?;
                    let slot = WorkflowMainSlot {
                        task_id: request.task_id.clone(),
                        project_id: project_id.to_owned(),
                        owner_id: self.workflow_owner_id.clone(),
                        generation: active.generation,
                    };
                    intent.generation = Some(slot.generation);
                    self.save_workflow_main_intent(&intent)?;
                    self.bind_workflow_main_slot(&slot)?;
                    return Ok(ClaimedWorkflowSlot { slot, intent });
                }
                Err(LedgerError::Stale | LedgerError::LockUnavailable)
                    if attempt + 1 < LEDGER_RETRY_LIMIT =>
                {
                    continue;
                }
                Err(error) => return Err(ledger_rpc_error(error)),
            }
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能晋升工作流队首",
            true,
        ))
    }

    pub(super) fn complete_workflow_promote(
        &self,
        claimed: &ClaimedWorkflowSlot,
    ) -> Result<(), RpcError> {
        if let Some(sequence) = claimed.intent.sequence {
            let _ =
                self.remove_workflow_queue_projection_if_present(&claimed.slot.task_id, sequence)?;
        }
        let _ = self.delete_workflow_main_intent(&claimed.intent)?;
        Ok(())
    }

    pub(super) fn abort_workflow_promote(
        &self,
        claimed: &ClaimedWorkflowSlot,
    ) -> Result<(), RpcError> {
        self.cancel_reserved_workflow_main_slot(&claimed.slot)?;
        let _ = self.delete_workflow_main_intent(&claimed.intent)?;
        Ok(())
    }

    fn replace_workflow_main_slot(
        &self,
        expected: &WorkflowMainSlot,
        next: &WorkflowMainSlot,
    ) -> Result<(), RpcError> {
        let expected = expected.clone();
        let next = next.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.replace_workflow_main_slot(&expected, &next, now_millis()),
        )
    }

    fn bind_workflow_main_slot(&self, slot: &WorkflowMainSlot) -> Result<(), RpcError> {
        match self.workflow_main_slot_for_task(&slot.task_id)? {
            None => self.save_workflow_main_slot(slot),
            Some(existing) if existing == *slot => Ok(()),
            Some(existing)
                if existing.project_id == slot.project_id
                    && existing.generation == slot.generation =>
            {
                self.replace_workflow_main_slot(&existing, slot)
            }
            Some(_) => Err(protocol::error(
                "CONFLICT",
                "任务已有另一个主账本槽票据，拒绝覆盖",
                false,
            )),
        }
    }

    /// Cancel an untouched workflow reservation after a daemon-side dispatch
    /// precondition failed. Exact generation matching prevents deleting a
    /// newer slot admitted after a retry.
    pub(super) fn cancel_reserved_workflow_main_slot(
        &self,
        slot: &WorkflowMainSlot,
    ) -> Result<(), RpcError> {
        let ledger = self.main_task_ledger()?;
        for attempt in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            let Some(active) = active_slot_for_task(&snapshot, &slot.task_id) else {
                self.delete_workflow_main_slot(&slot.task_id, slot.generation)?;
                return Ok(());
            };
            if active.generation != slot.generation
                || active.task.project_id != slot.project_id
                || active.task.owner_id != slot.owner_id
            {
                // A newer slot or a different identity proves that this exact
                // slot no longer exists. Only remove the old exact mapping.
                self.delete_workflow_main_slot(&slot.task_id, slot.generation)?;
                return Ok(());
            }
            match ledger.cancel_reservation_exact(
                &slot.project_id,
                &slot.owner_id,
                &slot.task_id,
                slot.generation,
                snapshot.revision,
            ) {
                Ok(_) => {
                    self.delete_workflow_main_slot(&slot.task_id, slot.generation)?;
                    return Ok(());
                }
                Err(LedgerError::Stale | LedgerError::LockUnavailable)
                    if attempt + 1 < LEDGER_RETRY_LIMIT =>
                {
                    continue;
                }
                Err(LedgerError::CannotRelease) => {
                    return Err(protocol::error(
                        "CONFLICT",
                        "工作流派发已进入执行状态，不能取消主任务预留",
                        false,
                    ));
                }
                Err(LedgerError::Stale | LedgerError::LockUnavailable) => {
                    return Err(protocol::error(
                        "LEDGER_BUSY",
                        "主账本持续变化，未能确认取消工作流预留",
                        true,
                    ));
                }
                Err(error) => return Err(ledger_rpc_error(error)),
            }
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能取消工作流预留，请重试",
            true,
        ))
    }

    /// Release exactly the slot bound to `slot`, never a newer generation that
    /// may have been admitted for the same board task after resume.
    pub(super) fn release_workflow_main_slot(
        &self,
        slot: &WorkflowMainSlot,
    ) -> Result<(), RpcError> {
        let ledger = self.main_task_ledger()?;
        for attempt in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            let Some(active) = active_slot_for_task(&snapshot, &slot.task_id) else {
                self.delete_workflow_main_slot(&slot.task_id, slot.generation)?;
                return Ok(());
            };
            if active.task.project_id != slot.project_id || active.generation != slot.generation {
                // A late transition for an old generation must never release a
                // newer slot. Remove only the stale exact mapping.
                self.delete_workflow_main_slot(&slot.task_id, slot.generation)?;
                return Ok(());
            }
            let active_slot = WorkflowMainSlot {
                task_id: slot.task_id.clone(),
                project_id: active.task.project_id.clone(),
                owner_id: active.task.owner_id.clone(),
                generation: active.generation,
            };
            let current_slot = if active.task.owner_id == slot.owner_id {
                active_slot
            } else if active.task.owner_id == self.workflow_owner_id
                && owner_has_exited(&slot.owner_id)
            {
                self.replace_workflow_main_slot(slot, &active_slot)?;
                active_slot
            } else {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流槽位归属已变化，不能用旧票据释放",
                    false,
                ));
            };
            if current_slot.owner_id != self.workflow_owner_id
                && !owner_has_exited(&current_slot.owner_id)
            {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流旧进程仍存活，禁止释放主任务槽位",
                    false,
                ));
            }
            if !matches!(
                active.task.phase,
                Phase::WaitingInput | Phase::RecoveryRequired | Phase::RecoveredReserved
            ) {
                match ledger.set_phase_exact(
                    &current_slot.project_id,
                    &current_slot.owner_id,
                    &current_slot.task_id,
                    current_slot.generation,
                    snapshot.revision,
                    Phase::WaitingInput,
                ) {
                    Ok(_) => continue,
                    Err(LedgerError::Stale | LedgerError::LockUnavailable)
                        if attempt + 1 < LEDGER_RETRY_LIMIT =>
                    {
                        continue;
                    }
                    Err(error) => return Err(ledger_rpc_error(error)),
                }
            }
            match ledger.release_completed_or_recovered_checked_exact(
                &current_slot.project_id,
                &current_slot.owner_id,
                &current_slot.task_id,
                current_slot.generation,
                snapshot.revision,
                |_| Ok(()),
            ) {
                Ok(_) => {
                    self.delete_workflow_main_slot(&current_slot.task_id, current_slot.generation)?;
                    return Ok(());
                }
                Err(
                    LedgerError::Stale | LedgerError::CannotRelease | LedgerError::LockUnavailable,
                ) if attempt + 1 < LEDGER_RETRY_LIMIT => {
                    continue;
                }
                Err(error) => return Err(ledger_rpc_error(error)),
            }
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能安全释放工作流槽位，请重试",
            true,
        ))
    }

    /// Ensure an already-occupied workflow task has exactly one main-ledger
    /// slot. Used for resume and for deterministic migration of legacy active
    /// workflow data; capacity failure is fail-closed.
    pub(super) fn ensure_workflow_main_slot(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> Result<WorkflowMainSlot, RpcError> {
        let ledger = self.main_task_ledger()?;
        for _ in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            if let Some(active) = active_slot_for_task(&snapshot, task_id).cloned() {
                if active.task.project_id != project_id {
                    return Err(protocol::error(
                        "CONFLICT",
                        "任务已被其他主任务路径占用，不能接管为工作流槽位",
                        false,
                    ));
                }
                if let Some(existing) = self.workflow_main_slot_for_task(task_id)?
                    && (existing.generation != active.generation
                        || existing.project_id != active.task.project_id)
                {
                    if active.task.owner_id != self.workflow_owner_id
                        && !owner_has_exited(&active.task.owner_id)
                    {
                        return Err(protocol::error(
                            "RECOVERY_REQUIRED",
                            "任务活跃槽位归属仍在运行，不能替换主账本票据",
                            false,
                        ));
                    }
                    self.delete_workflow_main_slot(task_id, existing.generation)?;
                }
                return self.adopt_workflow_active_slot(&active);
            }
            if let Some(existing) = self.workflow_main_slot_for_task(task_id)? {
                // No matching active slot remains. Remove only the stale exact
                // ticket before admitting a fresh exact generation.
                self.delete_workflow_main_slot(task_id, existing.generation)?;
                continue;
            }
            let claimed = self.claim_workflow_main_slot(task_id, project_id)?;
            // Business state is already occupied here, so the exact mapping
            // can be marked complete immediately.
            self.complete_workflow_claim(&claimed)?;
            return Ok(claimed.slot);
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能绑定工作流槽位，请重试",
            true,
        ))
    }

    fn adopt_workflow_active_slot(
        &self,
        active: &ActiveTaskSlot,
    ) -> Result<WorkflowMainSlot, RpcError> {
        let slot = WorkflowMainSlot {
            task_id: active.task.task_id.clone(),
            project_id: active.task.project_id.clone(),
            owner_id: active.task.owner_id.clone(),
            generation: active.generation,
        };
        let slot = if slot.owner_id == self.workflow_owner_id {
            slot
        } else {
            if !owner_has_exited(&slot.owner_id) {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流旧进程仍存活，禁止接管主任务槽位",
                    false,
                ));
            }
            self.recover_workflow_owner_slot(&slot)?
        };
        self.bind_workflow_main_slot(&slot)?;
        Ok(slot)
    }

    fn recover_workflow_owner_slot(
        &self,
        slot: &WorkflowMainSlot,
    ) -> Result<WorkflowMainSlot, RpcError> {
        let ledger = self.main_task_ledger()?;
        for attempt in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            let Some(active) = snapshot.active_tasks.iter().find(|active| {
                active.task.task_id == slot.task_id
                    && active.task.project_id == slot.project_id
                    && active.generation == slot.generation
            }) else {
                return Err(protocol::error(
                    "CONFLICT",
                    "旧工作流主任务槽位已不存在，不能猜测新代次",
                    false,
                ));
            };
            let next = WorkflowMainSlot {
                task_id: slot.task_id.clone(),
                project_id: slot.project_id.clone(),
                owner_id: self.workflow_owner_id.clone(),
                generation: slot.generation,
            };
            if active.task.owner_id == self.workflow_owner_id {
                self.bind_workflow_main_slot(&next)?;
                return Ok(next);
            }
            if !owner_has_exited(&active.task.owner_id) {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流旧进程仍存活，不能精确接回主任务槽位",
                    false,
                ));
            }
            let result = if active.task.phase.is_reserved() {
                ledger.recover_reservation_exact(
                    &next.project_id,
                    &next.owner_id,
                    &next.task_id,
                    next.generation,
                    snapshot.revision,
                    false,
                )
            } else {
                ledger.resume_after_recovery_exact(
                    &next.project_id,
                    &next.owner_id,
                    &next.task_id,
                    next.generation,
                    snapshot.revision,
                )
            };
            match result {
                Ok(_) => {
                    self.bind_workflow_main_slot(&next)?;
                    return Ok(next);
                }
                Err(LedgerError::Stale | LedgerError::LockUnavailable)
                    if attempt + 1 < LEDGER_RETRY_LIMIT =>
                {
                    continue;
                }
                Err(error) => return Err(ledger_rpc_error(error)),
            }
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能接回工作流槽位",
            true,
        ))
    }

    /// After any workflow state transition, release the slot only when the
    /// task no longer owns an occupied run, lease, or open parallel group.
    pub(super) fn reconcile_workflow_task_slot(&self, task_id: &str) -> Result<(), RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.recover_workflow_main_intents_for_task(task_id)?;
        self.reconcile_workflow_task_slot_locked(task_id)
    }

    pub(super) fn reconcile_workflow_task_slot_locked(
        &self,
        task_id: &str,
    ) -> Result<(), RpcError> {
        let (occupied, project_id) = self.execute(None, ChangeKind::None, |_| Vec::new(), {
            let task_id = task_id.to_owned();
            move |repository| {
                Ok((
                    repository.workflow_task_occupied(&task_id)?,
                    repository.workflow_task_project_id(&task_id)?,
                ))
            }
        })?;
        if occupied {
            self.ensure_workflow_main_slot(task_id, &project_id)?;
            return Ok(());
        }
        if let Some(slot) = self.workflow_main_slot_for_task(task_id)? {
            self.release_workflow_main_slot(&slot)?;
        }
        Ok(())
    }

    fn recover_workflow_main_intents_for_task(&self, task_id: &str) -> Result<(), RpcError> {
        if let Some(intent) = self.workflow_main_intent(task_id)? {
            self.recover_workflow_main_intent(&intent)?;
        }
        Ok(())
    }

    fn recover_workflow_main_intents(&self) -> Result<(), RpcError> {
        let intents = self.workflow_main_intents()?;
        for intent in intents {
            self.recover_workflow_main_intent(&intent)?;
        }
        Ok(())
    }

    fn recover_workflow_main_intent(&self, intent: &WorkflowMainIntent) -> Result<(), RpcError> {
        if intent.owner_id != self.workflow_owner_id && !owner_has_exited(&intent.owner_id) {
            return Err(protocol::error(
                "RECOVERY_REQUIRED",
                "工作流旧进程仍存活，不能恢复其主任务意图",
                false,
            ));
        }
        let snapshot = self
            .main_task_ledger()?
            .queue_snapshot()
            .map_err(ledger_rpc_error)?;
        let Some(active) = active_slot_for_task(&snapshot, &intent.task_id).cloned() else {
            return self.recover_absent_workflow_intent(intent, &snapshot);
        };
        if active.task.project_id != intent.project_id
            || active.generation < intent.min_generation
            || intent
                .generation
                .is_some_and(|generation| generation != active.generation)
        {
            return Err(protocol::error(
                "CONFLICT",
                "主账本活跃槽位与工作流恢复意图的精确身份不一致",
                false,
            ));
        }
        if active.task.owner_id != self.workflow_owner_id
            && active.task.owner_id != intent.owner_id
            && !owner_has_exited(&active.task.owner_id)
        {
            return Err(protocol::error(
                "RECOVERY_REQUIRED",
                "工作流槽位已归属其他仍存活进程，拒绝恢复",
                false,
            ));
        }
        let slot = WorkflowMainSlot {
            task_id: intent.task_id.clone(),
            project_id: intent.project_id.clone(),
            owner_id: active.task.owner_id.clone(),
            generation: active.generation,
        };
        if intent.kind == WORKFLOW_MAIN_INTENT_CLAIM {
            self.recover_claim_intent(intent, &active, &slot)
        } else if intent.kind == WORKFLOW_MAIN_INTENT_PROMOTE {
            self.recover_promote_intent(intent, &slot)
        } else {
            Err(protocol::error(
                "INTERNAL",
                "未知的工作流主任务意图类型",
                false,
            ))
        }
    }

    fn recover_absent_workflow_intent(
        &self,
        intent: &WorkflowMainIntent,
        snapshot: &QueueSnapshot,
    ) -> Result<(), RpcError> {
        let queued = snapshot.queue.iter().any(|item| {
            item.task_id == intent.task_id
                && item.project_id == intent.project_id
                && intent.request_id.as_deref() == Some(item.request_id.as_str())
        });
        if intent.kind == WORKFLOW_MAIN_INTENT_CLAIM || queued {
            let _ = self.delete_workflow_main_intent(intent)?;
            return Ok(());
        }
        let projection_exists = self.workflow_queue_projections()?.into_iter().any(
            |(sequence, cancelled, stored_request_id, queued)| {
                !cancelled
                    && intent.sequence == Some(sequence)
                    && queued.dispatch.task_id == intent.task_id
                    && Self::projection_request_id(stored_request_id.as_deref(), &queued.dispatch)
                        .is_ok_and(|request_id| {
                            intent.request_id.as_deref() == Some(request_id.as_str())
                        })
            },
        );
        if projection_exists {
            if let Some(dispatch_json) = intent.dispatch_json.as_deref()
                && let Ok(dispatch) = serde_json::from_str::<WorkflowDispatch>(dispatch_json)
                && !dispatch.run_id.trim().is_empty()
                && self.workflow_run_exists(&dispatch.run_id)?
            {
                if let Some(sequence) = intent.sequence {
                    let _ = self
                        .remove_workflow_queue_projection_if_present(&intent.task_id, sequence)?;
                }
                let _ = self.delete_workflow_main_intent(intent)?;
                return Ok(());
            }
            return Err(protocol::error(
                "CONFLICT",
                "主账本 promotion 意图已落但精确 active 槽位缺失，拒绝猜测 generation",
                false,
            ));
        }
        let _ = self.delete_workflow_main_intent(intent)?;
        Ok(())
    }

    fn recover_claim_intent(
        &self,
        intent: &WorkflowMainIntent,
        active: &ActiveTaskSlot,
        slot: &WorkflowMainSlot,
    ) -> Result<(), RpcError> {
        if slot.owner_id != self.workflow_owner_id {
            if !owner_has_exited(&slot.owner_id) {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流旧进程仍存活，不能恢复其 claim 意图",
                    false,
                ));
            }
            if !active.task.phase.is_reserved() {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "旧工作流槽位已进入执行状态，禁止交由新进程接管",
                    false,
                ));
            }
            let recovered = self.recover_workflow_owner_slot(&WorkflowMainSlot {
                task_id: slot.task_id.clone(),
                project_id: slot.project_id.clone(),
                owner_id: slot.owner_id.clone(),
                generation: slot.generation,
            })?;
            let occupied = self.execute(None, ChangeKind::None, |_| Vec::new(), {
                let task_id = intent.task_id.clone();
                move |repository| repository.workflow_task_occupied(&task_id)
            })?;
            if occupied {
                self.bind_workflow_main_slot(&recovered)?;
                let _ = self.delete_workflow_main_intent(intent)?;
                return Ok(());
            }
            self.release_workflow_main_slot(&recovered)?;
            let _ = self.delete_workflow_main_intent(intent)?;
            return Ok(());
        }
        let occupied = self.execute(None, ChangeKind::None, |_| Vec::new(), {
            let task_id = intent.task_id.clone();
            move |repository| repository.workflow_task_occupied(&task_id)
        })?;
        if occupied {
            self.bind_workflow_main_slot(slot)?;
            let _ = self.delete_workflow_main_intent(intent)?;
            return Ok(());
        }
        if active.task.phase.is_reserved() {
            self.cancel_reserved_workflow_main_slot(slot)?;
            let _ = self.delete_workflow_main_intent(intent)?;
            return Ok(());
        }
        Err(protocol::error(
            "CONFLICT",
            "工作流主任务预留已进入执行状态，但 SQLite 业务占用不存在，保持阻断",
            false,
        ))
    }

    fn recover_promote_intent(
        &self,
        intent: &WorkflowMainIntent,
        slot: &WorkflowMainSlot,
    ) -> Result<(), RpcError> {
        let recovered_slot = if slot.owner_id != self.workflow_owner_id {
            if !owner_has_exited(&slot.owner_id) {
                return Err(protocol::error(
                    "RECOVERY_REQUIRED",
                    "工作流旧进程仍存活，不能恢复其 promotion 意图",
                    false,
                ));
            }
            self.recover_workflow_owner_slot(slot)?
        } else {
            slot.clone()
        };
        let mapped_slot = self
            .workflow_main_slot_for_task(&intent.task_id)?
            .filter(|mapped| {
                mapped.project_id == intent.project_id
                    && mapped.generation == recovered_slot.generation
                    && mapped.owner_id == self.workflow_owner_id
            })
            .ok_or_else(|| {
                protocol::error(
                    "RECOVERY_REQUIRED",
                    "promotion 意图尚未完成精确槽位接管",
                    false,
                )
            })?;
        let slot = &mapped_slot;
        let Some(dispatch_json) = intent.dispatch_json.as_deref() else {
            return Err(protocol::error(
                "CONFLICT",
                "promotion 意图缺少持久化派发载荷",
                false,
            ));
        };
        let dispatch: WorkflowDispatch = serde_json::from_str(dispatch_json)
            .map_err(|_| protocol::error("CONFLICT", "promotion 意图载荷损坏", false))?;
        if dispatch.now == 0
            || dispatch.daemon_instance_id.trim().is_empty()
            || dispatch.run_id.trim().is_empty()
        {
            return Err(protocol::error(
                "CONFLICT",
                "promotion 意图载荷缺少固化身份，禁止恢复时补写",
                false,
            ));
        }
        if dispatch.task_id != intent.task_id {
            return Err(protocol::error(
                "CONFLICT",
                "promotion 意图载荷与主账本请求身份不一致",
                false,
            ));
        }
        let mut unbound_dispatch = dispatch.clone();
        unbound_dispatch.worktree_id.clear();
        let dispatch_request_id = Self::main_queue_request_id(&dispatch)?;
        let unbound_request_id = Self::main_queue_request_id(&unbound_dispatch)?;
        if intent.request_id.as_deref() != Some(dispatch_request_id.as_str())
            && (dispatch.worktree_id.is_empty()
                || intent.request_id.as_deref() != Some(unbound_request_id.as_str()))
        {
            return Err(protocol::error(
                "CONFLICT",
                "promotion 意图载荷与主账本请求身份不一致",
                false,
            ));
        }
        let persisted = intent.clone();
        self.bind_workflow_main_slot(slot)?;

        let projection = match persisted.sequence {
            Some(sequence) => self.workflow_queue_projections()?.into_iter().find(
                |(row_sequence, _, _, queued)| {
                    *row_sequence == sequence && queued.dispatch.task_id == persisted.task_id
                },
            ),
            None => None,
        };
        let projection_sequence = if let Some((sequence, cancelled, _, queued)) = &projection {
            if *cancelled {
                return Err(protocol::error(
                    "CONFLICT",
                    "promotion 对应的 SQLite 队列投影已取消，拒绝继续",
                    false,
                ));
            }
            if Some(Self::main_queue_request_id(&queued.dispatch)?) != persisted.request_id {
                return Err(protocol::error(
                    "CONFLICT",
                    "promotion 对应 SQLite 投影的请求身份已变化",
                    false,
                ));
            }
            Some(*sequence)
        } else {
            None
        };

        let run_exists = self.workflow_run_exists(&dispatch.run_id)?;
        if let Some(sequence) = projection_sequence {
            if !run_exists {
                let dispatch_for_db = dispatch.clone();
                self.execute(
                    None,
                    ChangeKind::Workflow,
                    |result: &WorkflowDispatchResult| result.comms.clone(),
                    move |repository| {
                        repository
                            .promote_workflow_with_main_ledger_admission(&dispatch_for_db, sequence)
                    },
                )?;
            }
            let _ =
                self.remove_workflow_queue_projection_if_present(&persisted.task_id, sequence)?;
        } else if !run_exists {
            return Err(protocol::error(
                "CONFLICT",
                "promotion 投影已消费但 SQLite 运行尚未创建，保持阻断",
                false,
            ));
        }
        let _ = self.delete_workflow_main_intent(&persisted)?;
        Ok(())
    }

    pub(super) fn workflow_queue_projections(
        &self,
    ) -> Result<Vec<agentterm_core::automation::WorkflowQueueProjection>, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.workflow_queue_projections(),
        )
    }

    fn workflow_run_exists(&self, run_id: &str) -> Result<bool, RpcError> {
        let run_id = run_id.to_owned();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_run_exists(&run_id),
        )
    }

    pub(super) fn remove_workflow_queue_projection_if_present(
        &self,
        task_id: &str,
        sequence: i64,
    ) -> Result<bool, RpcError> {
        let task_id = task_id.to_owned();
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.remove_workflow_queue_projection_if_present(&task_id, sequence)
            },
        )
    }

    /// Reconcile every workflow slot with SQLite before exposing or changing
    /// global capacity. Legacy active work is migrated if capacity permits;
    /// otherwise this method fails closed.
    pub(super) fn reconcile_workflow_main_slots(&self) -> Result<(), RpcError> {
        let WorkflowMainSlotReconcileData {
            mappings,
            occupied_tasks,
            task_occupied,
        } = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| {
                let mappings = repository.workflow_main_slots()?;
                let occupied_tasks = repository.occupied_workflow_tasks()?;
                let mut task_occupied = Vec::with_capacity(mappings.len());
                for slot in &mappings {
                    task_occupied.push((
                        slot.task_id.clone(),
                        repository.workflow_task_occupied(&slot.task_id)?,
                    ));
                }
                Ok(WorkflowMainSlotReconcileData {
                    mappings,
                    occupied_tasks,
                    task_occupied,
                })
            },
        )?;
        let active_intents = self.workflow_main_intents()?;

        for slot in &mappings {
            let occupied = task_occupied
                .iter()
                .find(|(task_id, _)| task_id == &slot.task_id)
                .is_some_and(|(_, occupied)| *occupied);
            if occupied {
                self.ensure_workflow_main_slot(&slot.task_id, &slot.project_id)?;
            } else {
                if active_intents.iter().any(|intent| {
                    intent.task_id == slot.task_id && intent.owner_id == self.workflow_owner_id
                }) {
                    continue;
                }
                self.release_workflow_main_slot(slot)?;
            }
        }
        for (task_id, project_id) in occupied_tasks {
            if mappings.iter().all(|slot| slot.task_id != task_id) {
                self.ensure_workflow_main_slot(&task_id, &project_id)?;
            }
        }
        Ok(())
    }

    /// Mirror SQLite workflow payloads into the authoritative main-ledger FIFO
    /// and remove tombstones/projections that the ledger has already consumed.
    pub(super) fn sync_workflow_queue_projections(&self) -> Result<(), RpcError> {
        let projections: Vec<(
            i64,
            bool,
            Option<String>,
            String,
            String,
            agentterm_core::automation::QueuedWorkflow,
        )> = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| {
                let mut rows = Vec::new();
                for (sequence, cancelled, request_id, queued) in
                    repository.workflow_queue_projections()?
                {
                    let project_id =
                        repository.workflow_task_project_id(&queued.dispatch.task_id)?;
                    let stable_request_id =
                        agentterm_core::automation::workflow_queue_request_id(&queued.dispatch)?;
                    rows.push((
                        sequence,
                        cancelled,
                        request_id,
                        project_id,
                        stable_request_id,
                        queued,
                    ));
                }
                Ok(rows)
            },
        )?;
        let ledger = self.main_task_ledger()?;
        for (sequence, cancelled, stored_request_id, project_id, request_id, queued) in projections
        {
            if stored_request_id.as_deref() != Some(request_id.as_str()) {
                let request_id_for_db = request_id.clone();
                self.execute(
                    None,
                    ChangeKind::None,
                    |_| Vec::new(),
                    move |repository| {
                        repository.set_workflow_queue_request_id(sequence, &request_id_for_db)
                    },
                )?;
            }
            let task_id = queued.dispatch.task_id.clone();
            let mut snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            let queued_match = snapshot
                .queue
                .iter()
                .find(|item| item.task_id == task_id && item.request_id == request_id);
            if cancelled {
                if queued_match.is_some() {
                    self.cancel_main_queue_item(&ledger, &task_id, &request_id)?;
                }
                let _ = self.execute(
                    None,
                    ChangeKind::None,
                    |_| Vec::new(),
                    move |repository| {
                        repository.remove_workflow_queue_projection(&task_id, sequence)
                    },
                )?;
                continue;
            }
            if queued_match.is_some() {
                continue;
            }
            if let Some(active) = active_slot_for_task(&snapshot, &task_id) {
                let mapped = self
                    .workflow_main_slot_for_task(&task_id)?
                    .is_some_and(|slot| {
                        slot.project_id == active.task.project_id
                            && slot.owner_id == active.task.owner_id
                            && slot.generation == active.generation
                    });
                if mapped {
                    let _ = self.execute(
                        None,
                        ChangeKind::None,
                        |_| Vec::new(),
                        move |repository| {
                            repository.remove_workflow_queue_projection(&task_id, sequence)
                        },
                    )?;
                    continue;
                }
                return Err(protocol::error(
                    "CONFLICT",
                    "任务同时存在未绑定的活跃工作流与排队投影，拒绝继续",
                    false,
                ));
            }
            let summary = format!("workflow:{}", queued.dispatch.issue_id);
            match ledger.enqueue_with_source(&task_id, &project_id, &request_id, &summary, None) {
                Ok(_) => {}
                Err(LedgerError::QueuePending) => {}
                Err(error) => return Err(ledger_rpc_error(error)),
            }
            snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            if !snapshot
                .queue
                .iter()
                .any(|item| item.task_id == task_id && item.request_id == request_id)
            {
                return Err(protocol::error(
                    "CONFLICT",
                    "工作流排队项未能迁入主账本 FIFO，保持阻断",
                    false,
                ));
            }
        }
        Ok(())
    }

    pub(super) fn cancel_main_queue_item(
        &self,
        ledger: &Ledger,
        task_id: &str,
        request_id: &str,
    ) -> Result<(), RpcError> {
        for attempt in 0..LEDGER_RETRY_LIMIT {
            let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
            if !snapshot
                .queue
                .iter()
                .any(|item| item.task_id == task_id && item.request_id == request_id)
            {
                return Ok(());
            }
            match ledger.cancel_queued(task_id, request_id, snapshot.revision) {
                Ok(_) => return Ok(()),
                Err(LedgerError::Stale | LedgerError::LockUnavailable)
                    if attempt + 1 < LEDGER_RETRY_LIMIT =>
                {
                    continue;
                }
                Err(error) => return Err(ledger_rpc_error(error)),
            }
        }
        Err(protocol::error(
            "LEDGER_BUSY",
            "主账本持续变化，未能取消工作流排队项，请重试",
            true,
        ))
    }

    pub(super) fn main_queue_request_id(dispatch: &WorkflowDispatch) -> Result<String, RpcError> {
        workflow_queue_request_id(dispatch)
            .map_err(|_| protocol::error("INVALID_PARAMS", "工作流排队参数无法序列化", false))
    }

    fn projection_request_id(
        stored_request_id: Option<&str>,
        dispatch: &WorkflowDispatch,
    ) -> Result<String, RpcError> {
        match stored_request_id {
            Some(request_id) => Ok(request_id.to_owned()),
            None => Self::main_queue_request_id(dispatch),
        }
    }
}

pub(super) fn capacity_view(snapshot: &QueueSnapshot) -> MainTaskCapacity {
    MainTaskCapacity {
        revision: snapshot.revision,
        capacity: snapshot.max_active_main_tasks,
        active_count: snapshot.active_tasks.len(),
        queue_count: snapshot.queue.len(),
    }
}

fn active_slot_for_task<'a>(
    snapshot: &'a QueueSnapshot,
    task_id: &str,
) -> Option<&'a ActiveTaskSlot> {
    snapshot
        .active_tasks
        .iter()
        .find(|slot| slot.task.task_id == task_id)
}

pub(super) fn ledger_rpc_error(error: LedgerError) -> RpcError {
    match error {
        LedgerError::Stale => {
            protocol::error("STALE_REVISION", "主任务账本版本已变化，请重新读取", false)
        }
        LedgerError::InvalidInput => {
            protocol::error("INVALID_PARAMS", "主任务容量或槽位参数无效", false)
        }
        LedgerError::CapacityBelowActive => protocol::error(
            "CAPACITY_BELOW_ACTIVE",
            "新容量低于当前活动主任务数，拒绝调整",
            false,
        ),
        LedgerError::Occupied | LedgerError::Capacity | LedgerError::ActiveTaskConflict => {
            protocol::error(
                protocol::ERR_LIMIT_EXCEEDED,
                "主任务已达到全局容量上限",
                false,
            )
        }
        LedgerError::QueuePending | LedgerError::QueueIdentityMismatch => {
            protocol::error("CONFLICT", "主任务队列未按 FIFO 处理，拒绝越过队首", false)
        }
        LedgerError::QueueConflict => {
            protocol::error("CONFLICT", "主任务队列中的同名请求参数不一致", false)
        }
        LedgerError::QueueNotFound => {
            protocol::error("NOT_FOUND", "排队任务不存在或已被取消", false)
        }
        LedgerError::DocumentGate => {
            protocol::error("CONFLICT", "任务文档或工作流状态校验失败", false)
        }
        LedgerError::RecoveryRequired => protocol::error(
            "RECOVERY_REQUIRED",
            "原执行后端仍存活或无法证明已经退出，禁止自动释放",
            false,
        ),
        LedgerError::CannotRelease => {
            protocol::error("CONFLICT", "当前状态不能释放主任务槽位", false)
        }
        LedgerError::NotInitialized => protocol::error("INTERNAL", "主任务账本尚未初始化", true),
        LedgerError::LockUnavailable => {
            protocol::error("LEDGER_BUSY", "主任务账本正忙，请稍后重试", true)
        }
        LedgerError::InvalidData
        | LedgerError::InvalidDirectory
        | LedgerError::InvalidPath
        | LedgerError::MultipleActiveTasks
        | LedgerError::Io(_) => protocol::error("INTERNAL", error.to_string(), true),
    }
}
