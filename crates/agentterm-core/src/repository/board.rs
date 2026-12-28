//! Board write operations for tasks, worktrees, writer leases and attempts. Each
//! method owns one immediate SQLite transaction and bumps the board revision
//! only after every statement in it succeeded.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{
    AttemptRecord, AttemptRole, AttemptStatus, BoardStatus, BoardTask, RepositoryError,
    SqliteBoardRepository, TaskAssignee, TaskEvent, TaskPriority, WorktreeRecord,
    attempt_status_name, bump_board_revision, insert_event_tx, now_millis, role_name, validate_id,
    validate_text,
};

pub(super) fn encode_assignee(
    assignee: Option<&TaskAssignee>,
) -> Result<Option<String>, RepositoryError> {
    assignee
        .map(|assignee| {
            let name = assignee.name.as_str();
            if name.is_empty()
                || name.len() > 120
                || name.trim() != name
                || name.chars().any(char::is_control)
            {
                return Err(RepositoryError::Invalid(
                    "负责人须为不超过 120 字节的名称".into(),
                ));
            }
            Ok(serde_json::to_string(assignee)?)
        })
        .transpose()
}

impl SqliteBoardRepository {
    pub fn create_task(&self, task: &BoardTask) -> Result<(), RepositoryError> {
        self.insert_task(task, false).map(|_| ())
    }

    /// Returns the persisted task ID, including on a repeated import.
    pub fn create_task_if_absent(&self, task: &BoardTask) -> Result<String, RepositoryError> {
        if task.source_system.is_none() || task.source_task_id.is_none() {
            return Err(RepositoryError::Invalid("导入任务缺少来源身份".into()));
        }
        self.insert_task(task, true)
    }

    fn insert_task(&self, task: &BoardTask, idempotent: bool) -> Result<String, RepositoryError> {
        validate_id(&task.id)?;
        validate_id(&task.project_id)?;
        validate_text(&task.title)?;
        match (&task.source_system, &task.source_task_id) {
            (Some(system), Some(source_id)) => {
                validate_id(system)?;
                validate_id(source_id)?;
                if system.trim() != system.as_str()
                    || source_id.trim() != source_id.as_str()
                    || system.chars().any(char::is_control)
                    || source_id.chars().any(char::is_control)
                {
                    return Err(RepositoryError::Invalid("来源身份格式无效".into()));
                }
            }
            (None, None) if task.source_description.is_none() && task.source_url.is_none() => {}
            _ => {
                return Err(RepositoryError::Invalid(
                    "来源系统和来源任务 ID 必须同时提供".into(),
                ));
            }
        }
        if task
            .source_description
            .as_ref()
            .is_some_and(|description| description.len() > 64 * 1024 || description.contains('\0'))
        {
            return Err(RepositoryError::Invalid("来源描述过长或包含 NUL".into()));
        }
        if task.source_url.as_ref().is_some_and(|url| {
            url.len() > 2048
                || !(url.starts_with("https://") || url.starts_with("http://"))
                || url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        }) {
            return Err(RepositoryError::Invalid("来源链接无效".into()));
        }
        let assignee = encode_assignee(task.assignee.as_ref())?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if idempotent {
            let existing: Option<(String, String)> = tx.query_row(
                "SELECT id, project_id FROM tasks WHERE source_system = ?1 AND source_task_id = ?2",
                params![task.source_system, task.source_task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            if let Some((id, project_id)) = existing {
                if project_id != task.project_id {
                    return Err(RepositoryError::Conflict(
                        "来源任务已绑定其他本地项目".into(),
                    ));
                }
                tx.commit()?;
                return Ok(id);
            }
        }
        tx.execute(
            "INSERT INTO tasks (id, project_id, title, source_system, source_task_id,
             source_description, source_url, status, max_review_rounds, review_round,
             human_approved, active_attempt_id, writer_lease_id, created_at, updated_at,
             priority, assignee) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
             ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                task.id,
                task.project_id,
                task.title,
                task.source_system,
                task.source_task_id,
                task.source_description,
                task.source_url,
                task.status.as_str(),
                task.max_review_rounds,
                task.review_round,
                task.human_approved,
                task.active_attempt_id,
                task.writer_lease_id,
                task.created_at,
                task.updated_at,
                task.priority.as_str(),
                assignee
            ],
        )?;
        bump_board_revision(&tx)?;
        tx.commit()?;
        Ok(task.id.clone())
    }

    pub fn update_task_assignment(
        &self,
        task_id: &str,
        project_id: &str,
        priority: TaskPriority,
        assignee: Option<&TaskAssignee>,
        prerequisites: Option<&[String]>,
    ) -> Result<(), RepositoryError> {
        validate_id(task_id)?;
        validate_id(project_id)?;
        let stored_assignee = encode_assignee(assignee)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (old_priority, old_assignee): (String, Option<String>) = tx
            .query_row(
                "SELECT priority, assignee FROM tasks WHERE id = ?1 AND project_id = ?2",
                params![task_id, project_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("当前项目中没有该任务".into()))?;
        let dependencies_changed = match prerequisites {
            Some(ids) => super::dependencies::replace_dependencies(&tx, task_id, project_id, ids)?,
            None => false,
        };
        if !dependencies_changed
            && old_priority == priority.as_str()
            && old_assignee == stored_assignee
        {
            return Ok(());
        }
        let now = now_millis();
        tx.execute(
            "UPDATE tasks SET priority = ?1, assignee = ?2, updated_at = ?3
             WHERE id = ?4 AND project_id = ?5",
            params![priority.as_str(), stored_assignee, now, task_id, project_id],
        )?;
        insert_event_tx(
            &tx,
            &TaskEvent {
                id: None,
                task_id: task_id.into(),
                worktree_id: None,
                attempt_id: None,
                kind: "TaskAssignmentUpdated".into(),
                payload: serde_json::json!({ "priority": priority, "assignee": assignee, "prerequisiteIds": prerequisites })
                    .to_string(),
                created_at: now,
            },
        )?;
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
        if matches!(attempt.role, AttemptRole::Coder) {
            super::ensure_dependencies_done(&tx, &attempt.task_id)?;
            super::ensure_not_required_by_active_tasks(&tx, &attempt.task_id)?;
        }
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
