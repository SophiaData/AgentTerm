//! Worktree lease lifecycle, renewal and orphan recovery.

use super::bot_comms::{insert_bot_comm, system_comm};
use super::{
    bump_revision, ensure_run_running, read_run, update_run, validate_nonempty, write_transaction,
};
use crate::automation::{
    BotComm, LeaseOwnerRole, WorkflowRunStatus, WorktreeLease, WorktreeLeaseRequest,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::fs;
use std::path::{Path, PathBuf};

impl SqliteBoardRepository {
    pub fn acquire_worktree_lease(
        &self,
        request: &WorktreeLeaseRequest,
    ) -> Result<WorktreeLease, RepositoryError> {
        validate_nonempty(&request.worktree_id, "worktree_id")?;
        validate_nonempty(&request.issue_id, "issue_id")?;
        validate_nonempty(&request.run_id, "run_id")?;
        validate_nonempty(&request.daemon_instance_id, "daemon_instance_id")?;
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let lease = upsert_lease(&tx, request)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    pub fn heartbeat_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
        ttl_secs: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        let expires_at = now.saturating_add(ttl_secs.saturating_mul(1000));
        tx.execute(
            "UPDATE worktree_leases SET heartbeat_at = ?1, expires_at = ?2
             WHERE worktree_id = ?3 AND run_id = ?4 AND lease_epoch = ?5",
            params![now, expires_at, worktree_id, run_id, lease_epoch],
        )?;
        let mut updated = lease;
        updated.heartbeat_at = now;
        updated.expires_at = expires_at;
        tx.commit()?;
        Ok(updated)
    }

    pub fn assert_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let connection = self.connection_guard()?;
        validate_lease(&connection, worktree_id, run_id, lease_epoch, now, None)
    }

    /// Read-only lease precondition keyed by run id. Operator paths that may
    /// terminate Workers must check this before touching any process, because
    /// Worker termination matches by run id and would otherwise kill Workers
    /// belonging to a newer lease epoch. Lookup order mirrors
    /// `pause_workflow`: a missing run is NotFound, a missing, mismatched or
    /// expired lease is StaleLease.
    pub fn assert_run_worktree_lease(
        &self,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        let connection = self.connection_guard()?;
        let run = read_run(&connection, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        validate_lease(&connection, &worktree_id, run_id, lease_epoch, now, None)
    }

    /// Same lookup as `assert_run_worktree_lease`, but the lease may already be
    /// expired. Used only by the operator `workflow.pause` retry path: a
    /// mismatched epoch, a lease now owned by another run, or a missing row is
    /// still `StaleLease` (`ERR_STALE_LEASE`).
    pub fn assert_run_worktree_lease_allow_expired(
        &self,
        run_id: &str,
        lease_epoch: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        validate_nonempty(run_id, "run_id")?;
        let connection = self.connection_guard()?;
        let run = read_run(&connection, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        let worktree_id = run
            .worktree_id
            .ok_or_else(|| RepositoryError::Invalid("工作流运行缺少 Worktree".into()))?;
        read_lease_for_run_epoch(&connection, &worktree_id, run_id, lease_epoch)
    }

    /// Read-only precondition for the drive loop: the lease epoch must still be
    /// valid AND the run must still be Running. A run paused while keeping its
    /// lease (WORKER_TERMINATION_FAILED) still owns the same epoch, so a lease
    /// check alone would let the old loop respawn a Coder or release the lease.
    pub fn assert_running_run_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let connection = self.connection_guard()?;
        let lease = validate_lease(&connection, worktree_id, run_id, lease_epoch, now, None)?;
        let run = read_run(&connection, run_id)?
            .ok_or_else(|| RepositoryError::NotFound("工作流运行不存在".into()))?;
        ensure_run_running(&run, "推进该租约对应的工作流运行")?;
        Ok(lease)
    }

    pub fn release_worktree_lease(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<(), RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run_id, lease_epoch],
        )?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn release_worktree_lease_if_present(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
    ) -> Result<bool, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let changed = tx.execute(
            "DELETE FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run_id, lease_epoch],
        )?;
        if changed > 0 {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn attach_lease_child(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        child_pid: u32,
        child_start_ts: Option<u64>,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        lease.child_pid = Some(child_pid);
        lease.child_start_ts = child_start_ts;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    /// Releases the dead child reference on a still-valid lease so the
    /// lease heartbeat keeps renewing it while a rate-limit backoff runs.
    pub fn detach_lease_child(
        &self,
        worktree_id: &str,
        run_id: &str,
        lease_epoch: u64,
        now: u64,
    ) -> Result<WorktreeLease, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut lease = validate_lease(&tx, worktree_id, run_id, lease_epoch, now, None)?;
        lease.child_pid = None;
        lease.child_start_ts = None;
        lease.heartbeat_at = now;
        lease.expires_at = now.saturating_add(30_000);
        replace_lease(&tx, &lease)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(lease)
    }

    pub fn renew_daemon_leases(
        &self,
        daemon_instance_id: &str,
        now: u64,
        ttl_secs: u64,
    ) -> Result<usize, RepositoryError> {
        self.renew_daemon_leases_checked(daemon_instance_id, now, ttl_secs, |_, _| true)
    }

    pub fn renew_daemon_leases_checked(
        &self,
        daemon_instance_id: &str,
        now: u64,
        ttl_secs: u64,
        process_alive: impl Fn(u32, u64) -> bool,
    ) -> Result<usize, RepositoryError> {
        let mut connection = self.connection_guard()?;
        let expires_at = now.saturating_add(ttl_secs.saturating_mul(1000));
        let tx = write_transaction(&mut connection)?;
        let leases = {
            let mut statement = tx.prepare(
                "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                        daemon_instance_id, child_pid, child_start_ts, acquired_at,
                        heartbeat_at, expires_at
                 FROM worktree_leases
                 WHERE daemon_instance_id = ?1 AND expires_at > ?2",
            )?;
            statement
                .query_map(params![daemon_instance_id, now], read_lease_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut renewed = 0;
        for lease in leases {
            if lease
                .child_pid
                .is_some_and(|pid| !process_alive(pid, lease.child_start_ts.unwrap_or(0)))
            {
                continue;
            }
            renewed += tx.execute(
                "UPDATE worktree_leases
                 SET heartbeat_at = ?1, expires_at = ?2
                 WHERE worktree_id = ?3 AND run_id = ?4 AND lease_epoch = ?5",
                params![
                    now,
                    expires_at,
                    lease.worktree_id,
                    lease.run_id,
                    lease.lease_epoch
                ],
            )?;
        }
        tx.commit()?;
        Ok(renewed)
    }

    pub fn recover_orphan_leases(
        &self,
        daemon_instance_id: &str,
        now: u64,
        stop_child: impl Fn(u32, u64) -> bool,
    ) -> Result<Vec<BotComm>, RepositoryError> {
        let leases = {
            let connection = self.connection_guard()?;
            let mut statement = connection.prepare(
                "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                        daemon_instance_id, child_pid, child_start_ts, acquired_at,
                        heartbeat_at, expires_at
                 FROM worktree_leases",
            )?;
            statement
                .query_map([], read_lease_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let recoverable = leases
            .into_iter()
            .filter(|lease| {
                lease
                    .child_pid
                    .is_none_or(|pid| stop_child(pid, lease.child_start_ts.unwrap_or(0)))
            })
            .collect::<Vec<_>>();
        let mut connection = self.connection_guard()?;
        let tx = write_transaction(&mut connection)?;
        let mut comms = Vec::new();
        let mut changed = false;
        for lease in recoverable {
            let current = read_lease(&tx, &lease.worktree_id)?;
            if !current.is_some_and(|current| {
                current.run_id == lease.run_id
                    && current.lease_epoch == lease.lease_epoch
                    && current.owner_role == lease.owner_role
                    && current.daemon_instance_id == lease.daemon_instance_id
                    && current.child_pid == lease.child_pid
                    && current.child_start_ts == lease.child_start_ts
            }) {
                continue;
            }
            // A blocked review with an idle human owner is a durable operator
            // decision point. Rotate the epoch to fence requests from the old
            // daemon without restarting a worker or touching the Git index.
            let run = read_run(&tx, &lease.run_id)?;
            if let Some(waiting) = &run
                && waiting.status == WorkflowRunStatus::WaitingApproval
                && matches!(
                    waiting.pause_reason.as_deref(),
                    Some("BLOCKED_NEEDS_HUMAN" | "REVIEW_APPROVED_AWAITING_HUMAN")
                )
                && waiting.worktree_id.as_deref() == Some(lease.worktree_id.as_str())
                && lease.owner_role == LeaseOwnerRole::Human
                && lease.child_pid.is_none()
                && lease.child_start_ts.is_none()
            {
                if lease.daemon_instance_id != daemon_instance_id {
                    let mut recovered = lease;
                    recovered.daemon_instance_id = daemon_instance_id.to_owned();
                    recovered.lease_epoch = recovered.lease_epoch.saturating_add(1);
                    recovered.heartbeat_at = now;
                    recovered.expires_at = now.saturating_add(30_000);
                    replace_lease(&tx, &recovered)?;
                    changed = true;
                }
                continue;
            }
            let worktree_path = tx
                .query_row(
                    "SELECT path FROM worktrees WHERE id = ?1",
                    params![lease.worktree_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            if let Some(path) = worktree_path
                && let Err(error) = clear_git_index_lock(Path::new(&path))
            {
                eprintln!(
                    "AgentTerm stale git index lock cleanup failed: {:?}",
                    error.kind()
                );
            }
            let _ = interrupt_attempts_for_worktree(&tx, &lease.worktree_id, now)?;
            if let Some(mut run) = run
                && run.pause_reason.as_deref() != Some("REVIEW_APPROVED_AWAITING_HUMAN")
                && matches!(
                    run.status,
                    WorkflowRunStatus::Queued
                        | WorkflowRunStatus::Running
                        | WorkflowRunStatus::WaitingApproval
                )
            {
                run.status = WorkflowRunStatus::Interrupted;
                run.pause_reason = Some("ORPHAN_RECOVERED".into());
                run.updated_at = now;
                update_run(&tx, &run)?;
                let comm = insert_bot_comm(
                    &tx,
                    system_comm(
                        &run,
                        "HUMAN",
                        &format!(
                            "orphan-recovery:{}:{}:{}",
                            daemon_instance_id, lease.worktree_id, lease.lease_epoch
                        ),
                        serde_json::json!({
                            "kind": "orphan_lease_recovered",
                            "worktreeId": lease.worktree_id,
                            "leaseEpoch": lease.lease_epoch,
                            "autoRestarted": false
                        }),
                        now,
                    ),
                )?
                .0;
                comms.push(comm);
            }
            tx.execute(
                "DELETE FROM worktree_leases WHERE worktree_id = ?1 AND lease_epoch = ?2",
                params![lease.worktree_id, lease.lease_epoch],
            )?;
            changed = true;
        }
        // Older daemons retained the pending decision but dropped its idle
        // human lease. Only restore a verifiable decision with no other writer.
        let missing_reviews = {
            let mut statement = tx.prepare(
                "SELECT run.id, run.issue_id, wt.id, cp.checkpoint_id
                 FROM workflow_runs run
                 JOIN tasks t ON t.id = run.task_id AND t.human_approved = 0
                 JOIN worktrees wt ON wt.id = run.worktree_id AND wt.task_id = t.id AND wt.archived = 0
                 JOIN worktree_lease_epochs e ON e.worktree_id = wt.id AND e.last_epoch > 0
                 JOIN thread_checkpoints cp ON cp.run_id = run.id AND cp.loop_index = run.current_loop
                     AND cp.turn_index = run.current_turns
                 JOIN checkpoint_verifications v ON v.checkpoint_id = cp.checkpoint_id
                     AND v.checker_version = 'git-checkpoint-v1'
                 WHERE run.status = 'WAITING_APPROVAL' AND run.pause_reason = 'REVIEW_APPROVED_AWAITING_HUMAN'
                   AND (t.status = 'InReview' OR (t.status IN ('InProgress', 'Blocked') AND EXISTS (
                       SELECT 1 FROM workflow_parallel_groups g
                       WHERE g.task_id = t.id AND g.released_at IS NULL
                         AND run.id IN (g.first_run_id, g.second_run_id))))
                   AND wt.writer_lease_id IS NULL AND t.writer_lease_id IS NULL
                   AND NOT EXISTS (SELECT 1 FROM worktree_leases l WHERE l.run_id = run.id OR l.worktree_id = wt.id)
                   AND NOT EXISTS (SELECT 1 FROM attempts a WHERE a.worktree_id = wt.id AND a.status = 'Running')
                   AND NOT EXISTS (SELECT 1 FROM workflow_runs other WHERE other.id != run.id
                       AND other.worktree_id = wt.id AND other.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL'))",
            )?;
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (run_id, issue_id, worktree_id, checkpoint_id) in missing_reviews {
            match super::require_project_check(&tx, &run_id, &checkpoint_id) {
                Err(RepositoryError::HumanApprovalRequired) => continue,
                Err(error) => return Err(error),
                Ok(_) => {}
            }
            upsert_lease(
                &tx,
                &WorktreeLeaseRequest {
                    worktree_id,
                    issue_id,
                    run_id,
                    owner_role: LeaseOwnerRole::Human,
                    daemon_instance_id: daemon_instance_id.to_owned(),
                    child_pid: None,
                    child_start_ts: None,
                    now,
                },
            )?;
            changed = true;
        }
        let orphan_run_ids = {
            let mut statement = tx.prepare(
                "SELECT run.id
                 FROM workflow_runs run
                 WHERE run.status IN ('QUEUED', 'RUNNING', 'WAITING_APPROVAL')
                   AND COALESCE(run.pause_reason, '') != 'REVIEW_APPROVED_AWAITING_HUMAN'
                   AND NOT EXISTS (
                       SELECT 1 FROM worktree_leases lease WHERE lease.run_id = run.id
                   )",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for run_id in orphan_run_ids {
            let Some(mut run) = read_run(&tx, &run_id)? else {
                continue;
            };
            run.status = WorkflowRunStatus::Interrupted;
            run.pause_reason = Some("ORPHAN_RECOVERED".into());
            run.updated_at = now;
            update_run(&tx, &run)?;
            let comm = insert_bot_comm(
                &tx,
                system_comm(
                    &run,
                    "HUMAN",
                    &format!("orphan-run:{daemon_instance_id}:{run_id}"),
                    serde_json::json!({
                        "kind": "orphan_run_recovered",
                        "runId": run_id,
                        "autoRestarted": false
                    }),
                    now,
                ),
            )?
            .0;
            comms.push(comm);
            changed = true;
        }
        let orphan_worktrees = {
            let mut statement = tx.prepare(
                "SELECT DISTINCT attempts.worktree_id
                 FROM attempts
                 WHERE attempts.status = 'Running'
                   AND NOT EXISTS (
                       SELECT 1 FROM worktree_leases lease
                       WHERE lease.worktree_id = attempts.worktree_id
                   )",
            )?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for worktree_id in orphan_worktrees {
            changed |= interrupt_attempts_for_worktree(&tx, &worktree_id, now)?;
        }
        if changed {
            bump_revision(&tx)?;
        }
        tx.commit()?;
        Ok(comms)
    }
}

pub(super) fn interrupt_attempts_for_worktree(
    tx: &Transaction<'_>,
    worktree_id: &str,
    now: u64,
) -> Result<bool, RepositoryError> {
    let changed = tx.execute(
        "UPDATE attempts SET status = 'INTERRUPTED', ended_at = ?1,
            summary = CASE WHEN summary = '' THEN 'daemon restarted' ELSE summary END
         WHERE worktree_id = ?2 AND status = 'Running'",
        params![now, worktree_id],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    tx.execute(
        "UPDATE worktrees SET writer_lease_id = NULL WHERE id = ?1",
        params![worktree_id],
    )?;
    tx.execute(
        "UPDATE tasks
         SET active_attempt_id = NULL, writer_lease_id = NULL, updated_at = ?1
         WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)
           AND active_attempt_id IN (
               SELECT id FROM attempts
               WHERE worktree_id = ?2 AND status = 'INTERRUPTED'
           )",
        params![now, worktree_id],
    )?;
    Ok(true)
}

pub(super) fn upsert_lease(
    tx: &Transaction<'_>,
    request: &WorktreeLeaseRequest,
) -> Result<WorktreeLease, RepositoryError> {
    let existing = read_lease(tx, &request.worktree_id)?;
    if let Some(current) = &existing
        && current.expires_at > request.now
        && current.run_id != request.run_id
    {
        return Err(RepositoryError::LeaseConflict);
    }
    let last_epoch = tx
        .query_row(
            "SELECT last_epoch FROM worktree_lease_epochs WHERE worktree_id = ?1",
            params![request.worktree_id],
            |row| row.get::<_, u64>(0),
        )
        .optional()?
        .unwrap_or(0);
    let floor = existing
        .as_ref()
        .map(|lease| lease.lease_epoch)
        .unwrap_or(0)
        .max(last_epoch);
    let epoch = floor.saturating_add(1);
    let lease = WorktreeLease {
        worktree_id: request.worktree_id.clone(),
        issue_id: request.issue_id.clone(),
        run_id: request.run_id.clone(),
        lease_epoch: epoch,
        owner_role: request.owner_role,
        daemon_instance_id: request.daemon_instance_id.clone(),
        child_pid: request.child_pid,
        child_start_ts: request.child_start_ts,
        acquired_at: request.now,
        heartbeat_at: request.now,
        expires_at: request.now.saturating_add(30_000),
    };
    replace_lease(tx, &lease)?;
    Ok(lease)
}

pub(super) fn replace_lease(
    tx: &Transaction<'_>,
    lease: &WorktreeLease,
) -> Result<(), RepositoryError> {
    tx.execute(
        "INSERT INTO worktree_leases
            (worktree_id, issue_id, run_id, lease_epoch, owner_role,
             daemon_instance_id, child_pid, child_start_ts, acquired_at,
             heartbeat_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(worktree_id) DO UPDATE SET
            issue_id = excluded.issue_id,
            run_id = excluded.run_id,
            lease_epoch = excluded.lease_epoch,
            owner_role = excluded.owner_role,
            daemon_instance_id = excluded.daemon_instance_id,
            child_pid = excluded.child_pid,
            child_start_ts = excluded.child_start_ts,
            acquired_at = excluded.acquired_at,
            heartbeat_at = excluded.heartbeat_at,
            expires_at = excluded.expires_at",
        params![
            lease.worktree_id,
            lease.issue_id,
            lease.run_id,
            lease.lease_epoch,
            lease.owner_role.as_str(),
            lease.daemon_instance_id,
            lease.child_pid,
            lease.child_start_ts,
            lease.acquired_at,
            lease.heartbeat_at,
            lease.expires_at,
        ],
    )?;
    tx.execute(
        "INSERT INTO worktree_lease_epochs (worktree_id, last_epoch)
         VALUES (?1, ?2)
         ON CONFLICT(worktree_id) DO UPDATE SET
            last_epoch = MAX(worktree_lease_epochs.last_epoch, excluded.last_epoch)",
        params![lease.worktree_id, lease.lease_epoch],
    )?;
    Ok(())
}

pub(super) fn validate_lease(
    connection: &Connection,
    worktree_id: &str,
    run_id: &str,
    lease_epoch: u64,
    now: u64,
    expected_owner: Option<LeaseOwnerRole>,
) -> Result<WorktreeLease, RepositoryError> {
    let lease = read_lease(connection, worktree_id)?.ok_or(RepositoryError::StaleLease)?;
    if lease.run_id != run_id
        || lease.lease_epoch != lease_epoch
        || lease.expires_at <= now
        || expected_owner.is_some_and(|expected| lease.owner_role != expected)
    {
        return Err(RepositoryError::StaleLease);
    }
    Ok(lease)
}

/// Reads the lease for exactly `(worktree_id, run_id, lease_epoch)` without
/// checking `expires_at`. Missing or mismatched rows are `StaleLease`, so
/// operator paths that allow an expired lease keep the `ERR_STALE_LEASE`
/// contract for every other mismatch.
pub(super) fn read_lease_for_run_epoch(
    connection: &Connection,
    worktree_id: &str,
    run_id: &str,
    lease_epoch: u64,
) -> Result<WorktreeLease, RepositoryError> {
    connection
        .query_row(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at FROM worktree_leases
             WHERE worktree_id = ?1 AND run_id = ?2 AND lease_epoch = ?3",
            params![worktree_id, run_id, lease_epoch],
            read_lease_row,
        )
        .optional()?
        .ok_or(RepositoryError::StaleLease)
}

pub(super) fn read_lease(
    connection: &Connection,
    worktree_id: &str,
) -> Result<Option<WorktreeLease>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at
             FROM worktree_leases WHERE worktree_id = ?1",
            params![worktree_id],
            read_lease_row,
        )
        .optional()?)
}

pub(super) fn read_lease_for_run(
    connection: &Connection,
    run_id: &str,
) -> Result<Option<WorktreeLease>, RepositoryError> {
    Ok(connection
        .query_row(
            "SELECT worktree_id, issue_id, run_id, lease_epoch, owner_role,
                    daemon_instance_id, child_pid, child_start_ts, acquired_at,
                    heartbeat_at, expires_at
             FROM worktree_leases WHERE run_id = ?1
             ORDER BY acquired_at DESC LIMIT 1",
            params![run_id],
            read_lease_row,
        )
        .optional()?)
}

pub(super) fn read_lease_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorktreeLease> {
    Ok(WorktreeLease {
        worktree_id: row.get(0)?,
        issue_id: row.get(1)?,
        run_id: row.get(2)?,
        lease_epoch: row.get(3)?,
        owner_role: LeaseOwnerRole::parse(&row.get::<_, String>(4)?)
            .ok_or(rusqlite::Error::InvalidQuery)?,
        daemon_instance_id: row.get(5)?,
        child_pid: row.get(6)?,
        child_start_ts: row.get(7)?,
        acquired_at: row.get(8)?,
        heartbeat_at: row.get(9)?,
        expires_at: row.get(10)?,
    })
}

pub(super) fn clear_git_index_lock(worktree: &Path) -> std::io::Result<()> {
    let dot_git = worktree.join(".git");
    let git_dir = if dot_git.is_dir() {
        Some(dot_git)
    } else {
        fs::read_to_string(&dot_git).ok().and_then(|text| {
            text.strip_prefix("gitdir:")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| {
                    let path = PathBuf::from(value);
                    if path.is_absolute() {
                        path
                    } else {
                        worktree.join(path)
                    }
                })
        })
    };
    if let Some(git_dir) = git_dir {
        let lock = git_dir.join("index.lock");
        if fs::symlink_metadata(&lock).is_ok_and(|metadata| metadata.file_type().is_file()) {
            match fs::remove_file(&lock) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}
