use super::*;
use crate::task_acceptance::{FileReference, ScriptCheck};

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, TaskSpecInput) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let project = dir.path().join("project");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&project).unwrap();
    fs::write(project.join("check.py"), "assert 2 + 2 == 4\n").unwrap();
    let reference = FileReference {
        path: "check.py".into(),
        sha256: hash(b"assert 2 + 2 == 4\n"),
    };
    let input = TaskSpecInput {
        request_id: "request-one".into(),
        title: "核对合成数据".into(),
        goal: "按给定输入生成摘要".into(),
        scope: "只读，不访问生产".into(),
        criteria: BTreeMap::from([("C1".into(), "结果应与冻结输入一致".into())]),
        items: vec![WorkItem {
            id: "analysis".into(),
            goal: "核对数据".into(),
            role: "analyst".into(),
            depends_on: vec![],
            write_paths: vec![],
            outputs: vec!["report.md".into()],
            criterion_ids: vec!["C1".into()],
        }],
        acceptance: ScriptContract {
            revision: 1,
            checks: vec![ScriptCheck {
                id: "sum".into(),
                criterion_ids: vec!["C1".into()],
                assertion: "汇总值等于输入总和".into(),
                script: reference,
                dependencies: vec![],
                fixtures: vec![],
                timeout_seconds: 30,
            }],
        },
    };
    (dir, data, project, input)
}

fn directory(data: &Path, view: &SpecView) -> PathBuf {
    data.join("agentterm-managed-tasks")
        .join(&view.spec.task_id)
}

#[test]
fn non_git_task_round_trips_documents_contract_and_log() {
    let (_dir, data, project, input) = fixture();
    assert!(!project.join(".git").exists());
    let saved = SpecStore::at(&data)
        .unwrap()
        .save(&project, input.clone())
        .unwrap();
    let read = SpecStore::at(&data)
        .unwrap()
        .read(&project, &input.request_id, None)
        .unwrap();
    assert_eq!(saved.spec, read.spec);
    assert_eq!(read.events.len(), 1);
    assert_eq!(read.events[0].kind, "specSaved");
    assert_eq!(read.acceptance_status, "notRun");
    assert!(read.contract_files_current);
    assert!(read.task_document.contains("结果应与冻结输入一致"));
    assert!(read.item_documents["analysis"].contains("check.py"));
    assert!(
        directory(&data, &read)
            .join("acceptance-contract.json")
            .is_file()
    );
}

#[test]
fn retry_is_idempotent_and_conflicting_payload_cannot_overwrite() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let first = store.save(&project, input.clone()).unwrap();
    let second = store.save(&project, input.clone()).unwrap();
    assert_eq!(first.spec, second.spec);
    assert_eq!(first.events, second.events);
    let mut changed = input.clone();
    changed.goal = "另一项任务".into();
    assert!(
        store
            .save(&project, changed)
            .unwrap_err()
            .contains("拒绝覆盖")
    );
    assert_eq!(
        store.read(&project, &input.request_id, None).unwrap().spec,
        first.spec
    );
}

#[test]
fn read_missing_state_does_not_initialize_storage_or_legacy_ledger() {
    let (_dir, data, project, input) = fixture();
    let legacy = data.join("agentterm-main-task-ledger.log");
    fs::write(&legacy, b"legacy-do-not-touch").unwrap();
    assert!(
        SpecStore::at(&data)
            .unwrap()
            .read(&project, &input.request_id, None)
            .is_err()
    );
    assert!(!data.join("agentterm-managed-tasks").exists());
    SpecStore::at(&data).unwrap().save(&project, input).unwrap();
    assert_eq!(fs::read(legacy).unwrap(), b"legacy-do-not-touch");
}

#[test]
fn missing_or_modified_committed_document_is_not_silently_repaired() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let path = directory(&data, &saved).join("task.md");
    fs::rename(&path, path.with_extension("original")).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert!(store.save(&project, input.clone()).is_err());
    assert!(!path.exists());
    fs::write(&path, "假的成功文档").unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "假的成功文档");
}

#[test]
fn interrupted_save_can_finish_only_its_exact_missing_files() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let dir = directory(&data, &saved);
    fs::rename(dir.join("ready"), dir.join("ready.interrupted")).unwrap();
    fs::rename(dir.join("task.md"), dir.join("task.original")).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    let recovered = store.save(&project, input).unwrap();
    assert_eq!(recovered.spec, saved.spec);
    assert_eq!(recovered.events, saved.events);
}

#[test]
fn changed_script_is_visible_without_running_or_reapproving_it() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    fs::write(project.join("check.py"), "raise SystemExit(0)\n").unwrap();
    let read = store.read(&project, &input.request_id, None).unwrap();
    assert!(!read.contract_files_current);
    assert_eq!(read.acceptance_status, "notRun");
    assert_eq!(read.spec, saved.spec);
    let mut new_request = input;
    new_request.request_id = "request-two".into();
    assert!(
        store
            .save(&project, new_request)
            .unwrap_err()
            .contains("已变化")
    );
}

#[test]
fn criterion_coverage_empty_checks_and_dependency_cycles_are_rejected() {
    let (_dir, _data, _project, original) = fixture();
    let mut input = original.clone();
    input.acceptance.checks.clear();
    assert!(input.validate().is_err());
    let mut input = original.clone();
    input.criteria.insert("C2".into(), "未覆盖".into());
    assert!(input.validate().is_err());
    let mut input = original.clone();
    let mut second = input.items[0].clone();
    second.id = "second".into();
    second.depends_on = vec!["analysis".into()];
    input.items[0].depends_on = vec!["second".into()];
    input.items.push(second);
    assert!(input.validate().unwrap_err().contains("存在环"));
    input.items[0].depends_on.clear();
    input.validate().unwrap();
    input.items[1].depends_on = vec!["missing".into()];
    assert!(input.validate().is_err());
}

#[test]
fn paths_and_case_aliases_cannot_escape_or_overwrite_task_files() {
    let (_dir, _data, _project, input) = fixture();
    for path in [
        "../outside.py",
        "C:/temp/check.py",
        "checks/CON.py",
        "checks/.env",
        "checks/file:stream",
        "checks/a/../b.py",
    ] {
        let mut invalid = input.clone();
        invalid.acceptance.checks[0].script.path = path.into();
        assert!(invalid.validate().is_err(), "{path}");
    }
    let mut invalid = input.clone();
    let mut duplicate = invalid.items[0].clone();
    duplicate.id = "ANALYSIS".into();
    invalid.items.push(duplicate);
    assert!(invalid.validate().is_err());
    let mut invalid = input;
    invalid.items[0].outputs = vec!["Report.md".into(), "report.md".into()];
    assert!(invalid.validate().is_err());
}

#[test]
fn writable_paths_cannot_cover_frozen_acceptance_files() {
    let (_dir, _data, _project, original) = fixture();
    for path in ["check.py", "CHECK.PY", "check.py/output.txt", "fixtures"] {
        let mut input = original.clone();
        input.acceptance.checks[0].fixtures.push(FileReference {
            path: "fixtures/data.json".into(),
            sha256: "a".repeat(64),
        });
        input.items[0].write_paths = vec![path.into()];
        assert!(input.validate().unwrap_err().contains("验收脚本"));
    }
}

#[test]
fn malformed_log_tail_wrong_identity_and_unknown_schema_preserve_original() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let view = store.save(&project, input.clone()).unwrap();
    let dir = directory(&data, &view);
    let log_path = dir.join("events.jsonl");
    let original = fs::read(&log_path).unwrap();
    let truncated = &original[..original.len() - 1];
    fs::write(&log_path, truncated).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert_eq!(fs::read(&log_path).unwrap(), truncated);
    let mut record: LogRecord = serde_json::from_slice(&original).unwrap();
    record.event.task_id = "other-task".into();
    record.sha256 = hash(&bytes(&record.event).unwrap());
    let mut changed = bytes(&record).unwrap();
    changed.push(b'\n');
    fs::write(&log_path, &changed).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    fs::write(&log_path, original).unwrap();
    let record_path = dir.join("spec.json");
    let mut spec: Record = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    spec.spec.schema_version = 99;
    spec.sha256 = hash(&bytes(&spec.spec).unwrap());
    let unknown = bytes(&spec).unwrap();
    fs::write(&record_path, &unknown).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert_eq!(fs::read(&record_path).unwrap(), unknown);
}

#[test]
fn frontend_cannot_smuggle_verdict_or_execution_fields() {
    let (_dir, _data, _project, input) = fixture();
    let mut value = serde_json::to_value(input).unwrap();
    value["acceptanceStatus"] = "passed".into();
    assert!(serde_json::from_value::<TaskSpecInput>(value).is_err());
}

#[test]
fn dependencies_and_fixtures_are_pinned_as_well_as_the_script() {
    let (_dir, data, project, mut input) = fixture();
    fs::write(project.join("baseline.json"), "{\"total\":4}").unwrap();
    input.acceptance.checks[0].fixtures.push(FileReference {
        path: "baseline.json".into(),
        sha256: hash(b"{\"total\":4}"),
    });
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    fs::write(project.join("baseline.json"), "{\"total\":5}").unwrap();
    let current = store.read(&project, &input.request_id, None).unwrap();
    assert!(!current.contract_files_current);
    assert_eq!(current.spec, saved.spec);
}

#[test]
fn competing_same_request_writers_return_one_spec_and_one_log() {
    let (_dir, data, project, input) = fixture();
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| SpecStore::at(&data).unwrap().save(&project, input.clone()));
        let two = scope.spawn(|| SpecStore::at(&data).unwrap().save(&project, input.clone()));
        (one.join().unwrap().unwrap(), two.join().unwrap().unwrap())
    });
    assert_eq!(results.0.spec, results.1.spec);
    assert_eq!(results.0.events, results.1.events);
    assert_eq!(results.0.events.len(), 1);
}

#[test]
fn duplicate_request_is_scoped_to_its_registered_project() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let original = store.save(&project, input.clone()).unwrap();
    let second = project.parent().unwrap().join("second");
    fs::create_dir(&second).unwrap();
    fs::write(second.join("check.py"), "assert 2 + 2 == 4\n").unwrap();
    let next = store.save(&second, input.clone()).unwrap();
    assert_ne!(original.spec.task_id, next.spec.task_id);
    assert_eq!(original.spec.plan_digest, next.spec.plan_digest);
    let original_prompt = confirmation_message(&original, "同名项目");
    let next_prompt = confirmation_message(&next, "同名项目");
    assert!(original_prompt.contains(&original.spec.project_id));
    assert!(next_prompt.contains(&next.spec.project_id));
    assert_ne!(original_prompt, next_prompt);
    assert_eq!(
        store.read(&project, &input.request_id, None).unwrap().spec,
        original.spec
    );
}

#[test]
fn missing_lock_with_existing_data_is_not_implicitly_recreated() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    store.save(&project, input.clone()).unwrap();
    let lock = data.join("agentterm-managed-tasks/store.lock");
    fs::rename(&lock, lock.with_extension("missing")).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert!(store.save(&project, input).is_err());
    assert!(!lock.exists());
}

#[test]
fn revision_reopens_the_draft_and_preserves_the_approved_snapshot() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let initial = store.save(&project, input.clone()).unwrap();
    let dir = directory(&data, &initial);
    let spec_bytes = fs::read(dir.join("spec.json")).unwrap();
    let approval = store
        .approve(
            &project,
            &input.request_id,
            &initial.version(),
            &"a".repeat(64),
            None,
        )
        .unwrap();
    assert_eq!(approval.state, "approved");
    assert_eq!(approval.acceptance_status, "notRun");
    assert_eq!(approval.events.len(), 2);
    let repeat = store
        .approve(
            &project,
            &input.request_id,
            &initial.version(),
            &"a".repeat(64),
            None,
        )
        .unwrap();
    assert_eq!(repeat.events, approval.events);

    let mut edit = input.clone();
    edit.goal = "更新目标与交接要求".into();
    let revised = store
        .revise(&project, &initial.version(), edit.clone())
        .unwrap();
    assert_eq!(revised.state, "saved");
    assert_eq!(revised.latest_revision, 2);
    assert_eq!(revised.spec.task_id, initial.spec.task_id);
    assert!(revised.approval.is_none());
    assert!(revised.task_document.contains(&edit.goal));
    assert_eq!(fs::read(dir.join("spec.json")).unwrap(), spec_bytes);
    assert_eq!(revised.events[2].kind, "specRevised");
    assert_eq!(
        store
            .revise(&project, &initial.version(), edit)
            .unwrap()
            .events,
        revised.events
    );
    let reopened = SpecStore::at(&data).unwrap();
    let history = reopened.read(&project, &input.request_id, Some(1)).unwrap();
    assert_eq!(history.state, "superseded");
    assert_eq!(history.plan_revision, 1);
    assert_eq!(history.latest_revision, 2);
    assert_eq!(history.task_document, initial.task_document);
    assert_eq!(history.approval, approval.approval);
    assert_eq!(
        reopened
            .read(&project, &input.request_id, None)
            .unwrap()
            .spec,
        revised.spec
    );
    assert!(reopened.read(&project, &input.request_id, Some(3)).is_err());
    assert_eq!(reopened.save(&project, input).unwrap().spec, revised.spec);
}

#[test]
fn stale_confirmation_cannot_approve_a_plan_even_after_its_content_is_restored() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let initial = store.save(&project, input.clone()).unwrap();
    let mut edit = input.clone();
    edit.title = "临时更名".into();
    let revised = store.revise(&project, &initial.version(), edit).unwrap();
    let restored = store
        .revise(&project, &revised.version(), input.clone())
        .unwrap();
    assert_eq!(restored.spec.plan_digest, initial.spec.plan_digest);
    assert_eq!(restored.plan_revision, 3);
    assert_eq!(
        store
            .approve(
                &project,
                &input.request_id,
                &initial.version(),
                &"a".repeat(64),
                None,
            )
            .unwrap_err(),
        PLAN_CONFLICT
    );
    let mut wrong_task = restored.version();
    wrong_task.task_id = "managed-other-task".into();
    assert_eq!(
        store
            .approve(
                &project,
                &input.request_id,
                &wrong_task,
                &"a".repeat(64),
                None
            )
            .unwrap_err(),
        PLAN_CONFLICT
    );
    assert_eq!(
        store
            .read(&project, &input.request_id, None)
            .unwrap()
            .events
            .len(),
        3
    );
}

#[test]
fn script_drift_requires_an_explicit_contract_revision_and_a_new_confirmation() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let registration = "b".repeat(64);
    store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &registration,
            None,
        )
        .unwrap();
    let script = b"assert 3 + 3 == 6\n";
    fs::write(project.join("check.py"), script).unwrap();
    let stale = store.read(&project, &input.request_id, None).unwrap();
    assert_eq!(stale.state, "approvalStale");
    assert!(stale.approval.is_some());
    assert!(
        store
            .approve(
                &project,
                &input.request_id,
                &saved.version(),
                &registration,
                None
            )
            .is_err()
    );

    let mut edit = input.clone();
    edit.acceptance.checks[0].script.sha256 = hash(script);
    assert!(
        store
            .revise(&project, &saved.version(), edit.clone())
            .is_err()
    );
    edit.acceptance.revision = 3;
    assert!(
        store
            .revise(&project, &saved.version(), edit.clone())
            .is_err()
    );
    edit.acceptance.revision = 2;
    let revised = store
        .revise(&project, &saved.version(), edit.clone())
        .unwrap();
    assert!(revised.contract_files_current);
    assert!(revised.approval.is_none());
    assert!(
        store
            .approve(
                &project,
                &input.request_id,
                &saved.version(),
                &registration,
                None
            )
            .is_err()
    );
    let approved = store
        .approve(
            &project,
            &input.request_id,
            &revised.version(),
            &registration,
            None,
        )
        .unwrap();
    let receipt = approved.approval.unwrap();
    assert_eq!(
        receipt.contract_digest,
        hash(&bytes(&edit.acceptance).unwrap())
    );
    assert_eq!(receipt.contract_revision, 2);
    assert_eq!(approved.acceptance_status, "notRun");
}

#[test]
fn interrupted_revision_can_resume_only_with_the_same_snapshot() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let initial = store.save(&project, input.clone()).unwrap();
    let dir = directory(&data, &initial);
    let snapshot = dir.join("revisions/2");
    fs::create_dir_all(&snapshot).unwrap();
    let mut edit = input.clone();
    edit.scope = "核对固定样本".into();
    let record = make_record(initial.spec.project_id.clone(), edit.clone()).unwrap();
    install_exact(&snapshot.join("spec.json"), &bytes(&record).unwrap()).unwrap();
    assert_eq!(
        store
            .read(&project, &input.request_id, None)
            .unwrap()
            .plan_revision,
        1
    );
    let mut different = edit.clone();
    different.title = "不匹配的重试".into();
    assert!(
        store
            .revise(&project, &initial.version(), different)
            .is_err()
    );
    let revised = store.revise(&project, &initial.version(), edit).unwrap();
    assert_eq!(revised.spec, record.spec);
    assert_eq!(revised.plan_revision, 2);
    assert_eq!(revised.events.len(), 2);
}

#[test]
fn forged_approval_binding_is_rejected_even_with_a_matching_log_checksum() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let initial = store.save(&project, input.clone()).unwrap();
    let registration = "c".repeat(64);
    let approved = store
        .approve(
            &project,
            &input.request_id,
            &initial.version(),
            &registration,
            None,
        )
        .unwrap();
    let path = directory(&data, &initial).join("events.jsonl");
    let mut event = approved.events[1].clone();
    let Some(PlanChange::Approval { receipt }) = &mut event.change else {
        panic!("expected approval");
    };
    receipt.contract_digest = "d".repeat(64);
    let mut forged = log_line(approved.events[0].clone()).unwrap();
    forged.extend(log_line(event).unwrap());
    fs::write(&path, &forged).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    assert_eq!(fs::read(&path).unwrap(), forged);
}

#[test]
fn registration_change_invalidates_approval_at_the_same_project_path() {
    let (_dir, data, project, input) = fixture();
    let projects = ProjectStore::default();
    projects
        .configure(data.join("agentterm-projects.json"))
        .unwrap();
    let registered = projects.add(project.to_str().unwrap()).unwrap();
    let store = SpecStore::at(&data).unwrap();
    let read_registration = || {
        crate::project_context::with_registered_task_project(
            &data,
            &projects,
            &registered.id,
            |_, _, registration| Ok(registration.to_owned()),
        )
        .unwrap()
    };
    let original_registration = read_registration();
    let saved = store.save(&project, input.clone()).unwrap();
    store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &original_registration,
            None,
        )
        .unwrap();

    projects.remove(&registered.id).unwrap();
    projects.add(project.to_str().unwrap()).unwrap();
    let new_registration = read_registration();
    assert_ne!(original_registration, new_registration);
    let current = store
        .read(&project, &input.request_id, None)
        .unwrap()
        .for_registration(&new_registration, &TaskLedgerState::default());
    assert_eq!(current.state, "approvalStale");
    assert!(current.claim_check.is_none());
    assert!(
        store
            .approve(
                &project,
                &input.request_id,
                &saved.version(),
                &new_registration,
                None,
            )
            .is_err()
    );
    assert_eq!(current.events.len(), 2);
}

#[test]
fn managed_claim_is_atomic_idempotent_and_uses_the_shared_execution_slot() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let state = TaskLedgerState::default();
    let ledger_path = data.join("ledger.log");
    state.configure(ledger_path.clone()).unwrap();
    let registered = "a".repeat(64);
    let saved = store.save(&project, input.clone()).unwrap();
    let request = ClaimRequest {
        request_id: input.request_id.clone(),
        expected: saved.version(),
        observed_ledger_revision: 0,
        observed_generation: 0,
    };
    assert!(
        store
            .claim(&project, &registered, &state, &request)
            .is_err()
    );
    assert!(!ledger_path.exists());
    store
        .approve(
            &project,
            &input.request_id,
            &request.expected,
            &registered,
            None,
        )
        .unwrap();
    assert!(
        store
            .claim(&project, &"b".repeat(64), &state, &request)
            .is_err()
    );
    let ledger = state.ledger().unwrap();
    ledger.initialize().unwrap();
    let wrong_revision = ClaimRequest {
        request_id: request.request_id.clone(),
        expected: request.expected.clone(),
        observed_ledger_revision: 99,
        observed_generation: 0,
    };
    assert!(
        store
            .claim(&project, &registered, &state, &wrong_revision)
            .is_err()
    );
    assert!(ledger.history_snapshot().unwrap().active.is_none());
    let first = store
        .claim(&project, &registered, &state, &request)
        .unwrap();
    let raw = fs::read(&ledger_path).unwrap();
    assert_eq!(first.ticket.generation, 1);
    assert_eq!(first.dispatches.len(), 1);
    assert_eq!(first.dispatches[0].attempt_no, 1);
    assert_eq!(
        first,
        store
            .claim(&project, &registered, &state, &request)
            .unwrap()
    );
    assert_eq!(raw, fs::read(&ledger_path).unwrap());

    assert!(matches!(
        ledger.claim("other", "other-project", &state.owner_id),
        Err(LedgerError::Occupied)
    ));
    assert!(
        ledger
            .cancel_reservation(
                &state.owner_id,
                &first.ticket.task_id,
                1,
                first.ticket.ledger_revision
            )
            .is_err()
    );
    assert!(
        state
            .current_store(&first.ticket.task_id, 1, first.ticket.ledger_revision, true)
            .is_err()
    );
    ledger
        .change_plan_reservation(&state.owner_id, &first.ticket, true)
        .unwrap();
    assert!(
        store
            .claim(&project, &registered, &state, &request)
            .is_err()
    );
    assert!(observed_occupancy(&state).unwrap().active.is_none());
}

#[test]
fn managed_claim_reopens_and_recovers_the_same_dispatch_without_reusing_old_ticket() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let state = TaskLedgerState::default();
    let path = data.join("ledger.log");
    state.configure(path.clone()).unwrap();
    let registration = "a".repeat(64);
    let saved = store.save(&project, input.clone()).unwrap();
    let approved = store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &registration,
            None,
        )
        .unwrap();
    let plan = approved
        .approved_reservation(&saved.version(), &registration, 0)
        .unwrap();
    let gone_owner = "2147483647-1";
    let before = state
        .ledger()
        .unwrap()
        .claim_plan(
            &saved.spec.task_id,
            &saved.spec.project_id,
            gone_owner,
            0,
            plan.clone(),
        )
        .unwrap();
    let original = claim_view(&before, gone_owner).unwrap();
    let restarted = TaskLedgerState::default();
    restarted.configure(path.clone()).unwrap();
    let after_restart = claim_view(
        &observed_occupancy(&restarted).unwrap(),
        &restarted.owner_id,
    )
    .unwrap();
    assert!(after_restart.recovery_required);
    assert_eq!(after_restart.ticket, original.ticket);
    assert_eq!(after_restart.dispatches, original.dispatches);

    let recovered = store
        .recover_claim(&project, &registration, &restarted, &original.ticket, &plan)
        .unwrap();
    assert!(!recovered.recovery_required);
    assert_eq!(recovered.ticket.generation, original.ticket.generation);
    assert_eq!(recovered.dispatches, original.dispatches);
    let ledger = restarted.ledger().unwrap();
    assert!(
        ledger
            .change_plan_reservation(&restarted.owner_id, &original.ticket, true)
            .is_err()
    );
    assert!(
        ledger
            .change_plan_reservation(&restarted.owner_id, &recovered.ticket, true)
            .is_ok()
    );
}

#[test]
fn running_managed_task_cannot_release_before_a_terminal_phase() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let state = TaskLedgerState::default();
    state.configure(data.join("ledger.log")).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let registration = "a".repeat(64);
    store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &registration,
            None,
        )
        .unwrap();
    let claim = store
        .claim(
            &project,
            &registration,
            &state,
            &ClaimRequest {
                request_id: input.request_id,
                expected: saved.version(),
                observed_ledger_revision: 0,
                observed_generation: 0,
            },
        )
        .unwrap();
    let ledger = state.ledger().unwrap();
    let running = ledger
        .set_phase(
            &state.owner_id,
            &claim.ticket.task_id,
            claim.ticket.generation,
            claim.ticket.ledger_revision,
            crate::task_ledger::Phase::Running,
        )
        .unwrap();
    let mut ticket = claim.ticket;
    ticket.ledger_revision = running.revision;
    assert!(matches!(
        ledger.release_managed_run(&ticket),
        Err(LedgerError::CannotRelease)
    ));
    assert_eq!(ledger.history_snapshot().unwrap(), running);
    let stopped = ledger
        .set_phase(
            &state.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.ledger_revision,
            crate::task_ledger::Phase::WaitingInput,
        )
        .unwrap();
    ticket.ledger_revision = stopped.revision;
    assert!(
        ledger
            .release_managed_run(&ticket)
            .unwrap()
            .active
            .is_none()
    );
    assert!(ledger.history_snapshot().unwrap().active.is_none());
}

#[test]
fn two_approved_projects_cannot_claim_the_same_ledger_version() {
    let (_dir, data, project, input) = fixture();
    let other = data.join("other");
    fs::create_dir(&other).unwrap();
    fs::copy(project.join("check.py"), other.join("check.py")).unwrap();
    let store = SpecStore::at(&data).unwrap();
    let state = TaskLedgerState::default();
    state.configure(data.join("ledger.log")).unwrap();
    let reg = "a".repeat(64);
    let prepare = |path: &Path| {
        let saved = store.save(path, input.clone()).unwrap();
        store
            .approve(path, &input.request_id, &saved.version(), &reg, None)
            .unwrap();
        ClaimRequest {
            request_id: input.request_id.clone(),
            expected: saved.version(),
            observed_ledger_revision: 0,
            observed_generation: 0,
        }
    };
    let first_request = prepare(&project);
    let second_request = prepare(&other);
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| store.claim(&project, &reg, &state, &first_request));
        let second = scope.spawn(|| store.claim(&other, &reg, &state, &second_request));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(first.is_ok(), second.is_ok());
    let occupied = observed_occupancy(&state).unwrap();
    assert_eq!(occupied.generation, 1);
    assert_eq!(occupied.revision, 1);
}

#[test]
fn claim_check_binds_the_current_approval_without_creating_occupancy() {
    let (_dir, data, project, mut input) = fixture();
    let ledger_path = data.join("agentterm-main-task-ledger.log");
    let ledger = TaskLedgerState::default();
    ledger.configure(ledger_path.clone()).unwrap();
    let registration = "a".repeat(64);
    let mut independent = input.items[0].clone();
    independent.id = "before-analysis".into();
    let mut dependent = independent.clone();
    dependent.id = "summary".into();
    dependent.depends_on = vec!["analysis".into(), independent.id.clone()];
    input.items.extend([dependent, independent]);
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let expected = saved.version();
    assert!(
        saved
            .for_registration(&registration, &ledger)
            .claim_check
            .is_none()
    );
    let approved = store
        .approve(&project, &input.request_id, &expected, &registration, None)
        .unwrap();
    let event_path = directory(&data, &approved).join("events.jsonl");
    let events = fs::read(&event_path).unwrap();
    let contract_digest = approved.approval.as_ref().unwrap().contract_digest.clone();
    let view = approved.for_registration(&registration, &ledger);
    assert_eq!(view.acceptance_status, "notRun");
    assert_eq!(
        view.claim_check,
        Some(ClaimCheck::Available {
            binding: ClaimBinding {
                plan: expected.clone(),
                project_registration_id: registration.clone(),
                contract_revision: input.acceptance.revision,
                contract_digest,
                observed_ledger_revision: 0,
                observed_generation: 0,
                initial_item_ids: vec!["analysis".into(), "before-analysis".into()],
            }
        })
    );
    assert!(!ledger_path.exists());
    assert!(!ledger_path.with_extension("log.lock").exists());
    assert_eq!(fs::read(event_path).unwrap(), events);

    let mut edited = input.clone();
    edited.title = "新方案".into();
    store.revise(&project, &expected, edited).unwrap();
    let historic = store
        .read(&project, &input.request_id, Some(1))
        .unwrap()
        .for_registration(&registration, &ledger);
    assert_eq!(historic.state, "superseded");
    assert!(historic.approval.is_some());
    assert!(historic.claim_check.is_none());
}

#[test]
fn claim_check_respects_another_projects_reservation_and_retains_ledger_version() {
    let (_dir, data, project, input) = fixture();
    let ledger_path = data.join("ledger.log");
    let state = TaskLedgerState::default();
    state.configure(ledger_path.clone()).unwrap();
    let ledger = state.ledger().unwrap();
    ledger.initialize().unwrap();
    let other = ledger
        .claim("other-task", "other-project", "other-owner")
        .unwrap();
    let registration = "b".repeat(64);
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let approved = store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &registration,
            None,
        )
        .unwrap();
    let before = fs::read(&ledger_path).unwrap();
    let occupied = approved.for_registration(&registration, &state);
    assert_eq!(occupied.claim_check, Some(ClaimCheck::Occupied));
    assert_eq!(fs::read(&ledger_path).unwrap(), before);
    let released = ledger
        .cancel_reservation(
            "other-owner",
            "other-task",
            other.generation,
            other.revision,
        )
        .unwrap();
    let checked = store
        .read(&project, &input.request_id, None)
        .unwrap()
        .for_registration(&registration, &state);
    let Some(ClaimCheck::Available { binding }) = checked.claim_check else {
        panic!("expected an available slot after the owner released it");
    };
    assert_eq!(binding.observed_generation, other.generation);
    assert_eq!(binding.observed_ledger_revision, released.revision);
    assert_eq!(ledger.history_snapshot().unwrap(), released);
}

#[test]
fn claim_check_reports_interrupted_ledger_and_ignores_drifted_approval() {
    let (_dir, data, project, input) = fixture();
    let path = data.join("ledger.log");
    let state = TaskLedgerState::default();
    state.configure(path.clone()).unwrap();
    let interrupted = path.with_extension("log.compacting");
    fs::write(&interrupted, "unresolved compaction intent").unwrap();
    let registration = "c".repeat(64);
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let approved = store
        .approve(
            &project,
            &input.request_id,
            &saved.version(),
            &registration,
            None,
        )
        .unwrap();
    let checked = approved.for_registration(&registration, &state);
    assert_eq!(checked.state, "approved");
    assert_eq!(
        checked.claim_check,
        Some(ClaimCheck::Unavailable {
            reason: LedgerError::InvalidData.to_string()
        })
    );
    assert!(!path.exists());
    assert_eq!(
        fs::read_to_string(interrupted).unwrap(),
        "unresolved compaction intent"
    );

    fs::write(project.join("check.py"), "script drift\n").unwrap();
    let stale = store
        .read(&project, &input.request_id, None)
        .unwrap()
        .for_registration(&registration, &state);
    assert_eq!(stale.state, "approvalStale");
    assert!(stale.claim_check.is_none());
}

#[test]
fn catalog_lists_revised_titles_and_keeps_projects_and_pending_saves_apart() {
    let (_dir, data, project, mut input) = fixture();
    let project = project.canonicalize().unwrap();
    let store = SpecStore::at(&data).unwrap();
    assert!(store.list(&project).unwrap().entries.is_empty());
    assert!(!data.join("agentterm-managed-tasks").exists());
    let initial = store.save(&project, input.clone()).unwrap();
    let other = data.join("other-project");
    fs::create_dir(&other).unwrap();
    fs::copy(project.join("check.py"), other.join("check.py")).unwrap();
    store.save(&other, input.clone()).unwrap();
    input.title = "修订后的目录标题".into();
    let updated = store
        .revise(&project, &initial.version(), input.clone())
        .unwrap();
    // A broken source script affects detail/approval, not discovery.
    fs::write(project.join("check.py"), "different fixture\n").unwrap();
    let mut partial = input.clone();
    partial.request_id = "pending-request".into();
    assert!(store.save(&project, partial).is_err());
    let catalog = store.list(&project).unwrap();
    assert_eq!(catalog.entries.len(), 1);
    assert_eq!(catalog.entries[0].title, input.title);
    assert_eq!(catalog.entries[0].request_id, input.request_id);
    assert_eq!(catalog.unavailable, 0);

    let entry = directory(&data, &updated);
    fs::write(entry.join("revisions/2/ready"), "corrupt-marker").unwrap();
    let catalog = store.list(&project).unwrap();
    assert!(catalog.entries.is_empty());
    assert_eq!(catalog.unavailable, 1);
}

#[test]
fn project_digest_returns_raw_byte_hash_and_rejects_outside_or_sensitive_paths() {
    let (_dir, _data, project, _input) = fixture();
    let project = project.canonicalize().unwrap();
    let raw = b"first\r\nsecond\n";
    fs::write(project.join("baseline.txt"), raw).unwrap();
    assert_eq!(file_digest(&project, "baseline.txt").unwrap(), hash(raw));
    assert!(file_digest(&project, "../baseline.txt").is_err());
    assert!(file_digest(&project, ".env").is_err());
    assert!(file_digest(&project, "missing.txt").is_err());
}

#[cfg(unix)]
#[test]
fn evidence_and_task_document_symlinks_are_rejected() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let saved = store.save(&project, input.clone()).unwrap();
    let path = directory(&data, &saved).join("task.md");
    let moved = path.with_extension("original");
    fs::rename(&path, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &path).unwrap();
    assert!(store.read(&project, &input.request_id, None).is_err());
    fs::rename(project.join("check.py"), project.join("check.original")).unwrap();
    std::os::unix::fs::symlink(project.join("check.original"), project.join("check.py")).unwrap();
    assert!(input.acceptance.verify_files(&project).is_err());
    assert!(file_digest(&project, "check.py").is_err());
}
