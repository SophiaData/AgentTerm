use super::*;

impl BoardService {
    pub(super) fn emit_runtime_change(&self) {
        let revision = self.revision.load(Ordering::SeqCst);
        let seq = self
            .sequence
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        broadcast(
            &self.subscribers,
            protocol::runtime_changed_seq(revision, seq),
        );
    }

    fn active_worker_slots(&self) -> Vec<RuntimeWorkerSlot> {
        let registry = self
            .workers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut slots = Vec::with_capacity(registry.len());
        for (key, child) in registry.iter() {
            let mut parts = key.rsplitn(4, ':');
            let role = parts.next().unwrap_or("worker").to_owned();
            let epoch_raw = parts.next().unwrap_or_default();
            let loop_raw = parts.next().unwrap_or_default();
            let run_id = parts.next().unwrap_or_default().to_owned();
            let lease_epoch = epoch_raw
                .strip_prefix("epoch-")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            let loop_index = loop_raw
                .strip_prefix("loop-")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let pid = child.lock().map(|worker| worker.pid()).unwrap_or(0);
            slots.push(RuntimeWorkerSlot {
                run_id,
                role,
                loop_index,
                lease_epoch,
                pid,
            });
        }
        slots.sort_by(|left, right| {
            left.run_id
                .cmp(&right.run_id)
                .then_with(|| left.role.cmp(&right.role))
                .then_with(|| left.loop_index.cmp(&right.loop_index))
        });
        slots
    }

    pub fn runtime_status(&self) -> Result<RuntimeStatus, RpcError> {
        let slots = self.active_worker_slots();
        let max_workers = u32::try_from(self.max_concurrent_workers).unwrap_or(u32::MAX);
        let now = now_millis();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.runtime_status_with_workers(max_workers, slots, now),
        )
    }

    pub fn report_provider_rate_limit(
        &self,
        mut report: ProviderRateLimitReport,
    ) -> Result<ProviderRateLimit, RpcError> {
        if report.now == 0 {
            report.now = now_millis();
        }
        self.execute(
            None,
            ChangeKind::Runtime,
            |_| Vec::new(),
            move |repository| repository.record_provider_rate_limit(&report),
        )
    }

    pub fn clear_provider_rate_limit(&self, provider: String) -> Result<bool, RpcError> {
        self.execute(
            None,
            ChangeKind::Runtime,
            |_| Vec::new(),
            move |repository| repository.clear_provider_rate_limit(&provider),
        )
    }

    pub fn create_thread_handoff(
        &self,
        mut request: ThreadHandoffRequest,
    ) -> Result<ThreadHandoff, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        self.execute(
            None,
            ChangeKind::Workflow,
            |handoff: &ThreadHandoff| vec![handoff.comm.clone()],
            move |repository| {
                repository
                    .create_thread_handoff(&request)
                    .map(|(handoff, _)| handoff)
            },
        )
    }

    pub fn list_thread_handoffs(
        &self,
        query: ThreadHandoffQuery,
    ) -> Result<ThreadHandoffList, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.list_thread_handoffs(&query),
        )
    }

    pub fn orchestrator_plan(
        &self,
        request: OrchestratorPlanRequest,
    ) -> Result<OrchestratorPlan, RpcError> {
        Ok(plan_orchestrator(&request))
    }

    pub(crate) fn register_worker(
        &self,
        key: String,
        child: Arc<Mutex<crate::process::ManagedChild>>,
    ) {
        self.workers
            .lock()
            .expect("worker registry poisoned")
            .insert(key, child);
        // Runtime slots are part of runtime.status, so slot changes must notify
        // the runtime subscribers (same channel as rate-limit updates).
        self.emit_runtime_change();
    }

    pub(crate) fn unregister_worker(&self, key: &str) {
        let removed = self
            .workers
            .lock()
            .expect("worker registry poisoned")
            .remove(key)
            .is_some();
        if removed {
            self.emit_runtime_change();
        }
    }

    pub(crate) fn workers_stopping(&self) -> bool {
        self.worker_stop.load(Ordering::SeqCst)
    }
}
