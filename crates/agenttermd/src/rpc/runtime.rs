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
            let (pid, process_started_at) = child
                .lock()
                .map(|worker| (worker.pid(), worker.start_ts()))
                .unwrap_or((0, None));
            slots.push(RuntimeWorkerSlot {
                run_id: key.run_id.clone(),
                role: key.role.as_str().to_owned(),
                loop_index: key.loop_index,
                lease_epoch: key.lease_epoch,
                pid,
                process_started_at,
            });
        }
        slots.sort_by(|left, right| {
            left.run_id
                .cmp(&right.run_id)
                .then_with(|| left.role.cmp(&right.role))
                .then_with(|| left.loop_index.cmp(&right.loop_index))
                .then_with(|| left.lease_epoch.cmp(&right.lease_epoch))
                .then_with(|| left.pid.cmp(&right.pid))
        });
        slots
    }

    pub fn runtime_status(&self) -> Result<RuntimeStatus, RpcError> {
        let slots = self.active_worker_slots();
        let max_workers = u32::try_from(self.max_concurrent_workers).unwrap_or(u32::MAX);
        let now = now_millis();
        let mut status = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.runtime_status_with_workers(max_workers, slots, now),
        )?;
        let pid = std::process::id();
        status.daemon_pid = Some(pid);
        status.daemon_started_at = crate::process::process_start_ts(pid);
        Ok(status)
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
        key: WorkerKey,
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

    /// Removes a Worker registration unconditionally. Only the RPC test cleanup
    /// uses this; production stops go through `unregister_worker_if_same`.
    #[cfg(test)]
    pub(crate) fn unregister_worker(&self, key: &WorkerKey) {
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

    /// Same as `unregister_worker`, but removes the entry only when it still
    /// points at `child`. A Worker thread that is finishing (exit/timeout)
    /// must not drop a replacement Worker registered later under the same key.
    pub(crate) fn unregister_worker_if_same(
        &self,
        key: &WorkerKey,
        child: &Arc<Mutex<crate::process::ManagedChild>>,
    ) {
        let mut registry = self.workers.lock().expect("worker registry poisoned");
        let owns = registry
            .get(key)
            .is_some_and(|current| Arc::ptr_eq(current, child));
        if owns {
            registry.remove(key);
            drop(registry);
            self.emit_runtime_change();
        }
    }

    pub(crate) fn workers_stopping(&self) -> bool {
        self.worker_stop.load(Ordering::SeqCst)
    }
}
