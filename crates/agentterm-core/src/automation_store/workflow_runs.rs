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
    MAX_TURNS_HARD_LIMIT, MAX_WALL_SECS_HARD_LIMIT, WorkflowDispatch, WorkflowDispatchResult,
    WorkflowRunStatus, WorkflowTransitionResult, WorktreeLeaseRequest,
};
use crate::repository::{
    RepositoryError, SqliteBoardRepository, ensure_dependencies_done,
    ensure_not_required_by_active_tasks,
};
use rusqlite::{Connection, OptionalExtension, params};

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
        self.dispatch_admitted(request, max_workers, None)
    }

    pub fn promote_workflow(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
        sequence: i64,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        self.dispatch_admitted(request, max_workers, Some(sequence))
    }

    fn dispatch_admitted(
        &self,
        request: &WorkflowDispatch,
        max_workers: usize,
        queue_sequence: Option<i64>,
    ) -> Result<WorkflowDispatchResult, RepositoryError> {
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.task_id, "task_id")?;
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        validate_dispatch_options(request)?;
        let verification_json = serde_json::to_string(&request.verification_argv)?;
        let initial_instruction = request
            .initial_instruction
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_active_run_for_issue(&tx, &request.issue_id)? {
            if queue_sequence.is_some() {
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
        let queued: Option<(i64, String, String)> = tx
            .query_row(
                "SELECT sequence, task_id, dispatch_json FROM workflow_queue ORDER BY sequence LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some(expected_sequence) = queue_sequence {
            let (sequence, task_id, json) =
                queued.ok_or_else(|| RepositoryError::Conflict("工作流队首已变化".into()))?;
            let mut stored: WorkflowDispatch = serde_json::from_str(&json)?;
            if stored.worktree_id.is_empty() {
                stored.worktree_id = request.worktree_id.clone();
            }
            if sequence != expected_sequence
                || task_id != request.task_id
                || stored != normalized_queued_dispatch(request)
            {
                return Err(RepositoryError::Conflict(
                    "工作流队首或绑定参数已变化".into(),
                ));
            }
        } else if queued.is_some() {
            return Err(RepositoryError::Conflict(
                "已有排队工作流，请先派发队首".into(),
            ));
        }
        // Keep the main-task slot through approval and unresolved termination.
        // Even an expired retained lease can still represent a live process.
        let occupied = occupied_runs(&tx)?;
        if occupied >= max_workers {
            return Err(RepositoryError::Limit(
                "受管主任务已达到全局占用上限".into(),
            ));
        }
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
        ensure_dependencies_done(&tx, &request.task_id)?;
        ensure_not_required_by_active_tasks(&tx, &request.task_id)?;
        let run_id = if request.run_id.trim().is_empty() {
            format!(
                "run-{:016x}-{:x}",
                stable_hash(&request.issue_id),
                request.now
            )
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
                params![run_id, verification_json],
            )?;
        }
        let lease = upsert_lease(
            &tx,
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
            &tx,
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
        let mut run = read_run(&tx, &run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if comm.delivery_status == BotCommDeliveryStatus::BlockedPolicy {
            run.status = WorkflowRunStatus::Paused;
            run.pause_reason = Some("POLICY_BLOCKED".into());
            run.updated_at = request.now;
            update_run(&tx, &run)?;
            tx.execute(
                "DELETE FROM worktree_leases
                 WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
                params![request.worktree_id, run.id, lease.lease_epoch],
            )?;
        }
        tx.execute(
            "UPDATE tasks SET status = ?2, human_approved = 0, updated_at = ?3 WHERE id = ?1",
            params![
                run.task_id,
                if run.status == WorkflowRunStatus::Running {
                    "InProgress"
                } else {
                    "Blocked"
                },
                request.now
            ],
        )?;
        if let Some(sequence) = queue_sequence {
            tx.execute(
                "DELETE FROM workflow_queue WHERE sequence = ?1",
                params![sequence],
            )?;
        }
        bump_revision(&tx)?;
        tx.commit()?;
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
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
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
        let existing: Option<String> = tx
            .query_row(
                "SELECT dispatch_json FROM workflow_queue WHERE task_id = ?1 OR issue_id = ?2",
                params![request.task_id, request.issue_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(existing) = existing {
            if existing != json {
                return Err(RepositoryError::Conflict(
                    "排队任务的派发参数已经绑定".into(),
                ));
            }
        } else {
            ensure_dependencies_done(&tx, &request.task_id)?;
            ensure_not_required_by_active_tasks(&tx, &request.task_id)?;
            let count: i64 =
                tx.query_row("SELECT COUNT(*) FROM workflow_queue", [], |row| row.get(0))?;
            if count >= 64 {
                return Err(RepositoryError::Limit("工作流队列已满".into()));
            }
            tx.execute(
                "INSERT INTO workflow_queue(task_id, issue_id, dispatch_json) VALUES (?1, ?2, ?3)",
                params![request.task_id, request.issue_id, json],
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

    pub fn pause_workflow(
        &self,
        run_id: &str,
        lease_epoch: u64,
        reason: &str,
        now: u64,
    ) -> Result<WorkflowTransitionResult, RepositoryError> {
        self.pause_workflow_transition(run_id, lease_epoch, reason, now, false)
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
        Ok(occupied_runs(&connection)? > 0)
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
}

fn occupied_runs(connection: &Connection) -> Result<usize, RepositoryError> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM workflow_runs run
         WHERE run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
         OR EXISTS (SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id)",
        [],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}

fn read_workflow_queue(
    connection: &Connection,
) -> Result<Vec<crate::automation::QueuedWorkflow>, RepositoryError> {
    let mut statement = connection
        .prepare("SELECT sequence, dispatch_json FROM workflow_queue ORDER BY sequence")?;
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
