//! Workflow graph persistence: snapshot reads, validated upserts and advances,
//! plus the storage codecs and size guards used to round-trip workflow state.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::collections::HashSet;

use crate::workflow::{
    DirectionPermission, MAX_WORKFLOW_EDGES, MAX_WORKFLOW_EVENTS, MAX_WORKFLOW_GRAPHS,
    MAX_WORKFLOW_NODES, WorkflowBinding, WorkflowEdge, WorkflowEdgeType, WorkflowEvent,
    WorkflowGraph, WorkflowGraphState, WorkflowNode, WorkflowNodeKind, WorkflowReadBinding,
    WorkflowRole, WorkflowSnapshot,
};

use super::{
    BOARD_REVISION_KEY, RepositoryError, SqliteBoardRepository, bump_board_revision, now_millis,
    validate_id,
};

impl SqliteBoardRepository {
    pub fn workflow_snapshot(
        &self,
        binding: &WorkflowReadBinding,
    ) -> Result<WorkflowSnapshot, RepositoryError> {
        validate_workflow_read_binding(binding)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let snapshot = read_workflow_snapshot(&connection, binding)?;
        ensure_workflow_snapshot_size(&snapshot)?;
        Ok(snapshot)
    }

    pub fn upsert_workflow(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph: &WorkflowGraph,
    ) -> Result<u64, RepositoryError> {
        validate_workflow_binding(binding, expected_revision)?;
        validate_workflow_graph(graph)?;
        if graph.project_id != binding.project_id
            || graph.task_id != binding.task_id
            || graph.worktree_id != binding.worktree_id
            || graph.owner_session_id != binding.session_id
        {
            return Err(RepositoryError::Invalid(
                "工作流变更必须绑定同一 project/task/worktree/session".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_expected_revision(&tx, expected_revision)?;
        validate_workflow_storage(&tx, binding, graph)?;
        let existing = tx
            .query_row(
                "SELECT project_id, task_id, worktree_id, owner_session_id FROM workflow_graphs WHERE id = ?1",
                params![graph.id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        if let Some((project_id, task_id, worktree_id, owner_session_id)) = existing {
            if project_id != graph.project_id
                || task_id != graph.task_id
                || worktree_id != graph.worktree_id
                || owner_session_id != graph.owner_session_id
            {
                return Err(RepositoryError::Conflict(
                    "已存在的工作流图绑定不能被改写".into(),
                ));
            }
        } else {
            let count: i64 =
                tx.query_row("SELECT COUNT(*) FROM workflow_graphs", [], |row| row.get(0))?;
            if count >= MAX_WORKFLOW_GRAPHS as i64 {
                return Err(RepositoryError::Limit("工作流图数量已达到上限".into()));
            }
        }
        let advanced: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_events WHERE graph_id = ?1 AND kind = 'edge_advanced')",
            params![graph.id],
            |row| row.get(0),
        )?;
        if advanced {
            return Err(RepositoryError::Conflict(
                "已开始推进的工作流图不能改写".into(),
            ));
        }
        let now = now_millis();
        tx.execute(
            "INSERT INTO workflow_graphs (id, project_id, task_id, worktree_id, owner_session_id, current_node_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7) ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, task_id = excluded.task_id, worktree_id = excluded.worktree_id, owner_session_id = excluded.owner_session_id, current_node_id = excluded.current_node_id, updated_at = excluded.updated_at",
            params![
                graph.id,
                graph.project_id,
                graph.task_id,
                graph.worktree_id,
                graph.owner_session_id,
                graph.current_node_id,
                now
            ],
        )?;
        tx.execute(
            "DELETE FROM workflow_edges WHERE graph_id = ?1",
            params![graph.id],
        )?;
        tx.execute(
            "DELETE FROM workflow_nodes WHERE graph_id = ?1",
            params![graph.id],
        )?;
        for node in &graph.nodes {
            tx.execute(
                "INSERT INTO workflow_nodes (graph_id, id, kind, role, project_id, task_id, worktree_id, session_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    graph.id,
                    node.id,
                    workflow_node_kind(node.kind),
                    workflow_role(node.role),
                    node.project_id,
                    node.task_id,
                    node.worktree_id,
                    node.session_id
                ],
            )?;
        }
        for edge in &graph.edges {
            tx.execute(
                "INSERT INTO workflow_edges (graph_id, id, from_node_id, to_node_id, edge_type, direction_permission, requires_human_approval, authorized) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    graph.id,
                    edge.id,
                    edge.from_node_id,
                    edge.to_node_id,
                    workflow_edge_type(edge.edge_type),
                    direction_permission(edge.direction_permission),
                    edge.requires_human_approval,
                    edge.authorized
                ],
            )?;
        }
        insert_workflow_event(
            &tx,
            &WorkflowEvent {
                id: None,
                graph_id: graph.id.clone(),
                kind: "graph_upserted".into(),
                edge_id: None,
                from_node_id: None,
                to_node_id: Some(graph.current_node_id.clone()),
                session_id: graph.owner_session_id.clone(),
                created_at: now,
            },
        )?;
        let revision = bump_board_revision(&tx)?;
        ensure_workflow_snapshots_bounded(
            &tx,
            &binding.project_id,
            &binding.task_id,
            graph
                .nodes
                .iter()
                .map(|node| (node.session_id.as_str(), node.worktree_id.as_str())),
        )?;
        tx.commit()?;
        Ok(revision)
    }

    pub fn advance_workflow(
        &self,
        expected_revision: u64,
        binding: &WorkflowBinding,
        graph_id: &str,
        edge_id: &str,
    ) -> Result<u64, RepositoryError> {
        validate_workflow_binding(binding, expected_revision)?;
        validate_id(graph_id)?;
        validate_id(edge_id)?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| RepositoryError::Invalid("SQLite 连接不可用".into()))?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        require_expected_revision(&tx, expected_revision)?;
        let (project_id, task_id, current_node_id): (String, String, String) = tx
            .query_row(
                "SELECT project_id, task_id, current_node_id FROM workflow_graphs WHERE id = ?1",
                params![graph_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流图不存在".into()))?;
        if project_id != binding.project_id || task_id != binding.task_id {
            return Err(RepositoryError::Invalid(
                "工作流推进绑定与已保存图不一致".into(),
            ));
        }
        let (current_project, current_task, current_worktree, current_session): (
            String,
            String,
            String,
            String,
        ) = tx
            .query_row(
                "SELECT project_id, task_id, worktree_id, session_id FROM workflow_nodes WHERE graph_id = ?1 AND id = ?2",
                params![graph_id, current_node_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        if current_project != binding.project_id
            || current_task != binding.task_id
            || current_worktree != binding.worktree_id
            || current_session != binding.session_id
        {
            return Err(RepositoryError::Invalid(
                "当前节点不属于本次调用绑定的 Worktree/session".into(),
            ));
        }
        let edge = tx
            .query_row(
                "SELECT to_node_id, edge_type, direction_permission, requires_human_approval, authorized, from_node_id FROM workflow_edges WHERE graph_id = ?1 AND id = ?2",
                params![graph_id, edge_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, bool>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流边不存在".into()))?;
        if edge.5 != current_node_id {
            return Err(RepositoryError::Invalid("只能沿当前节点的出边推进".into()));
        }
        if !edge.4 {
            return Err(RepositoryError::Invalid("该工作流边未授权".into()));
        }
        if !valid_persisted_edge(&edge.1, &edge.2, edge.3) {
            return Err(RepositoryError::Invalid(
                "工作流边的方向权限与类型不匹配".into(),
            ));
        }
        if edge.3 {
            let human_approved: bool = tx.query_row(
                "SELECT human_approved FROM tasks WHERE id = ?1",
                params![task_id],
                |row| row.get(0),
            )?;
            if !human_approved {
                return Err(RepositoryError::HumanApprovalRequired);
            }
        }
        let now = now_millis();
        tx.execute(
            "UPDATE workflow_graphs SET current_node_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![edge.0, now, graph_id],
        )?;
        insert_workflow_event(
            &tx,
            &WorkflowEvent {
                id: None,
                graph_id: graph_id.into(),
                kind: "edge_advanced".into(),
                edge_id: Some(edge_id.into()),
                from_node_id: Some(current_node_id),
                to_node_id: Some(edge.0),
                session_id: binding.session_id.clone(),
                created_at: now,
            },
        )?;
        let revision = bump_board_revision(&tx)?;
        let bindings = {
            let mut statement = tx.prepare(
                "SELECT session_id, worktree_id FROM workflow_nodes WHERE graph_id = ?1",
            )?;
            statement
                .query_map(params![graph_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        ensure_workflow_snapshots_bounded(
            &tx,
            &project_id,
            &task_id,
            bindings
                .iter()
                .map(|(session, worktree)| (session.as_str(), worktree.as_str())),
        )?;
        tx.commit()?;
        Ok(revision)
    }
}

fn validate_workflow_read_binding(binding: &WorkflowReadBinding) -> Result<(), RepositoryError> {
    validate_id(&binding.project_id)?;
    validate_id(&binding.task_id)?;
    validate_id(&binding.worktree_id)?;
    validate_id(&binding.session_id)
}

fn validate_workflow_binding(
    binding: &WorkflowBinding,
    expected_revision: u64,
) -> Result<(), RepositoryError> {
    validate_id(&binding.project_id)?;
    validate_id(&binding.task_id)?;
    validate_id(&binding.worktree_id)?;
    validate_id(&binding.session_id)?;
    if binding.expected_revision != expected_revision {
        return Err(RepositoryError::StaleRevision);
    }
    Ok(())
}

fn validate_workflow_graph(graph: &WorkflowGraph) -> Result<(), RepositoryError> {
    validate_id(&graph.id)?;
    validate_id(&graph.project_id)?;
    validate_id(&graph.task_id)?;
    validate_id(&graph.worktree_id)?;
    validate_id(&graph.owner_session_id)?;
    validate_id(&graph.current_node_id)?;
    if graph.nodes.is_empty() || graph.nodes.len() > MAX_WORKFLOW_NODES {
        return Err(RepositoryError::Limit("工作流节点数必须为 1 到 64".into()));
    }
    if graph.edges.len() > MAX_WORKFLOW_EDGES {
        return Err(RepositoryError::Limit("工作流边数超过上限".into()));
    }
    let mut nodes = std::collections::HashMap::new();
    let mut node_bindings = HashSet::new();
    for node in &graph.nodes {
        validate_id(&node.id)?;
        validate_id(&node.project_id)?;
        validate_id(&node.task_id)?;
        validate_id(&node.worktree_id)?;
        validate_id(&node.session_id)?;
        if node.project_id != graph.project_id || node.task_id != graph.task_id {
            return Err(RepositoryError::Invalid(
                "节点不能跨项目或跨任务绑定".into(),
            ));
        }
        if nodes.insert(node.id.as_str(), node).is_some() {
            return Err(RepositoryError::Invalid("工作流节点标识重复".into()));
        }
        if !node_bindings.insert((node.session_id.as_str(), node.worktree_id.as_str())) {
            return Err(RepositoryError::Invalid(
                "同一 Worktree 不能在同一图中重复绑定 session".into(),
            ));
        }
    }
    if !nodes.contains_key(graph.current_node_id.as_str()) {
        return Err(RepositoryError::Invalid("当前节点不存在".into()));
    }
    if !nodes.values().any(|node| {
        node.session_id == graph.owner_session_id && node.worktree_id == graph.worktree_id
    }) {
        return Err(RepositoryError::Invalid(
            "工作流 ownerSessionId/worktreeId 必须绑定到图内节点".into(),
        ));
    }
    let mut edge_ids = HashSet::new();
    for edge in &graph.edges {
        validate_id(&edge.id)?;
        validate_id(&edge.from_node_id)?;
        validate_id(&edge.to_node_id)?;
        if !edge_ids.insert(edge.id.as_str()) {
            return Err(RepositoryError::Invalid("工作流边标识重复".into()));
        }
        let Some(from) = nodes.get(edge.from_node_id.as_str()) else {
            return Err(RepositoryError::Invalid("工作流边起点不存在".into()));
        };
        let Some(to) = nodes.get(edge.to_node_id.as_str()) else {
            return Err(RepositoryError::Invalid("工作流边终点无效".into()));
        };
        if edge.from_node_id == edge.to_node_id {
            return Err(RepositoryError::Invalid("工作流边不能指向自身".into()));
        }
        if !edge.authorized {
            return Err(RepositoryError::Invalid("工作流边未授权".into()));
        }
        let valid = match edge.edge_type {
            WorkflowEdgeType::Handoff => matches!(
                edge.direction_permission,
                DirectionPermission::Write | DirectionPermission::Coordinate
            ),
            WorkflowEdgeType::Parallel => {
                edge.direction_permission == DirectionPermission::Coordinate
            }
            WorkflowEdgeType::Merge => {
                edge.direction_permission == DirectionPermission::HumanGate
                    && edge.requires_human_approval
            }
            WorkflowEdgeType::ReviewLoop => {
                edge.direction_permission == DirectionPermission::ReadOnly
            }
        };
        if !valid {
            return Err(RepositoryError::Invalid(
                "工作流边类型与方向权限不匹配".into(),
            ));
        }
        if edge.direction_permission == DirectionPermission::Write
            && (from.role != WorkflowRole::Coder || to.role != WorkflowRole::Coder)
        {
            return Err(RepositoryError::Invalid(
                "Planner/Reviewer 只读节点不能获得写方向权限".into(),
            ));
        }
    }
    Ok(())
}

fn validate_workflow_storage(
    tx: &rusqlite::Transaction<'_>,
    binding: &WorkflowBinding,
    graph: &WorkflowGraph,
) -> Result<(), RepositoryError> {
    let task_project = tx
        .query_row(
            "SELECT project_id FROM tasks WHERE id = ?1",
            params![binding.task_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(|| RepositoryError::NotFound("工作流绑定的任务不存在".into()))?;
    if task_project != binding.project_id {
        return Err(RepositoryError::Invalid(
            "工作流绑定与任务所属项目不一致".into(),
        ));
    }
    let mut worktrees = HashSet::new();
    worktrees.insert(binding.worktree_id.as_str());
    worktrees.extend(graph.nodes.iter().map(|node| node.worktree_id.as_str()));
    for worktree_id in worktrees {
        let worktree = tx
            .query_row(
                "SELECT task_id, archived FROM worktrees WHERE id = ?1",
                params![worktree_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?
            .ok_or_else(|| RepositoryError::NotFound("工作流绑定的 Worktree 不存在".into()))?;
        if worktree.0 != binding.task_id || worktree.1 {
            return Err(RepositoryError::Invalid(
                "工作流节点只能绑定当前任务的活跃 Worktree".into(),
            ));
        }
    }
    Ok(())
}

fn valid_persisted_edge(edge_type: &str, permission: &str, requires_human: bool) -> bool {
    match (edge_type, permission) {
        ("handoff", "write")
        | ("handoff", "coordinate")
        | ("parallel", "coordinate")
        | ("review_loop", "read_only") => true,
        ("merge", "human_gate") => requires_human,
        _ => false,
    }
}

fn workflow_node_kind(kind: WorkflowNodeKind) -> &'static str {
    match kind {
        WorkflowNodeKind::Session => "session",
        WorkflowNodeKind::Bot => "bot",
    }
}

fn parse_workflow_node_kind(value: &str) -> Result<WorkflowNodeKind, RepositoryError> {
    match value {
        "session" => Ok(WorkflowNodeKind::Session),
        "bot" => Ok(WorkflowNodeKind::Bot),
        _ => Err(RepositoryError::Invalid("工作流节点类型无效".into())),
    }
}

fn workflow_role(role: WorkflowRole) -> &'static str {
    match role {
        WorkflowRole::Planner => "Planner",
        WorkflowRole::Coder => "Coder",
        WorkflowRole::Reviewer => "Reviewer",
    }
}

fn parse_workflow_role(value: &str) -> Result<WorkflowRole, RepositoryError> {
    match value {
        "Planner" => Ok(WorkflowRole::Planner),
        "Coder" => Ok(WorkflowRole::Coder),
        "Reviewer" => Ok(WorkflowRole::Reviewer),
        _ => Err(RepositoryError::Invalid("工作流节点角色无效".into())),
    }
}

fn workflow_edge_type(edge_type: WorkflowEdgeType) -> &'static str {
    match edge_type {
        WorkflowEdgeType::Handoff => "handoff",
        WorkflowEdgeType::Parallel => "parallel",
        WorkflowEdgeType::Merge => "merge",
        WorkflowEdgeType::ReviewLoop => "review_loop",
    }
}

fn parse_workflow_edge_type(value: &str) -> Result<WorkflowEdgeType, RepositoryError> {
    match value {
        "handoff" => Ok(WorkflowEdgeType::Handoff),
        "parallel" => Ok(WorkflowEdgeType::Parallel),
        "merge" => Ok(WorkflowEdgeType::Merge),
        "review_loop" => Ok(WorkflowEdgeType::ReviewLoop),
        _ => Err(RepositoryError::Invalid("工作流边类型无效".into())),
    }
}

fn direction_permission(permission: DirectionPermission) -> &'static str {
    match permission {
        DirectionPermission::ReadOnly => "read_only",
        DirectionPermission::Write => "write",
        DirectionPermission::Coordinate => "coordinate",
        DirectionPermission::HumanGate => "human_gate",
    }
}

fn parse_direction_permission(value: &str) -> Result<DirectionPermission, RepositoryError> {
    match value {
        "read_only" => Ok(DirectionPermission::ReadOnly),
        "write" => Ok(DirectionPermission::Write),
        "coordinate" => Ok(DirectionPermission::Coordinate),
        "human_gate" => Ok(DirectionPermission::HumanGate),
        _ => Err(RepositoryError::Invalid("边方向权限无效".into())),
    }
}

fn require_expected_revision(
    tx: &rusqlite::Transaction<'_>,
    expected_revision: u64,
) -> Result<(), RepositoryError> {
    let current = tx
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        .max(0) as u64;
    if current != expected_revision {
        Err(RepositoryError::StaleRevision)
    } else {
        Ok(())
    }
}

fn insert_workflow_event(
    tx: &rusqlite::Transaction<'_>,
    event: &WorkflowEvent,
) -> Result<i64, RepositoryError> {
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM workflow_events WHERE graph_id = ?1",
        params![event.graph_id],
        |row| row.get(0),
    )?;
    if count >= MAX_WORKFLOW_EVENTS as i64 {
        return Err(RepositoryError::Limit("工作流图事件已达到上限".into()));
    }
    tx.execute(
        "INSERT INTO workflow_events (graph_id, kind, edge_id, from_node_id, to_node_id, session_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            event.graph_id,
            event.kind,
            event.edge_id,
            event.from_node_id,
            event.to_node_id,
            event.session_id,
            event.created_at
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

fn read_workflow_snapshot(
    connection: &Connection,
    binding: &WorkflowReadBinding,
) -> Result<WorkflowSnapshot, RepositoryError> {
    let revision = connection
        .query_row(
            "SELECT value FROM repository_meta WHERE key = ?1",
            params![BOARD_REVISION_KEY],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        .max(0) as u64;
    let mut graph_stmt = connection.prepare(
        "SELECT DISTINCT g.id, g.project_id, g.task_id, g.worktree_id, g.owner_session_id, g.current_node_id FROM workflow_graphs g WHERE g.project_id = ?1 AND g.task_id = ?2 AND EXISTS (SELECT 1 FROM workflow_nodes n WHERE n.graph_id = g.id AND n.session_id = ?3 AND n.worktree_id = ?4) ORDER BY g.updated_at DESC, g.id LIMIT ?5",
    )?;
    let graph_rows = graph_stmt.query_map(
        params![
            binding.project_id,
            binding.task_id,
            binding.session_id,
            binding.worktree_id,
            MAX_WORKFLOW_GRAPHS as i64
        ],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        },
    )?;
    let mut graphs = Vec::new();
    for graph_row in graph_rows {
        let (id, project_id, task_id, worktree_id, owner_session_id, current_node_id) = graph_row?;
        let mut node_stmt = connection.prepare(
            "SELECT id, kind, role, project_id, task_id, worktree_id, session_id FROM workflow_nodes WHERE graph_id = ?1 ORDER BY id",
        )?;
        let nodes = node_stmt
            .query_map(params![&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })?
            .map(|row| {
                let (id, kind, role, project_id, task_id, worktree_id, session_id) = row?;
                Ok(WorkflowNode {
                    id,
                    kind: parse_workflow_node_kind(&kind)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    role: parse_workflow_role(&role).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    project_id,
                    task_id,
                    worktree_id,
                    session_id,
                })
            })
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        let mut edge_stmt = connection.prepare(
            "SELECT id, from_node_id, to_node_id, edge_type, direction_permission, requires_human_approval, authorized FROM workflow_edges WHERE graph_id = ?1 ORDER BY id",
        )?;
        let edges = edge_stmt
            .query_map(params![&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, bool>(6)?,
                ))
            })?
            .map(|row| {
                let (id, from, to, edge_type, permission, human, authorized) = row?;
                Ok(WorkflowEdge {
                    id,
                    from_node_id: from,
                    to_node_id: to,
                    edge_type: parse_workflow_edge_type(&edge_type)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    direction_permission: parse_direction_permission(&permission)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    requires_human_approval: human,
                    authorized,
                })
            })
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        let mut event_stmt = connection.prepare(
            "SELECT id, graph_id, kind, edge_id, from_node_id, to_node_id, session_id, created_at FROM workflow_events WHERE graph_id = ?1 ORDER BY id",
        )?;
        let events = event_stmt
            .query_map(params![&id], |row| {
                Ok(WorkflowEvent {
                    id: Some(row.get(0)?),
                    graph_id: row.get(1)?,
                    kind: row.get(2)?,
                    edge_id: row.get(3)?,
                    from_node_id: row.get(4)?,
                    to_node_id: row.get(5)?,
                    session_id: row.get(6)?,
                    created_at: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        graphs.push(WorkflowGraphState {
            graph: WorkflowGraph {
                id,
                project_id,
                task_id,
                worktree_id,
                owner_session_id,
                current_node_id,
                nodes,
                edges,
            },
            events,
        });
    }
    Ok(WorkflowSnapshot { revision, graphs })
}

fn ensure_workflow_snapshots_bounded<'a>(
    connection: &Connection,
    project_id: &str,
    task_id: &str,
    bindings: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<(), RepositoryError> {
    let bindings = bindings.collect::<HashSet<_>>();
    for (session_id, worktree_id) in bindings {
        let snapshot = read_workflow_snapshot(
            connection,
            &WorkflowReadBinding {
                project_id: project_id.to_string(),
                task_id: task_id.to_string(),
                worktree_id: worktree_id.to_string(),
                session_id: session_id.to_string(),
            },
        )?;
        ensure_workflow_snapshot_size(&snapshot)?;
    }
    Ok(())
}

fn ensure_workflow_snapshot_size(snapshot: &WorkflowSnapshot) -> Result<(), RepositoryError> {
    let bytes = serde_json::to_vec(snapshot)?;
    const RESPONSE_ENVELOPE_BYTES: usize = 4096;
    if bytes.len() > crate::limits::MAX_RPC_BYTES.saturating_sub(RESPONSE_ENVELOPE_BYTES) {
        return Err(RepositoryError::Limit("工作流快照超过 RPC 响应上限".into()));
    }
    Ok(())
}
