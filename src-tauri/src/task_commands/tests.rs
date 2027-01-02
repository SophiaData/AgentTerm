use super::{
    ExternalOperationContext, ExternalOperationInput, ExternalReceiptInput,
    ExternalReceiptReconciliationInput, PlanInput, TaskHistoryArtifactState,
    TaskHistoryEvidenceState, TaskHistoryManualDecisionState, TaskLedgerState,
};
use crate::projects::ProjectStore;
use crate::sessions::{SessionInfo, SessionManager};
use crate::task_dispatch::{ActiveDispatch, validate_controlled_dispatch};
use crate::task_document::{
    AttemptEvent, AttemptState, AuthorizationRecord, DiagnosticReportInput, Document,
    DocumentStore, EVIDENCE_CHECKER_VERSION, ExternalReceipt, MANUAL_VERIFIED_FAILED,
    MANUAL_VERIFIED_SUCCEEDED, ManualDecisionKind, ProcessIdentity, SessionLink, Step,
    StopEvidence, TEAM_EVIDENCE_CHECKER_VERSION, TaskPlan, TeamRecord,
};
use crate::task_ledger::{ActiveTask, Ledger, Phase, Snapshot};
use crate::task_relay::{Cli, Plan as RelayPlan, Ticket};
use agentterm_core::automation::{
    ManagedCli, ParallelWorkflowAssignment, ParallelWorkflowDispatch, WorkflowBudgets,
    WorkflowDispatch,
};
use agentterm_core::repository::{BoardStatus, BoardTask, SqliteBoardRepository, WorktreeRecord};
use std::io::Write;

#[test]
fn restarted_backend_marks_existing_owner_as_needing_recovery() {
    let state = TaskLedgerState::default();
    let result = state.view(Snapshot {
        revision: 1,
        generation: 1,
        active: Some(ActiveTask {
            task_id: "task-1".to_string(),
            project_id: "project-1".to_string(),
            owner_id: "previous-process".to_string(),
            phase: Phase::Reserved,
        }),
    });
    assert!(result.active.unwrap().recovery_required);
}

#[test]
fn backend_cannot_be_rebound_by_another_window() {
    let state = TaskLedgerState::default();
    let path = std::env::temp_dir().join(format!("agentterm-config-test-{}.log", state.owner_id));
    state.configure(path.clone()).unwrap();
    assert!(state.configure(path).is_err());
}

#[test]
fn missing_directory_is_not_created() {
    let state = TaskLedgerState::default();
    let root = std::env::temp_dir().join(format!("agentterm-missing-{}", state.owner_id));
    assert!(state.configure(root.join("ledger.log")).is_err());
    assert!(!root.exists());
}

#[test]
fn unregistered_project_cannot_claim_a_task() {
    let state = TaskLedgerState::default();
    assert_eq!(
        state
            .claim(&ProjectStore::default(), "task", "unknown")
            .unwrap_err(),
        "项目未登记，请先选择已有项目"
    );
}
static WORKBENCH_FIXTURE_SEQUENCE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Removes a test workbench directory when the test ends, even on panic.
struct WorkbenchFixture(std::path::PathBuf);

impl Drop for WorkbenchFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn configured() -> (WorkbenchFixture, TaskLedgerState, ProjectStore, String) {
    let state = TaskLedgerState::default();
    let root = std::env::temp_dir().canonicalize().unwrap();
    // `owner_id` is only pid + nanoseconds: two fixtures created in the same
    // clock tick would share one ledger path and see a spurious LockUnavailable.
    // The process-wide sequence keeps every fixture directory unique.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let directory = root.join(format!(
        "workbench-command-{}-{}-{}",
        std::process::id(),
        nonce,
        WORKBENCH_FIXTURE_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&directory).unwrap();
    state.configure(directory.join("ledger.log")).unwrap();
    state.ledger().unwrap().initialize().unwrap();
    let projects = ProjectStore::default();
    let project = projects.add(&directory.to_string_lossy()).unwrap();
    (WorkbenchFixture(directory), state, projects, project.id)
}

fn diagnostic_evidence(status: &str, total_rows: Option<u64>) -> crate::data_mcp::QueryEvidence {
    let content = format!(
        r#"{{"queriedAt":"2026-12-30T09:00:00Z","engine":"maxcompute","scope":"dwd.orders dt=20261230","sqlSha256":"{}","jobCode":"job-command-1","status":"{status}","totalRows":{rows},"totalChars":{chars},"resultSha256":{digest},"error":{error}}}"#,
        "a".repeat(64),
        rows = total_rows.map_or("null".into(), |value| value.to_string()),
        chars = total_rows.map_or("null".into(), |_| "120".to_string()),
        digest = if total_rows.is_some() {
            format!("\"{}\"", "b".repeat(64))
        } else {
            "null".into()
        },
        error = if status == "RUNNING" || status == "SUCCESS" {
            "null"
        } else {
            "\"查询失败\""
        }
    );
    serde_json::from_str(&content).unwrap()
}

fn input(project: String) -> PlanInput {
    PlanInput {
        project_id: project,
        goal: "检查草稿".into(),
        owner: "owner".into(),
        scope: "local".into(),
        output_dir: ".".into(),
    }
}
fn source_task(project_id: &str, task_id: &str) -> BoardTask {
    BoardTask {
        id: task_id.into(),
        project_id: project_id.into(),
        title: "排查昨日订单下降".into(),
        source_system: Some("teambition".into()),
        source_task_id: Some("org1/project1/task1".into()),
        source_description: Some("来源原文，仅作为只读资料".into()),
        source_url: None,
        priority: Default::default(),
        assignee: None,
        status: BoardStatus::Todo,
        max_review_rounds: 3,
        review_round: 0,
        human_approved: false,
        active_attempt_id: None,
        writer_lease_id: None,
        created_at: 1,
        updated_at: 1,
    }
}
fn configured_with_source() -> (
    WorkbenchFixture,
    TaskLedgerState,
    ProjectStore,
    String,
    std::path::PathBuf,
    u64,
) {
    let (fixture, state, projects, project) = configured();
    let database = fixture.0.join("agentterm-board.sqlite3");
    let repository = SqliteBoardRepository::open(&database).unwrap();
    repository
        .create_task(&source_task(&project, "board-task-1"))
        .unwrap();
    let revision = repository.board_revision().unwrap();
    state.configure_workflow_database(database.clone()).unwrap();
    (fixture, state, projects, project, database, revision)
}
fn history_plan(project_id: &str, output_dir: &str, task_id: &str, generation: u64) -> TaskPlan {
    TaskPlan {
        task_id: task_id.into(),
        generation,
        project_id: project_id.into(),
        goal: "回看历史任务".into(),
        owner: "owner".into(),
        scope: "只读核对".into(),
        output_dir: output_dir.into(),
        steps: vec![
            Step {
                id: "worker".into(),
                title: "执行".into(),
                assignee: "执行者".into(),
            },
            Step {
                id: "reviewer".into(),
                title: "审查".into(),
                assignee: "验收者".into(),
            },
        ],
    }
}
#[test]
fn create_task_saves_plan_and_refuses_another_task() {
    let (_workdir, state, projects, project) = configured();
    let view = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    assert_eq!(view.document.as_ref().unwrap().plan.goal, "检查草稿");
    assert_eq!(view.ledger.active.as_ref().unwrap().phase, "reserved");
    assert!(state.create_task(&projects, input(project)).is_err());
    assert_eq!(
        state.workbench().unwrap().document.unwrap(),
        view.document.unwrap()
    );
}

#[test]
fn diagnostic_report_checks_owner_revisions_busy_state_and_supports_readonly_review() {
    let (_fixture, state, projects, project) = configured();
    let workbench = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = workbench.ledger.active.as_ref().unwrap().task_id.clone();
    let store = state.document_store(&task_id, 1).unwrap();
    let initial = store.snapshot().unwrap();
    let running = store
        .record_query_evidence(
            initial.revision,
            &diagnostic_evidence("RUNNING", None),
            None,
        )
        .unwrap();
    let running_id = running.readonly_query_evidence[0].artifact_id.clone();
    let completed = store
        .record_query_evidence(
            running.revision,
            &diagnostic_evidence("SUCCESS", Some(3)),
            Some(&running_id),
        )
        .unwrap();
    let success_id = completed.readonly_query_evidence[1].artifact_id.clone();
    let request = DiagnosticReportInput {
        evidence_artifact_ids: vec![running_id.clone(), success_id],
        conclusion: "仅依据当前查询事实的人工判断".into(),
        limitations: vec!["未覆盖其它分区".into()],
        pending_items: vec!["复核结算口径".into()],
    };

    state.runtime.lock_active().insert(
        task_id.clone(),
        ActiveDispatch {
            token: 7,
            task_id: task_id.clone(),
            project_id: project.clone(),
            generation: 1,
            control: crate::task_process::ProcessControl::new(),
        },
    );
    assert!(
        state
            .generate_diagnostic_report(&task_id, 1, 1, completed.revision, &request,)
            .unwrap_err()
            .contains("受控执行")
    );
    assert_eq!(store.snapshot().unwrap().revision, completed.revision);
    state.runtime.lock_active().remove(&task_id);

    assert!(
        state
            .generate_diagnostic_report(&task_id, 1, 0, completed.revision, &request,)
            .is_err()
    );
    assert!(
        state
            .generate_diagnostic_report(&task_id, 1, 1, completed.revision - 1, &request,)
            .is_err()
    );

    // A second backend opening the same ledger cannot claim this owner.
    let second = TaskLedgerState::default();
    let ledger_path = _fixture.0.join("ledger.log");
    // `configured()` stores the ledger directly in its fixture directory.
    assert!(second.configure(ledger_path).is_ok());
    assert!(
        second
            .generate_diagnostic_report(&task_id, 1, 1, completed.revision, &request,)
            .is_err()
    );

    let generated = state
        .generate_diagnostic_report(&task_id, 1, 1, completed.revision, &request)
        .unwrap();
    let document = generated.document.as_ref().unwrap();
    assert_eq!(document.diagnostic_reports.len(), 1);
    assert!(document.diagnostic_reports[0].pending_review);
    let report_id = document.diagnostic_reports[0].artifact_id.clone();
    let repeat = state
        .generate_diagnostic_report(&task_id, 1, 1, document.revision, &request)
        .unwrap();
    assert_eq!(
        repeat.document.as_ref().unwrap().revision,
        document.revision
    );
    assert_eq!(
        repeat.document.as_ref().unwrap().diagnostic_reports.len(),
        1
    );

    let report = second
        .read_diagnostic_report(&task_id, 1, document.revision, &report_id)
        .unwrap();
    assert!(report.pending_review);
    assert_eq!(report.evidence_groups.len(), 1);
    assert!(report.evidence_groups[0].verified);
    assert_eq!(report.evidence_groups[0].clues.len(), 2);
    assert!(
        state
            .read_diagnostic_report(&task_id, 1, document.revision - 1, &report_id,)
            .is_err()
    );

    let evidence_artifact = document
        .artifacts
        .iter()
        .find(|artifact| artifact.id == document.diagnostic_reports[0].evidence_artifact_ids[1])
        .unwrap();
    let root = std::path::PathBuf::from(&document.plan.output_dir);
    std::fs::write(root.join(&evidence_artifact.relative_path), "{}").unwrap();
    assert!(
        second
            .read_diagnostic_report(&task_id, 1, document.revision, &report_id)
            .is_err()
    );
}

#[test]
fn ordinary_document_change_does_not_drop_query_evidence_job_code() {
    let (_fixture, state, projects, project) = configured();
    let workbench = state.create_task(&projects, input(project)).unwrap();
    let task_id = workbench.ledger.active.as_ref().unwrap().task_id.clone();
    let store = state.document_store(&task_id, 1).unwrap();
    store
        .write_text_artifact("ordinary-note.txt", "普通说明", "并行编辑")
        .unwrap();
    let changed_document = store.snapshot().unwrap();
    assert!(changed_document.revision > 1);

    let evidence = diagnostic_evidence("SUCCESS", Some(3));
    let changed = state
        .store_readonly_query_evidence(&task_id, 1, &evidence, None, true)
        .unwrap();
    assert!(changed);
    let after = store.snapshot().unwrap();
    assert!(after.revision > changed_document.revision);
    assert!(after.readonly_query_evidence.iter().any(|registration| {
        registration.origin == crate::task_document::ReadonlyQueryEvidenceOrigin::Query
    }));
    assert!(after.artifacts.iter().any(|artifact| {
        artifact
            .relative_path
            .starts_with("agentterm-readonly-query-")
            && artifact.relative_path.ends_with(".json")
    }));

    let second = TaskLedgerState::default();
    assert!(second.configure(_fixture.0.join("ledger.log")).is_ok());
    let stale_ledger = second
        .store_readonly_query_evidence(&task_id, 1, &evidence, None, true)
        .unwrap_err();
    let message =
        super::commands::query_evidence_registration_failure("job-command-1", &stale_ledger);
    assert!(message.contains("job-command-1"), "{message}");
    assert!(message.contains("禁止重放"), "{message}");
    assert!(!message.contains("Bearer"), "{message}");
}

#[test]
fn legacy_query_refresh_records_controlled_check_idempotently() {
    let (_fixture, state, projects, project) = configured();
    let workbench = state.create_task(&projects, input(project)).unwrap();
    let task_id = workbench.ledger.active.as_ref().unwrap().task_id.clone();
    let store = state.document_store(&task_id, 1).unwrap();
    let mut legacy = diagnostic_evidence("ERROR", None);
    legacy.error = None;
    let legacy_content = crate::data_mcp::evidence_json(&legacy).unwrap();
    let digest = format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(legacy_content.as_bytes())
    );
    let legacy_document = store
        .write_text_artifact(
            &format!("agentterm-readonly-query-{digest}.json"),
            "旧异常查询证据",
            &legacy_content,
        )
        .unwrap();
    let legacy_id = legacy_document.artifacts[0].id.clone();

    let completed = diagnostic_evidence("SUCCESS", Some(3));
    assert!(
        state
            .store_readonly_query_evidence(&task_id, 1, &completed, Some(&legacy_id), false)
            .unwrap()
    );
    let after = store.snapshot().unwrap();
    assert!(after.readonly_query_evidence.is_empty());
    assert_eq!(after.readonly_query_refresh_checks.len(), 1);
    let check = &after.readonly_query_refresh_checks[0];
    assert_eq!(check.parent_artifact_id, legacy_id);
    assert_eq!(check.job_code, "job-command-1");
    let refreshed_id = after
        .artifacts
        .iter()
        .find(|artifact| artifact.id != legacy_id && artifact.relative_path.ends_with(".json"))
        .unwrap()
        .id
        .clone();
    assert_eq!(check.artifact_id, refreshed_id);

    let revision = after.revision;
    assert!(
        !state
            .store_readonly_query_evidence(&task_id, 1, &completed, Some(&legacy_id), false)
            .unwrap()
    );
    assert_eq!(store.snapshot().unwrap().revision, revision);
}

#[test]
fn teambition_reservation_persists_source_and_blocks_replay() {
    let (_fixture, state, projects, project, _database, board_revision) = configured_with_source();
    let mut request = input(project.clone());
    request.goal = "本地确认目标".into();
    request.owner = "数据工程师".into();
    request.scope = "仅核对本地资料".into();
    let view = state
        .reserve_teambition_plan(&projects, "board-task-1", board_revision, 0, request)
        .unwrap();
    let active = view.ledger.active.as_ref().unwrap();
    assert_eq!(active.phase, "reserved");
    assert!(crate::task_document::is_teambition_plan_task_id(
        &active.task_id
    ));
    let document = view.document.clone().unwrap();
    assert_eq!(document.plan.goal, "本地确认目标");
    assert_eq!(document.plan.scope, "仅核对本地资料");
    let source = document.source.clone().unwrap();
    let crate::task_document::TaskSourceIdentity::Teambition(teambition) = &source else {
        panic!("expected Teambition source");
    };
    assert_eq!(teambition.board_task_id, "board-task-1");
    assert_eq!(teambition.source_system, "teambition");
    assert_eq!(teambition.source_organization_id, "org1");
    assert_eq!(teambition.source_project_id, "project1");
    assert_eq!(teambition.source_task_id, "task1");
    assert_eq!(teambition.title, "排查昨日订单下降");
    assert_eq!(
        teambition.description.as_deref(),
        Some("来源原文，仅作为只读资料")
    );
    assert_eq!(
        state
            .history_detail(&active.task_id, view.ledger.generation)
            .unwrap()
            .document
            .source
            .unwrap(),
        source
    );

    let occupied = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            view.ledger.revision,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(occupied.contains("已有主任务占用"));
    assert_eq!(
        state.workbench().unwrap().ledger.active.unwrap().task_id,
        active.task_id
    );

    let cancelled = state
        .cancel_reservation(
            &active.task_id,
            view.ledger.generation,
            view.ledger.revision,
        )
        .unwrap();
    assert!(cancelled.active.is_none());
    let stale = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            view.ledger.revision,
            input(project),
        )
        .unwrap_err();
    assert!(stale.contains("版本已变化"));
    assert!(state.workbench().unwrap().ledger.active.is_none());
}

#[test]
fn teambition_reservation_checks_board_revision_project_and_private_task_ids() {
    let (fixture, state, projects, project, _database, board_revision) = configured_with_source();
    let stale = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision - 1,
            0,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(stale.contains("版本已变化"));
    assert!(state.workbench().unwrap().ledger.active.is_none());

    let other_directory = fixture.0.join("other-project");
    std::fs::create_dir(&other_directory).unwrap();
    let other = projects.add(&other_directory.to_string_lossy()).unwrap();
    let mut wrong_project = input(project.clone());
    wrong_project.project_id = other.id;
    let mismatch = state
        .reserve_teambition_plan(&projects, "board-task-1", board_revision, 0, wrong_project)
        .unwrap_err();
    assert!(mismatch.contains("不属于所选本地项目"));
    assert!(state.workbench().unwrap().ledger.active.is_none());

    let reserved_id = crate::task_document::teambition_plan_task_id("board-task-1");
    assert!(
        state
            .claim(&projects, &reserved_id, &project)
            .unwrap_err()
            .contains("专用入口")
    );
    assert!(
        state
            .enqueue(
                &projects,
                &reserved_id,
                &project,
                "request-private",
                "不能排队",
            )
            .unwrap_err()
            .contains("专用入口")
    );
    assert!(!crate::task_document::is_teambition_plan_task_id(
        "teambition-plan:legacy"
    ));
}

#[test]
fn missing_sourced_document_requires_cancel_before_reentry() {
    let (_fixture, state, projects, project, _database, board_revision) = configured_with_source();
    let task_id = crate::task_document::teambition_plan_task_id("board-task-1");
    let snapshot = state
        .ledger()
        .unwrap()
        .claim_checked_at_revision(&task_id, &project, &state.owner_id, 0, || Ok(()))
        .unwrap();
    let blocked = state
        .attach_plan(
            &projects,
            &task_id,
            snapshot.generation,
            snapshot.revision,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(blocked.contains("取消当前预留"));
    let cancelled = state
        .cancel_reservation(&task_id, snapshot.generation, snapshot.revision)
        .unwrap();
    assert!(cancelled.active.is_none());
    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            cancelled.revision,
            input(project),
        )
        .unwrap();
    assert!(view.document.unwrap().source.is_some());
}

#[test]
fn teambition_reservation_rejects_ineligible_board_sources() {
    let (_fixture, state, projects, project, database, _) = configured_with_source();
    let repository = SqliteBoardRepository::open(&database).unwrap();
    let mut dependent = source_task(&project, "board-task-dep");
    dependent.source_task_id = Some("org1/project1/dep".into());
    repository.create_task(&dependent).unwrap();
    let mut prerequisite = source_task(&project, "board-prereq");
    prerequisite.source_task_id = Some("org1/project1/prereq".into());
    repository.create_task(&prerequisite).unwrap();
    repository
        .update_task_assignment(
            "board-task-dep",
            &project,
            Default::default(),
            None,
            Some(&["board-prereq".to_string()]),
        )
        .unwrap();
    let mut running = source_task(&project, "board-task-running");
    running.status = BoardStatus::InProgress;
    running.source_task_id = Some("org1/project1/task2".into());
    repository.create_task(&running).unwrap();
    let mut claimed = source_task(&project, "board-task-claimed");
    claimed.active_attempt_id = Some("attempt-1".into());
    claimed.source_task_id = Some("org1/project1/task3".into());
    repository.create_task(&claimed).unwrap();
    let mut malformed = source_task(&project, "board-task-malformed");
    malformed.source_task_id = Some("org1/project1".into());
    repository.create_task(&malformed).unwrap();
    let mut foreign = source_task(&project, "board-task-other-system");
    foreign.source_system = Some("github".into());
    foreign.source_task_id = Some("org1/project1/task5".into());
    repository.create_task(&foreign).unwrap();
    let board_revision = repository.board_revision().unwrap();

    for (board_task_id, expected) in [
        ("board-task-dep", "前置任务尚未人工终审"),
        ("board-task-running", "只有 Todo"),
        ("board-task-claimed", "执行占用"),
        ("board-task-malformed", "三段"),
        ("board-task-other-system", "仅 Teambition"),
        ("board-task-missing", "不存在"),
    ] {
        let error = state
            .reserve_teambition_plan(
                &projects,
                board_task_id,
                board_revision,
                0,
                input(project.clone()),
            )
            .unwrap_err();
        assert!(
            error.contains(expected),
            "{board_task_id} should fail with {expected}, got {error}"
        );
        assert!(state.workbench().unwrap().ledger.active.is_none());
    }
}

#[test]
fn teambition_reservation_checks_workflow_queue_and_ledger_revision() {
    let (_fixture, state, projects, project, _database, board_revision) = configured_with_source();
    let mismatch = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            7,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(mismatch.contains("版本已变化"), "{mismatch}");
    assert!(state.workbench().unwrap().ledger.active.is_none());

    let queued = state
        .enqueue(
            &projects,
            "queued-task",
            &project,
            "request-queued",
            "等待执行",
        )
        .unwrap();
    let queue_blocked = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            queued.ledger.revision,
            input(project),
        )
        .unwrap_err();
    assert!(queue_blocked.contains("排队"), "{queue_blocked}");
    let view = state.workbench().unwrap();
    assert!(view.ledger.active.is_none());
    assert_eq!(view.queue.len(), 1);
}

#[test]
fn teambition_reservation_ignores_unadmitted_workflow_run() {
    let (fixture, state, projects, project, database, _) = configured_with_source();
    let repository = SqliteBoardRepository::open(&database).unwrap();
    let mut workflow_task = source_task(&project, "board-task-workflow");
    workflow_task.source_task_id = Some("org1/project1/workflow".into());
    repository.create_task(&workflow_task).unwrap();
    repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-workflow".into(),
            task_id: "board-task-workflow".into(),
            path: fixture
                .0
                .join("worktree-workflow")
                .to_string_lossy()
                .into_owned(),
            branch: "agentterm/workflow-test".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-workflow".into(),
            task_id: "board-task-workflow".into(),
            worktree_id: "worktree-workflow".into(),
            daemon_instance_id: "daemon-test".into(),
            budgets: WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
        .unwrap();
    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            repository.board_revision().unwrap(),
            0,
            input(project),
        )
        .unwrap();
    let active = view.ledger.active.as_ref().unwrap();
    assert_eq!(view.ledger.active_count, 1);
    assert_eq!(active.phase, "reserved");
    assert!(crate::task_document::is_teambition_plan_task_id(
        &active.task_id
    ));
    let source = view.document.as_ref().unwrap().source.as_ref().unwrap();
    assert!(matches!(
        source,
        crate::task_document::TaskSourceIdentity::Teambition(source)
            if source.board_task_id == "board-task-1"
    ));
}

#[test]
fn teambition_reservation_rejects_worktree_writer_lease_until_released() {
    let (fixture, state, projects, project, database, _) = configured_with_source();
    let repository = SqliteBoardRepository::open(&database).unwrap();
    repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-lease".into(),
            task_id: "board-task-1".into(),
            path: fixture
                .0
                .join("worktree-lease")
                .to_string_lossy()
                .into_owned(),
            branch: "agentterm/lease-test".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    repository
        .acquire_writer_lease("worktree-lease", "lease-1")
        .unwrap();
    let occupied = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            repository.board_revision().unwrap(),
            0,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(occupied.contains("写者租约"), "{occupied}");
    assert!(state.workbench().unwrap().ledger.active.is_none());

    repository
        .release_writer_lease("worktree-lease", "lease-1")
        .unwrap();
    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            repository.board_revision().unwrap(),
            0,
            input(project),
        )
        .unwrap();
    assert!(view.ledger.active.is_some());
    assert!(view.document.unwrap().source.is_some());
}

#[test]
fn teambition_reservation_ignores_unadmitted_parallel_group() {
    let (fixture, state, projects, project, database, _) = configured_with_source();
    let repository = SqliteBoardRepository::open(&database).unwrap();
    let mut other_task = source_task(&project, "board-task-parallel");
    other_task.source_task_id = Some("org1/project1/parallel".into());
    repository.create_task(&other_task).unwrap();
    for worktree_id in ["worktree-p1", "worktree-p2"] {
        repository
            .attach_worktree(&WorktreeRecord {
                id: worktree_id.into(),
                task_id: "board-task-parallel".into(),
                path: fixture.0.join(worktree_id).to_string_lossy().into_owned(),
                branch: format!("agentterm/{worktree_id}"),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let assignment = |worktree_id: &str| ParallelWorkflowAssignment {
        worktree_id: worktree_id.into(),
        instruction: "核对来源任务".into(),
        verification_argv: vec!["check".into()],
        coder_cli: ManagedCli::Codex,
        reviewer_cli: ManagedCli::Claude,
        budgets: WorkflowBudgets::default(),
    };
    repository
        .dispatch_parallel_workflow(
            &ParallelWorkflowDispatch {
                group_id: "group-parallel".into(),
                task_id: "board-task-parallel".into(),
                assignments: [assignment("worktree-p1"), assignment("worktree-p2")],
            },
            1,
            "daemon-test",
            2_000,
        )
        .unwrap();
    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            repository.board_revision().unwrap(),
            0,
            input(project),
        )
        .unwrap();
    let active = view.ledger.active.as_ref().unwrap();
    assert_eq!(view.ledger.active_count, 1);
    assert_eq!(active.phase, "reserved");
    assert!(crate::task_document::is_teambition_plan_task_id(
        &active.task_id
    ));
    let source = view.document.as_ref().unwrap().source.as_ref().unwrap();
    assert!(matches!(
        source,
        crate::task_document::TaskSourceIdentity::Teambition(source)
            if source.board_task_id == "board-task-1"
    ));
}

#[test]
fn teambition_reservation_ignores_unadmitted_workflow_queue_projection() {
    let (fixture, state, projects, project, database, _) = configured_with_source();
    let repository = SqliteBoardRepository::open(&database).unwrap();
    let mut queued_task = source_task(&project, "board-task-queued");
    queued_task.source_task_id = Some("org1/project1/queued".into());
    repository.create_task(&queued_task).unwrap();
    repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-queued".into(),
            task_id: "board-task-queued".into(),
            path: fixture
                .0
                .join("worktree-queued")
                .to_string_lossy()
                .into_owned(),
            branch: "agentterm/queued".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    repository
        .enqueue_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-queued".into(),
            task_id: "board-task-queued".into(),
            worktree_id: "worktree-queued".into(),
            daemon_instance_id: "daemon-test".into(),
            budgets: WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 3_000,
        })
        .unwrap();
    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            repository.board_revision().unwrap(),
            0,
            input(project),
        )
        .unwrap();
    let active = view.ledger.active.as_ref().unwrap();
    assert_eq!(view.ledger.active_count, 1);
    assert_eq!(active.phase, "reserved");
    assert!(crate::task_document::is_teambition_plan_task_id(
        &active.task_id
    ));
    let source = view.document.as_ref().unwrap().source.as_ref().unwrap();
    assert!(matches!(
        source,
        crate::task_document::TaskSourceIdentity::Teambition(source)
            if source.board_task_id == "board-task-1"
    ));
}

#[test]
fn github_issue_preview_and_reservation_are_read_only_until_explicit_import() {
    let (fixture, state, projects, project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &runner)
        .unwrap();
    assert_eq!(preview.reference, "octocat/hello-world#42");
    assert_eq!(preview.task_id.len(), "github-issue-plan:".len() + 64);
    assert!(crate::task_document::is_github_issue_plan_task_id(
        &preview.task_id
    ));
    assert_eq!(preview.content_sha256.len(), 64);
    let before = state.workbench().unwrap();
    assert!(before.ledger.active.is_none());
    assert_eq!(before.ledger.revision, 0);

    let mut request = input(project.clone());
    request.goal = "本地确认目标".into();
    request.owner = "数据工程师".into();
    request.scope = "仅核对本地资料".into();
    let view = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &runner,
            &preview.content_sha256,
            0,
            request,
        )
        .unwrap();
    let active = view.ledger.active.as_ref().unwrap();
    assert_eq!(active.task_id, preview.task_id);
    assert_eq!(active.phase, "reserved");
    let document = view.document.clone().unwrap();
    assert_eq!(document.plan.task_id, preview.task_id);
    assert_eq!(document.plan.goal, "本地确认目标");
    assert_eq!(document.plan.scope, "仅核对本地资料");
    let source = document.source.as_ref().unwrap();
    let crate::task_document::TaskSourceIdentity::GitHub(issue) = source else {
        panic!("expected GitHub source");
    };
    assert_eq!(issue.repository, "octocat/hello-world");
    assert_eq!(issue.issue_number, 42);
    assert_eq!(issue.issue_id, 1_234_567_890);
    assert_eq!(issue.node_id, "I_kwDOExample_42");
    assert_eq!(issue.state, "open");
    assert_eq!(issue.labels, vec!["bug"]);
    assert_eq!(issue.assignees, vec!["octocat"]);
    assert_eq!(
        issue.html_url,
        "https://github.com/octocat/hello-world/issues/42"
    );
    assert!(issue.title.contains("[REDACTED]"));
    assert!(!issue.title.contains("sk-live-secret-value"));
    assert!(issue.body.as_deref().unwrap().contains("[危险链接已移除]"));
    assert!(!issue.body.as_deref().unwrap().contains("opaque-value"));

    let occupied = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &runner,
            &preview.content_sha256,
            view.ledger.revision,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(occupied.contains("已有主任务占用"), "{occupied}");
    assert!(!state.document_store(&preview.task_id, 2).unwrap().exists());
    drop(fixture);
}

#[test]
fn github_confirmation_refetches_and_rejects_changed_content_before_ledger() {
    let (_fixture, state, projects, project) = configured();
    let valid = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &valid)
        .unwrap();
    let changed = crate::github_issue::tests::SameBinaryRunner::new("changed");
    let error = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &changed,
            &preview.content_sha256,
            0,
            input(project.clone()),
        )
        .unwrap_err();
    assert!(error.contains("内容已变化"), "{error}");
    let current = state.workbench().unwrap();
    assert!(current.ledger.active.is_none());
    assert_eq!(current.ledger.revision, 0);
    assert!(!state.document_store(&preview.task_id, 1).unwrap().exists());

    let stale = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &valid,
            &preview.content_sha256,
            99,
            input(project),
        )
        .unwrap_err();
    assert!(stale.contains("版本"), "{stale}");
    assert!(state.workbench().unwrap().ledger.active.is_none());
}

#[test]
fn github_sourced_task_id_cannot_enter_the_generic_reservation_or_queue_paths() {
    let (_fixture, state, projects, project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &runner)
        .unwrap();
    assert!(crate::task_document::is_sourced_plan_task_id(
        &preview.task_id
    ));
    assert!(crate::task_document::is_sourced_plan_task_id(
        &crate::task_document::github_issue_plan_task_id("I_kwDOExample_42")
    ));
    assert!(
        state
            .claim(&projects, &preview.task_id, &project)
            .unwrap_err()
            .contains("专用入口")
    );
    assert!(
        state
            .enqueue(
                &projects,
                &preview.task_id,
                &project,
                "github-request",
                "cannot queue a sourced identity",
            )
            .unwrap_err()
            .contains("专用入口")
    );
    assert!(state.workbench().unwrap().ledger.active.is_none());
}

#[test]
fn github_document_failure_rolls_back_only_the_exact_new_reservation() {
    let (_fixture, state, projects, project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &runner)
        .unwrap();
    state.fail_next_source_document_create_for_test();
    let error = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &runner,
            &preview.content_sha256,
            0,
            input(project),
        )
        .unwrap_err();
    assert!(error.contains("精确回滚"), "{error}");
    let current = state.workbench().unwrap();
    assert!(current.ledger.active.is_none());
    assert_eq!(current.ledger.revision, 2);
    assert!(!state.document_store(&preview.task_id, 1).unwrap().exists());
}

#[test]
fn github_rollback_failure_keeps_a_discoverable_cancellable_reservation() {
    let (_fixture, state, projects, project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &runner)
        .unwrap();
    state.fail_next_source_document_create_for_test();
    state.fail_next_source_rollback_for_test();
    let error = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &runner,
            &preview.content_sha256,
            0,
            input(project),
        )
        .unwrap_err();
    assert!(error.contains("自动回滚未完成"), "{error}");
    assert!(error.contains("占用已保留"), "{error}");
    let current = state.workbench().unwrap();
    let active = current.ledger.active.as_ref().unwrap();
    assert_eq!(active.task_id, preview.task_id);
    assert_eq!(active.phase, "reserved");
    let cancelled = state
        .cancel_reservation(&preview.task_id, active.generation, current.ledger.revision)
        .unwrap();
    assert!(cancelled.active.is_none());
}

#[test]
fn github_import_never_overwrites_an_existing_document_or_releases_it_on_rollback_failure() {
    let (fixture, state, projects, project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let preview = state
        .preview_github_issue_with_runner("octocat/hello-world#42", &runner)
        .unwrap();
    let before = state.workbench().unwrap();
    let old_document = DocumentStore::at(&fixture.0, &preview.task_id, 1).unwrap();
    std::fs::write(old_document.path_for_test(), b"old document must survive").unwrap();
    let error = state
        .reserve_github_issue_plan_with_runner(
            &projects,
            "octocat/hello-world#42",
            &runner,
            &preview.content_sha256,
            0,
            input(project),
        )
        .unwrap_err();
    assert!(error.contains("已经存在"), "{error}");
    assert!(error.contains("旧文档未修改"), "{error}");
    assert_eq!(
        std::fs::read(old_document.path_for_test()).unwrap(),
        b"old document must survive"
    );
    let current = state.workbench().unwrap();
    assert!(current.ledger.active.is_none());
    assert_eq!(
        serde_json::to_value(&current.ledger).unwrap(),
        serde_json::to_value(&before.ledger).unwrap()
    );
}

#[test]
fn github_preview_rejects_non_canonical_input_without_invoking_the_process() {
    let (_fixture, state, _projects, _project) = configured();
    let runner = crate::github_issue::tests::SameBinaryRunner::new("valid");
    let error = state
        .preview_github_issue_with_runner(
            "https://github.com/octocat/hello-world/issues/42?redirect=x",
            &runner,
        )
        .unwrap_err();
    assert!(error.contains("owner/repo#number"), "{error}");
}

#[test]
fn leftover_partial_document_temp_does_not_block_cancel_or_recreate() {
    let (_fixture, state, projects, project, _database, board_revision) = configured_with_source();
    let task_id = crate::task_document::teambition_plan_task_id("board-task-1");
    let store = state.document_store(&task_id, 1).unwrap();
    let partial = store
        .path_for_test()
        .with_file_name(".journal-new-first.tmp");
    std::fs::write(&partial, b"partial first document").unwrap();
    let snapshot = state
        .ledger()
        .unwrap()
        .claim_checked_at_revision(&task_id, &project, &state.owner_id, 0, || Ok(()))
        .unwrap();
    assert!(!store.exists());
    let cancelled = state
        .cancel_reservation(&task_id, snapshot.generation, snapshot.revision)
        .unwrap();
    assert!(cancelled.active.is_none());
    let retry_store = state
        .document_store(&task_id, cancelled.generation + 1)
        .unwrap();
    let retry_partial = retry_store
        .path_for_test()
        .with_file_name(".journal-new-retry.tmp");
    std::fs::write(&retry_partial, b"partial retry document").unwrap();

    let view = state
        .reserve_teambition_plan(
            &projects,
            "board-task-1",
            board_revision,
            cancelled.revision,
            input(project),
        )
        .unwrap();
    let document = view.document.unwrap();
    assert_eq!(document.revision, 1);
    assert!(document.source.is_some());
    assert!(retry_store.exists());
    assert_eq!(std::fs::read(&partial).unwrap(), b"partial first document");
    assert_eq!(
        std::fs::read(&retry_partial).unwrap(),
        b"partial retry document"
    );
}

#[test]
fn task_ledger_state_notifies_real_writes_without_read_or_idempotent_loops() {
    let (_workdir, state, projects, project) = configured();
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    let _ = changes.try_recv();

    state.workbench().unwrap();
    assert!(changes.try_recv().is_err());

    state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    state.workbench().unwrap();
    assert!(changes.try_recv().is_err());

    assert!(
        state
            .create_task(&projects, input(project.clone()))
            .is_err()
    );
    assert!(changes.try_recv().is_err());

    let queued = state
        .enqueue(&projects, "queued-task", &project, "request-1", "等待执行")
        .unwrap();
    assert!(changes.try_recv().is_ok());
    let duplicate = state
        .enqueue(&projects, "queued-task", &project, "request-1", "等待执行")
        .unwrap();
    assert_eq!(duplicate.ledger.revision, queued.ledger.revision);
    assert!(changes.try_recv().is_err());
    assert!(
        state
            .cancel_queued("missing", "request-1", queued.ledger.revision)
            .is_err()
    );
    assert!(changes.try_recv().is_err());
    state.workbench().unwrap();
    assert!(changes.try_recv().is_err());
}

#[test]
fn ordinary_queue_cancel_rejects_workflow_projection_items() {
    let (_workdir, state, _projects, project) = configured();
    let ledger = state.ledger().unwrap();
    let queued = ledger
        .enqueue_with_source(
            "workflow-task",
            &project,
            "request-workflow",
            "workflow:issue-1",
            None,
        )
        .unwrap();
    let error = state
        .cancel_queued("workflow-task", "request-workflow", queued.revision)
        .unwrap_err();
    assert!(error.contains("工作流队列项"));
    let after = ledger.queue_snapshot().unwrap();
    assert_eq!(after.revision, queued.revision);
    assert_eq!(after.queue.len(), 1);
    assert_eq!(after.queue[0].task_id, "workflow-task");
    assert_eq!(after.queue[0].request_id, "request-workflow");
    assert_eq!(after.queue[0].summary, "workflow:issue-1");
}

#[test]
fn task_ledger_state_notifies_once_on_explicit_initialization() {
    let state = TaskLedgerState::default();
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    let root = std::env::temp_dir().canonicalize().unwrap();
    let directory = root.join(format!("workbench-init-{}", state.owner_id));
    std::fs::create_dir(&directory).unwrap();
    let _fixture = WorkbenchFixture(directory.clone());
    state.configure(directory.join("ledger.log")).unwrap();

    state.ledger().unwrap().initialize().unwrap();
    assert!(changes.try_recv().is_ok());
    state.ledger().unwrap().initialize().unwrap();
    assert!(changes.try_recv().is_err());
    state.ledger().unwrap().snapshot().unwrap();
    assert!(changes.try_recv().is_err());
}

#[test]
fn history_pages_multiple_generations_without_writing_the_ledger() {
    let (workdir, state, _projects, project) = configured();
    let output = workdir.0.to_string_lossy().into_owned();
    let second_generation = state.document_store("task-a", 2).unwrap();
    second_generation
        .create(history_plan(&project, &output, "task-a", 2))
        .unwrap();
    second_generation
        .record(AttemptEvent {
            id: "2:2:0:start".into(),
            sequence: 4,
            attempt_id: "2:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "最近一次执行意图".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    state
        .document_store("task-a", 1)
        .unwrap()
        .create(history_plan(&project, &output, "task-a", 1))
        .unwrap();
    state
        .document_store("task-b", 1)
        .unwrap()
        .create(history_plan(&project, &output, "task-b", 1))
        .unwrap();
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let ledger_before = std::fs::read(&ledger_path).unwrap();

    let first = state.history_page(None, Some(2)).unwrap();
    assert_eq!(first.total, 3);
    assert_eq!(first.unreadable_count, 0);
    assert_eq!(first.items.len(), 2);
    let cursor = first.next_cursor.clone().unwrap();
    let second = state.history_page(Some(cursor), Some(2)).unwrap();
    assert_eq!(second.total, 3);
    assert_eq!(second.items.len(), 1);
    assert!(second.next_cursor.is_none());

    let mut identities = first
        .items
        .iter()
        .chain(second.items.iter())
        .map(|item| (item.task_id.as_str(), item.generation))
        .collect::<Vec<_>>();
    identities.sort();
    assert_eq!(
        identities,
        vec![("task-a", 1), ("task-a", 2), ("task-b", 1)]
    );
    let latest = first
        .items
        .iter()
        .chain(second.items.iter())
        .find(|item| item.task_id == "task-a" && item.generation == 2)
        .unwrap();
    assert_eq!(latest.scope, "只读核对");
    assert!(latest.modified_at_ms > 0);
    assert_eq!(latest.latest_event_state, Some(AttemptState::Running));
    assert_eq!(std::fs::read(&ledger_path).unwrap(), ledger_before);
}

#[test]
fn history_page_skips_corrupt_and_mismatched_logs_and_counts_them() {
    let (workdir, state, _projects, project) = configured();
    let output = workdir.0.to_string_lossy().into_owned();
    state
        .document_store("good-task", 1)
        .unwrap()
        .create(history_plan(&project, &output, "good-task", 1))
        .unwrap();
    let broken = state.document_store("broken-task", 1).unwrap();
    broken
        .create(history_plan(&project, &output, "broken-task", 1))
        .unwrap();
    std::fs::write(broken.path_for_test(), b"retained broken log").unwrap();
    let original = state.document_store("task-a", 1).unwrap();
    original
        .create(history_plan(&project, &output, "task-a", 1))
        .unwrap();
    let renamed = state.document_store("task-b", 1).unwrap();
    std::fs::copy(original.path_for_test(), renamed.path_for_test()).unwrap();

    let page = state.history_page(None, Some(10)).unwrap();
    assert_eq!(page.total, 4);
    assert_eq!(page.unreadable_count, 2);
    assert_eq!(page.items.len(), 2);
    let mut readable = page
        .items
        .iter()
        .map(|item| item.task_id.as_str())
        .collect::<Vec<_>>();
    readable.sort();
    assert_eq!(readable, vec!["good-task", "task-a"]);
    assert_eq!(
        std::fs::read(broken.path_for_test()).unwrap(),
        b"retained broken log"
    );
}

#[test]
fn history_page_limits_by_candidates_when_a_page_is_only_unreadable() {
    let (workdir, state, _projects, project) = configured();
    let output = workdir.0.to_string_lossy().into_owned();
    let good = state.document_store("good-task", 1).unwrap();
    good.create(history_plan(&project, &output, "good-task", 1))
        .unwrap();
    let newest = state.document_store("newest-broken", 1).unwrap();
    newest
        .create(history_plan(&project, &output, "newest-broken", 1))
        .unwrap();
    std::fs::write(newest.path_for_test(), b"newest broken log").unwrap();
    let middle = state.document_store("middle-broken", 1).unwrap();
    middle
        .create(history_plan(&project, &output, "middle-broken", 1))
        .unwrap();
    std::fs::write(middle.path_for_test(), b"middle broken log").unwrap();
    let set_modified = |path: &std::path::Path, millis: u64| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(millis)),
            )
            .unwrap();
    };
    set_modified(good.path_for_test(), 1_000);
    set_modified(middle.path_for_test(), 2_000);
    set_modified(newest.path_for_test(), 3_000);

    let first = state.history_page(None, Some(1)).unwrap();
    assert_eq!(first.total, 3);
    assert!(first.items.is_empty());
    assert_eq!(first.unreadable_count, 1);
    let cursor = first.next_cursor.clone().unwrap();

    let second = state.history_page(Some(cursor), Some(1)).unwrap();
    assert_eq!(second.total, 3);
    assert!(second.items.is_empty());
    assert_eq!(second.unreadable_count, 1);
    let cursor = second.next_cursor.clone().unwrap();

    let third = state.history_page(Some(cursor), Some(1)).unwrap();
    assert_eq!(third.total, 3);
    assert_eq!(third.unreadable_count, 0);
    assert_eq!(third.items.len(), 1);
    assert_eq!(third.items[0].task_id, "good-task");
    assert!(third.next_cursor.is_none());
}

#[test]
fn history_detail_uses_existing_evidence_checker_and_readonly_preview() {
    let (workdir, state, _projects, project) = configured();
    let output = workdir.0.to_string_lossy().into_owned();
    let store = state.document_store("history-detail", 1).unwrap();
    store
        .create(history_plan(&project, &output, "history-detail", 1))
        .unwrap();
    let document = store
        .write_text_artifact("query.sql", "只读查询", "SELECT 1;")
        .unwrap();
    let artifact_id = document.artifacts[0].id.clone();
    store
        .record_evidence(EVIDENCE_CHECKER_VERSION, true, true)
        .unwrap();
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let ledger_before = std::fs::read(&ledger_path).unwrap();

    let page = state.history_page(None, Some(10)).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].scope, "只读核对");
    assert_eq!(
        page.items[0].evidence_state,
        TaskHistoryEvidenceState::Recorded
    );
    assert_eq!(page.items[0].latest_event_state, None);
    let detail = state.history_detail("history-detail", 1).unwrap();
    assert_eq!(detail.evidence_state, TaskHistoryEvidenceState::Verified);
    assert_eq!(detail.artifacts[0].artifact_id, artifact_id);
    assert_eq!(
        detail.artifacts[0].state,
        TaskHistoryArtifactState::Verified
    );
    assert_eq!(
        detail.manual_decision_state,
        TaskHistoryManualDecisionState::NotRecorded
    );
    assert!(detail.manual_decisions.is_empty());
    let preview = state
        .history_preview("history-detail", 1, &artifact_id)
        .unwrap();
    assert_eq!(preview.content, "SELECT 1;");
    assert!(!preview.can_refresh_query);

    std::fs::write(workdir.0.join("query.sql"), b"SELECT 2;").unwrap();
    let changed = state.history_detail("history-detail", 1).unwrap();
    assert_eq!(changed.evidence_state, TaskHistoryEvidenceState::Unverified);
    assert_eq!(
        changed.artifacts[0].state,
        TaskHistoryArtifactState::Unverified
    );
    assert!(
        state
            .history_preview("history-detail", 1, &artifact_id)
            .is_err()
    );
    assert_eq!(std::fs::read(&ledger_path).unwrap(), ledger_before);
}

#[test]
fn history_manual_completion_stays_readonly_and_marks_invalidated_artifacts() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let name = format!("{task_id}-history-report.md");
    store
        .write_text_artifact(&name, "交付报告", "人工确认时的报告")
        .unwrap();
    let before_release = complete_team_document(&store, 1, Some(exited_process_identity()));
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    state
        .release_completed(&task_id, 1, waiting.revision, before_release.revision)
        .unwrap();
    let recorded = store.snapshot().unwrap();
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let ledger_before = std::fs::read(&ledger_path).unwrap();
    let document_before = std::fs::read(store.path_for_test()).unwrap();

    let detail = state.history_detail(&task_id, 1).unwrap();
    assert_eq!(
        detail.manual_decision_state,
        TaskHistoryManualDecisionState::ManualCompletionVerified
    );
    assert_eq!(detail.manual_decisions.len(), 1);
    let decision = &detail.manual_decisions[0];
    assert_eq!(decision.kind, ManualDecisionKind::ManualCompletion);
    assert_eq!(decision.task_id, task_id);
    assert_eq!(decision.generation, 1);
    assert_eq!(decision.project_id, project);
    assert_eq!(decision.document_revision, before_release.revision);
    assert_eq!(decision.ledger_revision, waiting.revision);
    assert_eq!(decision.evidence, before_release.evidence);
    assert_eq!(decision.artifacts.len(), 1);
    assert_eq!(decision.artifacts[0].label, "交付报告");
    assert_eq!(decision.artifacts[0].sha256, recorded.artifacts[0].sha256);

    assert_eq!(std::fs::read(&ledger_path).unwrap(), ledger_before);
    assert_eq!(
        std::fs::read(store.path_for_test()).unwrap(),
        document_before
    );

    store
        .record_evidence("manual-history-invalidated", true, true)
        .unwrap();
    let document_after_evidence = std::fs::read(store.path_for_test()).unwrap();
    let evidence_invalidated = state.history_detail(&task_id, 1).unwrap();
    assert_eq!(
        evidence_invalidated.manual_decision_state,
        TaskHistoryManualDecisionState::EvidenceInvalidated
    );
    assert_eq!(
        evidence_invalidated.manual_decisions[0].state,
        TaskHistoryManualDecisionState::EvidenceInvalidated
    );
    assert_eq!(std::fs::read(&ledger_path).unwrap(), ledger_before);
    assert_eq!(
        std::fs::read(store.path_for_test()).unwrap(),
        document_after_evidence
    );

    let report_path = std::path::PathBuf::from(&recorded.plan.output_dir).join(&name);
    std::fs::write(report_path, "确认后报告发生变化").unwrap();
    let invalidated = state.history_detail(&task_id, 1).unwrap();
    assert_eq!(
        invalidated.manual_decision_state,
        TaskHistoryManualDecisionState::ArtifactsInvalidated
    );
    assert_eq!(
        invalidated.manual_decisions[0].state,
        TaskHistoryManualDecisionState::ArtifactsInvalidated
    );
    assert_eq!(std::fs::read(&ledger_path).unwrap(), ledger_before);
    assert_eq!(
        std::fs::read(store.path_for_test()).unwrap(),
        document_after_evidence
    );
}

#[test]
fn history_manual_end_is_not_acceptance_and_has_no_evidence_binding() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    blocked_team_document(&store, 1, AttemptState::Blocked);
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before = store.snapshot().unwrap();
    state
        .manual_end(&task_id, 1, waiting.revision, before.revision)
        .unwrap();

    let detail = state.history_detail(&task_id, 1).unwrap();
    assert_eq!(
        detail.manual_decision_state,
        TaskHistoryManualDecisionState::ManualEndOnly
    );
    assert_eq!(detail.manual_decisions.len(), 1);
    let decision = &detail.manual_decisions[0];
    assert_eq!(decision.kind, ManualDecisionKind::ManualEnd);
    assert_eq!(
        decision.state,
        TaskHistoryManualDecisionState::ManualEndOnly
    );
    assert!(decision.evidence.is_none());
    assert!(decision.artifacts.is_empty());
    assert_eq!(detail.evidence_state, TaskHistoryEvidenceState::NotRecorded);
}

#[test]
fn manual_release_retries_reuse_decision_for_old_and_new_document_revisions() {
    for refreshed in [false, true] {
        let (_workdir, state, projects, project) = configured();
        let created = state
            .create_task(&projects, input(project.clone()))
            .unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = state.document_store(&task_id, 1).unwrap();
        complete_team_document(&store, 1, Some(exited_process_identity()));
        let waiting = state
            .ledger()
            .unwrap()
            .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
            .unwrap();
        let before = store.snapshot().unwrap();
        state.fail_next_release_append_for_test();
        let error = state
            .release_completed(&task_id, 1, waiting.revision, before.revision)
            .unwrap_err();
        assert!(error.contains("人工决定已写入任务文档"), "{error}");
        assert!(error.contains("重试会复用"), "{error}");
        assert_eq!(state.ledger().unwrap().snapshot().unwrap(), waiting);
        let written = store.snapshot().unwrap();
        assert_eq!(written.revision, before.revision + 1);
        assert_eq!(written.manual_decisions.len(), 1);
        assert!(store.evidence_valid_for_document(&written));

        let expected_document_revision = if refreshed {
            written.revision
        } else {
            before.revision
        };
        let released = state
            .release_completed(&task_id, 1, waiting.revision, expected_document_revision)
            .unwrap();
        assert!(released.ledger.active.is_none());
        assert_eq!(store.snapshot().unwrap(), written);
    }
}

#[test]
fn release_retries_after_document_lock_contention_without_duplicate_decision() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    complete_team_document(&store, 1, Some(exited_process_identity()));
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before = store.snapshot().unwrap();
    let guard = store.lock_for_release().unwrap();
    let error = state
        .release_completed(&task_id, 1, waiting.revision, before.revision)
        .unwrap_err();
    assert!(error.contains("任务文档无法锁定"), "{error}");
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), waiting);
    drop(guard);
    assert_eq!(store.snapshot().unwrap(), before);

    let released = state
        .release_completed(&task_id, 1, waiting.revision, before.revision)
        .unwrap();
    assert!(released.ledger.active.is_none());
    let recorded = store.snapshot().unwrap();
    assert_eq!(recorded.manual_decisions.len(), 1);
}

#[test]
fn manual_end_retries_after_ledger_lock_contention_without_decision() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    blocked_team_document(&store, 1, AttemptState::Blocked);
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before = store.snapshot().unwrap();
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let ledger_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(ledger_path)
        .unwrap();
    ledger_file.try_lock().unwrap();
    let error = state
        .manual_end(&task_id, 1, waiting.revision, before.revision)
        .unwrap_err();
    assert!(error.contains("账本正在被另一操作占用"), "{error}");
    assert_eq!(store.snapshot().unwrap(), before);
    drop(ledger_file);
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), waiting);

    let ended = state
        .manual_end(&task_id, 1, waiting.revision, before.revision)
        .unwrap();
    assert!(ended.ledger.active.is_none());
    assert_eq!(store.snapshot().unwrap().manual_decisions.len(), 1);
}

#[test]
fn queued_plan_attach_allows_explicit_promotion_without_starting_cli() {
    let (_workdir, state, projects, project) = configured();
    let task_id = "queued-task";
    state
        .enqueue(&projects, task_id, &project, "request-1", "queued")
        .unwrap();
    let view = state
        .prepare_and_promote(&projects, 1, input(project.clone()))
        .unwrap();
    assert_eq!(view.ledger.active.as_ref().unwrap().task_id, task_id);
    assert_eq!(view.ledger.active.as_ref().unwrap().phase, "reserved");
    assert!(!view.dispatch_active);
    assert!(view.document.is_some());
}

#[test]
fn queued_prepare_rejects_stale_revision_without_creating_document() {
    let (_workdir, state, projects, project) = configured();
    state
        .enqueue(&projects, "queued-task", &project, "request-1", "queued")
        .unwrap();
    let before = state.ledger().unwrap().queue_snapshot().unwrap();
    assert!(
        state
            .prepare_and_promote(&projects, before.revision - 1, input(project))
            .is_err()
    );
    assert!(!state.document_store("queued-task", 1).unwrap().exists());
    assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
}

#[test]
fn queued_workflow_projection_must_be_promoted_by_the_workflow_entry() {
    let (_workdir, state, projects, project) = configured();
    state
        .ledger()
        .unwrap()
        .enqueue_with_source(
            "workflow-task",
            &project,
            "workflow-request",
            "workflow:issue-1",
            None,
        )
        .unwrap();
    let before = state.ledger().unwrap().queue_snapshot().unwrap();
    for error in [
        state
            .prepare_and_promote(&projects, before.revision, input(project.clone()))
            .unwrap_err(),
        state.promote_next(before.revision).unwrap_err(),
    ] {
        assert!(error.contains("工作流入口"), "{error}");
    }
    assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
}

#[test]
fn queued_prepare_is_idempotent_for_the_same_plan_after_retry() {
    let (_workdir, state, projects, project) = configured();
    state
        .enqueue(&projects, "queued-task", &project, "request-1", "queued")
        .unwrap();
    let plan = input(project.clone());
    let first = state
        .attach_queued_plan(&projects, "queued-task", "request-1", 1, plan)
        .unwrap();
    let revision = first.ledger.revision;
    let second = state.attach_queued_plan(
        &projects,
        "queued-task",
        "request-1",
        revision,
        input(project),
    );
    assert!(second.is_ok());
    assert_eq!(second.unwrap().ledger.revision, revision);
}

#[test]
fn nested_queue_document_write_does_not_notify_while_ledger_locked() {
    let (_workdir, state, projects, project) = configured();
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    while changes.try_recv().is_ok() {}
    state
        .enqueue(&projects, "queued-task", &project, "request-1", "等待执行")
        .unwrap();
    while changes.try_recv().is_ok() {}

    let snapshot = state.ledger().unwrap().queue_snapshot().unwrap();
    let expected_item = snapshot.queue.first().cloned().unwrap();
    let plan = state
        .plan_input(&projects, input(project), "queued-task".into(), 1)
        .unwrap();
    let store = state.document_store("queued-task", 1).unwrap();
    state
        .ledger()
        .unwrap()
        .with_queue_front(snapshot.revision, &expected_item, |_, _| {
            let (_, changed) = store.create_without_notification(plan).unwrap();
            assert!(changed);
            assert!(changes.try_recv().is_err());
            Ok(())
        })
        .unwrap();
    assert!(changes.try_recv().is_err());
}

#[test]
fn queued_plan_attach_forwards_only_real_document_changes() {
    let (_workdir, state, projects, project) = configured();
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    while changes.try_recv().is_ok() {}
    state
        .enqueue(&projects, "queued-task", &project, "request-1", "等待执行")
        .unwrap();
    while changes.try_recv().is_ok() {}

    let revision = state.ledger().unwrap().queue_snapshot().unwrap().revision;
    state
        .attach_queued_plan(
            &projects,
            "queued-task",
            "request-1",
            revision,
            input(project.clone()),
        )
        .unwrap();
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    state.workbench().unwrap();
    assert!(changes.try_recv().is_err());

    state
        .attach_queued_plan(
            &projects,
            "queued-task",
            "request-1",
            revision,
            input(project.clone()),
        )
        .unwrap();
    assert!(changes.try_recv().is_err());

    let mut conflicting = input(project);
    conflicting.goal = "冲突计划".into();
    assert!(
        state
            .attach_queued_plan(&projects, "queued-task", "request-1", revision, conflicting,)
            .is_err()
    );
    assert!(changes.try_recv().is_err());
}

#[test]
fn recovered_reassociation_defers_notification_until_ledger_unlock() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.as_ref().unwrap().task_id.clone();
    let created_revision = created.ledger.revision;
    let store = state.document_store(&task_id, 1).unwrap();
    let first = SessionLink {
        id: "session-first".into(),
        tool_id: "claude".into(),
        tool_name: "Claude Code".into(),
        project_path: project,
    };
    store.associate_session(first.clone()).unwrap();
    let recovery_revision = state
        .ledger()
        .unwrap()
        .set_phase(
            &state.owner_id,
            &task_id,
            1,
            created_revision,
            Phase::RecoveryRequired,
        )
        .unwrap()
        .revision;
    let recovered_revision = state
        .ledger()
        .unwrap()
        .resume_after_recovery(&state.owner_id, &task_id, 1, recovery_revision)
        .unwrap()
        .revision;
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    while changes.try_recv().is_ok() {}

    let second = SessionLink {
        id: "session-second".into(),
        ..first.clone()
    };
    let view = state
        .with_recovered_document_change(&task_id, 1, recovered_revision, |store| {
            let (_, changed) =
                store.reassociate_session_without_notification(&first.id, second.clone())?;
            assert!(changed);
            assert!(changes.try_recv().is_err());
            Ok(changed)
        })
        .unwrap();
    assert_eq!(
        view.document.as_ref().unwrap().session_link,
        Some(second.clone())
    );
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    state.workbench().unwrap();
    assert!(changes.try_recv().is_err());

    state
        .with_recovered_document_change(&task_id, 1, recovered_revision, |store| {
            let (_, changed) =
                store.reassociate_session_without_notification(&first.id, second.clone())?;
            assert!(!changed);
            assert!(changes.try_recv().is_err());
            Ok(changed)
        })
        .unwrap();
    assert!(changes.try_recv().is_err());

    let third = SessionLink {
        id: "session-third".into(),
        ..second
    };
    assert!(
        state
            .with_recovered_document_change(&task_id, 1, recovered_revision, |store| {
                let (_, changed) =
                    store.reassociate_session_without_notification("stale-id", third)?;
                Ok(changed)
            })
            .is_err()
    );
    assert!(changes.try_recv().is_err());
}

#[test]
fn queued_promotion_requires_a_matching_task_document() {
    let (_workdir, state, projects, project) = configured();
    let task_id = "queued-task";
    state
        .enqueue(&projects, task_id, &project, "request-1", "queued")
        .unwrap();
    let before = state.ledger().unwrap().queue_snapshot().unwrap();
    let bytes = std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap();
    assert!(state.promote_next(before.revision).is_err());
    assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
    assert_eq!(
        std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap(),
        bytes
    );
}

#[test]
fn queued_promotion_accepts_a_matching_document_and_binds_new_generation() {
    let (_workdir, state, projects, project) = configured();
    let task_id = "queued-task";
    state
        .enqueue(&projects, task_id, &project, "request-1", "queued")
        .unwrap();
    let plan = state
        .plan_input(&projects, input(project.clone()), task_id.into(), 1)
        .unwrap();
    state
        .document_store(task_id, 1)
        .unwrap()
        .create(plan)
        .unwrap();

    let view = state.promote_next(1).unwrap();
    let active = view.ledger.active.unwrap();
    assert_eq!(active.task_id, task_id);
    assert_eq!(view.ledger.generation, 1);
    assert_eq!(view.document.unwrap().plan.generation, 1);
}

#[test]
fn queued_promotion_rejects_document_identity_generation_and_checksum_damage() {
    for damage in ["task", "generation", "checksum"] {
        let (_workdir, state, projects, project) = configured();
        let task_id = "queued-task";
        state
            .enqueue(&projects, task_id, &project, "request-1", "queued")
            .unwrap();
        let mut plan = state
            .plan_input(&projects, input(project.clone()), task_id.into(), 1)
            .unwrap();
        if damage == "task" {
            plan.task_id = "different-task".into();
        } else if damage == "generation" {
            plan.generation = 2;
        }
        let store = state.document_store(task_id, 1).unwrap();
        store.create(plan).unwrap();
        if damage == "checksum" {
            std::fs::OpenOptions::new()
                .append(true)
                .open(store.path_for_test())
                .unwrap()
                .write_all(b"broken")
                .unwrap();
        }
        let before = state.ledger().unwrap().queue_snapshot().unwrap();
        let bytes = std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap();
        assert!(state.promote_next(before.revision).is_err());
        assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
        assert_eq!(
            std::fs::read(state.path.lock().unwrap().as_ref().unwrap()).unwrap(),
            bytes
        );
    }
}

#[test]
fn invalid_plan_or_output_directory_does_not_claim_occupancy() {
    let (_workdir, state, projects, project) = configured();
    let mut request = input(project.clone());
    request.goal = "".into();
    assert!(state.create_task(&projects, request).is_err());
    let mut request = input(project);
    request.output_dir = "../outside".into();
    assert!(state.create_task(&projects, request).is_err());
    assert!(state.ledger().unwrap().snapshot().unwrap().active.is_none());
}
#[test]
fn restart_can_read_metadata_but_cannot_write_with_old_owner() {
    let (_workdir, state, projects, project) = configured();
    let view = state.create_task(&projects, input(project)).unwrap();
    let restarted = TaskLedgerState::default();
    restarted
        .configure(state.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let recovered = restarted.workbench().unwrap();
    assert!(recovered.ledger.active.as_ref().unwrap().recovery_required);
    let active = view.ledger.active.unwrap();
    assert!(
        restarted
            .current_store(
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                true
            )
            .is_err()
    );
    assert!(
        restarted
            .current_store(
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision,
                false
            )
            .is_ok()
    );
    assert!(
        state
            .current_store(
                &active.task_id,
                view.ledger.generation,
                view.ledger.revision + 1,
                true
            )
            .is_err()
    );
}

fn exited_owner() -> String {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert!(child.wait().unwrap().success());
    format!("{pid}-1")
}

fn exited_process_identity() -> ProcessIdentity {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert!(child.wait().unwrap().success());
    ProcessIdentity {
        pid,
        executable: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        start_token: None,
    }
}

fn live_current_process_identity() -> ProcessIdentity {
    let pid = std::process::id();
    ProcessIdentity {
        pid,
        executable: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        start_token: crate::task_process::process_start_token(pid),
    }
}

fn team_start_event(
    generation: u64,
    revision: u64,
    role: &str,
    step: &str,
    team: TeamRecord,
    process_identity: Option<ProcessIdentity>,
) -> AttemptEvent {
    let attempt_id = format!("{generation}:{revision}:{role}");
    AttemptEvent {
        id: format!("{attempt_id}:start"),
        sequence: revision * 2,
        attempt_id,
        step_id: step.into(),
        state: AttemptState::Running,
        summary: "记录团队步骤执行意图".into(),
        process_identity,
        stop: None,
        team: Some(team),
    }
}

fn team_result_event(
    generation: u64,
    revision: u64,
    role: &str,
    step: &str,
    state: AttemptState,
    team: TeamRecord,
) -> AttemptEvent {
    let attempt_id = format!("{generation}:{revision}:{role}");
    AttemptEvent {
        id: format!("{attempt_id}:result"),
        sequence: revision * 2 + 1,
        attempt_id,
        step_id: step.into(),
        state,
        summary: "团队步骤结果摘要".into(),
        process_identity: None,
        stop: Some(StopEvidence {
            requested: false,
            confirmed: true,
            reason: "进程正常退出".into(),
        }),
        team: Some(team),
    }
}

fn complete_team_document(
    store: &DocumentStore,
    generation: u64,
    process_identity: Option<ProcessIdentity>,
) -> Document {
    store
        .record(team_start_event(
            generation,
            2,
            "2",
            "planner",
            TeamRecord::default(),
            process_identity.clone(),
        ))
        .unwrap();
    store
        .record(team_result_event(
            generation,
            2,
            "2",
            "planner",
            AttemptState::Reported,
            TeamRecord {
                assignments: vec![crate::task_document::Assignment {
                    title: "唯一分工".into(),
                    assignee: "执行者".into(),
                    acceptance: "给出验证证据".into(),
                }],
                session_hash: Some("a".repeat(64)),
                ..Default::default()
            },
        ))
        .unwrap();
    store
        .record(team_start_event(
            generation,
            3,
            "3",
            "agent-1",
            TeamRecord::default(),
            process_identity.clone(),
        ))
        .unwrap();
    store
        .record(team_result_event(
            generation,
            3,
            "3",
            "agent-1",
            AttemptState::Reported,
            TeamRecord {
                session_hash: Some("b".repeat(64)),
                ..Default::default()
            },
        ))
        .unwrap();
    let prefix = store.snapshot().unwrap();
    let bound = crate::task_document::team_review_input_sha256(&prefix, 8, None).unwrap();
    store
        .record(team_start_event(
            generation,
            4,
            "7",
            "team-reviewer",
            TeamRecord {
                input_sha256: Some(bound),
                ..Default::default()
            },
            process_identity,
        ))
        .unwrap();
    let passed = team_result_event(
        generation,
        4,
        "7",
        "team-reviewer",
        AttemptState::Reported,
        TeamRecord {
            session_hash: Some("c".repeat(64)),
            ..Default::default()
        },
    );
    let mut rejected = passed.clone();
    rejected.state = AttemptState::Unknown;
    rejected.team = Some(TeamRecord::default());
    let (document, accepted) = store
        .record_team_review_result(passed, rejected, 8)
        .unwrap();
    assert!(accepted);
    document
}

fn blocked_team_document(
    store: &DocumentStore,
    generation: u64,
    result_state: AttemptState,
) -> Document {
    assert!(matches!(
        result_state,
        AttemptState::Blocked | AttemptState::Failed
    ));
    store
        .record(team_start_event(
            generation,
            2,
            "2",
            "planner",
            TeamRecord::default(),
            Some(exited_process_identity()),
        ))
        .unwrap();
    store
        .record(team_result_event(
            generation,
            2,
            "2",
            "planner",
            AttemptState::Reported,
            TeamRecord {
                assignments: vec![crate::task_document::Assignment {
                    title: "唯一分工".into(),
                    assignee: "执行者".into(),
                    acceptance: "给出验证证据".into(),
                }],
                session_hash: Some("a".repeat(64)),
                ..Default::default()
            },
        ))
        .unwrap();
    if result_state == AttemptState::Failed {
        store
            .record(team_start_event(
                generation,
                3,
                "3",
                "agent-1",
                TeamRecord::default(),
                Some(exited_process_identity()),
            ))
            .unwrap();
        store
            .record(team_result_event(
                generation,
                3,
                "3",
                "agent-1",
                AttemptState::Reported,
                TeamRecord {
                    session_hash: Some("b".repeat(64)),
                    ..Default::default()
                },
            ))
            .unwrap();
        store
            .record(team_start_event(
                generation,
                4,
                "7",
                "team-reviewer",
                TeamRecord::default(),
                Some(exited_process_identity()),
            ))
            .unwrap();
        store
            .record(team_result_event(
                generation,
                4,
                "7",
                "team-reviewer",
                AttemptState::Failed,
                TeamRecord {
                    session_hash: Some("c".repeat(64)),
                    ..Default::default()
                },
            ))
            .unwrap();
        return store.snapshot().unwrap();
    }
    store
        .record(team_start_event(
            generation,
            3,
            "3",
            "agent-1",
            TeamRecord::default(),
            Some(exited_process_identity()),
        ))
        .unwrap();
    store
        .record(team_result_event(
            generation,
            3,
            "3",
            "agent-1",
            result_state,
            TeamRecord {
                session_hash: Some("b".repeat(64)),
                ..Default::default()
            },
        ))
        .unwrap();
    store.snapshot().unwrap()
}

fn record_legacy_complete(store: &DocumentStore) -> Document {
    let identity = exited_process_identity();
    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "执行意图".into(),
            process_identity: Some(identity.clone()),
            stop: None,
            team: None,
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: "1:2:0:result".into(),
            sequence: 5,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Reported,
            summary: "执行回报".into(),
            process_identity: None,
            stop: Some(StopEvidence {
                requested: false,
                confirmed: true,
                reason: "进程正常退出".into(),
            }),
            team: None,
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: "1:3:1:start".into(),
            sequence: 6,
            attempt_id: "1:3:1".into(),
            step_id: "reviewer".into(),
            state: AttemptState::Running,
            summary: "验收意图".into(),
            process_identity: Some(identity),
            stop: None,
            team: None,
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: "1:3:1:result".into(),
            sequence: 7,
            attempt_id: "1:3:1".into(),
            step_id: "reviewer".into(),
            state: AttemptState::Reported,
            summary: "验收通过".into(),
            process_identity: None,
            stop: Some(StopEvidence {
                requested: false,
                confirmed: true,
                reason: "进程正常退出".into(),
            }),
            team: None,
        })
        .unwrap();
    store
        .record_evidence(EVIDENCE_CHECKER_VERSION, true, true)
        .unwrap()
}

#[test]
fn restart_recovery_preserves_plan_and_rejects_old_tickets() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let view = old.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.unwrap().task_id;
    let new = TaskLedgerState::default();
    new.configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let recovered = new.recover(&projects, &task, 1, 1, false).unwrap();
    assert_eq!(recovered.document, view.document);
    assert_eq!(recovered.ledger.revision, 2);
    let active = recovered.ledger.active.unwrap();
    assert!(!active.recovery_required);
    assert_eq!(active.phase, "recoveredReserved");
    assert!(old.current_store(&task, 1, 1, true).is_err());
    assert!(old.current_store(&task, 1, 2, true).is_err());
    assert!(new.recover(&projects, &task, 1, 1, true).is_err());
    new.ledger()
        .unwrap()
        .cancel_reservation(&new.owner_id, &task, 1, 2)
        .unwrap();
    assert!(new.workbench().unwrap().ledger.active.is_none());
}

#[test]
fn live_owner_unknown_identity_and_dispatched_tasks_stay_occupied() {
    for owner in [format!("{}-1", std::process::id()), "legacy-unknown".into()] {
        let (_workdir, mut old, projects, project) = configured();
        old.owner_id = owner;
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        let new = TaskLedgerState::default();
        new.configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        assert!(new.recover(&projects, &task, 1, 1, false).is_err());
        assert!(new.recover(&projects, &task, 1, 1, true).is_err());
        assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 1);
        old.ledger()
            .unwrap()
            .set_phase(&old.owner_id, &task, 1, 1, Phase::Running)
            .unwrap();
        assert!(new.recover(&projects, &task, 1, 2, true).is_err());
    }
}

#[test]
fn recovery_needs_registered_project_but_release_does_not_remove_documents() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let view = old.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.unwrap().task_id;
    let new = TaskLedgerState::default();
    new.configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let empty = ProjectStore::default();
    assert!(
        new.recover(&empty, &task, 1, 1, false)
            .unwrap_err()
            .contains("重新登记")
    );
    let released = new.recover(&empty, &task, 1, 1, true).unwrap();
    assert!(released.ledger.active.is_none());
    assert_eq!(
        old.document_store(&task, 1).unwrap().snapshot().unwrap(),
        view.document.unwrap()
    );
}

#[test]
fn a_document_execution_event_blocks_reservation_recovery() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let view = old.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.unwrap().task_id;
    old.document_store(&task, 1)
        .unwrap()
        .record(crate::task_document::AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: crate::task_document::AttemptState::Running,
            summary: "intent".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    let new = TaskLedgerState::default();
    new.configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    assert!(
        new.recover(&projects, &task, 1, 1, true)
            .unwrap_err()
            .contains("执行记录")
    );
    assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 1);
}

#[test]
fn dispatched_recovery_exposes_process_evidence_without_releasing_occupancy() {
    let (_workdir, state, projects, project) = configured();
    let view = state.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.as_ref().unwrap().task_id.clone();
    state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task, 1, 1, Phase::RecoveryRequired)
        .unwrap();
    state
        .document_store(&task, 1)
        .unwrap()
        .record(crate::task_document::AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: crate::task_document::AttemptState::Running,
            summary: "intent".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();

    let current = state.workbench().unwrap();
    let recovery = current.recovery.unwrap();
    assert_eq!(recovery.attempts[0].observation, "launchUncertain");
    assert!(!recovery.all_exited);
    assert_eq!(current.ledger.active.unwrap().phase, "recoveryRequired");
    assert!(state.resume_after_recovery(&task, 1, 2).is_err());
}

#[test]
fn idle_dispatch_exposes_and_recovers_same_owner_interruption() {
    for phase in [Phase::Running, Phase::Verifying, Phase::Pausing] {
        let (_workdir, state, projects, project) = configured();
        let view = state
            .create_task(&projects, input(project.clone()))
            .unwrap();
        let task = view.ledger.active.unwrap().task_id;
        let ledger = state.ledger().unwrap();
        ledger
            .set_phase(&state.owner_id, &task, 1, 1, phase)
            .unwrap();
        let pid = exited_owner().split('-').next().unwrap().parse().unwrap();
        state
            .document_store(&task, 1)
            .unwrap()
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                process_identity: Some(crate::task_document::ProcessIdentity {
                    pid,
                    executable: "fixture".into(),
                    start_token: None,
                }),
                stop: None,
                team: None,
            })
            .unwrap();

        // An active relay must not be mistaken for an interrupted one.
        state.runtime.active.lock().unwrap().insert(
            task.clone(),
            ActiveDispatch {
                token: 1,
                task_id: task.clone(),
                project_id: project.clone(),
                generation: 1,
                control: crate::task_process::ProcessControl::new(),
            },
        );
        let running = state.workbench().unwrap();
        assert!(running.dispatch_active);
        assert!(!running.ledger.active.unwrap().recovery_required);
        assert!(running.recovery.is_none());
        assert!(state.resume_after_recovery(&task, 1, 2).is_err());
        state.runtime.active.lock().unwrap().remove(&task);

        let before = ledger.snapshot().unwrap();
        let interrupted = state.workbench().unwrap();
        assert!(!interrupted.dispatch_active);
        assert!(interrupted.ledger.active.unwrap().recovery_required);
        assert!(interrupted.recovery.unwrap().all_exited);
        assert_eq!(ledger.snapshot().unwrap(), before);
        let resumed = state.resume_after_recovery(&task, 1, 2).unwrap();
        assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
        assert_eq!(resumed.ledger.revision, 4);
        assert!(state.resume_after_recovery(&task, 1, 2).is_err());
    }
}

#[test]
fn idle_dispatch_with_unconfirmed_launch_remains_occupied() {
    let (_workdir, state, projects, project) = configured();
    let view = state.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.unwrap().task_id;
    let ledger = state.ledger().unwrap();
    ledger
        .set_phase(&state.owner_id, &task, 1, 1, Phase::Pausing)
        .unwrap();
    state
        .document_store(&task, 1)
        .unwrap()
        .record(crate::task_document::AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: crate::task_document::AttemptState::Running,
            summary: "intent".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    let before = ledger.snapshot().unwrap();
    assert!(!state.workbench().unwrap().recovery.unwrap().all_exited);
    assert!(state.resume_after_recovery(&task, 1, 2).is_err());
    assert_eq!(ledger.snapshot().unwrap(), before);
}

#[test]
fn restart_during_running_exposes_recovery_without_rewriting_the_ledger() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let view = old.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.unwrap().task_id;
    old.ledger()
        .unwrap()
        .set_phase(&old.owner_id, &task, 1, 1, Phase::Running)
        .unwrap();
    old.document_store(&task, 1)
        .unwrap()
        .record(crate::task_document::AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: crate::task_document::AttemptState::Running,
            summary: "intent".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    let restarted = TaskLedgerState::default();
    restarted
        .configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let current = restarted.workbench().unwrap();
    assert!(current.ledger.active.unwrap().recovery_required);
    let recovery = current
        .recovery
        .expect("crashed running tasks need a recovery assessment");
    assert_eq!(recovery.attempts[0].observation, "launchUncertain");
    assert!(!recovery.all_exited);
    assert!(restarted.resume_after_recovery(&task, 1, 2).is_err());
    assert_eq!(old.ledger().unwrap().snapshot().unwrap().revision, 2);
}

#[test]
fn dispatched_recovery_can_be_reclaimed_once_all_old_attempts_exited() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let view = old.create_task(&projects, input(project)).unwrap();
    let task = view.ledger.active.as_ref().unwrap().task_id.clone();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    old.ledger()
        .unwrap()
        .set_phase(&old.owner_id, &task, 1, 1, Phase::RecoveryRequired)
        .unwrap();
    old.document_store(&task, 1)
        .unwrap()
        .record(crate::task_document::AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: crate::task_document::AttemptState::Running,
            summary: "intent".into(),
            process_identity: Some(crate::task_document::ProcessIdentity {
                pid,
                executable: std::env::current_exe().unwrap().to_string_lossy().into(),
                start_token: None,
            }),
            stop: None,
            team: None,
        })
        .unwrap();
    let recovered = TaskLedgerState::default();
    recovered
        .configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let current = recovered.workbench().unwrap();
    assert!(current.recovery.unwrap().all_exited);
    let resumed = recovered.resume_after_recovery(&task, 1, 2).unwrap();
    assert_eq!(resumed.ledger.revision, 3);
    assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
    assert!(recovered.resume_after_recovery(&task, 1, 2).is_err());
}

#[test]
fn crashed_coordinator_can_be_reclaimed_from_running_verifying_or_pausing() {
    for phase in [
        Phase::Running,
        Phase::Verifying,
        Phase::Pausing,
        Phase::WaitingInput,
    ] {
        let (_workdir, mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let view = old.create_task(&projects, input(project)).unwrap();
        let task = view.ledger.active.unwrap().task_id;
        old.ledger()
            .unwrap()
            .set_phase(&old.owner_id, &task, 1, 1, phase)
            .unwrap();
        let pid = old.owner_id.split('-').next().unwrap().parse().unwrap();
        let store = old.document_store(&task, 1).unwrap();
        store
            .record(crate::task_document::AttemptEvent {
                id: "1:2:0:start".into(),
                sequence: 4,
                attempt_id: "1:2:0".into(),
                step_id: "worker".into(),
                state: crate::task_document::AttemptState::Running,
                summary: "intent".into(),
                process_identity: Some(crate::task_document::ProcessIdentity {
                    pid,
                    executable: "fixture".into(),
                    start_token: None,
                }),
                stop: None,
                team: None,
            })
            .unwrap();
        let before = store.snapshot().unwrap();
        let restarted = TaskLedgerState::default();
        restarted
            .configure(old.path.lock().unwrap().clone().unwrap())
            .unwrap();
        assert!(restarted.workbench().unwrap().recovery.unwrap().all_exited);
        let resumed = restarted.resume_after_recovery(&task, 1, 2).unwrap();
        assert_eq!(resumed.ledger.active.unwrap().phase, "recoveredReserved");
        assert_eq!(resumed.ledger.revision, 3);
        assert_eq!(store.snapshot().unwrap(), before);
        assert!(
            old.ledger()
                .unwrap()
                .set_phase(&old.owner_id, &task, 1, 2, Phase::Running)
                .is_err()
        );
        assert!(restarted.resume_after_recovery(&task, 1, 2).is_err());
    }
}

fn controlled_dispatch_fixture(link: Option<SessionLink>) -> (Snapshot, Document, SessionInfo) {
    let project = std::env::temp_dir().canonicalize().unwrap();
    let project_path = project.to_string_lossy().into_owned();
    (
        Snapshot {
            revision: 2,
            generation: 1,
            active: Some(ActiveTask {
                task_id: "task-controlled".into(),
                project_id: project_path.clone(),
                owner_id: "owner".into(),
                phase: Phase::Reserved,
            }),
        },
        Document {
            revision: 1,
            plan: TaskPlan {
                task_id: "task-controlled".into(),
                generation: 1,
                project_id: project_path.clone(),
                goal: "核对本地材料".into(),
                owner: "owner".into(),
                scope: "只读".into(),
                output_dir: project_path.clone(),
                steps: vec![],
            },
            source: None,
            events: vec![],
            artifacts: vec![],
            evidence: None,
            session_link: link,
            session_link_history: Vec::new(),
            authorizations: Vec::new(),
            external_receipts: Vec::new(),
            readonly_query_evidence: Vec::new(),
            readonly_query_refresh_checks: Vec::new(),
            diagnostic_reports: Vec::new(),
            manual_decisions: Vec::new(),
        },
        SessionInfo {
            id: "session-controlled".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path,
            title: None,
            cli_session_id: None,
            schedule_task_available: None,
            reattached: None,
            replay_gap: None,
            reattach_notice: None,
            daemon_failure_reason: None,
        },
    )
}

#[test]
fn controlled_dispatch_requires_a_matching_live_session_link() {
    let (snapshot, document, info) = controlled_dispatch_fixture(None);
    let error =
        validate_controlled_dispatch(&snapshot, &document, &info, &info.id, "task-controlled", 1)
            .unwrap_err();
    assert!(error.contains("关联"));

    let link = SessionLink {
        id: info.id.clone(),
        tool_id: info.tool_id.clone(),
        tool_name: info.tool_name.clone(),
        project_path: info.project_path.clone(),
    };
    let (snapshot, document, info) = controlled_dispatch_fixture(Some(link));
    assert_eq!(
        validate_controlled_dispatch(&snapshot, &document, &info, &info.id, "task-controlled", 1,)
            .unwrap(),
        Cli::Claude
    );
}

#[test]
fn queued_source_session_must_match_the_target_project_without_mutating_the_ledger() {
    let (_fixture, state, projects, project) = configured();
    let other_project = "/other-project";
    let source_session = SessionInfo {
        id: "source-session-1".into(),
        tool_id: "claude".into(),
        tool_name: "Claude Code".into(),
        project_path: other_project.into(),
        title: None,
        cli_session_id: None,
        schedule_task_available: None,
        daemon_failure_reason: None,
        reattached: None,
        replay_gap: None,
        reattach_notice: None,
    };
    let before = state.ledger().unwrap().queue_snapshot().unwrap();
    let error = super::commands::enqueue_workbench_task_with_source(
        &state,
        &projects,
        Some(&source_session),
        "queued-mismatch",
        &project,
        "request-mismatch",
        "来源会话不应跨项目排队",
    )
    .unwrap_err();
    assert_eq!(error, "来源会话不属于当前项目，不能排队");
    assert_eq!(state.ledger().unwrap().queue_snapshot().unwrap(), before);
}

#[test]
fn queued_source_session_from_the_target_project_is_preserved_on_the_queue_item() {
    let (_fixture, state, projects, project) = configured();
    let source_session = SessionInfo {
        id: "source-session-1".into(),
        tool_id: "claude".into(),
        tool_name: "Claude Code".into(),
        project_path: project.clone(),
        title: None,
        cli_session_id: None,
        schedule_task_available: None,
        daemon_failure_reason: None,
        reattached: None,
        replay_gap: None,
        reattach_notice: None,
    };
    let queued = super::commands::enqueue_workbench_task_with_source(
        &state,
        &projects,
        Some(&source_session),
        "queued-match",
        &project,
        "request-match",
        "来源会话同项目排队",
    )
    .unwrap();
    assert_eq!(queued.queue.len(), 1);
    assert_eq!(queued.queue[0].task_id, "queued-match");
    assert_eq!(queued.queue[0].project_id, project);
    assert_eq!(
        queued.queue[0].request_source_session_id.as_deref(),
        Some("source-session-1")
    );
}

#[test]
fn controlled_dispatch_blocks_effective_unresolved_receipts_until_manual_reconciliation() {
    let link = SessionLink {
        id: "session-controlled".into(),
        tool_id: "claude".into(),
        tool_name: "Claude Code".into(),
        project_path: std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into(),
    };
    let (snapshot, mut document, info) = controlled_dispatch_fixture(Some(link));
    document.external_receipts.push(ExternalReceipt {
        receipt_id: "receipt-controlled".into(),
        operation_kind: "teambition_create".into(),
        external_system: "teambition".into(),
        external_object: "project-controlled".into(),
        action: "teambition_create".into(),
        authorization_id: "auth-controlled".into(),
        idempotency_key: "request-controlled".into(),
        status: "UNKNOWN".into(),
        detail: "等待人工核对".into(),
        artifact_binding_sha256: "a".repeat(64),
        recorded_at_ms: 1,
        awaiting_result: false,
        verified_execution: false,
        manual_reconciliation: None,
    });
    let error =
        validate_controlled_dispatch(&snapshot, &document, &info, &info.id, "task-controlled", 1)
            .unwrap_err();
    assert!(error.contains("尚未人工核实"), "{error}");
    document.external_receipts[0].manual_reconciliation =
        Some(crate::task_document::ManualReconciliation {
            result: MANUAL_VERIFIED_SUCCEEDED.into(),
            basis: "已人工核对外部状态".into(),
            recorded_at_ms: 2,
        });
    assert_eq!(
        validate_controlled_dispatch(&snapshot, &document, &info, &info.id, "task-controlled", 1,)
            .unwrap(),
        Cli::Claude
    );
}

#[test]
fn controlled_dispatch_resolves_codex_sessions_to_the_codex_relay() {
    for tool_id in ["codex", "codex-cli"] {
        let (snapshot, mut document, mut info) = controlled_dispatch_fixture(None);
        info.tool_id = tool_id.into();
        info.tool_name = "Codex".into();
        document.session_link = Some(SessionLink {
            id: info.id.clone(),
            tool_id: info.tool_id.clone(),
            tool_name: info.tool_name.clone(),
            project_path: info.project_path.clone(),
        });
        assert_eq!(
            validate_controlled_dispatch(
                &snapshot,
                &document,
                &info,
                &info.id,
                "task-controlled",
                1,
            )
            .unwrap(),
            Cli::Codex
        );
    }
}

#[test]
fn controlled_dispatch_rejects_cross_project_and_unsupported_tool() {
    let link = SessionLink {
        id: "session-controlled".into(),
        tool_id: "claude".into(),
        tool_name: "Claude Code".into(),
        project_path: std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into(),
    };
    let (snapshot, document, info) = controlled_dispatch_fixture(Some(link));
    let mut unrelated_revision = snapshot.clone();
    unrelated_revision.revision = u64::MAX;
    assert_eq!(
        validate_controlled_dispatch(
            &unrelated_revision,
            &document,
            &info,
            &info.id,
            "task-controlled",
            1,
        )
        .unwrap(),
        Cli::Claude
    );
    let mut wrong_task = snapshot.clone();
    wrong_task.active.as_mut().unwrap().task_id = "other-task".into();
    assert!(
        validate_controlled_dispatch(
            &wrong_task,
            &document,
            &info,
            &info.id,
            "task-controlled",
            1,
        )
        .unwrap_err()
        .contains("版本")
    );
    let mut wrong_phase = snapshot.clone();
    wrong_phase.active.as_mut().unwrap().phase = Phase::Running;
    assert!(
        validate_controlled_dispatch(
            &wrong_phase,
            &document,
            &info,
            &info.id,
            "task-controlled",
            1,
        )
        .unwrap_err()
        .contains("版本")
    );
    let mut other = info.clone();
    other.project_path = "C:\\other-project".into();
    assert!(
        validate_controlled_dispatch(
            &snapshot,
            &document,
            &other,
            &other.id,
            "task-controlled",
            1,
        )
        .unwrap_err()
        .contains("所属项目")
    );

    let mut unsupported = info;
    unsupported.tool_id = "agy".into();
    unsupported.tool_name = "Agy".into();
    let mut unsupported_document = document;
    unsupported_document.session_link.as_mut().unwrap().tool_id = "agy".into();
    unsupported_document
        .session_link
        .as_mut()
        .unwrap()
        .tool_name = "Agy".into();
    assert!(
        validate_controlled_dispatch(
            &snapshot,
            &unsupported_document,
            &unsupported,
            &unsupported.id,
            "task-controlled",
            1,
        )
        .unwrap_err()
        .contains("暂不支持")
    );

    let (mut stale_snapshot, stale_document, stale_info) =
        controlled_dispatch_fixture(Some(SessionLink {
            id: "session-controlled".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into(),
        }));
    stale_snapshot.generation = 2;
    assert!(
        validate_controlled_dispatch(
            &stale_snapshot,
            &stale_document,
            &stale_info,
            &stale_info.id,
            "task-controlled",
            1,
        )
        .unwrap_err()
        .contains("版本")
    );
}

#[test]
fn controlled_dispatch_precheck_and_activation_reject_diagnostic_documents() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let ledger_revision = created.ledger.revision;
    let store = state.document_store(&task_id, 1).unwrap();
    let before = store.snapshot().unwrap();
    let (with_query, changed) = store
        .record_query_evidence_without_notification(
            before.revision,
            &diagnostic_evidence("RUNNING", None),
            None,
        )
        .unwrap();
    assert!(changed);

    let runtime = state.runtime.lock_active();
    let sessions = SessionManager::default();
    let precheck = state
        .prepare_controlled_dispatch_holding_runtime(
            &runtime,
            &sessions,
            &task_id,
            1,
            ledger_revision,
            "missing-session",
        )
        .err()
        .expect("预检应拒绝诊断文档");
    assert!(precheck.contains("自动拆解并派发"), "{precheck}");
    drop(runtime);

    let ticket = Ticket {
        task_id: task_id.clone(),
        project_id: project.clone(),
        owner_id: state.owner_id.clone(),
        generation: 1,
        revision: ledger_revision,
    };
    let plan = RelayPlan {
        project_dir: std::path::PathBuf::from(&project).canonicalize().unwrap(),
        goal: with_query.plan.goal.clone(),
        worker: Cli::Claude,
        reviewer: Cli::Claude,
        timeout: std::time::Duration::from_secs(5),
    };
    let runtime = state.runtime.lock_active();
    let activation = state
        .start_controlled_dispatch_holding_runtime(runtime, ticket, plan, store)
        .unwrap_err();
    assert!(activation.contains("自动拆解并派发"), "{activation}");
    assert!(state.runtime.lock_active().is_empty());
}

#[test]
fn dispatch_slot_read_and_activation_ignore_other_slot_revision() {
    let (fixture, state, projects, project) = configured();
    let second_project_dir = fixture.0.with_file_name(format!(
        "{}-second",
        fixture.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir(&second_project_dir).unwrap();
    let _second_project_guard = WorkbenchFixture(second_project_dir.clone());
    let second_project = projects
        .add(&second_project_dir.to_string_lossy())
        .unwrap()
        .id;
    let first = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let first_active = first.ledger.active.unwrap();
    let first_generation = first_active.generation;
    let first_task = first_active.task_id;
    let first_ledger_revision = first.ledger.revision;
    state
        .ledger()
        .unwrap()
        .set_max_active_main_tasks(first_ledger_revision, 2)
        .unwrap();
    let second = state
        .create_task(&projects, input(second_project.clone()))
        .unwrap();
    let second_active = second.ledger.active.unwrap();
    let other_running = state
        .ledger()
        .unwrap()
        .advance_phase_exact(
            &second_project,
            &state.owner_id,
            &second_active.task_id,
            second_active.generation,
            Phase::Reserved,
            Phase::Running,
        )
        .unwrap();
    assert!(other_running.revision > first_ledger_revision);

    let (snapshot, store) = state
        .current_dispatch_store(&first_task, first_generation)
        .unwrap();
    assert_eq!(snapshot.revision, other_running.revision);
    assert_eq!(snapshot.active.unwrap().phase, Phase::Reserved);
    assert_eq!(store.snapshot().unwrap().plan.task_id, first_task);
    assert!(
        state
            .current_dispatch_store(&first_task, first_generation + 1)
            .is_err()
    );

    let ticket = Ticket {
        task_id: first_task.clone(),
        project_id: project.clone(),
        owner_id: state.owner_id.clone(),
        generation: first_generation,
        revision: first_ledger_revision,
    };
    let activated = state
        .activate_dispatch_holding_runtime(state.runtime.lock_active(), &ticket, &store, |_, _| {
            Ok(())
        })
        .unwrap();
    let runtime = state.runtime.lock_active();
    assert!(runtime.contains_key(&first_task));
    let active_dispatch = runtime.get(&first_task).unwrap();
    assert_eq!(active_dispatch.project_id, project);
    assert_eq!(active_dispatch.generation, first_generation);
    assert_eq!(active_dispatch.token, activated.1);
    drop(runtime);
    state.runtime.lock_active().clear();

    let wrong_generation = Ticket {
        generation: first_generation + 1,
        ..Ticket {
            task_id: first_task.clone(),
            project_id: project.clone(),
            owner_id: state.owner_id.clone(),
            generation: first_generation,
            revision: first_ledger_revision,
        }
    };
    assert!(
        state
            .activate_dispatch_holding_runtime(
                state.runtime.lock_active(),
                &wrong_generation,
                &store,
                |_, _| Ok(()),
            )
            .is_err()
    );
    assert!(state.runtime.lock_active().is_empty());

    state
        .ledger()
        .unwrap()
        .advance_phase_exact(
            &project,
            &state.owner_id,
            &first_task,
            first_generation,
            Phase::Reserved,
            Phase::Running,
        )
        .unwrap();
    let runtime = state.runtime.lock_active();
    let phase_error = state
        .activate_dispatch_holding_runtime(runtime, &ticket, &store, |active, _| {
            if active.phase != Phase::Reserved {
                return Err("阶段已变化".into());
            }
            Ok(())
        })
        .err()
        .expect("阶段变化时应拒绝激活");
    assert!(phase_error.contains("阶段"));
    assert!(state.runtime.lock_active().is_empty());

    let restarted = TaskLedgerState::with_owner_for_test("another-owner");
    restarted
        .configure(state.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let owner_error = restarted
        .current_dispatch_store(&first_task, first_generation)
        .err()
        .expect("错误归属应被拒绝");
    assert!(owner_error.contains("归属"), "{owner_error}");
    let restarted_ticket = Ticket {
        task_id: first_task.clone(),
        project_id: project.clone(),
        owner_id: restarted.owner_id.clone(),
        generation: first_generation,
        revision: first_ledger_revision,
    };
    let owner_activation_error = restarted
        .activate_dispatch_holding_runtime(
            restarted.runtime.lock_active(),
            &restarted_ticket,
            &store,
            |_, _| Ok(()),
        )
        .err()
        .expect("错误归属的激活应被拒绝");
    assert!(!owner_activation_error.is_empty());
    assert!(restarted.runtime.lock_active().is_empty());
    state
        .ledger()
        .unwrap()
        .advance_phase_exact(
            &project,
            &state.owner_id,
            &first_task,
            first_generation,
            Phase::Running,
            Phase::RecoveryRequired,
        )
        .unwrap();
    assert!(
        state
            .current_dispatch_store(&first_task, first_generation)
            .is_err()
    );
}

#[test]
fn legacy_evidence_with_added_diagnostics_cannot_complete_but_can_be_ended_manually() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let legacy = record_legacy_complete(&store);
    let (with_query, changed) = store
        .record_query_evidence_without_notification(
            legacy.revision,
            &diagnostic_evidence("RUNNING", None),
            None,
        )
        .unwrap();
    assert!(changed);
    assert!(!store.evidence_valid_for_document(&with_query));
    assert!(
        store
            .record_evidence(EVIDENCE_CHECKER_VERSION, true, true)
            .is_err()
    );

    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before_document = store.snapshot().unwrap();
    let rejected = state
        .release_completed(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap_err();
    assert!(rejected.contains("独立证据"), "{rejected}");

    let ended = state
        .manual_end(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap();
    assert!(ended.ledger.active.is_none());
}

#[test]
fn legacy_team_pass_with_added_diagnostics_requires_review_but_can_be_ended_manually() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let legacy_team = complete_team_document(&store, 1, Some(exited_process_identity()));
    assert!(store.evidence_valid_for_document(&legacy_team));
    let (with_query, changed) = store
        .record_query_evidence_without_notification(
            legacy_team.revision,
            &diagnostic_evidence("RUNNING", None),
            None,
        )
        .unwrap();
    assert!(changed);
    assert!(crate::task_document::document_involves_diagnostics(
        &with_query
    ));
    assert!(!store.evidence_valid_for_document(&with_query));

    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before_document = store.snapshot().unwrap();
    let rejected = state
        .release_completed(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap_err();
    assert!(rejected.contains("独立证据"), "{rejected}");
    let ended = state
        .manual_end(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap();
    assert!(ended.ledger.active.is_none());
}

#[test]
fn release_completed_accepts_valid_team_evidence_and_records_manual_decision() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let name = format!("{task_id}-versioned.txt");
    let path = std::path::PathBuf::from(&store.snapshot().unwrap().plan.output_dir).join(&name);
    std::fs::write(&path, "version one").unwrap();
    store.reference(&name, "第一版").unwrap();
    std::fs::write(&path, "version two").unwrap();
    let versioned = store.reference(&name, "第二版").unwrap();
    assert_eq!(versioned.artifacts.len(), 2);
    let document = complete_team_document(&store, 1, Some(exited_process_identity()));
    assert_eq!(document.artifacts.len(), 2);
    assert_eq!(
        document
            .evidence
            .as_ref()
            .map(|evidence| evidence.checker_version.as_str()),
        Some(TEAM_EVIDENCE_CHECKER_VERSION)
    );
    assert!(store.evidence_valid_for_document(&document));
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before_document = store.snapshot().unwrap();
    let snapshot = state.workbench().unwrap();
    assert!(snapshot.evidence_valid);
    assert!(snapshot.all_processes_exited);

    let released = state
        .release_completed(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap();
    assert!(released.ledger.active.is_none());
    let recorded = store.snapshot().unwrap();
    assert_eq!(recorded.revision, before_document.revision + 1);
    assert_eq!(recorded.evidence, before_document.evidence);
    assert_eq!(recorded.events, before_document.events);
    assert_eq!(recorded.artifacts, before_document.artifacts);
    assert_eq!(recorded.manual_decisions.len(), 1);
    let decision = &recorded.manual_decisions[0];
    assert_eq!(decision.kind, ManualDecisionKind::ManualCompletion);
    assert_eq!(decision.document_revision, before_document.revision);
    assert_eq!(decision.ledger_revision, waiting.revision);
    assert_eq!(decision.evidence, before_document.evidence);
    assert!(decision.artifact_binding_matches(&recorded));
    assert!(store.evidence_valid_for_document(&recorded));
}

#[test]
fn release_completed_accepts_valid_legacy_two_role_evidence() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let document = record_legacy_complete(&store);
    assert_eq!(
        document.evidence.as_ref().unwrap().checker_version,
        EVIDENCE_CHECKER_VERSION
    );
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before_document = store.snapshot().unwrap();
    let snapshot = state.workbench().unwrap();
    assert!(snapshot.evidence_valid);
    assert!(snapshot.all_processes_exited);
    let released = state
        .release_completed(&task_id, 1, waiting.revision, before_document.revision)
        .unwrap();
    assert!(released.ledger.active.is_none());
    let recorded = store.snapshot().unwrap();
    assert_eq!(recorded.revision, before_document.revision + 1);
    assert_eq!(recorded.evidence, before_document.evidence);
    assert_eq!(recorded.manual_decisions.len(), 1);
    let decision = &recorded.manual_decisions[0];
    assert_eq!(decision.kind, ManualDecisionKind::ManualCompletion);
    assert_eq!(decision.document_revision, before_document.revision);
    assert_eq!(decision.ledger_revision, waiting.revision);
    assert_eq!(decision.evidence, before_document.evidence);
    assert!(store.evidence_valid_for_document(&recorded));
}

#[test]
fn manual_end_accepts_blocked_and_failed_waiting_tasks_without_evidence() {
    for result_state in [AttemptState::Blocked, AttemptState::Failed] {
        let (_workdir, state, projects, project) = configured();
        let created = state.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = state.document_store(&task_id, 1).unwrap();
        let before_document = blocked_team_document(&store, 1, result_state);
        let waiting = state
            .ledger()
            .unwrap()
            .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
            .unwrap();
        assert!(!state.workbench().unwrap().evidence_valid);
        let ended = state
            .manual_end(&task_id, 1, waiting.revision, before_document.revision)
            .unwrap();
        assert!(ended.ledger.active.is_none());
        let recorded = store.snapshot().unwrap();
        assert_eq!(recorded.revision, before_document.revision + 1);
        assert_eq!(recorded.events, before_document.events);
        assert_eq!(recorded.artifacts, before_document.artifacts);
        assert_eq!(recorded.manual_decisions.len(), 1);
        let decision = &recorded.manual_decisions[0];
        assert_eq!(decision.kind, ManualDecisionKind::ManualEnd);
        assert_eq!(decision.document_revision, before_document.revision);
        assert_eq!(decision.ledger_revision, waiting.revision);
        assert!(decision.evidence.is_none());
        assert!(decision.artifact_binding.is_none());
    }
}

#[test]
fn manual_end_accepts_recovered_reserved_task_without_evidence() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let created = old.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let recovered = TaskLedgerState::default();
    recovered
        .configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let view = recovered.recover(&projects, &task_id, 1, 1, false).unwrap();
    assert_eq!(
        view.ledger.active.as_ref().unwrap().phase,
        "recoveredReserved"
    );
    let store = recovered.document_store(&task_id, 1).unwrap();
    store
        .record(team_start_event(
            1,
            2,
            "2",
            "planner",
            TeamRecord::default(),
            Some(exited_process_identity()),
        ))
        .unwrap();
    let document = store.snapshot().unwrap();
    let ended = recovered
        .manual_end(&task_id, 1, view.ledger.revision, document.revision)
        .unwrap();
    assert!(ended.ledger.active.is_none());
    let recorded = store.snapshot().unwrap();
    assert_eq!(recorded.revision, document.revision + 1);
    assert_eq!(recorded.manual_decisions.len(), 1);
    assert_eq!(
        recorded.manual_decisions[0].kind,
        ManualDecisionKind::ManualEnd
    );
    assert_eq!(
        recorded.manual_decisions[0].document_revision,
        document.revision
    );
    assert_eq!(
        recorded.manual_decisions[0].ledger_revision,
        view.ledger.revision
    );
}

#[test]
fn release_rejects_stale_ledger_and_document_revisions_without_mutation() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let document = complete_team_document(&store, 1, Some(exited_process_identity()));
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    let before_ledger = state.ledger().unwrap().snapshot().unwrap();
    let before_document = store.snapshot().unwrap();
    assert!(
        state
            .release_completed(&task_id, 1, waiting.revision - 1, document.revision)
            .is_err()
    );
    assert!(
        state
            .release_completed(&task_id, 1, waiting.revision, document.revision - 1)
            .is_err()
    );
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), before_ledger);
    assert_eq!(store.snapshot().unwrap(), before_document);
}

#[test]
fn release_rejects_real_artifact_change_without_mutation() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let name = format!("{task_id}-artifact.txt");
    store
        .write_text_artifact(&name, "审查产物", "before")
        .unwrap();
    let document = complete_team_document(&store, 1, Some(exited_process_identity()));
    let output_dir = std::path::PathBuf::from(&document.plan.output_dir);
    let waiting = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
        .unwrap();
    std::fs::write(output_dir.join(&name), "after").unwrap();
    let before_ledger = state.ledger().unwrap().snapshot().unwrap();
    let before_document = store.snapshot().unwrap();
    let snapshot = state.workbench().unwrap();
    assert!(!snapshot.evidence_valid);
    assert!(snapshot.all_processes_exited);
    let error = state
        .release_completed(&task_id, 1, waiting.revision, document.revision)
        .unwrap_err();
    assert!(error.contains("独立证据"));
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), before_ledger);
    assert_eq!(store.snapshot().unwrap(), before_document);
}

#[test]
fn release_and_manual_end_reject_missing_and_live_process_identities() {
    for identity in [None, Some(live_current_process_identity())] {
        let (_workdir, state, projects, project) = configured();
        let created = state.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = state.document_store(&task_id, 1).unwrap();
        let document = complete_team_document(&store, 1, identity);
        let waiting = state
            .ledger()
            .unwrap()
            .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
            .unwrap();
        let before_ledger = state.ledger().unwrap().snapshot().unwrap();
        let before_document = store.snapshot().unwrap();
        let snapshot = state.workbench().unwrap();
        assert!(!snapshot.all_processes_exited);
        assert!(
            state
                .release_completed(&task_id, 1, waiting.revision, document.revision)
                .unwrap_err()
                .contains("尚未全部确认退出")
        );
        assert!(
            state
                .manual_end(&task_id, 1, waiting.revision, document.revision)
                .unwrap_err()
                .contains("尚未全部确认退出")
        );
        assert_eq!(state.ledger().unwrap().snapshot().unwrap(), before_ledger);
        assert_eq!(store.snapshot().unwrap(), before_document);
    }
}

#[test]
fn manual_end_rejects_unresolved_external_receipt_without_mutation() {
    for awaiting_result in [true, false] {
        let (_workdir, state, projects, project) = configured();
        let created = state.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = state.document_store(&task_id, 1).unwrap();
        blocked_team_document(&store, 1, AttemptState::Blocked);
        let waiting = state
            .ledger()
            .unwrap()
            .set_phase(&state.owner_id, &task_id, 1, 1, Phase::WaitingInput)
            .unwrap();
        let binding = "a".repeat(64);
        let authorized = store
            .record_authorization(crate::task_document::AuthorizationRecord {
                authorization_id: format!("auth-{awaiting_result}"),
                idempotency_key: format!("{task_id}-auth-{awaiting_result}"),
                user: "owner".into(),
                object: "project-1".into(),
                action: "teambition_create".into(),
                scope: "single".into(),
                artifact_binding_sha256: binding.clone(),
                granted_at_ms: 10,
                expires_at_ms: None,
            })
            .unwrap();
        store
            .reserve_external_receipt(
                authorized.revision,
                crate::task_document::ExternalReceipt {
                    receipt_id: format!("receipt-{awaiting_result}"),
                    operation_kind: "teambition_create".into(),
                    external_system: "teambition".into(),
                    external_object: "project-1".into(),
                    action: "teambition_create".into(),
                    authorization_id: format!("auth-{awaiting_result}"),
                    idempotency_key: format!("{task_id}-request-{awaiting_result}"),
                    status: "UNKNOWN".into(),
                    detail: "等待外部结果".into(),
                    artifact_binding_sha256: binding,
                    recorded_at_ms: 20,
                    awaiting_result: true,
                    verified_execution: false,
                    manual_reconciliation: None,
                },
            )
            .unwrap();
        if !awaiting_result {
            let pending = store
                .snapshot()
                .unwrap()
                .external_receipts
                .last()
                .unwrap()
                .clone();
            store
                .complete_external_receipt(&pending, "UNKNOWN", "等待外部核实".into())
                .unwrap();
        }
        let document = store.snapshot().unwrap();
        let before_ledger = state.ledger().unwrap().snapshot().unwrap();
        let error = state
            .manual_end(&task_id, 1, waiting.revision, document.revision)
            .unwrap_err();
        assert!(
            error.contains(if awaiting_result {
                "等待结果"
            } else {
                "UNKNOWN"
            }),
            "{error}"
        );
        assert_eq!(state.ledger().unwrap().snapshot().unwrap(), before_ledger);
        assert_eq!(store.snapshot().unwrap(), document);
    }
}

#[test]
fn manual_reconciliation_rejects_current_backend_while_awaiting_result() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    seed_reconciliation_receipt(&store, "receipt-live", "request-live", true);
    let ledger = state.ledger().unwrap().snapshot().unwrap();
    let document = store.snapshot().unwrap();
    let view = state.workbench().unwrap();
    let entry = &view.external_receipt_reconciliation[0];
    assert!(!entry.eligible);
    assert!(
        entry
            .blocker
            .as_deref()
            .unwrap_or_default()
            .contains("正在等待外部结果")
    );
    let input = reconciliation_input(
        "receipt-live",
        MANUAL_VERIFIED_SUCCEEDED,
        "人工核对外部结果",
    );
    let error = state
        .preview_external_reconciliation(
            &task_id,
            1,
            ledger.revision,
            document.revision,
            "receipt-live",
        )
        .unwrap_err();
    assert!(error.contains("正在等待外部结果"), "{error}");
    let error = state
        .reconcile_external_receipt(&task_id, 1, ledger.revision, document.revision, input)
        .unwrap_err();
    assert!(error.contains("正在等待外部结果"), "{error}");
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), ledger);
    assert_eq!(store.snapshot().unwrap(), document);
}

#[test]
fn manual_reconciliation_checks_runtime_versions_input_and_notifies_only_on_write() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let original = seed_reconciliation_receipt(&store, "receipt-1", "request-1", false);
    let before_ledger = state.ledger().unwrap().snapshot().unwrap();
    let before_document = store.snapshot().unwrap();
    let input = reconciliation_input(
        "receipt-1",
        MANUAL_VERIFIED_SUCCEEDED,
        "人工核对外部最终状态",
    );
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    while changes.try_recv().is_ok() {}

    {
        let mut runtime = state.runtime.lock_active();
        runtime.insert(
            task_id.clone(),
            ActiveDispatch {
                token: 1,
                task_id: task_id.clone(),
                project_id: project.clone(),
                generation: 1,
                control: crate::task_process::ProcessControl::new(),
            },
        );
    }
    let runtime_view = state.workbench().unwrap();
    assert!(!runtime_view.external_receipt_reconciliation[0].eligible);
    assert!(
        runtime_view.external_receipt_reconciliation[0]
            .blocker
            .as_deref()
            .unwrap_or_default()
            .contains("受控执行仍在收尾")
    );
    let error = state
        .preview_external_reconciliation(
            &task_id,
            1,
            before_ledger.revision,
            before_document.revision,
            "receipt-1",
        )
        .unwrap_err();
    assert!(error.contains("受控执行仍在收尾"), "{error}");
    assert!(
        state
            .reconcile_external_receipt(
                &task_id,
                1,
                before_ledger.revision,
                before_document.revision,
                input.clone(),
            )
            .is_err()
    );
    assert_eq!(store.snapshot().unwrap(), before_document);
    state.runtime.lock_active().remove(&task_id);

    assert!(
        state
            .preview_external_reconciliation(
                &task_id,
                1,
                before_ledger.revision + 1,
                before_document.revision,
                "receipt-1",
            )
            .is_err()
    );
    let error = state
        .preview_external_reconciliation(
            &task_id,
            1,
            before_ledger.revision,
            before_document.revision + 1,
            "receipt-1",
        )
        .unwrap_err();
    assert!(error.contains("任务文档已变化"), "{error}");
    let malformed = reconciliation_input(
        "receipt-1",
        MANUAL_VERIFIED_SUCCEEDED,
        "包含非法控制字符\u{1}",
    );
    let error = state
        .reconcile_external_receipt(
            &task_id,
            1,
            before_ledger.revision,
            before_document.revision,
            malformed,
        )
        .unwrap_err();
    assert!(error.contains("禁止控制字符"), "{error}");
    assert_eq!(store.snapshot().unwrap(), before_document);
    assert!(changes.try_recv().is_err());

    let updated = state
        .reconcile_external_receipt(
            &task_id,
            1,
            before_ledger.revision,
            before_document.revision,
            input.clone(),
        )
        .unwrap();
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), before_ledger);
    let reconciled = &updated.document.as_ref().unwrap().external_receipts[0];
    assert_eq!(reconciled.receipt_id, original.receipt_id);
    assert_eq!(reconciled.status, original.status);
    assert_eq!(reconciled.awaiting_result, original.awaiting_result);
    assert_eq!(reconciled.verified_execution, original.verified_execution);
    assert_eq!(
        reconciled.manual_reconciliation.as_ref().unwrap().result,
        MANUAL_VERIFIED_SUCCEEDED
    );
    let updated_document_revision = updated.document.as_ref().unwrap().revision;

    let repeated = state
        .reconcile_external_receipt(
            &task_id,
            1,
            before_ledger.revision,
            updated_document_revision,
            input.clone(),
        )
        .unwrap();
    assert_eq!(
        repeated.document.unwrap().revision,
        updated_document_revision
    );
    assert!(changes.try_recv().is_err());

    let conflict =
        reconciliation_input("receipt-1", MANUAL_VERIFIED_FAILED, "人工核对外部最终状态");
    assert!(
        state
            .reconcile_external_receipt(
                &task_id,
                1,
                before_ledger.revision,
                updated_document_revision,
                conflict,
            )
            .is_err()
    );
    assert!(
        state
            .reconcile_external_receipt(
                &task_id,
                1,
                before_ledger.revision,
                before_document.revision,
                input,
            )
            .is_err()
    );
    let after_conflict = store.snapshot().unwrap();
    assert_eq!(after_conflict.revision, updated_document_revision);

    state
        .cancel_reservation(&task_id, 1, before_ledger.revision)
        .unwrap();
    let cancelled = state.ledger().unwrap().snapshot().unwrap();
    assert!(cancelled.active.is_none());
    let error = state
        .preview_external_reconciliation(
            &task_id,
            1,
            cancelled.revision,
            updated_document_revision,
            "receipt-1",
        )
        .unwrap_err();
    assert!(error.contains("没有当前主任务"), "{error}");
    assert!(
        state
            .reconcile_external_receipt(
                &task_id,
                1,
                cancelled.revision,
                updated_document_revision,
                reconciliation_input(
                    "receipt-1",
                    MANUAL_VERIFIED_SUCCEEDED,
                    "人工核对外部最终状态",
                ),
            )
            .is_err()
    );
    assert_eq!(store.snapshot().unwrap(), after_conflict);
}

#[test]
fn manual_reconciliation_accepts_exited_owner_in_legacy_recovery_phases() {
    for phase in ["reserved", "recoveryRequired", "recoveredReserved"] {
        let (_workdir, mut old, projects, project) = configured();
        old.owner_id = exited_owner();
        let created = old.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = old.document_store(&task_id, 1).unwrap();
        seed_reconciliation_receipt(&store, "receipt-old", "request-old", true);
        let ledger_path = old.path.lock().unwrap().clone().unwrap();
        let ledger_revision = match phase {
            "reserved" => old.ledger().unwrap().snapshot().unwrap().revision,
            "recoveryRequired" => {
                old.ledger()
                    .unwrap()
                    .set_phase(
                        &old.owner_id,
                        &task_id,
                        1,
                        old.ledger().unwrap().snapshot().unwrap().revision,
                        Phase::RecoveryRequired,
                    )
                    .unwrap()
                    .revision
            }
            "recoveredReserved" => {
                let recovered_owner = exited_owner();
                old.ledger()
                    .unwrap()
                    .recover_reservation(&recovered_owner, &task_id, 1, 1, false)
                    .unwrap()
                    .revision
            }
            _ => unreachable!(),
        };
        let current = TaskLedgerState::default();
        current.configure(ledger_path).unwrap();
        let before = current.ledger().unwrap().snapshot().unwrap();
        let document_revision = current
            .document_store(&task_id, 1)
            .unwrap()
            .snapshot()
            .unwrap()
            .revision;
        let preview = current
            .preview_external_reconciliation(
                &task_id,
                1,
                ledger_revision,
                document_revision,
                "receipt-old",
            )
            .unwrap();
        assert_eq!(preview.status, "UNKNOWN");
        assert!(preview.awaiting_result);
        assert!(!preview.verified_execution);
        let updated = current
            .reconcile_external_receipt(
                &task_id,
                1,
                ledger_revision,
                document_revision,
                reconciliation_input(
                    "receipt-old",
                    MANUAL_VERIFIED_FAILED,
                    "人工核对旧后端遗留回执",
                ),
            )
            .unwrap();
        assert_eq!(current.ledger().unwrap().snapshot().unwrap(), before);
        let updated = updated.document.unwrap();
        let receipt = &updated.external_receipts[0];
        assert_eq!(receipt.status, "UNKNOWN");
        assert!(receipt.awaiting_result);
        assert!(!receipt.verified_execution);
        assert!(receipt.manual_reconciliation.is_some());
        assert!(!receipt.is_unresolved());
    }
}

#[test]
fn manual_reconciliation_rejects_live_or_unproven_old_owner() {
    for owner in [format!("{}-1", std::process::id()), "legacy-unknown".into()] {
        let (_workdir, mut old, projects, project) = configured();
        old.owner_id = owner;
        let created = old.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = old.document_store(&task_id, 1).unwrap();
        seed_reconciliation_receipt(&store, "receipt-old", "request-old", false);
        let ledger_path = old.path.lock().unwrap().clone().unwrap();
        let current = TaskLedgerState::default();
        current.configure(ledger_path).unwrap();
        let before_ledger = current.ledger().unwrap().snapshot().unwrap();
        let before_document = current
            .document_store(&task_id, 1)
            .unwrap()
            .snapshot()
            .unwrap();
        let view = current.workbench().unwrap();
        let entry = &view.external_receipt_reconciliation[0];
        assert!(!entry.eligible);
        assert!(
            entry
                .blocker
                .as_deref()
                .unwrap_or_default()
                .contains("仍存活或无法证明")
        );
        let error = current
            .preview_external_reconciliation(
                &task_id,
                1,
                before_ledger.revision,
                before_document.revision,
                "receipt-old",
            )
            .unwrap_err();
        assert!(error.contains("仍存活或无法证明"), "{error}");
        assert!(
            current
                .reconcile_external_receipt(
                    &task_id,
                    1,
                    before_ledger.revision,
                    before_document.revision,
                    reconciliation_input(
                        "receipt-old",
                        MANUAL_VERIFIED_SUCCEEDED,
                        "尝试核实未退出旧后端",
                    ),
                )
                .is_err()
        );
        assert_eq!(current.ledger().unwrap().snapshot().unwrap(), before_ledger);
        assert_eq!(
            current
                .document_store(&task_id, 1)
                .unwrap()
                .snapshot()
                .unwrap(),
            before_document
        );
    }
}

#[test]
fn manual_reconciliation_unlocks_cancel_only_after_every_receipt_is_resolved() {
    let (_workdir, state, projects, project) = configured();
    let created = state.create_task(&projects, input(project)).unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let first = seed_reconciliation_receipt(&store, "receipt-first", "request-first", false);
    let second = seed_reconciliation_receipt(&store, "receipt-second", "request-second", false);
    let ledger_revision = state.ledger().unwrap().snapshot().unwrap().revision;

    let error = state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap_err();
    assert!(error.contains("receipt-first"), "{error}");
    let document = store.snapshot().unwrap();
    state
        .reconcile_external_receipt(
            &task_id,
            1,
            ledger_revision,
            document.revision,
            reconciliation_input(
                "receipt-first",
                MANUAL_VERIFIED_SUCCEEDED,
                "人工核对第一条回执",
            ),
        )
        .unwrap();
    let error = state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap_err();
    assert!(error.contains("receipt-second"), "{error}");
    let document = store.snapshot().unwrap();
    state
        .reconcile_external_receipt(
            &task_id,
            1,
            ledger_revision,
            document.revision,
            reconciliation_input(
                "receipt-second",
                MANUAL_VERIFIED_FAILED,
                "人工核对第二条回执",
            ),
        )
        .unwrap();
    state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap();
    assert!(state.ledger().unwrap().snapshot().unwrap().active.is_none());
    let final_document = store.snapshot().unwrap();
    for (receipt, original) in final_document.external_receipts.iter().zip([first, second]) {
        assert_eq!(receipt.status, original.status);
        assert_eq!(receipt.awaiting_result, original.awaiting_result);
        assert_eq!(receipt.verified_execution, original.verified_execution);
        assert!(receipt.manual_reconciliation.is_some());
    }
}

fn seed_reconciliation_receipt(
    store: &DocumentStore,
    receipt_id: &str,
    idempotency_key: &str,
    awaiting_result: bool,
) -> ExternalReceipt {
    let binding = "d".repeat(64);
    let authorized = store
        .record_authorization(AuthorizationRecord {
            authorization_id: "auth-reconcile".into(),
            idempotency_key: "auth-reconcile-key".into(),
            user: "owner".into(),
            object: "project-reconcile".into(),
            action: "teambition_create".into(),
            scope: "single".into(),
            artifact_binding_sha256: binding.clone(),
            granted_at_ms: 10,
            expires_at_ms: None,
        })
        .unwrap();
    let receipt = ExternalReceipt {
        receipt_id: receipt_id.into(),
        operation_kind: "teambition_create".into(),
        external_system: "teambition".into(),
        external_object: "project-reconcile".into(),
        action: "teambition_create".into(),
        authorization_id: "auth-reconcile".into(),
        idempotency_key: idempotency_key.into(),
        status: "UNKNOWN".into(),
        detail: "等待人工核对".into(),
        artifact_binding_sha256: binding,
        recorded_at_ms: 20,
        awaiting_result,
        verified_execution: false,
        manual_reconciliation: None,
    };
    if awaiting_result {
        store
            .reserve_external_receipt(authorized.revision, receipt.clone())
            .unwrap();
    } else {
        store.record_external_receipt(receipt.clone()).unwrap();
    }
    receipt
}

fn reconciliation_input(
    receipt_id: &str,
    result: &str,
    basis: &str,
) -> ExternalReceiptReconciliationInput {
    ExternalReceiptReconciliationInput {
        receipt_id: receipt_id.into(),
        result: result.into(),
        basis: basis.into(),
    }
}

fn external_operation_input(
    artifact_id: String,
    idempotency_key: &str,
    external_object: &str,
) -> ExternalOperationInput {
    ExternalOperationInput {
        operation_kind: "teambition_create".into(),
        external_system: "teambition".into(),
        external_object: external_object.into(),
        action: "teambition_create".into(),
        authorization_id: "auth-ext".into(),
        idempotency_key: idempotency_key.into(),
        artifact_ids: vec![artifact_id],
        content: Some("外部需求".into()),
        note: None,
        status_name: None,
    }
}

fn external_receipt_input(
    artifact_id: String,
    idempotency_key: &str,
    status: &str,
) -> ExternalReceiptInput {
    ExternalReceiptInput {
        receipt_id: format!("manual-{idempotency_key}"),
        operation_kind: "teambition_create".into(),
        external_system: "teambition".into(),
        external_object: "project-1".into(),
        action: "teambition_create".into(),
        authorization_id: "auth-ext".into(),
        idempotency_key: idempotency_key.into(),
        status: status.into(),
        detail: "人工登记外部回执".into(),
        artifact_ids: vec![artifact_id],
    }
}

fn operation_context<'a>(
    task_id: &'a str,
    ledger_revision: u64,
    document_revision: u64,
    binding: &'a str,
) -> ExternalOperationContext<'a> {
    ExternalOperationContext {
        task_id,
        generation: 1,
        expected_revision: ledger_revision,
        document_revision,
        binding,
    }
}

fn external_operation_setup(
    state: &TaskLedgerState,
    projects: &ProjectStore,
    project: String,
    expires_at_ms: Option<u64>,
) -> (
    String,
    DocumentStore,
    ExternalOperationInput,
    u64,
    String,
    u64,
) {
    let created = state.create_task(projects, input(project)).unwrap();
    let ledger_revision = created.ledger.revision;
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    let name = format!("{task_id}-external.md");
    let document = store
        .write_text_artifact(&name, "外部操作草案", "# 外部操作草案\n")
        .unwrap();
    let artifact_id = document.artifacts[0].id.clone();
    let binding = document
        .artifact_binding(std::slice::from_ref(&artifact_id))
        .unwrap();
    let authorized = store
        .record_authorization(AuthorizationRecord {
            authorization_id: "auth-ext".into(),
            idempotency_key: "auth-ext-key".into(),
            user: "owner".into(),
            object: "project-1".into(),
            action: "teambition_create".into(),
            scope: "one task".into(),
            artifact_binding_sha256: binding.clone(),
            granted_at_ms: 1,
            expires_at_ms,
        })
        .unwrap();
    let document_revision = authorized.revision;
    let operation = external_operation_input(artifact_id, "request-ext", "project-1");
    (
        task_id,
        store,
        operation,
        document_revision,
        binding,
        ledger_revision,
    )
}

#[test]
fn external_operation_cannot_run_after_reservation_was_cancelled() {
    let (_workdir, state, projects, project) = configured();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&state, &projects, project, None);
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    let _ = changes.try_recv();
    state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap();
    assert!(changes.try_recv().is_ok());
    let before = store.snapshot().unwrap();
    let executed = std::cell::Cell::new(false);
    let error = state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            input,
            || {
                executed.set(true);
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "不应执行".into(),
                }
            },
        )
        .unwrap_err();
    assert!(error.contains("代次或版本"), "{error}");
    assert!(!executed.get());
    assert!(changes.try_recv().is_err());
    assert_eq!(store.snapshot().unwrap(), before);
}

#[test]
fn external_operation_intent_blocks_cancel_and_recovery_until_receipt_resolves() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&old, &projects, project, None);
    let new = TaskLedgerState::default();
    new.configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    let (changes, _wake) = old.take_workbench_change_receiver().unwrap();
    let _ = changes.try_recv();
    let executed = std::cell::Cell::new(false);
    let view = old
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            input,
            || {
                executed.set(true);
                assert!(changes.try_recv().is_ok());
                assert!(old.workbench().is_ok());
                let pending_document = store.snapshot().unwrap();
                assert!(
                    pending_document
                        .external_receipts
                        .last()
                        .unwrap()
                        .awaiting_result
                );
                assert!(
                    old.cancel_reservation(&task_id, 1, ledger_revision)
                        .is_err()
                );
                assert!(
                    new.recover(&projects, &task_id, 1, ledger_revision, true)
                        .unwrap_err()
                        .contains("外部回执")
                );
                assert!(
                    new.recover(&projects, &task_id, 1, ledger_revision, false)
                        .unwrap_err()
                        .contains("外部回执")
                );
                assert_eq!(store.snapshot().unwrap(), pending_document);
                assert_eq!(
                    new.ledger().unwrap().snapshot().unwrap().revision,
                    ledger_revision
                );
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "合成回执".into(),
                }
            },
        )
        .unwrap();
    assert!(executed.get());
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    assert_eq!(view.ledger.active.as_ref().unwrap().task_id, task_id);
    let completed = store.snapshot().unwrap();
    assert!(
        completed
            .external_receipts
            .last()
            .unwrap()
            .verified_execution
    );
    let released = new
        .recover(&projects, &task_id, 1, ledger_revision, true)
        .unwrap();
    assert!(released.ledger.active.is_none());
}

#[test]
fn restart_recovery_blocks_pending_and_unknown_receipts() {
    let (_workdir, mut old, projects, project) = configured();
    old.owner_id = exited_owner();
    let created = old.create_task(&projects, input(project)).unwrap();
    let ledger_revision = created.ledger.revision;
    let task_id = created.ledger.active.unwrap().task_id;
    let store = old.document_store(&task_id, 1).unwrap();
    let name = format!("{task_id}-pending.md");
    let document = store
        .write_text_artifact(&name, "外部操作草案", "# draft\n")
        .unwrap();
    let artifact_id = document.artifacts[0].id.clone();
    let binding = document.artifact_binding(&[artifact_id]).unwrap();
    let authorized = store
        .record_authorization(AuthorizationRecord {
            authorization_id: "auth-ext".into(),
            idempotency_key: "auth-ext-key".into(),
            user: "owner".into(),
            object: "project-1".into(),
            action: "teambition_create".into(),
            scope: "one task".into(),
            artifact_binding_sha256: binding.clone(),
            granted_at_ms: 1,
            expires_at_ms: None,
        })
        .unwrap();
    let pending = ExternalReceipt {
        receipt_id: "receipt-pending".into(),
        operation_kind: "teambition_create".into(),
        external_system: "teambition".into(),
        external_object: "project-1".into(),
        action: "teambition_create".into(),
        authorization_id: "auth-ext".into(),
        idempotency_key: "pending-request".into(),
        status: "UNKNOWN".into(),
        detail: "执行意图已登记".into(),
        artifact_binding_sha256: binding,
        recorded_at_ms: 20,
        awaiting_result: true,
        verified_execution: false,
        manual_reconciliation: None,
    };
    store
        .reserve_external_receipt(authorized.revision, pending.clone())
        .unwrap();
    let pending_document = store.snapshot().unwrap();
    let new = TaskLedgerState::default();
    new.configure(old.path.lock().unwrap().clone().unwrap())
        .unwrap();
    assert!(
        new.recover(&projects, &task_id, 1, ledger_revision, true)
            .unwrap_err()
            .contains("等待结果")
    );
    assert!(
        new.recover(&projects, &task_id, 1, ledger_revision, false)
            .unwrap_err()
            .contains("等待结果")
    );
    assert_eq!(
        new.ledger().unwrap().snapshot().unwrap().revision,
        ledger_revision
    );
    assert_eq!(store.snapshot().unwrap(), pending_document);
    store
        .complete_external_receipt(&pending, "UNKNOWN", "等待外部核实".into())
        .unwrap();
    let unknown_document = store.snapshot().unwrap();
    assert!(
        new.recover(&projects, &task_id, 1, ledger_revision, true)
            .unwrap_err()
            .contains("UNKNOWN")
    );
    assert!(
        new.recover(&projects, &task_id, 1, ledger_revision, false)
            .unwrap_err()
            .contains("UNKNOWN")
    );
    assert_eq!(store.snapshot().unwrap(), unknown_document);
}

#[test]
fn recovered_reserved_second_restart_keeps_resume_and_manual_end_available() {
    for manual in [false, true] {
        let (_workdir, mut first, projects, project) = configured();
        let exited = exited_owner();
        let pid = exited.split_once('-').unwrap().0;
        first.owner_id = format!("{pid}-1");
        let created = first.create_task(&projects, input(project)).unwrap();
        let task_id = created.ledger.active.unwrap().task_id;
        let store = first.document_store(&task_id, 1).unwrap();

        let mut second = TaskLedgerState::default();
        second
            .configure(first.path.lock().unwrap().clone().unwrap())
            .unwrap();
        second.owner_id = format!("{pid}-2");
        let recovered = second
            .recover(&projects, &task_id, 1, created.ledger.revision, false)
            .unwrap();
        assert_eq!(
            recovered.ledger.active.as_ref().unwrap().phase,
            "recoveredReserved"
        );
        store
            .record(team_start_event(
                1,
                2,
                "2",
                "planner",
                TeamRecord::default(),
                Some(exited_process_identity()),
            ))
            .unwrap();
        let document = store.snapshot().unwrap();

        let restarted = TaskLedgerState::default();
        restarted
            .configure(first.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let current = restarted.workbench().unwrap();
        assert_eq!(
            current.ledger.active.as_ref().unwrap().phase,
            "recoveredReserved"
        );
        assert!(current.ledger.active.as_ref().unwrap().recovery_required);
        assert!(current.recovery.unwrap().all_exited);

        let revision = recovered.ledger.revision;
        if manual {
            let ended = restarted
                .manual_end(&task_id, 1, revision, document.revision)
                .unwrap();
            assert!(ended.ledger.active.is_none());
        } else {
            let resumed = restarted
                .resume_after_recovery(&task_id, 1, revision)
                .unwrap();
            assert_eq!(
                resumed.ledger.active.as_ref().unwrap().phase,
                "recoveredReserved"
            );
            assert_eq!(resumed.ledger.revision, revision + 1);
            assert!(!resumed.ledger.active.unwrap().recovery_required);
        }
        let after = store.snapshot().unwrap();
        if manual {
            assert_eq!(after.revision, document.revision + 1);
            assert_eq!(after.manual_decisions.len(), 1);
            assert_eq!(
                after.manual_decisions[0].kind,
                ManualDecisionKind::ManualEnd
            );
            assert_eq!(
                after.manual_decisions[0].document_revision,
                document.revision
            );
        } else {
            assert_eq!(after, document);
        }
    }
}

#[test]
fn recovered_reserved_second_restart_blocks_unresolved_receipts_for_resume_and_end() {
    for awaiting_result in [true, false] {
        let (_workdir, mut first, projects, project) = configured();
        let exited = exited_owner();
        let pid = exited.split_once('-').unwrap().0;
        first.owner_id = format!("{pid}-1");
        let (task_id, store, _input, _document_revision, binding, ledger_revision) =
            external_operation_setup(&first, &projects, project, None);

        let mut second = TaskLedgerState::default();
        second
            .configure(first.path.lock().unwrap().clone().unwrap())
            .unwrap();
        second.owner_id = format!("{pid}-2");
        let recovered = second
            .recover(&projects, &task_id, 1, ledger_revision, false)
            .unwrap();
        assert_eq!(
            recovered.ledger.active.as_ref().unwrap().phase,
            "recoveredReserved"
        );
        store
            .record(team_start_event(
                1,
                2,
                "2",
                "planner",
                TeamRecord::default(),
                Some(exited_process_identity()),
            ))
            .unwrap();
        let pending = ExternalReceipt {
            receipt_id: format!("receipt-second-{awaiting_result}"),
            operation_kind: "teambition_create".into(),
            external_system: "teambition".into(),
            external_object: "project-1".into(),
            action: "teambition_create".into(),
            authorization_id: "auth-ext".into(),
            idempotency_key: format!("second-restart-{awaiting_result}"),
            status: "UNKNOWN".into(),
            detail: "执行意图已登记".into(),
            artifact_binding_sha256: binding,
            recorded_at_ms: 2,
            awaiting_result: true,
            verified_execution: false,
            manual_reconciliation: None,
        };
        store
            .reserve_external_receipt(store.snapshot().unwrap().revision, pending.clone())
            .unwrap();
        if !awaiting_result {
            store
                .complete_external_receipt(&pending, "UNKNOWN", "等待外部核实".into())
                .unwrap();
        }
        let document = store.snapshot().unwrap();

        let restarted = TaskLedgerState::default();
        restarted
            .configure(first.path.lock().unwrap().clone().unwrap())
            .unwrap();
        let ledger = restarted.ledger().unwrap().snapshot().unwrap();
        let expected = if awaiting_result {
            "等待结果"
        } else {
            "UNKNOWN"
        };
        assert!(
            restarted
                .resume_after_recovery(&task_id, 1, recovered.ledger.revision)
                .unwrap_err()
                .contains(expected)
        );
        assert!(
            restarted
                .manual_end(&task_id, 1, recovered.ledger.revision, document.revision)
                .unwrap_err()
                .contains(expected)
        );
        assert_eq!(restarted.ledger().unwrap().snapshot().unwrap(), ledger);
        assert_eq!(store.snapshot().unwrap(), document);
    }
}

#[test]
fn external_operation_duplicate_and_expired_requests_do_not_execute() {
    let (_workdir, state, projects, project) = configured();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&state, &projects, project, None);
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    let _ = changes.try_recv();
    let executed = std::cell::Cell::new(0_u32);
    state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            input,
            || {
                executed.set(executed.get() + 1);
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "合成回执".into(),
                }
            },
        )
        .unwrap();
    assert_eq!(executed.get(), 1);
    assert!(changes.try_recv().is_ok());
    assert!(changes.try_recv().is_err());
    let after = store.snapshot().unwrap();
    let artifact_id = after.artifacts[0].id.clone();
    let duplicate = external_operation_input(artifact_id.clone(), "request-ext", "project-1");
    state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            duplicate,
            || {
                executed.set(executed.get() + 1);
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "重复".into(),
                }
            },
        )
        .unwrap();
    assert_eq!(executed.get(), 1);
    assert_eq!(store.snapshot().unwrap().revision, after.revision);
    assert!(changes.try_recv().is_err());
    let conflict = external_operation_input(artifact_id, "request-ext", "project-2");
    let error = state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            conflict,
            || -> crate::teambition::ExternalExecution { panic!("冲突请求不得执行") },
        )
        .unwrap_err();
    assert!(error.contains("幂等键"), "{error}");
    assert_eq!(executed.get(), 1);

    let (_workdir_expired, expired_state, projects, project) = configured();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&expired_state, &projects, project, Some(2));
    let before = store.snapshot().unwrap();
    let executed = std::cell::Cell::new(false);
    let error = expired_state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            input,
            || {
                executed.set(true);
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "过期".into(),
                }
            },
        )
        .unwrap_err();
    assert!(error.contains("有效期"), "{error}");
    assert!(!executed.get());
    assert_eq!(store.snapshot().unwrap(), before);
}

#[test]
fn external_operation_lock_contention_fails_without_side_effect() {
    let (_workdir, state, projects, project) = configured();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&state, &projects, project, None);
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let owner_id = state.owner_id.clone();
    let holder_task = task_id.clone();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let ledger = crate::task_ledger::Ledger::at(&ledger_path).unwrap();
        ledger
            .with_owned_active_task(&owner_id, &holder_task, 1, ledger_revision, |_| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
            .unwrap();
    });
    entered_rx.recv().unwrap();
    let before = store.snapshot().unwrap();
    let executed = std::cell::Cell::new(false);
    let error = state
        .run_external_operation(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            input,
            || {
                executed.set(true);
                crate::teambition::ExternalExecution {
                    status: "SUCCEEDED",
                    detail: "不应执行".into(),
                }
            },
        )
        .unwrap_err();
    assert!(error.contains("占用"), "{error}");
    assert!(!executed.get());
    assert_eq!(store.snapshot().unwrap(), before);
    release_tx.send(()).unwrap();
    holder.join().unwrap();
}

#[test]
fn cancel_and_external_operation_reject_running_or_dispatched_tasks_without_mutation() {
    let (_workdir, state, projects, project) = configured();
    let (task_id, store, input, document_revision, binding, ledger_revision) =
        external_operation_setup(&state, &projects, project.clone(), None);
    state.runtime.lock_active().insert(
        task_id.clone(),
        ActiveDispatch {
            token: 1,
            task_id: task_id.clone(),
            project_id: project.clone(),
            generation: 1,
            control: crate::task_process::ProcessControl::new(),
        },
    );
    let before = store.snapshot().unwrap();
    assert!(
        state
            .cancel_reservation(&task_id, 1, ledger_revision)
            .unwrap_err()
            .contains("受控执行正在运行")
    );
    let executed = std::cell::Cell::new(false);
    assert!(
        state
            .run_external_operation(
                operation_context(&task_id, ledger_revision, document_revision, &binding),
                input,
                || {
                    executed.set(true);
                    crate::teambition::ExternalExecution {
                        status: "SUCCEEDED",
                        detail: "不应执行".into(),
                    }
                },
            )
            .unwrap_err()
            .contains("受控执行正在运行")
    );
    assert!(!executed.get());
    assert!(
        state
            .recover(&projects, &task_id, 1, ledger_revision, true)
            .unwrap_err()
            .contains("受控执行正在运行")
    );
    assert_eq!(store.snapshot().unwrap(), before);
    state.runtime.lock_active().remove(&task_id);

    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "执行意图".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    let after_event = store.snapshot().unwrap();
    let error = state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap_err();
    assert!(error.contains("执行记录"), "{error}");
    assert_eq!(
        state
            .ledger()
            .unwrap()
            .snapshot()
            .unwrap()
            .active
            .unwrap()
            .task_id,
        task_id
    );
    assert_eq!(store.snapshot().unwrap(), after_event);
}

#[test]
fn release_and_resume_after_recovery_reject_active_dispatch_without_mutation() {
    let (_workdir, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let task_id = created.ledger.active.unwrap().task_id;
    let store = state.document_store(&task_id, 1).unwrap();
    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "执行意图".into(),
            process_identity: Some(exited_process_identity()),
            stop: None,
            team: None,
        })
        .unwrap();
    let recovery = state
        .ledger()
        .unwrap()
        .set_phase(&state.owner_id, &task_id, 1, 1, Phase::RecoveryRequired)
        .unwrap();
    let document = store.snapshot().unwrap();
    state.runtime.lock_active().insert(
        task_id.clone(),
        ActiveDispatch {
            token: 1,
            task_id: task_id.clone(),
            project_id: project.clone(),
            generation: 1,
            control: crate::task_process::ProcessControl::new(),
        },
    );
    for error in [
        state
            .manual_end(&task_id, 1, recovery.revision, document.revision)
            .unwrap_err(),
        state
            .release_completed(&task_id, 1, recovery.revision, document.revision)
            .unwrap_err(),
    ] {
        assert!(error.contains("受控执行仍在运行"), "{error}");
    }
    assert!(
        state
            .resume_after_recovery(&task_id, 1, recovery.revision)
            .unwrap_err()
            .contains("受控执行仍在收尾")
    );
    assert_eq!(state.ledger().unwrap().snapshot().unwrap(), recovery);
    assert_eq!(store.snapshot().unwrap(), document);
    state.runtime.lock_active().remove(&task_id);
}

#[test]
fn manual_external_receipt_runs_under_lock_and_rejects_stale_or_cancelled_tasks() {
    let (_workdir, state, projects, project) = configured();
    let (task_id, store, _input, document_revision, binding, ledger_revision) =
        external_operation_setup(&state, &projects, project, None);
    let artifact_id = store.snapshot().unwrap().artifacts[0].id.clone();
    let (changes, _wake) = state.take_workbench_change_receiver().unwrap();
    let _ = changes.try_recv();
    let stale_error = state
        .record_external_receipt(
            operation_context(&task_id, ledger_revision, document_revision - 1, &binding),
            external_receipt_input(artifact_id.clone(), "manual-key-1", "SUCCEEDED"),
        )
        .unwrap_err();
    assert!(stale_error.contains("任务文档已变化"), "{stale_error}");
    assert_eq!(store.snapshot().unwrap().revision, document_revision);
    assert!(changes.try_recv().is_err());

    let recorded = state
        .record_external_receipt(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            external_receipt_input(artifact_id.clone(), "manual-key-1", "UNKNOWN"),
        )
        .unwrap();
    assert!(recorded.ledger.active.is_some());
    assert!(changes.try_recv().is_ok());
    let after_manual = store.snapshot().unwrap();
    assert_eq!(after_manual.revision, document_revision + 1);
    let receipt = after_manual.external_receipts.last().unwrap();
    assert_eq!(receipt.status, "UNKNOWN");
    assert!(!receipt.awaiting_result);
    let duplicate = state
        .record_external_receipt(
            operation_context(&task_id, ledger_revision, after_manual.revision, &binding),
            external_receipt_input(artifact_id.clone(), "manual-key-1", "UNKNOWN"),
        )
        .unwrap();
    assert!(duplicate.ledger.active.is_some());
    assert_eq!(store.snapshot().unwrap(), after_manual);
    assert!(changes.try_recv().is_err());
    assert!(
        state
            .cancel_reservation(&task_id, 1, ledger_revision)
            .unwrap_err()
            .contains("UNKNOWN")
    );

    let (_workdir_cancelled, cancelled_state, projects, project) = configured();
    let (task_id, store, _input, document_revision, binding, ledger_revision) =
        external_operation_setup(&cancelled_state, &projects, project, None);
    let artifact_id = store.snapshot().unwrap().artifacts[0].id.clone();
    cancelled_state
        .cancel_reservation(&task_id, 1, ledger_revision)
        .unwrap();
    let before = store.snapshot().unwrap();
    let error = cancelled_state
        .record_external_receipt(
            operation_context(&task_id, ledger_revision, document_revision, &binding),
            external_receipt_input(artifact_id, "manual-key-cancel", "UNKNOWN"),
        )
        .unwrap_err();
    assert!(error.contains("代次或版本"), "{error}");
    assert_eq!(store.snapshot().unwrap(), before);
}

#[test]
fn workbench_selected_returns_exact_task_details_for_multiple_active_slots() {
    let (fixture, state, projects, project) = configured();
    let second_project_dir = fixture.0.with_file_name(format!(
        "{}-second",
        fixture.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir(&second_project_dir).unwrap();
    let _second_project_guard = WorkbenchFixture(second_project_dir.clone());
    let second_project = projects
        .add(&second_project_dir.to_string_lossy())
        .unwrap()
        .id;
    let first = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let first_active = first.ledger.active.unwrap();
    let first_generation = first_active.generation;
    let first_task = first_active.task_id;
    state
        .ledger()
        .unwrap()
        .set_max_active_main_tasks(1, 2)
        .unwrap();
    let second = state
        .create_task(&projects, input(second_project.clone()))
        .unwrap();
    let second_active = second.ledger.active.unwrap();
    let second_generation = second_active.generation;
    let second_task = second_active.task_id;

    let first_view = state.workbench_selected(Some(&first_task)).unwrap();
    assert_eq!(first_view.ledger.capacity, 2);
    assert_eq!(first_view.ledger.active_count, 2);
    assert_eq!(
        first_view.selected_task_id.as_deref(),
        Some(first_task.as_str())
    );
    assert_eq!(
        first_view.ledger.active.as_ref().unwrap().task_id,
        first_task
    );
    assert_eq!(
        first_view.document.as_ref().unwrap().plan.task_id,
        first_task
    );
    assert_eq!(
        first_view.document.as_ref().unwrap().plan.project_id,
        project
    );
    assert_eq!(first_view.ledger.active_tasks.len(), 2);

    state
        .ledger()
        .unwrap()
        .advance_phase_exact(
            &second_project,
            &state.owner_id,
            &second_task,
            second_generation,
            Phase::Reserved,
            Phase::Running,
        )
        .unwrap();
    let after_other_advance = state.workbench_selected(Some(&first_task)).unwrap();
    assert_eq!(
        after_other_advance.selected_task_id.as_deref(),
        Some(first_task.as_str())
    );
    assert_eq!(
        after_other_advance.document.as_ref().unwrap().plan.task_id,
        first_task
    );

    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let hook_ledger = Ledger::at(&ledger_path).unwrap();
    let hook_owner = state.owner_id.clone();
    let hook_second_project = second_project.clone();
    let hook_second_task = second_task.clone();
    state.after_workbench_queue_read_for_test(move || {
        hook_ledger
            .advance_phase_exact(
                &hook_second_project,
                &hook_owner,
                &hook_second_task,
                second_generation,
                Phase::Running,
                Phase::Verifying,
            )
            .unwrap();
    });
    let after_hook = state.workbench_selected(Some(&first_task)).unwrap();
    assert_eq!(
        after_hook.selected_task_id.as_deref(),
        Some(first_task.as_str())
    );
    assert_eq!(
        after_hook.document.as_ref().unwrap().plan.task_id,
        first_task
    );
    let refreshed_second = after_hook
        .ledger
        .active_tasks
        .iter()
        .find(|task| task.task_id == second_task)
        .unwrap();
    assert_eq!(refreshed_second.phase, "verifying");

    let target_hook_ledger = Ledger::at(&ledger_path).unwrap();
    let target_hook_project = project.clone();
    let target_hook_task = first_task.clone();
    let target_hook_owner = state.owner_id.clone();
    state.after_workbench_queue_read_for_test(move || {
        target_hook_ledger
            .advance_phase_exact(
                &target_hook_project,
                &target_hook_owner,
                &target_hook_task,
                first_generation,
                Phase::Reserved,
                Phase::Running,
            )
            .unwrap();
    });
    let after_target_advance = state.workbench_selected(Some(&first_task)).unwrap();
    assert_eq!(
        after_target_advance.selected_task_id.as_deref(),
        Some(first_task.as_str())
    );
    assert_eq!(
        after_target_advance.ledger.active.as_ref().unwrap().phase,
        "running"
    );

    let second_view = state.workbench_selected(Some(&second_task)).unwrap();
    assert_eq!(
        second_view.selected_task_id.as_deref(),
        Some(second_task.as_str())
    );
    assert_eq!(
        second_view.document.as_ref().unwrap().plan.task_id,
        second_task
    );
    assert_eq!(
        second_view.document.as_ref().unwrap().plan.project_id,
        second_project
    );
}

#[test]
fn workbench_selected_rejects_replaced_generation_after_first_read() {
    let (_fixture, state, projects, project) = configured();
    let created = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let active = created.ledger.active.unwrap();
    let task_id = active.task_id;
    let generation = active.generation;
    let ledger_path = state.path.lock().unwrap().clone().unwrap();
    let hook_ledger = Ledger::at(&ledger_path).unwrap();
    let hook_project = project.clone();
    let hook_task = task_id.clone();
    let hook_owner = state.owner_id.clone();
    state.after_workbench_queue_read_for_test(move || {
        let revision = hook_ledger.queue_snapshot().unwrap().revision;
        hook_ledger
            .cancel_reservation_exact(&hook_project, &hook_owner, &hook_task, generation, revision)
            .unwrap();
        hook_ledger
            .claim(&hook_task, &hook_project, &hook_owner)
            .unwrap();
    });
    let error = state.workbench_selected(Some(&task_id)).unwrap_err();
    assert!(error.contains("任务状态已变化"), "{error}");
}

#[test]
fn dispatch_runtime_allows_different_projects_and_keeps_documents_independent() {
    let (fixture, state, projects, project) = configured();
    let second_project_dir = fixture.0.with_file_name(format!(
        "{}-second",
        fixture.0.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir(&second_project_dir).unwrap();
    let _second_project_guard = WorkbenchFixture(second_project_dir.clone());
    let second_project = projects
        .add(&second_project_dir.to_string_lossy())
        .unwrap()
        .id;
    let first = state
        .create_task(&projects, input(project.clone()))
        .unwrap();
    let first_active = first.ledger.active.unwrap();
    let first_task = first_active.task_id;
    let first_generation = first_active.generation;
    state
        .ledger()
        .unwrap()
        .set_max_active_main_tasks(1, 2)
        .unwrap();
    let second = state
        .create_task(&projects, input(second_project.clone()))
        .unwrap();
    let second_active = second.ledger.active.unwrap();
    let second_task = second_active.task_id;
    let second_generation = second_active.generation;

    let runtime = &state.runtime;
    runtime
        .activate(ActiveDispatch {
            token: 1,
            task_id: first_task.clone(),
            project_id: project.clone(),
            generation: first_generation,
            control: crate::task_process::ProcessControl::new(),
        })
        .unwrap();
    runtime
        .activate(ActiveDispatch {
            token: 2,
            task_id: second_task.clone(),
            project_id: second_project.clone(),
            generation: second_generation,
            control: crate::task_process::ProcessControl::new(),
        })
        .unwrap();
    assert_eq!(runtime.lock_active().len(), 2);
    let first_view = state.workbench_selected(Some(&first_task)).unwrap();
    let second_view = state.workbench_selected(Some(&second_task)).unwrap();
    assert!(first_view.dispatch_active);
    assert!(second_view.dispatch_active);
    assert!(
        first_view
            .ledger
            .active_tasks
            .iter()
            .all(|task| task.dispatch_active)
    );
    assert!(
        second_view
            .ledger
            .active_tasks
            .iter()
            .all(|task| task.dispatch_active)
    );
    let first_store = state.document_store(&first_task, first_generation).unwrap();
    let second_store = state
        .document_store(&second_task, second_generation)
        .unwrap();
    let second_before = second_store.snapshot().unwrap();
    first_store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "第一项目独立推进".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    assert_eq!(second_store.snapshot().unwrap(), second_before);
    assert_eq!(first_store.snapshot().unwrap().plan.project_id, project);
    assert_eq!(
        second_store.snapshot().unwrap().plan.project_id,
        second_project
    );
    assert!(
        runtime
            .activate(ActiveDispatch {
                token: 3,
                task_id: first_task.clone(),
                project_id: String::new(),
                generation: first_generation,
                control: crate::task_process::ProcessControl::new(),
            })
            .is_err()
    );

    let first_control = runtime
        .lock_active()
        .get(&first_task)
        .unwrap()
        .control
        .clone();
    let second_control = runtime
        .lock_active()
        .get(&second_task)
        .unwrap()
        .control
        .clone();
    first_control.request_stop();
    assert!(!first_control.request_stop());
    assert!(second_control.request_stop());
    runtime.lock_active().remove(&first_task);
    assert!(runtime.lock_active().contains_key(&second_task));
}
