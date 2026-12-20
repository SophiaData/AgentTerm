//! Board write operations for tasks, worktrees, writer leases and attempts. Each
//! method owns one immediate SQLite transaction and bumps the board revision
//! only after every statement in it succeeded.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{
    AttemptRecord, AttemptRole, AttemptStatus, BoardStatus, BoardTask, RepositoryError,
    SqliteBoardRepository, WorktreeRecord, attempt_status_name, bump_board_revision, now_millis,
    role_name, validate_id, validate_text,
};

impl SqliteBoardRepository {
    pub fn create_task(&self, task: &BoardTask) -> Result<(), RepositoryError> {
        validate_id(&task.id)?;
        validate_id(&task.project_id)?;
        validate_text(&task.title)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO tasks (id, project_id, title, status, max_review_rounds, review_round, human_approved, active_attempt_id, writer_lease_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)", params![task.id, task.project_id, task.title, task.status.as_str(), task.max_review_rounds, task.review_round, task.human_approved, task.active_attempt_id, task.writer_lease_id, task.created_at, task.updated_at])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn attach_worktree(&self, worktree: &WorktreeRecord) -> Result<(), RepositoryError> {
        validate_id(&worktree.id)?;
        validate_id(&worktree.task_id)?;
        validate_text(&worktree.path)?;
        validate_text(&worktree.branch)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let task_exists: i64 = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
            params![worktree.task_id],
            |row| row.get(0),
        )?;
        if task_exists == 0 {
            return Err(RepositoryError::NotFound("任务不存在".into()));
        }
        tx.execute("INSERT INTO worktrees (id, task_id, path, branch, writer_lease_id, archived) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![worktree.id, worktree.task_id, worktree.path, worktree.branch, worktree.writer_lease_id, worktree.archived])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn acquire_writer_lease(
        &self,
        worktree_id: &str,
        lease_id: &str,
    ) -> Result<(), RepositoryError> {
        validate_id(worktree_id)?;
        validate_id(lease_id)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute("UPDATE worktrees SET writer_lease_id = ?1 WHERE id = ?2 AND archived = 0 AND (writer_lease_id IS NULL OR writer_lease_id = ?1)", params![lease_id, worktree_id])?;
        if changed == 0 {
            return Err(RepositoryError::LeaseConflict);
        }
        tx.execute(
            "UPDATE tasks SET writer_lease_id = NULL, updated_at = ?1 WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)",
            params![now_millis(), worktree_id],
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn release_writer_lease(
        &self,
        worktree_id: &str,
        lease_id: &str,
    ) -> Result<(), RepositoryError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE worktrees SET writer_lease_id = NULL WHERE id = ?1 AND writer_lease_id = ?2",
            params![worktree_id, lease_id],
        )?;
        if changed == 0 {
            return Err(RepositoryError::LeaseConflict);
        }
        tx.execute(
            "UPDATE tasks SET writer_lease_id = NULL, updated_at = ?1 WHERE id = (SELECT task_id FROM worktrees WHERE id = ?2)",
            params![now_millis(), worktree_id],
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn start_attempt(
        &self,
        attempt: &AttemptRecord,
        lease_id: Option<&str>,
    ) -> Result<(), RepositoryError> {
        validate_id(&attempt.id)?;
        validate_id(&attempt.task_id)?;
        validate_id(&attempt.worktree_id)?;
        validate_text(&attempt.summary)?;
        if attempt.status != AttemptStatus::Running || attempt.ended_at.is_some() {
            return Err(RepositoryError::Invalid(
                "新 Attempt 必须处于 Running 状态且尚未结束".into(),
            ));
        }
        if matches!(attempt.role, AttemptRole::Coder) && lease_id.is_none() {
            return Err(RepositoryError::LeaseConflict);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (worktree_task_id, current_lease): (String, Option<String>) = tx
            .query_row(
                "SELECT task_id, writer_lease_id FROM worktrees WHERE id = ?1",
                params![attempt.worktree_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("Worktree 不存在".into()))?;
        if worktree_task_id != attempt.task_id {
            return Err(RepositoryError::Invalid(
                "attempt 与 Worktree 不属于同一任务".into(),
            ));
        }
        let current_status: String = tx.query_row(
            "SELECT status FROM tasks WHERE id = ?1",
            params![attempt.task_id],
            |row| row.get(0),
        )?;
        let current_status = BoardStatus::parse(&current_status)?;
        let transition_allowed = match attempt.role {
            AttemptRole::Planner => current_status == BoardStatus::Todo,
            AttemptRole::Coder => {
                matches!(current_status, BoardStatus::Todo | BoardStatus::InProgress)
            }
            AttemptRole::Reviewer => current_status == BoardStatus::InProgress,
        };
        if !transition_allowed {
            return Err(RepositoryError::Invalid(format!(
                "{:?} Attempt 不能从当前任务状态启动",
                attempt.role
            )));
        }
        if matches!(attempt.role, AttemptRole::Coder) {
            let lease_id = lease_id.ok_or(RepositoryError::LeaseConflict)?;
            if current_lease.as_deref() != Some(lease_id) {
                return Err(RepositoryError::LeaseConflict);
            }
        } else if lease_id.is_some() {
            return Err(RepositoryError::ReadOnlyRole);
        }
        let task_status = match attempt.role {
            AttemptRole::Coder => Some(BoardStatus::InProgress),
            AttemptRole::Reviewer => Some(BoardStatus::InReview),
            AttemptRole::Planner => None,
        };
        if let Some(status) = task_status {
            tx.execute(
                "UPDATE tasks SET status = ?1, active_attempt_id = ?2, updated_at = ?3 WHERE id = ?4",
                params![status.as_str(), attempt.id, attempt.started_at, attempt.task_id],
            )?;
        } else {
            tx.execute(
                "UPDATE tasks SET active_attempt_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![attempt.id, attempt.started_at, attempt.task_id],
            )?;
        }
        tx.execute("INSERT INTO attempts (id, task_id, worktree_id, role, status, session_id, summary, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![attempt.id, attempt.task_id, attempt.worktree_id, role_name(attempt.role), attempt_status_name(attempt.status), attempt.session_id, attempt.summary, attempt.started_at, attempt.ended_at])?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(())
    }
}
