//! Inbox snapshot, action approval requests and decisions.

use super::bot_comms::{insert_bot_comm, read_comm, system_comm};
use super::leases::{replace_lease, validate_lease};
use super::{
    bump_revision, current_millis, read_run, read_run_row, stable_hash, update_run,
    validate_nonempty, write_transaction,
};
use crate::automation::{
    ApprovalAction, ApprovalActionRequest, ApprovalDecisionRequest, ApprovalDecisionResult,
    ApprovalRequestResult, ApprovalStatus, InboxItem, InboxItemKind, InboxSnapshot, LeaseOwnerRole,
    WorkflowRunStatus, high_risk_action_type,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::HashSet;

impl SqliteBoardRepository {
    pub fn inbox_snapshot(&self) -> Result<InboxSnapshot, RepositoryError> {
        let connection = self.connection_guard()?;
        let approvals = {
            let mut statement = connection.prepare(
                "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                        status, lease_epoch, idempotency_key, decision_idempotency_key,
                        requested_at, decided_at, decided_by
                 FROM workflow_approvals
                 ORDER BY requested_at DESC, approval_id DESC",
            )?;
            statement
                .query_map([], read_approval_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let runs = {
            let mut statement = connection.prepare(
                "SELECT id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                        current_turns, max_turns, max_wall_secs, started_at, updated_at,
                        last_diff_sha, pause_reason, consecutive_nonzero_exits, noop_diff_count,
                        decision_repair_attempts
                 FROM workflow_runs
                 WHERE status IN ('WAITING_APPROVAL', 'INTERRUPTED', 'PAUSED')
                 ORDER BY updated_at DESC, id DESC",
            )?;
            statement
                .query_map([], read_run_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let pending_run_ids = approvals
            .iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .map(|approval| approval.run_id.as_str())
            .collect::<HashSet<_>>();
        let mut items = Vec::new();
        for run in &runs {
            let reason = run.pause_reason.as_deref();
            let (kind, title, detail) = match run.status {
                WorkflowRunStatus::WaitingApproval if pending_run_ids.contains(run.id.as_str()) => {
                    continue;
                }
                WorkflowRunStatus::WaitingApproval
                    if reason == Some("REVIEW_APPROVED_AWAITING_HUMAN") =>
                {
                    (
                        InboxItemKind::WaitingApproval,
                        "评审通过，待人工交付",
                        format!("Run {} 已完成独立评审，请在任务看板核对并放行", run.id),
                    )
                }
                WorkflowRunStatus::WaitingApproval => (
                    InboxItemKind::WaitingApproval,
                    "工作流等待人工审批",
                    format!("Run {} 正在等待人工决策", run.id),
                ),
                WorkflowRunStatus::Interrupted => (
                    InboxItemKind::Interrupted,
                    "工作流已中断",
                    format!("Run {} 需要人工确认是否恢复", run.id),
                ),
                WorkflowRunStatus::Paused
                    if matches!(
                        reason,
                        Some("MAX_LOOPS")
                            | Some("NOOP_DIFF")
                            | Some("MAX_WALL_SECS")
                            | Some("POLICY_BLOCKED")
                    ) =>
                {
                    (
                        InboxItemKind::CircuitPaused,
                        "工作流熔断暂停",
                        reason.unwrap_or("预算或策略触发熔断").to_owned(),
                    )
                }
                _ => continue,
            };
            items.push(InboxItem {
                id: format!("run:{}", run.id),
                kind,
                title: title.into(),
                detail,
                run_id: Some(run.id.clone()),
                task_id: Some(run.task_id.clone()),
                worktree_id: run.worktree_id.clone(),
                approval_id: None,
                reason: run.pause_reason.clone(),
                created_at: run.updated_at,
            });
        }
        for approval in approvals
            .iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
        {
            items.push(InboxItem {
                id: format!("approval:{}", approval.approval_id),
                kind: InboxItemKind::PendingHighRiskAction,
                title: format!("审批高危动作 · {}", approval.action_type),
                detail: approval.command.clone(),
                run_id: Some(approval.run_id.clone()),
                task_id: None,
                worktree_id: Some(approval.worktree_id.clone()),
                approval_id: Some(approval.approval_id.clone()),
                reason: Some("HIGH_RISK_ACTION".into()),
                created_at: approval.requested_at,
            });
        }
        let approvals = approvals
            .into_iter()
            .filter(|approval| approval.status == ApprovalStatus::Pending)
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let revision = connection
            .query_row(
                "SELECT value FROM repository_meta WHERE key = 'board_revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64;
        Ok(InboxSnapshot {
            revision,
            items,
            approvals,
            runs,
        })
    }

    pub fn request_action_approval(
        &self,
        request: &ApprovalActionRequest,
    ) -> Result<ApprovalRequestResult, RepositoryError> {
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.action_type, "action_type")?;
        validate_nonempty(&request.command, "command")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        let expected = high_risk_action_type(&request.command).ok_or_else(|| {
            RepositoryError::Invalid("该命令不需要人工审批，或尚未纳入受控动作范围".into())
        })?;
        if expected != request.action_type {
            return Err(RepositoryError::Invalid("高危动作类型与命令不匹配".into()));
        }
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_approval_by_key(&tx, &request.idempotency_key)? {
            if existing.run_id != request.run_id
                || existing.action_type != request.action_type
                || existing.command != request.command
            {
                return Err(RepositoryError::Conflict("审批幂等键已用于其他动作".into()));
            }
            let run = read_run(&tx, &existing.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("approval:{}", existing.idempotency_key)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("审批审计记录不存在".into()))?;
            return Ok(ApprovalRequestResult {
                lease_epoch: existing.lease_epoch,
                approval: existing,
                run,
                comm,
                created: false,
            });
        }
        let mut run = read_run(&tx, &request.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if run.status != WorkflowRunStatus::Running {
            return Err(RepositoryError::Invalid(
                "只有运行中的工作流可以请求高危动作审批".into(),
            ));
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let mut lease = validate_lease(&tx, &worktree_id, &run.id, request.lease_epoch, now, None)?;
        run.status = WorkflowRunStatus::WaitingApproval;
        run.pause_reason = Some("PENDING_APPROVAL".into());
        run.updated_at = now;
        update_run(&tx, &run)?;
        lease.lease_epoch = lease.lease_epoch.saturating_add(1);
        lease.owner_role = LeaseOwnerRole::Human;
        lease.child_pid = None;
        lease.child_start_ts = None;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        let approval = ApprovalAction {
            approval_id: format!(
                "approval-{:016x}",
                stable_hash(&format!("{}:{}", run.id, request.idempotency_key))
            ),
            run_id: run.id.clone(),
            issue_id: run.issue_id.clone(),
            worktree_id,
            action_type: request.action_type.clone(),
            command: request.command.clone(),
            status: ApprovalStatus::Pending,
            lease_epoch: lease.lease_epoch,
            idempotency_key: request.idempotency_key.clone(),
            decision_idempotency_key: None,
            requested_at: now,
            decided_at: None,
            decided_by: None,
        };
        insert_approval(&tx, &approval)?;
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("approval:{}", approval.idempotency_key),
                serde_json::json!({
                    "kind": "approval_requested",
                    "approvalId": approval.approval_id,
                    "actionType": approval.action_type,
                    "command": approval.command
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ApprovalRequestResult {
            lease_epoch: approval.lease_epoch,
            approval,
            run,
            comm,
            created: true,
        })
    }

    pub fn decide_action_approval(
        &self,
        request: &ApprovalDecisionRequest,
    ) -> Result<ApprovalDecisionResult, RepositoryError> {
        validate_nonempty(&request.approval_id, "approval_id")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut approval = read_approval(&tx, &request.approval_id)?
            .ok_or_else(|| RepositoryError::NotFound("审批事项不存在".into()))?;
        if let Some(existing_key) = approval.decision_idempotency_key.as_deref() {
            if existing_key != request.idempotency_key {
                return Err(RepositoryError::Conflict("审批已被其他决定处理".into()));
            }
            if (approval.status == ApprovalStatus::Approved) != request.approve {
                return Err(RepositoryError::Conflict(
                    "审批幂等键与既有裁决不一致".into(),
                ));
            }
            let run = read_run(&tx, &approval.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("approval:decided:{}", approval.approval_id)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("审批审计记录不存在".into()))?;
            let lease_epoch = if approval.status == ApprovalStatus::Approved {
                approval.lease_epoch.saturating_add(1)
            } else {
                approval.lease_epoch
            };
            return Ok(ApprovalDecisionResult {
                approval,
                run,
                lease_epoch,
                duplicate: true,
                comm,
            });
        }
        if approval.status != ApprovalStatus::Pending {
            return Err(RepositoryError::Conflict("审批事项已处理".into()));
        }
        let mut run = read_run(&tx, &approval.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let lease = validate_lease(
            &tx,
            &approval.worktree_id,
            &approval.run_id,
            request.lease_epoch,
            now,
            Some(LeaseOwnerRole::Human),
        )?;
        if lease.lease_epoch != approval.lease_epoch {
            return Err(RepositoryError::StaleLease);
        }
        let decided_by = if request.decided_by.trim().is_empty() {
            "HUMAN"
        } else {
            request.decided_by.trim()
        };
        approval.status = if request.approve {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        approval.decision_idempotency_key = Some(request.idempotency_key.clone());
        approval.decided_at = Some(now);
        approval.decided_by = Some(decided_by.to_owned());
        update_approval(&tx, &approval)?;
        let mut lease = lease;
        if request.approve {
            run.status = WorkflowRunStatus::Running;
            run.pause_reason = None;
            run.updated_at = now;
            update_run(&tx, &run)?;
            lease.lease_epoch = lease.lease_epoch.saturating_add(1);
            lease.owner_role = LeaseOwnerRole::Coder;
            lease.heartbeat_at = now;
            lease.expires_at = now.saturating_add(30_000);
            replace_lease(&tx, &lease)?;
        } else {
            run.status = WorkflowRunStatus::Interrupted;
            run.pause_reason = Some("APPROVAL_REJECTED".into());
            run.updated_at = now;
            update_run(&tx, &run)?;
        }
        let result_lease_epoch = if request.approve {
            lease.lease_epoch
        } else {
            approval.lease_epoch
        };
        let comm = insert_bot_comm(
            &tx,
            system_comm(
                &run,
                "HUMAN",
                &format!("approval:decided:{}", approval.approval_id),
                serde_json::json!({
                    "kind": if request.approve { "approval_approved" } else { "approval_rejected" },
                    "approvalId": approval.approval_id,
                    "actionType": approval.action_type,
                    "decidedBy": decided_by,
                    "leaseEpoch": lease.lease_epoch
                }),
                now,
            ),
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(ApprovalDecisionResult {
            approval,
            run,
            lease_epoch: result_lease_epoch,
            duplicate: false,
            comm,
        })
    }
}

pub(super) fn read_approval_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalAction> {
    Ok(ApprovalAction {
        approval_id: row.get(0)?,
        run_id: row.get(1)?,
        issue_id: row.get(2)?,
        worktree_id: row.get(3)?,
        action_type: row.get(4)?,
        command: row.get(5)?,
        status: match row.get::<_, String>(6)?.as_str() {
            "PENDING" => ApprovalStatus::Pending,
            "APPROVED" => ApprovalStatus::Approved,
            "REJECTED" => ApprovalStatus::Rejected,
            _ => return Err(rusqlite::Error::InvalidQuery),
        },
        lease_epoch: row.get(7)?,
        idempotency_key: row.get(8)?,
        decision_idempotency_key: row.get(9)?,
        requested_at: row.get(10)?,
        decided_at: row.get(11)?,
        decided_by: row.get(12)?,
    })
}

pub(super) fn read_approval_by_key(
    connection: &Connection,
    key: &str,
) -> Result<Option<ApprovalAction>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                    status, lease_epoch, idempotency_key, decision_idempotency_key,
                    requested_at, decided_at, decided_by
             FROM workflow_approvals WHERE idempotency_key = ?1",
            params![key],
            read_approval_row,
        )
        .optional()?)
}

pub(super) fn read_approval(
    connection: &Connection,
    approval_id: &str,
) -> Result<Option<ApprovalAction>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT approval_id, run_id, issue_id, worktree_id, action_type, command,
                    status, lease_epoch, idempotency_key, decision_idempotency_key,
                    requested_at, decided_at, decided_by
             FROM workflow_approvals WHERE approval_id = ?1",
            params![approval_id],
            read_approval_row,
        )
        .optional()?)
}

pub(super) fn insert_approval(
    tx: &Transaction<'_>,
    approval: &ApprovalAction,
) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO workflow_approvals
            (approval_id, run_id, issue_id, worktree_id, action_type, command, status,
             lease_epoch, idempotency_key, decision_idempotency_key, requested_at,
             decided_at, decided_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            approval.approval_id,
            approval.run_id,
            approval.issue_id,
            approval.worktree_id,
            approval.action_type,
            approval.command,
            approval.status.as_str(),
            approval.lease_epoch,
            approval.idempotency_key,
            approval.decision_idempotency_key,
            approval.requested_at,
            approval.decided_at,
            approval.decided_by,
        ],
    )?;
    Ok(())
}

pub(super) fn update_approval(
    tx: &Transaction<'_>,
    approval: &ApprovalAction,
) -> Result<(), RepositoryError> {
    tx.execute(
        "UPDATE workflow_approvals
         SET status = ?2, decision_idempotency_key = ?3, decided_at = ?4, decided_by = ?5
         WHERE approval_id = ?1",
        params![
            approval.approval_id,
            approval.status.as_str(),
            approval.decision_idempotency_key,
            approval.decided_at,
            approval.decided_by,
        ],
    )?;
    Ok(())
}
