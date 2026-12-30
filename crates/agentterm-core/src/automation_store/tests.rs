use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use rusqlite::{Connection, params};

use super::bot_comms::insert_bot_comm;
use super::write_transaction;
use crate::automation::{
    ApprovalActionRequest, ApprovalDecisionRequest, BotComm, BotCommDeliveryStatus,
    BotCommEdgeType, BotCommPolicyUpdate, BotCommsQuery, CoderResult, InboxItemKind,
    InterjectionMode, LeaseOwnerRole, ProviderRateLimitReport, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS,
    RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS, ReviewerResult, ThreadHandoffQuery, ThreadHandoffRequest,
    WorkflowDispatch, WorkflowDispatchResult, WorkflowInterjectRequest, WorkflowRunStatus,
    WorkflowTransitionResult, WorktreeLeaseRequest, high_risk_action_type,
};
use crate::repository::{
    AttemptRecord, AttemptRole, AttemptStatus, BoardRepository, BoardStatus, BoardTask,
    WorktreeRecord,
};
use crate::repository::{RepositoryError, SqliteBoardRepository};

struct Fixture {
    _directory: PathBuf,
    repository: SqliteBoardRepository,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "agentterm-automation-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        let repository = SqliteBoardRepository::open(directory.join("board.sqlite3")).unwrap();
        repository
            .create_task(&BoardTask {
                id: "task-1".into(),
                project_id: "project-1".into(),
                title: "自动流转".into(),
                source_system: None,
                source_task_id: None,
                source_description: None,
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
            })
            .unwrap();
        repository
            .attach_worktree(&WorktreeRecord {
                id: "worktree-1".into(),
                task_id: "task-1".into(),
                path: directory.join("worktree").to_string_lossy().into_owned(),
                branch: "agentterm/task-1".into(),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
        Self {
            _directory: directory,
            repository,
        }
    }

    fn dispatch(&self, daemon: &str, macro_loops: u32, now: u64) -> WorkflowDispatchResult {
        self.repository
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: "issue-1".into(),
                task_id: "task-1".into(),
                worktree_id: "worktree-1".into(),
                daemon_instance_id: daemon.into(),
                budgets: crate::automation::WorkflowBudgets {
                    max_loops: macro_loops,
                    ..Default::default()
                },
                initial_instruction: None,
                verification_argv: Vec::new(),
                coder_cli: None,
                reviewer_cli: None,
                child_pid: None,
                child_start_ts: None,
                now,
            })
            .unwrap()
    }

    fn coder(&self, run_id: &str, epoch: u64, diff: &str, now: u64) -> WorkflowTransitionResult {
        self.repository
            .record_coder_result(&CoderResult {
                run_id: run_id.into(),
                lease_epoch: epoch,
                thread_id: "thread-1".into(),
                commit_sha: format!("commit-{diff}"),
                base_sha: "base".into(),
                diff_sha: diff.into(),
                exit_code: 0,
                stderr_tail: String::new(),
                now,
            })
            .unwrap()
    }

    fn review(
        &self,
        run_id: &str,
        epoch: u64,
        decision: crate::automation::ReviewDecision,
        now: u64,
    ) -> WorkflowTransitionResult {
        self.repository
            .record_reviewer_decision(&ReviewerResult {
                run_id: run_id.into(),
                lease_epoch: epoch,
                decision,
                summary: "review".into(),
                now,
            })
            .unwrap()
    }
}

fn parallel_request() -> crate::automation::ParallelWorkflowDispatch {
    use crate::automation::{ManagedCli, ParallelWorkflowAssignment, ParallelWorkflowDispatch};

    let assignment = |id: &str| ParallelWorkflowAssignment {
        worktree_id: id.into(),
        instruction: format!("implement {id}"),
        verification_argv: vec!["verify".into(), id.into()],
        coder_cli: ManagedCli::Claude,
        reviewer_cli: ManagedCli::Codex,
        budgets: Default::default(),
    };
    ParallelWorkflowDispatch {
        group_id: "group-1".into(),
        task_id: "task-1".into(),
        assignments: [assignment("worktree-1"), assignment("worktree-2")],
    }
}

fn attach_second_worktree(fixture: &Fixture) {
    fixture
        .repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-2".into(),
            task_id: "task-1".into(),
            path: fixture
                ._directory
                .join("second")
                .to_string_lossy()
                .into_owned(),
            branch: "agentterm/task-1-second".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
}

#[test]
fn parallel_admission_rolls_back_on_second_failure_and_respects_fifo() {
    let fixture = Fixture::new("parallel-rollback");
    let repo = &fixture.repository;
    let request = parallel_request();
    let before = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert!(matches!(
        repo.dispatch_parallel_workflow(&request, 1, "daemon", 1_000),
        Err(RepositoryError::NotFound(_))
    ));
    let after = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(before.revision, after.revision);
    assert!(after.leases.is_empty() && after.runs.is_empty() && after.comms.is_empty());
    assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Todo);
    attach_second_worktree(&fixture);
    let mut duplicate = request.clone();
    duplicate.assignments[1].worktree_id = "worktree-1".into();
    assert!(
        repo.dispatch_parallel_workflow(&duplicate, 1, "daemon", 1_010)
            .is_err()
    );
    repo.enqueue_workflow(&capped_dispatch("queued", 1_020))
        .unwrap();
    assert!(matches!(
        repo.dispatch_parallel_workflow(&request, 1, "daemon", 1_030),
        Err(RepositoryError::Conflict(_))
    ));
    assert_eq!(repo.workflow_queue().unwrap().len(), 1);
}

#[test]
fn board_snapshot_derives_workflow_and_queue_admission() {
    let fixture = Fixture::new("workflow-admission");
    let initial = fixture
        .repository
        .snapshot()
        .unwrap()
        .workflow_admission
        .unwrap();
    assert!(!initial.managed_occupied && !initial.parallel_occupied && !initial.queue_pending);

    let queued = fixture
        .repository
        .enqueue_workflow(&capped_dispatch("queued", 1_000))
        .unwrap();
    let sequence = queued[0].sequence;
    let admission = fixture
        .repository
        .snapshot()
        .unwrap()
        .workflow_admission
        .unwrap();
    assert!(admission.queue_pending);
    assert!(!admission.managed_occupied);
    assert!(!admission.parallel_occupied);

    fixture
        .repository
        .cancel_queued_workflow("task-1", sequence)
        .unwrap();
    let cleared = fixture
        .repository
        .snapshot()
        .unwrap()
        .workflow_admission
        .unwrap();
    assert!(!cleared.queue_pending);

    fixture
        .repository
        .dispatch_workflow(&capped_dispatch("managed", 1_010))
        .unwrap();
    let managed = fixture
        .repository
        .snapshot()
        .unwrap()
        .workflow_admission
        .unwrap();
    assert!(managed.managed_occupied);
    assert!(!managed.parallel_occupied);
    assert!(!managed.queue_pending);
}

#[test]
fn board_snapshot_marks_parallel_groups_globally_without_double_counting() {
    let fixture = Fixture::new("workflow-admission-parallel");
    attach_second_worktree(&fixture);
    let repo = &fixture.repository;
    repo.dispatch_parallel_workflow(&parallel_request(), 1, "daemon", 1_000)
        .unwrap();
    let admission = repo.snapshot().unwrap().workflow_admission.unwrap();
    assert!(admission.parallel_occupied);
    assert!(!admission.managed_occupied);
    assert!(!admission.queue_pending);
    assert_eq!(repo.workflow_dispatch_counts("other").unwrap().0, 1);

    let leases = repo
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap()
        .leases;
    for lease in leases {
        repo.pause_workflow(&lease.run_id, lease.lease_epoch, "manual", 1_010)
            .unwrap();
    }
    repo.abandon_parallel_workflow("group-1", "task-1", 1_020)
        .unwrap();
    let cleared = repo.snapshot().unwrap().workflow_admission.unwrap();
    assert!(!cleared.managed_occupied);
    assert!(!cleared.parallel_occupied);
}

#[test]
fn parallel_retry_after_reopen_cannot_replace_or_restart_a_partition() {
    let fixture = Fixture::new("parallel-retry");
    attach_second_worktree(&fixture);
    let request = parallel_request();
    let first = fixture
        .repository
        .dispatch_parallel_workflow(&request, 1, "daemon", 1_000)
        .unwrap();
    assert!(first.created);
    assert_ne!(first.runs[0].id, first.runs[1].id);
    let repo = SqliteBoardRepository::open(fixture.repository.path()).unwrap();
    let groups = repo.snapshot().unwrap().parallel_groups;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].group_id, "group-1");
    assert_eq!(groups[0].runs, first.runs);
    assert!(!groups[0].released);
    let retry = repo
        .dispatch_parallel_workflow(&request, 1, "new", 1_020)
        .unwrap();
    assert!(!retry.created);
    assert_eq!(retry.runs, first.runs);
    assert_eq!(retry.leases, first.leases);
    let mut changed = request;
    changed.assignments[1].instruction.push_str(" changed");
    assert!(matches!(
        repo.dispatch_parallel_workflow(&changed, 1, "new", 1_025),
        Err(RepositoryError::Conflict(_))
    ));
    assert_eq!(repo.workflow_dispatch_counts("other").unwrap(), (1, false));
    assert!(SqliteBoardRepository::has_occupied_workflow_at(repo.path()).unwrap());
    let normal = capped_dispatch("other", 1_030);
    assert!(repo.dispatch_workflow(&normal).is_err());
    assert!(repo.enqueue_workflow(&normal).is_err());
    let state = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(state.runs.len(), 2);
    assert_eq!(state.leases.len(), 2);
    assert_eq!(state.comms.len(), 2);
    for lease in state.leases {
        assert!(
            repo.abandon_parallel_workflow("group-1", "task-1", 1_035)
                .is_err()
        );
        repo.pause_workflow(&lease.run_id, lease.lease_epoch, "manual", 1_040)
            .unwrap();
    }
    assert_eq!(repo.workflow_dispatch_counts("other").unwrap(), (1, false));
    assert!(repo.dispatch_workflow(&normal).is_err());
    repo.abandon_parallel_workflow("group-1", "task-1", 1_050)
        .unwrap();
    assert!(repo.snapshot().unwrap().parallel_groups[0].released);
    assert_eq!(repo.workflow_dispatch_counts("other").unwrap(), (0, false));
    assert_eq!(
        repo.snapshot().unwrap().tasks[0].status,
        BoardStatus::Blocked
    );
    assert!(repo.dispatch_workflow(&normal).unwrap().created);
}

#[test]
fn parallel_recovery_preserves_one_delivery_and_never_replays_its_sibling() {
    use crate::automation::ReviewDecision;

    let fixture = Fixture::new("parallel-recovery");
    attach_second_worktree(&fixture);
    let repo = &fixture.repository;
    let request = parallel_request();
    let group = repo
        .dispatch_parallel_workflow(&request, 1, "daemon", 1_000)
        .unwrap();
    let [first, second] = &group.runs;
    let lease = group.leases[0].as_ref().unwrap();
    let coder = fixture.coder(&first.id, lease.lease_epoch, "a", 1_100);
    let epoch = coder.lease.lease_epoch;
    repo.record_project_check(&first.id, epoch, "commit-a", 0, 1_120)
        .unwrap();
    repo.record_checkpoint_verification(&first.id, epoch, "commit-a", 1_140)
        .unwrap();
    let review = fixture.review(&first.id, epoch, ReviewDecision::Approve, 1_200);
    let human = review.lease;
    repo.release_worktree_lease_if_present(&human.worktree_id, &first.id, human.lease_epoch)
        .unwrap();
    let reopened = SqliteBoardRepository::open(repo.path()).unwrap();
    reopened
        .recover_orphan_leases("new", 1_250, |_, _| panic!("no child"))
        .unwrap();
    let retry = reopened
        .dispatch_parallel_workflow(&request, 1, "new", 1_260)
        .unwrap();
    assert!(!retry.created);
    assert_eq!(retry.runs[0].status, WorkflowRunStatus::WaitingApproval);
    assert_eq!(retry.runs[1].status, WorkflowRunStatus::Interrupted);
    let recovered = retry.leases[0].as_ref().unwrap();
    assert_eq!(recovered.owner_role, LeaseOwnerRole::Human);
    assert!(recovered.lease_epoch > human.lease_epoch);
    assert!(retry.leases[1].is_none());
    assert!(
        reopened
            .dispatch_workflow(&capped_dispatch("other", 1_270))
            .is_err()
    );
    assert!(
        reopened
            .pending_parallel_delivery("task-1")
            .unwrap()
            .is_none()
    );
    assert_eq!(retry.runs[1].id, second.id);
    reopened
        .pause_workflow(&first.id, recovered.lease_epoch, "operator", 1_280)
        .unwrap();
    reopened
        .abandon_parallel_workflow("group-1", "task-1", 1_290)
        .unwrap();
    assert_eq!(
        reopened.workflow_dispatch_counts("other").unwrap(),
        (0, false)
    );
}

#[test]
fn paused_workflow_resumes_with_a_fresh_epoch_and_audit_comm() {
    let fixture = Fixture::new("resume");
    let dispatched = fixture.dispatch("daemon-before", 3, 1_000);
    let old_epoch = dispatched.lease.lease_epoch;
    fixture
        .repository
        .pause_workflow(&dispatched.run.id, old_epoch, "operator", 1_010)
        .unwrap();

    let resumed = fixture
        .repository
        .resume_workflow(&dispatched.run.id, "daemon-after", 1_020, 1)
        .unwrap();
    assert!(resumed.created);
    assert_eq!(resumed.run.status, WorkflowRunStatus::Running);
    assert!(resumed.run.pause_reason.is_none());
    assert!(resumed.lease.lease_epoch > old_epoch);
    assert_eq!(resumed.lease.daemon_instance_id, "daemon-after");
    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert!(snapshot.comms.iter().any(|comm| {
        comm.run_id == dispatched.run.id && comm.idempotency_key.starts_with("resume:")
    }));
}

#[test]
fn workflow_resume_rejects_running_and_retained_lease_states() {
    let fixture = Fixture::new("resume-reject");
    let dispatched = fixture.dispatch("daemon", 3, 1_000);
    assert!(matches!(
        fixture
            .repository
            .resume_workflow(&dispatched.run.id, "daemon-2", 1_010, 1),
        Err(RepositoryError::Conflict(_))
    ));
    fixture
        .repository
        .pause_workflow_keeping_lease(
            &dispatched.run.id,
            dispatched.lease.lease_epoch,
            "WORKER_TERMINATION_FAILED",
            1_020,
        )
        .unwrap();
    assert!(matches!(
        fixture
            .repository
            .resume_workflow(&dispatched.run.id, "daemon-2", 1_030, 1),
        Err(RepositoryError::LeaseConflict)
    ));
}

#[test]
fn parallel_delivery_requires_both_verified_heads_and_releases_both_leases_atomically() {
    use crate::automation::ReviewDecision;

    let fixture = Fixture::new("parallel-delivery");
    attach_second_worktree(&fixture);
    let repo = &fixture.repository;
    let group = repo
        .dispatch_parallel_workflow(&parallel_request(), 1, "daemon", 1_000)
        .unwrap();
    let state = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    let [first, second] = &group.runs;
    let approve = |run_id: &str, diff: &str| {
        let lease = state
            .leases
            .iter()
            .find(|lease| lease.run_id == run_id)
            .unwrap();
        let coder = fixture.coder(run_id, lease.lease_epoch, diff, 1_100);
        let epoch = coder.lease.lease_epoch;
        let sha = format!("commit-{diff}");
        repo.record_project_check(run_id, epoch, &sha, 0, 1_120)
            .unwrap();
        repo.record_checkpoint_verification(run_id, epoch, &sha, 1_140)
            .unwrap();
        fixture.review(run_id, epoch, ReviewDecision::Approve, 1_200);
    };
    approve(&first.id, "a");
    assert_eq!(
        repo.snapshot().unwrap().tasks[0].status,
        BoardStatus::InProgress
    );
    assert!(repo.pending_parallel_delivery("task-1").unwrap().is_none());
    assert!(repo.pending_managed_delivery("task-1").unwrap().is_none());
    assert!(
        repo.human_finalize_checked("task-1", 1_220, Some((&first.id, "commit-a")))
            .is_err()
    );
    approve(&second.id, "b");
    repo.recover_orphan_leases("restarted", 1_250, |_, _| panic!("no child"))
        .unwrap();
    let recovered = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(recovered.leases.len(), 2);
    for lease in recovered.leases {
        assert_eq!(lease.owner_role, LeaseOwnerRole::Human);
        assert_eq!(lease.daemon_instance_id, "restarted");
    }
    let pair = repo.pending_parallel_delivery("task-1").unwrap().unwrap();
    assert_eq!(pair[0].run_id, first.id);
    assert_eq!(pair[1].run_id, second.id);
    assert!(
        repo.human_finalize_parallel_checked(
            "task-1",
            1_300,
            [(&first.id, "commit-a"), (&second.id, "stale")],
        )
        .is_err()
    );
    let retained = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(retained.leases.len(), 2);
    assert!(
        retained
            .runs
            .iter()
            .all(|run| run.status == WorkflowRunStatus::WaitingApproval)
    );
    repo.human_finalize_parallel_checked(
        "task-1",
        1_310,
        [(&first.id, "commit-a"), (&second.id, "commit-b")],
    )
    .unwrap();
    assert_eq!(repo.snapshot().unwrap().tasks[0].status, BoardStatus::Done);
    let groups = repo.snapshot().unwrap().parallel_groups;
    assert!(groups[0].released);
    for run in &groups[0].runs {
        assert_eq!(run.status, WorkflowRunStatus::Done);
    }
    assert_eq!(repo.workflow_dispatch_counts("other").unwrap(), (0, false));
    assert!(!SqliteBoardRepository::has_occupied_workflow_at(repo.path()).unwrap());
    assert!(
        repo.list_bot_comms(&BotCommsQuery::default())
            .unwrap()
            .leases
            .is_empty()
    );
}

#[test]
fn duplicate_dispatch_is_idempotent_while_the_issue_is_active() {
    let fixture = Fixture::new("idempotent");
    let first = fixture.dispatch("daemon-a", 3, 1_000);
    let second = fixture.dispatch("daemon-a", 3, 1_001);
    assert!(first.created);
    assert!(!second.created);
    assert_eq!(first.run.id, second.run.id);
    assert_eq!(
        fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap()
            .runs
            .len(),
        1
    );
}

#[test]
fn stale_lease_epoch_is_rejected() {
    let fixture = Fixture::new("stale");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let error = fixture
        .repository
        .record_coder_result(&CoderResult {
            run_id: dispatch.run.id,
            lease_epoch: dispatch.lease.lease_epoch.saturating_add(1),
            thread_id: "thread-1".into(),
            commit_sha: "commit".into(),
            base_sha: "base".into(),
            diff_sha: "diff".into(),
            exit_code: 0,
            stderr_tail: String::new(),
            now: 2_000,
        })
        .unwrap_err();
    assert!(matches!(error, RepositoryError::StaleLease));
}

#[test]
fn high_risk_actions_require_idempotent_human_approval() {
    assert_eq!(
        high_risk_action_type("cd repo && git -C repo push origin main"),
        Some("git_push")
    );
    assert_eq!(
        high_risk_action_type("env CI=1 gh pr create --fill"),
        Some("gh_pr_create")
    );
    assert_eq!(
        high_risk_action_type("pnpm --filter web publish"),
        Some("package_publish")
    );
    assert_eq!(high_risk_action_type("git branch push"), None);
    assert_eq!(high_risk_action_type("echo git push"), None);

    let fixture = Fixture::new("approval-gate");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let rejected = fixture
        .repository
        .request_action_approval(&ApprovalActionRequest {
            run_id: dispatch.run.id.clone(),
            action_type: "git_push".into(),
            command: "git status".into(),
            lease_epoch: dispatch.lease.lease_epoch,
            idempotency_key: "not-high-risk".into(),
            now: 1_100,
        });
    assert!(matches!(rejected, Err(RepositoryError::Invalid(_))));

    let request = ApprovalActionRequest {
        run_id: dispatch.run.id.clone(),
        action_type: "git_push".into(),
        command: "git push origin feat/ui".into(),
        lease_epoch: dispatch.lease.lease_epoch,
        idempotency_key: "push-1".into(),
        now: 1_200,
    };
    let pending = fixture
        .repository
        .request_action_approval(&request)
        .unwrap();
    assert!(pending.created);
    assert_eq!(pending.run.status, WorkflowRunStatus::WaitingApproval);
    assert_eq!(pending.lease_epoch, dispatch.lease.lease_epoch + 1);
    let duplicate_pending = fixture
        .repository
        .request_action_approval(&request)
        .unwrap();
    assert!(!duplicate_pending.created);
    let inbox = fixture.repository.inbox_snapshot().unwrap();
    assert_eq!(inbox.approvals.len(), 1);
    assert_eq!(inbox.items.len(), 1);
    assert_eq!(inbox.items[0].kind, InboxItemKind::PendingHighRiskAction);

    let stale = fixture
        .repository
        .decide_action_approval(&ApprovalDecisionRequest {
            approval_id: pending.approval.approval_id.clone(),
            approve: true,
            lease_epoch: dispatch.lease.lease_epoch,
            idempotency_key: "approve-stale".into(),
            decided_by: "human".into(),
            now: 1_300,
        })
        .unwrap_err();
    assert!(matches!(stale, RepositoryError::StaleLease));

    let decision = ApprovalDecisionRequest {
        approval_id: pending.approval.approval_id.clone(),
        approve: true,
        lease_epoch: pending.lease_epoch,
        idempotency_key: "approve-1".into(),
        decided_by: "human".into(),
        now: 1_400,
    };
    let approved = fixture
        .repository
        .decide_action_approval(&decision)
        .unwrap();
    assert!(!approved.duplicate);
    assert_eq!(approved.run.status, WorkflowRunStatus::Running);
    assert_eq!(approved.lease_epoch, pending.lease_epoch + 1);
    let duplicate_decision = fixture
        .repository
        .decide_action_approval(&decision)
        .unwrap();
    assert!(duplicate_decision.duplicate);

    let second_pending = fixture
        .repository
        .request_action_approval(&ApprovalActionRequest {
            run_id: dispatch.run.id.clone(),
            action_type: "gh_pr_create".into(),
            command: "gh pr create --fill".into(),
            lease_epoch: approved.lease_epoch,
            idempotency_key: "pr-1".into(),
            now: 1_500,
        })
        .unwrap();
    let rejected = fixture
        .repository
        .decide_action_approval(&ApprovalDecisionRequest {
            approval_id: second_pending.approval.approval_id.clone(),
            approve: false,
            lease_epoch: second_pending.lease_epoch,
            idempotency_key: "reject-1".into(),
            decided_by: "human".into(),
            now: 1_600,
        })
        .unwrap();
    assert_eq!(rejected.run.status, WorkflowRunStatus::Interrupted);
    assert_eq!(
        rejected.run.pause_reason.as_deref(),
        Some("APPROVAL_REJECTED")
    );
    assert!(
        fixture
            .repository
            .assert_worktree_lease(
                "worktree-1",
                &dispatch.run.id,
                second_pending.lease_epoch,
                1_700,
            )
            .is_ok()
    );
    assert!(
        fixture
            .repository
            .release_worktree_lease_if_present(
                "worktree-1",
                &dispatch.run.id,
                second_pending.lease_epoch,
            )
            .unwrap()
    );
    let inbox = fixture.repository.inbox_snapshot().unwrap();
    assert!(inbox.approvals.is_empty());
    assert!(
        inbox
            .items
            .iter()
            .any(|item| item.kind == InboxItemKind::Interrupted)
    );
}

#[test]
fn workflow_interjection_is_idempotent_and_interrupt_advances_epoch() {
    let fixture = Fixture::new("interject");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    fixture
        .repository
        .attach_lease_child(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            4242,
            Some(77),
            1_100,
        )
        .unwrap();
    let queued = WorkflowInterjectRequest {
        run_id: dispatch.run.id.clone(),
        instruction: "下一轮补测试".into(),
        mode: InterjectionMode::QueueNextTurn,
        idempotency_key: "interject-1".into(),
        lease_epoch: dispatch.lease.lease_epoch,
        now: 1_200,
    };
    let first = fixture.repository.interject_workflow(&queued).unwrap();
    assert!(first.created);
    assert_eq!(first.interjection.status, "QUEUED");
    assert_eq!(first.lease_epoch, dispatch.lease.lease_epoch);
    let duplicate = fixture.repository.interject_workflow(&queued).unwrap();
    assert!(!duplicate.created);
    let mut conflicting = queued.clone();
    conflicting.instruction = "不同指令".into();
    assert!(matches!(
        fixture.repository.interject_workflow(&conflicting),
        Err(RepositoryError::Conflict(_))
    ));
    let applied = fixture
        .repository
        .take_next_interjection(&dispatch.run.id)
        .unwrap()
        .unwrap();
    assert_eq!(applied.status, "APPLIED");

    let interrupted = fixture
        .repository
        .interject_workflow(&WorkflowInterjectRequest {
            run_id: dispatch.run.id.clone(),
            instruction: "立即停止并转向".into(),
            mode: InterjectionMode::InterruptAndSteer,
            idempotency_key: "interject-2".into(),
            lease_epoch: dispatch.lease.lease_epoch,
            now: 1_300,
        })
        .unwrap();
    assert_eq!(interrupted.worker_pid, Some(4242));
    assert_eq!(interrupted.lease_epoch, dispatch.lease.lease_epoch + 1);
    assert!(matches!(
        fixture.repository.assert_worktree_lease(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            1_400,
        ),
        Err(RepositoryError::StaleLease)
    ));
    assert!(interrupted.comm.edge_type == BotCommEdgeType::Interjection);

    let advanced = fixture
        .repository
        .interject_workflow(&WorkflowInterjectRequest {
            run_id: dispatch.run.id.clone(),
            instruction: "再次转向".into(),
            mode: InterjectionMode::InterruptAndSteer,
            idempotency_key: "interject-3".into(),
            lease_epoch: interrupted.lease_epoch,
            now: 1_500,
        })
        .unwrap();
    assert_eq!(advanced.lease_epoch, interrupted.lease_epoch + 1);
    let replay = fixture
        .repository
        .interject_workflow(&WorkflowInterjectRequest {
            run_id: dispatch.run.id.clone(),
            instruction: "立即停止并转向".into(),
            mode: InterjectionMode::InterruptAndSteer,
            idempotency_key: "interject-2".into(),
            lease_epoch: advanced.lease_epoch,
            now: 1_600,
        })
        .unwrap();
    assert!(!replay.created);
    assert_eq!(replay.lease_epoch, interrupted.lease_epoch);
}

#[test]
fn lease_epoch_stays_monotonic_after_release_and_reacquire() {
    let fixture = Fixture::new("monotonic-epoch");
    let first = fixture.dispatch("daemon-a", 3, 1_000);
    fixture
        .repository
        .release_worktree_lease("worktree-1", &first.run.id, first.lease.lease_epoch, 1_100)
        .unwrap();
    let second = fixture
        .repository
        .acquire_worktree_lease(&WorktreeLeaseRequest {
            worktree_id: "worktree-1".into(),
            issue_id: "issue-1".into(),
            run_id: "run-2".into(),
            owner_role: LeaseOwnerRole::Coder,
            daemon_instance_id: "daemon-b".into(),
            child_pid: None,
            child_start_ts: None,
            now: 2_000,
        })
        .unwrap();
    assert_eq!(first.lease.lease_epoch, 1);
    assert_eq!(second.lease_epoch, 2);
    let stale = fixture
        .repository
        .assert_worktree_lease("worktree-1", &first.run.id, first.lease.lease_epoch, 2_100)
        .unwrap_err();
    assert!(matches!(stale, RepositoryError::StaleLease));

    fixture
        .repository
        .release_worktree_lease("worktree-1", "run-2", second.lease_epoch, 2_200)
        .unwrap();
    let third = fixture
        .repository
        .acquire_worktree_lease(&WorktreeLeaseRequest {
            worktree_id: "worktree-1".into(),
            issue_id: "issue-1".into(),
            run_id: "run-3".into(),
            owner_role: LeaseOwnerRole::Coder,
            daemon_instance_id: "daemon-c".into(),
            child_pid: None,
            child_start_ts: None,
            now: 3_000,
        })
        .unwrap();
    assert_eq!(third.lease_epoch, 3);
}

#[test]
fn lease_renewal_skips_a_dead_child() {
    let fixture = Fixture::new("dead-renewal");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    fixture
        .repository
        .attach_lease_child(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            4242,
            None,
            1_100,
        )
        .unwrap();
    assert_eq!(
        fixture
            .repository
            .renew_daemon_leases_checked("daemon-a", 5_000, 30, |_, _| false)
            .unwrap(),
        0
    );
    assert_eq!(
        fixture
            .repository
            .renew_daemon_leases_checked("daemon-a", 5_000, 30, |pid, started| {
                pid == 4242 && started == 0
            })
            .unwrap(),
        1
    );
}

#[test]
fn max_loops_is_bounded_for_server_dispatch() {
    let fixture = Fixture::new("max-loops-validation");
    for max_loops in [0, 13] {
        let error = fixture
            .repository
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: "issue-1".into(),
                task_id: "task-1".into(),
                worktree_id: "worktree-1".into(),
                daemon_instance_id: "daemon-a".into(),
                budgets: crate::automation::WorkflowBudgets {
                    max_loops,
                    ..Default::default()
                },
                initial_instruction: None,
                verification_argv: Vec::new(),
                coder_cli: None,
                reviewer_cli: None,
                child_pid: None,
                child_start_ts: None,
                now: 1_000,
            })
            .unwrap_err();
        assert!(matches!(error, RepositoryError::Invalid(_)));
    }
}

#[test]
fn dispatch_hard_limits_bound_turns_and_wall_time() {
    let fixture = Fixture::new("hard-budget-limits");
    let attempt = |issue: &str, max_turns: u32, max_wall_secs: u64| {
        fixture.repository.dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: issue.into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets {
                max_loops: 1,
                max_turns,
                max_wall_secs,
            },
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
    };
    for (issue, max_turns, max_wall_secs) in [
        ("issue-turns-zero", 0, 60),
        ("issue-turns-high", 65, 60),
        ("issue-wall-zero", 8, 0),
        ("issue-wall-high", 8, 43_201),
    ] {
        let error = attempt(issue, max_turns, max_wall_secs).unwrap_err();
        assert!(
            matches!(error, RepositoryError::Invalid(_)),
            "{issue}: {error:?}"
        );
    }
    let boundary = attempt("issue-boundary", 64, 43_200).unwrap();
    assert_eq!(boundary.run.max_turns, 64);
    assert_eq!(boundary.run.max_wall_secs, 43_200);
}

#[test]
fn dispatch_carries_a_trimmed_initial_instruction_only_when_present() {
    let fixture = Fixture::new("initial-instruction");
    let dispatch = fixture
        .repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-instruction".into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets::default(),
            initial_instruction: Some("  只修改测试并汇报  ".into()),
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&dispatch.comms[0].payload_json).unwrap();
    assert_eq!(payload["kind"], "dispatch");
    assert_eq!(payload["initialInstruction"], "只修改测试并汇报");

    let blank_fixture = Fixture::new("blank-instruction");
    let blank = blank_fixture
        .repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-blank".into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets::default(),
            initial_instruction: Some("   ".into()),
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&blank.comms[0].payload_json).unwrap();
    assert!(payload.get("initialInstruction").is_none());

    let long_fixture = Fixture::new("long-instruction");
    let error = long_fixture
        .repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-long".into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets::default(),
            initial_instruction: Some(
                "x".repeat(crate::automation::MAX_INITIAL_INSTRUCTION_CHARS + 1),
            ),
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
        .unwrap_err();
    assert!(matches!(error, RepositoryError::Invalid(_)), "{error:?}");
    assert!(
        long_fixture
            .repository
            .list_bot_comms(&BotCommsQuery::default())
            .unwrap()
            .runs
            .is_empty()
    );
}

#[test]
fn blocked_dispatch_policy_pauses_without_holding_a_lease() {
    let fixture = Fixture::new("blocked-dispatch");
    fixture
        .repository
        .set_bot_comm_policy(&BotCommPolicyUpdate {
            from_role: "SYSTEM".into(),
            to_role: "CODER".into(),
            edge_type: BotCommEdgeType::Handoff,
            allowed: false,
            now: 900,
        })
        .unwrap();
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    assert_eq!(dispatch.run.status, WorkflowRunStatus::Paused);
    assert_eq!(dispatch.run.pause_reason.as_deref(), Some("POLICY_BLOCKED"));
    assert_eq!(
        dispatch.comms[0].delivery_status,
        BotCommDeliveryStatus::BlockedPolicy
    );
    assert!(matches!(
        fixture.repository.assert_worktree_lease(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            1_100
        ),
        Err(RepositoryError::StaleLease)
    ));
}

#[test]
fn startup_recovery_interrupts_runs_without_a_lease() {
    let fixture = Fixture::new("lease-less-run");
    let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
    fixture
        .repository
        .release_worktree_lease(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            1_100,
        )
        .unwrap();
    let comms = fixture
        .repository
        .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
        .unwrap();
    assert_eq!(comms.len(), 1);
    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Interrupted);
    assert_eq!(
        snapshot.runs[0].pause_reason.as_deref(),
        Some("ORPHAN_RECOVERED")
    );
}

#[test]
fn recovery_clears_lease_pointers_and_waiting_runs() {
    let fixture = Fixture::new("recovery-pointers");
    for (run_id, issue_id, status) in [
        ("run-waiting", "issue-waiting", "WAITING_APPROVAL"),
        ("run-queued", "issue-queued", "QUEUED"),
    ] {
        fixture
            .repository
            .connection_guard()
            .unwrap()
            .execute(
                "INSERT INTO workflow_runs
                 (id, issue_id, task_id, worktree_id, status, current_loop, max_loops,
                  current_turns, max_turns, max_wall_secs, started_at, updated_at)
                 VALUES (?1, ?2, 'task-1', 'worktree-1', ?3, 1, 3, 0, 8, 1800, 10, 10)",
                params![run_id, issue_id, status],
            )
            .unwrap();
    }
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    fixture
        .repository
        .release_worktree_lease(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            1_100,
        )
        .unwrap();
    fixture
        .repository
        .create_task(&BoardTask {
            id: "task-with-attempt".into(),
            project_id: "project-1".into(),
            title: "恢复指针".into(),
            source_system: None,
            source_task_id: None,
            source_description: None,
            source_url: None,
            priority: Default::default(),
            assignee: None,
            status: BoardStatus::Todo,
            max_review_rounds: 3,
            review_round: 0,
            human_approved: false,
            active_attempt_id: None,
            writer_lease_id: None,
            created_at: 10,
            updated_at: 10,
        })
        .unwrap();
    fixture
        .repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-2".into(),
            task_id: "task-with-attempt".into(),
            path: "worktree-2".into(),
            branch: "recovery".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    fixture
        .repository
        .acquire_writer_lease("worktree-2", "lease-2")
        .unwrap();
    fixture
        .repository
        .start_attempt(
            &AttemptRecord {
                id: "attempt-2".into(),
                task_id: "task-with-attempt".into(),
                worktree_id: "worktree-2".into(),
                role: AttemptRole::Coder,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "running".into(),
                started_at: 20,
                ended_at: None,
            },
            Some("lease-2"),
        )
        .unwrap();

    fixture
        .repository
        .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
        .unwrap();
    let snapshot = fixture.repository.snapshot().unwrap();
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == "task-with-attempt")
        .unwrap();
    assert!(task.active_attempt_id.is_none());
    assert!(task.writer_lease_id.is_none());
    let worktree = snapshot
        .worktrees
        .iter()
        .find(|worktree| worktree.id == "worktree-2")
        .unwrap();
    assert!(worktree.writer_lease_id.is_none());
    let runs = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap()
        .runs;
    for run in runs {
        assert_eq!(run.status, WorkflowRunStatus::Interrupted);
        assert_eq!(run.pause_reason.as_deref(), Some("ORPHAN_RECOVERED"));
    }
}

#[test]
fn startup_recovery_calls_stop_child_when_platform_start_time_is_unknown() {
    let fixture = Fixture::new("unknown-start-time");
    let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
    fixture
        .repository
        .attach_lease_child(
            "worktree-1",
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            4242,
            None,
            1_100,
        )
        .unwrap();
    let observed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_seen = std::sync::Arc::clone(&observed);
    fixture
        .repository
        .recover_orphan_leases("daemon-after-restart", 2_000, move |pid, started| {
            assert_eq!(pid, 4242);
            assert_eq!(started, 0);
            stop_seen.store(true, std::sync::atomic::Ordering::SeqCst);
            false
        })
        .unwrap();
    assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn startup_recovery_marks_orphans_interrupted_without_relaunching() {
    let fixture = Fixture::new("recovery");
    let dispatch = fixture.dispatch("daemon-before-crash", 3, 1_000);
    fixture
        .repository
        .acquire_writer_lease("worktree-1", "legacy-lease")
        .unwrap();
    fixture
        .repository
        .start_attempt(
            &AttemptRecord {
                id: "attempt-1".into(),
                task_id: "task-1".into(),
                worktree_id: "worktree-1".into(),
                role: AttemptRole::Coder,
                status: AttemptStatus::Running,
                session_id: None,
                summary: "running".into(),
                started_at: 1_001,
                ended_at: None,
            },
            Some("legacy-lease"),
        )
        .unwrap();

    let comms = fixture
        .repository
        .recover_orphan_leases("daemon-after-restart", 2_000, |_, _| true)
        .unwrap();
    assert_eq!(comms.len(), 1);
    assert!(comms[0].payload_json.contains("\"autoRestarted\":false"));
    let snapshot = fixture.repository.snapshot().unwrap();
    assert_eq!(snapshot.attempts[0].status, AttemptStatus::Interrupted);
    let comms = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(comms.runs[0].status, WorkflowRunStatus::Interrupted);
    assert_eq!(
        comms.runs[0].pause_reason.as_deref(),
        Some("ORPHAN_RECOVERED")
    );
    assert_eq!(comms.runs.len(), 1);
    assert_eq!(dispatch.lease.worktree_id, "worktree-1");
}

#[test]
fn request_changes_loops_then_pauses_at_max_loops() {
    let fixture = Fixture::new("max-loops");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let run_id = dispatch.run.id;
    let mut epoch = dispatch.lease.lease_epoch;

    let first = fixture.coder(&run_id, epoch, "diff-1", 1_100);
    epoch = first.lease.lease_epoch;
    let first_review = fixture.review(
        &run_id,
        epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_200,
    );
    assert_eq!(first_review.run.current_loop, 2);
    epoch = first_review.lease.lease_epoch;

    let second = fixture.coder(&run_id, epoch, "diff-2", 1_300);
    epoch = second.lease.lease_epoch;
    let second_review = fixture.review(
        &run_id,
        epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_400,
    );
    assert_eq!(second_review.run.current_loop, 3);
    epoch = second_review.lease.lease_epoch;

    let third = fixture.coder(&run_id, epoch, "diff-3", 1_500);
    epoch = third.lease.lease_epoch;
    let third_review = fixture.review(
        &run_id,
        epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_600,
    );
    assert_eq!(third_review.run.status, WorkflowRunStatus::Paused);
    assert_eq!(third_review.run.pause_reason.as_deref(), Some("MAX_LOOPS"));
    assert_eq!(third_review.circuit_breaker.as_deref(), Some("MAX_LOOPS"));
}

#[test]
fn restart_preserves_a_blocked_review_and_rejects_the_previous_human_epoch() {
    let fixture = Fixture::new("blocked-restart");
    let first = fixture.dispatch("before", 3, 1_000);
    let id = &first.run.id;
    let coder = fixture.coder(id, first.lease.lease_epoch, "blocked", 1_100);
    let blocked = fixture.review(
        id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::BlockedNeedsHuman,
        1_200,
    );
    let repo = &fixture.repository;
    let old = blocked.lease.lease_epoch;
    for now in [42_000, 42_100] {
        let events = repo
            .recover_orphan_leases("after", now, |_, _| panic!("no worker"))
            .unwrap();
        assert!(events.is_empty());
    }
    let state = repo.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(state.runs[0].status, WorkflowRunStatus::WaitingApproval);
    assert_eq!(
        state.runs[0].pause_reason.as_deref(),
        Some("BLOCKED_NEEDS_HUMAN")
    );
    let lease = repo.assert_run_worktree_lease(id, old + 1, 42_110).unwrap();
    assert_eq!(lease.owner_role, LeaseOwnerRole::Human);
    assert_eq!(lease.daemon_instance_id, "after");
    assert!(lease.child_pid.is_none());
    assert!(repo.pause_workflow(id, old, "stale", 42_120).is_err());
    assert!(!fixture.dispatch("after", 3, 42_130).created);
    let pending = repo.pending_managed_delivery("task-1").unwrap();
    assert!(pending.is_none());
    let paused = repo
        .pause_workflow(id, lease.lease_epoch, "operator", 42_150)
        .unwrap();
    assert_eq!(paused.run.status, WorkflowRunStatus::Paused);
    assert!(!repo.snapshot().unwrap().tasks[0].human_approved);
    assert_eq!(repo.workflow_dispatch_counts("next").unwrap(), (0, false));
}

#[test]
fn reviewer_approval_retains_task_until_verified_human_delivery() {
    let fixture = Fixture::new("human-delivery");
    let first = fixture.dispatch("daemon-a", 3, 1_000);
    let coder = fixture.coder(&first.run.id, first.lease.lease_epoch, "verified", 1_100);
    assert!(
        fixture
            .repository
            .record_reviewer_decision(&ReviewerResult {
                run_id: first.run.id.clone(),
                lease_epoch: coder.lease.lease_epoch,
                decision: crate::automation::ReviewDecision::Approve,
                summary: "missing verification".into(),
                now: 1_150,
            })
            .is_err()
    );
    fixture
        .repository
        .record_checkpoint_verification(
            &first.run.id,
            coder.lease.lease_epoch,
            "commit-verified",
            1_160,
        )
        .unwrap();
    let review = fixture.review(
        &first.run.id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::Approve,
        1_200,
    );
    assert_eq!(review.run.status, WorkflowRunStatus::WaitingApproval);
    let task_snapshot = fixture.repository.snapshot().unwrap();
    let task = &task_snapshot.tasks[0];
    assert_eq!(task.status, BoardStatus::InReview);
    assert!(!task.human_approved);
    assert!(
        fixture
            .repository
            .human_finalize_done("task-1", 1_300)
            .is_err()
    );
    assert!(
        fixture
            .repository
            .human_finalize_checked("task-1", 1_300, Some((&first.run.id, "wrong")))
            .is_err()
    );
    fixture
        .repository
        .recover_orphan_leases("daemon-restarted", 1_400, |_, _| true)
        .unwrap();
    let repository = &fixture.repository;
    let old_epoch = review.lease.lease_epoch;
    let recovered = repository
        .assert_worktree_lease("worktree-1", &first.run.id, old_epoch + 1, 1_410)
        .unwrap();
    assert_eq!(recovered.owner_role, LeaseOwnerRole::Human);
    assert_eq!(recovered.daemon_instance_id, "daemon-restarted");
    assert!(
        repository
            .assert_worktree_lease("worktree-1", &first.run.id, old_epoch, 1_410)
            .is_err()
    );
    assert!(
        repository
            .human_finalize_checked("task-1", 31_401, Some((&first.run.id, "commit-verified")))
            .is_err()
    );
    repository
        .release_worktree_lease_if_present("worktree-1", &first.run.id, recovered.lease_epoch)
        .unwrap();
    assert!(
        repository
            .human_finalize_checked("task-1", 1_420, Some((&first.run.id, "commit-verified")))
            .is_err()
    );
    for now in [1_430, 1_440] {
        repository
            .recover_orphan_leases("daemon-restarted", now, |_, _| panic!("no worker"))
            .unwrap();
    }
    let restored = repository
        .assert_worktree_lease("worktree-1", &first.run.id, old_epoch + 2, 1_450)
        .unwrap();
    assert_eq!(restored.owner_role, LeaseOwnerRole::Human);
    let pending = fixture
        .repository
        .pending_managed_delivery("task-1")
        .unwrap()
        .unwrap();
    assert_eq!(pending.2, "commit-verified");
    repository
        .connection_guard()
        .unwrap()
        .execute(
            "UPDATE task_events SET payload = json_remove(payload, '$.scriptRequired')
             WHERE kind = 'ManagedReviewerApproved'",
            [],
        )
        .unwrap();
    let approval = repository
        .snapshot()
        .unwrap()
        .task_events
        .into_iter()
        .find(|event| event.kind == "ManagedReviewerApproved")
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&approval.payload).unwrap();
    assert_eq!(payload["scriptRequired"], false);
    assert_eq!(
        fixture.repository.workflow_dispatch_counts("next").unwrap(),
        (1, false)
    );
    fixture
        .repository
        .human_finalize_checked("task-1", 1_500, Some((&pending.0, &pending.2)))
        .unwrap();
    let snapshot = fixture.repository.snapshot().unwrap();
    assert_eq!(snapshot.tasks[0].status, BoardStatus::Done);
    assert!(snapshot.tasks[0].human_approved);
    assert_eq!(
        fixture.repository.workflow_dispatch_counts("next").unwrap(),
        (0, false)
    );
}

#[test]
fn requested_script_result_is_bound_to_exact_checkpoint_and_blocks_approval_on_failure() {
    let fixture = Fixture::new("project-check");
    let mut request = capped_dispatch("scripted", 1_000);
    request.verification_argv = vec!["python".into(), "scripts/check.py".into()];
    let dispatched = fixture
        .repository
        .dispatch_workflow_with_limit(&request, 1)
        .unwrap();
    assert_eq!(
        fixture
            .repository
            .workflow_verification_argv(&dispatched.run.id)
            .unwrap(),
        request.verification_argv
    );
    let mut changed = request.clone();
    changed.verification_argv.push("--different".into());
    assert!(matches!(
        fixture.repository.dispatch_workflow_with_limit(&changed, 1),
        Err(RepositoryError::Conflict(_))
    ));
    let coder = fixture.coder(
        &dispatched.run.id,
        dispatched.lease.lease_epoch,
        "first",
        1_100,
    );
    assert!(
        fixture
            .repository
            .record_checkpoint_verification(
                &dispatched.run.id,
                coder.lease.lease_epoch,
                "commit-first",
                1_200
            )
            .is_err()
    );
    fixture
        .repository
        .record_project_check(
            &dispatched.run.id,
            coder.lease.lease_epoch,
            "commit-first",
            1,
            1_300,
        )
        .unwrap();
    assert!(
        fixture
            .repository
            .record_checkpoint_verification(
                &dispatched.run.id,
                coder.lease.lease_epoch,
                "commit-first",
                1_400
            )
            .is_err()
    );
    let reviewed = fixture.review(
        &dispatched.run.id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_500,
    );
    let next = fixture.coder(
        &dispatched.run.id,
        reviewed.lease.lease_epoch,
        "second",
        1_600,
    );
    assert!(
        fixture
            .repository
            .record_project_check(
                &dispatched.run.id,
                next.lease.lease_epoch,
                "commit-first",
                0,
                1_700
            )
            .is_err()
    );
    fixture
        .repository
        .record_project_check(
            &dispatched.run.id,
            next.lease.lease_epoch,
            "commit-second",
            0,
            1_800,
        )
        .unwrap();
    fixture
        .repository
        .record_checkpoint_verification(
            &dispatched.run.id,
            next.lease.lease_epoch,
            "commit-second",
            1_900,
        )
        .unwrap();
    let approved = fixture.review(
        &dispatched.run.id,
        next.lease.lease_epoch,
        crate::automation::ReviewDecision::Approve,
        2_000,
    );
    assert_eq!(approved.run.status, WorkflowRunStatus::WaitingApproval);
    let repo = &fixture.repository;
    let pending = repo.pending_managed_delivery("task-1").unwrap().unwrap();
    let approval = repo
        .snapshot()
        .unwrap()
        .task_events
        .into_iter()
        .find(|event| event.kind == "ManagedReviewerApproved")
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&approval.payload).unwrap();
    assert_eq!(payload["scriptRequired"], true);

    // Simulate a failed or mismatched record after the Reviewer has approved.
    for sql in [
        "UPDATE project_check_results SET exit_code = 1 WHERE exit_code = 0",
        "UPDATE project_check_results SET exit_code = 0, argv_json = '[]' WHERE exit_code = 1",
        "UPDATE worktree_leases SET owner_role = 'CODER' WHERE owner_role = 'HUMAN';
         UPDATE project_check_results SET argv_json = (SELECT argv_json FROM workflow_verification_commands) WHERE exit_code = 0",
    ] {
        repo.connection_guard().unwrap().execute_batch(sql).unwrap();
        assert!(matches!(
            repo.human_finalize_checked("task-1", 2_100, Some((&pending.0, &pending.2))),
            Err(RepositoryError::HumanApprovalRequired)
        ));
        assert!(!repo.snapshot().unwrap().tasks[0].human_approved);
        assert_eq!(repo.workflow_dispatch_counts("next").unwrap(), (1, false));
    }
}

#[test]
fn repeated_diff_sha_pauses_with_noop_circuit_breaker() {
    let fixture = Fixture::new("noop");
    let dispatch = fixture.dispatch("daemon-a", 5, 1_000);
    let run_id = dispatch.run.id;
    let first = fixture.coder(&run_id, dispatch.lease.lease_epoch, "same", 1_100);
    let reviewed = fixture.review(
        &run_id,
        first.lease.lease_epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_200,
    );
    let second = fixture.coder(&run_id, reviewed.lease.lease_epoch, "same", 1_300);
    assert_eq!(second.run.status, WorkflowRunStatus::Paused);
    assert_eq!(second.circuit_breaker.as_deref(), Some("NOOP_DIFF"));
}

#[test]
fn disabled_policy_blocks_review_loop_route_and_records_it() {
    let fixture = Fixture::new("policy");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    fixture
        .repository
        .set_bot_comm_policy(&BotCommPolicyUpdate {
            from_role: "REVIEWER_SNAPSHOT".into(),
            to_role: "CODER".into(),
            edge_type: BotCommEdgeType::ReviewLoop,
            allowed: false,
            now: 1_050,
        })
        .unwrap();
    let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
    let blocked = fixture.review(
        &dispatch.run.id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_200,
    );
    assert_eq!(blocked.run.status, WorkflowRunStatus::Paused);
    assert_eq!(blocked.run.pause_reason.as_deref(), Some("POLICY_BLOCKED"));
    assert_eq!(
        blocked.comms[0].delivery_status,
        BotCommDeliveryStatus::BlockedPolicy
    );
}

#[test]
fn heartbeat_extends_ttl_without_changing_the_fence_epoch() {
    let fixture = Fixture::new("heartbeat");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let renewed = fixture
        .repository
        .heartbeat_worktree_lease(
            &dispatch.lease.worktree_id,
            &dispatch.run.id,
            dispatch.lease.lease_epoch,
            20_000,
            crate::automation::LEASE_TTL_SECS,
        )
        .unwrap();
    assert_eq!(renewed.lease_epoch, dispatch.lease.lease_epoch);
    assert_eq!(renewed.heartbeat_at, 20_000);
    assert_eq!(renewed.expires_at, 50_000);
}

#[test]
fn bot_comm_payload_removes_terminal_control_sequences() {
    let fixture = Fixture::new("payload");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let comm = fixture
        .repository
        .route_bot_comm(&BotComm {
            comm_id: String::new(),
            run_id: dispatch.run.id,
            issue_id: dispatch.run.issue_id,
            from_actor: "CODER".into(),
            to_actor: "REVIEWER_SNAPSHOT".into(),
            edge_type: BotCommEdgeType::ReviewLoop,
            loop_index: 1,
            delivery_status: BotCommDeliveryStatus::Queued,
            idempotency_key: "manual-comm".into(),
            payload_json: serde_json::json!({
                "summary": "\u{1b}[31mred\u{1b}[0m\u{1b}]0;title\u{7}ok\u{1b}]8;;link\u{1b}\\end"
            })
            .to_string(),
            created_at: 2_000,
            delivered_at: None,
        })
        .unwrap();
    assert!(!comm.payload_json.contains('\u{1b}'));
    assert!(comm.payload_json.contains("red"));
}

#[test]
fn automation_schema_upgrades_an_existing_version_one_database_in_place() {
    let fixture = Fixture::new("migration");
    let path = fixture.repository.path().to_path_buf();
    drop(fixture);
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP TABLE bot_comm_policies;
                 DROP TABLE bot_comms;
                 DROP TABLE thread_checkpoints;
                 DROP TABLE worktree_leases;
                 DROP TABLE workflow_runs;
                 UPDATE repository_meta SET value = 1 WHERE key = 'schema_version';",
            )
            .unwrap();
    }

    let reopened = SqliteBoardRepository::open(&path).unwrap();
    let snapshot = reopened.snapshot().unwrap();
    assert_eq!(
        snapshot.schema_version,
        crate::repository::SCHEMA_VERSION as u32
    );
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(
        reopened
            .connection_guard()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM bot_comm_policies", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn legacy_workflow_runs_columns_are_added_incrementally() {
    let fixture = Fixture::new("legacy-columns");
    let path = fixture.repository.path().to_path_buf();
    drop(fixture);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "DROP TABLE workflow_runs;
             CREATE TABLE workflow_runs (
                 id TEXT PRIMARY KEY,
                 issue_id TEXT NOT NULL,
                 task_id TEXT NOT NULL,
                 worktree_id TEXT,
                 status TEXT NOT NULL,
                 current_loop INTEGER NOT NULL DEFAULT 0,
                 max_loops INTEGER NOT NULL DEFAULT 3,
                 current_turns INTEGER NOT NULL DEFAULT 0,
                 max_turns INTEGER NOT NULL DEFAULT 8,
                 max_wall_secs INTEGER NOT NULL DEFAULT 1800,
                 started_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL
             );",
        )
        .unwrap();
    drop(connection);

    let reopened = SqliteBoardRepository::open(&path).unwrap();
    let columns = {
        let guard = reopened.connection_guard().unwrap();
        let mut statement = guard.prepare("PRAGMA table_info(workflow_runs)").unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<HashSet<_>, _>>()
            .unwrap()
    };
    for column in [
        "last_diff_sha",
        "pause_reason",
        "consecutive_nonzero_exits",
        "noop_diff_count",
        "decision_repair_attempts",
    ] {
        assert!(columns.contains(column), "missing {column}");
    }
}

#[test]
fn malformed_reviewer_output_gets_one_repair_attempt_then_pauses() {
    let fixture = Fixture::new("review-repair");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
    let first = fixture
        .repository
        .record_invalid_reviewer_output(&dispatch.run.id, coder.lease.lease_epoch, 1_200)
        .unwrap();
    assert!(first.circuit_breaker.is_none());
    assert_eq!(first.run.decision_repair_attempts, 1);
    let second = fixture
        .repository
        .record_invalid_reviewer_output(&dispatch.run.id, coder.lease.lease_epoch, 1_300)
        .unwrap();
    assert_eq!(
        second.circuit_breaker.as_deref(),
        Some("INVALID_REVIEW_DECISION")
    );
    assert_eq!(second.run.status, WorkflowRunStatus::Paused);
}

#[test]
fn wall_budget_is_checked_before_dispatching_the_next_coder_loop() {
    let fixture = Fixture::new("max-wall");
    let dispatch = fixture
        .repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-1".into(),
            task_id: "task-1".into(),
            worktree_id: "worktree-1".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets {
                max_loops: 3,
                max_turns: 8,
                max_wall_secs: 10,
            },
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 1_000,
        })
        .unwrap();
    let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
    let reviewed = fixture.review(
        &dispatch.run.id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::RequestChanges,
        12_000,
    );
    assert_eq!(reviewed.run.status, WorkflowRunStatus::Paused);
    assert_eq!(reviewed.run.pause_reason.as_deref(), Some("MAX_WALL_SECS"));
}

#[test]
fn provider_rate_limit_backs_off_and_clears() {
    let fixture = Fixture::new("rate-limit");
    let report = ProviderRateLimitReport {
        provider: "codex".into(),
        http_status: Some(429),
        reason: "429 too many requests".into(),
        retry_after_ms: None,
        now: 1_000,
    };
    let first = fixture
        .repository
        .record_provider_rate_limit(&report)
        .unwrap();
    assert_eq!(first.state, "RATE_LIMITED");
    assert_eq!(first.attempts, 1);
    assert_eq!(first.retry_at, 1_000 + RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
    let status = fixture
        .repository
        .runtime_status_snapshot(2, 5_000)
        .unwrap();
    assert_eq!(status.max_workers, 2);
    assert_eq!(status.rate_limits.len(), 1);
    let second = fixture
        .repository
        .record_provider_rate_limit(&ProviderRateLimitReport {
            now: 5_000,
            ..report
        })
        .unwrap();
    assert_eq!(second.attempts, 2);
    assert!(second.backoff_ms > first.backoff_ms);
    assert!(
        fixture
            .repository
            .clear_provider_rate_limit("codex")
            .unwrap()
    );
    assert!(
        fixture
            .repository
            .runtime_status_snapshot(2, 6_000)
            .unwrap()
            .rate_limits
            .is_empty()
    );
}

#[test]
fn provider_rate_limit_keeps_exponential_backoff_after_retry_deadline() {
    let fixture = Fixture::new("rate-limit-exponential");
    let report = ProviderRateLimitReport {
        provider: "codex".into(),
        http_status: Some(429),
        reason: "429 too many requests".into(),
        retry_after_ms: None,
        now: 1_000,
    };
    let first = fixture
        .repository
        .record_provider_rate_limit(&report)
        .unwrap();
    assert_eq!(first.attempts, 1);
    assert_eq!(first.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
    // Real retries happen only after the previous window has elapsed.
    let second = fixture
        .repository
        .record_provider_rate_limit(&ProviderRateLimitReport {
            now: first.retry_at,
            ..report.clone()
        })
        .unwrap();
    assert_eq!(second.attempts, 2);
    assert_eq!(second.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS * 2);
    assert_eq!(second.retry_at, first.retry_at + second.backoff_ms);
    let third = fixture
        .repository
        .record_provider_rate_limit(&ProviderRateLimitReport {
            now: second.retry_at + 250,
            ..report.clone()
        })
        .unwrap();
    assert_eq!(third.attempts, 3);
    assert_eq!(third.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS * 4);
    // An idle gap beyond the decay window starts a fresh chain.
    let stale = fixture
        .repository
        .record_provider_rate_limit(&ProviderRateLimitReport {
            now: third.retry_at + RUNTIME_RATE_LIMIT_BACKOFF_MAX_MS + 1,
            ..report.clone()
        })
        .unwrap();
    assert_eq!(stale.attempts, 1);
    // A success clears the record, so the next 429 also starts at one.
    assert!(
        fixture
            .repository
            .clear_provider_rate_limit("codex")
            .unwrap()
    );
    let after_clear = fixture
        .repository
        .record_provider_rate_limit(&ProviderRateLimitReport {
            now: stale.retry_at + 1_000,
            ..report
        })
        .unwrap();
    assert_eq!(after_clear.attempts, 1);
    assert_eq!(after_clear.backoff_ms, RUNTIME_RATE_LIMIT_BACKOFF_BASE_MS);
}

#[test]
fn detached_lease_child_keeps_heartbeat_renewing_during_backoff() {
    let fixture = Fixture::new("detached-lease");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let worktree = "worktree-1";
    let run_id = dispatch.run.id.clone();
    let epoch = dispatch.lease.lease_epoch;
    fixture
        .repository
        .attach_lease_child(worktree, &run_id, epoch, 424_242, Some(1_000), 1_000)
        .unwrap();
    // While the lease still points at a dead child the heartbeat skips it.
    let skipped = fixture
        .repository
        .renew_daemon_leases_checked(
            "daemon-a",
            20_000,
            crate::automation::LEASE_TTL_SECS,
            |_, _| false,
        )
        .unwrap();
    assert_eq!(skipped, 0);
    let detached = fixture
        .repository
        .detach_lease_child(worktree, &run_id, epoch, 20_000)
        .unwrap();
    assert_eq!(detached.child_pid, None);
    assert_eq!(detached.child_start_ts, None);
    assert_eq!(detached.expires_at, 50_000);
    for (now, expected_expiry) in [(40_000, 70_000), (60_000, 90_000)] {
        let renewed = fixture
            .repository
            .renew_daemon_leases_checked(
                "daemon-a",
                now,
                crate::automation::LEASE_TTL_SECS,
                |_, _| false,
            )
            .unwrap();
        assert_eq!(renewed, 1);
        let lease = fixture
            .repository
            .assert_worktree_lease(worktree, &run_id, epoch, now)
            .unwrap();
        assert_eq!(lease.expires_at, expected_expiry);
        assert_eq!(lease.child_pid, None);
    }
    assert!(
        fixture
            .repository
            .assert_worktree_lease(worktree, &run_id, epoch, 80_000)
            .is_ok()
    );
}

#[test]
fn thread_handoff_list_filters_kind_before_sql_limit() {
    let fixture = Fixture::new("thread-handoff-limit");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let run_id = dispatch.run.id.clone();
    let request = ThreadHandoffRequest {
        run_id: run_id.clone(),
        from_actor: "CODER".into(),
        to_actor: "NEXT_THREAD".into(),
        goal: "保留历史交接".into(),
        constraints: Vec::new(),
        idempotency_key: "early-handoff".into(),
        now: 2_000,
    };
    let (handoff, created) = fixture.repository.create_thread_handoff(&request).unwrap();
    assert!(created);
    {
        let mut connection = fixture.repository.connection.lock().unwrap();
        let tx = write_transaction(&mut connection).unwrap();
        for index in 0..60_u32 {
            let comm = BotComm {
                comm_id: format!("comm-dispatch-filler-{index:02}"),
                run_id: run_id.clone(),
                issue_id: "issue-1".into(),
                from_actor: "SYSTEM".into(),
                to_actor: "CODER".into(),
                edge_type: BotCommEdgeType::Handoff,
                loop_index: 1,
                delivery_status: BotCommDeliveryStatus::Delivered,
                idempotency_key: format!("dispatch:filler:{index:02}"),
                payload_json: serde_json::json!({ "kind": "dispatch", "taskId": "task-1" })
                    .to_string(),
                created_at: 10_000 + u64::from(index),
                delivered_at: None,
            };
            insert_bot_comm(&tx, comm.clone()).unwrap();
            // Also fill the per-run window with non-handoff transport rows.
            let mut per_run = comm;
            per_run.comm_id = format!("comm-run-dispatch-filler-{index:02}");
            per_run.idempotency_key = format!("dispatch:run-filler:{index:02}");
            insert_bot_comm(&tx, per_run).unwrap();
        }
        tx.commit().unwrap();
    }
    let all = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: None,
            limit: None,
            project_ids: None,
        })
        .unwrap();
    assert_eq!(all.items.len(), 1);
    assert_eq!(all.items[0].handoff_id, handoff.handoff_id);
    let by_run = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: Some(run_id),
            limit: None,
            project_ids: None,
        })
        .unwrap();
    assert_eq!(by_run.items.len(), 1);
    assert_eq!(by_run.items[0].handoff_id, handoff.handoff_id);
}

#[test]
fn thread_handoff_list_applies_project_scope_before_sql_limit() {
    let fixture = Fixture::new("thread-handoff-project-scope");
    let first = fixture.dispatch("daemon-a", 3, 1_000);
    let first_request = ThreadHandoffRequest {
        run_id: first.run.id.clone(),
        from_actor: "CODER".into(),
        to_actor: "NEXT_THREAD".into(),
        goal: "项目一交接".into(),
        constraints: Vec::new(),
        idempotency_key: "project-one-handoff".into(),
        now: 2_000,
    };
    let (first_handoff, _) = fixture
        .repository
        .create_thread_handoff(&first_request)
        .unwrap();

    fixture
        .repository
        .create_task(&BoardTask {
            id: "task-2".into(),
            project_id: "project-2".into(),
            title: "另一个项目".into(),
            source_system: None,
            source_task_id: None,
            source_description: None,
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
        })
        .unwrap();
    fixture
        .repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-2".into(),
            task_id: "task-2".into(),
            path: fixture
                ._directory
                .join("worktree-2")
                .to_string_lossy()
                .into_owned(),
            branch: "agentterm/task-2".into(),
            writer_lease_id: None,
            archived: false,
        })
        .unwrap();
    let second = fixture
        .repository
        .dispatch_workflow(&WorkflowDispatch {
            run_id: String::new(),
            issue_id: "issue-2".into(),
            task_id: "task-2".into(),
            worktree_id: "worktree-2".into(),
            daemon_instance_id: "daemon-a".into(),
            budgets: crate::automation::WorkflowBudgets::default(),
            initial_instruction: None,
            verification_argv: Vec::new(),
            coder_cli: None,
            reviewer_cli: None,
            child_pid: None,
            child_start_ts: None,
            now: 3_000,
        })
        .unwrap();
    assert!(second.created);
    for index in 0..55_u32 {
        let request = ThreadHandoffRequest {
            run_id: second.run.id.clone(),
            from_actor: "CODER".into(),
            to_actor: "NEXT_THREAD".into(),
            goal: format!("项目二交接 {index}"),
            constraints: Vec::new(),
            idempotency_key: format!("project-two-handoff-{index:02}"),
            now: 10_000 + u64::from(index),
        };
        fixture.repository.create_thread_handoff(&request).unwrap();
    }

    // 55 newer foreign handoffs would have filled the global LIMIT 50 window
    // before the old post-query filter ran.
    let unscoped = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery::default())
        .unwrap();
    assert_eq!(unscoped.items.len(), 50);
    assert!(
        unscoped
            .items
            .iter()
            .all(|item| item.run_id == second.run.id)
    );

    let scoped = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: None,
            limit: None,
            project_ids: Some(vec!["project-1".into()]),
        })
        .unwrap();
    assert_eq!(scoped.items.len(), 1);
    assert_eq!(scoped.items[0].handoff_id, first_handoff.handoff_id);

    let trimmed_run = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: Some(format!("  {}  ", first.run.id)),
            limit: None,
            project_ids: Some(vec!["project-1".into()]),
        })
        .unwrap();
    assert_eq!(trimmed_run.items.len(), 1);
    assert_eq!(trimmed_run.items[0].run_id, first.run.id);

    let limited_second = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: None,
            limit: Some(2),
            project_ids: Some(vec!["project-2".into()]),
        })
        .unwrap();
    assert_eq!(limited_second.items.len(), 2);
    assert!(
        limited_second
            .items
            .iter()
            .all(|item| item.run_id == second.run.id)
    );

    let combined = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: None,
            limit: None,
            project_ids: Some(vec!["project-1".into(), "project-2".into()]),
        })
        .unwrap();
    assert_eq!(combined.items.len(), 50);

    let empty_scope = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: None,
            limit: None,
            project_ids: Some(Vec::new()),
        })
        .unwrap();
    assert!(empty_scope.items.is_empty());

    let wrong_scope = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: Some(first.run.id.clone()),
            limit: None,
            project_ids: Some(vec!["project-2".into()]),
        })
        .unwrap();
    assert!(wrong_scope.items.is_empty());
}

#[test]
fn thread_handoff_uses_checkpoint_review_and_idempotency() {
    let fixture = Fixture::new("thread-handoff");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let coder = fixture.coder(&dispatch.run.id, dispatch.lease.lease_epoch, "diff", 1_100);
    let _reviewed = fixture.review(
        &dispatch.run.id,
        coder.lease.lease_epoch,
        crate::automation::ReviewDecision::RequestChanges,
        1_200,
    );
    let request = ThreadHandoffRequest {
        run_id: dispatch.run.id.clone(),
        from_actor: String::new(),
        to_actor: String::new(),
        goal: String::new(),
        constraints: vec![
            "必须保留现有人工审批".into(),
            "OPENAI_API_KEY=sk-test-secret-value".into(),
        ],
        idempotency_key: "handoff-1".into(),
        now: 1_300,
    };
    let (handoff, created) = fixture.repository.create_thread_handoff(&request).unwrap();
    assert!(created);
    assert_eq!(handoff.task_title, "自动流转");
    assert_eq!(handoff.goal, "自动流转");
    assert_eq!(handoff.from_actor, "CODER");
    assert_eq!(handoff.to_actor, "NEXT_THREAD");
    assert_eq!(handoff.branch, "agentterm/task-1");
    assert_eq!(handoff.worktree_id, "worktree-1");
    assert_eq!(
        handoff.checkpoint_ref.as_deref(),
        Some("refs/agentterm/checkpoints/thread-1/loop-1")
    );
    assert_eq!(handoff.checkpoint_commit.as_deref(), Some("commit-diff"));
    assert_eq!(
        handoff.reviewer_decision.as_deref(),
        Some("request_changes")
    );
    assert_eq!(handoff.reviewer_summary.as_deref(), Some("review"));
    assert!(
        handoff
            .constraints
            .iter()
            .any(|item| item.contains("[REDACTED]"))
    );
    assert!(!handoff.comm.payload_json.contains("sk-test-secret-value"));
    let (duplicate, created_again) = fixture.repository.create_thread_handoff(&request).unwrap();
    assert!(!created_again);
    assert_eq!(duplicate.handoff_id, handoff.handoff_id);
    let listed = fixture
        .repository
        .list_thread_handoffs(&ThreadHandoffQuery {
            run_id: Some(dispatch.run.id.clone()),
            limit: None,
            project_ids: None,
        })
        .unwrap();
    assert_eq!(listed.items.len(), 1);
    assert_eq!(listed.items[0].handoff_id, handoff.handoff_id);
    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert!(
        snapshot
            .comms
            .iter()
            .any(|comm| comm.edge_type == BotCommEdgeType::Handoff)
    );
}

#[test]
fn paused_run_that_keeps_its_lease_rejects_old_worker_results() {
    let fixture = Fixture::new("paused-keeps-lease");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let run_id = dispatch.run.id.clone();
    let epoch = dispatch.lease.lease_epoch;
    let kept = fixture
        .repository
        .pause_workflow_keeping_lease(
            &run_id,
            epoch,
            crate::protocol::ERR_WORKER_TERMINATION_FAILED,
            2_000,
        )
        .unwrap();
    assert_eq!(kept.run.status, WorkflowRunStatus::Paused);
    assert_eq!(kept.lease.lease_epoch, epoch);
    let internal = fixture
        .repository
        .pause_running_workflow(&run_id, epoch, "MAX_WALL_SECS", 2_050)
        .unwrap_err();
    assert!(
        matches!(internal, RepositoryError::Conflict(_)),
        "{internal:?}"
    );
    assert!(
        fixture
            .repository
            .assert_worktree_lease("worktree-1", &run_id, epoch, 0)
            .is_ok(),
        "the drive loop's own pause must not release a retained lease"
    );

    let coder = fixture
        .repository
        .record_coder_result(&CoderResult {
            run_id: run_id.clone(),
            lease_epoch: epoch,
            thread_id: "thread-1".into(),
            commit_sha: "commit-x".into(),
            base_sha: "base".into(),
            diff_sha: "diff-x".into(),
            exit_code: 0,
            stderr_tail: String::new(),
            now: 2_100,
        })
        .unwrap_err();
    assert!(matches!(coder, RepositoryError::Conflict(_)), "{coder:?}");
    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(crate::protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert_eq!(
        run.current_turns, 0,
        "a rejected result must not be recorded"
    );
    assert_eq!(
        run.current_loop, 1,
        "a rejected result must not bump the epoch"
    );
    assert_eq!(run.decision_repair_attempts, 0);
    assert_eq!(
        run.last_diff_sha.as_deref(),
        None,
        "a rejected result must not overwrite the diff"
    );
    let lease = fixture
        .repository
        .assert_worktree_lease("worktree-1", &run_id, epoch, 0)
        .expect("the retained lease keeps its original epoch");
    assert_eq!(lease.lease_epoch, epoch);
}

#[test]
fn paused_run_that_keeps_its_lease_rejects_old_reviewer_results() {
    let fixture = Fixture::new("paused-keeps-lease-reviewer");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let run_id = dispatch.run.id.clone();
    let epoch = dispatch.lease.lease_epoch;
    let recorded = fixture
        .repository
        .record_coder_result(&CoderResult {
            run_id: run_id.clone(),
            lease_epoch: epoch,
            thread_id: "thread-1".into(),
            commit_sha: "commit-x".into(),
            base_sha: "base".into(),
            diff_sha: "diff-x".into(),
            exit_code: 0,
            stderr_tail: String::new(),
            now: 1_500,
        })
        .unwrap();
    assert_eq!(recorded.run.status, WorkflowRunStatus::Running);
    let reviewer_epoch = recorded.lease.lease_epoch;
    assert_eq!(recorded.lease.owner_role, LeaseOwnerRole::ReviewerSnapshot);
    assert_eq!(reviewer_epoch, epoch + 1);

    let kept = fixture
        .repository
        .pause_workflow_keeping_lease(
            &run_id,
            reviewer_epoch,
            crate::protocol::ERR_WORKER_TERMINATION_FAILED,
            2_000,
        )
        .unwrap();
    assert_eq!(kept.run.status, WorkflowRunStatus::Paused);
    assert_eq!(kept.lease.lease_epoch, reviewer_epoch);
    assert_eq!(kept.lease.owner_role, LeaseOwnerRole::ReviewerSnapshot);

    // The lease epoch and role still match a Reviewer result; only the run
    // status gate can reject it now that the run is Paused with that lease.
    let review = fixture
        .repository
        .record_reviewer_decision(&ReviewerResult {
            run_id: run_id.clone(),
            lease_epoch: reviewer_epoch,
            decision: crate::automation::ReviewDecision::Approve,
            summary: "late review".into(),
            now: 2_100,
        })
        .unwrap_err();
    assert!(matches!(review, RepositoryError::Conflict(_)), "{review:?}");
    let invalid = fixture
        .repository
        .record_invalid_reviewer_output(&run_id, reviewer_epoch, 2_100)
        .unwrap_err();
    assert!(
        matches!(invalid, RepositoryError::Conflict(_)),
        "{invalid:?}"
    );

    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    let run = snapshot.runs.iter().find(|run| run.id == run_id).unwrap();
    assert_eq!(run.status, WorkflowRunStatus::Paused);
    assert_eq!(
        run.pause_reason.as_deref(),
        Some(crate::protocol::ERR_WORKER_TERMINATION_FAILED)
    );
    assert_eq!(run.current_loop, 1);
    assert_eq!(
        run.decision_repair_attempts, 0,
        "a rejected invalid-output must not bump the repair attempts"
    );
    let lease = fixture
        .repository
        .assert_worktree_lease("worktree-1", &run_id, reviewer_epoch, 0)
        .expect("the retained reviewer lease keeps its epoch");
    assert_eq!(lease.lease_epoch, reviewer_epoch);
    assert_eq!(lease.owner_role, LeaseOwnerRole::ReviewerSnapshot);
}

#[test]
fn pause_keeping_lease_uses_its_own_idempotency_key() {
    let fixture = Fixture::new("pause-keep-comms");
    let dispatch = fixture.dispatch("daemon-a", 3, 1_000);
    let run_id = dispatch.run.id.clone();
    let epoch = dispatch.lease.lease_epoch;
    let kept = fixture
        .repository
        .pause_workflow_keeping_lease(
            &run_id,
            epoch,
            crate::protocol::ERR_WORKER_TERMINATION_FAILED,
            2_000,
        )
        .unwrap();
    assert!(
        kept.comms[0]
            .payload_json
            .contains("\"leaseRetained\":true"),
        "{}",
        kept.comms[0].payload_json
    );
    let kept_again = fixture
        .repository
        .pause_workflow_keeping_lease(
            &run_id,
            epoch,
            crate::protocol::ERR_WORKER_TERMINATION_FAILED,
            2_050,
        )
        .unwrap();
    assert_eq!(
        kept_again.comms[0].comm_id, kept.comms[0].comm_id,
        "retrying keep-lease pause with the same reason stays idempotent"
    );

    let paused = fixture
        .repository
        .pause_workflow(
            &run_id,
            epoch,
            crate::protocol::ERR_WORKER_TERMINATION_FAILED,
            2_100,
        )
        .unwrap();
    assert_ne!(
        paused.comms[0].comm_id, kept.comms[0].comm_id,
        "the release retry with the same reason must not reuse the leaseRetained comm"
    );
    assert!(!paused.comms[0].payload_json.contains("leaseRetained"));
    assert_eq!(
        kept.comms[0].idempotency_key,
        format!("pause-keep-lease:WORKER_TERMINATION_FAILED:{run_id}:{epoch}")
    );
    assert_eq!(
        paused.comms[0].idempotency_key,
        format!("pause:WORKER_TERMINATION_FAILED:{run_id}:{epoch}")
    );
    let snapshot = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(
        snapshot
            .comms
            .iter()
            .filter(|comm| comm.idempotency_key.starts_with("pause"))
            .count(),
        2
    );
    assert!(
        fixture
            .repository
            .assert_worktree_lease("worktree-1", &run_id, epoch, 0)
            .is_err(),
        "the release retry clears the lease"
    );
}

#[test]
fn bot_comms_queries_filter_runs_by_status_worktree_and_window() {
    let fixture = Fixture::new("bot-comms-run-filter");
    for index in [2u32, 3] {
        fixture
            .repository
            .attach_worktree(&WorktreeRecord {
                id: format!("worktree-{index}"),
                task_id: "task-1".into(),
                path: fixture
                    ._directory
                    .join(format!("worktree-{index}"))
                    .to_string_lossy()
                    .into_owned(),
                branch: format!("agentterm/task-1-{index}"),
                writer_lease_id: None,
                archived: false,
            })
            .unwrap();
    }
    let dispatch = |issue_id: &str, worktree_id: &str, now: u64| {
        fixture
            .repository
            .dispatch_workflow(&WorkflowDispatch {
                run_id: String::new(),
                issue_id: issue_id.into(),
                task_id: "task-1".into(),
                worktree_id: worktree_id.into(),
                daemon_instance_id: "daemon-a".into(),
                budgets: crate::automation::WorkflowBudgets::default(),
                initial_instruction: None,
                verification_argv: Vec::new(),
                coder_cli: None,
                reviewer_cli: None,
                child_pid: None,
                child_start_ts: None,
                now,
            })
            .unwrap()
    };
    let older_active = dispatch("issue-active-1", "worktree-1", 1_000);
    let newer_active = dispatch("issue-active-2", "worktree-2", 1_100);
    let newer_paused = dispatch("issue-paused", "worktree-3", 2_000);
    fixture
        .repository
        .pause_workflow(
            &newer_paused.run.id,
            newer_paused.lease.lease_epoch,
            "BOT_COMMS_FILTER_TEST",
            3_000,
        )
        .unwrap();

    // `limit` alone still caps comms and runs together: the newest PAUSED run
    // hides both older RUNNING runs behind a one-row window.
    let bounded = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            limit: Some(1),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(bounded.runs_truncated);
    assert_eq!(bounded.runs.len(), 1);
    assert_eq!(bounded.runs[0].id, newer_paused.run.id);
    assert_eq!(bounded.runs[0].status, WorkflowRunStatus::Paused);
    assert!(
        bounded
            .runs
            .iter()
            .all(|run| run.status != WorkflowRunStatus::Running)
    );
    assert_eq!(bounded.comms.len(), 1);

    // AskOrchestrator's query: server-side RUNNING filter with a separate runs
    // window and a one-row comms page.
    let active = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            limit: Some(1),
            run_status: Some(WorkflowRunStatus::Running),
            run_limit: Some(200),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(!active.runs_truncated);
    assert_eq!(
        active
            .runs
            .iter()
            .map(|run| run.id.as_str())
            .collect::<Vec<_>>(),
        vec![newer_active.run.id.as_str(), older_active.run.id.as_str()]
    );
    assert!(
        active
            .runs
            .iter()
            .all(|run| run.status == WorkflowRunStatus::Running)
    );
    assert_eq!(active.comms.len(), 1, "limit still caps the comms page");

    // Without a separate run_limit the status filter inherits `limit` and still
    // caps the run window, so the caller must pass run_limit explicitly.
    let narrow_active = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            limit: Some(1),
            run_status: Some(WorkflowRunStatus::Running),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(narrow_active.runs_truncated);
    assert_eq!(narrow_active.runs.len(), 1);
    assert_eq!(narrow_active.runs[0].id, newer_active.run.id);

    // WorktreeReviewPanel's query: server-side worktree scope for runs and leases.
    let scoped = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            limit: Some(200),
            worktree_id: Some("worktree-1".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(scoped.runs.len(), 1);
    assert_eq!(scoped.runs[0].id, older_active.run.id);
    assert_eq!(scoped.leases.len(), 1);
    assert_eq!(scoped.leases[0].worktree_id, "worktree-1");
    assert_eq!(scoped.leases[0].run_id, older_active.run.id);

    // Combining the status filter with a worktree scope intersects both.
    let scoped_active = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            limit: Some(1),
            run_status: Some(WorkflowRunStatus::Running),
            run_limit: Some(200),
            worktree_id: Some("worktree-2".into()),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert_eq!(scoped_active.runs.len(), 1);
    assert_eq!(scoped_active.runs[0].id, newer_active.run.id);

    let scoped_without_active = fixture
        .repository
        .list_bot_comms(&BotCommsQuery {
            worktree_id: Some("worktree-3".into()),
            run_status: Some(WorkflowRunStatus::Running),
            ..BotCommsQuery::default()
        })
        .unwrap();
    assert!(scoped_without_active.runs.is_empty());
    assert!(!scoped_without_active.runs_truncated);
    assert!(scoped_without_active.leases.is_empty());
}

#[test]
fn running_runs_have_a_partial_index_for_the_dispatch_count() {
    let fixture = Fixture::new("running-runs-index");
    let connection = fixture.repository.connection_guard().unwrap();
    let definition: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'workflow_runs_running_idx'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        definition.contains("WHERE status = 'RUNNING'"),
        "{definition}"
    );
    let plan: Vec<String> = connection
        .prepare("EXPLAIN QUERY PLAN SELECT COUNT(*) FROM workflow_runs WHERE status = 'RUNNING'")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        plan.iter()
            .any(|detail| detail.contains("workflow_runs_running_idx")),
        "the dispatch count must keep using the partial index: {plan:?}"
    );
}

fn capped_dispatch(issue_id: &str, now: u64) -> WorkflowDispatch {
    WorkflowDispatch {
        run_id: String::new(),
        issue_id: issue_id.into(),
        task_id: "task-1".into(),
        worktree_id: "worktree-1".into(),
        daemon_instance_id: "daemon-a".into(),
        budgets: crate::automation::WorkflowBudgets::default(),
        initial_instruction: None,
        verification_argv: Vec::new(),
        coder_cli: None,
        reviewer_cli: None,
        child_pid: None,
        child_start_ts: None,
        now,
    }
}

#[test]
fn dispatch_with_limit_rejects_at_the_cap_without_writing_and_keeps_idempotent_retries() {
    let fixture = Fixture::new("dispatch-limit");
    let first = fixture
        .repository
        .dispatch_workflow_with_limit(&capped_dispatch("issue-1", 1_000), 1)
        .unwrap();
    assert!(first.created);
    let before = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(before.runs.len(), 1);

    let rejected = fixture
        .repository
        .dispatch_workflow_with_limit(&capped_dispatch("issue-2", 2_000), 1)
        .expect_err("a second new issue must not pass the global RUNNING cap");
    assert!(
        matches!(rejected, RepositoryError::Limit(_)),
        "{rejected:?}"
    );
    assert_eq!(rejected.to_string(), "受管主任务已达到全局占用上限");

    let after = fixture
        .repository
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(
        after.revision, before.revision,
        "a rejected dispatch must not bump the revision"
    );
    assert_eq!(after.runs.len(), 1);
    assert_eq!(after.comms.len(), before.comms.len());
    assert_eq!(after.leases.len(), 1);
    assert_eq!(after.runs[0].id, first.run.id);
    assert_eq!(
        fixture
            .repository
            .workflow_dispatch_counts("issue-2")
            .unwrap(),
        (1, false),
        "the rejected issue must not have gained a run"
    );

    // The same issue's retry is idempotent and is not blocked by the cap.
    let retried = fixture
        .repository
        .dispatch_workflow_with_limit(&capped_dispatch("issue-1", 3_000), 1)
        .unwrap();
    assert!(!retried.created);
    assert_eq!(retried.run.id, first.run.id);
    assert_eq!(retried.lease.lease_epoch, first.lease.lease_epoch);

    // Releasing the lease and pausing the run frees the slot.
    fixture
        .repository
        .pause_workflow(
            &first.run.id,
            first.lease.lease_epoch,
            "DISPATCH_LIMIT_TEST",
            4_000,
        )
        .unwrap();
    let next = fixture
        .repository
        .dispatch_workflow_with_limit(&capped_dispatch("issue-2", 5_000), 1)
        .unwrap();
    assert!(next.created);
    assert_eq!(next.run.status, WorkflowRunStatus::Running);
    assert_eq!(next.run.issue_id, "issue-2");
}

#[test]
fn capped_dispatch_keeps_slot_for_approval_and_unconfirmed_stop() {
    let fixture = Fixture::new("occupied-approval");
    let first = fixture
        .repository
        .dispatch_workflow_with_limit(&capped_dispatch("first", 1_000), 1)
        .unwrap();
    let approval = fixture
        .repository
        .request_action_approval(&ApprovalActionRequest {
            run_id: first.run.id.clone(),
            action_type: "git_push".into(),
            command: "git push".into(),
            lease_epoch: first.lease.lease_epoch,
            idempotency_key: "wait".into(),
            now: 1_100,
        })
        .unwrap();
    assert!(matches!(
        fixture
            .repository
            .dispatch_workflow_with_limit(&capped_dispatch("second", 1_200), 1),
        Err(RepositoryError::Limit(_))
    ));
    fixture
        .repository
        .pause_workflow_keeping_lease(
            &first.run.id,
            approval.lease_epoch,
            "WORKER_TERMINATION_FAILED",
            1_300,
        )
        .unwrap();
    assert_eq!(
        fixture
            .repository
            .workflow_dispatch_counts("second")
            .unwrap(),
        (1, false)
    );
    assert!(matches!(
        fixture
            .repository
            .dispatch_workflow_with_limit(&capped_dispatch("second", 40_000), 1),
        Err(RepositoryError::Limit(_))
    ));
    fixture
        .repository
        .pause_workflow(
            &first.run.id,
            approval.lease_epoch,
            "OPERATOR_CONFIRMED_STOP",
            1_500,
        )
        .unwrap();
    assert!(
        fixture
            .repository
            .dispatch_workflow_with_limit(&capped_dispatch("second", 1_600), 1)
            .unwrap()
            .created
    );
}

#[test]
fn dependency_gate_checks_queue_and_dispatch_and_preserves_active_dependency() {
    use crate::repository::TaskPriority;
    let fixture = Fixture::new("dependency-gate");
    let repo = &fixture.repository;
    let mut prerequisite = repo.snapshot().unwrap().tasks[0].clone();
    prerequisite.id = "prerequisite".into();
    prerequisite.title = "前置任务".into();
    repo.create_task(&prerequisite).unwrap();
    repo.update_task_assignment(
        "task-1",
        "project-1",
        TaskPriority::Normal,
        None,
        Some(&["prerequisite".into()]),
    )
    .unwrap();
    let dispatch = WorkflowDispatch {
        run_id: "dependent-run".into(),
        issue_id: "issue-1".into(),
        task_id: "task-1".into(),
        worktree_id: "worktree-1".into(),
        daemon_instance_id: "daemon".into(),
        budgets: Default::default(),
        initial_instruction: None,
        verification_argv: vec![],
        coder_cli: None,
        reviewer_cli: None,
        child_pid: None,
        child_start_ts: None,
        now: 100,
    };
    let revision = repo.board_revision().unwrap();
    assert!(repo.enqueue_workflow(&dispatch).is_err());
    assert!(repo.dispatch_workflow(&dispatch).is_err());
    assert!(repo.workflow_queue().unwrap().is_empty());
    assert_eq!(repo.board_revision().unwrap(), revision);
    {
        let connection = repo.connection_guard().unwrap();
        connection
            .execute(
                "UPDATE tasks SET status = 'Done', human_approved = 1 WHERE id = 'prerequisite'",
                [],
            )
            .unwrap();
    }
    let queue = repo.enqueue_workflow(&dispatch).unwrap();
    assert_eq!(queue.len(), 1);
    assert!(
        repo.update_task_assignment("task-1", "project-1", TaskPriority::Normal, None, Some(&[]))
            .is_err()
    );
    {
        let connection = repo.connection_guard().unwrap();
        assert!(
            crate::repository::ensure_not_required_by_active_tasks(&connection, "prerequisite")
                .is_err()
        );
    }
    assert!(
        repo.promote_workflow(&dispatch, 1, queue[0].sequence)
            .unwrap()
            .created
    );
    assert!(repo.workflow_queue().unwrap().is_empty());
}

#[test]
fn workflow_queue_persists_and_only_promotes_the_first_bound_request() {
    let fixture = Fixture::new("workflow-fifo");
    let mut other = fixture.repository.snapshot().unwrap().tasks[0].clone();
    other.id = "task-2".into();
    fixture.repository.create_task(&other).unwrap();
    fixture
        .repository
        .attach_worktree(&WorktreeRecord {
            id: "worktree-2".into(),
            task_id: other.id.clone(),
            path: "/tmp/w2".into(),
            branch: "second".into(),
            archived: false,
            writer_lease_id: None,
        })
        .unwrap();
    let first = capped_dispatch("first", 1_000);
    let mut second = capped_dispatch("second", 1_100);
    second.task_id = other.id;
    second.worktree_id = "worktree-2".into();
    let first_queue = fixture.repository.enqueue_workflow(&first).unwrap();
    assert_eq!(first_queue.len(), 1);
    assert_eq!(
        fixture.repository.enqueue_workflow(&first).unwrap(),
        first_queue
    );
    let queue = fixture.repository.enqueue_workflow(&second).unwrap();
    let first_sequence = queue[0].sequence;
    let second_sequence = queue[1].sequence;
    let mut same_issue = second.clone();
    same_issue.task_id = "task-1".into();
    assert!(matches!(
        fixture.repository.enqueue_workflow(&same_issue),
        Err(RepositoryError::Conflict(_))
    ));
    let reopened = SqliteBoardRepository::open(fixture.repository.path()).unwrap();
    assert_eq!(reopened.workflow_queue().unwrap(), queue);
    assert_eq!(queue[1].position, 2);
    assert!(
        reopened
            .promote_workflow(&second, 1, second_sequence)
            .is_err()
    );
    assert!(reopened.dispatch_workflow_with_limit(&first, 1).is_err());
    let mut tampered = first.clone();
    tampered.budgets.max_loops = 8;
    assert!(
        reopened
            .promote_workflow(&tampered, 1, first_sequence)
            .is_err()
    );
    let run = reopened
        .promote_workflow(&first, 1, first_sequence)
        .unwrap();
    assert!(run.created);
    assert_eq!(
        reopened.workflow_queue().unwrap()[0].dispatch.task_id,
        "task-2"
    );
    assert!(matches!(
        reopened.promote_workflow(&second, 1, second_sequence),
        Err(RepositoryError::Limit(_))
    ));
    assert!(
        reopened
            .cancel_queued_workflow("task-2", second_sequence)
            .unwrap()
            .is_empty()
    );
    let requeued = reopened.enqueue_workflow(&second).unwrap();
    assert_ne!(requeued[0].sequence, second_sequence);
    assert!(matches!(
        reopened.promote_workflow(&second, 1, second_sequence),
        Err(RepositoryError::Conflict(_))
    ));
    assert!(matches!(
        reopened.cancel_queued_workflow("task-2", second_sequence),
        Err(RepositoryError::Conflict(_))
    ));
    assert_eq!(reopened.workflow_queue().unwrap(), requeued);
    assert_eq!(
        reopened.workflow_dispatch_counts("first").unwrap(),
        (1, true)
    );
}

#[test]
fn selected_cli_roles_are_persistent_and_cannot_change_on_retry() {
    use crate::automation::ManagedCli;
    let fixture = Fixture::new("managed-cli-binding");
    let mut request = capped_dispatch("cli-selection", 1_000);
    request.coder_cli = Some(ManagedCli::Codex);
    request.reviewer_cli = Some(ManagedCli::Claude);
    let run = fixture
        .repository
        .dispatch_workflow_with_limit(&request, 1)
        .unwrap()
        .run;
    assert_eq!(
        fixture.repository.workflow_cli_binding(&run.id).unwrap(),
        (Some(ManagedCli::Codex), Some(ManagedCli::Claude))
    );
    let reopened = SqliteBoardRepository::open(fixture.repository.path()).unwrap();
    assert_eq!(
        reopened.workflow_cli_binding(&run.id).unwrap(),
        (Some(ManagedCli::Codex), Some(ManagedCli::Claude))
    );
    request.reviewer_cli = Some(ManagedCli::Codex);
    assert!(matches!(
        reopened.dispatch_workflow_with_limit(&request, 1),
        Err(RepositoryError::Conflict(_))
    ));
}

#[test]
fn active_issue_retry_rejects_changed_worktree_binding() {
    let fixture = Fixture::new("occupied-binding");
    let first = capped_dispatch("same", 1_000);
    fixture
        .repository
        .dispatch_workflow_with_limit(&first, 1)
        .unwrap();
    let mut wrong = first;
    wrong.worktree_id = "unrelated-worktree".into();
    assert!(matches!(
        fixture.repository.dispatch_workflow_with_limit(&wrong, 1),
        Err(RepositoryError::Conflict(_))
    ));
}

#[test]
fn legacy_reservation_and_sqlite_dispatch_share_one_admission_lock() {
    use crate::task_ledger::{Ledger, LedgerError};
    let fixture = Fixture::new("cross-entry-admission");
    let path = fixture.repository.path().to_path_buf();
    let ledger = Ledger::at(&fixture._directory.join("agentterm-main-task-ledger.log")).unwrap();
    ledger.initialize().unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let legacy = ledger.clone();
    let legacy_barrier = barrier.clone();
    let legacy_path = path.clone();
    let claim = std::thread::spawn(move || {
        legacy_barrier.wait();
        legacy.claim_checked("legacy", "project", "owner", || {
            if SqliteBoardRepository::has_occupied_workflow_at(&legacy_path).unwrap() {
                Err(LedgerError::Occupied)
            } else {
                Ok(())
            }
        })
    });
    barrier.wait();
    let dispatch = ledger.while_unoccupied(|| {
        fixture
            .repository
            .dispatch_workflow_with_limit(&capped_dispatch("daemon", 1_000), 1)
    });
    let claimed = claim.join().unwrap().is_ok();
    let dispatched = dispatch.is_ok_and(|result| result.is_ok());
    assert_ne!(claimed, dispatched);
    assert_eq!(ledger.snapshot().unwrap().active.is_some(), claimed);
    assert_eq!(
        SqliteBoardRepository::has_occupied_workflow_at(&path).unwrap(),
        dispatched
    );
}

#[test]
fn concurrent_capped_dispatches_admit_only_one_new_run() {
    let Fixture {
        _directory: directory,
        repository: first,
    } = Fixture::new("dispatch-limit-race");
    // Two independent connections to the same database file. Sharing one
    // repository would serialise both dispatches on its single
    // Mutex<Connection> and never exercise SQLite's BEGIN IMMEDIATE write-lock
    // contention.
    let second = SqliteBoardRepository::open(directory.join("board.sqlite3"))
        .expect("open a second independent connection");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = [("issue-race-0", first), ("issue-race-1", second)]
        .into_iter()
        .enumerate()
        .map(|(index, (issue_id, repository))| {
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                repository.dispatch_workflow_with_limit(
                    &capped_dispatch(issue_id, 1_000 + index as u64),
                    1,
                )
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    let created = results
        .iter()
        .filter(|result| matches!(result, Ok(value) if value.created))
        .count();
    let limited = results
        .iter()
        .filter(|result| matches!(result, Err(RepositoryError::Limit(_))))
        .count();
    assert_eq!((created, limited), (1, 1));
    // Both connections are closed with their threads; read the committed
    // state through a third independent connection.
    let snapshot = SqliteBoardRepository::open(directory.join("board.sqlite3"))
        .unwrap()
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap();
    assert_eq!(
        snapshot.runs.len(),
        1,
        "the rejected dispatch must not leave a run row"
    );
    assert_eq!(snapshot.leases.len(), 1);
}

struct GitIndexLockWorktree {
    worktree: PathBuf,
    lock: PathBuf,
}

impl Drop for GitIndexLockWorktree {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(
                self.worktree.join(".git"),
                fs::Permissions::from_mode(0o755),
            );
        }
        let _ = fs::remove_dir_all(&self.worktree);
    }
}

fn git_index_lock_worktree(label: &str) -> GitIndexLockWorktree {
    let worktree = std::env::temp_dir().join(format!(
        "agentterm-git-lock-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let git_dir = worktree.join(".git");
    fs::create_dir_all(&git_dir).unwrap();
    let lock = git_dir.join("index.lock");
    GitIndexLockWorktree { worktree, lock }
}

#[test]
fn stale_git_index_lock_is_removed_and_a_missing_lock_is_not_an_error() {
    use super::leases::clear_git_index_lock;

    let fixture = git_index_lock_worktree("removed");
    fs::write(&fixture.lock, b"stale").unwrap();
    assert!(clear_git_index_lock(&fixture.worktree).is_ok());
    assert!(!fixture.lock.exists());
    // A competing cleanup may already have removed the lock.
    assert!(clear_git_index_lock(&fixture.worktree).is_ok());
    // A worktree without a .git directory has no lock to clear.
    assert!(clear_git_index_lock(&fixture.worktree.join("absent")).is_ok());
}

#[cfg(unix)]
#[test]
fn stale_git_index_lock_reports_a_real_delete_failure() {
    use super::leases::clear_git_index_lock;
    use std::os::unix::fs::PermissionsExt;

    let fixture = git_index_lock_worktree("unwritable");
    fs::write(&fixture.lock, b"stale").unwrap();
    let git_dir = fixture.worktree.join(".git");
    fs::set_permissions(&git_dir, fs::Permissions::from_mode(0o555)).unwrap();
    // The fixture guard restores the directory mode before removing it.
    let result = clear_git_index_lock(&fixture.worktree);
    let error = result.expect_err("removal from a read-only directory should fail");
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(fixture.lock.exists());
}

#[cfg(windows)]
#[test]
fn stale_git_index_lock_reports_a_real_delete_failure() {
    use super::leases::clear_git_index_lock;
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = git_index_lock_worktree("locked");
    fs::write(&fixture.lock, b"stale").unwrap();
    // Holding the lock without delete sharing makes remove_file fail.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&fixture.lock)
        .unwrap();
    let result = clear_git_index_lock(&fixture.worktree);
    drop(held);
    assert!(
        result.is_err(),
        "a held lock should not be reported as removed"
    );
    assert!(fixture.lock.exists());
}

#[test]
fn cli_usage_receipts_are_bound_to_attempts_and_survive_reopen() {
    use crate::automation::{CliTokenUsage, ManagedCli, RunUsageAttempt};
    let fixture = Fixture::new("cli-usage");
    let repo = &fixture.repository;
    let dispatch = fixture.dispatch("daemon-a", 3, 1000);
    let id = &dispatch.run.id;
    repo.connection_guard().unwrap().execute(
        "INSERT INTO workflow_cli_bindings(run_id,coder_cli,reviewer_cli) VALUES (?1,'codex','claude')", [id],
    ).unwrap();
    let epoch = dispatch.lease.lease_epoch;
    assert!(
        repo.list_bot_comms(&BotCommsQuery::default())
            .unwrap()
            .run_usage
            .is_empty()
    );
    repo.attach_lease_child("worktree-1", id, epoch, 42, Some(10), 1100)
        .unwrap();
    let mut attempt = RunUsageAttempt {
        attempt_id: "attempt-one".into(),
        run_id: id.clone(),
        loop_index: dispatch.run.current_loop,
        lease_epoch: epoch,
        role: LeaseOwnerRole::Coder,
        cli: Some(ManagedCli::Codex),
        pid: 42,
        process_started_at: Some(10),
        recorded_at: 1101,
        usage: None,
        finished: false,
    };
    let mut wrong = attempt.clone();
    wrong.pid = 43;
    assert!(repo.begin_run_usage(&wrong).is_err());
    wrong = attempt.clone();
    wrong.cli = Some(ManagedCli::Claude);
    assert!(repo.begin_run_usage(&wrong).is_err());
    repo.begin_run_usage(&attempt).unwrap();
    let usage = CliTokenUsage {
        input_tokens: 100,
        output_tokens: 30,
        cached_input_tokens: Some(20),
    };
    repo.finish_run_usage(&attempt.attempt_id, Some(usage))
        .unwrap();
    repo.finish_run_usage(&attempt.attempt_id, Some(usage))
        .unwrap();
    assert!(repo.finish_run_usage(&attempt.attempt_id, None).is_err());
    // Another execution can share the same loop/epoch after a provider retry.
    repo.attach_lease_child("worktree-1", id, epoch, 43, Some(20), 1150)
        .unwrap();
    attempt.attempt_id = "attempt-two".into();
    attempt.pid = 43;
    attempt.process_started_at = Some(20);
    attempt.recorded_at = 1151;
    repo.begin_run_usage(&attempt).unwrap();
    let reopened = SqliteBoardRepository::open(repo.path()).unwrap();
    let first = reopened
        .list_bot_comms(&BotCommsQuery::default())
        .unwrap()
        .run_usage
        .remove(0);
    assert_eq!(
        (
            first.attempts,
            first.reported_attempts,
            first.missing_attempts
        ),
        (2, 1, 1)
    );
    assert_eq!(
        (
            first.input_tokens,
            first.output_tokens,
            first.cached_input_tokens
        ),
        (100, 30, Some(20))
    );
    // After pause, an accounting receipt can finish only the registered attempt;
    // it cannot change the run status or grant another worker a lease.
    repo.pause_workflow(id, epoch, "operator", 1200).unwrap();
    reopened
        .finish_run_usage(
            &attempt.attempt_id,
            Some(CliTokenUsage {
                input_tokens: 40,
                output_tokens: 10,
                cached_input_tokens: None,
            }),
        )
        .unwrap();
    let snapshot = reopened.list_bot_comms(&BotCommsQuery::default()).unwrap();
    assert_eq!(snapshot.runs[0].status, WorkflowRunStatus::Paused);
    let total = &snapshot.run_usage[0];
    assert_eq!(
        (
            total.attempts,
            total.reported_attempts,
            total.missing_attempts
        ),
        (2, 2, 0)
    );
    assert_eq!(
        (
            total.input_tokens,
            total.output_tokens,
            total.cached_input_tokens
        ),
        (140, 40, None)
    );
    assert_eq!(total.coder_input_tokens, 140);
}
