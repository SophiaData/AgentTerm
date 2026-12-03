use super::{
    Action, Request, agents, apply_verified_action, engine::Engine, intake, model::*,
    validate_request, workspace,
};
use crate::{
    projects::ProjectStore,
    task_commands::TaskLedgerState,
    task_document::ProcessIdentity,
    task_ledger::{LedgerError, Phase},
    task_process,
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[test]
fn managed_output_schema_uses_only_the_approved_artifact_and_edit_paths() {
    let schema = super::artifact_schema(&["report.txt".into()], &["src/main.py".into()]);
    assert_eq!(
        schema["properties"]["artifacts"]["items"]["properties"]["path"]["enum"],
        json!(["report.txt"])
    );
    assert_eq!(
        schema["properties"]["edits"]["items"]["properties"]["path"]["enum"],
        json!(["src/main.py"])
    );
    assert_eq!(schema["properties"]["artifacts"]["minItems"], 1);
    assert_eq!(schema["properties"]["artifacts"]["maxItems"], 1);
    assert_eq!(
        super::artifact_schema(&["report.txt".into()], &[])["properties"]["edits"]["maxItems"],
        0
    );
    let invalid =
        json!({"type":"result","subtype":"success","is_error":true,"structured_output":{}});
    assert!(
        super::decode_managed_claude_artifact::<Value>(&serde_json::to_vec(&invalid).unwrap())
            .is_err()
    );
}

const ID: &str = "012345678901234567890123";
const SECOND: &str = "012345678901234567890124";
const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn time(value: &str) -> DateTime<Utc> {
    value.parse().unwrap()
}

fn discussion_fixture() -> (tempfile::TempDir, super::Delivery) {
    let root = tempfile::tempdir().unwrap();
    let delivery = super::Delivery::default();
    delivery.configure(root.path().into()).unwrap();
    let config = config(root.path());
    write_json(&root.path().join(CONFIG_FILE), &config).unwrap();
    let mut db = Db {
        schema: 1,
        binding: config.identity().unwrap(),
        ..Db::default()
    };
    db.tasks
        .insert(ID.into(), task(Some(flow(&config, root.path(), BASE))));
    let mut second = task(None);
    second.source.id = SECOND.into();
    db.tasks.insert(SECOND.into(), second);
    write_json(&root.path().join(STATE_FILE), &db).unwrap();
    (root, delivery)
}

fn message_post(delivery: &super::Delivery, number: usize, body: &str) -> super::discussion::Post {
    super::discussion::Post {
        task_id: ID.into(),
        context: super::discussion::read(delivery, ID).unwrap().context,
        id: format!("{number:032x}"),
        body: body.into(),
        reply_to: None,
    }
}

fn discussion_run() -> Attempt {
    Attempt {
        step: "plan".into(),
        number: 1,
        runner: "Fixture".into(),
        timestamp: time("2026-12-01T08:01:00+08:00"),
        base: BASE.into(),
        process: None,
        outcome: Outcome::Passed,
        summary: "合成回执".into(),
        exit_code: Some(0),
        output_digest: None,
        commit: None,
        patch: None,
        acceptance: vec![],
    }
}

#[test]
fn discussion_persists_and_replays_after_restart_without_touching_workflow() {
    use super::discussion;
    let (root, delivery) = discussion_fixture();
    let state_path = root.path().join(STATE_FILE);
    let original = fs::read(&state_path).unwrap();
    let file = root.path().join(format!("agentterm-discussion-{ID}.json"));
    assert!(discussion::read(&delivery, ID).unwrap().messages.is_empty());
    assert!(!file.exists());
    // The long-lived worker gate is held during Agent execution.
    let _running = delivery.gate.lock().unwrap();
    let now = time("2026-12-01T08:00:00+08:00");
    let saved =
        discussion::post(&delivery, message_post(&delivery, 1, "保存中文补充"), now).unwrap();
    assert_eq!(saved.messages.len(), 1);
    let restarted = super::Delivery::default();
    restarted.configure(root.path().into()).unwrap();
    let repeated = discussion::post(
        &restarted,
        message_post(&restarted, 1, "保存中文补充"),
        now + chrono::Duration::minutes(1),
    )
    .unwrap();
    assert_eq!(repeated.messages.len(), 1);
    assert_eq!(repeated.messages[0].at, now);
    assert_eq!(
        discussion::read(&restarted, ID).unwrap().messages[0].body,
        "保存中文补充"
    );
    assert_eq!(fs::read(state_path).unwrap(), original);
}

#[test]
fn discussion_rejects_stale_binding_changed_replay_and_foreign_replies() {
    use super::discussion::{self, ReplyTo};
    let (root, delivery) = discussion_fixture();
    let now = time("2026-12-01T08:00:00+08:00");
    discussion::post(&delivery, message_post(&delivery, 1, "原文"), now).unwrap();
    let file = root.path().join(format!("agentterm-discussion-{ID}.json"));
    let before = fs::read(&file).unwrap();
    assert!(discussion::post(&delivery, message_post(&delivery, 1, "改写原文"), now).is_err());
    let mut stale = message_post(&delivery, 2, "旧页面");
    stale.context = "old".into();
    assert!(discussion::post(&delivery, stale, now).is_err());
    let mut reply = message_post(&delivery, 2, "不存在的运行");
    reply.reply_to = Some(ReplyTo::Run {
        step: "review".into(),
        number: 1,
    });
    assert!(discussion::post(&delivery, reply, now).is_err());
    let mut foreign = message_post(&delivery, 2, "另一任务的留言");
    foreign.task_id = SECOND.into();
    foreign.context = discussion::read(&delivery, SECOND).unwrap().context;
    foreign.reply_to = Some(ReplyTo::Message {
        id: format!("{:032x}", 1),
    });
    assert!(discussion::post(&delivery, foreign, now).is_err());
    assert!(discussion::read(&delivery, "../other").is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(
        discussion::read(&delivery, SECOND)
            .unwrap()
            .messages
            .is_empty()
    );
}

#[test]
fn discussion_snapshot_is_frozen_and_next_execution_includes_later_messages() {
    use super::discussion::{self, ReplyTo};
    let (root, delivery) = discussion_fixture();
    let path = root.path().join(STATE_FILE);
    let now = time("2026-12-01T08:00:00+08:00");
    discussion::post(&delivery, message_post(&delivery, 1, "执行前补充"), now).unwrap();
    let db = load_db(&path).unwrap();
    let entry = &db.tasks[ID];
    let prompt = discussion::prepare_prompt(
        root.path(),
        &db.binding,
        entry,
        "plan",
        1,
        "原始任务协议".into(),
    )
    .unwrap();
    assert!(prompt.starts_with("原始任务协议"));
    assert!(prompt.contains("执行前补充"));
    assert!(
        discussion::read(&delivery, ID).unwrap().inputs.is_empty(),
        "no fake run before attempt is saved"
    );
    transact(&path, |db| {
        db.tasks
            .get_mut(ID)
            .unwrap()
            .flow
            .as_mut()
            .unwrap()
            .attempts
            .push(discussion_run());
        Ok(())
    })
    .unwrap();
    let mut reply = message_post(&delivery, 2, "运行后的回复");
    reply.reply_to = Some(ReplyTo::Run {
        step: "plan".into(),
        number: 1,
    });
    let saved = discussion::post(&delivery, reply, now).unwrap();
    assert_eq!(saved.inputs[0].message_ids, vec![format!("{:032x}", 1)]);
    let db = load_db(&path).unwrap();
    assert!(
        discussion::prepare_prompt(
            root.path(),
            &db.binding,
            &db.tasks[ID],
            "plan",
            1,
            "protocol".into()
        )
        .is_err()
    );
    let next = discussion::prepare_prompt(
        root.path(),
        &db.binding,
        &db.tasks[ID],
        "plan",
        2,
        "protocol".into(),
    )
    .unwrap();
    assert!(next.contains("执行前补充") && next.contains("运行后的回复"));
    assert!(!prompt.contains("运行后的回复"));
}

#[test]
fn discussion_waits_for_short_lock_and_preserves_data_when_budget_expires() {
    use super::discussion;
    let (root, delivery) = discussion_fixture();
    let request = message_post(&delivery, 1, "短竞争仍保存原留言");
    let path = crate::journal::companion(&root.path().join(CONFIG_FILE), ".lock");
    let (locked, ready) = std::sync::mpsc::channel();
    let holder_path = path.clone();
    let holder = std::thread::spawn(move || {
        let _guard = crate::journal::lock(&holder_path, true).unwrap();
        locked.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(250));
    });
    ready.recv().unwrap();
    let result = discussion::post(&delivery, request, Utc::now()).unwrap();
    holder.join().unwrap();
    assert_eq!(result.messages.len(), 1);
    let request = message_post(&delivery, 2, "锁持续占用时保留草稿");
    let file = root.path().join(format!("agentterm-discussion-{ID}.json"));
    let before = fs::read(&file).unwrap();
    let _guard = crate::journal::lock(&path, true).unwrap();
    let start = std::time::Instant::now();
    assert!(
        matches!(discussion::post(&delivery, request, Utc::now()), Err(error) if error.contains("接单设置正在更新"))
    );
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn discussion_concurrent_identical_requests_produce_one_message() {
    use super::discussion;
    let (_root, delivery) = discussion_fixture();
    let context = discussion::read(&delivery, ID).unwrap().context;
    std::thread::scope(|scope| {
        let posts: Vec<_> = (0..2)
            .map(|_| {
                let context = context.clone();
                let delivery = &delivery;
                scope.spawn(move || {
                    discussion::post(
                        delivery,
                        discussion::Post {
                            task_id: ID.into(),
                            context,
                            id: "a".repeat(32),
                            body: "同一留言".into(),
                            reply_to: None,
                        },
                        Utc::now(),
                    )
                })
            })
            .collect();
        for post in posts {
            assert_eq!(post.join().unwrap().unwrap().messages.len(), 1);
        }
    });
    assert_eq!(discussion::read(&delivery, ID).unwrap().messages.len(), 1);
}

#[test]
fn discussion_limits_and_corruption_never_overwrite_saved_messages() {
    use super::discussion;
    let (root, delivery) = discussion_fixture();
    let now = time("2026-12-01T08:00:00+08:00");
    discussion::post(&delivery, message_post(&delivery, 1, "原文"), now).unwrap();
    let file = root.path().join(format!("agentterm-discussion-{ID}.json"));
    let before = fs::read(&file).unwrap();
    assert!(
        discussion::post(
            &delivery,
            message_post(&delivery, 2, &"x".repeat(16_001)),
            now
        )
        .is_err()
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    let valid = message_post(&delivery, 2, "应保留草稿");
    fs::write(&file, b"{broken").unwrap();
    assert!(discussion::post(&delivery, valid, now).is_err());
    assert!(discussion::read(&delivery, ID).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"{broken");
}

#[test]
fn engine_holds_before_launch_when_discussion_cannot_be_read() {
    let (root, delivery) = discussion_fixture();
    let config = delivery.config().unwrap().unwrap();
    let path = root.path().join(STATE_FILE);
    let file = root.path().join(format!("agentterm-discussion-{ID}.json"));
    fs::write(&file, b"{broken").unwrap();
    let mut entry = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    git(root.path(), &["init", "-q"]);
    fs::create_dir(root.path().join("src")).unwrap();
    fs::write(root.path().join("src/fixture.txt"), "fixture").unwrap();
    git(root.path(), &["add", "src/fixture.txt"]);
    git(
        root.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "base",
        ],
    );
    let sha = git(root.path(), &["rev-parse", "HEAD"]);
    entry.flow = Some(flow(&config, root.path(), &sha));
    workspace::prepare(root.path(), &entry.id(), entry.flow.as_mut().unwrap()).unwrap();
    let projects = ProjectStore::default();
    entry.flow.as_mut().unwrap().project_id =
        projects.add(root.path().to_str().unwrap()).unwrap().id;
    let state = TaskLedgerState::default();
    let engine = Engine {
        root: root.path(),
        path: &path,
        config: &config,
        project: root.path(),
        projects: &projects,
        state: &state,
        now: &|| time("2026-12-01T08:00:00+08:00"),
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    engine.run_step(&mut entry).unwrap();
    let flow = entry.flow.unwrap();
    assert!(flow.attempts.is_empty());
    assert!(flow.hold.unwrap().contains("记录格式无效"));
    assert_eq!(fs::read(&file).unwrap(), b"{broken");
}

#[test]
fn setup_version_prevents_stale_enable_and_preview_does_not_write_delivery_state() {
    let root = tempfile::tempdir().unwrap();
    let delivery = super::Delivery::default();
    delivery.configure(root.path().to_owned()).unwrap();
    let initial = Config::preview(ID.into(), "Fixture".into(), "example/fixture".into());
    assert!(initial.validate().is_ok());
    assert!(initial.validate_execution().is_err());
    delivery
        .change_settings(None, |_, _| Ok(initial.clone()))
        .unwrap();
    assert!(!root.path().join(STATE_FILE).exists());
    let version = json_digest(&initial).unwrap();
    delivery
        .change_settings(Some(&version), |previous, _| {
            let mut paused = previous.unwrap();
            paused.enabled = false;
            Ok(paused)
        })
        .unwrap();
    assert!(
        delivery
            .change_settings(Some(&version), |_, _| Ok(initial))
            .is_err()
    );
    assert!(!delivery.config().unwrap().unwrap().enabled);
}

#[test]
fn manual_scan_keeps_distinct_same_hour_receipts_and_preview_is_not_dispatchable() {
    let root = tempfile::tempdir().unwrap();
    let mut config = config(root.path());
    let automatic_scope = config.intake_scope().unwrap();
    config.preview_only = true;
    assert_ne!(config.intake_scope().unwrap(), automatic_scope);
    let old_time = time("2026-11-30T10:00:15+08:00");
    let new_time = time("2026-11-30T10:12:00+08:00");
    let slot = scan_slot(old_time).unwrap();
    let binding = config.identity().unwrap();
    let db = Db {
        binding: binding.clone(),
        intake_scope: automatic_scope.clone(),
        scanned_slot: Some(slot),
        reconciled_scan_at: Some(old_time),
        ..Db::default()
    };
    let snapshot: intake::Scan = serde_json::from_value(json!({
        "slot": slot, "binding": binding, "scope": automatic_scope, "executorId": ID,
        "entries": [], "collectedAt": new_time,
    }))
    .unwrap();
    assert!(snapshot.valid_for(&db, &db.binding, &db.intake_scope, slot));
    assert!(!snapshot.reconciled(&db));
    config.preview_only = false;
    assert!(!super::scan_required(
        &db,
        &config,
        &db.intake_scope,
        slot,
        true,
        None
    ));
    assert!(super::scan_required(
        &db,
        &config,
        &db.intake_scope,
        slot,
        true,
        Some(slot)
    ));
    config.preview_only = true;
    assert!(!snapshot.valid_for(&db, &db.binding, &config.intake_scope().unwrap(), slot));
    let delivery = super::Delivery::default();
    delivery.configure(root.path().to_owned()).unwrap();
    assert!(
        delivery
            .collect_scan(&|| time("2026-11-30T23:00:00+08:00"), true, &|| {})
            .unwrap_err()
            .contains("夜间暂停")
    );
    assert!(!root.path().join(SCAN_FILE).exists());
}

#[test]
fn shows_manual_occupancy_alongside_preview_and_canonicalizes_task_links() {
    let root = tempfile::tempdir().unwrap();
    let delivery = super::Delivery::default();
    delivery.configure(root.path().to_owned()).unwrap();
    let config = Config::preview(ID.into(), "Fixture".into(), "example/fixture".into());
    write_json(&root.path().join(CONFIG_FILE), &config).unwrap();
    let state = TaskLedgerState::default();
    state.configure(root.path().join("ledger.log")).unwrap();
    let ledger = state.ledger().unwrap();
    ledger.initialize().unwrap();
    ledger.claim("manual", "project", &state.owner_id).unwrap();
    let scan = json!({ "slot": 100, "binding": config.identity().unwrap(), "scope": config.intake_scope().unwrap(),
        "executorId": ID, "entries": [task(None).source], "parentIds": { (ID): SECOND }, "previewIssues": { (ID): [issue(17, true)] } });
    write_json(&root.path().join(SCAN_FILE), &scan).unwrap();
    let before = ledger.snapshot().unwrap();
    let view = delivery.view(&state).unwrap();
    assert_eq!(view.workspace_scope, Some(config.identity().unwrap()));
    assert!(view.active.is_none());
    let occupancy = view.occupancy.unwrap();
    assert!(!occupancy.managed);
    assert_eq!(occupancy.task_id, "manual");
    assert_eq!(occupancy.project_id, "project");
    assert_eq!(occupancy.generation, before.generation);
    assert!(occupancy.owner.is_none());
    assert_eq!(view.entries.len(), 1);
    assert!(view.entries[0].observed_only);
    assert_eq!(view.entries[0].task.issue().unwrap().number, 17);
    assert_eq!(view.parent_ids.get(ID).map(String::as_str), Some(SECOND));
    assert_eq!(ledger.snapshot().unwrap(), before);
    let url =
        format!("https://www.teambition.com/project/{ID}/tasks/scrum/task/{SECOND}?source=desktop");
    assert_eq!(super::task_id_from_input(&url), Some(SECOND));
    assert!(super::task_id_from_input(&format!("https://example.test/task/{SECOND}")).is_none());
}

#[test]
fn a_changed_source_cannot_expose_the_previous_sources_tasks_or_inbox() {
    let (root, delivery) = discussion_fixture();
    let state = TaskLedgerState::default();
    state.configure(root.path().join("ledger.log")).unwrap();
    state.ledger().unwrap().initialize().unwrap();
    let original = fs::read(root.path().join(STATE_FILE)).unwrap();
    let mut other = config(root.path());
    other.source_executor = "Another fixture".into();
    write_json(&root.path().join(CONFIG_FILE), &other).unwrap();
    let view = delivery.view(&state).unwrap();
    assert!(view.config_error.is_some());
    assert!(view.workspace_scope.is_none());
    assert!(view.entries.is_empty());
    assert!(view.active.is_none());
    assert!(view.submissions.is_none());
    assert_eq!(original, fs::read(root.path().join(STATE_FILE)).unwrap());
}

#[test]
fn updated_source_invalidates_a_pending_plan_and_preserves_its_evidence() {
    let root = tempfile::tempdir().unwrap();
    let config = config(root.path());
    let mut task = task(Some(flow(&config, root.path(), BASE)));
    let mut revised = task.source.clone();
    revised.note = "Updated acceptance criteria".into();
    let flow = task.flow.as_mut().unwrap();
    flow.plan = Some(plan());
    flow.plan_base = Some(BASE.into());
    flow.stage = Stage::PlanApproval;
    let old_version = flow.plan_version(&task.source).unwrap();
    intake::refresh_source(&mut task, revised).unwrap();
    let flow = task.flow.unwrap();
    assert_eq!(flow.stage, Stage::Plan);
    assert!(flow.plan.is_none());
    assert_eq!(flow.prior_plans[0].version, old_version);
    assert_eq!(task.source.note, "Updated acceptance criteria");
}

fn config(dir: &Path) -> Config {
    let check = Check {
        program: std::env::current_exe().unwrap(),
        args: vec!["--version".into()],
    };
    Config {
        enabled: true,
        preview_only: false,
        source_project: ID.into(),
        source_executor: "Fixture".into(),
        github_repo: "example/fixture".into(),
        project_dir: dir.into(),
        data_dir: None,
        base_ref: "refs/heads/main".into(),
        writable_roots: vec!["src".into()],
        agents: Agents {
            planner: Agent::Claude,
            frontend: Agent::Codex,
            backend: Agent::Codex,
            reviewer: Agent::Dsh,
        },
        unit: check.clone(),
        integration: check,
        only_task_ids: vec![],
        timeout_seconds: 30,
    }
}

fn issue(number: u64, closed: bool) -> Issue {
    Issue {
        number,
        url: format!("https://github.com/example/fixture/issues/{number}"),
        closed,
        agentterm_owned: true,
    }
}

fn task(flow: Option<Workflow>) -> Task {
    Task {
        source: Source {
            id: ID.into(),
            title: "合成测试".into(),
            note: "合成要求".into(),
            url: format!("https://www.teambition.com/task/{ID}"),
        },
        eligible: true,
        known_issue_number: Some(17),
        registration: Registration::Linked {
            issue: issue(17, false),
        },
        registration_error: None,
        flow,
    }
}

fn plan() -> Plan {
    Plan {
        interface_contract: "UTF-8 text".into(),
        items: vec![
            Item {
                id: "api".into(),
                role: Role::Backend,
                instruction: "Backend".into(),
                paths: vec!["src/backend.txt".into()],
                acceptance: vec!["one".into()],
            },
            Item {
                id: "ui".into(),
                role: Role::Frontend,
                instruction: "Frontend".into(),
                paths: vec!["src/frontend.txt".into()],
                acceptance: vec!["two".into()],
            },
        ],
        acceptance: vec!["three".into()],
    }
}

fn flow(config: &Config, dir: &Path, base: &str) -> Workflow {
    Workflow::new(
        config,
        config.project_dir.display().to_string(),
        base.into(),
        dir.join("checkout"),
    )
    .unwrap()
}

fn request(head: &str, action: Action, revision: u64) -> Request {
    Request {
        id: ID.into(),
        revision,
        target: head.into(),
        action,
        detail: String::new(),
    }
}

fn approval(target: &str) -> Approval {
    Approval {
        target: target.into(),
        at: time("2026-11-30T08:00:00+08:00"),
        method: "test-fixture".into(),
    }
}

#[cfg(windows)]
fn collect_and_cycle(engine: &Engine<'_>, slot: i64) -> Result<(), String> {
    if engine.active_window() {
        let db = load_db(engine.path)?;
        let scope = engine.config.intake_scope()?;
        if db.needs_scan(slot) || db.intake_scope != scope {
            let snapshot = intake::collect(&db, &engine.api(&|| !engine.active_window()), slot)?;
            write_json(&engine.root.join(SCAN_FILE), &snapshot)?;
        }
    }
    engine.cycle(slot)
}

fn attempt(step: &str, number: usize, outcome: Outcome) -> Attempt {
    Attempt {
        step: step.into(),
        number,
        runner: "Fixture".into(),
        timestamp: Utc::now(),
        base: BASE.into(),
        process: None,
        outcome,
        summary: String::new(),
        exit_code: None,
        output_digest: None,
        commit: None,
        patch: None,
        acceptance: Vec::new(),
    }
}

#[test]
fn beijing_slots_cross_midnight_and_make_up_missed_appointments() {
    assert_eq!(scan_slot(time("2026-11-30T07:59:59+08:00")), None);
    let first = scan_slot(time("2026-11-30T08:00:00+08:00")).unwrap();
    assert_eq!(scan_slot(time("2026-11-30T08:59:59+08:00")), Some(first));
    assert_eq!(
        scan_slot(time("2026-11-30T11:48:00+08:00")),
        Some(first + 3)
    );
    assert_eq!(
        scan_slot(time("2026-11-30T22:59:59+08:00")),
        Some(first + 14)
    );
    assert_eq!(scan_slot(time("2026-11-30T23:00:00+08:00")), None);
    assert_eq!(scan_slot(time("2026-12-01T00:20:00+08:00")), None);
    assert_eq!(
        scan_slot(time("2026-12-01T08:00:00+08:00")),
        Some(first + 24)
    );
}

#[test]
fn issue_creation_intent_survives_restart_and_reuses_closed_issue() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.json");
    transact(&path, |db| {
        let mut entry = task(None);
        entry.registration = Registration::Pending;
        assert!(intake::reconcile_issue(&mut entry, &[]).is_some());
        assert!(matches!(entry.registration, Registration::Posting));
        db.tasks.insert(ID.into(), entry);
        Ok(())
    })
    .unwrap();
    let mut saved = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    assert!(intake::reconcile_issue(&mut saved, &[]).is_none());
    assert!(matches!(saved.registration, Registration::Ambiguous));
    assert!(intake::reconcile_issue(&mut saved, &[issue(17, true)]).is_none());
    assert!(saved.issue().unwrap().closed);
    assert!(intake::reconcile_issue(&mut saved, &[issue(17, true), issue(18, false)]).is_none());
    assert!(saved.issue().is_err());
}

#[test]
fn project_snapshot_is_part_of_the_approved_plan_and_the_actual_agent_input() {
    let root = tempfile::tempdir().unwrap();
    let config = config(root.path());
    let store = ProjectStore::default();
    let project = store.add(root.path().to_str().unwrap()).unwrap();
    let mut snapshot = crate::project_context::read_execution_context(
        root.path(),
        &store,
        &project.id,
        root.path(),
    )
    .unwrap();
    snapshot.execution_context = "按日对齐验收口径".into();
    let mut entry = task(Some(flow(&config, root.path(), BASE)));
    let flow = entry.flow.as_mut().unwrap();
    flow.plan = Some(plan());
    flow.plan_base = Some(BASE.into());
    let legacy_version = flow.plan_version(&entry.source).unwrap();
    let legacy: Workflow = serde_json::from_value(serde_json::to_value(&*flow).unwrap()).unwrap();
    assert_eq!(legacy.plan_version(&entry.source).unwrap(), legacy_version);
    flow.plan_approval = Some(approval(&legacy_version));
    assert!(flow.plan_is_approved(&entry.source));
    flow.project_context = Some(snapshot.clone());
    let frozen = flow.plan_version(&entry.source).unwrap();
    assert_ne!(legacy_version, frozen);
    flow.plan_approval = Some(approval(&frozen));
    assert!(flow.plan_is_approved(&entry.source));
    let input =
        super::agents::with_project_context("work item".into(), flow.project_context.as_ref())
            .unwrap();
    assert!(input.contains("按日对齐验收口径") && input.contains(&snapshot.version));
    flow.project_context.as_mut().unwrap().execution_context = "已变更".into();
    assert!(!flow.plan_is_approved(&entry.source));
    flow.project_context = Some(snapshot.clone());
    super::intake::restart_plan(flow, &entry.source);
    assert!(flow.project_context.is_none());
    assert_eq!(flow.prior_plans[0].version, frozen);
    assert_eq!(
        flow.prior_plans[0].project_context.as_ref(),
        Some(&snapshot)
    );
}

#[test]
fn plan_and_release_approvals_require_the_present_version_and_verified_test_sha() {
    let temp = tempfile::tempdir().unwrap();
    let config = config(temp.path());
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    let workflow = entry.flow.as_mut().unwrap();
    let projects = ProjectStore::default();
    let project = projects.add(temp.path().to_str().unwrap()).unwrap();
    workflow.project_id = project.id;
    workflow.project_context = Some(
        crate::project_context::read_execution_context(
            temp.path(),
            &projects,
            &workflow.project_id,
            temp.path(),
        )
        .unwrap(),
    );
    workflow.plan = Some(plan());
    workflow.plan_base = Some(BASE.into());
    workflow.stage = Stage::PlanApproval;
    let version = workflow.plan_version(&entry.source).unwrap();
    let revision = workflow.revision;
    let mut db = Db::default();
    db.tasks.insert(ID.into(), entry);
    assert!(validate_request(&db, &request(BASE, Action::ConfirmPlan, revision)).is_err());
    let confirm = request(&version, Action::ConfirmPlan, revision);
    apply_verified_action(&mut db, &confirm, approval(&version)).unwrap();
    assert!(validate_request(&db, &confirm).is_err());
    let entry = db.tasks.get_mut(ID).unwrap();
    let flow = entry.flow.as_mut().unwrap();
    assert_eq!(flow.stage, Stage::Build);
    assert_eq!(flow.item.as_deref(), Some("api"));
    flow.head = HEAD.into();
    flow.stage = Stage::ReleaseApproval;
    flow.reported = Some(HEAD.into());
    let release = request(HEAD, Action::ApproveRelease, flow.revision);
    assert!(validate_request(&db, &release).is_err());
    let flow = db.tasks.get_mut(ID).unwrap().flow.as_mut().unwrap();
    let evidence = CheckEvidence {
        commit: HEAD.into(),
        command: config.unit,
        exit_code: 0,
        output_digest: digest(b"ok"),
    };
    flow.unit = Some(evidence.clone());
    flow.integration = Some(evidence);
    flow.review = Some(HEAD.into());
    assert!(
        validate_request(
            &db,
            &request(BASE, Action::ApproveRelease, release.revision)
        )
        .is_err()
    );
    apply_verified_action(&mut db, &release, approval(HEAD)).unwrap();
    let finished = db.tasks.get_mut(ID).unwrap();
    assert_eq!(finished.flow.as_ref().unwrap().stage, Stage::Approved);
    let mut publish = request(
        HEAD,
        Action::RecordPublication,
        finished.flow.as_ref().unwrap().revision,
    );
    publish.detail = "fixture recorded".into();
    assert!(validate_request(&db, &publish).is_ok());
    let edited = db.tasks.get_mut(ID).unwrap();
    let previous = edited.source.clone();
    edited.source.note.push_str(" changed");
    intake::restart_plan(edited.flow.as_mut().unwrap(), &previous);
    assert_eq!(
        edited.flow.as_ref().unwrap().prior_plans[0].version,
        version
    );
    assert_eq!(
        edited.flow.as_ref().unwrap().prior_plans[0]
            .approval
            .as_ref()
            .unwrap()
            .target,
        version
    );
    assert!(validate_request(&db, &publish).is_err());
}

#[test]
fn legacy_plan_requires_return_and_only_the_new_plan_cycle_gets_three_attempts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("delivery.json");
    let config = config(temp.path());
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    let flow = entry.flow.as_mut().unwrap();
    flow.plan = Some(plan());
    flow.plan_base = Some(BASE.into());
    flow.stage = Stage::PlanApproval;
    flow.attempts = vec![
        attempt("build-api", 1, Outcome::Failed),
        attempt("plan", 1, Outcome::Failed),
        attempt("plan", 2, Outcome::Failed),
        attempt("plan", 3, Outcome::Passed),
    ];
    let version = flow.plan_version(&entry.source).unwrap();
    let revision = flow.revision;
    let mut db = load_db(&path).unwrap();
    db.tasks.insert(ID.into(), entry);
    let mut legacy = serde_json::to_value(&db).unwrap();
    legacy["tasks"][ID]["flow"]
        .as_object_mut()
        .unwrap()
        .remove("planCycleStart");
    write_json(&path, &legacy).unwrap();

    let decide = |action| {
        transact(&path, |db| {
            apply_verified_action(db, &request(&version, action, revision), approval(&version))
        })
    };
    assert_eq!(
        decide(Action::ConfirmPlan).unwrap_err(),
        super::REPLAN_WITH_PROJECT
    );
    let saved = load_db(&path)
        .unwrap()
        .tasks
        .remove(ID)
        .unwrap()
        .flow
        .unwrap();
    assert_eq!(saved.stage, Stage::PlanApproval);
    assert_eq!(saved.tries("plan"), TRIES);
    assert!(saved.plan_approval.is_none());
    decide(Action::RepublishPlan).unwrap();
    assert!(decide(Action::RepublishPlan).is_err());
    let mut entry = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    let replanned = entry.flow.as_ref().unwrap();
    assert_eq!(replanned.stage, Stage::Plan);
    assert_eq!(replanned.tries("plan"), 0);
    assert_eq!(replanned.tries("build-api"), 1);
    assert_eq!(replanned.prior_plans[0].version, version);

    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let engine = Engine {
        root: temp.path(),
        path: &path,
        config: &config,
        project: temp.path(),
        projects: &projects,
        state: &state,
        now: &Utc::now,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    for n in 1..=TRIES {
        let flow = entry.flow.as_mut().unwrap();
        flow.attempts
            .push(attempt("plan", TRIES + n, Outcome::Running));
        engine.fail(&mut entry, "fixture failed".into()).unwrap();
        entry = load_db(&path).unwrap().tasks.remove(ID).unwrap();
        let flow = entry.flow.as_ref().unwrap();
        assert_eq!(flow.tries("plan"), n);
        assert_eq!(flow.hold.is_some(), n == TRIES);
    }
    let mut revised = entry.source.clone();
    revised.note.push_str(" changed");
    intake::refresh_source(&mut entry, revised).unwrap();
    let flow = entry.flow.as_ref().unwrap();
    assert_eq!(flow.tries("plan"), TRIES);
    assert_eq!(flow.attempts.last().unwrap().number, 2 * TRIES);
    assert_eq!(flow.attempts.len(), 1 + 2 * TRIES);
}

#[test]
fn three_failures_are_persisted_and_a_second_task_holds_no_slot() {
    let temp = tempfile::tempdir().unwrap();
    let state = TaskLedgerState::default();
    state.configure(temp.path().join("ledger")).unwrap();
    let ledger = state.ledger().unwrap();
    ledger.initialize().unwrap();
    let config = config(temp.path());
    let path = temp.path().join("delivery.json");
    let projects = ProjectStore::default();
    let engine = Engine {
        root: temp.path(),
        path: &path,
        config: &config,
        project: temp.path(),
        projects: &projects,
        state: &state,
        now: &|| time("2026-11-30T08:00:00+08:00"),
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    let snap = ledger
        .claim(&entry.id(), "fixture", &state.owner_id)
        .unwrap();
    for n in 1..=TRIES {
        entry
            .flow
            .as_mut()
            .unwrap()
            .attempts
            .push(attempt("build-api", n, Outcome::Running));
        engine.fail(&mut entry, "fixture failed".into()).unwrap();
        assert!(matches!(
            ledger.claim(SECOND, "fixture", &state.owner_id),
            Err(LedgerError::Occupied)
        ));
        let saved = load_db(&path)
            .unwrap()
            .tasks
            .remove(ID)
            .unwrap()
            .flow
            .unwrap();
        assert_eq!(saved.tries("build-api"), n);
        assert_eq!(saved.hold.is_some(), n == TRIES);
    }
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::Reserved
    );
    assert_eq!(ledger.snapshot().unwrap().generation, snap.generation);
}

#[test]
fn planning_retries_a_contended_project_registry_without_holding_or_starting_a_run() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("work");
    let other = temp.path().join("other");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir(&other).unwrap();
    let registry = temp.path().join("agentterm-projects.json");
    let projects = ProjectStore::default();
    projects.configure(registry.clone()).unwrap();
    let project = projects.add(checkout.to_str().unwrap()).unwrap();
    projects.add(other.to_str().unwrap()).unwrap();
    let config = config(&checkout);
    let state = TaskLedgerState::default();
    let db_path = temp.path().join("delivery.json");
    let engine = Engine {
        root: temp.path(),
        path: &db_path,
        config: &config,
        project: &checkout,
        projects: &projects,
        state: &state,
        now: &|| time("2026-11-30T08:00:00+08:00"),
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    entry.flow.as_mut().unwrap().project_id = project.id.clone();
    let before = entry.flow.as_ref().unwrap().revision;
    {
        // A context save on any other project holds the same OS registry lock.
        let _other_writer =
            crate::journal::lock(&crate::journal::companion(&registry, ".lock"), false).unwrap();
        engine.run_step(&mut entry).unwrap();
        let flow = entry.flow.as_ref().unwrap();
        assert!(flow.hold.is_none());
        assert!(flow.attempts.is_empty());
        assert_eq!(flow.stage, Stage::Plan);
        assert_eq!(flow.revision, before);
        assert!(!db_path.exists());
    }
    let next = crate::project_context::read_execution_context(
        temp.path(),
        &projects,
        &project.id,
        &checkout,
    )
    .unwrap();
    assert_eq!(next.project_id, project.id);
    // A missing registration on a later cycle is a durable failure.
    projects.remove(&project.id).unwrap();
    engine.run_step(&mut entry).unwrap();
    let flow = entry.flow.as_ref().unwrap();
    assert!(flow.hold.as_deref().unwrap().contains("未登记"));
    assert!(flow.attempts.is_empty());
}

#[test]
fn missing_or_live_process_identity_holds_existing_attempt() {
    let temp = tempfile::tempdir().unwrap();
    let config = config(temp.path());
    let path = temp.path().join("delivery.json");
    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let engine = Engine {
        root: temp.path(),
        path: &path,
        config: &config,
        project: temp.path(),
        projects: &projects,
        state: &state,
        now: &Utc::now,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    let running = attempt("plan", 1, Outcome::Running);
    entry.flow.as_mut().unwrap().attempts.push(running);
    engine.recover_running(&mut entry).unwrap();
    assert!(super::verify_absence(&entry).is_err());
    let pid = std::process::id();
    entry.flow.as_mut().unwrap().attempts[0].process = Some(ProcessIdentity {
        pid,
        executable: std::env::current_exe().unwrap().display().to_string(),
        start_token: task_process::process_start_token(pid),
    });
    assert!(super::verify_absence(&entry).is_err());
    assert_eq!(
        load_db(&path).unwrap().tasks[ID]
            .flow
            .as_ref()
            .unwrap()
            .attempts[0]
            .outcome,
        Outcome::Uncertain
    );
}

#[test]
fn build_repair_invalidates_same_sha_checks_and_keeps_other_items() {
    let temp = tempfile::tempdir().unwrap();
    let mut flow = flow(&config(temp.path()), temp.path(), BASE);
    flow.plan = Some(plan());
    flow.done_items.extend(["api".into(), "ui".into()]);
    flow.review = Some(BASE.into());
    flow.release_approval = Some(approval(BASE));
    flow.attempts.push(attempt("build-api", 1, Outcome::Passed));
    flow.attempts
        .push(attempt("build-api", 2, Outcome::Interrupted));
    flow.repair("api", "contract did not match".into()).unwrap();
    assert!(flow.done_items.contains("ui"));
    assert!(!flow.done_items.contains("api"));
    assert_eq!(flow.item.as_deref(), Some("api"));
    assert_eq!(flow.tries("build-api"), 1);
    assert!(!flow.tested());
    assert!(flow.release_approval.is_none());
}

#[test]
fn changing_development_agent_keeps_the_approved_plan_and_existing_attempts() {
    let temp = tempfile::tempdir().unwrap();
    let mut config = config(temp.path());
    let mut entry = task(Some(flow(&config, temp.path(), BASE)));
    let flow = entry.flow.as_mut().unwrap();
    flow.plan = Some(plan());
    flow.plan_base = Some(BASE.into());
    let version = flow.plan_version(&entry.source).unwrap();
    flow.plan_approval = Some(approval(&version));
    flow.head = HEAD.into();
    flow.done_items.insert("api".into());
    flow.next_item().unwrap();
    flow.attempts.push(attempt("build-api", 1, Outcome::Passed));
    let path = temp.path().join("delivery.json");
    transact(&path, |db| {
        db.tasks.insert(ID.into(), entry.clone());
        Ok(())
    })
    .unwrap();
    config.agents.frontend = Agent::Dsh;
    let mut saved = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    let flow = saved.flow.as_mut().unwrap();
    assert_eq!(flow.contract, config.contract().unwrap());
    assert!(flow.plan_is_approved(&saved.source));
    assert_eq!(flow.head, HEAD);
    assert_eq!(flow.item.as_deref(), Some("ui"));
    assert_eq!(
        config.agent(flow.plan.as_ref().unwrap().item("ui").unwrap().role),
        Agent::Dsh
    );
    assert_eq!(flow.tries("build-api"), 1);
    assert_eq!(flow.tries("build-ui"), 0);
}

#[test]
fn agent_transports_require_real_terminal_and_structured_payload() {
    let payload = json!({"payload":"{\"key\":7}"});
    let claude =
        json!({"type":"result","subtype":"success","is_error":false,"structured_output":payload});
    assert_eq!(
        agents::payload::<Value>(Agent::Claude, claude.to_string().as_bytes()).unwrap()["key"],
        7
    );
    let mut bad = claude;
    bad["is_error"] = json!(true);
    assert!(agents::payload::<Value>(Agent::Claude, bad.to_string().as_bytes()).is_err());
    let line =
        json!({"type":"item.completed","item":{"type":"agent_message","text":payload.to_string()}});
    let short = line.to_string();
    assert!(agents::payload::<Value>(Agent::Codex, short.as_bytes()).is_err());
    let valid = format!("{line}\n{{\"type\":\"turn.completed\"}}\n");
    assert_eq!(
        agents::payload::<Value>(Agent::Codex, valid.as_bytes()).unwrap()["key"],
        7
    );
    let dsh = format!("```json\n{payload}\n```");
    assert_eq!(
        agents::payload::<Value>(Agent::Dsh, dsh.as_bytes()).unwrap()["key"],
        7
    );
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn installed_patch_and_ref_reconcile_after_lost_receipt_and_keep_original_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/backend.txt"), "old\n").unwrap();
    git(&root, &["add", "src/backend.txt"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "base",
        ],
    );
    let base = git(&root, &["rev-parse", "HEAD"]);
    let config = config(&root);
    let flow = flow(&config, temp.path(), &base);
    let task = task(None).id();
    workspace::prepare(&root, &task, &flow).unwrap();
    let edit = workspace::FileEdit {
        path: "src/backend.txt".into(),
        content: "new\n".into(),
    };
    let changes = workspace::validate_edits(
        &flow,
        std::slice::from_ref(&edit.path),
        std::slice::from_ref(&edit),
    )
    .unwrap();
    let receipt = temp.path().join("patch.json");
    workspace::save_patch(&receipt, &[edit], &changes).unwrap();
    let sha = workspace::apply_or_recover(
        &flow,
        &task,
        &receipt,
        &changes,
        "AgentTerm fixture build-api 1",
    )
    .unwrap();
    let recovered = workspace::apply_or_recover(
        &flow,
        &task,
        &receipt,
        &changes,
        "AgentTerm fixture build-api 1",
    )
    .unwrap();
    assert_eq!(sha, recovered);
    assert_eq!(base, git(&root, &["rev-parse", "HEAD"]));
    assert_eq!(
        fs::read_to_string(root.join("src/backend.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(
        fs::read_to_string(flow.worktree.join("src/backend.txt")).unwrap(),
        "new\n"
    );
    assert!(
        workspace::apply_or_recover(&flow, &task, &receipt, &changes, "other attempt").is_err()
    );
    let mut verified = flow;
    verified.head = sha;
    let check = workspace::check_dir(&verified, &temp.path().join("test-checkout")).unwrap();
    workspace::verify_test(&verified, &check).unwrap();
    assert_eq!(fs::read(check.join("src/backend.txt")).unwrap(), b"new\n");
}

#[test]
fn repository_aliases_and_sensitive_paths_are_rejected() {
    for bad in [
        "../src/file",
        ".git/config",
        "src/a:stream",
        "src/NUL.txt",
        "src/COM¹.txt",
        "src/key.pem",
        "src/.env",
        "src/a./b",
        "src\\other",
    ] {
        assert!(!safe_path(bad), "{bad}");
    }
    assert!(safe_path("src/接口 约定.md"));
}

#[cfg(windows)]
fn overnight_check() -> Check {
    Check {
        program: std::env::current_exe().unwrap(),
        args: vec![
            "--exact".into(),
            "delivery::tests::overnight_process_fixture".into(),
            "--ignored".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ],
    }
}

#[cfg(windows)]
#[test]
fn running_test_pauses_at_night_and_resumes_on_the_same_commit() {
    use std::cell::Cell;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("fixture.txt"), b"unchanged\n").unwrap();
    git(&root, &["add", "fixture.txt"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "base",
        ],
    );
    let sha = git(&root, &["rev-parse", "HEAD"]);
    let mut config = config(&root);
    config.unit = overnight_check();
    let path = temp.path().join("delivery.json");
    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let before_midnight = time("2026-11-30T22:59:59+08:00");
    let resumed = Cell::new(false);
    let working = temp
        .path()
        .join("agentterm-delivery-evidence")
        .join(format!("{PREFIX}{ID}"));
    let marker = working.join("unit-1.checkout/night-test-started.txt");
    let clock = || {
        if resumed.get() {
            time("2026-12-01T08:00:00+08:00")
        } else if marker.exists() {
            time("2026-11-30T23:00:00+08:00")
        } else {
            before_midnight
        }
    };
    let updates = Cell::new(0);
    let changed = || updates.set(updates.get() + 1);
    let engine = Engine {
        root: temp.path(),
        path: &path,
        config: &config,
        project: &root,
        projects: &projects,
        state: &state,
        now: &clock,
        stopping: &|| false,
        changed: &changed,
        after_test_receipt: &|| Ok(()),
    };
    let mut task = task(Some(flow(&config, temp.path(), &sha)));
    let id = task.id();
    let flow = task.flow.as_mut().unwrap();
    let project = root.canonicalize().unwrap();
    flow.project_id = project.display().to_string();
    workspace::prepare(&root, &id, flow).unwrap();
    flow.plan = Some(plan());
    flow.plan_base = Some(sha.clone());
    let version = flow.plan_version(&task.source).unwrap();
    flow.plan_approval = Some(approval(&version));
    flow.stage = Stage::Unit;
    engine.run_step(&mut task).unwrap();
    assert!(marker.exists());
    let first = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    let f = first.flow.as_ref().unwrap();
    assert_eq!(f.attempts[0].outcome, Outcome::Interrupted);
    let night_process = f.attempts[0]
        .process
        .as_ref()
        .expect("test process was started");
    assert_eq!(
        task_process::observe_process(night_process),
        task_process::ProcessObservation::Exited
    );
    assert_eq!(f.stage, Stage::Unit);
    assert_eq!(f.head, sha);
    assert_eq!(f.tries("unit"), 0);
    assert!(f.unit.is_none());
    assert!(!working.join("unit-1.test.json").exists());
    assert!(!engine.active_window());
    assert!(
        updates.get() >= 2,
        "start and final state updates are emitted"
    );
    resumed.set(true);
    task = first;
    let stopped_before_accept = Engine {
        after_test_receipt: &|| Err("fixture interrupted after test receipt".into()),
        ..engine
    };
    assert_eq!(
        stopped_before_accept.run_step(&mut task).unwrap_err(),
        "fixture interrupted after test receipt"
    );
    let mut after_restart = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    let interrupted = after_restart.flow.as_ref().unwrap();
    assert_eq!(interrupted.stage, Stage::Unit);
    assert_eq!(interrupted.attempts[1].outcome, Outcome::Running);
    assert!(interrupted.unit.is_none());
    let original_identity = interrupted.attempts[1].process.clone().unwrap();
    assert_eq!(
        task_process::observe_process(&original_identity),
        task_process::ProcessObservation::Exited
    );
    let engine = Engine {
        after_test_receipt: &|| Ok(()),
        ..stopped_before_accept
    };
    engine.recover_running(&mut after_restart).unwrap();
    let f = after_restart.flow.unwrap();
    assert_eq!(f.stage, Stage::Review);
    assert_eq!(f.attempts.len(), 2);
    assert_eq!(f.tries("unit"), 1);
    assert_eq!(f.attempts[1].process.as_ref(), Some(&original_identity));
    assert_eq!(f.unit.unwrap().commit, sha);
    println!("controlled Beijing 23:00: Windows child exited; 08:00: same commit verified");
}

#[cfg(windows)]
#[test]
fn windows_crash_recovery_distinguishes_saved_and_missing_test_receipts() {
    use std::time::{Duration, Instant};

    const PROBE: &str = "AGENTTERM_DELIVERY_CRASH_FIXTURE";
    const TEST: &str =
        "delivery::tests::windows_crash_recovery_distinguishes_saved_and_missing_test_receipts";
    let ledger_name = "main-task-ledger.log";
    let active_time = || time("2026-11-30T10:00:00+08:00");
    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let fixture_config = |project: &Path, mode: &str| {
        let mut config = config(project);
        config.unit = if mode == "receipt" {
            Check {
                program: super::external::executable("git").unwrap(),
                args: super::external::strings(&[
                    "grep",
                    "-q",
                    "^crash fixture$",
                    "--",
                    "fixture.txt",
                ]),
            }
        } else {
            overnight_check()
        };
        config.timeout_seconds = 180;
        config
    };

    if let Ok(mode) = std::env::var(PROBE) {
        assert!(matches!(mode.as_str(), "running" | "receipt"));
        let root = std::env::current_dir().unwrap();
        assert_eq!(
            fs::read_to_string(root.join("crash-fixture")).unwrap(),
            mode
        );
        let project = root.join("project");
        let head = git(&project, &["rev-parse", "HEAD"]);
        let config = fixture_config(&project, &mode);
        let mut entry = task(Some(flow(&config, &root, &head)));
        let id = entry.id();
        let workflow = entry.flow.as_mut().unwrap();
        workspace::prepare(&project, &id, workflow).unwrap();
        workflow.plan = Some(plan());
        workflow.plan_base = Some(head);
        let version = workflow.plan_version(&entry.source).unwrap();
        workflow.plan_approval = Some(approval(&version));
        workflow.stage = Stage::Unit;
        state.configure(root.join(ledger_name)).unwrap();
        let ledger = state.ledger().unwrap();
        ledger.initialize().unwrap();
        let saved = ledger
            .claim(&id, &workflow.project_id, &state.owner_id)
            .unwrap();
        workflow.generation = saved.generation;
        ledger
            .set_phase(
                &state.owner_id,
                &id,
                saved.generation,
                saved.revision,
                Phase::Verifying,
            )
            .unwrap();
        let engine = Engine {
            root: &root,
            path: &root.join("delivery.json"),
            config: &config,
            project: &project,
            projects: &projects,
            state: &state,
            now: &active_time,
            stopping: &|| false,
            changed: &|| {},
            after_test_receipt: &|| {
                assert_eq!(mode, "receipt");
                fs::write(root.join("test-receipt-saved"), b"ready").unwrap();
                std::thread::sleep(Duration::from_secs(45));
                Err("coordinator was not stopped after saving the test receipt".into())
            },
        };
        engine.run_step(&mut entry).unwrap();
        panic!("coordinator was not stopped while the test was running");
    }

    for mode in ["running", "receipt"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let project = root.join("project");
        fs::create_dir(&project).unwrap();
        git(&project, &["init", "-b", "main"]);
        fs::write(project.join("fixture.txt"), b"crash fixture\n").unwrap();
        git(&project, &["add", "fixture.txt"]);
        git(
            &project,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-m",
                "base",
            ],
        );
        let head = git(&project, &["rev-parse", "HEAD"]);
        fs::write(root.join("crash-fixture"), mode).unwrap();
        let evidence = root
            .join("agentterm-delivery-evidence")
            .join(format!("{PREFIX}{ID}"));
        let ready = if mode == "running" {
            evidence.join("unit-1.checkout/night-test-started.txt")
        } else {
            root.join("test-receipt-saved")
        };
        let mut coordinator = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--test-threads=1"])
            .env(PROBE, mode)
            .current_dir(root)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready.is_file()
            && Instant::now() < deadline
            && coordinator.try_wait().unwrap().is_none()
        {
            std::thread::sleep(Duration::from_millis(25));
        }
        let path = root.join("delivery.json");
        let before = ready.is_file().then(|| load_db(&path));
        let was_running = coordinator.try_wait().unwrap().is_none();
        if was_running {
            coordinator.kill().unwrap();
        }
        let exit = coordinator.wait().unwrap();
        assert!(
            was_running && !exit.success(),
            "the fixture coordinator did not crash: {mode}"
        );
        let before = before
            .expect("fixture did not reach the intended crash point")
            .unwrap();
        let original = before.tasks[ID].flow.as_ref().unwrap();
        let process = original.attempts[0].process.as_ref().unwrap();
        assert_eq!(original.attempts[0].outcome, Outcome::Running);
        assert!(original.unit.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while task_process::observe_process(process) == task_process::ProcessObservation::Alive
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            task_process::observe_process(process),
            task_process::ProcessObservation::Exited
        );

        let state = TaskLedgerState::default();
        state.configure(root.join(ledger_name)).unwrap();
        let ledger = state.ledger().unwrap();
        let prior = ledger.snapshot().unwrap();
        let accepted = load_db(&path).unwrap().tasks.remove(ID).unwrap();
        let active = prior.active.as_ref().unwrap();
        assert_eq!(
            active.owner_id.split('-').next().unwrap(),
            coordinator.id().to_string()
        );
        assert_eq!(active.task_id, accepted.id());
        assert!(matches!(
            ledger.claim(SECOND, &active.project_id, &state.owner_id),
            Err(LedgerError::Occupied)
        ));
        let resumed = ledger
            .resume_after_recovery(
                &state.owner_id,
                &active.task_id,
                prior.generation,
                prior.revision,
            )
            .unwrap();
        assert_eq!(resumed.generation, original.generation);
        assert_eq!(resumed.active.unwrap().task_id, accepted.id());
        assert_eq!(accepted.issue().unwrap().number, 17);
        let config = fixture_config(&project, mode);
        assert_eq!(original.contract, config.contract().unwrap());
        let engine = Engine {
            root,
            path: &path,
            config: &config,
            project: &project,
            projects: &projects,
            state: &state,
            now: &active_time,
            stopping: &|| false,
            changed: &|| {},
            after_test_receipt: &|| Ok(()),
        };
        let no_network = engine.api(&|| true);
        engine.progress(&no_network, false).unwrap();
        let recovered = load_db(&path).unwrap().tasks.remove(ID).unwrap();
        let workflow = recovered.flow.as_ref().unwrap();
        assert_eq!(workflow.head, head);
        assert_eq!(workflow.attempts.len(), 1);
        assert_eq!(workflow.attempts[0].process.as_ref(), Some(process));
        assert_eq!(workflow.attempts[0].number, 1);
        assert!(workflow.plan_is_approved(&recovered.source));
        assert!(!evidence.join("unit-2.checkout").exists());
        if mode == "receipt" {
            assert_eq!(
                workflow.stage,
                Stage::Review,
                "persisted test result = {:?}, attempt = {:?}",
                read_json::<Value>(&evidence.join("unit-1.test.json"), 1024).unwrap(),
                workflow.attempts[0]
            );
            assert_eq!(workflow.attempts[0].outcome, Outcome::Passed);
            let unit = workflow.unit.as_ref().unwrap();
            assert_eq!(unit.exit_code, 0);
            assert_eq!(unit.commit, head);
            assert_eq!(unit.command.program, config.unit.program);
            assert_eq!(unit.command.args, config.unit.args);
            println!(
                "receipt saved: old coordinator and worker exited, same attempt and SHA accepted"
            );
        } else {
            assert_eq!(workflow.stage, Stage::Unit);
            assert_eq!(workflow.attempts[0].outcome, Outcome::Uncertain);
            assert!(workflow.hold.is_some() && workflow.unit.is_none());
            assert!(!evidence.join("unit-1.test.json").exists());
            assert!(super::verify_absence(&recovered).is_ok());
            let held = fs::read(&path).unwrap();
            engine.progress(&no_network, false).unwrap();
            assert_eq!(fs::read(&path).unwrap(), held);
            println!("receipt missing: old coordinator and worker exited, original attempt held");
        }
    }
}

#[cfg(windows)]
#[test]
#[ignore = "controlled child process used by the overnight regression"]
fn overnight_process_fixture() {
    let here = std::env::current_dir().unwrap();
    if here.file_name().and_then(|part| part.to_str()) == Some("unit-1.checkout") {
        fs::write(here.join("night-test-started.txt"), b"started").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(150));
    }
}

#[cfg(windows)]
#[test]
#[ignore = "starts a synthetic Windows child during the last 100 seconds before natural Beijing 23:00"]
fn windows_live_natural_2300_interrupts_original_attempt() {
    let output = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let local_offset = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    let started = Utc::now();
    let beijing = started.with_timezone(&local_offset);
    let next_hour = (started.timestamp().div_euclid(3600) + 1) * 3600;
    let remaining = next_hour - started.timestamp();
    assert_eq!(chrono::Timelike::hour(&beijing), 22);
    assert!(
        (25..=100).contains(&remaining),
        "must use the real boundary"
    );

    let temp = tempfile::tempdir_in(&output).unwrap();
    let root = temp.path().join("repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("fixture.txt"), b"only a synthetic test\n").unwrap();
    git(&root, &["add", "fixture.txt"]);
    git(
        &root,
        &[
            "-c",
            "user.name=AgentTerm Test",
            "-c",
            "user.email=agentterm-test@example.invalid",
            "commit",
            "-m",
            "fixture",
        ],
    );
    let sha = git(&root, &["rev-parse", "HEAD"]);
    let root = root.canonicalize().unwrap();
    let mut config = config(&root);
    config.unit = overnight_check();
    config.timeout_seconds = 180;
    let mut entry = task(Some(flow(&config, temp.path(), &sha)));
    let id = entry.id();
    let delivery = entry.flow.as_mut().unwrap();
    workspace::prepare(&root, &id, delivery).unwrap();
    delivery.plan = Some(plan());
    delivery.plan_base = Some(sha.clone());
    let version = delivery.plan_version(&entry.source).unwrap();
    delivery.plan_approval = Some(approval(&version));
    delivery.stage = Stage::Unit;
    let path = temp.path().join("delivery.json");
    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let worker = Engine {
        root: temp.path(),
        path: &path,
        config: &config,
        project: &root,
        projects: &projects,
        state: &state,
        now: &Utc::now,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    worker.run_step(&mut entry).unwrap();
    let persisted = load_db(&path)
        .unwrap()
        .tasks
        .remove(ID)
        .unwrap()
        .flow
        .unwrap();
    let child = &persisted.attempts[0];
    let child_id = child.process.as_ref().expect("child actually started");
    let observed = Utc::now();
    assert!(observed.timestamp() >= next_hour && observed.timestamp() < next_hour + 15);
    assert!(child.timestamp.timestamp() < next_hour);
    let marker = temp
        .path()
        .join("agentterm-delivery-evidence")
        .join(&id)
        .join("unit-1.checkout/night-test-started.txt");
    assert!(
        marker.exists(),
        "the child executed its body before the boundary"
    );
    assert_eq!(
        task_process::observe_process(child_id),
        task_process::ProcessObservation::Exited
    );
    assert_eq!(child.outcome, Outcome::Interrupted);
    assert_eq!(persisted.head, sha);
    assert_eq!(persisted.stage, Stage::Unit);
    assert!(persisted.unit.is_none());
    assert_eq!(persisted.attempts.len(), 1);
    write_json(&output.join("natural-2300-stop.json"), &json!({
        "boundaryAtBeijing": DateTime::<Utc>::from_timestamp(next_hour, 0).unwrap().with_timezone(&local_offset).to_rfc3339(),
        "attemptStartedAtBeijing": child.timestamp.with_timezone(&local_offset).to_rfc3339(),
        "checkedAtBeijing": observed.with_timezone(&local_offset).to_rfc3339(),
        "childPid": child_id.pid, "processExited": true, "outcome": child.outcome,
        "stageUnchanged": true, "commitUnchanged": true, "testReceiptAbsent": true,
        "fixtureOnly": true,
    })).unwrap();
}

// Live opt-in probe uses only synthetic task text. It exercises the exact
// binary resolution, Windows Job Object, stdin and transport implementation.
#[cfg(windows)]
#[test]
#[ignore = "requires locally authorized Agent CLI accounts"]
fn windows_live_agent_contract() {
    let temp = tempfile::tempdir().unwrap();
    for agent in [Agent::Claude, Agent::Codex, Agent::Dsh] {
        let command = agents::command(agent, temp.path()).unwrap();
        let result = super::external::tracked(
            command,
            temp.path(),
            br#"Return the JSON envelope {"payload":"{\"probe\":\"AT-NATIVE-CLI\"}"}. Use no tools."#.to_vec(),
            std::time::Duration::from_secs(180),
            &|| false,
            |identity| identity.start_token.is_some(),
        ).unwrap_or_else(|error| panic!("{} process error: {error:?}", agent.label()));
        assert_eq!(
            result.exit_code,
            0,
            "{} exited unsuccessfully",
            agent.label()
        );
        let value: Value = agents::payload(agent, &result.output).unwrap();
        assert_eq!(value["probe"], "AT-NATIVE-CLI");
        println!("{} exit=0 envelope=validated", agent.label());
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires the operator's Claude Code account and the completed Windows fixture"]
fn windows_live_claude_plans_and_reviews_the_tested_commit() {
    let evidence = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let fixture = load_db(&evidence.join(STATE_FILE)).unwrap();
    let prior_record = read_json::<Value>(&evidence.join("integration-evidence.json"), 64 * 1024)
        .unwrap()
        .unwrap();
    let tested = prior_record["sha"].as_str().unwrap();
    let prior_task = fixture
        .tasks
        .into_values()
        .find(|task| {
            task.flow.as_ref().is_some_and(|flow| {
                flow.stage == Stage::Released && flow.head == tested && flow.tested()
            })
        })
        .expect("the Windows success fixture must have the recorded tested SHA");
    let approved = prior_task.flow.as_ref().unwrap();
    assert_eq!(approved.unit.as_ref().unwrap().exit_code, 0);
    workspace::verify(approved, &prior_task.id(), true).unwrap();

    let temp = tempfile::tempdir_in(&evidence).unwrap();
    let mut config = config(std::path::Path::new(&approved.project_id));
    config.writable_roots = vec!["agentterm-fixture".into()];
    let run = |prompt: String| {
        let result = super::external::tracked(
            agents::command(Agent::Claude, temp.path()).unwrap(),
            temp.path(),
            prompt.into_bytes(),
            std::time::Duration::from_secs(180),
            &|| false,
            |identity| identity.start_token.is_some(),
        )
        .expect("Claude Code process must return");
        if result.exit_code != 0 {
            let envelope = serde_json::from_slice::<Value>(&result.output).ok();
            let login = envelope
                .as_ref()
                .and_then(|v| v["result"].as_str())
                .is_some_and(|s| s.to_ascii_lowercase().contains("login"));
            write_json(
                &evidence.join("claude-role-probe.json"),
                &json!({
                    "checkedAt": Utc::now(), "exit": result.exit_code, "loginHint": login,
                    "plannerVerified": false, "reviewerVerified": false,
                }),
            )
            .unwrap();
            panic!(
                "Claude Code returned exit {} (login hint: {login})",
                result.exit_code
            );
        }
        result.output
    };

    let mut plan_input = prior_task.source.clone();
    plan_input.title = "复核前的合成前后端接口约定".into();
    plan_input.note = "这是无外部数据的合成验收。请安排 backend 和 frontend 两项，分别使用 agentterm-fixture/backend.txt 与 agentterm-fixture/frontend.txt；两份文本为 UTF-8，末尾 LF。请规定稳定的交接字段和清单。".into();
    let planned: Plan = agents::payload(
        Agent::Claude,
        &run(agents::plan_prompt(&config, approved, &plan_input).unwrap()),
    )
    .unwrap();
    planned.validate(&config).unwrap();
    assert!(planned.items.iter().any(|item| item.role == Role::Backend));
    assert!(planned.items.iter().any(|item| item.role == Role::Frontend));

    let review: agents::ReviewReport = agents::payload(
        Agent::Claude,
        &run(agents::review_prompt(approved, &prior_task.source).unwrap()),
    )
    .unwrap();
    review
        .check(approved.plan.as_ref().unwrap(), tested)
        .unwrap();
    assert_eq!(
        review.status, "pass",
        "Claude Code must accept the verified fixture"
    );
    assert!(review.repair_item.is_none());
    write_json(
        &evidence.join("claude-role-probe.json"),
        &json!({
            "checkedAt": Utc::now(), "exit": 0, "plannerVerified": true, "reviewerVerified": true,
            "planDigest": json_digest(&planned).unwrap(), "reviewedCommit": review.commit,
            "criteriaReviewed": review.acceptance.len(), "unitExit": 0,
        }),
    )
    .unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "requires locally authorized Claude Code, Codex and DSH CLIs and the Windows fixture checks"]
fn windows_live_claude_hands_off_to_developers_and_reviews() {
    let evidence = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let fixtures: Config = read_json(&evidence.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    let temp = tempfile::tempdir_in(&evidence).unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("README.md"), b"standalone test fixture\n").unwrap();
    git(&root, &["add", "README.md"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "base",
        ],
    );
    let base = git(&root, &["rev-parse", "HEAD"]);
    let mut config = config(&root);
    config.writable_roots = vec!["agentterm-fixture".into()];
    config.agents.reviewer = Agent::Claude;
    config.timeout_seconds = 180;
    config.unit = Check {
        program: fixtures.unit.program,
        args: vec![evidence.join("unit.py").to_str().unwrap().into()],
    };
    config.integration = Check {
        program: fixtures.integration.program,
        args: vec![evidence.join("integration.py").to_str().unwrap().into()],
    };
    config.validate().unwrap();
    let mut task = task(Some(flow(&config, temp.path(), &base)));
    task.source.title = "Windows 双角色交付合成验收".into();
    task.source.note = "按顺序安排恰好两个工作项。后端只创建 agentterm-fixture/backend.txt，内容为 AGENTTERM_BACKEND 加一个 LF。前端只创建 agentterm-fixture/frontend.txt，内容为 AGENTTERM_FRONTEND 加一个 LF。两文件是 UTF-8。约定固定字节和顺序，顶层验收只核对这两个文件的实际内容和自动化测试结果。".into();
    let id = task.id();
    let flow = task.flow.as_ref().unwrap();
    workspace::prepare(&root, &id, flow).unwrap();
    let path = temp.path().join("delivery.json");
    let projects = ProjectStore::default();
    let state = TaskLedgerState::default();
    let clock = || time("2026-11-30T09:20:00+08:00");
    task.flow.as_mut().unwrap().project_id = projects.add(root.to_str().unwrap()).unwrap().id;
    let run = |config: &Config, task: &mut Task| {
        let engine = Engine {
            root: temp.path(),
            path: &path,
            config,
            project: &root,
            projects: &projects,
            state: &state,
            now: &clock,
            stopping: &|| false,
            changed: &|| {},
            after_test_receipt: &|| Ok(()),
        };
        let original = task.flow.as_ref().unwrap();
        let stage = original.stage;
        let item = original.item.clone();
        for _ in 0..TRIES {
            engine.run_step(task).unwrap();
            let flow = task.flow.as_ref().unwrap();
            assert!(flow.hold.is_none(), "held: {:?}", flow.hold);
            if flow.stage != stage || flow.item != item {
                return;
            }
        }
        let flow = task.flow.as_ref().unwrap();
        panic!(
            "could not finish stage {stage:?}: {:?}",
            flow.attempts.last().map(|attempt| &attempt.summary)
        );
    };
    run(&config, &mut task);
    let planned = task.flow.as_ref().unwrap();
    assert_eq!(planned.stage, Stage::PlanApproval);
    assert_eq!(planned.head, base);
    let work = planned.plan.as_ref().unwrap();
    assert_eq!(work.items.len(), 2);
    let backend = &work.items[0];
    assert_eq!(backend.role, Role::Backend);
    assert_eq!(backend.paths, ["agentterm-fixture/backend.txt"]);
    let frontend = &work.items[1];
    assert_eq!(frontend.role, Role::Frontend);
    assert_eq!(frontend.paths, ["agentterm-fixture/frontend.txt"]);
    let backend_step = format!("build-{}", backend.id);
    let frontend_id = frontend.id.clone();
    let approved = planned.plan_version(&task.source).unwrap();
    let confirm = request(&approved, Action::ConfirmPlan, planned.revision);
    transact(&path, |db| {
        apply_verified_action(db, &confirm, approval(&approved))
    })
    .unwrap();
    task = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    run(&config, &mut task);
    let mut task = load_db(&path).unwrap().tasks.remove(ID).unwrap();
    let saved = task.flow.as_ref().unwrap();
    let head_after_backend = saved.head.clone();
    let backend_tries = saved.tries(&backend_step);
    assert_ne!(head_after_backend, base);
    assert_eq!(saved.item.as_deref(), Some(frontend_id.as_str()));
    config.agents.frontend = Agent::Dsh;
    assert_eq!(config.contract().unwrap(), saved.contract);
    run(&config, &mut task);
    let built = task.flow.as_ref().unwrap();
    assert_eq!(built.stage, Stage::Unit);
    assert_eq!(
        fs::read(built.worktree.join("agentterm-fixture/backend.txt")).unwrap(),
        b"AGENTTERM_BACKEND\n"
    );
    assert_eq!(
        fs::read(built.worktree.join("agentterm-fixture/frontend.txt")).unwrap(),
        b"AGENTTERM_FRONTEND\n"
    );
    assert_eq!(
        git(&built.worktree, &["rev-parse", "HEAD^"]),
        head_after_backend
    );
    let tested = built.head.clone();
    for expected in [Stage::Review, Stage::Integration, Stage::Report] {
        run(&config, &mut task);
        let current = task.flow.as_ref().unwrap();
        assert_eq!(current.stage, expected);
        assert_eq!(current.head, tested);
    }
    let finished = task.flow.as_ref().unwrap();
    assert!(finished.tested() && finished.plan_is_approved(&task.source));
    assert!(finished.release_approval.is_none());
    assert_eq!(finished.tries(&backend_step), backend_tries);
    let passed = finished
        .attempts
        .iter()
        .filter(|attempt| attempt.outcome == Outcome::Passed)
        .collect::<Vec<_>>();
    assert_eq!(
        passed
            .iter()
            .map(|attempt| attempt.runner.as_str())
            .collect::<Vec<_>>(),
        [
            "Claude Code",
            "Codex",
            "DSH",
            "本地测试",
            "Claude Code",
            "本地测试"
        ]
    );
    assert_eq!(passed[2].base, head_after_backend);
    workspace::verify(finished, &task.id(), true).unwrap();
    write_json(&evidence.join("claude-development-handoff.json"), &json!({
        "checkedAt": Utc::now(), "planVersion": approved, "approvalMethod": "test-fixture",
        "backendCommit": head_after_backend, "testedCommit": tested, "validatedFiles": 2,
        "unit": finished.unit, "reviewedCommit": finished.review, "integration": finished.integration,
        "stage": finished.stage,
        "runners": passed.iter().map(|attempt| &attempt.runner).collect::<Vec<_>>(),
    })).unwrap();
    println!("Claude Code → Codex → DSH → unit → Claude Code → integration: same verified commit");
}

#[cfg(windows)]
#[test]
#[ignore = "replays intake using two existing live Teambition and GitHub fixtures"]
fn windows_live_teambition_intake_and_recovery() {
    use std::cell::Cell;
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let mut config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    assert_eq!(config.github_repo, "gtk96/dw-modeling-template");
    assert_eq!(config.base_ref, "refs/heads/main");
    assert_eq!(config.only_task_ids.len(), 2);
    let mut seed = load_db(&root.join(STATE_FILE)).unwrap();
    assert_eq!(seed.binding, config.identity().unwrap());
    assert_eq!(seed.tasks.len(), 2);
    let (a, b) = (&config.only_task_ids[0], &config.only_task_ids[1]);
    for (id, number, title) in [(a, 97, "【联测 A】"), (b, 96, "【联测 B】")] {
        let task = seed.tasks.get_mut(id).unwrap();
        assert!(task.source.title.starts_with(title));
        assert_eq!(task.issue().unwrap().number, number);
        task.flow = None;
        task.registration = Registration::Posting;
    }
    // Replay a lost POST receipt against the real Issue that already exists.
    seed.tasks.get_mut(a).unwrap().known_issue_number = None;
    seed.scanned_slot = None;

    let isolated = tempfile::tempdir_in(&root).unwrap();
    let checkout = isolated.path().join("repo");
    git(
        isolated.path(),
        &[
            "clone",
            "--quiet",
            "--single-branch",
            "--branch",
            "main",
            "--no-hardlinks",
            "--",
            config.project_dir.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
    );
    let origin = format!("https://github.com/{}.git", config.github_repo);
    git(&checkout, &["remote", "set-url", "origin", &origin]);
    config.project_dir = checkout;
    let data_dir = isolated.path().join("data");
    fs::create_dir(&data_dir).unwrap();
    config.data_dir = Some(data_dir);
    config.validate().unwrap();
    let project = workspace::project(&config).unwrap();
    let path = isolated.path().join(STATE_FILE);
    write_json(&path, &seed).unwrap();
    let ledger_path = isolated.path().join("agentterm-main-task-ledger.log");
    let projects = ProjectStore::default();
    projects.add(project.to_str().unwrap()).unwrap();
    let state = TaskLedgerState::default();
    state.configure(ledger_path).unwrap();
    let now = Cell::new(time("2026-11-30T07:59:58+08:00"));
    let clock = || now.get();
    let coordinator = Engine {
        root: isolated.path(),
        path: &path,
        config: &config,
        project: &project,
        projects: &projects,
        state: &state,
        now: &clock,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let day = time("2026-11-30T08:00:00+08:00");
    let slot = scan_slot(day).unwrap();
    let before_night = path.exists().then(|| fs::read(&path).unwrap());
    collect_and_cycle(&coordinator, slot).unwrap();
    assert_eq!(
        path.exists().then(|| fs::read(&path).unwrap()),
        before_night
    );
    now.set(day);
    collect_and_cycle(&coordinator, slot).unwrap();
    let db = load_db(&path).unwrap();
    assert_eq!(db.tasks.len(), 2);
    let issue_a = db.tasks[a].issue().unwrap().number;
    let issue_b = db.tasks[b].issue().unwrap();
    assert_eq!(issue_a, 97);
    assert_eq!(issue_b.number, 96);
    assert!(!db.tasks[a].issue().unwrap().closed);
    assert!(issue_b.closed);
    println!(
        "live Teambition fixtures=2; linked open issue={issue_a}; reused closed issue={}",
        issue_b.number
    );
    let state_before = state.ledger().unwrap().snapshot().unwrap();
    assert_eq!(
        state_before.active.as_ref().unwrap().task_id,
        db.tasks[a].id()
    );
    assert!(db.tasks[b].flow.is_none());
    let prior_issue_number = db.tasks[b].issue().unwrap().number;
    // Re-scan on the next slot to exercise full matched-issue reconciliation.
    now.set(day + chrono::Duration::hours(1));
    collect_and_cycle(&coordinator, slot + 1).unwrap();
    let planned = load_db(&path).unwrap();
    assert_eq!(planned.tasks[a].issue().unwrap().number, issue_a);
    assert_eq!(planned.tasks[b].issue().unwrap().number, prior_issue_number);
    let flow = planned.tasks[a].flow.as_ref().unwrap();
    assert_eq!(flow.generation, state_before.generation);
    assert_eq!(
        flow.stage,
        Stage::PlanApproval,
        "attempts: {:?}",
        flow.attempts
            .iter()
            .map(|a| a.summary.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(flow.tries("plan"), 1);
    assert!(planned.tasks[b].flow.is_none());
    println!("after rescan: same issue and reservation; stage=planApproval; plan attempts=1");
    write_json(&root.join("live-intake-replay.json"), &json!({
        "fixtureA": a, "fixtureB": b, "issueA": issue_a, "issueB": issue_b.number,
        "generation": flow.generation, "stage": flow.stage, "planVersion": flow.plan_version(&planned.tasks[a].source).unwrap(),
        "claudeUsed": config.agents.planner == Agent::Claude, "actualClock": Utc::now().to_rfc3339(), "clockMode": "injected-test",
        "isolatedRepository": true, "lostIssueReceiptReconciled": true, "secondTaskRemainedQueued": true,
    })).unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "reads the real GitHub comment of completed synthetic fixture A"]
fn windows_live_recovers_posted_report_without_reposting() {
    let evidence = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let config: Config = read_json(&evidence.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    assert_eq!(config.github_repo, "gtk96/dw-modeling-template");
    assert_eq!(config.only_task_ids.len(), 2);
    let project = workspace::project(&config).unwrap();
    let mut seed = load_db(&evidence.join(STATE_FILE)).unwrap();
    assert_eq!(seed.binding, config.identity().unwrap());
    let fixture_id = &config.only_task_ids[0];
    let entry = seed.tasks.get_mut(fixture_id).unwrap();
    assert!(entry.source.title.starts_with("【联测 A】"));
    let issue = entry.issue().unwrap();
    assert_eq!(issue.number, 97);
    let id = entry.id();
    let delivery = entry.flow.as_mut().unwrap();
    assert_eq!(delivery.stage, Stage::Released);
    assert!(delivery.tested());
    let commit = delivery.head.clone();
    let marker = format!("<!-- agentterm-delivery:{fixture_id}:{commit} -->");
    let report = delivery.report.as_ref().unwrap();
    assert!(report.posting && report.marker == marker);
    assert_eq!(delivery.reported.as_deref(), Some(commit.as_str()));

    let isolated = tempfile::tempdir_in(&evidence).unwrap();
    let path = isolated.path().join(STATE_FILE);
    let state = TaskLedgerState::default();
    state.configure(isolated.path().join("ledger")).unwrap();
    let ledger = state.ledger().unwrap();
    ledger.initialize().unwrap();
    let reservation = ledger
        .claim(&id, &delivery.project_id, &state.owner_id)
        .unwrap();
    delivery.generation = reservation.generation;
    delivery.stage = Stage::Report;
    delivery.reported = None;
    delivery.release_approval = None;
    delivery.disposition = None;
    let attempt_count = delivery.attempts.len();
    write_json(&path, &seed).unwrap();

    let projects = ProjectStore::default();
    let worker = Engine {
        root: isolated.path(),
        path: &path,
        config: &config,
        project: &project,
        projects: &projects,
        state: &state,
        now: &|| time("2026-11-30T11:00:00+08:00"),
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let api = worker.api(&|| false);
    worker.progress(&api, false).unwrap();
    let restored = load_db(&path).unwrap();
    let entry = &restored.tasks[fixture_id];
    assert_eq!(entry.issue().unwrap().number, 97);
    let delivery = entry.flow.as_ref().unwrap();
    assert_eq!(delivery.reported.as_deref(), Some(commit.as_str()));
    assert_eq!(delivery.stage, Stage::ReleaseApproval);
    assert!(delivery.release_approval.is_none() && delivery.tested());
    assert_eq!(delivery.attempts.len(), attempt_count);
    assert_eq!(delivery.generation, reservation.generation);
    let saved = fs::read(&path).unwrap();
    worker.progress(&api, false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), saved);
    write_json(
        &evidence.join("github-report-replay.json"),
        &json!({
            "checkedAt": Utc::now(), "issue": 97, "commit": commit,
            "stage": delivery.stage, "attemptsUnchanged": true,
            "stillRequiresReleaseApproval": true, "repeatedTickUnchanged": true,
        }),
    )
    .unwrap();
    println!("existing GitHub comment restored the original SHA to release approval");
}

#[cfg(windows)]
#[test]
#[ignore = "requires the completed live intake probe and native approval of fixture A"]
fn windows_live_development_and_integration() {
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    config.validate().unwrap();
    assert_eq!(config.only_task_ids.len(), 2);
    let project = workspace::project(&config).unwrap();
    let path = root.join(STATE_FILE);
    let projects = ProjectStore::default();
    projects.add(project.to_str().unwrap()).unwrap();
    let state = TaskLedgerState::default();
    state
        .configure(root.join("agentterm-main-task-ledger.log"))
        .unwrap();
    let clock = || time("2026-11-30T09:15:00+08:00");
    let engine = Engine {
        root: &root,
        path: &path,
        config: &config,
        project: &project,
        projects: &projects,
        state: &state,
        now: &clock,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let a = &config.only_task_ids[0];
    let b = &config.only_task_ids[1];
    let before = load_db(&path).unwrap();
    let flow = before.tasks[a].flow.as_ref().unwrap();
    assert!(flow.plan_is_approved(&before.tasks[a].source));
    assert_eq!(
        flow.plan_approval.as_ref().unwrap().method,
        "nativeWindowsDialog"
    );
    let original_generation = flow.generation;
    let issue = before.tasks[a].issue().unwrap().number;
    if flow.stage == Stage::Unit && flow.hold.is_some() {
        assert!(
            flow.attempts
                .iter()
                .filter(|attempt| attempt.step == "unit")
                .all(|attempt| {
                    matches!(attempt.outcome, Outcome::Failed | Outcome::Interrupted)
                        && attempt.process.is_none()
                        && attempt.exit_code.is_none()
                        && attempt.summary == "Git worktree 返回退出码 128"
                })
        );
        workspace::verify(flow, &before.tasks[a].id(), true).unwrap();
        // Preserve the older build's preflight failure history. Those checks
        // never started Python and cannot count as three failed test processes.
        fs::copy(&path, root.join("preflight-win32-path-failure.json")).unwrap();
        transact(&path, |db| {
            let flow = db.tasks.get_mut(a).unwrap().flow.as_mut().unwrap();
            for attempt in flow
                .attempts
                .iter_mut()
                .filter(|attempt| attempt.step == "unit")
            {
                attempt.outcome = Outcome::Interrupted;
            }
            flow.hold = None;
            flow.revision += 1;
            Ok(())
        })
        .unwrap();
        println!(
            "recorded fixture carry-over: restored unchanged SHA; three old preflight failures retained as unstarted"
        );
    }
    let retries = 14;
    for _ in 0..retries {
        let db = load_db(&path).unwrap();
        let flow = db.tasks[a].flow.as_ref().unwrap();
        assert!(db.tasks[b].flow.is_none(), "second task must remain queued");
        assert_eq!(flow.generation, original_generation);
        assert_eq!(db.tasks[a].issue().unwrap().number, issue);
        assert!(flow.hold.is_none(), "held: {:?}", flow.hold);
        if flow.stage == Stage::ReleaseApproval {
            assert!(flow.tested());
            assert!(flow.release_approval.is_none());
            assert_eq!(flow.reported.as_deref(), Some(flow.head.as_str()));
            workspace::verify(flow, &db.tasks[a].id(), true).unwrap();
            let final_stage = json!({ "issue": issue, "generation": flow.generation, "sha": flow.head, "stage": flow.stage,
                "unit": flow.unit, "integration": flow.integration, "review": flow.review, "attempts": flow.attempts.iter().map(|attempt| json!({
                    "step": attempt.step, "outcome": attempt.outcome, "runner": attempt.runner, "exitCode": attempt.exit_code, "commit": attempt.commit,
                })).collect::<Vec<_>>(), "at": Utc::now().to_rfc3339() });
            fs::write(
                root.join("integration-evidence.json"),
                serde_json::to_vec_pretty(&final_stage).unwrap(),
            )
            .unwrap();
            println!(
                "same issue #{issue}, original generation {original_generation}, release approval gate reached, tested SHA {}",
                flow.head
            );
            return;
        }
        println!(
            "advancing stage {:?}, attempts={}",
            flow.stage,
            flow.attempts.len()
        );
        collect_and_cycle(&engine, scan_slot(clock()).unwrap()).unwrap();
    }
    panic!("pipeline did not reach the release gate");
}

#[cfg(windows)]
#[test]
#[ignore = "requires both live fixtures and native approval of fixture B before testing failures"]
fn windows_live_three_attempt_hold() {
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap();
    let config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    assert_eq!(config.only_task_ids.len(), 2);
    let project = workspace::project(&config).unwrap();
    let path = root.join(STATE_FILE);
    let projects = ProjectStore::default();
    projects.add(project.to_str().unwrap()).unwrap();
    let state = TaskLedgerState::default();
    state
        .configure(root.join("agentterm-main-task-ledger.log"))
        .unwrap();
    let clock = || time("2026-11-30T09:30:00+08:00");
    let engine = Engine {
        root: &root,
        path: &path,
        config: &config,
        project: &project,
        projects: &projects,
        state: &state,
        now: &clock,
        stopping: &|| false,
        changed: &|| {},
        after_test_receipt: &|| Ok(()),
    };
    let a = &config.only_task_ids[0];
    let b = &config.only_task_ids[1];
    let starting_stage = load_db(&path).unwrap().tasks[b]
        .flow
        .as_ref()
        .map(|flow| flow.stage);
    let expect_plan = starting_stage.is_none() || starting_stage == Some(Stage::Plan);
    for _ in 0..15 {
        let db = load_db(&path).unwrap();
        let a_flow = db.tasks[a].flow.as_ref().unwrap();
        assert_eq!(a_flow.stage, Stage::Released);
        if let Some(b_flow) = &db.tasks[b].flow {
            assert!(b_flow.generation > a_flow.generation);
            if b_flow.stage == Stage::PlanApproval {
                assert!(expect_plan, "fixture B needs the native plan confirmation");
                println!("second queued task reached its own plan gate, issue stays closed");
                assert!(db.tasks[b].issue().unwrap().closed);
                return;
            }
            if let Some(reason) = &b_flow.hold {
                let step = &b_flow.attempts.last().unwrap().step;
                let count = b_flow.tries(step);
                assert!(!expect_plan);
                assert_eq!(count, TRIES, "hold: {reason}");
                assert!((1..=TRIES).contains(&b_flow.tries("unit")));
                assert!(
                    b_flow
                        .attempts
                        .iter()
                        .any(|attempt| attempt.step == "unit" && attempt.exit_code == Some(23))
                );
                assert!(b_flow.release_approval.is_none());
                assert_eq!(
                    state
                        .ledger()
                        .unwrap()
                        .snapshot()
                        .unwrap()
                        .active
                        .unwrap()
                        .task_id,
                    db.tasks[b].id()
                );
                let evidence = json!({"stage":b_flow.stage,"heldStep":step,"heldStepAttempts":count,"hold":reason,"issue":db.tasks[b].issue().unwrap().number,
                    "exitCodes":b_flow.attempts.iter().filter(|attempt| attempt.step == "unit").map(|attempt| attempt.exit_code).collect::<Vec<_>>()});
                let expected_generation = b_flow.generation;
                collect_and_cycle(&engine, scan_slot(clock()).unwrap()).unwrap();
                let after = load_db(&path).unwrap();
                let retained = after.tasks[b].flow.as_ref().unwrap();
                assert_eq!(retained.tries(step), TRIES);
                assert_eq!(retained.generation, expected_generation);
                fs::write(
                    root.join("three-attempt-evidence.json"),
                    serde_json::to_vec_pretty(&evidence).unwrap(),
                )
                .unwrap();
                println!("second task held at {step} after exactly three attempts");
                return;
            }
        }
        collect_and_cycle(&engine, scan_slot(clock()).unwrap()).unwrap();
    }
    panic!("second task did not reach its next gate");
}

#[cfg(windows)]
#[test]
#[ignore = "uses the live synthetic Teambition fixtures and temporary proxy failure"]
fn windows_live_same_slot_network_catch_up() {
    const CHILD: &str = "AGENTTERM_ACCEPTANCE_NETWORK_BLOCKED";
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    assert_eq!(config.only_task_ids.len(), 2);
    let project = workspace::project(&config).unwrap();
    let path = root.join(STATE_FILE);
    let current = load_db(&path).unwrap();
    let previous = current.scanned_slot.unwrap();
    let day = time("2026-11-30T10:00:00+08:00");
    let slot = scan_slot(day).unwrap();
    let run_scan = || {
        let api = super::external::Sources {
            config: &config,
            cwd: &project,
            cancelled: &|| false,
        };
        intake::scan(&path, &api, slot)
    };
    if std::env::var_os(CHILD).is_some() {
        assert!(
            run_scan().is_err(),
            "test requires the scan to observe a failed transport"
        );
        assert_eq!(load_db(&path).unwrap().scanned_slot, Some(previous));
        return;
    }
    assert_ne!(previous, slot);
    let ids = current
        .tasks
        .iter()
        .map(|(id, task)| (id.clone(), task.issue().unwrap().number))
        .collect::<std::collections::BTreeMap<_, _>>();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "delivery::tests::windows_live_same_slot_network_catch_up",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "")
        .status()
        .unwrap();
    assert!(child.success());
    assert_eq!(load_db(&path).unwrap().scanned_slot, Some(previous));
    run_scan().unwrap();
    let caught = load_db(&path).unwrap();
    assert_eq!(caught.scanned_slot, Some(slot));
    assert_eq!(caught.tasks.len(), ids.len());
    for (id, issue) in ids {
        assert_eq!(caught.tasks[&id].issue().unwrap().number, issue);
    }
    fs::write(root.join("network-catch-up-evidence.json"), serde_json::to_vec_pretty(&json!({"scope":"child environment only", "failureSlot":slot, "previousSlot":previous, "successfulSlot":caught.scanned_slot,"sameIssueCount":caught.tasks.len()})).unwrap()).unwrap();
    println!(
        "failed real transport retained the previous slot; same-slot recovery linked both original issues"
    );
}

#[cfg(windows)]
#[test]
#[ignore = "requires two live Teambition fixtures; collector performs read-only API calls"]
fn windows_live_intake_clock_runs_while_workbench_is_occupied() {
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    assert_eq!(config.only_task_ids.len(), 2);
    let state: Db = load_db(&root.join(STATE_FILE)).unwrap();
    assert_eq!(state.binding, config.identity().unwrap());
    let temp = tempfile::tempdir().unwrap();
    write_json(&temp.path().join(CONFIG_FILE), &config).unwrap();
    write_json(&temp.path().join(STATE_FILE), &state).unwrap();
    let delivery = super::Delivery::default();
    delivery.configure(temp.path().to_path_buf()).unwrap();
    let guard = delivery.gate.lock().unwrap();
    let slot = scan_slot(time("2026-11-30T11:00:00+08:00")).unwrap();
    assert!(delivery.collect_due_scan(&|| time("2026-11-30T11:00:00+08:00")));
    assert!(
        delivery
            .scan_error
            .lock()
            .ok()
            .and_then(|error| error.clone())
            .is_none()
    );
    let snapshot = intake::read_scan(&temp.path().join(SCAN_FILE))
        .unwrap()
        .unwrap();
    assert!(snapshot.valid_for(
        &state,
        &state.binding,
        &config.intake_scope().unwrap(),
        slot
    ));
    assert_eq!(
        load_db(&temp.path().join(STATE_FILE)).unwrap().scanned_slot,
        state.scanned_slot
    );
    assert!(!delivery.collect_due_scan(&|| time("2026-11-30T11:30:00+08:00")));
    assert!(!delivery.collect_due_scan(&|| time("2026-11-30T23:00:00+08:00")));
    drop(guard);
    write_json(&root.join("intake-while-busy-evidence.json"), &json!({
        "workbenchOccupied": true, "readOnlyTeambition": true, "collectedSlot": slot,
        "reconciledSlotUnchanged": state.scanned_slot, "duplicateWithinSlot": false, "scannedAtNight": false,
    })).unwrap();
    println!("Teambition scanned once while delivery lock was held; reconciliation did not run");
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows operator's real Teambition connection; reads source and Issue metadata only"]
fn windows_live_preview_entire_intake_scope_without_side_effects() {
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let mut config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    let expected_fixtures = std::mem::take(&mut config.only_task_ids);
    assert_eq!(expected_fixtures.len(), 2);
    config.validate().unwrap();

    let started = Utc::now();
    let slot = scan_slot(started).expect("run the preview within the intake window");
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(STATE_FILE);
    let empty = Db::default();
    let api = super::external::Sources {
        config: &config,
        cwd: temp.path(),
        cancelled: &|| scan_slot(Utc::now()) != Some(slot),
    };
    let snapshot = intake::collect(&empty, &api, slot).unwrap();
    assert!(snapshot.valid_for(
        &empty,
        &config.identity().unwrap(),
        &config.intake_scope().unwrap(),
        slot
    ));
    let payload = serde_json::to_value(snapshot).unwrap();
    let entries = payload["entries"].as_array().unwrap();
    let ids = entries
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(entries.len(), ids.len());
    assert!(expected_fixtures.iter().all(|id| ids.contains(id)));
    let found = api.issues(&ids).unwrap();
    assert!(!path.exists());
    let matching = |id: &str| found[id].as_slice();
    let a = matching(&expected_fixtures[0]);
    let b = matching(&expected_fixtures[1]);
    assert_eq!(a.len(), 1);
    assert_eq!(b.len(), 1);
    assert_eq!(a[0].number, 97);
    assert_eq!(b[0].number, 96);
    assert!(b[0].closed && b[0].agentterm_owned);
    let linked = found.values().filter(|issues| issues.len() == 1).count();
    let ambiguous = found.values().filter(|issues| issues.len() > 1).count();
    let unmatched = ids.len() - linked - ambiguous;
    assert_eq!(scan_slot(Utc::now()), Some(slot));
    write_json(
        &root.join("native-intake-production-preview.json"),
        &json!({
            "checkedAt": Utc::now(), "startedAt": started, "slot": slot,
            "eligibleChildren": ids.len(), "oneMatchingIssue": linked,
            "moreThanOneMatchingIssue": ambiguous, "noMatchingIssue": unmatched,
            "createdIssues": 0, "taskStateWritten": false, "workbenchClaimed": false,
            "fixtureA": a[0].number, "fixtureB": b[0].number, "fixtureBClosed": b[0].closed,
        }),
    )
    .unwrap();
    println!(
        "live intake preview: {} eligible, {linked} linked, {ambiguous} ambiguous, {unmatched} unmatched",
        ids.len()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "updates only the ownership marker of the authorized synthetic GitHub Issue #96"]
fn windows_live_adopt_closed_fixture_issue_without_reopening() {
    let root = std::env::var_os("AGENTTERM_ACCEPTANCE_ROOT")
        .map(std::path::PathBuf::from)
        .expect("set AGENTTERM_ACCEPTANCE_ROOT");
    let config: Config = read_json(&root.join(CONFIG_FILE), 64 * 1024)
        .unwrap()
        .unwrap();
    let db = load_db(&root.join(STATE_FILE)).unwrap();
    assert_eq!(config.github_repo, "gtk96/dw-modeling-template");
    assert_eq!(config.only_task_ids.len(), 2);
    let fixture = &db.tasks[&config.only_task_ids[1]];
    assert!(fixture.source.title.starts_with("【联测 B】"));
    assert_eq!(fixture.issue().unwrap().number, 96);
    let api = super::external::Sources {
        config: &config,
        cwd: &root,
        cancelled: &|| false,
    };
    let id_set = std::collections::BTreeSet::from([fixture.source.id.clone()]);
    let initial = api.issues(&id_set).unwrap();
    assert_eq!(initial[&fixture.source.id].len(), 1);
    let selected = &initial[&fixture.source.id][0];
    assert_eq!(selected.number, 96);
    assert!(selected.closed);
    let adopted = api.claim_existing(&fixture.source, selected).unwrap();
    assert_eq!(adopted.number, 96);
    assert!(adopted.closed && adopted.agentterm_owned);
    let readback = api.verify_issue(fixture).unwrap();
    assert!(readback.closed && readback.agentterm_owned);
    write_json(&root.join("adopt-closed-issue-evidence.json"), &json!({
        "checkedAt": Utc::now(), "fixtureOnly": true, "issue": adopted.number,
        "hadMarkerBefore": selected.agentterm_owned, "markerPresentAfter": readback.agentterm_owned,
        "stateBefore": "closed", "stateAfter": "closed", "sameIssue": true,
    })).unwrap();
}
