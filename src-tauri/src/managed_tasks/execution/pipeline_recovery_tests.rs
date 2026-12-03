use super::*;

use serde::Serialize;
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};
use tempfile::tempdir;

fn write_json(path: &Path, value: &impl Serialize) {
    install_exact(path, &serde_json::to_vec(value).unwrap()).unwrap();
}

#[test]
fn recovery_includes_worker_omitted_from_report() {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    let (data_path, project_path) = (data.path(), project.path());
    let script = b"assert True\n";
    fs::write(project_path.join("check.py"), script).unwrap();

    let store = SpecStore::at(data_path).unwrap();
    let make_item = |id: &str| WorkItem {
        id: id.into(),
        goal: format!("run {id}"),
        role: "worker".into(),
        depends_on: vec![],
        write_paths: vec![],
        outputs: vec![format!("{id}.txt")],
        criterion_ids: vec!["C1".into()],
    };
    let input = TaskSpecInput {
        request_id: "test".into(),
        title: "Recovery includes every worker".into(),
        goal: "Recover workers missing from a partial report".into(),
        scope: "managed execution".into(),
        criteria: BTreeMap::from([("C1".into(), "check".into())]),
        items: vec![make_item("A"), make_item("B")],
        acceptance: ScriptContract {
            revision: 1,
            checks: vec![ScriptCheck {
                id: "check".into(),
                criterion_ids: vec!["C1".into()],
                assertion: "fixed".into(),
                script: FileReference {
                    path: "check.py".into(),
                    sha256: hash(script),
                },
                dependencies: vec![],
                fixtures: vec![],
                timeout_seconds: 10,
            }],
        },
    };

    let ledger_path = data_path.join("ledger.log");
    let ledger = TaskLedgerState::default();
    ledger.configure(ledger_path.clone()).unwrap();
    let saved = store.save(project_path, input.clone()).unwrap();
    let expected = saved.version();
    let registration = "a".repeat(64);
    store
        .approve(
            project_path,
            &input.request_id,
            &expected,
            &registration,
            None,
        )
        .unwrap();
    let claim = store
        .claim(
            project_path,
            &registration,
            &ledger,
            &ClaimRequest {
                request_id: input.request_id.clone(),
                expected,
                observed_ledger_revision: 0,
                observed_generation: 0,
            },
        )
        .unwrap();
    let (task, generation) = (claim.ticket.task_id.clone(), claim.ticket.generation);
    let plan = observed_occupancy(&ledger)
        .unwrap()
        .active
        .unwrap()
        .plan_reservation
        .unwrap();
    let round_dir = root(&store, &task, generation).join("1");
    fs::create_dir_all(&round_dir).unwrap();
    write_json(
        &round_dir.join("intent.json"),
        &PipelineIntent {
            schema_version: 1,
            ticket: claim.ticket.clone(),
            plan_digest: plan.plan_digest.clone(),
            project_registration_id: registration.clone(),
            round: 1,
            plan: plan.clone(),
        },
    );

    let before = fs::read(&ledger_path).ok();
    let mut attempts = Vec::new();
    for item in ["A", "B"] {
        let identity = dispatch_identity(
            &task,
            generation,
            claim.plan_revision,
            &plan.plan_digest,
            item,
            1,
        );
        let dir = fixed_path(&store, &identity);
        fs::create_dir_all(&dir).unwrap();
        write_json(
            &dir.join("intent.json"),
            &Intent {
                schema_version: 1,
                identity: identity.clone(),
                started_at: timestamp(),
                plan_digest: plan.plan_digest.clone(),
                contract_digest: plan.contract_digest.clone(),
                project_registration_id: registration.clone(),
                expected_outputs: vec![format!("{item}.txt")],
                code: None,
            },
        );
        let process = ProcessIdentity {
            pid: 2147483647,
            executable: "synthetic-process".into(),
            start_token: None,
        };
        write_json(
            &dir.join("process.json"),
            &json!({
                "dispatchId": identity.dispatch_id.clone(),
                "process": process.clone(),
            }),
        );
        if item == "A" {
            write_json(
                &dir.join("outcome.json"),
                &Outcome {
                    dispatch_id: identity.dispatch_id.clone(),
                    finished_at: timestamp(),
                    exit_code: Some(0),
                    status: AttemptStatus::Failed,
                    diagnostic: Some("fixture".into()),
                    artifacts: vec![],
                    process: Some(process.clone()),
                    patch: None,
                },
            );
            attempts.push(read_attempt_inner(&dir, &identity, false).unwrap());
        }
    }
    write_json(
        &round_dir.join("report.json"),
        &PipelineView {
            task_id: task.clone(),
            generation,
            plan_revision: claim.plan_revision,
            round: 1,
            status: "blocked".into(),
            attempts,
            candidate_commit: None,
            candidate_digest: None,
            acceptance: None,
            diagnostic: Some("partial".into()),
        },
    );

    let result = recovery_status(&store, &claim).unwrap();
    assert!(!result.recoverable);
    assert_eq!(result.assessment.items.len(), 2);
    // B's recorded process is observably exited, but no outcome exists.
    let b = result
        .assessment
        .items
        .iter()
        .find(|item| item.item_id.starts_with('B'))
        .expect("worker B");
    assert!(!b.terminal_exit);
    assert!(format!("{:?}", b.observation).contains("Exited"));
    assert_eq!(before, fs::read(&ledger_path).ok());
}
