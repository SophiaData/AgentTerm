use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{RepositoryError, SqliteBoardRepository};

pub(super) fn replace_dependencies(
    tx: &Transaction<'_>,
    task_id: &str,
    project_id: &str,
    prerequisites: &[String],
) -> Result<bool, RepositoryError> {
    let requested: BTreeSet<_> = prerequisites.iter().map(String::as_str).collect();
    if prerequisites.len() > 16
        || requested.len() != prerequisites.len()
        || requested.contains(task_id)
    {
        return Err(RepositoryError::Invalid(
            "任务依赖最多 16 项，不能重复或指向自身".into(),
        ));
    }
    let mut statement =
        tx.prepare("SELECT prerequisite_id FROM task_dependencies WHERE task_id = ?1")?;
    let previous: BTreeSet<String> = statement
        .query_map([task_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    if previous
        .iter()
        .map(String::as_str)
        .eq(requested.iter().copied())
    {
        return Ok(false);
    }
    let can_edit: bool = tx
        .query_row(
            "SELECT status = 'Todo' AND active_attempt_id IS NULL AND NOT EXISTS (
            SELECT 1 FROM workflow_queue WHERE task_id = tasks.id
         ) FROM tasks WHERE id = ?1 AND project_id = ?2",
            params![task_id, project_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if !can_edit {
        return Err(RepositoryError::Conflict(
            "只能修改未入队、未启动任务的依赖".into(),
        ));
    }
    for prerequisite in requested.iter().copied() {
        super::validate_id(prerequisite)?;
        let same_project: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1 AND project_id = ?2)",
            params![prerequisite, project_id],
            |row| row.get(0),
        )?;
        if !same_project {
            return Err(RepositoryError::Invalid(
                "前置任务必须存在且属于同一项目".into(),
            ));
        }
        let cycle: bool = tx.query_row(
            "WITH RECURSIVE ancestors(id) AS (
                SELECT ?1 UNION SELECT dependency.prerequisite_id
                FROM task_dependencies dependency JOIN ancestors ON dependency.task_id = ancestors.id
             ) SELECT EXISTS(SELECT 1 FROM ancestors WHERE id = ?2)",
            params![prerequisite, task_id], |row| row.get(0),
        )?;
        if cycle {
            return Err(RepositoryError::Conflict("任务依赖会形成循环".into()));
        }
    }
    for obsolete in previous
        .iter()
        .map(String::as_str)
        .filter(|id| !requested.contains(id))
    {
        tx.execute(
            "DELETE FROM task_dependencies WHERE task_id = ?1 AND prerequisite_id = ?2",
            params![task_id, obsolete],
        )?;
    }
    for added in requested.into_iter().filter(|id| !previous.contains(*id)) {
        tx.execute(
            "INSERT INTO task_dependencies(task_id, prerequisite_id) VALUES (?1, ?2)",
            params![task_id, added],
        )?;
    }
    Ok(true)
}

pub(crate) fn ensure_dependencies_done(
    connection: &Connection,
    task_id: &str,
) -> Result<(), RepositoryError> {
    let pending: Option<String> = connection
        .query_row(
            "SELECT task.title FROM task_dependencies dependency
         JOIN tasks task ON task.id = dependency.prerequisite_id
         WHERE dependency.task_id = ?1 AND (
           task.status <> 'Done' OR task.human_approved <> 1
           OR EXISTS(SELECT 1 FROM workflow_queue WHERE task_id = task.id)
         )
         ORDER BY task.id LIMIT 1",
            [task_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(pending) = pending {
        return Err(RepositoryError::Conflict(format!(
            "前置任务尚未人工终审或已经排队重跑：{pending}"
        )));
    }
    Ok(())
}

pub(crate) fn ensure_not_required_by_active_tasks(
    connection: &Connection,
    task_id: &str,
) -> Result<(), RepositoryError> {
    let required: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM task_dependencies dependency
         JOIN tasks dependent ON dependent.id = dependency.task_id
         WHERE dependency.prerequisite_id = ?1 AND (
           dependent.status IN ('InProgress','InReview','Blocked') OR dependent.active_attempt_id IS NOT NULL
           OR EXISTS(SELECT 1 FROM workflow_queue WHERE task_id = dependent.id)
         ) AND dependent.status <> 'Done')", [task_id], |row| row.get(0),
    )?;
    if required {
        return Err(RepositoryError::Conflict(
            "已有排队或执行中的任务依赖此前置任务".into(),
        ));
    }
    Ok(())
}

impl SqliteBoardRepository {
    pub fn check_task_dependencies(&self, task_id: &str) -> Result<(), RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        ensure_dependencies_done(&connection, task_id)
    }
}
