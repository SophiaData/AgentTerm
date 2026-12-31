//! Workflow dispatch admission and the Pause transitions, including the
//! retained-lease pause variants.

use super::bot_comms::{insert_bot_comm, system_comm};
use super::leases::{read_lease_for_run, read_lease_for_run_epoch, upsert_lease, validate_lease};
use super::{
    bump_revision, ensure_run_running, read_active_run_for_issue, read_run, stable_hash,
    update_run, validate_nonempty, write_transaction,
};
use crate::automation::{
    BotComm, BotCommDeliveryStatus, BotCommEdgeType, LeaseOwnerRole, MAX_INITIAL_INSTRUCTION_CHARS,
    MAX_TURNS_HARD_LIMIT, MAX_WALL_SECS_HARD_LIMIT, ParallelWorkflowAssignment,
    ParallelWorkflowDispatch, ParallelWorkflowResult, WorkflowDispatch, WorkflowDispatchResult,
    WorkflowMainIntent, WorkflowMainSlot, WorkflowRunStatus, WorkflowTransitionResult,
    WorktreeLeaseRequest, WORKFLOW_MAIN_INTENT_CLAIM, WORKFLOW_MAIN_INTENT_PROMOTE,
};
use crate::repository::{
    RepositoryError, SqliteBoardRepository, ensure_dependencies_done,
    ensure_not_required_by_active_tasks,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

impl SqliteBoardRepository {
    pub(super) fn connection_guard(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Connection>, RepositoryError> {
        self.connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))
    }

    /// Dispatch without a global worker cap. Callers that enforce a cap must
    /// use `dispatch_workflow_with_limit` so the count and the insert share one
    /// transaction.
    pub fn dispatch_workflow(
        &self,
        request: &WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_workflow_with_limit(request, usize::MAX)
    }

    /// Dispatch a workflow run while enforcing the global occupied-run cap in the
    /// same IMMEDIATE transaction as the insert. The earlier separate
    /// count-then-dispatch pair released the connection between the two reads,
    /// so a second dispatcher could pass the cap in that window.
    pub fn dispatch_workflow_with_limit(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_admitted(request, max_workers, None, false)
    }

    /// Dispatch after the cross-process main-task ledger already admitted the
    /// slot. SQLite therefore keeps workflow state/idempotency only and never
    /// applies a second global capacity or queue gate.
    pub fn dispatch_workflow_with_main_ledger_admission(
        &self,
        request: &WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_admitted(request, usize::MAX, None, true)
    }

    pub fn promote_workflow(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
        sequence: i64,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_admitted(request, max_workers, Some(sequence), false)
    }

    /// Promote the workflow projected by the main-ledger queue front. The
    /// projection row is consumed separately with `consume_workflow_queue`
    /// after the ledger promotion commits, so a failed ledger append cannot
    /// leave "SQLite dequeued but ledger not promoted".
    pub fn promote_workflow_with_main_ledger_admission(
        &self,
        request: &WorkflowDispatch,
        sequence: i64,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_admitted(request, usize::MAX, Some(sequence), true)
    }

    /// Admit exactly two independent runs as one occupied main-task slot.
    /// Both run rows, leases and the group idempotency record are committed
    /// together, so a partial group can never become executable.
    pub fn dispatch_parallel_workflow(
        &self,
        request: &ParallelWorkflowDispatch,
        max_workers: usize,
        daemon_instance_id: &str,
        now: u64,
    ) -> Result<ParallelWorkflowResult, RepositoryError> {
        self.dispatch_parallel_workflow_inner(
            request,
            max_workers,
            daemon_instance_id,
            now,
            false,
        )
    }

    pub fn dispatch_parallel_workflow_with_main_ledger_admission(
        &self,
        request: &ParallelWorkflowDispatch,
        daemon_instance_id: &str,
        now: u64,
    ) -> Result<ParallelWorkflowResult, RepositoryError> {
        self.dispatch_parallel_workflow_inner(
            request,
            usize::MAX,
            daemon_instance_id,
            now,
            true,
        )
    }

    fn dispatch_parallel_workflow_inner(
        &self,
        request: &ParallelWorkflowDispatch,
        max_workers: usize,
        daemon_instance_id: &str,
        now: u64,
        main_ledger_admitted: bool,
    ) -> Result<ParallelWorkflowResult, RepositoryError> {
        validate_nonempty(&request.group_id, "group_id")?;
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(daemon_instance_id, "daemon_instance_id")?;
        let [first_assignment, second_assignment] = &request.assignments;
        if first_assignment.worktree_id == second_assignment.worktree_id {
            return Err(RepositoryError::Invalid(
                "并行分工必须使用独立 Worktree".into(),
            ));
        }
        let dispatch_json = serde_json::to_string(request)?;
        if dispatch_json.len() > 64 * 1024 {
            return Err(RepositoryError::Limit("并行派发参数过长".into()));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing: Option<(String, String, String)> = tx
            .query_row(
                "SELECT dispatch_json, first_run_id, second_run_id
                 FROM workflow_parallel_groups WHERE id = ?1",
                params![request.group_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((stored_json, first_id, second_id)) = existing {
            if stored_json != dispatch_json {
                return Err(RepositoryError::Conflict("并行组参数已经绑定".into()));
            }
            let first = read_run(&tx, &first_id)?
                .ok_or_else(|| RepositoryError::Invalid("并行组缺少第一项运行".into()))?;
            let second = read_run(&tx, &second_id)?
                .ok_or_else(|| RepositoryError::Invalid("并行组缺少第二项运行".into()))?;
            let leases = [
                read_lease_for_run(&tx, &first_id)?,
                read_lease_for_run(&tx, &second_id)?,
            ];
            tx.commit()?;
            return Ok(ParallelWorkflowResult {
                group_id: request.group_id.clone(),
                runs: [first, second],
                leases,
                created: false,
            });
        }
        ensure_no_open_parallel_group(&tx, &request.task_id)?;
        let task_busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs run WHERE run.task_id = ?1 AND (
                run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                OR EXISTS(SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)
             )) OR EXISTS(SELECT 1 FROM tasks WHERE id = ?1 AND
                    (active_attempt_id IS NOT NULL OR writer_lease_id IS NOT NULL))",
            params![request.task_id],
            |row| row.get(0),
        )?;
        if task_busy {
            return Err(RepositoryError::Conflict(
                "任务已有活跃运行或未释放租约".into(),
            ));
        }
        if !main_ledger_admitted {
            let queue_waiting: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_queue WHERE cancelled = 0)",
                [],
                |row| row.get(0),
            )?;
            if queue_waiting {
                return Err(RepositoryError::Conflict(
                    "已有排队工作流，请先派发队首".into(),
                ));
            }
            ensure_capacity(&tx, max_workers)?;
        }
        ensure_dependencies_done(&tx, &request.task_id)?;
        ensure_not_required_by_active_tasks(&tx, &request.task_id)?;
        let create_assignment = |index, assignment: &ParallelWorkflowAssignment| {
            let issue_id = format!("parallel:{}:{index}", request.group_id);
            let dispatch = WorkflowDispatch {
                run_id: String::new(),
                issue_id,
                task_id: request.task_id.clone(),
                worktree_id: assignment.worktree_id.clone(),
                daemon_instance_id: daemon_instance_id.to_owned(),
                budgets: assignment.budgets.clone(),
                initial_instruction: Some(assignment.instruction.clone()),
                verification_argv: assignment.verification_argv.clone(),
                coder_cli: Some(assignment.coder_cli),
                reviewer_cli: Some(assignment.reviewer_cli),
                child_pid: None,
                child_start_ts: None,
                now,
            };
            validate_nonempty(&dispatch.issue_id, "issue_id")?;
            validate_nonempty(&dispatch.worktree_id, "worktree_id")?;
            validate_dispatch_options(&dispatch)?;
            if assignment.instruction.trim().is_empty() || assignment.verification_argv.is_empty() {
                return Err(RepositoryError::Invalid(
                    "每项分工都需要指令和验收命令".into(),
                ));
            }
            let writer_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM worktree_leases WHERE worktree_id = ?1)
                 OR EXISTS(SELECT 1 FROM worktrees WHERE id = ?1 AND writer_lease_id IS NOT NULL)
                 OR EXISTS(SELECT 1 FROM attempts WHERE worktree_id = ?1 AND status = 'Running')",
                params![assignment.worktree_id],
                |row| row.get(0),
            )?;
            if writer_exists {
                return Err(RepositoryError::LeaseConflict);
            }
            let result = Self::create_workflow_run(&tx, &dispatch)?;
            if result.run.status != WorkflowRunStatus::Running {
                return Err(RepositoryError::Conflict("派发规则拒绝了并行分工".into()));
            }
            Ok((result.run, result.lease))
        };
        let (first, first_lease) = create_assignment(0, first_assignment)?;
        let (second, second_lease) = create_assignment(1, second_assignment)?;
        tx.execute(
            "INSERT INTO workflow_parallel_groups
             (id, task_id, first_run_id, second_run_id, dispatch_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                request.group_id,
                request.task_id,
                first.id,
                second.id,
                dispatch_json,
            ],
        )?;
        update_dispatched_task(&tx, &request.task_id, WorkflowRunStatus::Running, now)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ParallelWorkflowResult {
            group_id: request.group_id.clone(),
            runs: [first, second],
            leases: [Some(first_lease), Some(second_lease)],
            created: true,
        })
    }

    fn dispatch_admitted(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
        queue_sequence: Option<i64>,
        main_ledger_admitted: bool,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        validate_dispatch_options(request)?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        ensure_no_open_parallel_group(&tx, &request.task_id)?;
        let verification_json = serde_json::to_string(&request.verification_argv)?;
        if let Some(existing) = read_active_run_for_issue(&tx, &request.issue_id)? {
            if queue_sequence.is_some() && !main_ledger_admitted {
                return Err(RepositoryError::Conflict("任务已有活跃运行".into()));
            }
            if existing.task_id != request.task_id
                || existing.worktree_id.as_deref() != Some(request.worktree_id.as_str())
            {
                return Err(RepositoryError::Conflict(
                    "活跃事项已绑定不同任务或 Worktree".into(),
                ));
            }
            let previous: Option<String> = tx
                .query_row(
                    "SELECT argv_json FROM workflow_verification_commands WHERE run_id = ?1",
                    params![existing.id],
                    |row| row.get(0),
                )
                .optional()?;
            if previous.as_deref().unwrap_or("[]") != verification_json {
                return Err(RepositoryError::Conflict(
                    "活跃运行的验收命令已经绑定".into(),
                ));
            }
            let previous_cli: Option<(Option<String>, Option<String>)> = tx
                .query_row(
                    "SELECT coder_cli, reviewer_cli FROM workflow_cli_bindings WHERE run_id = ?1",
                    params![existing.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if previous_cli.unwrap_or_default()
                != (
                    request.coder_cli.map(|cli| cli.as_str().to_string()),
                    request.reviewer_cli.map(|cli| cli.as_str().to_string()),
                )
            {
                return Err(RepositoryError::Conflict("运行的 CLI 角色已经绑定".into()));
            }
            if existing.pause_reason.as_deref() == Some("REVIEW_APPROVED_AWAITING_HUMAN") {
                return Err(RepositoryError::HumanApprovalRequired);
            }
            let lease = read_lease_for_run(&tx, &existing.id)?
                .ok_or_else(|| RepositoryError::Invalid("活跃运行缺少 Worktree 租约".into()))?;
            return Ok(WorkflowDispatchResult {
                run: existing,
                lease,
                created: false,
                comms: Vec::new(),
            });
        }
        let task_busy: bool = tx.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM workflow_runs
                WHERE task_id = ?1 AND status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
             ) OR EXISTS(
                SELECT 1 FROM worktree_leases lease
                JOIN workflow_runs run ON run.id = lease.run_id
                WHERE run.task_id = ?1
             )",
            params![request.task_id],
            |row| row.get(0),
        )?;
        if task_busy {
            return Err(RepositoryError::Conflict(
                "任务已有活跃工作流或未释放租约".into(),
            ));
        }
        if let Some(expected_sequence) = queue_sequence {
            let queued: Option<(i64, String, String, bool)> = tx
                .query_row(
                    "SELECT sequence, task_id, dispatch_json, cancelled
                     FROM workflow_queue WHERE sequence = ?1",
                    params![expected_sequence],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?;
            if let Some((sequence, task_id, json, cancelled)) = queued {
                let mut stored: WorkflowDispatch = serde_json::from_str(&json)?;
                if stored.worktree_id.is_empty() {
                    stored.worktree_id = request.worktree_id.clone();
                }
                if sequence != expected_sequence
                    || task_id != request.task_id
                    || cancelled
                    || stored != normalized_queued_dispatch(request)
                {
                    return Err(RepositoryError::Conflict(
                        "工作流排队项或绑定参数已变化".into(),
                    ));
                }
            } else if !main_ledger_admitted {
                return Err(RepositoryError::Conflict("工作流排队项已变化".into()));
            }
        } else if !main_ledger_admitted {
            let queued: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_queue WHERE cancelled = 0)",
                [],
                |row| row.get(0),
            )?;
            if queued {
                return Err(RepositoryError::Conflict(
                    "已有排队工作流，请先派发队首".into(),
                ));
            }
        }
        if !main_ledger_admitted {
            ensure_capacity(&tx, max_workers)?;
        }
        ensure_dependencies_done(&tx, &request.task_id)?;
        ensure_not_required_by_active_tasks(&tx, &request.task_id)?;
        let result = Self::create_workflow_run(&tx, request)?;
        update_dispatched_task(&tx, &request.task_id, result.run.status, request.now)?;
        if let Some(sequence) = queue_sequence
            && !main_ledger_admitted
        {
            tx.execute(
                "DELETE FROM workflow_queue WHERE sequence = ?1",
                params![sequence],
            )?;
        }
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    fn create_workflow_run(
        tx: &Transaction<'_>,
        request: &WorkflowDispatch,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        let initial_instruction = request
            .initial_instruction
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let worktree_task = tx
            .query_row(
                "SELECT task_id FROM worktrees WHERE id = ?1 AND archived = 0",
                params![request.worktree_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("Worktree 不存在或已归档".into()))?;
        if worktree_task != request.task_id {
            return Err(RepositoryError::Invalid("Worktree 与任务绑定不一致".into()));
        }
        let run_id = if request.run_id.trim().is_empty() {
            crate::automation::workflow_default_run_id(&request.issue_id, request.now)
        } else {
            request.run_id.clone()
        };
        validate_nonempty(&run_id, "run_id")?;
        tx.execute(
            "INSERT INTO workflow_runs
                (id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                 current_turns, max_turns, max_wall_secs, started_at, updated_at,
                 last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                 decision_repair_attempts)
             VALUES (?1, ?2, ?3, ?4, 'RUNNING', 1, ?5, 0, ?6, ?7, ?8, ?8,
                     NULL, NULL, 0, 0, 0)",
            params![
                run_id,
                request.issue_id,
                request.task_id,
                request.worktree_id,
                request.budgets.max_loops,
                request.budgets.max_turns,
                request.budgets.max_wall_secs,
                request.now,
            ],
        )?;
        if request.coder_cli.is_some() || request.reviewer_cli.is_some() {
            tx.execute("INSERT INTO workflow_cli_bindings(run_id, coder_cli, reviewer_cli) VALUES (?1, ?2, ?3)", params![run_id, request.coder_cli.map(|cli| cli.as_str()), request.reviewer_cli.map(|cli| cli.as_str())])?;
        }
        if !request.verification_argv.is_empty() {
            tx.execute(
                "INSERT INTO workflow_verification_commands(run_id, argv_json) VALUES (?1, ?2)",
                params![run_id, serde_json::to_string(&request.verification_argv)?],
            )?;
        }
        let lease = upsert_lease(
            tx,
            &WorktreeLeaseRequest {
                worktree_id: request.worktree_id.clone(),
                issue_id: request.issue_id.clone(),
                run_id: run_id.clone(),
                owner_role: LeaseOwnerRole::Coder,
                daemon_instance_id: request.daemon_instance_id.clone(),
                child_pid: request.child_pid,
                child_start_ts: request.child_start_ts,
                now: request.now,
            },
        )?;
        let mut dispatch_payload = serde_json::json!({
            "kind": "dispatch",
            "taskId": request.task_id,
            "worktreeId": request.worktree_id,
            "coderCli": request.coder_cli,
            "reviewerCli": request.reviewer_cli
        });
        if let Some(instruction) = initial_instruction {
            dispatch_payload["initialInstruction"] =
                serde_json::Value::String(instruction.to_owned());
        }
        let comm = insert_bot_comm(
            tx,
            BotComm {
                comm_id: format!("comm-{:016x}", stable_hash(&format!("dispatch:{run_id}"))),
                run_id: run_id.clone(),
                issue_id: request.issue_id.clone(),
                from_actor: "SYSTEM".into(),
                to_actor: "CODER".into(),
                edge_type: BotCommEdgeType::Handoff,
                loop_index: 1,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("dispatch:{run_id}:loop:1"),
                payload_json: dispatch_payload.to_string(),
                created_at: request.now,
                delivered_at: Some(request.now),
            },
        )?
        .0;
        let mut run = read_run(tx, &run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if comm.delivery_status == BotCommDeliveryStatus::BlockedPolicy {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some("POLICY_BLOCKED".into());
            run.updated_at = request.now;
            update_run(tx, &run)?;
            tx.execute(
                "DELETE FROM worktree_leases
                 WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![request.worktree_id, run.id, lease.lease_epoch],
            )?;
        }
        Ok(WorkflowDispatchResult {
            run,
            lease,
            created: true,
            comms: vec![comm],
        })
    }

    pub fn enqueue_workflow(
        &self,
        request: &WorkflowDispatch,
    ) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_dispatch_options(request)?;
        let json = serde_json::to_string(&normalized_queued_dispatch(request))?;
        if json.len() > 32 * 1024 {
            return Err(RepositoryError::Limit("排队参数过长".into()));
        }
        let request_id = crate::automation::workflow_queue_request_id(request)?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        ensure_no_open_parallel_group(&tx, &request.task_id)?;
        let active: bool = tx.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM workflow_runs
                WHERE (task_id = ?1 OR issue_id = ?2)
                  AND status IN ('RUNNING','WAITING_APPROVAL','QUEUED')
            )",
            params![request.task_id, request.issue_id],
            |row| row.get(0),
        )?;
        if active {
            return Err(RepositoryError::Conflict("任务已有活跃运行".into()));
        }
        let existing: Option<(i64, String, bool)> = tx
            .query_row(
                "SELECT sequence, dispatch_json, cancelled
                 FROM workflow_queue WHERE task_id = ?1 OR issue_id = ?2",
                params![request.task_id, request.issue_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((sequence, existing_json, cancelled)) = existing {
            if !cancelled && existing_json != json {
                return Err(RepositoryError::Conflict(
                    "排队任务的派发参数已经绑定".into(),
                ));
            }
            if !cancelled {
                let queue = read_workflow_queue(&tx)?;
                tx.commit()?;
                return Ok(queue);
            }
            tx.execute(
                "DELETE FROM workflow_queue WHERE sequence = ?1",
                params![sequence],
            )?;
        }
        {
            ensure_dependencies_done(&tx, &request.task_id)?;
            ensure_not_required_by_active_tasks(&tx, &request.task_id)?;
            let count: i64 =
                tx.query_row(
                    "SELECT COUNT(*) FROM workflow_queue WHERE cancelled = 0",
                    [],
                    |row| row.get(0),
                )?;
            if count >= 64 {
                return Err(RepositoryError::Limit("工作流队列已满".into()));
            }
            tx.execute(
                "INSERT INTO workflow_queue
                    (task_id, issue_id, dispatch_json, request_id, cancelled)
                 VALUES (?1, ?2, ?3, ?4, 0)",
                params![request.task_id, request.issue_id, json, request_id],
            )?;
            bump_revision(&tx)?;
        }
        let queue = read_workflow_queue(&tx)?;
        tx.commit()?;
        Ok(queue)
    }

    pub fn workflow_queue(
        &self,
    ) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
        let connection = self.connection_guard()?;
        read_workflow_queue(&connection)
    }

    /// Raw payload projection rows, including cancelled tombstones. Queue
    /// order is never derived from this list; it is only used to reconcile the
    /// authoritative main-ledger FIFO.
    pub fn workflow_queue_projections(
        &self,
    ) -> Result<
        Vec<(
            i64,
            bool,
            Option<String>,
            crate::automation::QueuedWorkflow,
        )>,
        RepositoryError,
    > {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare(
            "SELECT sequence, dispatch_json, cancelled, request_id
             FROM workflow_queue ORDER BY sequence",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)? != 0,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut result = Vec::new();
        for row in rows {
            let (sequence, dispatch_json, cancelled, request_id) = row?;
            result.push((
                sequence,
                cancelled,
                request_id,
                crate::automation::QueuedWorkflow {
                    sequence,
                    position: result.len() as u32 + 1,
                    dispatch: serde_json::from_str(&dispatch_json)?,
                },
            ));
        }
        Ok(result)
    }

    pub fn set_workflow_queue_request_id(
        &self,
        sequence: i64,
        request_id: &str,
    ) -> Result<(), RepositoryError> {
        let connection = self.connection_guard()?;
        connection.execute(
            "UPDATE workflow_queue SET request_id = ?2
             WHERE sequence = ?1 AND (request_id IS NULL OR request_id = ?2)",
            params![sequence, request_id],
        )?;
        Ok(())
    }

    pub fn remote_workflow_state(
        &self,
        run_id: &str,
    ) -> Result<Option<WorkflowRunStatus>, RepositoryError> {
        let connection = self.connection_guard()?;
        Ok(read_run(&connection, run_id)?.map(|run| run.status))
    }

    pub fn cancel_queued_workflow(
        &self,
        task_id: &str,
        sequence: i64,
    ) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "DELETE FROM workflow_queue WHERE task_id = ?1 AND sequence = ?2",
            params![task_id, sequence],
        )?;
        if changed == 0 {
            return Err(RepositoryError::Conflict("排队任务已变化".into()));
        }
        bump_revision(&tx)?;
        let queue = read_workflow_queue(&tx)?;
        tx.commit()?;
        Ok(queue)
    }

    /// Mark the workflow payload as cancelled before the authoritative ledger
    /// queue entry is removed. A crash between the two writes leaves a dormant
    /// tombstone that reconciliation can finish, never an executable duplicate.
    pub fn mark_queued_workflow_cancelled(
        &self,
        task_id: &str,
        sequence: i64,
    ) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "UPDATE workflow_queue SET cancelled = 1
             WHERE task_id = ?1 AND sequence = ?2 AND cancelled = 0",
            params![task_id, sequence],
        )?;
        if changed == 0 {
            return Err(RepositoryError::Conflict("排队任务已变化".into()));
        }
        bump_revision(&tx)?;
        let queue = read_workflow_queue(&tx)?;
        tx.commit()?;
        Ok(queue)
    }

    /// Remove a cancelled or already-promoted payload projection. Removing a
    /// projection never changes FIFO order because the main ledger is the only
    /// authority for queued task order.
    pub fn remove_workflow_queue_projection(
        &self,
        task_id: &str,
        sequence: i64,
    ) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "DELETE FROM workflow_queue WHERE task_id = ?1 AND sequence = ?2",
            params![task_id, sequence],
        )?;
        if changed == 0 {
            return Err(RepositoryError::Conflict("排队任务已变化".into()));
        }
        bump_revision(&tx)?;
        let queue = read_workflow_queue(&tx)?;
        tx.commit()?;
        Ok(queue)
    }

    /// Explicit abandonment requires both workers to have stopped. A retained
    /// lease, including one past its TTL, always blocks this operation.
    pub fn abandon_parallel_workflow(
        &self,
        group_id: &str,
        task_id: &str,
        now: u64,
    ) -> Result<(), RepositoryError> {
        validate_nonempty(group_id, "group_id")?;
        validate_nonempty(task_id, "task_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "UPDATE workflow_parallel_groups AS g SET released_at = ?3
             WHERE g.id = ?1 AND g.task_id = ?2 AND g.released_at IS NULL
               AND 2 = (SELECT COUNT(*) FROM workflow_runs r
                 WHERE r.id IN (g.first_run_id, g.second_run_id) AND r.task_id = g.task_id
                   AND r.status IN ('PAUSED', 'INTERRUPTED', 'FAILED')
                   AND NOT EXISTS (SELECT 1 FROM worktree_leases l
                     WHERE l.run_id = r.id OR l.worktree_id = r.worktree_id)
                   AND NOT EXISTS (SELECT 1 FROM worktrees w
                     WHERE w.id = r.worktree_id AND w.writer_lease_id IS NOT NULL)
                   AND NOT EXISTS (SELECT 1 FROM attempts a
                     WHERE a.worktree_id = r.worktree_id AND a.status = 'Running'))",
            params![group_id, task_id, now],
        )?;
        if changed != 1 {
            return Err(RepositoryError::Conflict(
                "请核对并行组并先停止两项运行，确认所有写入租约均已释放".into(),
            ));
        }
        tx.execute(
            "UPDATE tasks SET status = 'Blocked', human_approved = 0, updated_at = ?2
             WHERE id = ?1",
            params![task_id, now],
        )?;
        crate::repository::insert_event_tx(
            &tx,
            &crate::repository::TaskEvent {
                id: None,
                task_id: task_id.to_owned(),
                worktree_id: None,
                attempt_id: None,
                kind: "ParallelGroupAbandoned".into(),
                payload: serde_json::json!({"groupId": group_id}).to_string(),
                created_at: now,
            },
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn pause_workflow(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_transition(run_id, lease_epoch, reason, now, false)
    }

    /// Resume a paused or interrupted run after the caller has verified its
    /// worktree. A fresh lease epoch is mandatory so an old worker can never
    /// re-enter the run. The transaction keeps the state change, lease and
    /// audit event atomic.
    pub fn resume_workflow(
        &self,
        run_id: &str,
        daemon_instance_id: &str,
        now: u64,
        max_workers: usize,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.resume_workflow_inner(
            run_id,
            daemon_instance_id,
            now,
            max_workers,
            false,
        )
    }

    pub fn resume_workflow_with_main_ledger_admission(
        &self,
        run_id: &str,
        daemon_instance_id: &str,
        now: u64,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.resume_workflow_inner(run_id, daemon_instance_id, now, usize::MAX, true)
    }

    fn resume_workflow_inner(
        &self,
        run_id: &str,
        daemon_instance_id: &str,
        now: u64,
        max_workers: usize,
        main_ledger_admitted: bool,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(daemon_instance_id, "daemon_instance_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if !matches!(
            run.status,
            WorkflowRunStatus::Paused | WorkflowRunStatus::Interrupted
        ) {
            return Err(RepositoryError::Conflict(format!(
                "工作流运行当前状态为 {}，只能恢复已暂停或已中断运行",
                run.status.as_str()
            )));
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let task_id: String = tx.query_row(
            "SELECT task_id FROM worktrees WHERE id = ?1 AND archived = 0",
            params![worktree_id],
            |row| row.get(0),
        )?;
        if task_id != run.task_id {
            return Err(RepositoryError::Invalid("Worktree 与任务绑定不一致".into()));
        }
        let lease_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM worktree_leases WHERE worktree_id = ?1)",
            params![worktree_id],
            |row| row.get(0),
        )?;
        if lease_exists {
            return Err(RepositoryError::LeaseConflict);
        }
        let writer_busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM worktrees WHERE id = ?1 AND writer_lease_id IS NOT NULL)
             OR EXISTS(SELECT 1 FROM attempts WHERE worktree_id = ?1 AND status = 'Running')",
            params![worktree_id],
            |row| row.get(0),
        )?;
        if writer_busy {
            return Err(RepositoryError::LeaseConflict);
        }
        if !main_ledger_admitted {
            ensure_capacity(&tx, max_workers)?;
        }
        let lease = upsert_lease(
            &tx,
            &WorktreeLeaseRequest {
                worktree_id: worktree_id.clone(),
                issue_id: run.issue_id.clone(),
                run_id: run.id.clone(),
                owner_role: LeaseOwnerRole::Coder,
                daemon_instance_id: daemon_instance_id.to_owned(),
                child_pid: None,
                child_start_ts: None,
                now,
            },
        )?;
        let previous_status = run.status.as_str();
        run.status = WorkflowRunStatus::Running;
        run.pause_reason = None;
        run.updated_at = now;
        update_run(&tx, &run)?;
        update_dispatched_task(&tx, &run.task_id, WorkflowRunStatus::Running, now)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "CODER",
                &format!("resume:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_resumed",
                    "previousStatus": previous_status,
                    "leaseEpoch": lease.lease_epoch
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowDispatchResult {
            run,
            lease,
            created: true,
            comms: vec![comm],
        })
    }

    /// Pause a still-Running run on behalf of the drive loop. The operator
    /// `pause_workflow` is also the retry path that releases a lease retained
    /// after a Worker termination failure; the drive loop must never take that
    /// path once the run was paused outside its control. This variant checks
    /// `run.status == Running` inside the same transaction and refuses to
    /// release the retained lease otherwise.
    pub fn pause_running_workflow(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_transition(run_id, lease_epoch, reason, now, true)
    }

    fn pause_workflow_transition(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
        require_running: bool,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if require_running {
            ensure_run_running(&run, "暂停该工作流运行")?;
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = validate_lease(&tx, &worktree_id, run_id, lease_epoch, now, None)?;
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run.id, lease.lease_epoch],
        )?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    /// Pause the run while keeping its worktree lease held. Used when a Worker
    /// could not be reliably terminated: the old process may still be writing,
    /// so the lease stays with the current epoch and keeps blocking a second
    /// writer until a retry of `workflow.pause` terminates the Worker and
    /// releases it.
    pub fn pause_workflow_keeping_lease(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_keeping_lease_transition(run_id, lease_epoch, reason, now, false)
    }

    /// Operator-retry variant of `pause_workflow_keeping_lease` that also
    /// accepts an already expired lease. A failed Worker termination must still
    /// leave the run Paused, and the lease row must stay (not be released) so
    /// the operator keeps seeing the retained-lease warning until a later retry
    /// terminates the old Worker and releases the lease.
    pub fn pause_expired_workflow_keeping_lease(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_keeping_lease_transition(run_id, lease_epoch, reason, now, true)
    }

    fn pause_workflow_keeping_lease_transition(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
        allow_expired: bool,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = if allow_expired {
            read_lease_for_run_epoch(&tx, &worktree_id, run_id, lease_epoch)?
        } else {
            validate_lease(&tx, &worktree_id, run_id, lease_epoch, now, None)?
        };
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause-keep-lease:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason,
                    "leaseRetained": true
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    /// Operator retry for a retained lease that has already expired: the
    /// Workers were terminated, so the run may be paused and the stale lease
    /// row released. A missing row, a mismatched epoch or a lease now owned by
    /// another run is `StaleLease` (`ERR_STALE_LEASE`).
    pub fn pause_expired_workflow_and_release(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        validate_nonempty(reason, "reason")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut run = read_run(&tx, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease = read_lease_for_run_epoch(&tx, &worktree_id, run_id, lease_epoch)?;
        run.status = WorkflowRunStatus::Paused;
        run.pause_reason = Some(reason.to_owned());
        run.updated_at = now;
        update_run(&tx, &run)?;
        tx.execute(
            "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![lease.worktree_id, run_id, lease_epoch],
        )?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("pause:{reason}:{}:{}", run.id, lease.lease_epoch),
                serde_json::json!({
                    "kind": "workflow_paused",
                    "reason": reason,
                    "leaseReleased": true
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowTransitionResult {
            run,
            lease,
            checkpoint: None,
            comms: vec![comm],
            circuit_breaker: Some(reason.to_owned()),
        })
    }

    pub fn workflow_cli_binding(
        &self,
        run_id: &str,
    ) -> Result<
        (
            Option<crate::automation::ManagedCli>,
            Option<crate::automation::ManagedCli>,
        ),
        RepositoryError,
    > {
        let connection = self.connection_guard()?;
        let binding: Option<(Option<String>, Option<String>)> = connection
            .query_row(
                "SELECT coder_cli, reviewer_cli FROM workflow_cli_bindings WHERE run_id = ?1",
                params![run_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let parse = |value: Option<String>| -> Result<Option<crate::automation::ManagedCli>, RepositoryError> {
            match value.as_deref() {
                None => Ok(None),
                Some("codex") => Ok(Some(crate::automation::ManagedCli::Codex)),
                Some("claude") => Ok(Some(crate::automation::ManagedCli::Claude)),
                _ => Err(RepositoryError::Invalid("未知受管 CLI".into())),
            }
        };
        let (coder, reviewer) = binding.unwrap_or_default();
        Ok((parse(coder)?, parse(reviewer)?))
    }

    /// Read the entire workflow store for the legacy main-task admission check.
    pub fn has_occupied_workflow_at(path: &std::path::Path) -> Result<bool, RepositoryError> {
        match std::fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
            Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
                return Err(RepositoryError::Invalid("受管运行数据库路径无效".into()));
            }
            Ok(_) => {}
        }
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        has_occupied_workflow(&connection)
    }

    /// Count every active operation, including pending approvals and retained
    /// leases, using the full repository rather than the bounded UI snapshot.
    pub fn workflow_dispatch_counts(
        &self,
        issue_id: &str,
    ) -> Result<(usize, bool), RepositoryError> {
        validate_nonempty(issue_id, "issue_id")?;
        let connection = self.connection_guard()?;
        let occupied = occupied_runs(&connection)?;
        let already_active = read_active_run_for_issue(&connection, issue_id)?.is_some();
        Ok((occupied, already_active))
    }

    pub fn workflow_task_project_id(&self, task_id: &str) -> Result<String, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT project_id FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("任务不存在".into()))
    }

    pub fn workflow_run_task_id(&self, run_id: &str) -> Result<String, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT task_id FROM workflow_runs WHERE id = ?1",
                params![run_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))
    }

    /// Whether this board task still owns a managed-workflow main slot.
    /// Kept in lockstep with `occupied_workflows`, but scoped to one task.
    pub fn workflow_task_occupied(&self, task_id: &str) -> Result<bool, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let connection = self.connection_guard()?;
        workflow_task_occupied(&connection, task_id)
    }

    pub fn occupied_workflow_tasks(&self) -> Result<Vec<(String, String)>, RepositoryError> {
        let connection = self.connection_guard()?;
        let has_groups: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_parallel_groups')",
            [],
            |row| row.get(0),
        )?;
        let mut statement = if has_groups {
            connection.prepare(
                "SELECT DISTINCT task.id, task.project_id
                 FROM tasks task
                 WHERE EXISTS (
                     SELECT 1 FROM workflow_parallel_groups group_row
                     WHERE group_row.task_id = task.id AND group_row.released_at IS NULL
                 ) OR EXISTS (
                     SELECT 1 FROM workflow_runs run
                     WHERE run.task_id = task.id
                       AND (
                         run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                         OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)
                       )
                       AND NOT EXISTS (
                         SELECT 1 FROM workflow_parallel_groups group_row
                         WHERE group_row.released_at IS NULL
                           AND run.id IN (group_row.first_run_id, group_row.second_run_id)
                       )
                 )
                 ORDER BY task.id",
            )?
        } else {
            connection.prepare(
                "SELECT DISTINCT task.id, task.project_id
                 FROM tasks task
                 WHERE EXISTS (
                     SELECT 1 FROM workflow_runs run
                     WHERE run.task_id = task.id
                       AND (
                         run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                         OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)
                       )
                 )
                 ORDER BY task.id",
            )?
        };
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn workflow_parallel_group_exists(&self, group_id: &str) -> Result<bool, RepositoryError> {
        validate_nonempty(group_id, "group_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_parallel_groups WHERE id = ?1)",
                params![group_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub fn workflow_main_slot(
        &self,
        task_id: &str,
    ) -> Result<Option<crate::automation::WorkflowMainSlot>, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT task_id, project_id, owner_id, generation
                 FROM workflow_main_slots WHERE task_id = ?1",
                params![task_id],
                |row| {
                    Ok(crate::automation::WorkflowMainSlot {
                        task_id: row.get(0)?,
                        project_id: row.get(1)?,
                        owner_id: row.get(2)?,
                        generation: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn workflow_main_slots(
        &self,
    ) -> Result<Vec<crate::automation::WorkflowMainSlot>, RepositoryError> {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare(
            "SELECT task_id, project_id, owner_id, generation
             FROM workflow_main_slots ORDER BY task_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(crate::automation::WorkflowMainSlot {
                task_id: row.get(0)?,
                project_id: row.get(1)?,
                owner_id: row.get(2)?,
                generation: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist the exact ledger ticket for one active workflow task. An
    /// existing ticket is idempotent only for the same generation; replacing a
    /// different generation requires an explicit exact delete first.
    pub fn save_workflow_main_slot(
        &self,
        slot: &crate::automation::WorkflowMainSlot,
        now: u64,
    ) -> Result<(), RepositoryError> {
        validate_nonempty(&slot.task_id, "task_id")?;
        validate_nonempty(&slot.project_id, "project_id")?;
        validate_nonempty(&slot.owner_id, "owner_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing: Option<(String, String, String, u64)> = tx
            .query_row(
                "SELECT task_id, project_id, owner_id, generation
                 FROM workflow_main_slots WHERE task_id = ?1",
                params![slot.task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if let Some(existing) = existing {
            if existing
                == (
                    slot.task_id.clone(),
                    slot.project_id.clone(),
                    slot.owner_id.clone(),
                    slot.generation,
                )
            {
                tx.commit()?;
                return Ok(());
            }
            return Err(RepositoryError::Conflict(
                "任务已有另一个主账本槽票据".into(),
            ));
        }
        tx.execute(
            "INSERT INTO workflow_main_slots
                (task_id, project_id, owner_id, generation, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                slot.task_id,
                slot.project_id,
                slot.owner_id,
                slot.generation,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_workflow_main_slot(
        &self,
        task_id: &str,
        generation: u64,
    ) -> Result<bool, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let connection = self.connection_guard()?;
        let changed = connection.execute(
            "DELETE FROM workflow_main_slots
             WHERE task_id = ?1 AND generation = ?2",
            params![task_id, generation],
        )?;
        Ok(changed != 0)
    }

    /// Advance one exact persisted workflow ticket after the corresponding
    /// main-ledger slot was proven to exist under the same generation.
    pub fn replace_workflow_main_slot(
        &self,
        expected: &WorkflowMainSlot,
        next: &WorkflowMainSlot,
        now: u64,
    ) -> Result<(), RepositoryError> {
        validate_nonempty(&expected.task_id, "task_id")?;
        validate_nonempty(&next.task_id, "task_id")?;
        validate_nonempty(&next.project_id, "project_id")?;
        validate_nonempty(&next.owner_id, "owner_id")?;
        if expected.task_id != next.task_id {
            return Err(RepositoryError::Invalid(
                "主账本槽票据不能跨任务替换".into(),
            ));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing: Option<WorkflowMainSlot> = tx
            .query_row(
                "SELECT task_id, project_id, owner_id, generation
                 FROM workflow_main_slots WHERE task_id = ?1",
                params![expected.task_id],
                |row| {
                    Ok(WorkflowMainSlot {
                        task_id: row.get(0)?,
                        project_id: row.get(1)?,
                        owner_id: row.get(2)?,
                        generation: row.get(3)?,
                    })
                },
            )
            .optional()?;
        let Some(existing) = existing else {
            return Err(RepositoryError::Conflict(
                "主账本槽票据已不存在".into(),
            ));
        };
        if &existing == next {
            tx.commit()?;
            return Ok(());
        }
        if &existing != expected {
            return Err(RepositoryError::Conflict(
                "主账本槽票据已经变化".into(),
            ));
        }
        tx.execute(
            "UPDATE workflow_main_slots
             SET project_id = ?2, owner_id = ?3, generation = ?4, updated_at = ?5
             WHERE task_id = ?1",
            params![
                next.task_id,
                next.project_id,
                next.owner_id,
                next.generation,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn workflow_main_intents(&self) -> Result<Vec<WorkflowMainIntent>, RepositoryError> {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare(
            "SELECT task_id, kind, project_id, owner_id, min_generation,
                    generation, request_id, sequence, dispatch_json
             FROM workflow_main_intents ORDER BY task_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(WorkflowMainIntent {
                task_id: row.get(0)?,
                kind: row.get(1)?,
                project_id: row.get(2)?,
                owner_id: row.get(3)?,
                min_generation: row.get(4)?,
                generation: row.get(5)?,
                request_id: row.get(6)?,
                sequence: row.get(7)?,
                dispatch_json: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn workflow_main_intent(
        &self,
        task_id: &str,
    ) -> Result<Option<WorkflowMainIntent>, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT task_id, kind, project_id, owner_id, min_generation,
                        generation, request_id, sequence, dispatch_json
                 FROM workflow_main_intents WHERE task_id = ?1",
                params![task_id],
                |row| {
                    Ok(WorkflowMainIntent {
                        task_id: row.get(0)?,
                        kind: row.get(1)?,
                        project_id: row.get(2)?,
                        owner_id: row.get(3)?,
                        min_generation: row.get(4)?,
                        generation: row.get(5)?,
                        request_id: row.get(6)?,
                        sequence: row.get(7)?,
                        dispatch_json: row.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Persist the intent before any main-ledger mutation. An exact replay is
    /// idempotent; an existing different intent must be reconciled first.
    pub fn save_workflow_main_intent(
        &self,
        intent: &WorkflowMainIntent,
        now: u64,
    ) -> Result<(), RepositoryError> {
        validate_nonempty(&intent.task_id, "task_id")?;
        validate_nonempty(&intent.project_id, "project_id")?;
        validate_nonempty(&intent.owner_id, "owner_id")?;
        if intent.kind != WORKFLOW_MAIN_INTENT_CLAIM
            && intent.kind != WORKFLOW_MAIN_INTENT_PROMOTE
        {
            return Err(RepositoryError::Invalid(
                "主任务意图类型无效".into(),
            ));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing: Option<WorkflowMainIntent> = tx
            .query_row(
                "SELECT task_id, kind, project_id, owner_id, min_generation,
                        generation, request_id, sequence, dispatch_json
                 FROM workflow_main_intents WHERE task_id = ?1",
                params![intent.task_id],
                |row| {
                    Ok(WorkflowMainIntent {
                        task_id: row.get(0)?,
                        kind: row.get(1)?,
                        project_id: row.get(2)?,
                        owner_id: row.get(3)?,
                        min_generation: row.get(4)?,
                        generation: row.get(5)?,
                        request_id: row.get(6)?,
                        sequence: row.get(7)?,
                        dispatch_json: row.get(8)?,
                    })
                },
            )
            .optional()?;
        if let Some(existing) = existing {
            let same_operation = existing.task_id == intent.task_id
                && existing.kind == intent.kind
                && existing.project_id == intent.project_id
                && existing.owner_id == intent.owner_id
                && existing.min_generation == intent.min_generation
                && existing.request_id == intent.request_id
                && existing.sequence == intent.sequence
                && existing.dispatch_json == intent.dispatch_json;
            let generation_advance = same_operation
                && (existing.generation == intent.generation
                    || existing.generation.is_none());
            if !generation_advance {
                return Err(RepositoryError::Conflict(
                    "任务已有另一个未完成的主账本意图".into(),
                ));
            }
            tx.execute(
                "UPDATE workflow_main_intents SET generation = ?2, updated_at = ?3
                 WHERE task_id = ?1",
                params![intent.task_id, intent.generation, now],
            )?;
            tx.commit()?;
            return Ok(());
        }
        tx.execute(
            "INSERT INTO workflow_main_intents
                (task_id, kind, project_id, owner_id, min_generation, generation,
                 request_id, sequence, dispatch_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                intent.task_id,
                intent.kind,
                intent.project_id,
                intent.owner_id,
                intent.min_generation,
                intent.generation,
                intent.request_id,
                intent.sequence,
                intent.dispatch_json,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_workflow_main_intent(
        &self,
        intent: &WorkflowMainIntent,
    ) -> Result<bool, RepositoryError> {
        validate_nonempty(&intent.task_id, "task_id")?;
        let connection = self.connection_guard()?;
        let changed = connection.execute(
            "DELETE FROM workflow_main_intents
             WHERE task_id = ?1 AND kind = ?2 AND project_id = ?3 AND owner_id = ?4
               AND min_generation = ?5 AND generation IS ?6
               AND request_id IS ?7 AND sequence IS ?8",
            params![
                intent.task_id,
                intent.kind,
                intent.project_id,
                intent.owner_id,
                intent.min_generation,
                intent.generation,
                intent.request_id,
                intent.sequence
            ],
        )?;
        Ok(changed != 0)
    }

    /// Apply an exact intent transition such as persisting the normalized
    /// promotion payload before SQLite creates the workflow run.
    pub fn replace_workflow_main_intent(
        &self,
        expected: &WorkflowMainIntent,
        next: &WorkflowMainIntent,
        now: u64,
    ) -> Result<(), RepositoryError> {
        if expected.task_id != next.task_id {
            return Err(RepositoryError::Invalid(
                "主任务意图不能跨任务替换".into(),
            ));
        }
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let existing: Option<WorkflowMainIntent> = tx
            .query_row(
                "SELECT task_id, kind, project_id, owner_id, min_generation,
                        generation, request_id, sequence, dispatch_json
                 FROM workflow_main_intents WHERE task_id = ?1",
                params![expected.task_id],
                |row| {
                    Ok(WorkflowMainIntent {
                        task_id: row.get(0)?,
                        kind: row.get(1)?,
                        project_id: row.get(2)?,
                        owner_id: row.get(3)?,
                        min_generation: row.get(4)?,
                        generation: row.get(5)?,
                        request_id: row.get(6)?,
                        sequence: row.get(7)?,
                        dispatch_json: row.get(8)?,
                    })
                },
            )
            .optional()?;
        let Some(existing) = existing else {
            return Err(RepositoryError::Conflict(
                "主任务意图已不存在".into(),
            ));
        };
        if &existing == next {
            tx.commit()?;
            return Ok(());
        }
        if &existing != expected {
            return Err(RepositoryError::Conflict(
                "主任务意图已经变化".into(),
            ));
        }
        tx.execute(
            "UPDATE workflow_main_intents
             SET generation = ?2, dispatch_json = ?3, updated_at = ?4
             WHERE task_id = ?1",
            params![
                next.task_id,
                next.generation,
                next.dispatch_json,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn workflow_run_exists_for_issue(
        &self,
        issue_id: &str,
    ) -> Result<bool, RepositoryError> {
        validate_nonempty(issue_id, "issue_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE issue_id = ?1)",
                params![issue_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub fn workflow_run_exists(&self, run_id: &str) -> Result<bool, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE id = ?1)",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub fn remove_workflow_queue_projection_if_present(
        &self,
        task_id: &str,
        sequence: i64,
    ) -> Result<bool, RepositoryError> {
        validate_nonempty(task_id, "task_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "DELETE FROM workflow_queue WHERE task_id = ?1 AND sequence = ?2",
            params![task_id, sequence],
        )?;
        if changed > 0 {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }
}

fn has_occupied_workflow(connection: &Connection) -> Result<bool, RepositoryError> {
    Ok(occupied_runs(connection)? > 0)
}

fn workflow_task_occupied(
    connection: &Connection,
    task_id: &str,
) -> Result<bool, RepositoryError> {
    let has_groups: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_parallel_groups')",
        [],
        |row| row.get(0),
    )?;
    if has_groups {
        connection
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM workflow_parallel_groups
                    WHERE task_id = ?1 AND released_at IS NULL
                 ) OR EXISTS(
                    SELECT 1 FROM workflow_runs run
                    WHERE run.task_id = ?1
                      AND (
                        run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                        OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)
                      )
                      AND NOT EXISTS (
                        SELECT 1 FROM workflow_parallel_groups group_row
                        WHERE group_row.released_at IS NULL
                          AND run.id IN (group_row.first_run_id, group_row.second_run_id)
                      )
                 )",
                params![task_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    } else {
        connection
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM workflow_runs run
                    WHERE run.task_id = ?1
                      AND (
                        run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                        OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)
                      )
                 )",
                params![task_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }
}

/// Derive the global managed-workflow admission state from one read-only
/// connection so board entry points and final reservation checks agree.
pub(crate) fn workflow_admission(
    connection: &Connection,
) -> Result<crate::repository::WorkflowAdmissionView, RepositoryError> {
    let occupied = occupied_workflows(connection)?;
    let has_queue: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_queue')",
        [],
        |row| row.get(0),
    )?;
    if !has_queue {
        return Err(RepositoryError::Invalid("工作流队列无法核实".into()));
    }
    let queue_pending: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_queue WHERE cancelled = 0)",
        [],
        |row| row.get(0),
    )?;
    Ok(crate::repository::WorkflowAdmissionView {
        managed_occupied: occupied.managed > 0,
        parallel_occupied: occupied.parallel > 0,
        queue_pending,
    })
}

fn update_dispatched_task(
    tx: &Transaction<'_>,
    task_id: &str,
    status: WorkflowRunStatus,
    now: u64,
) -> Result<(), RepositoryError> {
    let status = if status == WorkflowRunStatus::Running {
        "InProgress"
    } else {
        "Blocked"
    };
    tx.execute(
        "UPDATE tasks SET status = ?2, human_approved = 0, updated_at = ?3 WHERE id = ?1",
        params![task_id, status, now],
    )?;
    Ok(())
}

fn ensure_no_open_parallel_group(
    connection: &Connection,
    task_id: &str,
) -> Result<(), RepositoryError> {
    let busy: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_parallel_groups WHERE task_id = ?1 AND released_at IS NULL)",
        [task_id],
        |row| row.get(0),
    )?;
    if busy {
        return Err(RepositoryError::Conflict("任务已有未释放的并行组".into()));
    }
    Ok(())
}

fn ensure_capacity(connection: &Connection, max_workers: usize) -> Result<(), RepositoryError> {
    if occupied_runs(connection)? >= max_workers {
        return Err(RepositoryError::Limit(
            "受管主任务已达到全局占用上限".into(),
        ));
    }
    Ok(())
}

struct OccupiedWorkflows {
    managed: usize,
    parallel: usize,
}

fn occupied_workflows(connection: &Connection) -> Result<OccupiedWorkflows, RepositoryError> {
    // Legacy admission opens the database read-only, sometimes before migration.
    let has_groups: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_parallel_groups')",
        [],
        |row| row.get(0),
    )?;
    let managed: i64 = if has_groups {
        connection.query_row(
            "SELECT COUNT(*) FROM workflow_runs run
            WHERE (run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id))
            AND NOT EXISTS (SELECT 1 FROM workflow_parallel_groups group_row
                WHERE group_row.released_at IS NULL
                    AND run.id IN (group_row.first_run_id, group_row.second_run_id))",
            [],
            |row| row.get(0),
        )?
    } else {
        connection.query_row(
            "SELECT COUNT(*) FROM workflow_runs run
             WHERE run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
             OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)",
            [],
            |row| row.get(0),
        )?
    };
    let parallel: i64 = if has_groups {
        connection.query_row(
            "SELECT COUNT(*) FROM workflow_parallel_groups WHERE released_at IS NULL",
            [],
            |row| row.get(0),
        )?
    } else {
        0
    };
    Ok(OccupiedWorkflows {
        managed: usize::try_from(managed).unwrap_or(usize::MAX),
        parallel: usize::try_from(parallel).unwrap_or(usize::MAX),
    })
}

fn occupied_runs(connection: &Connection) -> Result<usize, RepositoryError> {
    let occupied = occupied_workflows(connection)?;
    Ok(occupied.managed.saturating_add(occupied.parallel))
}

fn read_workflow_queue(
    connection: &Connection,
) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
    let mut statement = connection
        .prepare(
            "SELECT sequence, dispatch_json FROM workflow_queue
             WHERE cancelled = 0 ORDER BY sequence",
        )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let mut queue = Vec::new();
    for row in rows {
        let (sequence, dispatch_json) = row?;
        queue.push(crate::automation::QueuedWorkflow {
            sequence,
            position: queue.len() as u32 + 1,
            dispatch: serde_json::from_str(&dispatch_json)?,
        });
    }
    Ok(queue)
}

fn normalized_queued_dispatch(request: &WorkflowDispatch) -> WorkflowDispatch {
    let mut stable = request.clone();
    stable.run_id.clear();
    stable.daemon_instance_id.clear();
    stable.now = 0;
    stable.child_pid = None;
    stable.child_start_ts = None;
    stable
}

fn validate_dispatch_options(request: &WorkflowDispatch) -> Result<(), RepositoryError> {
    if !(1..=12).contains(&request.budgets.max_loops)
        || request.budgets.max_turns == 0
        || request.budgets.max_turns > MAX_TURNS_HARD_LIMIT
        || request.budgets.max_wall_secs == 0
        || request.budgets.max_wall_secs > MAX_WALL_SECS_HARD_LIMIT
    {
        return Err(RepositoryError::Invalid(format!(
            "max_loops 必须在 1 到 12 之间，max_turns 必须在 1 到 {MAX_TURNS_HARD_LIMIT} 之间，max_wall_secs 必须在 1 到 {MAX_WALL_SECS_HARD_LIMIT} 之间"
        )));
    }
    if request.verification_argv.len() > 32
        || request
            .verification_argv
            .iter()
            .any(|arg| arg.len() > 2048 || arg.contains('\0'))
        || request
            .verification_argv
            .first()
            .is_some_and(|arg| arg.trim().is_empty())
    {
        return Err(RepositoryError::Invalid("验收命令参数无效".into()));
    }
    let initial_instruction = request
        .initial_instruction
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if initial_instruction.is_some_and(|text| text.chars().count() > MAX_INITIAL_INSTRUCTION_CHARS)
    {
        return Err(RepositoryError::Invalid(format!(
            "initial_instruction 不能超过 {MAX_INITIAL_INSTRUCTION_CHARS} 个字符"
        )));
    }
    Ok(())
}
