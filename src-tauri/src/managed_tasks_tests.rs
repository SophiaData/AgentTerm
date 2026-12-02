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
        .read(&project, &input.request_id)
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
        store.read(&project, &input.request_id).unwrap().spec,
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
            .read(&project, &input.request_id)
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
    assert!(store.read(&project, &input.request_id).is_err());
    assert!(store.save(&project, input.clone()).is_err());
    assert!(!path.exists());
    fs::write(&path, "假的成功文档").unwrap();
    assert!(store.read(&project, &input.request_id).is_err());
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
    assert!(store.read(&project, &input.request_id).is_err());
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
    let read = store.read(&project, &input.request_id).unwrap();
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
fn malformed_log_tail_wrong_identity_and_unknown_schema_preserve_original() {
    let (_dir, data, project, input) = fixture();
    let store = SpecStore::at(&data).unwrap();
    let view = store.save(&project, input.clone()).unwrap();
    let dir = directory(&data, &view);
    let log_path = dir.join("events.jsonl");
    let original = fs::read(&log_path).unwrap();
    let truncated = &original[..original.len() - 1];
    fs::write(&log_path, truncated).unwrap();
    assert!(store.read(&project, &input.request_id).is_err());
    assert_eq!(fs::read(&log_path).unwrap(), truncated);
    let mut record: LogRecord = serde_json::from_slice(&original).unwrap();
    record.event.task_id = "other-task".into();
    record.sha256 = hash(&bytes(&record.event).unwrap());
    let mut changed = bytes(&record).unwrap();
    changed.push(b'\n');
    fs::write(&log_path, &changed).unwrap();
    assert!(store.read(&project, &input.request_id).is_err());
    fs::write(&log_path, original).unwrap();
    let record_path = dir.join("spec.json");
    let mut spec: Record = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    spec.spec.schema_version = 99;
    spec.sha256 = hash(&bytes(&spec.spec).unwrap());
    let unknown = bytes(&spec).unwrap();
    fs::write(&record_path, &unknown).unwrap();
    assert!(store.read(&project, &input.request_id).is_err());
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
    let current = store.read(&project, &input.request_id).unwrap();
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
    assert_eq!(
        store.read(&project, &input.request_id).unwrap().spec,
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
    assert!(store.read(&project, &input.request_id).is_err());
    assert!(store.save(&project, input).is_err());
    assert!(!lock.exists());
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
    assert!(store.read(&project, &input.request_id).is_err());
    fs::rename(project.join("check.py"), project.join("check.original")).unwrap();
    std::os::unix::fs::symlink(project.join("check.original"), project.join("check.py")).unwrap();
    assert!(input.acceptance.verify_files(&project).is_err());
}
