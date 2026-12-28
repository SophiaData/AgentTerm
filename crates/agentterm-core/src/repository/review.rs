//! Append-only board records and decisions: task events, steering, review
//! comments and the reviewer/human transitions that move a task's status.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{
    AttemptRole, BoardStatus, RepositoryError, ReviewComment, SqliteBoardRepository, TaskEvent,
    bump_board_revision, insert_event_tx, role_name, validate_id, validate_text,
};

impl SqliteBoardRepository {
    pub fn append_event(&self, event: &TaskEvent) -> Result<i64, RepositoryError> {
        validate_id(&event.task_id)?;
        validate_text(&event.kind)?;
        validate_text(&event.payload)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = insert_event_tx(&tx, event)?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn steer(
        &self,
        task_id: &str,
        worktree_id: &str,
        attempt_id: &str,
        lease_id: &str,
        instruction: &str,
        created_at: u64,
    ) -> Result<i64, RepositoryError> {
        validate_text(instruction)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (owner, attempt_worktree, role, status): (Option<String>, String, String, String) = tx
            .query_row(
                "SELECT w.writer_lease_id, a.worktree_id, a.role, a.status FROM worktrees w JOIN attempts a ON a.id = ?1 WHERE w.id = ?2 AND w.task_id = ?3",
                params![attempt_id, worktree_id, task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("运行中的 attempt 不存在".into()))?;
        if owner.as_deref() != Some(lease_id) {
            return Err(RepositoryError::LeaseConflict);
        }
        if attempt_worktree != worktree_id || role != "Coder" || status != "Running" {
            return Err(RepositoryError::Invalid(
                "Steer 只能发送给当前 Worktree 上运行中的 Coder attempt".into(),
            ));
        }
        let event = TaskEvent {
            id: None,
            task_id: task_id.into(),
            worktree_id: Some(worktree_id.into()),
            attempt_id: Some(attempt_id.into()),
            kind: "Steer".into(),
            payload: instruction.into(),
            created_at,
        };
        let id = insert_event_tx(&tx, &event)?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn add_review_comment(&self, comment: &ReviewComment) -> Result<i64, RepositoryError> {
        if !matches!(
            comment.author_role,
            AttemptRole::Planner | AttemptRole::Reviewer
        ) {
            return Err(RepositoryError::ReadOnlyRole);
        }
        validate_id(&comment.task_id)?;
        validate_id(&comment.worktree_id)?;
        validate_text(&comment.file_path)?;
        validate_text(&comment.body)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO review_comments (task_id, worktree_id, attempt_id, file_path, line, side, body, author_role, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![comment.task_id, comment.worktree_id, comment.attempt_id, comment.file_path, comment.line, comment.side, comment.body, role_name(comment.author_role), comment.created_at])?;
        let id = tx.last_insert_rowid();
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn reviewer_decision(
        &self,
        task_id: &str,
        passed: bool,
        summary: &str,
        created_at: u64,
    ) -> Result<BoardStatus, RepositoryError> {
        validate_id(task_id)?;
        validate_text(summary)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let managed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE task_id = ?1)",
            params![task_id],
            |row| row.get(0),
        )?;
        if managed {
            return Err(RepositoryError::Invalid(
                "受管任务必须由绑定的 Reviewer 回报决定".into(),
            ));
        }
        let (round, max_rounds): (u32, u32) = tx
            .query_row(
                "SELECT review_round, max_review_rounds FROM tasks WHERE id = ?1 AND status = 'InReview'",
                params![task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| {
                RepositoryError::Invalid("只有 InReview 任务才能提交 Reviewer 决定".into())
            })?;
        let (status, next_round) = if passed {
            (BoardStatus::InReview, round)
        } else {
            let next = round.saturating_add(1);
            (
                if next >= max_rounds {
                    BoardStatus::Blocked
                } else {
                    BoardStatus::InProgress
                },
                next,
            )
        };
        tx.execute(
            "UPDATE tasks SET status = ?1, review_round = ?2, updated_at = ?3 WHERE id = ?4",
            params![status.as_str(), next_round, created_at, task_id],
        )?;
        insert_event_tx(
            &tx,
            &TaskEvent {
                id: None,
                task_id: task_id.to_string(),
                worktree_id: None,
                attempt_id: None,
                kind: "ReviewerDecision".into(),
                payload: summary.into(),
                created_at,
            },
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(status)
    }

    /// Return both current checkpoints in assignment order or fail closed.
    pub fn pending_parallel_delivery(
        &self,
        task_id: &str,
    ) -> Result<Option<[super::PendingDelivery; 2]>, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let deliveries = connection
            .query_row(
                "SELECT a.id, wa.path, ca.commit_sha, b.id, wb.path, cb.commit_sha
                 FROM workflow_parallel_groups g
                 JOIN workflow_runs a ON a.id = g.first_run_id AND a.task_id = g.task_id
                 JOIN workflow_runs b ON b.id = g.second_run_id AND b.task_id = g.task_id
                 JOIN worktrees wa ON wa.id = a.worktree_id AND wa.task_id = g.task_id AND wa.archived = 0
                 JOIN worktrees wb ON wb.id = b.worktree_id AND wb.task_id = g.task_id AND wb.archived = 0
                 JOIN thread_checkpoints ca ON ca.run_id = a.id AND ca.loop_index = a.current_loop
                     AND ca.turn_index = a.current_turns
                 JOIN thread_checkpoints cb ON cb.run_id = b.id AND cb.loop_index = b.current_loop
                     AND cb.turn_index = b.current_turns
                 WHERE g.task_id = ?1 AND g.released_at IS NULL
                   AND a.status = 'WAITING_APPROVAL' AND b.status = 'WAITING_APPROVAL'
                   AND a.pause_reason = 'REVIEW_APPROVED_AWAITING_HUMAN'
                   AND b.pause_reason = 'REVIEW_APPROVED_AWAITING_HUMAN'",
                [task_id],
                |row| {
                    Ok([
                        super::PendingDelivery {
                            run_id: row.get(0)?,
                            path: row.get(1)?,
                            commit_sha: row.get(2)?,
                        },
                        super::PendingDelivery {
                            run_id: row.get(3)?,
                            path: row.get(4)?,
                            commit_sha: row.get(5)?,
                        },
                    ])
                },
            )
            .optional()?;
        Ok(deliveries)
    }

    /// The runtime resolves the current checkpoint and verifies the live Git
    /// tree before submitting the user's final approval.
    pub fn pending_managed_delivery(
        &self,
        task_id: &str,
    ) -> Result<Option<(String, String, String)>, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        Ok(connection
            .query_row(
                "SELECT run.id, wt.path, cp.commit_sha
             FROM workflow_runs run JOIN worktrees wt ON wt.id = run.worktree_id AND wt.task_id = run.task_id AND wt.archived = 0
             JOIN thread_checkpoints cp ON cp.run_id = run.id AND cp.loop_index = run.current_loop AND cp.turn_index = run.current_turns
             JOIN checkpoint_verifications v ON cp.checkpoint_id = v.checkpoint_id AND v.checker_version = 'git-checkpoint-v1'
             WHERE run.task_id = ?1 AND run.status = 'WAITING_APPROVAL'
               AND run.pause_reason = 'REVIEW_APPROVED_AWAITING_HUMAN'
               AND NOT EXISTS (SELECT 1 FROM workflow_parallel_groups g
                   WHERE g.task_id = ?1 AND g.released_at IS NULL)
             ORDER BY cp.turn_index DESC LIMIT 1",
                params![task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?)
    }

    pub fn human_finalize_done(
        &self,
        task_id: &str,
        created_at: u64,
    ) -> Result<(), RepositoryError> {
        self.human_finalize_checked(task_id, created_at, None)
    }

    pub fn human_finalize_checked(
        &self,
        task_id: &str,
        created_at: u64,
        verified_delivery: Option<(&str, &str)>,
    ) -> Result<(), RepositoryError> {
        let deliveries = verified_delivery.into_iter().collect::<Vec<_>>();
        self.finalize_deliveries(task_id, created_at, &deliveries)
    }

    pub fn human_finalize_parallel_checked(
        &self,
        task_id: &str,
        created_at: u64,
        verified: [(&str, &str); 2],
    ) -> Result<(), RepositoryError> {
        self.finalize_deliveries(task_id, created_at, &verified)
    }

    fn finalize_deliveries(
        &self,
        task_id: &str,
        created_at: u64,
        verified: &[(&str, &str)],
    ) -> Result<(), RepositoryError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let group: Option<(String, String, String)> = tx
            .query_row(
                "SELECT id, first_run_id, second_run_id FROM workflow_parallel_groups
                 WHERE task_id = ?1 AND released_at IS NULL",
                [task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let expected = if let Some((_, first, second)) = &group {
            vec![first.clone(), second.clone()]
        } else {
            tx.query_row(
                "SELECT id FROM workflow_runs WHERE task_id = ?1 ORDER BY updated_at DESC, id DESC LIMIT 1",
                params![task_id], |row| row.get::<_, String>(0),
            ).optional()?.into_iter().collect()
        };
        if expected.len() != verified.len() {
            return Err(RepositoryError::HumanApprovalRequired);
        }
        let mut evidence = Vec::new();
        for (run_id, &(verified_run, verified_sha)) in expected.iter().zip(verified) {
            if run_id.as_str() != verified_run {
                return Err(RepositoryError::StaleRevision);
            }
            let ready: Option<(String, String)> = tx
                .query_row(
                    "SELECT cp.commit_sha, cp.checkpoint_id FROM workflow_runs run
                 JOIN worktrees wt ON wt.id = run.worktree_id AND wt.task_id = run.task_id AND wt.archived = 0
                 JOIN thread_checkpoints cp
                   ON cp.run_id = run.id AND cp.loop_index = run.current_loop AND cp.turn_index = run.current_turns
                 JOIN checkpoint_verifications v ON cp.checkpoint_id = v.checkpoint_id AND v.checker_version = 'git-checkpoint-v1'
                 WHERE run.id = ?1 AND run.task_id = ?2 AND run.status = 'WAITING_APPROVAL'
                   AND run.pause_reason = 'REVIEW_APPROVED_AWAITING_HUMAN'
                 ORDER BY cp.turn_index DESC LIMIT 1",
                    params![run_id, task_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((sha, checkpoint_id)) = ready else {
                return Err(RepositoryError::HumanApprovalRequired);
            };
            if sha != verified_sha {
                return Err(RepositoryError::HumanApprovalRequired);
            }
            let checked =
                crate::automation_store::require_project_check(&tx, run_id, &checkpoint_id)?;
            if group.is_some() && !checked {
                return Err(RepositoryError::HumanApprovalRequired);
            }
            let human_lease: bool = tx.query_row(
                "SELECT COUNT(*) = 1 AND MAX(lease.owner_role = 'HUMAN' AND lease.child_pid IS NULL
                    AND lease.child_start_ts IS NULL AND lease.worktree_id = run.worktree_id
                    AND lease.expires_at > ?2 AND lease.issue_id = run.issue_id)
                 FROM worktree_leases lease JOIN workflow_runs run ON run.id = lease.run_id
                 WHERE run.id = ?1",
                params![run_id, created_at],
                |row| row.get(0),
            )?;
            if !human_lease {
                return Err(RepositoryError::HumanApprovalRequired);
            }
            tx.execute("UPDATE workflow_runs SET status = 'DONE', pause_reason = NULL, updated_at = ?2 WHERE id = ?1", params![run_id, created_at])?;
            tx.execute("DELETE FROM worktree_leases WHERE run_id = ?1 AND owner_role = 'HUMAN' AND child_pid IS NULL", params![run_id])?;
            evidence.push(serde_json::json!({"runId": run_id, "commitSha": verified_sha, "decision": "approved"}));
        }
        let approval_payload = if let Some((group_id, _, _)) = group {
            tx.execute(
                "UPDATE workflow_parallel_groups SET released_at = ?2 WHERE id = ?1",
                params![group_id, created_at],
            )?;
            serde_json::json!({"groupId": group_id, "deliveries": evidence, "decision": "approved"})
                .to_string()
        } else if let Some(delivery) = evidence.first() {
            delivery.to_string()
        } else {
            "approved".to_owned()
        };
        let status: String = tx
            .query_row(
                "SELECT status FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("任务不存在".into()))?;
        if !matches!(
            BoardStatus::parse(&status)?,
            BoardStatus::InReview | BoardStatus::Blocked
        ) {
            return Err(RepositoryError::Invalid(
                "只有 InReview 或 Blocked 任务才能由人工终审进入 Done".into(),
            ));
        }
        tx.execute(
            "UPDATE tasks SET status = 'Done', human_approved = 1, updated_at = ?1 WHERE id = ?2",
            params![created_at, task_id],
        )?;
        insert_event_tx(
            &tx,
            &TaskEvent {
                id: None,
                task_id: task_id.to_string(),
                worktree_id: None,
                attempt_id: None,
                kind: "HumanApproval".into(),
                payload: approval_payload,
                created_at,
            },
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }
}
