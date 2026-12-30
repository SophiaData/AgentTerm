use super::*;
use crate::workflow::{
    DirectionPermission, MAX_WORKFLOW_GRAPHS, WorkflowBinding, WorkflowEdge, WorkflowEdgeType,
    WorkflowGraph, WorkflowNode, WorkflowNodeKind, WorkflowReadBinding, WorkflowRole,
};
use std::fs;
fn repo(label: &str) -> (PathBuf, SqliteBoardRepository) {
    let dir = std::env::temp_dir().join(format!(
        "agentterm-core-{label}-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&dir).unwrap();
    let db = SqliteBoardRepository::open(dir.join(format!("{label}.sqlite"))).unwrap();
    (dir, db)
}
fn task(id: &str) -> BoardTask {
    BoardTask {
        id: id.into(),
        project_id: "project".into(),
        title: id.into(),
        source_system: None,
        source_task_id: None,
        source_description: None,
        source_url: None,
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Todo,
        max_review_rounds: 2,
        review_round: 0,
        human_approved: false,
        active_attempt_id: None,
        writer_lease_id: None,
        created_at: 1,
        updated_at: 1,
    }
}

fn workflow_graph(task_id: &str, worktree_id: &str) -> WorkflowGraph {
    WorkflowGraph {
        id: "graph-1".into(),
        project_id: "project".into(),
        task_id: task_id.into(),
        worktree_id: worktree_id.into(),
        owner_session_id: "session-1".into(),
        current_node_id: "coder".into(),
        nodes: vec![
            WorkflowNode {
                id: "coder".into(),
                kind: WorkflowNodeKind::Bot,
                role: WorkflowRole::Coder,
                project_id: "project".into(),
                task_id: task_id.into(),
                worktree_id: worktree_id.into(),
                session_id: "session-1".into(),
            },
            WorkflowNode {
                id: "reviewer".into(),
                kind: WorkflowNodeKind::Bot,
                role: WorkflowRole::Reviewer,
                project_id: "project".into(),
                task_id: task_id.into(),
                worktree_id: worktree_id.into(),
                session_id: "session-2".into(),
            },
            WorkflowNode {
                id: "merge".into(),
                kind: WorkflowNodeKind::Session,
                role: WorkflowRole::Coder,
                project_id: "project".into(),
                task_id: task_id.into(),
                worktree_id: worktree_id.into(),
                session_id: "session-3".into(),
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "review".into(),
                from_node_id: "coder".into(),
                to_node_id: "reviewer".into(),
                edge_type: WorkflowEdgeType::ReviewLoop,
                direction_permission: DirectionPermission::ReadOnly,
                requires_human_approval: false,
                authorized: true,
            },
            WorkflowEdge {
                id: "parallel".into(),
                from_node_id: "reviewer".into(),
                to_node_id: "merge".into(),
                edge_type: WorkflowEdgeType::Parallel,
                direction_permission: DirectionPermission::Coordinate,
                requires_human_approval: false,
                authorized: true,
            },
            WorkflowEdge {
                id: "merge".into(),
                from_node_id: "merge".into(),
                to_node_id: "coder".into(),
                edge_type: WorkflowEdgeType::Merge,
                direction_permission: DirectionPermission::HumanGate,
                requires_human_approval: true,
                authorized: true,
            },
        ],
    }
}

fn workflow_fixture(label: &str) -> (PathBuf, SqliteBoardRepository, WorkflowGraph) {
    let (dir, repo) = repo(label);
    repo.create_task(&task("task-1")).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "task-1".into(),
        path: "/tmp/workflow-w1".into(),
        branch: "workflow".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    (dir, repo, workflow_graph("task-1", "w1"))
}

fn workflow_binding(session_id: &str, expected_revision: u64) -> WorkflowBinding {
    WorkflowBinding {
        project_id: "project".into(),
        task_id: "task-1".into(),
        worktree_id: "w1".into(),
        session_id: session_id.into(),
        expected_revision,
    }
}

#[test]
fn workflow_graph_advances_replays_and_requires_human_merge_approval() {
    let (_dir, repo, graph) = workflow_fixture("workflow-replay");
    assert_eq!(
        repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph)
            .unwrap(),
        3
    );
    assert!(matches!(
        repo.advance_workflow(2, &workflow_binding("session-1", 2), "graph-1", "review"),
        Err(RepositoryError::StaleRevision)
    ));
    repo.advance_workflow(3, &workflow_binding("session-1", 3), "graph-1", "review")
        .unwrap();
    assert!(matches!(
        repo.upsert_workflow(4, &workflow_binding("session-1", 4), &graph),
        Err(RepositoryError::Conflict(message)) if message.contains("不能改写")
    ));
    let revision = repo
        .advance_workflow(4, &workflow_binding("session-2", 4), "graph-1", "parallel")
        .unwrap();
    assert_eq!(revision, 5);
    assert!(matches!(
        repo.advance_workflow(5, &workflow_binding("session-3", 5), "graph-1", "merge"),
        Err(RepositoryError::HumanApprovalRequired)
    ));
    {
        let connection = repo.connection.lock().unwrap();
        connection
            .execute(
                "UPDATE tasks SET human_approved = 1, status = 'Done' WHERE id = 'task-1'",
                [],
            )
            .unwrap();
    }
    assert_eq!(
        repo.advance_workflow(5, &workflow_binding("session-3", 5), "graph-1", "merge")
            .unwrap(),
        6
    );
    let snapshot = repo
        .workflow_snapshot(&WorkflowReadBinding {
            project_id: "project".into(),
            task_id: "task-1".into(),
            worktree_id: "w1".into(),
            session_id: "session-3".into(),
        })
        .unwrap();
    assert_eq!(snapshot.revision, 6);
    assert_eq!(snapshot.graphs[0].graph.current_node_id, "coder");
    assert_eq!(snapshot.graphs[0].events.len(), 4);
    assert_eq!(
        snapshot.graphs[0].events[3].edge_id.as_deref(),
        Some("merge")
    );
}

#[test]
fn workflow_rejects_unauthorized_edges_and_cross_project_bindings() {
    let (_dir, repo, mut graph) = workflow_fixture("workflow-deny");
    graph.edges[0].authorized = false;
    assert!(matches!(
        repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
        Err(RepositoryError::Invalid(message)) if message.contains("未授权")
    ));
    graph.edges[0].authorized = true;
    let mut cross_project = workflow_binding("session-1", 2);
    cross_project.project_id = "other-project".into();
    assert!(matches!(
        repo.upsert_workflow(2, &cross_project, &graph),
        Err(RepositoryError::Invalid(message)) if message.contains("同一 project")
    ));
    assert_eq!(repo.board_revision().unwrap(), 2);
}

#[test]
fn planner_handoff_is_coordinate_only_and_cannot_take_write_permission() {
    let (_dir, repo, mut graph) = workflow_fixture("workflow-planner-handoff");
    graph.current_node_id = "planner".into();
    graph.nodes[0].id = "planner".into();
    graph.nodes[0].role = WorkflowRole::Planner;
    graph.nodes[1].role = WorkflowRole::Coder;
    graph.edges[0].from_node_id = "planner".into();
    graph.edges[0].edge_type = WorkflowEdgeType::Handoff;
    graph.edges[0].direction_permission = DirectionPermission::Write;
    graph.edges[2].to_node_id = "planner".into();

    assert!(matches!(
        repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
        Err(RepositoryError::Invalid(message)) if message.contains("只读")
    ));

    graph.edges[0].direction_permission = DirectionPermission::Coordinate;
    assert_eq!(
        repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph)
            .unwrap(),
        3
    );
}

#[test]
fn workflow_rejects_duplicate_session_worktree_node_bindings() {
    let (_dir, repo, mut graph) = workflow_fixture("workflow-duplicate-node-binding");
    let mut duplicate = graph.nodes[1].clone();
    duplicate.id = "reviewer-duplicate".into();
    graph.nodes.push(duplicate);
    assert!(matches!(
        repo.upsert_workflow(2, &workflow_binding("session-1", 2), &graph),
        Err(RepositoryError::Invalid(message)) if message.contains("重复绑定")
    ));
    assert_eq!(repo.board_revision().unwrap(), 2);
}

#[test]
fn workflow_rejects_more_than_the_global_graph_limit() {
    let (_dir, repo, mut graph) = workflow_fixture("workflow-graph-limit");
    for index in 0..MAX_WORKFLOW_GRAPHS {
        graph.id = format!("graph-{index}");
        let revision = 2 + index as u64;
        assert_eq!(
            repo.upsert_workflow(revision, &workflow_binding("session-1", revision), &graph)
                .unwrap(),
            revision + 1
        );
    }
    graph.id = "graph-over-limit".into();
    let revision = 2 + MAX_WORKFLOW_GRAPHS as u64;
    assert!(matches!(
        repo.upsert_workflow(
            revision,
            &workflow_binding("session-1", revision),
            &graph
        ),
        Err(RepositoryError::Limit(message)) if message.contains("数量")
    ));
    assert_eq!(repo.board_revision().unwrap(), revision);
}

#[test]
fn sqlite_uses_wal_and_schema_tables() {
    let (_dir, repo) = repo("wal");
    let snapshot = repo.snapshot().unwrap();
    assert_eq!(snapshot.schema_version, SCHEMA_VERSION as u32);
    let connection = repo.connection.lock().unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap()
            .to_lowercase(),
        "wal"
    );
}
#[test]
fn board_revision_increments_only_for_successful_mutations() {
    let (_dir, repo) = repo("revision");
    assert_eq!(repo.board_revision().unwrap(), 0);
    repo.create_task(&task("t1")).unwrap();
    assert_eq!(repo.board_revision().unwrap(), 1);
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "t1".into(),
        path: "/tmp/w1".into(),
        branch: "main".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    assert_eq!(repo.board_revision().unwrap(), 2);
    repo.acquire_writer_lease("w1", "lease-1").unwrap();
    assert_eq!(repo.board_revision().unwrap(), 3);
    assert!(matches!(
        repo.acquire_writer_lease("w1", "lease-2"),
        Err(RepositoryError::LeaseConflict)
    ));
    assert_eq!(repo.board_revision().unwrap(), 3);
    let database = repo.path().to_path_buf();
    drop(repo);
    assert_eq!(
        SqliteBoardRepository::open(database)
            .unwrap()
            .board_revision()
            .unwrap(),
        3
    );
}
#[test]
fn parallel_worktrees_allow_one_lease_each_and_reject_second_writer() {
    let (_dir, repo) = repo("leases");
    repo.create_task(&task("t1")).unwrap();
    for id in ["w1", "w2"] {
        repo.attach_worktree(&WorktreeRecord {
            id: id.into(),
            task_id: "t1".into(),
            path: format!("/tmp/{id}"),
            branch: id.into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    }
    repo.acquire_writer_lease("w1", "lease-a").unwrap();
    assert!(matches!(
        repo.acquire_writer_lease("w1", "lease-b"),
        Err(RepositoryError::LeaseConflict)
    ));
    repo.acquire_writer_lease("w2", "lease-b").unwrap();
    let snapshot = repo.snapshot().unwrap();
    assert_eq!(snapshot.tasks[0].writer_lease_id, None);
    assert_eq!(
        snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == "w1")
            .and_then(|worktree| worktree.writer_lease_id.as_deref()),
        Some("lease-a")
    );
    assert_eq!(
        snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == "w2")
            .and_then(|worktree| worktree.writer_lease_id.as_deref()),
        Some("lease-b")
    );
    repo.release_writer_lease("w1", "lease-a").unwrap();
    assert_eq!(
        repo.snapshot()
            .unwrap()
            .worktrees
            .iter()
            .find(|worktree| worktree.id == "w2")
            .and_then(|worktree| worktree.writer_lease_id.as_deref()),
        Some("lease-b")
    );
}
#[test]
fn reviewer_is_read_only_and_human_approval_is_required_for_done() {
    let (_dir, repo) = repo("review");
    let mut task = task("t1");
    task.status = BoardStatus::InProgress;
    repo.create_task(&task).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "t1".into(),
        path: "/tmp/w1".into(),
        branch: "review".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    let comment = ReviewComment {
        id: None,
        task_id: "t1".into(),
        worktree_id: "w1".into(),
        attempt_id: None,
        file_path: "src/lib.rs".into(),
        line: 4,
        side: "new".into(),
        body: "请补测试".into(),
        author_role: AttemptRole::Reviewer,
        created_at: 2,
    };
    let reviewer = AttemptRecord {
        id: "reviewer-1".into(),
        task_id: "t1".into(),
        worktree_id: "w1".into(),
        role: AttemptRole::Reviewer,
        status: AttemptStatus::Running,
        session_id: None,
        summary: "评审".into(),
        started_at: 2,
        ended_at: None,
    };
    assert!(matches!(
        repo.start_attempt(&reviewer, Some("lease")),
        Err(RepositoryError::ReadOnlyRole)
    ));
    assert!(repo.human_finalize_done("t1", 2).is_err());
    repo.start_attempt(&reviewer, None).unwrap();
    repo.add_review_comment(&comment).unwrap();
    repo.reviewer_decision("t1", true, "通过结构化评审", 3)
        .unwrap();
    repo.human_finalize_done("t1", 4).unwrap();
    assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
}
#[test]
fn failed_review_hits_blocked_after_max_rounds_then_can_be_reopened() {
    let (_dir, repo) = repo("rounds");
    let mut task = task("t1");
    task.status = BoardStatus::InProgress;
    repo.create_task(&task).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "t1".into(),
        path: "/tmp/w1".into(),
        branch: "main".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    for id in ["reviewer-1", "reviewer-2"] {
        repo.start_attempt(
            &AttemptRecord {
                id: id.into(),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Reviewer,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "评审".into(),
                started_at: 2,
                ended_at: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(
            repo.reviewer_decision("t1", false, "打回", 2).unwrap(),
            if id == "reviewer-1" {
                BoardStatus::InProgress
            } else {
                BoardStatus::Blocked
            }
        );
    }
    repo.human_finalize_done("t1", 4).unwrap();
    assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
}
#[test]
fn coder_reviewer_fix_review_loop_is_bounded_and_requires_human_finalize() {
    let (_dir, repo) = repo("review-loop");
    let mut task = task("t1");
    task.max_review_rounds = 2;
    repo.create_task(&task).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "t1".into(),
        path: "/tmp/w1".into(),
        branch: "review-loop".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    repo.acquire_writer_lease("w1", "lease-1").unwrap();
    for id in ["coder-1", "coder-2"] {
        repo.start_attempt(
            &AttemptRecord {
                id: id.into(),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Coder,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "编码自测".into(),
                started_at: 1,
                ended_at: None,
            },
            Some("lease-1"),
        )
        .unwrap();
        repo.start_attempt(
            &AttemptRecord {
                id: format!("reviewer-{id}"),
                task_id: "t1".into(),
                worktree_id: "w1".into(),
                role: AttemptRole::Reviewer,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "异构评审".into(),
                started_at: 2,
                ended_at: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(
            repo.reviewer_decision("t1", false, "异构 Reviewer 打回", 3)
                .unwrap(),
            if id == "coder-1" {
                BoardStatus::InProgress
            } else {
                BoardStatus::Blocked
            }
        );
    }
    repo.human_finalize_done("t1", 4).unwrap();
    assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
}
#[test]
fn steer_requires_writer_lease_and_is_bounded_event() {
    let (_dir, repo) = repo("steer");
    repo.create_task(&task("t1")).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "t1".into(),
        path: "/tmp/w1".into(),
        branch: "main".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    repo.acquire_writer_lease("w1", "lease").unwrap();
    repo.start_attempt(
        &AttemptRecord {
            id: "a1".into(),
            task_id: "t1".into(),
            worktree_id: "w1".into(),
            role: AttemptRole::Coder,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "编码".into(),
            started_at: 1,
            ended_at: None,
        },
        Some("lease"),
    )
    .unwrap();
    assert!(repo.steer("t1", "w1", "a1", "other", "修正", 2).is_err());
    repo.steer("t1", "w1", "a1", "lease", "修正", 2).unwrap();
    assert_eq!(repo.snapshot().unwrap().task_events.len(), 1);
}
#[test]
fn steer_rejects_non_coder_attempt_and_mismatched_worktree() {
    let (_dir, repo) = repo("steer-boundary");
    repo.create_task(&task("t1")).unwrap();
    for id in ["w1", "w2"] {
        repo.attach_worktree(&WorktreeRecord {
            id: id.into(),
            task_id: "t1".into(),
            path: format!("/tmp/{id}"),
            branch: id.into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    }
    repo.acquire_writer_lease("w1", "lease-1").unwrap();
    repo.start_attempt(
        &AttemptRecord {
            id: "coder".into(),
            task_id: "t1".into(),
            worktree_id: "w1".into(),
            role: AttemptRole::Coder,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "编码".into(),
            started_at: 1,
            ended_at: None,
        },
        Some("lease-1"),
    )
    .unwrap();
    repo.start_attempt(
        &AttemptRecord {
            id: "reviewer".into(),
            task_id: "t1".into(),
            worktree_id: "w1".into(),
            role: AttemptRole::Reviewer,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "评审".into(),
            started_at: 2,
            ended_at: None,
        },
        None,
    )
    .unwrap();
    assert!(matches!(
        repo.steer("t1", "w1", "reviewer", "lease-1", "修正", 3),
        Err(RepositoryError::Invalid(_))
    ));

    repo.acquire_writer_lease("w2", "lease-2").unwrap();
    assert!(matches!(
        repo.steer("t1", "w2", "coder", "lease-2", "修正", 3),
        Err(RepositoryError::Invalid(_))
    ));
}
#[test]
fn reviewer_decision_requires_in_review_and_rejects_terminal_tasks() {
    let (_dir, repo) = repo("state-machine");
    for (id, status) in [
        ("todo", BoardStatus::Todo),
        ("done", BoardStatus::Done),
        ("in-progress", BoardStatus::InProgress),
    ] {
        let mut record = task(id);
        record.status = status;
        repo.create_task(&record).unwrap();
        assert!(repo.reviewer_decision(id, true, "通过", 2).is_err());
        assert_eq!(
            repo.snapshot()
                .unwrap()
                .tasks
                .iter()
                .find(|item| item.id == id)
                .unwrap()
                .status,
            status
        );
    }
}
#[test]
fn reviewer_and_human_events_obey_the_per_task_limit() {
    let (_dir, repo) = repo("event-limit");
    let mut review_task = task("review");
    review_task.status = BoardStatus::InProgress;
    repo.create_task(&review_task).unwrap();
    repo.attach_worktree(&WorktreeRecord {
        id: "w1".into(),
        task_id: "review".into(),
        path: "/tmp/w1".into(),
        branch: "main".into(),
        writer_lease_id: None,
        archived: false,
    })
    .unwrap();
    repo.start_attempt(
        &AttemptRecord {
            id: "reviewer".into(),
            task_id: "review".into(),
            worktree_id: "w1".into(),
            role: AttemptRole::Reviewer,
            status: AttemptStatus::Running,
            session_id: None,
            summary: "评审".into(),
            started_at: 1,
            ended_at: None,
        },
        None,
    )
    .unwrap();
    for index in 0..MAX_EVENTS_PER_TASK {
        repo.append_event(&TaskEvent {
            id: None,
            task_id: "review".into(),
            worktree_id: None,
            attempt_id: None,
            kind: "Progress".into(),
            payload: index.to_string(),
            created_at: index as u64,
        })
        .unwrap();
    }
    assert!(matches!(
        repo.reviewer_decision("review", true, "通过", 300),
        Err(RepositoryError::Limit(_))
    ));
    assert_eq!(
        repo.snapshot().unwrap().tasks[0].status,
        BoardStatus::InReview
    );

    let mut human_task = task("human");
    human_task.status = BoardStatus::InReview;
    repo.create_task(&human_task).unwrap();
    for index in 0..MAX_EVENTS_PER_TASK {
        repo.append_event(&TaskEvent {
            id: None,
            task_id: "human".into(),
            worktree_id: None,
            attempt_id: None,
            kind: "Progress".into(),
            payload: index.to_string(),
            created_at: index as u64,
        })
        .unwrap();
    }
    assert!(matches!(
        repo.human_finalize_done("human", 300),
        Err(RepositoryError::Limit(_))
    ));
    let saved = repo
        .snapshot()
        .unwrap()
        .tasks
        .into_iter()
        .find(|item| item.id == "human")
        .unwrap();
    assert_eq!(saved.status, BoardStatus::InReview);
    assert!(!saved.human_approved);
}
#[test]
fn migration_is_one_transaction_and_archives_read_only_json() {
    let (dir, repo) = repo("migration");
    let legacy = dir.join("legacy.json");
    fs::write(
        &legacy,
        r#"{"tasks":[{"id":"legacy-1","projectId":"p1","title":"旧任务"}]}"#,
    )
    .unwrap();
    let report = repo.migrate_legacy_json(&legacy).unwrap();
    assert!(report.migrated);
    assert_eq!(report.tasks, 1);
    assert!(
        fs::metadata(report.archive_path.unwrap())
            .unwrap()
            .permissions()
            .readonly()
    );
    assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
    assert!(!repo.migrate_legacy_json(&legacy).unwrap().migrated);
}
#[test]
fn empty_snapshot_migration_is_a_successful_noop() {
    let (dir, repo) = repo("migration-empty");
    let legacy = dir.join("empty.json");
    fs::write(&legacy, r#"{"tasks":[]}"#).unwrap();
    let report = repo.migrate_legacy_json(&legacy).unwrap();
    assert!(report.migrated);
    assert_eq!(report.tasks, 0);
    assert!(repo.snapshot().unwrap().tasks.is_empty());
    assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
}
#[test]
fn migration_imports_worktrees_attempts_events_and_comments_in_one_readback() {
    let (dir, repo) = repo("migration-relations");
    let legacy = dir.join("legacy.json");
    fs::write(
        &legacy,
        r#"{"tasks":[{"id":"t1","projectId":"p1","title":"旧任务","worktrees":[{"id":"w1","path":"C:/w1","branch":"legacy"}],"attempts":[{"id":"a1","worktreeId":"w1","role":"Coder","status":"Reported","summary":"完成"}],"taskEvents":[{"kind":"CoderReport","payload":"ok"}],"reviewComments":[{"worktreeId":"w1","filePath":"src/lib.rs","line":4,"body":"请补测试","authorRole":"Reviewer"}]}]}"#,
    )
    .unwrap();
    let report = repo.migrate_legacy_json(&legacy).unwrap();
    assert_eq!(
        (
            report.tasks,
            report.worktrees,
            report.attempts,
            report.task_events,
            report.review_comments
        ),
        (1, 1, 1, 1, 1)
    );
    let snapshot = repo.snapshot().unwrap();
    assert_eq!(snapshot.worktrees.len(), 1);
    assert_eq!(snapshot.attempts.len(), 1);
    assert_eq!(snapshot.task_events.len(), 1);
    assert_eq!(snapshot.review_comments.len(), 1);
    assert!(fs::metadata(&legacy).unwrap().permissions().readonly());
}
#[test]
fn corrupt_json_rolls_back_without_creating_tasks() {
    let (dir, repo) = repo("corrupt");
    let legacy = dir.join("legacy.json");
    fs::write(&legacy, b"{broken").unwrap();
    assert!(repo.migrate_legacy_json(&legacy).is_err());
    assert!(repo.snapshot().unwrap().tasks.is_empty());
}
#[test]
fn invalid_later_record_rolls_back_the_whole_migration_transaction() {
    let (dir, repo) = repo("migration-rollback");
    let legacy = dir.join("invalid-relation.json");
    fs::write(
        &legacy,
        r#"{"tasks":[{"id":"t1","projectId":"p1","title":"先插入"}],"worktrees":[{"id":"w1","taskId":"missing","path":"/tmp/w1"}]}"#,
    )
    .unwrap();
    assert!(repo.migrate_legacy_json(&legacy).is_err());
    assert!(repo.snapshot().unwrap().tasks.is_empty());
}
#[cfg(unix)]
#[test]
fn migration_rejects_a_symlink_before_reading_it() {
    use std::os::unix::fs::symlink;

    let (dir, repo) = repo("migration-link");
    let target = dir.join("target.json");
    let link = dir.join("link.json");
    fs::write(&target, r#"{"tasks":[]}"#).unwrap();
    symlink(&target, &link).unwrap();
    let error = repo.migrate_legacy_json(&link).unwrap_err().to_string();
    assert!(error.contains("不能是链接"), "{error}");
    assert!(!fs::metadata(&target).unwrap().permissions().readonly());
}
#[test]
fn explicit_export_is_json_and_does_not_overwrite() {
    let (dir, repo) = repo("export");
    repo.create_task(&task("t1")).unwrap();
    let output = dir.join("export.json");
    repo.export_json(&output).unwrap();
    assert!(serde_json::from_slice::<serde_json::Value>(&fs::read(&output).unwrap()).is_ok());
    assert!(repo.export_json(&output).is_err());
}
#[test]
fn role_context_is_read_only_and_bounded_to_project_root() {
    let (dir, _repo) = repo("role-context");
    fs::write(dir.join("SOUL.md"), "review only").unwrap();
    fs::write(dir.join("MEMORY.md"), "project memory").unwrap();
    let context = SqliteBoardRepository::read_role_context(&dir).unwrap();
    assert_eq!(context.soul.as_deref(), Some("review only"));
    assert_eq!(context.memory.as_deref(), Some("project memory"));
}
#[test]
fn role_context_read_is_limited_before_allocating_unbounded_content() {
    let (dir, _repo) = repo("role-limit");
    fs::write(dir.join("SOUL.md"), vec![b'a'; MAX_ROLE_CONTEXT_BYTES + 1]).unwrap();
    assert!(matches!(
        SqliteBoardRepository::read_role_context(&dir),
        Err(RepositoryError::Limit(_))
    ));
}

#[test]
fn assignment_survives_restart_without_changing_approval_or_lease() {
    let (_dir, repo) = repo("assignment");
    let original = task("assigned");
    repo.create_task(&original).unwrap();
    let initial = repo.board_revision().unwrap();
    let agent = TaskAssignee {
        kind: AssigneeKind::Agent,
        name: "Codex".into(),
    };
    let update = |project: &str, name: &str| {
        repo.update_task_assignment(
            "assigned",
            project,
            TaskPriority::Urgent,
            Some(&TaskAssignee {
                kind: AssigneeKind::Agent,
                name: name.into(),
            }),
            None,
        )
    };
    assert!(update("unrelated", "Codex").is_err());
    assert!(update("project", "  ").is_err());
    assert!(update("project", "two\nlines").is_err());
    assert!(update("project", &"a".repeat(121)).is_err());
    assert_eq!(repo.board_revision().unwrap(), initial);
    update("project", "Codex").unwrap();
    update("project", "Codex").unwrap();
    assert_eq!(repo.board_revision().unwrap(), initial + 1);
    let db = repo.path().to_owned();
    drop(repo);
    let reopened = SqliteBoardRepository::open(db).unwrap();
    let snapshot = reopened.snapshot().unwrap();
    let saved = &snapshot.tasks[0];
    assert_eq!(saved.assignee.as_ref(), Some(&agent));
    assert_eq!(saved.priority, TaskPriority::Urgent);
    assert_eq!(saved.status, original.status);
    assert_eq!(saved.human_approved, original.human_approved);
    assert_eq!(saved.writer_lease_id, original.writer_lease_id);
    assert_eq!(snapshot.task_events.len(), 1);
    assert_eq!(snapshot.task_events[0].kind, "TaskAssignmentUpdated");
    reopened
        .update_task_assignment("assigned", "project", TaskPriority::Normal, None, None)
        .unwrap();
    let saved = reopened.snapshot().unwrap();
    assert_eq!(saved.tasks[0].assignee, None);
    assert_eq!(saved.tasks[0].priority, TaskPriority::Normal);
}

#[test]
fn task_dependencies_reject_cycles_and_other_projects_and_survive_restart() {
    let (_directory, repo) = repo("dependencies");
    for id in ["a", "b", "c"] {
        repo.create_task(&task(id)).unwrap();
    }
    let mut outside = task("outside");
    outside.project_id = "other".into();
    repo.create_task(&outside).unwrap();
    let set = |id: &str, ids: &[&str]| {
        let values: Vec<_> = ids.iter().map(|id| (*id).to_owned()).collect();
        repo.update_task_assignment(id, "project", TaskPriority::Normal, None, Some(&values))
    };
    set("b", &["a"]).unwrap();
    set("c", &["b"]).unwrap();
    let revision = repo.board_revision().unwrap();
    assert!(set("a", &["c"]).is_err());
    assert!(set("c", &["outside"]).is_err());
    assert!(set("c", &["c"]).is_err());
    assert!(set("c", &["b", "b"]).is_err());
    assert_eq!(repo.board_revision().unwrap(), revision);
    assert!(repo.check_task_dependencies("a").is_ok());
    assert!(repo.check_task_dependencies("b").is_err());
    let path = repo.path().to_owned();
    drop(repo);
    let reopened = SqliteBoardRepository::open(path).unwrap();
    assert_eq!(
        reopened.snapshot().unwrap().task_dependencies["c"],
        vec!["b".to_owned()]
    );
    reopened
        .update_task_assignment("c", "project", TaskPriority::Normal, None, Some(&[]))
        .unwrap();
    assert!(reopened.check_task_dependencies("c").is_ok());
    assert!(
        !reopened
            .snapshot()
            .unwrap()
            .task_dependencies
            .contains_key("c")
    );
}

#[test]
fn imported_task_preserves_source_identity_and_is_idempotent() {
    let (_dir, repo) = repo("source-import");
    let mut imported = task("task-source");
    imported.source_system = Some("teambition".into());
    imported.source_task_id = Some("tb-42".into());
    imported.source_description = Some("只读异常排查".into());
    imported.source_url = Some("https://example.invalid/task/tb-42".into());
    assert_eq!(
        repo.create_task_if_absent(&imported).unwrap(),
        "task-source"
    );
    let revision = repo.board_revision().unwrap();
    imported.id = "different-local-id".into();
    assert_eq!(
        repo.create_task_if_absent(&imported).unwrap(),
        "task-source"
    );
    imported.project_id = "other-project".into();
    assert!(matches!(
        repo.create_task_if_absent(&imported),
        Err(RepositoryError::Conflict(_))
    ));
    assert_eq!(repo.board_revision().unwrap(), revision);
    let stored = repo.snapshot().unwrap().tasks.into_iter().next().unwrap();
    assert_eq!(stored.source_system.as_deref(), Some("teambition"));
    assert_eq!(stored.source_task_id.as_deref(), Some("tb-42"));
    assert_eq!(stored.source_description.as_deref(), Some("只读异常排查"));
    assert_eq!(
        stored.source_url.as_deref(),
        Some("https://example.invalid/task/tb-42")
    );
}

#[test]
fn source_columns_upgrade_version_two_without_losing_tasks() {
    let (_dir, repo) = repo("source-migration");
    repo.create_task(&task("existing")).unwrap();
    let path = repo.path().to_path_buf();
    drop(repo);
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP INDEX tasks_source_identity_idx;
             ALTER TABLE tasks DROP COLUMN source_system;
             ALTER TABLE tasks DROP COLUMN source_task_id;
             ALTER TABLE tasks DROP COLUMN source_description;
             ALTER TABLE tasks DROP COLUMN source_url;
             ALTER TABLE tasks DROP COLUMN priority;
             ALTER TABLE tasks DROP COLUMN assignee;
             UPDATE repository_meta SET value = 2 WHERE key = 'schema_version';",
            )
            .unwrap();
    }
    let reopened = SqliteBoardRepository::open(&path).unwrap();
    let snapshot = reopened.snapshot().unwrap();
    assert_eq!(snapshot.schema_version, SCHEMA_VERSION as u32);
    assert_eq!(snapshot.tasks, vec![task("existing")]);
    let mut imported = task("imported");
    imported.source_system = Some("teambition".into());
    imported.source_task_id = Some("org/project/task".into());
    assert_eq!(
        reopened.create_task_if_absent(&imported).unwrap(),
        "imported"
    );
}

#[test]
fn board_snapshot_accepts_legacy_json_without_workflow_admission() {
    let (_dir, repo) = repo("legacy-workflow-admission");
    let mut value = serde_json::to_value(repo.snapshot().unwrap()).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .remove("workflowAdmission")
        .unwrap();

    let legacy: BoardSnapshot = serde_json::from_value(value).unwrap();
    assert_eq!(legacy.workflow_admission, None);
}
