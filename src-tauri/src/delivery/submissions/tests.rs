use super::*;
use std::{
    fs,
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
};

const PROJECT: &str = "6ad4d4cc13e121404f088915";
const PARENT: &str = "111111111111111111111111";
const TYPE: &str = "222222222222222222222222";
const TASK: &str = "333333333333333333333333";
fn time() -> DateTime<Utc> {
    "2026-12-01T08:00:00+08:00".parse().unwrap()
}
fn input() -> Input {
    Input {
        id: "a".repeat(32),
        title: "合成需求".into(),
        note: "只核对".into(),
        parent_id: PARENT.into(),
        parent_title: Some("父需求".into()),
        type_id: TYPE.into(),
    }
}
fn fixture() -> (tempfile::TempDir, Delivery, Config) {
    let root = tempfile::tempdir().unwrap();
    let delivery = Delivery::default();
    delivery.configure(root.path().into()).unwrap();
    let mut config = Config::preview(PROJECT.into(), "合成用户".into(), "fixture/repo".into());
    config.only_task_ids = vec![TASK.into()];
    write_json(&root.path().join(CONFIG_FILE), &config).unwrap();
    (root, delivery, config)
}
#[derive(Default)]
struct Fake {
    creates: usize,
    finds: usize,
    prepares: usize,
    found: bool,
    lose_reply: bool,
    refuse: bool,
}
impl Backend for Fake {
    fn prepare(&mut self, _: &Input) -> Result<String, String> {
        self.prepares += 1;
        if self.refuse {
            Err("父任务归属不匹配".into())
        } else {
            Ok(TYPE.into())
        }
    }
    fn create(&mut self, _: &Input, _: &str, _: &str) -> Result<(), String> {
        self.creates += 1;
        self.found = true;
        if self.lose_reply {
            Err("回执丢失".into())
        } else {
            Ok(())
        }
    }
    fn find(&mut self, _: &Input, _: &str, _: Option<&str>) -> Result<Option<String>, String> {
        self.finds += 1;
        Ok(self.found.then(|| TASK.into()))
    }
}

#[test]
fn submission_idempotency_restart_and_existing_occupancy_are_independent() {
    let (root, delivery, config) = fixture();
    let ledger_path = root.path().join("agentterm-main-task-ledger.log");
    let ledger = crate::task_ledger::Ledger::at(&ledger_path).unwrap();
    ledger.initialize().unwrap();
    let occupied = ledger
        .claim("existing-task", "fixture", "test-owner")
        .unwrap();
    let ledger_bytes = fs::read(&ledger_path).unwrap();
    let config_bytes = fs::read(root.path().join(CONFIG_FILE)).unwrap();
    let binding = config.identity().unwrap();
    let first = enqueue(&delivery, &binding, input(), time()).unwrap();
    assert_eq!(first.status, Status::Pending);
    let restarted = Delivery::default();
    restarted.configure(root.path().into()).unwrap();
    enqueue(&restarted, &binding, input(), time()).unwrap();
    assert_eq!(read(&restarted).unwrap().entries.len(), 1);
    let view = read(&restarted).unwrap();
    assert_eq!(
        link_task(&view, &binding, &input().id, true).unwrap(),
        PARENT
    );
    assert!(link_task(&view, &binding, &input().id, false).is_err());
    assert!(link_task(&view, "changed", &input().id, true).is_err());
    let mut different = input();
    different.title = "另一需求".into();
    assert!(enqueue(&restarted, &binding, different, time()).is_err());
    assert!(enqueue(&restarted, "other", input(), time()).is_err());
    assert_eq!(fs::read(&ledger_path).unwrap(), ledger_bytes);
    assert_eq!(
        fs::read(root.path().join(CONFIG_FILE)).unwrap(),
        config_bytes
    );
    let mut api = Fake::default();
    assert!(process(root.path(), &config, time(), &mut api, &|| false).unwrap());
    assert_eq!(api.creates, 1);
    assert_eq!(
        read(&delivery).unwrap().entries[0].task_id.as_deref(),
        Some(TASK)
    );
    assert!(!process(root.path(), &config, time(), &mut api, &|| false).unwrap());
    assert_eq!(fs::read(&ledger_path).unwrap(), ledger_bytes);
    assert_eq!(ledger.snapshot().unwrap(), occupied);
    assert_eq!(
        fs::read(root.path().join(CONFIG_FILE)).unwrap(),
        config_bytes
    );
}

#[test]
fn lost_creation_receipt_and_crash_intent_never_create_twice() {
    let (root, delivery, config) = fixture();
    let binding = config.identity().unwrap();
    enqueue(&delivery, &binding, input(), time()).unwrap();
    let mut api = Fake {
        lose_reply: true,
        ..Fake::default()
    };
    process(root.path(), &config, time(), &mut api, &|| false).unwrap();
    assert_eq!(
        read(&delivery).unwrap().entries[0].status,
        Status::Uncertain
    );
    process(
        root.path(),
        &config,
        time() + chrono::Duration::seconds(61),
        &mut api,
        &|| false,
    )
    .unwrap();
    assert_eq!(api.creates, 1);
    assert_eq!(
        read(&delivery).unwrap().entries[0].status,
        Status::Registered
    );
    // Simulate process death after intent persistence but before a reply was saved.
    change(root.path(), &binding, |data| {
        data.entries[0].status = Status::Sending;
        data.entries[0].task_id = None;
        data.entries[0].attempts = 0;
        Ok(())
    })
    .unwrap();
    let mut after_crash = Fake::default();
    for round in 0..5 {
        process(
            root.path(),
            &config,
            time() + chrono::Duration::seconds(round * 61),
            &mut after_crash,
            &|| false,
        )
        .unwrap();
    }
    assert_eq!(after_crash.creates, 0);
    assert_eq!(after_crash.finds, 3);
    let entry = &read(&delivery).unwrap().entries[0];
    assert_eq!(entry.status, Status::Uncertain);
    assert_eq!(entry.attempts, 3);
    retry(&delivery, &binding, &input().id).unwrap();
    after_crash.found = true;
    process(
        root.path(),
        &config,
        time() + chrono::Duration::hours(1),
        &mut after_crash,
        &|| false,
    )
    .unwrap();
    assert_eq!(after_crash.creates, 0);
    assert_eq!(
        read(&delivery).unwrap().entries[0].status,
        Status::Registered
    );
}

#[test]
fn invalid_parent_failure_cap_night_pause_and_corrupt_data_preserve_requests() {
    let (root, delivery, mut config) = fixture();
    enqueue(&delivery, &config.identity().unwrap(), input(), time()).unwrap();
    let original = fs::read(root.path().join(FILE)).unwrap();
    let mut api = Fake {
        refuse: true,
        ..Fake::default()
    };
    assert!(
        !process(
            root.path(),
            &config,
            "2026-12-01T23:00:00+08:00".parse().unwrap(),
            &mut api,
            &|| false
        )
        .unwrap()
    );
    config.enabled = false;
    assert!(!process(root.path(), &config, time(), &mut api, &|| false).unwrap());
    config.enabled = true;
    assert!(!process(root.path(), &config, time(), &mut api, &|| true).unwrap());
    assert_eq!(api.prepares, 0);
    assert_eq!(fs::read(root.path().join(FILE)).unwrap(), original);
    for round in 0..5 {
        process(
            root.path(),
            &config,
            time() + chrono::Duration::seconds(round * 61),
            &mut api,
            &|| false,
        )
        .unwrap();
    }
    assert_eq!(api.prepares, 3);
    assert_eq!(api.creates, 0);
    assert_eq!(api.finds, 0);
    let entry = &read(&delivery).unwrap().entries[0];
    assert_eq!(entry.status, Status::Pending);
    assert_eq!(entry.attempts, 3);
    fs::write(root.path().join(FILE), b"{broken").unwrap();
    assert!(read(&delivery).is_err());
    assert!(enqueue(&delivery, &config.identity().unwrap(), input(), time()).is_err());
    assert_eq!(fs::read(root.path().join(FILE)).unwrap(), b"{broken");
}

#[test]
fn concurrent_workers_send_one_creation_and_validate_remote_contracts() {
    let (root, delivery, config) = fixture();
    enqueue(&delivery, &config.identity().unwrap(), input(), time()).unwrap();
    struct Concurrent {
        creates: Arc<AtomicUsize>,
    }
    impl Backend for Concurrent {
        fn prepare(&mut self, _: &Input) -> Result<String, String> {
            std::thread::sleep(std::time::Duration::from_millis(80));
            Ok(TYPE.into())
        }
        fn create(&mut self, _: &Input, _: &str, _: &str) -> Result<(), String> {
            self.creates.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn find(&mut self, _: &Input, _: &str, _: Option<&str>) -> Result<Option<String>, String> {
            Ok(Some(TASK.into()))
        }
    }
    let creates = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(2));
    std::thread::scope(|scope| {
        for _ in 0..2 {
            let count = creates.clone();
            let barrier = barrier.clone();
            let config = &config;
            let root = root.path();
            scope.spawn(move || {
                barrier.wait();
                process(
                    root,
                    config,
                    time(),
                    &mut Concurrent { creates: count },
                    &|| false,
                )
                .unwrap();
            });
        }
    });
    assert_eq!(creates.load(Ordering::SeqCst), 1);
    let row = serde_json::json!({"id":TASK,"projectId":PROJECT,"parentTaskId":PARENT,"executorId":TYPE,"content":"fixture","isDone":false,"isArchived":false,"note":"marker"});
    let parsed: RemoteTask = serde_json::from_value(row).unwrap();
    assert_eq!(parsed.task_id, TASK);
    let mut changed = config;
    changed.source_project = TYPE.into();
    assert!(check_binding(root.path(), &changed).is_err());
}

#[test]
fn submission_parent_required_fields_and_ambiguous_receipts_fail_closed() {
    let remote = |id: &str, project: &str, parent: &str, user: &str, archived: bool, done: bool| {
        RemoteTask {
            task_id: id.into(),
            project_id: project.into(),
            parent_task_id: Some(parent.into()),
            executor_id: Some(user.into()),
            content: "fixture".into(),
            is_archived: archived,
            is_done: done,
            note: Some("<!-- marker -->".into()),
        }
    };
    assert!(
        validate_parent(
            &[remote(PARENT, PROJECT, PARENT, TYPE, false, false)],
            PARENT,
            PROJECT
        )
        .is_ok()
    );
    for row in [
        remote(PARENT, TYPE, PARENT, TYPE, false, false),
        remote(PARENT, PROJECT, PARENT, TYPE, true, false),
        remote(PARENT, PROJECT, PARENT, TYPE, false, true),
        remote(TASK, PROJECT, PARENT, TYPE, false, false),
    ] {
        assert!(validate_parent(&[row], PARENT, PROJECT).is_err());
    }
    assert!(validate_parent(&[], PARENT, PROJECT).is_err());
    let kind = TaskType {
        id: TYPE.into(),
        name: "缺陷".into(),
        required: vec!["note".into()],
    };
    let mut request = input();
    request.note.clear();
    assert!(validate_required(&kind, &request).is_err());
    assert!(validate_required(&kind, &input()).is_ok());
    let unsupported = TaskType {
        required: vec!["dueDate".into()],
        ..kind
    };
    assert!(validate_required(&unsupported, &input()).is_err());
    assert_eq!(
        match_receipt(&[], &input(), "<!-- marker -->", PROJECT, TYPE).unwrap(),
        None
    );
    assert_eq!(
        match_receipt(
            &[remote(TASK, PROJECT, PARENT, TYPE, false, false)],
            &input(),
            "<!-- marker -->",
            PROJECT,
            TYPE
        )
        .unwrap()
        .as_deref(),
        Some(TASK)
    );
    assert!(
        match_receipt(
            &[remote(TASK, PROJECT, PARENT, PARENT, false, false)],
            &input(),
            "<!-- marker -->",
            PROJECT,
            TYPE
        )
        .is_err()
    );
    assert!(
        match_receipt(
            &[
                remote(TASK, PROJECT, PARENT, TYPE, false, false),
                remote(TYPE, PROJECT, PARENT, TYPE, false, false)
            ],
            &input(),
            "<!-- marker -->",
            PROJECT,
            TYPE
        )
        .is_err()
    );
}

#[test]
fn creation_intent_keeps_account_across_restart_and_clock_rollback() {
    struct SwitchingAccount {
        account: &'static str,
        creates: usize,
    }
    impl Backend for SwitchingAccount {
        fn prepare(&mut self, _: &Input) -> Result<String, String> {
            Ok(TYPE.into())
        }
        fn create(&mut self, _: &Input, _: &str, executor: &str) -> Result<(), String> {
            check_executor(Some(executor), self.account)?;
            self.creates += 1;
            Ok(())
        }
        fn find(
            &mut self,
            _: &Input,
            _: &str,
            executor: Option<&str>,
        ) -> Result<Option<String>, String> {
            check_executor(executor, self.account)?;
            Ok(Some(TASK.into()))
        }
    }
    let (root, delivery, config) = fixture();
    let binding = config.identity().unwrap();
    let created = time() + chrono::Duration::minutes(5);
    enqueue(&delivery, &binding, input(), created).unwrap();
    let mut api = SwitchingAccount {
        account: PARENT,
        creates: 0,
    };
    process(root.path(), &config, time(), &mut api, &|| false).unwrap();
    let entry = &read(&delivery).unwrap().entries[0];
    assert_eq!(entry.status, Status::Uncertain);
    assert_eq!(entry.executor_id.as_deref(), Some(TYPE));
    assert_eq!(entry.updated_at, created);
    assert_eq!(api.creates, 0);

    let restarted = Delivery::default();
    restarted.configure(root.path().into()).unwrap();
    process(
        root.path(),
        &config,
        time() + chrono::Duration::seconds(61),
        &mut api,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        read(&restarted).unwrap().entries[0].status,
        Status::Uncertain
    );
    api.account = TYPE;
    process(
        root.path(),
        &config,
        time() + chrono::Duration::seconds(122),
        &mut api,
        &|| false,
    )
    .unwrap();
    assert_eq!(api.creates, 0);
    assert_eq!(
        read(&restarted).unwrap().entries[0].status,
        Status::Registered
    );
}

#[test]
fn old_outbox_without_executor_remains_readable_and_invalid_receipt_is_rejected() {
    let (root, delivery, config) = fixture();
    let binding = config.identity().unwrap();
    enqueue(&delivery, &binding, input(), time()).unwrap();
    let path = root.path().join(FILE);
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    saved["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("executorId");
    fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert!(read(&delivery).unwrap().entries[0].executor_id.is_none());

    struct InvalidReceipt;
    impl Backend for InvalidReceipt {
        fn prepare(&mut self, _: &Input) -> Result<String, String> {
            Ok(TYPE.into())
        }
        fn create(&mut self, _: &Input, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn find(&mut self, _: &Input, _: &str, _: Option<&str>) -> Result<Option<String>, String> {
            Ok(Some("invalid".into()))
        }
    }
    process(root.path(), &config, time(), &mut InvalidReceipt, &|| false).unwrap();
    let entry = &read(&delivery).unwrap().entries[0];
    assert_eq!(entry.status, Status::Uncertain);
    assert!(entry.task_id.is_none());
}

#[test]
fn legacy_creation_intent_requires_a_known_original_account() {
    assert!(receipt_executor(None, None).is_err());
    assert_eq!(receipt_executor(None, Some(TYPE)).unwrap(), TYPE);
    assert_eq!(receipt_executor(Some(PARENT), Some(TYPE)).unwrap(), PARENT);
    assert!(check_executor(Some(TYPE), PARENT).is_err());
}
