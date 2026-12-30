//! Connection initialization, schema creation, revision reads and the read-only
//! project role context lookup.

use rusqlite::{Connection, OptionalExtension, params};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use super::{
    BOARD_REVISION_KEY, MAX_ROLE_CONTEXT_BYTES, RepositoryError, RoleContext, SCHEMA_VERSION,
    SqliteBoardRepository,
};

impl SqliteBoardRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RepositoryError> {
        let path = path.as_ref().to_path_buf();
        let parent = path
            .parent()
            .ok_or_else(|| RepositoryError::Invalid("SQLite 路径缺少父目录".into()))?;
        if !parent.is_dir() {
            return Err(RepositoryError::Invalid("SQLite 父目录必须已经存在".into()));
        }
        let mut connection = Connection::open(&path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        create_schema(&tx)?;
        tx.commit()?;
        Ok(Self {
            connection: Mutex::new(connection),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn board_revision(&self) -> Result<u64, RepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        Ok(read_board_revision(&connection)?.unwrap_or(0))
    }

    /// Reads the optional project role files without ever following a link or
    /// writing the files. Callers must pass the registered project root.
    pub fn read_role_context(project_root: &Path) -> Result<RoleContext, RepositoryError> {
        let root = project_root.canonicalize()?;
        if !root.is_dir() {
            return Err(RepositoryError::Invalid("项目根目录必须是目录".into()));
        }
        Ok(RoleContext {
            soul: read_role_file(&root, "SOUL.md")?,
            memory: read_role_file(&root, "MEMORY.md")?,
        })
    }
}

pub(super) fn read_board_revision(
    connection: &rusqlite::Connection,
) -> Result<Option<u64>, RepositoryError> {
    let has_meta: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'repository_meta')",
        [],
        |row| row.get(0),
    )?;
    if !has_meta {
        return Ok(None);
    }
    let value: Option<i64> = connection
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get(0),
        )
        .optional()?;
    match value {
        None => Ok(None),
        Some(value) if value < 0 => Err(RepositoryError::Invalid(
            "看板 revision 为负数，数据库已损坏".into(),
        )),
        Some(value) => Ok(Some(value as u64)),
    }
}

fn create_schema(connection: &Connection) -> Result<(), RepositoryError> {
    connection.execute_batch("CREATE TABLE IF NOT EXISTS repository_meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL); INSERT OR IGNORE INTO repository_meta (key, value) VALUES ('schema_version', 1); CREATE TABLE IF NOT EXISTS tasks (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL, source_system TEXT, source_task_id TEXT, source_description TEXT, source_url TEXT, status TEXT NOT NULL, max_review_rounds INTEGER NOT NULL, review_round INTEGER NOT NULL, human_approved INTEGER NOT NULL, active_attempt_id TEXT, writer_lease_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS worktrees (id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id), path TEXT NOT NULL, branch TEXT NOT NULL, writer_lease_id TEXT, archived INTEGER NOT NULL, UNIQUE(task_id, path)); CREATE TABLE IF NOT EXISTS attempts (id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), role TEXT NOT NULL, status TEXT NOT NULL, session_id TEXT, summary TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER); CREATE TABLE IF NOT EXISTS task_events (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT REFERENCES worktrees(id), attempt_id TEXT REFERENCES attempts(id), kind TEXT NOT NULL, payload TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS review_comments (id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), attempt_id TEXT REFERENCES attempts(id), file_path TEXT NOT NULL, line INTEGER NOT NULL, side TEXT NOT NULL, body TEXT NOT NULL, author_role TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS workflow_graphs (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, task_id TEXT NOT NULL REFERENCES tasks(id), worktree_id TEXT NOT NULL REFERENCES worktrees(id), owner_session_id TEXT NOT NULL, current_node_id TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS workflow_nodes (graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, id TEXT NOT NULL, kind TEXT NOT NULL, role TEXT NOT NULL, project_id TEXT NOT NULL, task_id TEXT NOT NULL, worktree_id TEXT NOT NULL REFERENCES worktrees(id), session_id TEXT NOT NULL, PRIMARY KEY (graph_id, id), UNIQUE (graph_id, session_id, worktree_id)); CREATE TABLE IF NOT EXISTS workflow_edges (graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, id TEXT NOT NULL, from_node_id TEXT NOT NULL, to_node_id TEXT NOT NULL, edge_type TEXT NOT NULL, direction_permission TEXT NOT NULL, requires_human_approval INTEGER NOT NULL, authorized INTEGER NOT NULL, PRIMARY KEY (graph_id, id), FOREIGN KEY (graph_id, from_node_id) REFERENCES workflow_nodes(graph_id, id), FOREIGN KEY (graph_id, to_node_id) REFERENCES workflow_nodes(graph_id, id)); CREATE TABLE IF NOT EXISTS workflow_events (id INTEGER PRIMARY KEY AUTOINCREMENT, graph_id TEXT NOT NULL REFERENCES workflow_graphs(id) ON DELETE CASCADE, kind TEXT NOT NULL, edge_id TEXT, from_node_id TEXT, to_node_id TEXT, session_id TEXT NOT NULL, created_at INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS task_events_task_idx ON task_events(task_id, id); CREATE INDEX IF NOT EXISTS review_comments_task_idx ON review_comments(task_id, id); CREATE INDEX IF NOT EXISTS workflow_graphs_binding_idx ON workflow_graphs(project_id, task_id, worktree_id, owner_session_id, updated_at DESC); CREATE INDEX IF NOT EXISTS workflow_events_graph_idx ON workflow_events(graph_id, id);")?;
    ensure_task_columns(connection)?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_dependencies (
            task_id TEXT NOT NULL REFERENCES tasks(id),
            prerequisite_id TEXT NOT NULL REFERENCES tasks(id),
            PRIMARY KEY (task_id, prerequisite_id),
            CHECK (task_id <> prerequisite_id)
         );
         CREATE INDEX IF NOT EXISTS task_dependencies_prerequisite_idx
         ON task_dependencies(prerequisite_id);",
    )?;
    crate::automation_store::create_automation_schema(connection)?;
    connection.execute(
        "UPDATE repository_meta SET value = ?1 WHERE key = 'schema_version'",
        params![SCHEMA_VERSION],
    )?;
    Ok(())
}

fn ensure_task_columns(connection: &Connection) -> Result<(), RepositoryError> {
    let mut statement = connection.prepare("PRAGMA table_info(tasks)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    for (name, definition) in [
        ("source_system", "TEXT"),
        ("source_task_id", "TEXT"),
        ("source_description", "TEXT"),
        ("source_url", "TEXT"),
        (
            "priority",
            "TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('low', 'normal', 'high', 'urgent'))",
        ),
        ("assignee", "TEXT"),
    ] {
        if !columns.iter().any(|column| column == name) {
            connection
                .execute_batch(&format!("ALTER TABLE tasks ADD COLUMN {name} {definition}"))?;
        }
    }
    connection.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS tasks_source_identity_idx ON tasks(source_system, source_task_id) WHERE source_system IS NOT NULL AND source_task_id IS NOT NULL")?;
    Ok(())
}

fn read_role_file(root: &Path, name: &str) -> Result<Option<String>, RepositoryError> {
    let path = root.join(name);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(RepositoryError::Invalid(format!(
            "{name} 必须是项目根目录内的普通文件"
        )));
    }
    let canonical = path.canonicalize()?;
    if canonical.parent() != Some(root) {
        return Err(RepositoryError::Invalid(format!(
            "{name} 路径越出项目根目录"
        )));
    }
    let file = fs::File::open(&canonical)?;
    let mut bytes = Vec::new();
    file.take(MAX_ROLE_CONTEXT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_ROLE_CONTEXT_BYTES {
        return Err(RepositoryError::Limit(format!("{name} 超过上下文大小上限")));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| RepositoryError::Invalid(format!("{name} 必须是 UTF-8 文本")))
}
