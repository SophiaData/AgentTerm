//! Idempotent run interjections and next-turn delivery.

use super::bot_comms::{insert_bot_comm, read_comm};
use super::leases::{read_lease, replace_lease, validate_lease};
use super::{
    bump_revision, current_millis, read_run, stable_hash, update_run, validate_nonempty,
    write_transaction,
};
use crate::automation::{
    BotComm, BotCommDeliveryStatus, BotCommEdgeType, InterjectionMode, LeaseOwnerRole,
    WorkflowInterjectRequest, WorkflowInterjectResult, WorkflowInterjection, WorkflowRunStatus,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

impl SqliteBoardRepository {
    pub fn interject_workflow(
        &self,
        request: &WorkflowInterjectRequest,
    ) -> Result<WorkflowInterjectResult, RepositoryError> {
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.instruction, "instruction")?;
        validate_nonempty(&request.idempotency_key, "idempotency_key")?;
        if request.instruction.len() > 16 * 1024 {
            return Err(RepositoryError::Limit("人工插话超过 16 KiB".into()));
        }
        let now = if request.now == 0 {
            current_millis()
        } else {
            request.now
        };
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        if let Some(existing) = read_interjection_by_key(&tx, &request.idempotency_key)? {
            if existing.run_id != request.run_id
                || existing.instruction != request.instruction
                || existing.mode != request.mode
            {
                return Err(RepositoryError::Conflict("插话幂等键已用于其他指令".into()));
            }
            let run = read_run(&tx, &existing.run_id)?
                .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
            let lease_epoch = existing.lease_epoch;
            let comm = tx
                .query_row(
                    "SELECT comm_id, run_id, issue_id, from_actor, to_actor, edge_type,
                            loop_index, delivery_status, idempotency_key, payload_json,
                            created_at, delivered_at
                     FROM bot_comms WHERE idempotency_key = ?1",
                    params![format!("interjection:{}", existing.idempotency_key)],
                    read_comm,
                )
                .optional()?
                .ok_or_else(|| RepositoryError::NotFound("人工插话审计记录不存在".into()))?;
            return Ok(WorkflowInterjectResult {
                interjection: existing,
                run,
                lease_epoch,
                comm,
                created: false,
                worker_pid: None,
            });
        }
        let mut run = read_run(&tx, &request.run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        if run.status != WorkflowRunStatus::Running {
            return Err(RepositoryError::Invalid(
                "只有运行中的工作流可以接收人工插话".into(),
            ));
        }
        let worktree_id = run
            .worktree_id
            .clone()
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        let lease_epoch = if request.lease_epoch == 0 {
            read_lease(&tx, &worktree_id)?
                .ok_or(RepositoryError::StaleLease)?
                .lease_epoch
        } else {
            request.lease_epoch
        };
        let mut lease = validate_lease(&tx, &worktree_id, &run.id, lease_epoch, now, None)?;
        let worker_pid = lease.child_pid;
        if request.mode == InterjectionMode::InterruptAndSteer {
            lease.lease_epoch = lease.lease_epoch.saturating_add(1);
            lease.owner_role = LeaseOwnerRole::Coder;
            lease.child_pid = None;
            lease.child_start_ts = None;
            lease.heartbeat_at = now;
            lease.expires_at = now.saturating_add(30_000);
            replace_lease(&tx, &lease)?;
            run.updated_at = now;
            update_run(&tx, &run)?;
        }
        let interjection = WorkflowInterjection {
            interjection_id: format!(
                "interject-{:016x}",
                stable_hash(&format!("{}:{}", run.id, request.idempotency_key))
            ),
            run_id: run.id.clone(),
            instruction: request.instruction.clone(),
            mode: request.mode,
            status: if request.mode == InterjectionMode::InterruptAndSteer {
                "APPLIED".into()
            } else {
                "QUEUED".into()
            },
            idempotency_key: request.idempotency_key.clone(),
            lease_epoch: lease.lease_epoch,
            loop_index: run.current_loop,
            created_at: now,
            applied_at: (request.mode == InterjectionMode::InterruptAndSteer).then_some(now),
        };
        insert_interjection(&tx, &interjection)?;
        let comm = insert_bot_comm(
            &tx,
            BotComm {
                comm_id: String::new(),
                run_id: run.id.clone(),
                issue_id: run.issue_id.clone(),
                from_actor: "HUMAN".into(),
                to_actor: "CODER".into(),
                edge_type: BotCommEdgeType::Interjection,
                loop_index: run.current_loop,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("interjection:{}", request.idempotency_key),
                payload_json: serde_json::json!({
                    "kind": "interjection",
                    "mode": request.mode.as_str(),
                    "instruction": request.instruction,
                    "interjectionId": interjection.interjection_id
                })
                .to_string(),
                created_at: now,
                delivered_at: Some(now),
            },
        )?
        .0;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(WorkflowInterjectResult {
            interjection,
            run,
            lease_epoch: lease.lease_epoch,
            comm,
            created: true,
            worker_pid,
        })
    }

    pub fn take_next_interjection(
        &self,
        run_id: &str,
    ) -> Result<Option<WorkflowInterjection>, RepositoryError> {
        let now = current_millis();
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let next = tx
            .query_row(
                "SELECT interjection_id, run_id, instruction, mode, status, idempotency_key,
                        lease_epoch, loop_index, created_at, applied_at
                 FROM workflow_interjections
                 WHERE run_id = ?1 AND status = 'QUEUED' AND mode = 'QUEUE_NEXT_TURN'
                 ORDER BY created_at ASC, interjection_id ASC LIMIT 1",
                params![run_id],
                read_interjection,
            )
            .optional()?;
        let Some(mut interjection) = next else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE workflow_interjections
             SET status = 'APPLIED', applied_at = ?1
             WHERE interjection_id = ?2 AND status = 'QUEUED'",
            params![now, interjection.interjection_id],
        )?;
        interjection.status = "APPLIED".into();
        interjection.applied_at = Some(now);
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(Some(interjection))
    }
}

pub(super) fn read_interjection(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowInterjection> {
    Ok(WorkflowInterjection {
        interjection_id: row.get(0)?,
        run_id: row.get(1)?,
        instruction: row.get(2)?,
        mode: InterjectionMode::parse(&row.get::<_, String>(3)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        status: row.get(4)?,
        idempotency_key: row.get(5)?,
        lease_epoch: row.get(6)?,
        loop_index: row.get(7)?,
        created_at: row.get(8)?,
        applied_at: row.get(9)?,
    })
}

pub(super) fn read_interjection_by_key(
    connection: &Connection,
    key: &str,
) -> Result<Option<WorkflowInterjection>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT interjection_id, run_id, instruction, mode, status, idempotency_key,
                    lease_epoch, loop_index, created_at, applied_at
             FROM workflow_interjections WHERE idempotency_key = ?1",
            params![key],
            read_interjection,
        )
        .optional()?)
}

pub(super) fn insert_interjection(
    tx: &Transaction<'_>,
    interjection: &WorkflowInterjection,
) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO workflow_interjections
            (interjection_id, run_id, instruction, mode, status, idempotency_key,
             lease_epoch, loop_index, created_at, applied_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            interjection.interjection_id,
            interjection.run_id,
            interjection.instruction,
            interjection.mode.as_str(),
            interjection.status,
            interjection.idempotency_key,
            interjection.lease_epoch,
            interjection.loop_index,
            interjection.created_at,
            interjection.applied_at,
        ],
    )?;
    Ok(())
}
