use super::*;
use agentterm_core::automation::{QueuedWorkflow, workflow_default_run_id};
use super::workflow_ledger::WORKFLOW_LEDGER_LOCK;

/// Observed state of the `(run_id, lease_epoch)` lease after a
/// `pause_workflow_keeping_lease` write failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetainedLeaseState {
    /// The same lease is still stored but its `expires_at` has passed.
    ExpiredSameEpoch,
    /// The same lease is stored and still active, so the failed write was not
    /// caused by the lease being stale (typically a storage error).
    ActiveSameEpoch,
    /// No lease for this runId/epoch remains (released or taken over by a
    /// newer epoch); retrying with this epoch cannot work.
    SupersededOrMissing,
    /// The lease table could not be read back.
    Unavailable,
}

impl RetainedLeaseState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ExpiredSameEpoch => "expired_same_epoch",
            Self::ActiveSameEpoch => "active_same_epoch",
            Self::SupersededOrMissing => "superseded_or_missing",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Operator-facing guidance and `RpcError::retryable` for a failed
/// retained-lease pause write.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RetainedLeaseGuidance {
    pub(crate) state: RetainedLeaseState,
    pub(crate) retryable: bool,
    pub(crate) message: &'static str,
}

impl RetainedLeaseGuidance {
    fn for_state(state: RetainedLeaseState) -> Self {
        match state {
            RetainedLeaseState::ExpiredSameEpoch => Self {
                state,
                retryable: true,
                message: "该 runId/leaseEpoch 的租约已过期但仍保留，可用同一 runId 与 leaseEpoch 重试 workflow.pause 以暂停并释放租约。",
            },
            RetainedLeaseState::ActiveSameEpoch => Self {
                state,
                retryable: true,
                message: "同一 runId/leaseEpoch 的租约仍然有效，暂停状态写入失败多为存储错误；请检查 agenttermd 日志与看板 SQLite，再用同一 runId 与 leaseEpoch 重试 workflow.pause。",
            },
            RetainedLeaseState::SupersededOrMissing => Self {
                state,
                retryable: false,
                message: "当前已无该 runId/leaseEpoch 的租约（已被释放或被新的 epoch 接管），不要用旧 epoch 重试 workflow.pause；请用 bot_comms.list 核对该 run 的当前状态与 leaseEpoch。",
            },
            RetainedLeaseState::Unavailable => Self {
                state,
                retryable: true,
                message: "无法回读租约状态；请检查 agenttermd 存储与日志，再用同一 runId 与 leaseEpoch 重试 workflow.pause。",
            },
        }
    }
}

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
        self.dispatch_or_promote_workflow(request, None)
    }

    pub fn resume_workflow(&self, run_id: String) -> Result<WorkflowDispatchResult, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let runs = self
            .list_bot_comms(BotCommsQuery {
                run_id: Some(run_id.clone()),
                ..BotCommsQuery::default()
            })?
            .runs;
        let run = runs
            .iter()
            .find(|run| run.id == run_id)
            .cloned()
            .ok_or_else(|| protocol::error("NOT_FOUND", "工作流运行不存在", false))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| protocol::error("INVALID_STATE", "运行缺少 Worktree", false))?;
        let snapshot = self.snapshot()?;
        let worktree = snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == worktree_id && !worktree.archived)
            .ok_or_else(|| protocol::error("NOT_FOUND", "Worktree 不存在或已归档", false))?;
        let path = std::path::PathBuf::from(&worktree.path);
        crate::workflow_runtime::verify_resume_worktree(&path, &worktree.branch)
            .map_err(|reason| protocol::error("RESUME_WORKTREE_INVALID", reason, false))?;
        let task_id = run.task_id.clone();
        let project_id = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            {
                let task_id = task_id.clone();
                move |repository| repository.workflow_task_project_id(&task_id)
            },
        )?;
        let occupied = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            {
                let task_id = task_id.clone();
                move |repository| repository.workflow_task_occupied(&task_id)
            },
        )?;
        let newly_claimed = if occupied {
            let _ = self.ensure_workflow_main_slot(&task_id, &project_id)?;
            None
        } else {
            Some(self.claim_workflow_main_slot(&task_id, &project_id)?)
        };
        let daemon_instance_id = self.daemon_instance_id.clone();
        let result = match self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowDispatchResult| result.comms.clone(),
            move |repository| {
                repository.resume_workflow_with_main_ledger_admission(
                    &run_id,
                    &daemon_instance_id,
                    now_millis(),
                )
            },
        ) {
            Ok(result) => {
                if let Some(claimed) = &newly_claimed {
                    self.complete_workflow_claim(claimed)?;
                }
                result
            }
            Err(error) => {
                if let Some(slot) = &newly_claimed {
                    let _ = self.abort_workflow_claim(slot);
                }
                return Err(error);
            }
        };
        self.reconcile_workflow_task_slot_locked(&task_id)?;
        drop(guard);
        if let Err(error) = crate::workflow_runtime::start_coder(self, &result, None) {
            let _ = self.pause_running_workflow(
                result.run.id.clone(),
                result.lease.lease_epoch,
                "RESUME_START_FAILED".into(),
            );
            return Err(error);
        }
        Ok(result)
    }

    pub fn dispatch_parallel_workflow(
        &self,
        request: agentterm_core::automation::ParallelWorkflowDispatch,
        daemon_instance_id: String,
        now: u64,
    ) -> Result<agentterm_core::automation::ParallelWorkflowResult, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let assignments = request.assignments.clone();
        let snapshot = self.snapshot()?;
        let task = snapshot
            .tasks
            .iter()
            .find(|task| task.id == request.task_id)
            .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
        let root = worktrees::canonical_project_root(&task.project_id)?;
        let common = crate::workflow_runtime::shared_git_directory(&root)
            .map_err(|reason| invalid_params(&reason))?;
        let mut paths = Vec::new();
        let mut branches = Vec::new();
        for assignment in &assignments {
            let tree = snapshot
                .worktrees
                .iter()
                .find(|tree| {
                    tree.id == assignment.worktree_id && tree.task_id == task.id && !tree.archived
                })
                .ok_or_else(|| invalid_params("并行分工需要属于当前任务的 Worktree"))?;
            let path = worktrees::canonical_worktree_path(&tree.path)?;
            let relative = path
                .strip_prefix(&root)
                .map_err(|_| invalid_params("Worktree 路径超出项目目录"))?;
            if relative.as_os_str().is_empty()
                || !worktrees::path_has_no_links(&root, relative)?
                || paths.iter().any(|other: &std::path::PathBuf| {
                    path.starts_with(other) || other.starts_with(&path)
                })
                || branches.contains(&tree.branch)
                || crate::workflow_runtime::shared_git_directory(&path)
                    .map_err(|reason| invalid_params(&reason))?
                    != common
            {
                return Err(invalid_params("两项分工需要同仓库的独立目录和分支"));
            }
            crate::workflow_runtime::remote_base(&path, &tree.branch)
                .map_err(|reason| invalid_params(&reason))?;
            paths.push(path);
            branches.push(tree.branch.clone());
        }
        let task_id = request.task_id.clone();
        let project_id = task.project_id.clone();
        let group_exists = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            {
                let group_id = request.group_id.clone();
                move |repository| repository.workflow_parallel_group_exists(&group_id)
            },
        )?;
        let newly_claimed = if group_exists {
            None
        } else {
            let occupied = self.execute(
                None,
                ChangeKind::None,
                |_| Vec::new(),
                {
                    let task_id = task_id.clone();
                    move |repository| repository.workflow_task_occupied(&task_id)
                },
            )?;
            if occupied {
                let _ = self.ensure_workflow_main_slot(&task_id, &project_id)?;
                None
            } else {
                Some(self.claim_workflow_main_slot(&task_id, &project_id)?)
            }
        };
        let dispatch_request = request.clone();
        let result = self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.dispatch_parallel_workflow_with_main_ledger_admission(
                    &dispatch_request,
                    &daemon_instance_id,
                    now,
                )
            },
        );
        let result = match result {
            Ok(result) => {
                if let Some(claimed) = &newly_claimed {
                    self.complete_workflow_claim(claimed)?;
                }
                self.reconcile_workflow_task_slot_locked(&task_id)?;
                result
            }
            Err(error) => {
                if let Some(claimed) = &newly_claimed {
                    let _ = self.abort_workflow_claim(claimed);
                }
                return Err(error);
            }
        };
        drop(guard);
        if result.created && self.workflow_runtime_enabled {
            let mut start_error = None;
            for ((run, lease), assignment) in
                result.runs.iter().zip(&result.leases).zip(&assignments)
            {
                let lease = lease
                    .as_ref()
                    .ok_or_else(|| protocol::error("INVALID_STATE", "并行运行缺少租约", false))?;
                if let Err(error) = crate::workflow_runtime::start_coder_run(
                    self,
                    run,
                    lease.lease_epoch,
                    None,
                    None,
                    Some(assignment.instruction.trim()),
                ) {
                    let _ = self.pause_running_workflow(
                        run.id.clone(),
                        lease.lease_epoch,
                        "PARALLEL_START_FAILED".into(),
                    );
                    start_error.get_or_insert(error);
                }
            }
            if let Some(error) = start_error {
                return Err(error);
            }
        }
        Ok(result)
    }

    pub(super) fn promote_workflow(
        &self,
        request: WorkflowDispatch,
        sequence: i64,
    ) -> Result<WorkflowDispatchResult, RpcError> {
        self.dispatch_or_promote_workflow(request, Some(sequence))
    }

    fn dispatch_or_promote_workflow(
        &self,
        mut request: WorkflowDispatch,
        queue_sequence: Option<i64>,
    ) -> Result<WorkflowDispatchResult, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let initial_instruction = request
            .initial_instruction
            .clone()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let task_id = request.task_id.clone();
        let project_id = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            {
                let task_id = task_id.clone();
                move |repository| repository.workflow_task_project_id(&task_id)
            },
        )?;
        let result = if let Some(sequence) = queue_sequence {
            if request.now == 0 {
                request.now = now_millis();
            }
            if request.run_id.trim().is_empty() {
                request.run_id =
                    workflow_default_run_id(&request.issue_id, request.now);
            }
            if request.daemon_instance_id.trim().is_empty() {
                request.daemon_instance_id = self.daemon_instance_id.clone();
            }
            if request.worktree_id.trim().is_empty() {
                request = super::worktrees::ensure_dispatch_worktree(request, self)?;
            }
            let claimed =
                self.promote_workflow_main_slot(&request, &project_id, Some(sequence))?;
            let sequence = claimed
                .intent
                .sequence
                .ok_or_else(|| protocol::error("INTERNAL", "晋升意图缺少队列序号", false))?;
            let dispatch_request = request.clone();
            let result = self.execute(
                None,
                ChangeKind::Workflow,
                |result: &WorkflowDispatchResult| result.comms.clone(),
                move |repository| {
                    repository.promote_workflow_with_main_ledger_admission(
                        &dispatch_request,
                        sequence,
                    )
                },
            );
            match result {
                Ok(result) => {
                    self.complete_workflow_promote(&claimed)?;
                    self.reconcile_workflow_task_slot_locked(&task_id)?;
                    result
                }
                Err(error) => {
                    if self.abort_workflow_promote(&claimed).is_ok() {
                        let _ = self.sync_workflow_queue_projections();
                    }
                    return Err(error);
                }
            }
        } else {
            let occupied = self.execute(
                None,
                ChangeKind::None,
                |_| Vec::new(),
                {
                    let task_id = task_id.clone();
                    move |repository| repository.workflow_task_occupied(&task_id)
                },
            )?;
            let newly_claimed = if occupied {
                let _ = self.ensure_workflow_main_slot(&task_id, &project_id)?;
                None
            } else {
                Some(self.claim_workflow_main_slot(&task_id, &project_id)?)
            };
            let dispatch_request = request.clone();
            let result = self.execute(
                None,
                ChangeKind::Workflow,
                |result: &WorkflowDispatchResult| result.comms.clone(),
                move |repository| {
                    repository.dispatch_workflow_with_main_ledger_admission(&dispatch_request)
                },
            );
            match result {
                Ok(result) => {
                    if let Some(claimed) = &newly_claimed {
                        self.complete_workflow_claim(claimed)?;
                    }
                    self.reconcile_workflow_task_slot_locked(&task_id)?;
                    result
                }
                Err(error) => {
                    if let Some(claimed) = &newly_claimed {
                        let _ = self.abort_workflow_claim(claimed);
                    }
                    return Err(error);
                }
            }
        };
        drop(guard);
        if result.created
            && result.run.status == WorkflowRunStatus::Running
            && self.workflow_runtime_enabled
        {
            crate::workflow_runtime::start_coder(self, &result, initial_instruction.as_deref())?;
        }
        Ok(result)
    }

    pub(super) fn workflow_queue(
        &self,
    ) -> Result<Vec<agentterm_core::automation::QueuedWorkflow>, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        self.workflow_queue_locked()
    }

    fn workflow_queue_locked(&self) -> Result<Vec<QueuedWorkflow>, RpcError> {
        let snapshot = self.main_task_ledger()?.queue_snapshot().map_err(|_| {
            protocol::error("INTERNAL", "主任务账本读取失败", true)
        })?;
        let projections = self.workflow_queue_projections()?;
        let mut queue = Vec::with_capacity(snapshot.queue.len());
        for (index, item) in snapshot.queue.iter().enumerate() {
            let Some((sequence, _, _, queued)) = projections.iter().find(
                |(_, cancelled, stored_request_id, queued)| {
                    !*cancelled
                        && queued.dispatch.task_id == item.task_id
                        && stored_request_id.as_deref() == Some(item.request_id.as_str())
                },
            ) else {
                return Err(protocol::error(
                    "CONFLICT",
                    "主账本排队项缺少匹配的 SQLite 载荷投影",
                    false,
                ));
            };
            queue.push(QueuedWorkflow {
                sequence: *sequence,
                position: u32::try_from(index + 1).unwrap_or(u32::MAX),
                dispatch: queued.dispatch.clone(),
            });
        }
        Ok(queue)
    }

    pub(super) fn enqueue_workflow(
        &self,
        request: WorkflowDispatch,
    ) -> Result<Vec<agentterm_core::automation::QueuedWorkflow>, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let task_id = request.task_id.clone();
        let project_id = self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            {
                let task_id = task_id.clone();
                move |repository| repository.workflow_task_project_id(&task_id)
            },
        )?;
        let request_id = Self::main_queue_request_id(&request)?;
        let preexisting = self
            .workflow_queue_projections()?
            .iter()
            .any(|(_, cancelled, _, queued)| {
                !*cancelled
                    && queued.dispatch.task_id == request.task_id
                    && Self::main_queue_request_id(&queued.dispatch)
                        .ok()
                        .as_deref()
                        == Some(request_id.as_str())
            });
        let stored_request = request.clone();
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.enqueue_workflow(&stored_request),
        )?;
        let Some((sequence, _, _, _)) = self.workflow_queue_projections()?.into_iter().find(
            |(_, cancelled, _, queued)| {
                !*cancelled
                    && queued.dispatch.task_id == request.task_id
                    && Self::main_queue_request_id(&queued.dispatch)
                        .ok()
                        .as_deref()
                        == Some(request_id.as_str())
            },
        ) else {
            return Err(protocol::error(
                "INTERNAL",
                "工作流已写入 SQLite 但缺少排队载荷投影",
                true,
            ));
        };
        let summary = format!("workflow:{}", request.issue_id);
        let ledger = self.main_task_ledger()?;
        if let Err(error) = ledger.enqueue_with_source(
            &request.task_id,
            &project_id,
            &request_id,
            &summary,
            None,
        ) {
            if !preexisting {
                let _ = self
                    .remove_workflow_queue_projection_if_present(&request.task_id, sequence);
            }
            return Err(ledger_rpc_error(error));
        }
        self.workflow_queue_locked()
    }

    pub(super) fn cancel_queued_workflow(
        &self,
        task_id: String,
        sequence: i64,
    ) -> Result<Vec<agentterm_core::automation::QueuedWorkflow>, RpcError> {
        let lock = self.dispatch_lock(WORKFLOW_LEDGER_LOCK);
        let _guard = lock
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "工作流主任务锁不可用", true))?;
        self.reconcile_workflow_state_locked()?;
        let Some(request_id) = self
            .workflow_queue_projections()?
            .into_iter()
            .find_map(|(row_sequence, cancelled, stored_request_id, queued)| {
                if row_sequence == sequence
                    && queued.dispatch.task_id == task_id
                    && !cancelled
                {
                    stored_request_id
                        .or_else(|| Self::main_queue_request_id(&queued.dispatch).ok())
                } else {
                    None
                }
            })
        else {
            return Err(protocol::error(
                "CONFLICT",
                "工作流排队项已变化或已不在队列中",
                false,
            ));
        };
        let ledger = self.main_task_ledger()?;
        let snapshot = ledger.queue_snapshot().map_err(ledger_rpc_error)?;
        if !snapshot.queue.iter().any(|item| {
            item.task_id == task_id && item.request_id == request_id
        }) {
            return Err(protocol::error(
                "CONFLICT",
                "排队项已被晋升或取消，不能按旧票据删除",
                false,
            ));
        }
        let stored_task = task_id.clone();
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.mark_queued_workflow_cancelled(&stored_task, sequence)
            },
        )?;
        self.cancel_main_queue_item(&ledger, &task_id, &request_id)?;
        let _ = self.remove_workflow_queue_projection_if_present(&task_id, sequence)?;
        self.workflow_queue_locked()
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

    pub(crate) fn begin_run_usage(
        &self,
        attempt: agentterm_core::automation::RunUsageAttempt,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.begin_run_usage(&attempt),
        )
    }

    pub(crate) fn finish_run_usage(
        &self,
        attempt_id: String,
        usage: Option<agentterm_core::automation::CliTokenUsage>,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| repository.finish_run_usage(&attempt_id, usage),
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
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_coder_result(&result),
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
    }

    pub(crate) fn cli_binding(
        &self,
        run_id: String,
    ) -> Result<
        (
            Option<agentterm_core::automation::ManagedCli>,
            Option<agentterm_core::automation::ManagedCli>,
        ),
        RpcError,
    > {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_cli_binding(&run_id),
        )
    }

    pub(crate) fn verification_argv(&self, run_id: String) -> Result<Vec<String>, RpcError> {
        self.execute(
            None,
            ChangeKind::None,
            |_| Vec::new(),
            move |repository| repository.workflow_verification_argv(&run_id),
        )
    }

    pub(crate) fn record_project_check(
        &self,
        run_id: String,
        epoch: u64,
        commit_sha: String,
        exit_code: i32,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.record_project_check(
                    &run_id,
                    epoch,
                    &commit_sha,
                    exit_code,
                    now_millis(),
                )
            },
        )
    }

    pub(crate) fn record_checkpoint_verification(
        &self,
        run_id: String,
        lease_epoch: u64,
        commit_sha: String,
    ) -> Result<(), RpcError> {
        self.execute(
            None,
            ChangeKind::Workflow,
            |_| Vec::new(),
            move |repository| {
                repository.record_checkpoint_verification(
                    &run_id,
                    lease_epoch,
                    &commit_sha,
                    now_millis(),
                )
            },
        )
    }

    pub(crate) fn record_reviewer_decision(
        &self,
        result: ReviewerResult,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| repository.record_reviewer_decision(&result),
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
    }

    pub(crate) fn record_invalid_reviewer_output(
        &self,
        run_id: String,
        lease_epoch: u64,
        diagnostic: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        let transition = self.execute(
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
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
    }

    pub(crate) fn pause_workflow(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_workflow(&run_id, lease_epoch, &reason, now_millis())
            },
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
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
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_running_workflow(&run_id, lease_epoch, &reason, now_millis())
            },
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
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
    pub(crate) fn pause_workflow_keeping_lease(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let result = self.pause_workflow_keeping_lease_attempt(run_id, lease_epoch);
        if let Err(error) = &result {
            Self::log_retained_lease_pause_failure(error);
        }
        result
    }

    /// The keeping-lease write without the failure log, so callers that can
    /// still fall back to the expired-lease path only log a final failure.
    fn pause_workflow_keeping_lease_attempt(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_workflow_keeping_lease(
                    &run_id,
                    lease_epoch,
                    protocol::ERR_WORKER_TERMINATION_FAILED,
                    now_millis(),
                )
            },
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(())
    }

    fn log_retained_lease_pause_failure(error: &RpcError) {
        eprintln!(
            "AgentTerm pause-with-retained-lease write failed: {} {}",
            error.code, error.message
        );
    }

    /// What the current lease table says about the `(run_id, lease_epoch)`
    /// whose retained-lease pause write just failed. A same-epoch expired
    /// lease can still be paused and released by retrying `workflow.pause`
    /// with that runId/leaseEpoch; a superseded or missing lease cannot.
    pub(crate) fn retained_lease_pause_guidance(
        &self,
        run_id: &str,
        lease_epoch: u64,
    ) -> RetainedLeaseGuidance {
        let observed = self.list_bot_comms(BotCommsQuery {
            run_id: Some(run_id.to_owned()),
            ..BotCommsQuery::default()
        });
        let state = match observed {
            Ok(snapshot) => match snapshot
                .leases
                .iter()
                .find(|lease| lease.run_id == run_id && lease.lease_epoch == lease_epoch)
            {
                Some(lease) if lease.expires_at <= now_millis() => {
                    RetainedLeaseState::ExpiredSameEpoch
                }
                Some(_) => RetainedLeaseState::ActiveSameEpoch,
                None => RetainedLeaseState::SupersededOrMissing,
            },
            Err(_) => RetainedLeaseState::Unavailable,
        };
        RetainedLeaseGuidance::for_state(state)
    }

    /// Error for a Worker that could not be terminated. Only reports that the
    /// run is Paused and the lease retained when that state was actually written.
    /// When the retained-lease pause write failed, the retry guidance is derived
    /// from the lease observed now: the same-epoch expired lease stays
    /// retryable through `workflow.pause`, while a superseded/missing lease or
    /// an unreachable lease table needs a different follow-up.
    pub(crate) fn worker_termination_failure(
        &self,
        run_id: &str,
        lease_epoch: u64,
        keep_lease: Result<(), RpcError>,
    ) -> RpcError {
        match keep_lease {
            Ok(()) => protocol::error(
                protocol::ERR_WORKER_TERMINATION_FAILED,
                "旧 Worker 未能可靠终止，运行已暂停但租约仍保留，请用同一 runId 与 leaseEpoch 重试 workflow.pause 以释放租约",
                true,
            ),
            Err(error) => {
                let guidance = self.retained_lease_pause_guidance(run_id, lease_epoch);
                eprintln!(
                    "{}",
                    serde_json::json!({
                        "event": "worker_termination_failed_pause_write_failed",
                        "component": "rpc.workflow",
                        "runId": run_id,
                        "leaseEpoch": lease_epoch,
                        "leaseRetained": guidance.state != RetainedLeaseState::SupersededOrMissing,
                        "leaseState": guidance.state.as_str(),
                        "retryable": guidance.retryable,
                        "guidance": guidance.message,
                        "errorCode": error.code,
                        "errorMessage": error.message,
                    })
                );
                protocol::error(
                    protocol::ERR_WORKER_TERMINATION_FAILED,
                    format!(
                        "旧 Worker 未能可靠终止，且未能写入暂停状态：{}。{}",
                        error.message, guidance.message
                    ),
                    guidance.retryable,
                )
            }
        }
    }

    /// Pause after a Worker could not be terminated, keeping the lease. The
    /// lease can expire while the termination attempt is running: the regular
    /// keeping-lease write then fails with ERR_STALE_LEASE, so take the
    /// expired-lease keeping path instead. `workflow.pause`, an approved
    /// action decision and an interrupting interjection all leave the run
    /// Paused with the same retained lease across that boundary.
    fn pause_workflow_keeping_lease_or_expired(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let result = match self.pause_workflow_keeping_lease_attempt(run_id.clone(), lease_epoch) {
            Err(error) if error.code == protocol::ERR_STALE_LEASE => {
                self.pause_expired_workflow_keeping_lease_attempt(run_id, lease_epoch)
            }
            result => result,
        };
        if let Err(error) = &result {
            Self::log_retained_lease_pause_failure(error);
        }
        result
    }

    /// Pause and release a retained lease that has already expired, once the
    /// Workers of that run and epoch have been terminated.
    fn pause_expired_workflow_and_release(
        &self,
        run_id: String,
        lease_epoch: u64,
        reason: String,
    ) -> Result<WorkflowTransitionResult, RpcError> {
        let transition = self.execute(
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
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(transition)
    }

    /// Retained-lease pause after a failed Worker termination when the lease
    /// has already expired: the run still becomes Paused and keeps the lease.
    fn pause_expired_workflow_keeping_lease(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let result = self.pause_expired_workflow_keeping_lease_attempt(run_id, lease_epoch);
        if let Err(error) = &result {
            Self::log_retained_lease_pause_failure(error);
        }
        result
    }

    /// The expired-lease keeping write without the failure log; see
    /// `pause_workflow_keeping_lease_attempt`.
    fn pause_expired_workflow_keeping_lease_attempt(
        &self,
        run_id: String,
        lease_epoch: u64,
    ) -> Result<(), RpcError> {
        let transition = self.execute(
            None,
            ChangeKind::Workflow,
            |result: &WorkflowTransitionResult| result.comms.clone(),
            move |repository| {
                repository.pause_expired_workflow_keeping_lease(
                    &run_id,
                    lease_epoch,
                    protocol::ERR_WORKER_TERMINATION_FAILED,
                    now_millis(),
                )
            },
        )?;
        self.reconcile_workflow_task_slot(&transition.run.task_id)?;
        Ok(())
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
        // Reject an invalid reason before any termination signal is sent; the
        // storage layer would only refuse it after the Workers were signalled.
        if reason.trim().is_empty() || reason.len() > 512 || reason.contains('\0') {
            return Err(protocol::error("INVALID_PARAMS", "reason 无效", false));
        }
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
                self.pause_expired_workflow_keeping_lease(run_id.clone(), lease_epoch)
            } else {
                self.pause_workflow_keeping_lease_or_expired(run_id.clone(), lease_epoch)
            };
            return Err(self.worker_termination_failure(&run_id, lease_epoch, keep_lease));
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
        self.reconcile_workflow_task_slot(&result.run.task_id)?;
        if (result.created || result.approval.status == ApprovalStatus::Pending)
            && !self.terminate_run_workers_up_to(&run_id, result.lease_epoch)
        {
            return Err(protocol::error(
                protocol::ERR_WORKER_TERMINATION_FAILED,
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
        self.reconcile_workflow_task_slot(&result.run.task_id)?;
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
            if approve && !result.duplicate && self.workflow_runtime_enabled {
                let keep_lease = self.pause_workflow_keeping_lease_or_expired(
                    result.run.id.clone(),
                    result.lease_epoch,
                );
                return Err(self.worker_termination_failure(
                    &result.run.id,
                    result.lease_epoch,
                    keep_lease,
                ));
            }
            return Err(protocol::error(
                protocol::ERR_WORKER_TERMINATION_FAILED,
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
            self.reconcile_workflow_task_slot(&result.run.task_id)?;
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
        self.reconcile_workflow_task_slot(&result.run.task_id)?;
        if result.created && interrupt {
            if !self.terminate_run_workers_up_to(&run_id, result.lease_epoch) {
                // Interjection already bumped the lease epoch. Pause the run but
                // keep that lease held so the still-alive old Worker cannot get
                // a second writer alongside it.
                let keep_lease = self.pause_workflow_keeping_lease_or_expired(
                    result.run.id.clone(),
                    result.lease_epoch,
                );
                return Err(self.worker_termination_failure(
                    &result.run.id,
                    result.lease_epoch,
                    keep_lease,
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
