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

    pub(crate) fn assert_worktree_lease(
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
                    .assert_worktree_lease(&worktree_id, &run_id, lease_epoch, now_millis())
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

    /// Public `workflow.pause` RPC path. The DB-only `pause_workflow` above stays
    /// the fallback for recovery paths that already tried to stop workers; going
    /// through it alone from the RPC would release the worktree lease while the
    /// old Coder/Reviewer is still writing, letting a second Worker double-write
    /// the same worktree. Terminate every Worker of the run first and refuse to
    /// pause when termination fails, leaving the run and its lease untouched so
    /// the caller can retry.
    pub(crate) fn pause_workflow_rpc(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        if !self.terminate_run_workers(&run_id) {
            return Err(protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，运行尚未暂停且租约仍保留，请重试",
                true,
            ));
        }
        self.pause_workflow(run_id, lease_epoch, reason)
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
            && !self.terminate_run_workers(&run_id)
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
            self.terminate_run_workers(&result.approval.run_id)
        } else {
            true
        };
        if should_terminate && !workers_terminated {
            if approve && !result.duplicate && self.workflow_runtime_enabled {
                let _ = self.pause_workflow(
                    result.run.id.clone(),
                    result.lease_epoch,
                    "WORKER_TERMINATION_FAILED".into(),
                );
            }
            return Err(protocol::error(
                "WORKER_TERMINATION_FAILED",
                "旧 Worker 未能可靠终止，保留租约以便恢复",
                true,
            ));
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
            if !self.terminate_run_workers(&run_id) {
                let _ = self.pause_workflow(
                    result.run.id.clone(),
                    result.lease_epoch,
                    "WORKER_TERMINATION_FAILED".into(),
                );
                return Err(protocol::error(
                    "WORKER_TERMINATION_FAILED",
                    "旧 Worker 未能可靠终止，已暂停运行以便恢复",
                    true,
                ));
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

    fn terminate_run_workers(&self, run_id: &str) -> bool {
        let prefix = format!("{run_id}:");
        let workers = {
            let registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let keys = registry
                .keys()
                .filter(|key| key.starts_with(&prefix))
                .cloned()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| registry.get(&key).map(|worker| (key, Arc::clone(worker))))
                .collect::<Vec<_>>()
        };
        let mut all_terminated = true;
        let mut terminated_keys = Vec::new();
        for (key, worker) in workers {
            let result = match worker.lock() {
                Ok(mut worker) => match worker.try_wait() {
                    Ok(Some(_)) => Ok(()),
                    _ => worker.terminate(),
                },
                Err(_) => Err(std::io::Error::other("worker lock poisoned")),
            };
            match result {
                Ok(()) => terminated_keys.push(key),
                Err(error) => {
                    all_terminated = false;
                    eprintln!("AgentTerm worker termination failed for {run_id}: {error}");
                }
            }
        }
        if !terminated_keys.is_empty() {
            let mut registry = self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for key in terminated_keys {
                registry.remove(&key);
            }
            drop(registry);
            self.emit_runtime_change();
        }
        all_terminated
    }
}
