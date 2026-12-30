use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::fs;
use std::path::Path;

use super::{
    RepositoryError, SqliteBoardRepository, TeambitionPlanSource, ensure_dependencies_done,
    validate_id,
};

const SOURCE_TITLE_LIMIT: usize = 8 * 1024;
const SOURCE_DESCRIPTION_LIMIT: usize = 64 * 1024;

struct SourceRow {
    project_id: String,
    title: String,
    source_system: Option<String>,
    source_task_id: Option<String>,
    source_description: Option<String>,
    status: String,
    active_attempt_id: Option<String>,
    writer_lease_id: Option<String>,
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty() && value.len() <= 80 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn split_source_id(raw: &str) -> Option<(&str, &str, &str)> {
    let mut parts = raw.split('/');
    let organization = parts.next()?;
    let project = parts.next()?;
    let task = parts.next()?;
    if parts.next().is_some()
        || !valid_segment(organization)
        || !valid_segment(project)
        || !valid_segment(task)
    {
        return None;
    }
    Some((organization, project, task))
}

fn open_read_only(path: &Path) -> Result<Connection, RepositoryError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(RepositoryError::Invalid(
            "看板数据库必须是普通文件，不能使用链接".into(),
        ));
    }
    let connection = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(connection)
}

fn read_source_row(
    connection: &Connection,
    board_task_id: &str,
) -> Result<Option<SourceRow>, RepositoryError> {
    validate_id(board_task_id)?;
    Ok(connection
        .query_row(
            "SELECT project_id, title, source_system, source_task_id, source_description,
                    status, active_attempt_id, writer_lease_id
             FROM tasks WHERE id = ?1",
            params![board_task_id],
            |row| {
                Ok(SourceRow {
                    project_id: row.get(0)?,
                    title: row.get(1)?,
                    source_system: row.get(2)?,
                    source_task_id: row.get(3)?,
                    source_description: row.get(4)?,
                    status: row.get(5)?,
                    active_attempt_id: row.get(6)?,
                    writer_lease_id: row.get(7)?,
                })
            },
        )
        .optional()?)
}

fn map_source(
    row: SourceRow,
    board_task_id: &str,
    expected_project_id: &str,
) -> Result<TeambitionPlanSource, RepositoryError> {
    validate_id(expected_project_id)?;
    if row.project_id != expected_project_id {
        return Err(RepositoryError::Conflict(
            "来源看板任务不属于所选本地项目".into(),
        ));
    }
    if row.source_system.as_deref() != Some("teambition") {
        return Err(RepositoryError::Invalid(
            "仅 Teambition 来源看板任务可进入排障计划".into(),
        ));
    }
    let raw_source_id = row
        .source_task_id
        .as_deref()
        .ok_or_else(|| RepositoryError::Invalid("来源看板任务缺少 Teambition 身份".into()))?;
    let (organization_id, project_id, task_id) =
        split_source_id(raw_source_id).ok_or_else(|| {
            RepositoryError::Invalid("Teambition 来源身份必须为 org/project/task 三段".into())
        })?;
    if row.title.trim().is_empty()
        || row.title.len() > SOURCE_TITLE_LIMIT
        || row.title.contains('\0')
        || row
            .title
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
    {
        return Err(RepositoryError::Invalid("来源看板任务标题无效".into()));
    }
    let description = row.source_description.filter(|value| !value.is_empty());
    if description
        .as_ref()
        .is_some_and(|value| value.len() > SOURCE_DESCRIPTION_LIMIT || value.contains('\0'))
    {
        return Err(RepositoryError::Invalid(
            "来源任务原文过长或包含 NUL".into(),
        ));
    }
    Ok(TeambitionPlanSource {
        board_task_id: board_task_id.to_owned(),
        project_id: row.project_id,
        source_organization_id: organization_id.to_owned(),
        source_project_id: project_id.to_owned(),
        source_task_id: task_id.to_owned(),
        title: row.title,
        description,
    })
}

fn ensure_queue_empty(connection: &Connection) -> Result<(), RepositoryError> {
    let has_queue: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_queue')",
        [],
        |row| row.get(0),
    )?;
    if !has_queue {
        return Err(RepositoryError::Invalid("工作流队列无法核实".into()));
    }
    let queued: bool =
        connection.query_row("SELECT EXISTS(SELECT 1 FROM workflow_queue)", [], |row| {
            row.get(0)
        })?;
    if queued {
        return Err(RepositoryError::Conflict(
            "已有排队工作流，不能直接预留新任务".into(),
        ));
    }
    Ok(())
}

impl SqliteBoardRepository {
    pub fn validate_teambition_plan_source_at(
        path: &Path,
        board_task_id: &str,
        expected_project_id: &str,
        expected_revision: u64,
    ) -> Result<TeambitionPlanSource, RepositoryError> {
        let mut connection = open_read_only(path)?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
        let revision = super::store::read_board_revision(&tx)?.ok_or_else(|| {
            RepositoryError::Invalid("看板数据库缺少 revision，拒绝按 0 接受损坏的库".into())
        })?;
        if revision != expected_revision {
            return Err(RepositoryError::StaleRevision);
        }
        let row = read_source_row(&tx, board_task_id)?
            .ok_or_else(|| RepositoryError::NotFound("来源看板任务不存在".into()))?;
        if row.status != "Todo" {
            return Err(RepositoryError::Conflict(
                "只有 Todo 来源看板任务可进入排障计划".into(),
            ));
        }
        if row.active_attempt_id.is_some() || row.writer_lease_id.is_some() {
            return Err(RepositoryError::Conflict(
                "来源看板任务已有执行占用或写者租约".into(),
            ));
        }
        ensure_dependencies_done(&tx, board_task_id)?;
        ensure_queue_empty(&tx)?;
        if crate::automation_store::has_occupied_workflow(&tx)? {
            return Err(RepositoryError::Conflict(
                "已有受管工作流占用主任务槽".into(),
            ));
        }
        map_source(row, board_task_id, expected_project_id)
    }
}
