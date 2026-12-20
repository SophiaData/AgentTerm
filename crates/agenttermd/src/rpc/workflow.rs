use super::*;

impl BoardService {
    pub fn workflow_snapshot(
        &self,
        binding: &WorkflowReadBinding,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let binding = binding.clone();
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_snapshot(&binding),
        )
    }

    pub fn workflow_upsert(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph: &WorkflowGraph,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let operation_binding = binding.clone();
        let graph = graph.clone();
        self.execute(
            Some(expected_revision),
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                let revision =
                    repository.upsert_workflow(expected_revision, &operation_binding, &graph)?;
                let read_binding = workflow_read_binding(&operation_binding);
                let mut snapshot = repository.workflow_snapshot(&read_binding)?;
                snapshot.revision = revision;
                Ok(snapshot)
            },
        )
    }

    pub fn workflow_advance(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph_id: &str,
        edge_id: &str,
    ) -> Result<WorkflowSnapshot, RpcError> {
        let operation_binding = binding.clone();
        let graph_id = graph_id.to_owned();
        let edge_id = edge_id.to_owned();
        self.execute(
            Some(expected_revision),
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                let revision = repository.advance_workflow(
                    expected_revision,
                    &operation_binding,
                    &graph_id,
                    &edge_id,
                )?;
                let read_binding = workflow_read_binding(&operation_binding);
                let mut snapshot = repository.workflow_snapshot(&read_binding)?;
                snapshot.revision = revision;
                Ok(snapshot)
            },
        )
    }

    pub fn dispatch_workflow(
        &self,
        request: WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RpcError> {
        let max_workers = self.max_concurrent_workers;
        let initial_instruction = request
            .initial_instruction
            .clone()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowDispatchResult| result.comms.clone(),
            move |repository| {
                let snapshot = repository.list_bot_comms(&BotCommsQuery::default())?;
                let already_active = snapshot.runs.iter().any(|run| {
                    run.issue_id == request.issue_id
                        && matches!(
                            run.status,
                            WorkflowRunStatus::Queued
                                | WorkflowRunStatus::Running
                                | WorkflowRunStatus::WaitingApproval
                        )
                });
                let running = snapshot
                    .runs
                    .iter()
                    .filter(|run| run.status == WorkflowRunStatus::Running)
                    .count();
                if !already_active && running >= max_workers {
                    return Err(RepositoryError::Limit(
                        "活跃 Coder 已达到全局并发上限".into(),
                    ));
                }
                repository.dispatch_workflow(&request)
            },
        )?;
        if result.created
            && result.run.status == WorkflowRunStatus::Running
            && self.workflow_runtime_enabled
        {
            crate::workflow_runtime::start_coder(self, &result, initial_instruction.as_deref())?;
        }
        Ok(result)
    }

    pub(crate) fn attach_lease_child(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
        child_pid: u32,
        child_start_ts: Option<u64>,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository
                    .attach_lease_child(
                        &worktree_id,
                        &run_id,
                        lease_epoch,
                        child_pid,
                        child_start_ts,
                        now_millis(),
                    )
                    .map(|_| ())
            },
        )
    }

    pub(crate) fn detach_lease_child(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                repository
                    .detach_lease_child(&worktree_id, &run_id, lease_epoch, now_millis())
                    .map(|_| ())
            },
        )
    }

    fn release_worktree_lease_if_present(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<bool, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.release_worktree_lease_if_present(&worktree_id, &run_id, lease_epoch)
            },
        )
    }

    /// Read-only drive-loop precondition: the lease epoch is still valid and
    /// the run is still Running. A run paused while keeping its lease still
    /// owns the same epoch, so the lease check alone must not let the loop
    /// record a late result, respawn a Coder or release the lease.
    pub(crate) fn assert_running_worktree_lease(
        &self,
        worktree_id: String,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                repository
                    .assert_running_run_worktree_lease(
                        &worktree_id,
                        &run_id,
                        lease_epoch,
                        now_millis(),
                    )
                    .map(|_| ())
            },
        )
    }

    pub(crate) fn record_coder_result(
        &self,
        result: CoderResult,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_coder_result(&result),
        )
    }

    pub(crate) fn record_reviewer_decision(
        &self,
        result: ReviewerResult,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_reviewer_decision(&result),
        )
    }

    pub(crate) fn record_invalid_reviewer_output(
        &self,
        run_id: String,
        lease_epoch: u64,
        diagnostic: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.record_invalid_reviewer_output_with_diagnostic(
                    &run_id,
                    lease_epoch,
                    now_millis(),
                    &diagnostic,
                )
            },
        )
    }

    pub(crate) fn pause_workflow(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_workflow(&run_id, lease_epoch, &reason, now_millis())
            },
        )
    }

    /// Internal drive-loop pause. Unlike `pause_workflow` (which is also the
    /// operator retry that releases a retained lease), this refuses to touch a
    /// run that is not Running, so an old loop can never release the lease that
    /// `WORKER_TERMINATION_FAILED` deliberately kept.
    pub(crate) fn pause_running_workflow(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_running_workflow(&run_id, lease_epoch, &reason, now_millis())
            },
        )
    }

    /// Read-only lease precondition for `workflow.pause`. Worker termination
    /// selects registered Workers by the typed `WorkerKey` (`run_id` plus an
    /// integer `lease_epoch` upper bound), so a stale `(run_id, lease_epoch)`
    /// must fail here, before any process is touched. A missing run is
    /// `NOT_FOUND`; a missing, mismatched or expired lease is `ERR_STALE_LEASE`.
    fn assert_active_run_lease(&self, run_id: String, lease_epoch: u64) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                repository
                    .assert_run_worktree_lease(&run_id, lease_epoch, now_millis())
                    .map(|_| ())
            },
        )
    }

    /// Stop the run after a Worker failed to terminate, without releasing its
    /// worktree lease. The old process may still be writing; releasing the lease
    /// would let another Worker acquire the same worktree and double-write it.
    /// A retry of `workflow.pause` with the current epoch terminates the Worker
    /// and releases the lease.
    fn pause_workflow_keeping_lease(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_workflow_keeping_lease(
                    &run_id,
                    lease_epoch,
                    "WORKER_TERMINATION_FAILED",
                    now_millis(),
                )
            },
        );
        if let Err(error) = &result {
            eprintln!(
                "AgentTerm pause-with-retained-lease write failed: {} {}",
                error.code, error.message
            );
        }
        result.map(|_| ())
    }

    /// Error for a Worker that could not be terminated. Only reports that the
    /// run is Paused and the lease retained when that state was actually written.
    fn worker_termination_failure(&self, keep_lease: Result<(), RpcError>) -> RpcError {
        match keep_lease {
            Ok(()) => protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，运行已暂停但租约仍保留，请重试",
                true,
            ),
            Err(error) => protocol::error(
                "WORKER_TERMINATION_FAILED",
                format!(
                    "旧 Worker 未能可靠终止，且未能写入暂停状态，租约仍保留：{}",
                    error.message
                ),
                true,
            ),
        }
    }

    /// Pause and release a retained lease that has already expired, once the
    /// Workers of that run and epoch have been terminated.
    fn pause_expired_workflow_and_release(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_expired_workflow_and_release(
                    &run_id,
                    lease_epoch,
                    &reason,
                    now_millis(),
                )
            },
        )
    }

    /// Retained-lease pause after a failed Worker termination when the lease
    /// has already expired: the run still becomes Paused and keeps the lease.
    fn pause_expired_workflow_keeping_lease(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_expired_workflow_keeping_lease(
                    &run_id,
                    lease_epoch,
                    "WORKER_TERMINATION_FAILED",
                    now_millis(),
                )
            },
        );
        if let Err(error) = &result {
            eprintln!(
                "AgentTerm pause-with-expired-retained-lease write failed: {} {}",
                error.code, error.message
            );
        }
        result.map(|_| ())
    }

    /// Public `workflow.pause` RPC path. It first proves the caller still owns
    /// the active lease for this run and epoch, or that the retained lease of
    /// exactly this `(run_id, lease_epoch)` has expired, then sends
    /// termination to every Worker of the run, and only then pauses and
    /// releases the lease. Success of termination means the termination signal
    /// was delivered and the registration was removed; it does not wait for
    /// the OS process to fully exit. When termination fails the run is marked
    /// Paused but the lease is kept, so no second Worker can enter the worktree
    /// while the old one is alive; retrying with the same epoch completes the
    /// pause and releases the lease, also after that lease expired.
    pub(crate) fn pause_workflow_rpc(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        let expired = match self.assert_active_run_lease(run_id.clone(), lease_epoch) {
            Ok(()) => false,
            Err(error) if error.code == protocol::ERR_STALE_LEASE => {
                let check_run_id = run_id.clone();
                self.execute(
                    None,
                    ChangeKind::None,
                    |_| Vec::new(),
                    move |repository| {
                        repository
                            .assert_run_worktree_lease_allow_expired(&check_run_id, lease_epoch)
                            .map(|_| ())
                    },
                )?;
                true
            }
            Err(error) => return Err(error),
        };
        if !self.terminate_run_workers_up_to(&run_id, lease_epoch) {
            let keep_lease = if expired {
                self.pause_expired_workflow_keeping_lease(run_id, lease_epoch)
            } else {
                match self.pause_workflow_keeping_lease(run_id.clone(), lease_epoch) {
                    // The lease expired while the termination attempt was
                    // running: still record Paused with
                    // WORKER_TERMINATION_FAILED and keep the lease row rather
                    // than failing this retry with a stale-lease error.
                    Err(error) if error.code == protocol::ERR_STALE_LEASE => {
                        self.pause_expired_workflow_keeping_lease(run_id, lease_epoch)
                    }
                    result => result,
                }
            };
            return Err(self.worker_termination_failure(keep_lease));
        }
        if expired {
            return self.pause_expired_workflow_and_release(run_id, lease_epoch, reason);
        }
        match self.pause_workflow(run_id.clone(), lease_epoch, reason.clone()) {
            // The lease can expire between the precheck and this pause after
            // the Workers were already terminated. Take the same expired-lease
            // release path instead of leaving the run stuck.
            Err(error) if error.code == protocol::ERR_STALE_LEASE => {
                self.pause_expired_workflow_and_release(run_id, lease_epoch, reason)
            }
            result => result,
        }
    }

    pub fn set_bot_comm_policy(
        &self,
        update: BotCommPolicyUpdate,
    ) -> Result<BotCommPolicy, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.set_bot_comm_policy(&update),
        )
    }

    pub fn list_bot_comms(&self, query: BotCommsQuery) -> Result<BotCommsSnapshot, RpcError> {
        let sequence = Arc::clone(&self.bot_comm_sequence);
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| {
                let mut snapshot = repository.list_bot_comms(&query)?;
                snapshot.seq = sequence.load(Ordering::SeqCst);
                Ok(snapshot)
            },
        )
    }

    pub fn inbox_snapshot(&self) -> Result<InboxSnapshot, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            |repository| repository.inbox_snapshot(),
        )
    }

    pub fn request_action_approval(
        &self,
        mut request: ApprovalActionRequest,
    ) -> Result<ApprovalRequestResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        let run_id = request.run_id.clone();
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &ApprovalRequestResult| vec![result.comm.clone()],
            move |repository| repository.request_action_approval(&request),
        )?;
        if (result.created || result.approval.status == ApprovalStatus::Pending)
            && !self.terminate_run_workers_up_to(&run_id, result.lease_epoch)
        {
            return Err(protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，审批请求保留以便重试",
                true,
            ));
        }
        Ok(result)
    }

    pub fn decide_action_approval(
        &self,
        mut request: ApprovalDecisionRequest,
    ) -> Result<ApprovalDecisionResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        if request.decided_by.trim().is_empty() {
            request.decided_by = "HUMAN".into();
        }
        let approve = request.approve;
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &ApprovalDecisionResult| vec![result.comm.clone()],
            move |repository| repository.decide_action_approval(&request),
        )?;
        let should_terminate =
            !result.duplicate || result.approval.status == ApprovalStatus::Rejected;
        let workers_terminated = if should_terminate {
            self.terminate_run_workers_up_to(&result.approval.run_id, result.lease_epoch)
        } else {
            true
        };
        if should_terminate && !workers_terminated {
            // The approval decision already committed (approve bumped the lease
            // epoch and set the run Running). Keep the run Paused with that
            // lease still held: releasing it while the old Worker is alive would
            // allow a second writer on the same worktree.
            let message = if approve && !result.duplicate && self.workflow_runtime_enabled {
                match self.pause_workflow_keeping_lease(result.run.id.clone(), result.lease_epoch) {
                    Ok(()) => "旧 Worker 未能可靠终止，运行已暂停且租约仍保留，请重试".to_string(),
                    Err(error) => format!(
                        "旧 Worker 未能可靠终止，且未能写入暂停状态，租约仍保留：{}",
                        error.message
                    ),
                }
            } else {
                "旧 Worker 未能可靠终止，保留租约以便恢复".to_string()
            };
            return Err(protocol::error("WORKER_TERMINATION_FAILED", message, true));
        }
        if should_terminate && !approve {
            self.release_worktree_lease_if_present(
                result.approval.worktree_id.clone(),
                result.approval.run_id.clone(),
                result.approval.lease_epoch,
            )?;
        }
        if approve && !result.duplicate && self.workflow_runtime_enabled {
            let note = format!(
                "Human approved controlled action {}: {}. Execute only this approved action after verifying the worktree, then continue the task.",
                result.approval.action_type, result.approval.command
            );
            crate::workflow_runtime::start_coder_run(
                self,
                &result.run,
                result.lease_epoch,
                Some(&note),
                Some(&result.approval.command),
                None,
            )?;
        }
        Ok(result)
    }

    pub fn interject_workflow(
        &self,
        mut request: WorkflowInterjectRequest,
    ) -> Result<WorkflowInterjectResult, RpcError> {
        if request.now == 0 {
            request.now = now_millis();
        }
        let run_id = request.run_id.clone();
        let interrupt = request.mode == InterjectionMode::InterruptAndSteer;
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowInterjectResult| vec![result.comm.clone()],
            move |repository| repository.interject_workflow(&request),
        )?;
        if result.created && interrupt {
            if !self.terminate_run_workers_up_to(&run_id, result.lease_epoch) {
                // Interjection already bumped the lease epoch. Pause the run but
                // keep that lease held so the still-alive old Worker cannot get
                // a second writer alongside it.
                let keep_lease =
                    self.pause_workflow_keeping_lease(result.run.id.clone(), result.lease_epoch);
                return Err(self.worker_termination_failure(keep_lease));
            }
            if self.workflow_runtime_enabled {
                let note = format!(
                    "Human interrupted the previous worker and steered the task: {}",
                    result.interjection.instruction
                );
                crate::workflow_runtime::start_coder_run(
                    self,
                    &result.run,
                    result.lease_epoch,
                    Some(&note),
                    None,
                    None,
                )?;
            }
        }
        Ok(result)
    }

    pub(crate) fn take_next_interjection(
        &self,
        run_id: String,
    ) -> Result<Option<WorkflowInterjection>, RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.take_next_interjection(&run_id),
        )
    }

    /// Terminates only Workers of `run_id` whose registered `lease_epoch` is
    /// <= the bound. An operator RPC validates epoch E and then terminates
    /// Workers; a concurrent approve/interject can bump the run to E+1 and
    /// register a new Worker in between. Matching by run id alone would kill
    /// that new Worker.
    ///
    /// `true` means the termination signal was delivered (or the Worker was
    /// already observed exiting) for every matching Worker and their
    /// registrations were removed; it does not wait for the OS process to exit.
    pub(super) fn terminate_run_workers_up_to(&self, run_id: &str, lease_epoch: u64) -> bool {
        let workers = {
            let registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let keys = registry
                .keys()
                .filter(|key| key.run_id == run_id && key.lease_epoch <= lease_epoch)
                .cloned()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| registry.get(&key).map(|worker| (key, Arc::clone(worker))))
                .collect::<Vec<_>>()
        };
        let mut all_terminated = true;
        let mut terminated_workers = Vec::new();
        for (key, worker) in workers {
            let result = match worker.lock() {
                Ok(mut worker) => match worker.try_wait() {
                    Ok(Some(_)) => Ok(()),
                    _ => worker.terminate(),
                },
                Err(_) => Err(std::io::Error::other("worker lock poisoned")),
            };
            match result {
                Ok(()) => terminated_workers.push((key, worker)),
                Err(error) => {
                    all_terminated = false;
                    eprintln!("AgentTerm worker termination failed for {run_id}: {error}");
                }
            }
        }
        if !terminated_workers.is_empty() {
            let mut registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for (key, worker) in terminated_workers {
                if registry
                    .get(&key)
                    .is_some_and(|current| Arc::ptr_eq(current, &worker))
                {
                    registry.remove(&key);
                }
            }
            drop(registry);
            self.emit_runtime_change();
        }
        all_terminated
    }
}
