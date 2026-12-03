use super::*;
use std::path::PathBuf;

const IMPOSSIBLE_PID: u32 = 2_147_483_647;

fn plan_reservation() -> PlanReservation {
    PlanReservation {
        schema_version: 1,
        spec_request_id: "request".to_owned(),
        plan_revision: 1,
        plan_digest: "a".repeat(64),
        project_registration_id: "b".repeat(64),
        contract_revision: 1,
        contract_digest: "c".repeat(64),
        observed_ledger_revision: 0,
        initial_item_ids: vec!["work".to_owned()],
        base_commit: None,
    }
}

fn impossible_owner(nonce: u32) -> String {
    format!("{IMPOSSIBLE_PID}-{nonce}")
}

fn live_owner(nonce: u32) -> String {
    format!("{}-{nonce}", std::process::id())
}

struct Fixture {
    _temp: tempfile::TempDir,
    path: PathBuf,
    ledger: Ledger,
    ticket: ManagedClaimTicket,
    generation: u64,
    revision: u64,
}

fn fixture(owner: &str) -> Fixture {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("fixture").join("ledger.log");
    std::fs::create_dir_all(path.parent().expect("fixture parent")).expect("fixture dir");
    let ledger = Ledger::at(&path).expect("open ledger");
    ledger.initialize().expect("initialize ledger");
    let task_id = crate::managed_tasks::task_identity("project", "request");
    let claimed = ledger
        .claim_plan(&task_id, "project", owner, 0, plan_reservation())
        .expect("claim plan");
    let running = ledger
        .set_phase(
            owner,
            &task_id,
            claimed.generation,
            claimed.revision,
            Phase::Running,
        )
        .expect("set running");
    Fixture {
        _temp: temp,
        path,
        ledger,
        ticket: ManagedClaimTicket {
            task_id: task_id.clone(),
            generation: running.generation,
            ledger_revision: running.revision,
        },
        generation: running.generation,
        revision: running.revision,
    }
}

#[test]
fn reclaim_preserves_plan_and_generation_and_bumps_revision() {
    let fx = fixture(&impossible_owner(1));
    let new_owner = live_owner(2);
    let reclaimed = fx
        .ledger
        .reclaim_terminal_plan(&new_owner, &fx.ticket)
        .expect("dead owner is reclaimable");

    let active = reclaimed
        .active
        .as_ref()
        .expect("reclaim activates the task");
    assert_eq!(active.plan_reservation.as_ref(), Some(&plan_reservation()));
    assert_eq!(active.owner_id, new_owner);
    assert_eq!(active.phase, Phase::WaitingInput);
    assert_eq!(reclaimed.generation, fx.generation);
    assert_eq!(reclaimed.revision, fx.revision + 1);

    let reopened = Ledger::at(&fx.path).expect("reopen ledger");
    assert_eq!(
        fx.ledger.history_snapshot().expect("history"),
        reopened.history_snapshot().expect("history")
    );

    assert!(fx.ledger.release_managed_run(&fx.ticket).is_err());
    let mut new_ticket = fx.ticket.clone();
    new_ticket.ledger_revision = reclaimed.revision;
    fx.ledger
        .release_managed_run(&new_ticket)
        .expect("new ticket releases");
}

#[test]
fn reclaim_refuses_live_owner_and_leaves_log_untouched() {
    let fx = fixture(&live_owner(1));
    let claimant = impossible_owner(2);
    let before = std::fs::read(&fx.path).expect("ledger bytes");
    match fx.ledger.reclaim_terminal_plan(&claimant, &fx.ticket) {
        Ok(_) => panic!("live owner must not be reclaimed"),
        Err(error) => assert!(matches!(error, LedgerError::RecoveryRequired)),
    }
    let after = std::fs::read(&fx.path).expect("ledger bytes");
    assert_eq!(before, after);
}

#[test]
fn stale_ticket_and_manual_task_claims_are_rejected() {
    let old_owner = impossible_owner(1);
    let fx = fixture(&old_owner);
    let new_owner = live_owner(2);
    fx.ledger
        .reclaim_terminal_plan(&new_owner, &fx.ticket)
        .expect("first reclaim");

    assert!(
        fx.ledger
            .reclaim_terminal_plan(&live_owner(3), &fx.ticket)
            .is_err(),
        "stale ticket revision must not reclaim twice"
    );
    assert!(
        fx.ledger.claim("manual", "project", &old_owner).is_err(),
        "manual claim must not fork a new recovery"
    );

    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("manual").join("ledger.log");
    std::fs::create_dir_all(path.parent().expect("manual parent")).expect("manual dir");
    let manual_ledger = Ledger::at(&path).expect("open manual ledger");
    manual_ledger
        .initialize()
        .expect("initialize manual ledger");
    let manual_owner = impossible_owner(4);
    let claimed = manual_ledger
        .claim("manual", "project", &manual_owner)
        .expect("manual claim");
    let running = manual_ledger
        .set_phase(
            &manual_owner,
            "manual",
            claimed.generation,
            claimed.revision,
            Phase::Running,
        )
        .expect("manual running");
    let manual_ticket = ManagedClaimTicket {
        task_id: "manual".to_owned(),
        generation: running.generation,
        ledger_revision: running.revision,
    };
    assert!(
        manual_ledger
            .reclaim_terminal_plan(&live_owner(5), &manual_ticket)
            .is_err(),
        "ordinary manual task must not be reclaimed as a plan run"
    );
}
