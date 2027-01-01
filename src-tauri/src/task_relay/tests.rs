use super::cli::resolve_native;
use super::protocol::{parse, prompt, stop_evidence};
use super::recovery::{
    FailureRecoveryMode, active_snapshot_for_ticket_with_retry_observer, phase,
    phase_with_retry_observer, recover_after_failure,
    resume_recorded_after_recovery_with_binaries,
};
use super::runner::{
    ensure_stop_request, run_observed, run_observed_with_start,
    run_recorded_with_control_with_binaries, run_with,
};
use super::team::{finish_failed_team_run, run_team_with_binary, team_next_step};
use super::*;
use crate::data_mcp::QueryEvidence;
use crate::task_document::{AttemptEvent, AttemptState, DiagnosticReportInput, DocumentStore};
use crate::task_ledger::{Ledger, Phase};
use crate::task_process::{self, ProcessControl, ProcessError, ProcessSpec};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
static NEXT: AtomicU64 = AtomicU64::new(0);
fn fixture() -> (Ledger, Ticket, Plan, [PathBuf; 2]) {
    let cwd = std::env::temp_dir().canonicalize().unwrap();
    let id = format!(
        "relay-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let ledger = Ledger::at(&cwd.join(format!("{id}.log"))).unwrap();
    ledger.initialize().unwrap();
    let state = ledger.claim(&id, &cwd.to_string_lossy(), "owner").unwrap();
    let ticket = Ticket {
        task_id: id,
        project_id: cwd.to_string_lossy().into_owned(),
        owner_id: "owner".into(),
        generation: state.generation,
        revision: state.revision,
    };
    let plan = Plan {
        project_dir: cwd,
        goal: "检查提供的本地材料".into(),
        worker: Cli::Claude,
        reviewer: Cli::Codex,
        timeout: Duration::from_secs(5),
    };
    let binaries = [PathBuf::from("claude.exe"), PathBuf::from("codex.exe")];
    (ledger, ticket, plan, binaries)
}

#[test]
fn role_prompt_loads_project_context_and_rejects_a_non_regular_file() {
    let (_ledger, ticket, mut plan, _) = fixture();
    let root = std::env::temp_dir().join(format!(
        "agentterm-role-prompt-{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("SOUL.md"), "只做只读评审").unwrap();
    std::fs::write(root.join("MEMORY.md"), "项目边界说明").unwrap();
    plan.project_dir = root;

    let rendered = prompt(&ticket, &plan, Role::Reviewer, "review-1", None).unwrap();
    assert!(rendered.contains("\"只做只读评审\""));
    assert!(rendered.contains("\"项目边界说明\""));

    let invalid_root = std::env::temp_dir().join(format!(
        "agentterm-role-prompt-invalid-{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(invalid_root.join("SOUL.md")).unwrap();
    plan.project_dir = invalid_root;
    assert_eq!(
        prompt(&ticket, &plan, Role::Reviewer, "review-2", None).unwrap_err(),
        RelayError::InvalidPlan
    );
}
fn native_fixture() -> PathBuf {
    static BINARY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BINARY.get_or_init(|| {
        let name = format!("agentterm-native-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let source = std::env::temp_dir().join(format!("{name}.rs"));
        let binary = source.with_extension(if cfg!(windows) {"exe"} else {"bin"});
        // A small native CLI fixture exercises the actual command, stdin,
        // JSON envelope, process exit and second launch, without an account.
        let code = r#"
use std::io::{Read, Write};
fn main() {
let args:Vec<String> = std::env::args().skip(1).collect();
let claude=args.iter().any(|arg| arg=="--no-session-persistence");
let codex=args.iter().any(|arg| arg=="exec");
assert!(claude || codex);
if claude { assert_eq!(&args[0], "-p"); assert!(args.windows(2).any(|pair| pair == ["--output-format", "json"])); }
if codex { assert!(args.windows(2).any(|pair| pair == ["--sandbox", "read-only"])); assert!(args.iter().any(|arg| arg=="--json")); assert_eq!(args.last().unwrap(), "-"); }
let input=if claude {
    assert!(args.windows(2).any(|pair| pair==["--tools",""]));
    let mut input=String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    input
} else {
    assert_eq!(args.last().unwrap(), "-");
    let mut input=String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    input
};
let report=input.rsplit_once("response_contract=").unwrap().1;
let session=if claude {"worker-session"} else {"reviewer-session"};
if claude {
    write!(std::io::stdout(), "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"session_id\":\"{session}\",\"result\":{report:?}}}").unwrap();
} else {
    println!("{{\"type\":\"thread.started\",\"thread_id\":\"{session}\"}}");
    println!("{{\"type\":\"turn.started\"}}");
    println!("{{\"type\":\"item.completed\",\"item\":{{\"id\":\"item_0\",\"type\":\"agent_message\",\"text\":{report:?}}}}}");
    println!("{{\"type\":\"turn.completed\",\"usage\":{{\"input_tokens\":1,\"cached_input_tokens\":0,\"output_tokens\":1}}}}");
}
}
"#;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&source).unwrap();
        use std::io::Write;
        file.write_all(code.as_bytes()).unwrap();
        drop(file);
        let output = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition","2024","--crate-name","agentterm_cli_fixture"])
            .arg(&source).arg("-o").arg(&binary).output().unwrap();
        assert!(output.status.success(), "fixture compile: {}", String::from_utf8_lossy(&output.stderr));
        binary
    }).clone()
}
fn request(spec: &ProcessSpec) -> String {
    if spec.input.is_empty() {
        spec.args.last().unwrap().clone()
    } else {
        String::from_utf8(spec.input.clone()).unwrap()
    }
}
fn response(spec: &ProcessSpec, change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let text = request(spec);
    let mut report: serde_json::Value =
        serde_json::from_str(text.split("response_contract=").nth(1).unwrap()).unwrap();
    change(&mut report);
    let session = format!("fresh-{}", report["dispatch_id"]);
    response_with_session(spec, &report, &session)
}

fn response_with_session(spec: &ProcessSpec, report: &serde_json::Value, session: &str) -> Vec<u8> {
    use serde_json::json;
    if spec.args.iter().any(|arg| arg == "--json") {
        [
            json!({"type":"thread.started","thread_id":session}),
            json!({"type":"turn.started"}),
            json!({"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":report.to_string()}}),
            json!({"type":"turn.completed","usage":{"input_tokens":1,"cached_input_tokens":0,"output_tokens":1}}),
        ]
        .iter()
        .map(serde_json::Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        .into_bytes()
    } else {
        serde_json::to_vec(&json!({
            "type":"result", "subtype":"success", "is_error":false,
            "result":report.to_string(), "session_id":session
        }))
        .unwrap()
    }
}
#[test]
fn two_adapters_receive_input_and_relay_only_after_return() {
    let (ledger, ticket, plan, binaries) = fixture();
    let mut calls = 0;
    let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        calls += 1;
        let state = ledger.snapshot().unwrap();
        assert_eq!(
            state.active.unwrap().phase,
            if calls == 1 {
                Phase::Running
            } else {
                Phase::Verifying
            }
        );
        assert_eq!(spec.binary, binaries[calls - 1]);
        if calls == 1 {
            assert!(!spec.input.is_empty());
            assert!(spec.args.contains(&"--no-session-persistence".into()));
        } else {
            assert!(!spec.input.is_empty());
            assert!(request(&spec).contains("worker_report={"));
        }
        Ok(response(&spec, |_| {}))
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert!(outcome.issue.is_none());
    assert_eq!(outcome.reviewer.unwrap().status, ReportStatus::Pass);
    assert_eq!(outcome.snapshot.active.unwrap().phase, Phase::WaitingInput);
    assert!(ledger.claim("other", "other", "other").is_err());
    assert!(
        ledger
            .cancel_reservation(
                "owner",
                &ticket.task_id,
                ticket.generation,
                ledger.snapshot().unwrap().revision
            )
            .is_err()
    );
}

#[test]
fn codex_reviewer_requires_a_complete_bound_turn() {
    for failure in [
        "missing-completion",
        "failed-turn",
        "late-event",
        "wrong-thread",
    ] {
        let (ledger, ticket, plan, binaries) = fixture();
        let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
            let bytes = response(&spec, |_| {});
            if !spec.args.iter().any(|arg| arg == "--json") {
                return Ok(bytes);
            }
            let stream = String::from_utf8(bytes).unwrap();
            let (prefix, _) = stream.rsplit_once('\n').unwrap();
            let invalid = match failure {
                "missing-completion" => prefix.to_owned(),
                "failed-turn" => format!("{prefix}\n{{\"type\":\"turn.failed\"}}"),
                "late-event" => format!("{stream}\n{{\"type\":\"turn.started\"}}"),
                "wrong-thread" => stream.replace("thread_id", "other_id"),
                _ => unreachable!(),
            };
            Ok(invalid.into_bytes())
        })
        .unwrap();
        assert!(matches!(
            outcome.issue,
            Some(RelayError::UnverifiedCodexEnvelope(_))
        ));
        assert!(outcome.reviewer.is_none());
        assert_eq!(
            outcome.snapshot.active.unwrap().phase,
            Phase::RecoveryRequired
        );
    }
}
#[test]
fn both_adapter_protocols_relay_through_real_native_processes() {
    let (ledger, ticket, plan, _) = fixture();
    let binary = native_fixture();
    let outcome = run_with(
        &ledger,
        &ticket,
        &plan,
        &[binary.clone(), binary],
        task_process::run,
    )
    .unwrap();
    assert_eq!(outcome.issue, None);
    assert_eq!(outcome.worker.unwrap().status, ReportStatus::Ready);
    assert_eq!(outcome.reviewer.unwrap().status, ReportStatus::Pass);
    assert_eq!(outcome.snapshot.active.unwrap().phase, Phase::WaitingInput);
}
#[test]
fn missing_cli_is_explicit_for_each_adapter() {
    for cli in [Cli::Claude, Cli::Codex] {
        assert_eq!(cli.resolve_in(&[]), Err(RelayError::CliUnavailable));
    }
}
#[test]
fn plain_success_text_cannot_start_reviewer() {
    let (ledger, ticket, plan, binaries) = fixture();
    let mut calls = 0;
    let outcome = run_with(&ledger, &ticket, &plan, &binaries, |_, _| {
        calls += 1;
        Ok(b"done".to_vec())
    })
    .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(outcome.issue, Some(RelayError::UnverifiedReport));
    assert_eq!(
        outcome.snapshot.active.unwrap().phase,
        Phase::RecoveryRequired
    );
}
#[test]
fn all_process_failures_preserve_occupancy_and_stop_relay() {
    for error in [
        ProcessError::Start,
        ProcessError::Timeout,
        ProcessError::OutputLimit,
        ProcessError::NonZero,
        ProcessError::StopUnconfirmed,
        ProcessError::Descendants,
        ProcessError::Input,
        ProcessError::OutputRead,
    ] {
        let (ledger, ticket, plan, binaries) = fixture();
        let mut calls = 0;
        let outcome = run_with(&ledger, &ticket, &plan, &binaries, |_, _| {
            calls += 1;
            Err(error)
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(outcome.issue, Some(RelayError::Process(error)));
        assert_eq!(
            outcome.snapshot.active.unwrap().phase,
            Phase::RecoveryRequired
        );
    }
}
#[test]
fn wrong_identity_role_status_and_unknown_fields_are_rejected() {
    for (key, value) in [
        ("task_id", serde_json::json!("wrong")),
        ("generation", serde_json::json!(99)),
        ("dispatch_id", serde_json::json!("old")),
        ("role", serde_json::json!("reviewer")),
        ("status", serde_json::json!("pass")),
        ("version", serde_json::json!(2)),
        ("approved", serde_json::json!(true)),
        ("summary", serde_json::json!("")),
    ] {
        let (ledger, ticket, plan, binaries) = fixture();
        let mut calls = 0;
        let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
            calls += 1;
            Ok(response(&spec, |report| report[key] = value.clone()))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(outcome.issue, Some(RelayError::UnverifiedReport));
    }
}
#[test]
fn blocked_worker_does_not_start_review() {
    let (ledger, ticket, plan, binaries) = fixture();
    let mut calls = 0;
    let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        calls += 1;
        Ok(response(&spec, |report| {
            report["status"] = serde_json::json!("blocked")
        }))
    })
    .unwrap();
    assert_eq!(calls, 1);
    assert!(outcome.reviewer.is_none());
    assert_eq!(outcome.snapshot.active.unwrap().phase, Phase::WaitingInput);
}
#[test]
fn duplicate_and_stale_tickets_never_start_again() {
    let (ledger, ticket, plan, binaries) = fixture();
    run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        Ok(response(&spec, |_| {}))
    })
    .unwrap();
    assert!(matches!(
        run_with(&ledger, &ticket, &plan, &binaries, |_, _| panic!(
            "duplicate launch"
        )),
        Err(RelayError::Stale)
    ));
}
#[test]
fn wrong_project_or_owner_never_launches() {
    for wrong_owner in [true, false] {
        let (ledger, mut ticket, mut plan, binaries) = fixture();
        if wrong_owner {
            ticket.owner_id = "previous-process".into();
        } else {
            plan.project_dir = std::env::current_dir().unwrap();
        }
        assert!(
            run_with(&ledger, &ticket, &plan, &binaries, |_, _| panic!(
                "invalid launch"
            ))
            .is_err()
        );
    }
}
#[test]
fn reused_session_cannot_be_independent_review() {
    let (ledger, ticket, plan, binaries) = fixture();
    let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        let text = request(&spec);
        let report =
            serde_json::from_str(text.split("response_contract=").nth(1).unwrap()).unwrap();
        Ok(response_with_session(&spec, &report, "same-session"))
    })
    .unwrap();
    assert_eq!(outcome.issue, Some(RelayError::ReusedSession));
    assert!(outcome.reviewer.is_none());
}
#[test]
fn failed_review_is_retained_without_releasing() {
    let (ledger, ticket, plan, binaries) = fixture();
    let outcome = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        Ok(response(&spec, |report| {
            if report["role"] == "reviewer" {
                report["status"] = serde_json::json!("fail");
            }
        }))
    })
    .unwrap();
    assert_eq!(outcome.reviewer.unwrap().status, ReportStatus::Fail);
    assert_eq!(outcome.snapshot.active.unwrap().phase, Phase::WaitingInput);
}
#[test]
fn simultaneous_dispatches_start_only_one_relay() {
    let (ledger, ticket, plan, binaries) = fixture();
    let calls = AtomicU64::new(0);
    let barrier = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for _ in 0..4 {
            threads.push(scope.spawn(|| {
                barrier.wait();
                run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(response(&spec, |_| {}))
                })
            }));
        }
        let successes = threads
            .into_iter()
            .map(|thread| usize::from(thread.join().unwrap().is_ok()))
            .sum::<usize>();
        assert_eq!(successes, 1);
    });
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}
#[test]
fn changed_ledger_blocks_next_launch() {
    let (ledger, ticket, plan, binaries) = fixture();
    let mut calls = 0;
    let result = run_with(&ledger, &ticket, &plan, &binaries, |spec, _| {
        calls += 1;
        let current = ledger.snapshot().unwrap();
        ledger
            .set_phase(
                &ticket.owner_id,
                &ticket.task_id,
                ticket.generation,
                current.revision,
                Phase::WaitingApproval,
            )
            .unwrap();
        Ok(response(&spec, |_| {}))
    });
    assert_eq!(calls, 1);
    assert!(matches!(result, Err(RelayError::Ledger(_))));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::WaitingApproval
    );
}

#[test]
fn relay_phase_ignores_other_slot_revision_and_rejects_same_slot_pausing() {
    let (ledger, ticket, _, _) = fixture();
    ledger
        .set_max_active_main_tasks(ticket.revision, 2)
        .unwrap();
    let other = ledger
        .claim("other-task", "project-other", "owner-other")
        .unwrap();
    let current = ledger
        .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
        .unwrap();
    let other_running = ledger
        .set_phase_exact(
            "project-other",
            "owner-other",
            "other-task",
            other.generation,
            current.revision,
            Phase::Running,
        )
        .unwrap();

    let running = phase(&ledger, &ticket, &current, Phase::Running).unwrap();
    assert_eq!(running.revision, other_running.revision + 1);
    assert_eq!(running.active.unwrap().phase, Phase::Running);

    let before_pausing = ledger
        .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
        .unwrap();
    let paused = ledger
        .set_phase_exact(
            &ticket.project_id,
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            before_pausing.revision,
            Phase::Pausing,
        )
        .unwrap();
    assert!(matches!(
        phase(&ledger, &ticket, &before_pausing, Phase::Verifying),
        Err(RelayError::Ledger(_))
    ));
    let still_paused = ledger
        .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
        .unwrap();
    assert_eq!(still_paused.revision, paused.revision);
    assert_eq!(still_paused.active.as_ref().unwrap().phase, Phase::Pausing);

    let recovered = phase(&ledger, &ticket, &still_paused, Phase::RecoveryRequired).unwrap();
    assert_eq!(recovered.active.unwrap().phase, Phase::RecoveryRequired);
    assert_eq!(
        ledger
            .active_snapshot_exact("project-other", "other-task", other.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::Running
    );
}

#[test]
fn running_phase_retries_five_lock_conflicts_without_triggering_recovery() {
    let cwd = std::env::temp_dir().canonicalize().unwrap();
    let task_id = format!(
        "relay-lock-retry-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let ledger_path = cwd.join(format!("{task_id}.log"));
    let ledger = Ledger::at(&ledger_path).unwrap();
    ledger.initialize().unwrap();
    let project_id = cwd.to_string_lossy().into_owned();
    let claimed = ledger.claim(&task_id, &project_id, "owner").unwrap();
    let ticket = Ticket {
        task_id: task_id.clone(),
        project_id: project_id.clone(),
        owner_id: "owner".into(),
        generation: claimed.generation,
        revision: claimed.revision,
    };
    let initial = ledger
        .active_snapshot_exact(&project_id, &task_id, ticket.generation)
        .unwrap();
    let running = phase(&ledger, &ticket, &initial, Phase::Running).unwrap();

    let mut guard_path = ledger_path.as_os_str().to_os_string();
    guard_path.push(".lock");
    let guard_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(guard_path)
        .unwrap();
    guard_file.try_lock().unwrap();
    let (conflict_tx, conflict_rx) = std::sync::mpsc::channel();
    let (ack_tx, ack_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let mut guard_file = Some(guard_file);
        for conflict in 0..5 {
            if conflict_rx.recv().is_err() {
                break;
            }
            if conflict == 4 {
                guard_file.take();
            }
            ack_tx.send(()).unwrap();
        }
        drop(guard_file);
    });
    let conflicts = std::sync::Arc::new(AtomicU64::new(0));
    let observed_conflicts = conflicts.clone();
    let advanced =
        phase_with_retry_observer(&ledger, &ticket, &running, Phase::Running, move || {
            observed_conflicts.fetch_add(1, Ordering::Relaxed);
            conflict_tx.send(()).unwrap();
            ack_rx.recv().unwrap();
        });
    holder.join().unwrap();

    let advanced = finish_failed_team_run(&ledger, &ticket, advanced.map(|_| ()));
    assert!(advanced.is_ok(), "{advanced:?}");
    assert_eq!(conflicts.load(Ordering::Relaxed), 5);
    assert_eq!(
        ledger
            .active_snapshot_exact(&project_id, &task_id, ticket.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::Running
    );
}

#[test]
fn active_snapshot_retries_five_lock_conflicts_and_does_not_retry_stale() {
    let cwd = std::env::temp_dir().canonicalize().unwrap();
    let task_id = format!(
        "relay-snapshot-lock-retry-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let ledger_path = cwd.join(format!("{task_id}.log"));
    let ledger = Ledger::at(&ledger_path).unwrap();
    ledger.initialize().unwrap();
    let project_id = cwd.to_string_lossy().into_owned();
    let claimed = ledger.claim(&task_id, &project_id, "owner").unwrap();
    let ticket = Ticket {
        task_id: task_id.clone(),
        project_id: project_id.clone(),
        owner_id: "owner".into(),
        generation: claimed.generation,
        revision: claimed.revision,
    };

    let mut guard_path = ledger_path.as_os_str().to_os_string();
    guard_path.push(".lock");
    let guard_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(guard_path)
        .unwrap();
    guard_file.try_lock().unwrap();
    let (conflict_tx, conflict_rx) = std::sync::mpsc::channel();
    let (ack_tx, ack_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let mut guard_file = Some(guard_file);
        for conflict in 0..5 {
            if conflict_rx.recv().is_err() {
                break;
            }
            if conflict == 4 {
                guard_file.take();
            }
            ack_tx.send(()).unwrap();
        }
        drop(guard_file);
    });
    let conflicts = std::sync::Arc::new(AtomicU64::new(0));
    let observed_conflicts = conflicts.clone();
    let snapshot = active_snapshot_for_ticket_with_retry_observer(&ledger, &ticket, move || {
        observed_conflicts.fetch_add(1, Ordering::Relaxed);
        conflict_tx.send(()).unwrap();
        ack_rx.recv().unwrap();
    });
    holder.join().unwrap();

    let snapshot = snapshot.unwrap_or_else(|error| panic!("读取应成功：{error:?}"));
    assert_eq!(conflicts.load(Ordering::Relaxed), 5);
    assert_eq!(snapshot.active.unwrap().task_id, task_id);

    let stale_ticket = Ticket {
        task_id: ticket.task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: ticket.owner_id.clone(),
        generation: ticket.generation + 1,
        revision: ticket.revision,
    };
    let mut stale_retries = 0;
    let stale = active_snapshot_for_ticket_with_retry_observer(
        &ledger,
        &stale_ticket,
        || stale_retries += 1,
    );
    assert!(matches!(stale, Err(RelayError::Stale)));
    assert_eq!(stale_retries, 0);
}

#[test]
fn active_failure_recovery_ignores_other_slot_revision() {
    let (ledger, ticket, _, _) = fixture();
    ledger
        .set_max_active_main_tasks(ticket.revision, 2)
        .unwrap();
    let other = ledger
        .claim("other-task", "project-other", "owner-other")
        .unwrap();
    let initial = ledger
        .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
        .unwrap();
    let running = phase(&ledger, &ticket, &initial, Phase::Running).unwrap();
    ledger
        .set_phase_exact(
            "project-other",
            "owner-other",
            "other-task",
            other.generation,
            running.revision,
            Phase::Running,
        )
        .unwrap();

    recover_after_failure(&ledger, &ticket, FailureRecoveryMode::ActiveDispatch).unwrap();

    assert_eq!(
        ledger
            .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::RecoveryRequired
    );
    assert_eq!(
        ledger
            .active_snapshot_exact("project-other", "other-task", other.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::Running
    );
}

#[test]
fn stop_racing_with_handoff_or_final_report_keeps_task_recoverable() {
    for stop_after in ["worker", "reviewer"] {
        let (ledger, ticket, plan, binaries) = fixture();
        let mut launches = 0;
        let result = run_observed(
            &ledger,
            &ticket,
            &plan,
            &binaries,
            |spec, _| {
                launches += 1;
                Ok(response(&spec, |_| {}))
            },
            |event| {
                if event.step_id == stop_after && event.state == AttemptState::Reported {
                    let current = ledger.snapshot().unwrap();
                    ledger
                        .set_phase(
                            &ticket.owner_id,
                            &ticket.task_id,
                            ticket.generation,
                            current.revision,
                            Phase::Pausing,
                        )
                        .unwrap();
                }
                Ok(())
            },
        );
        assert!(matches!(result, Err(RelayError::Ledger(_))));
        assert_eq!(launches, if stop_after == "worker" { 1 } else { 2 });
        let current = ledger.snapshot().unwrap();
        assert_eq!(current.generation, ticket.generation);
        let active = current.active.unwrap();
        assert_eq!(active.task_id, ticket.task_id);
        assert_eq!(active.phase, Phase::RecoveryRequired, "{stop_after}");
    }
}
#[test]
fn late_failure_cleanup_cannot_overwrite_a_new_dispatch_or_owner() {
    let (ledger, ticket, _, _) = fixture();
    let last = ledger
        .set_phase(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.revision,
            Phase::Running,
        )
        .unwrap();
    let recovery = ledger
        .set_phase(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            last.revision,
            Phase::RecoveryRequired,
        )
        .unwrap();
    let resumed = ledger
        .resume_after_recovery(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            recovery.revision,
        )
        .unwrap();
    let new_dispatch = ledger
        .set_phase(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            resumed.revision,
            Phase::Running,
        )
        .unwrap();
    recover_after_failure(
        &ledger,
        &ticket,
        FailureRecoveryMode::DelayedCleanup { last: last.clone() },
    )
    .unwrap();
    assert_eq!(ledger.snapshot().unwrap(), new_dispatch);

    let wrong_owner = Ticket {
        owner_id: "another-owner".into(),
        ..ticket
    };
    recover_after_failure(
        &ledger,
        &wrong_owner,
        FailureRecoveryMode::DelayedCleanup {
            last: new_dispatch.clone(),
        },
    )
    .unwrap();
    assert_eq!(ledger.snapshot().unwrap(), new_dispatch);
}

#[test]
fn persisted_reports_are_readable_and_storage_failure_blocks_handoff() {
    let (ledger, ticket, plan, binaries) = fixture();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    let outcome = run_observed(
        &ledger,
        &ticket,
        &plan,
        &binaries,
        |spec, _| Ok(response(&spec, |_| {})),
        |event| {
            store
                .record(event)
                .map(|_| ())
                .map_err(RelayError::Document)
        },
    )
    .unwrap();
    assert!(outcome.issue.is_none());
    let saved = store.snapshot().unwrap();
    assert_eq!(saved.events.len(), 4);
    assert_eq!(saved.events[3].step_id, "reviewer");
    assert_eq!(saved.events[3].state, AttemptState::Reported);

    let (ledger, ticket, plan, binaries) = fixture();
    let mut launches = 0;
    let result = run_observed(
        &ledger,
        &ticket,
        &plan,
        &binaries,
        |spec, _| {
            launches += 1;
            Ok(response(&spec, |_| {}))
        },
        |event| {
            if event.state == AttemptState::Reported {
                Err(RelayError::Document("disk unavailable".into()))
            } else {
                Ok(())
            }
        },
    );
    assert!(matches!(result, Err(RelayError::Document(_))));
    assert_eq!(launches, 1);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
}

#[test]
fn recorded_native_launch_persists_identity_before_terminal_result() {
    let (ledger, ticket, plan, _) = fixture();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    let binary = native_fixture();
    let outcome = run_observed_with_start(
        &ledger,
        &ticket,
        &plan,
        &[binary.clone(), binary],
        |spec, timeout, event_id| {
            let mut identity_error = None;
            let result = task_process::run_with_start(spec, timeout, |identity| {
                match store.record_process_identity(event_id, identity) {
                    Ok(_) => true,
                    Err(error) => {
                        identity_error = Some(RelayError::Document(error));
                        false
                    }
                }
            });
            if let Some(error) = identity_error {
                Err(error)
            } else {
                result.map_err(RelayError::Process)
            }
        },
        |event| {
            store
                .record(event)
                .map(|_| ())
                .map_err(RelayError::Document)
        },
    )
    .unwrap();
    assert!(outcome.issue.is_none());
    let saved = store.snapshot().unwrap();
    assert_eq!(saved.events.len(), 4);
    assert!(saved.events[0].process_identity.is_some());
    assert!(saved.events[2].process_identity.is_some());
    assert!(saved.events[1].stop.as_ref().unwrap().confirmed);
    assert!(saved.events[3].stop.as_ref().unwrap().confirmed);
}

#[test]
fn recorded_stop_request_precedes_terminal_unknown_event_and_keeps_occupancy() {
    let (ledger, ticket, plan, _) = fixture();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    let binary = native_fixture();
    let control = ProcessControl::new();
    assert!(control.request_stop());
    assert!(!control.request_stop());

    let outcome = run_recorded_with_control_with_binaries(
        &ledger,
        &ticket,
        &plan,
        &store,
        &[binary.clone(), binary],
        control,
    )
    .unwrap();

    assert_eq!(
        outcome.issue,
        Some(RelayError::Process(ProcessError::StopRequested))
    );
    assert_eq!(
        outcome.snapshot.active.unwrap().phase,
        Phase::RecoveryRequired
    );
    assert!(ledger.claim("other", "other", "other").is_err());

    let saved = store.snapshot().unwrap();
    assert_eq!(saved.events.len(), 2);
    assert_eq!(saved.events[0].step_id, "worker");
    assert_eq!(saved.events[0].state, AttemptState::Running);
    assert!(saved.events[0].process_identity.is_some());
    let start_stop = saved.events[0].stop.as_ref().unwrap();
    assert!(start_stop.requested);
    assert!(!start_stop.confirmed);
    assert_eq!(start_stop.reason, "受管停止请求");
    assert_eq!(saved.events[1].step_id, "worker");
    assert_eq!(saved.events[1].state, AttemptState::Unknown);
    let terminal_stop = saved.events[1].stop.as_ref().unwrap();
    assert!(terminal_stop.requested);
    assert!(terminal_stop.confirmed);
    assert!(terminal_stop.reason.contains("StopRequested"));
    assert_eq!(saved.events[0].sequence + 1, saved.events[1].sequence);
    // A command-originated stop must retain its already recorded reason.
    let mut command_stop = saved.events[0].clone();
    command_stop.id = "1:4:0:start".into();
    command_stop.attempt_id = "1:4:0".into();
    command_stop.sequence = 8;
    command_stop.stop = None;
    store.record(command_stop.clone()).unwrap();
    let before = store
        .record_stop_request(&command_stop.id, "用户请求停止受控派发")
        .unwrap();
    assert!(ensure_stop_request(&store, &command_stop.id));
    assert_eq!(store.snapshot().unwrap(), before);
}

#[test]
fn recovery_assessment_keeps_launch_and_identity_uncertainty_distinct() {
    let (ledger, ticket, plan, _) = fixture();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    let pid = std::process::id();
    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "未记录进程身份".into(),
            process_identity: None,
            stop: None,
            team: None,
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: "1:4:1:start".into(),
            sequence: 8,
            attempt_id: "1:4:1".into(),
            step_id: "reviewer".into(),
            state: AttemptState::Running,
            summary: "身份已记录".into(),
            process_identity: Some(crate::task_document::ProcessIdentity {
                pid,
                executable: std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                start_token: super::task_process::process_start_token(pid),
            }),
            stop: None,
            team: None,
        })
        .unwrap();

    let assessment = assess_recovery(&store.snapshot().unwrap());
    assert_eq!(assessment.len(), 2);
    assert_eq!(
        assessment[0].observation,
        RecoveryObservation::LaunchUncertain
    );
    #[cfg(any(target_os = "linux", windows))]
    assert_eq!(assessment[1].observation, RecoveryObservation::Alive);
    #[cfg(not(any(target_os = "linux", windows)))]
    assert_eq!(assessment[1].observation, RecoveryObservation::Unknown);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::Reserved
    );
}

#[test]
fn explicit_recovery_resume_requires_exit_and_fences_late_report() {
    let (ledger, ticket, plan, _) = fixture();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let exited_pid = child.id();
    child.wait().unwrap();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "旧尝试已停止，等待人工核实".into(),
            process_identity: Some(crate::task_document::ProcessIdentity {
                pid: exited_pid,
                executable: std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                start_token: None,
            }),
            stop: None,
            team: None,
        })
        .unwrap();
    let recovery = ledger
        .set_phase(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.revision,
            Phase::RecoveryRequired,
        )
        .unwrap();
    let binary = native_fixture();
    let outcome = resume_recorded_after_recovery_with_binaries(
        &ledger,
        &ticket.task_id,
        ticket.generation,
        recovery.revision,
        &ticket.owner_id,
        &plan,
        &store,
        &[binary.clone(), binary],
        ProcessControl::new(),
    )
    .unwrap();
    assert!(outcome.issue.is_none());
    assert_eq!(outcome.snapshot.active.unwrap().phase, Phase::WaitingInput);

    let saved = store.snapshot().unwrap();
    assert!(saved.events.iter().any(|event| event.attempt_id == "1:2:0"));
    assert!(saved.events.iter().any(|event| event.attempt_id == "1:4:0"));
    let late_report = serde_json::json!({
        "type": "result",
        "subtype": "success",
        "is_error": false,
        "session_id": "late-old-session",
        "result": serde_json::to_string(&Report {
            version: 1,
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            dispatch_id: "1:2:0".into(),
            role: Role::Worker,
            status: ReportStatus::Ready,
            summary: "旧回报".into(),
        })
        .unwrap(),
    });
    assert!(matches!(
        parse(
            Cli::Claude,
            &serde_json::to_vec(&late_report).unwrap(),
            &ticket,
            Role::Worker,
            "1:4:0",
        ),
        Err(RelayError::UnverifiedReport)
    ));
}

#[test]
fn explicit_recovery_resume_keeps_live_process_occupied() {
    let (ledger, ticket, plan, _) = fixture();
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    let pid = std::process::id();
    store
        .record(AttemptEvent {
            id: "1:2:0:start".into(),
            sequence: 4,
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: AttemptState::Running,
            summary: "仍有活跃进程".into(),
            process_identity: Some(crate::task_document::ProcessIdentity {
                pid,
                executable: std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                start_token: task_process::process_start_token(pid),
            }),
            stop: None,
            team: None,
        })
        .unwrap();
    let recovery = ledger
        .set_phase(
            &ticket.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.revision,
            Phase::RecoveryRequired,
        )
        .unwrap();
    let binary = native_fixture();
    let result = resume_recorded_after_recovery_with_binaries(
        &ledger,
        &ticket.task_id,
        ticket.generation,
        recovery.revision,
        "new-owner",
        &plan,
        &store,
        &[binary.clone(), binary],
        ProcessControl::new(),
    );
    assert!(matches!(result, Err(RelayError::RecoveryNotSafe(_))));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
}

#[test]
fn stop_request_evidence_distinguishes_confirmation() {
    let confirmed = stop_evidence(&RelayError::Process(ProcessError::StopRequested));
    assert!(confirmed.requested);
    assert!(confirmed.confirmed);
    let uncertain = stop_evidence(&RelayError::Process(ProcessError::StopRequestUnconfirmed));
    assert!(uncertain.requested);
    assert!(!uncertain.confirmed);
}
#[test]
fn recovery_reports_an_uninitialized_ledger_without_releasing_the_active_one() {
    let (ledger, ticket, plan, _) = fixture();
    let last = ledger.snapshot().unwrap();
    let path = plan
        .project_dir
        .join(format!("{}-missing.log", ticket.task_id));
    let missing = Ledger::at(&path).unwrap();
    assert!(
        recover_after_failure(
            &missing,
            &ticket,
            FailureRecoveryMode::DelayedCleanup { last: last.clone() },
        )
        .is_err()
    );
    assert_eq!(ledger.snapshot().unwrap(), last);
    assert!(!path.exists());
}

#[test]
fn progress_write_failure_before_spawn_launches_nothing() {
    let (ledger, ticket, plan, binaries) = fixture();
    let result = run_observed(
        &ledger,
        &ticket,
        &plan,
        &binaries,
        |_, _| panic!("must not launch"),
        |_| Err(RelayError::Document("storage failure".into())),
    );
    assert!(matches!(result, Err(RelayError::Document(_))));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
}
#[test]
fn relative_search_entry_stays_bound_when_project_directory_changes() {
    // No global cwd/PATH mutation, new directory, or permanent CLI filename.
    let application_dir = std::env::current_dir().unwrap().canonicalize().unwrap();
    let project_dir = std::env::temp_dir().canonicalize().unwrap();
    assert_ne!(application_dir, project_dir);
    let fixture = native_fixture();
    let name = fixture.file_name().unwrap().to_str().unwrap();
    let local = application_dir.join(name);
    // create_new protects any existing path; ordinary copy avoids a link
    // whose later cleanup could affect another workspace.
    let mut source = std::fs::File::open(&fixture).unwrap();
    let mut destination = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&local)
        .unwrap();
    std::io::copy(&mut source, &mut destination).unwrap();
    drop(destination);
    std::fs::set_permissions(&local, std::fs::metadata(&fixture).unwrap().permissions()).unwrap();
    let resolved = resolve_native(&[name], &[PathBuf::from(".")]).unwrap();
    assert!(resolved.is_absolute());
    assert_eq!(resolved, local.canonicalize().unwrap());
    let (ledger, ticket, plan, _) = self::fixture();
    assert_eq!(plan.project_dir, project_dir);
    let outcome = run_with(
        &ledger,
        &ticket,
        &plan,
        &[resolved.clone(), resolved],
        task_process::run,
    )
    .unwrap();
    assert!(outcome.issue.is_none());
    assert!(outcome.reviewer.is_some());
}

fn team_store(ticket: &Ticket, plan: &Plan) -> DocumentStore {
    let root = plan.project_dir.canonicalize().unwrap();
    let store = DocumentStore::at(&root, &ticket.task_id, ticket.generation).unwrap();
    store
        .create(crate::task_document::TaskPlan {
            task_id: ticket.task_id.clone(),
            generation: ticket.generation,
            project_id: root.to_string_lossy().into_owned(),
            goal: plan.goal.clone(),
            owner: "owner".into(),
            scope: "local".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                crate::task_document::Step {
                    id: "worker".into(),
                    title: "worker".into(),
                    assignee: "worker".into(),
                },
                crate::task_document::Step {
                    id: "reviewer".into(),
                    title: "reviewer".into(),
                    assignee: "reviewer".into(),
                },
            ],
        })
        .unwrap();
    store
}

#[allow(clippy::too_many_arguments)]
fn team_wire(
    task_id: &str,
    generation: u64,
    event_id: &str,
    step: &str,
    status: &str,
    summary: &str,
    assignments: Option<serde_json::Value>,
    session: &str,
) -> Vec<u8> {
    let dispatch = event_id.strip_suffix(":start").unwrap();
    let mut report = serde_json::json!({
        "version": 2,
        "task_id": task_id,
        "generation": generation,
        "dispatch_id": dispatch,
        "step_id": step,
        "status": status,
        "summary": summary,
    });
    if let Some(items) = assignments {
        report["assignments"] = items;
    }
    serde_json::to_vec(&serde_json::json!({
        "type": "result",
        "subtype": "success",
        "is_error": false,
        "result": report.to_string(),
        "session_id": session,
    }))
    .unwrap()
}

fn team_plan_assignments() -> serde_json::Value {
    serde_json::json!([
        {"title": "现状分析", "assignee": "分析师", "acceptance": "给出事实清单"},
        {"title": "实现验证", "assignee": "工程师", "acceptance": "给出验证证据"},
    ])
}

#[allow(clippy::too_many_arguments)]
fn team_codex_wire(
    task_id: &str,
    generation: u64,
    event_id: &str,
    step: &str,
    status: &str,
    summary: &str,
    assignments: Option<serde_json::Value>,
    session: &str,
) -> Vec<u8> {
    let claude_wire = team_wire(
        task_id,
        generation,
        event_id,
        step,
        status,
        summary,
        assignments,
        session,
    );
    let envelope: serde_json::Value = serde_json::from_slice(&claude_wire).unwrap();
    let result = envelope["result"].as_str().unwrap();
    [
        serde_json::json!({"type": "thread.started", "thread_id": session}),
        serde_json::json!({"type": "turn.started"}),
        serde_json::json!({"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": result}}),
        serde_json::json!({"type": "turn.completed"}),
    ]
    .iter()
    .map(serde_json::Value::to_string)
    .collect::<Vec<_>>()
    .join("\n")
    .into_bytes()
}

#[test]
fn team_flow_advances_in_order_and_leaves_review_waiting_for_people() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    use sha2::{Digest, Sha256};
    let mut seen = Vec::new();
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成并有依据", None),
                "4" => ("agent-2", "ready", "第二项已完成并给出限制", None),
                "7" => ("team-reviewer", "pass", "审查意见：逐项满足验收", None),
                other => panic!("unexpected role {other}"),
            };
            seen.push(step);
            let session = format!("raw-session-{event_id}");
            Ok(team_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        },
    )
    .unwrap();
    assert_eq!(seen, ["planner", "agent-1", "agent-2", "team-reviewer"]);
    let snapshot = ledger.snapshot().unwrap();
    let active = snapshot.active.unwrap();
    assert_eq!(active.phase, Phase::WaitingInput);
    let document = store.snapshot().unwrap();
    assert_eq!(document.events.len(), 8);
    assert_eq!(
        document
            .evidence
            .as_ref()
            .map(|evidence| evidence.checker_version.as_str()),
        Some(crate::task_document::TEAM_EVIDENCE_CHECKER_VERSION)
    );
    assert!(store.evidence_valid_for_document(&document));
    let results: Vec<_> = document
        .events
        .iter()
        .filter(|event| event.state != AttemptState::Running)
        .collect();
    assert_eq!(
        results
            .iter()
            .map(|event| (event.step_id.as_str(), event.state))
            .collect::<Vec<_>>(),
        [
            ("planner", AttemptState::Reported),
            ("agent-1", AttemptState::Reported),
            ("agent-2", AttemptState::Reported),
            ("team-reviewer", AttemptState::Reported),
        ]
    );
    let plan_items = results[0].team.as_ref().unwrap().assignments.clone();
    assert_eq!(plan_items.len(), 2);
    assert_eq!(plan_items[0].title, "现状分析");
    for result in &results {
        let team = result.team.as_ref().unwrap();
        let expected = format!(
            "{:x}",
            Sha256::digest(format!("raw-session-{}:start", result.attempt_id).as_bytes())
        );
        assert_eq!(team.session_hash.as_deref(), Some(expected.as_str()));
    }
    for event in document
        .events
        .iter()
        .filter(|event| event.step_id != "planner")
    {
        assert!(
            event
                .team
                .as_ref()
                .is_some_and(|team| team.assignments.is_empty())
        );
    }
    let raw = serde_json::to_string(&document).unwrap();
    assert!(!raw.contains("raw-session-"));
    assert!(!raw.contains("raw-session"));
    let hash = results[1]
        .team
        .as_ref()
        .unwrap()
        .session_hash
        .clone()
        .unwrap();
    assert_eq!(hash.len(), 64);
    assert!(
        hash.bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
}

#[test]
fn team_reviewer_pass_is_forced_blocked_then_retried_after_report_backfill() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let running = QueryEvidence {
        queried_at: "2026-12-30T08:00:00Z".into(),
        engine: "maxcompute".into(),
        scope: "dwd.table dt=20261230".into(),
        sql_sha256: "a".repeat(64),
        job_code: Some("diag-job".into()),
        status: "RUNNING".into(),
        total_rows: None,
        total_chars: None,
        result_sha256: None,
        error: None,
    };
    let (with_query, _) = store
        .record_query_evidence_without_notification(1, &running, None)
        .unwrap();
    let running_id = with_query.readonly_query_evidence[0].artifact_id.clone();

    let assignments = team_plan_assignments();
    let prompts = std::cell::RefCell::new(Vec::new());
    let mut execute =
        |spec: ProcessSpec, _timeout: Duration, event_id: &str| -> Result<Vec<u8>, RelayError> {
            let input = String::from_utf8(spec.input).unwrap();
            if event_id.contains(":7:start") {
                prompts.borrow_mut().push(input);
            }
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成", None),
                "4" => ("agent-2", "ready", "第二项已完成", None),
                "7" => ("team-reviewer", "pass", "审查意见：材料齐全", None),
                other => panic!("unexpected role {other}"),
            };
            let session = format!("diag-session-{event_id}");
            Ok(team_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        };
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        &mut execute,
    )
    .unwrap();

    let snapshot = ledger.snapshot().unwrap();
    assert_eq!(snapshot.active.as_ref().unwrap().phase, Phase::WaitingInput);
    let blocked = store.snapshot().unwrap();
    let blocked_review = blocked.events.last().unwrap();
    assert_eq!(blocked_review.step_id, "team-reviewer");
    assert_eq!(blocked_review.state, AttemptState::Blocked);
    assert!(blocked_review.summary.contains("后端诊断材料门禁未通过"));
    assert!(blocked.evidence.is_none());
    assert_eq!(prompts.borrow().len(), 1);
    assert!(prompts.borrow()[0].contains("\"canPass\":false"));

    let success = QueryEvidence {
        status: "SUCCESS".into(),
        total_rows: Some(3),
        total_chars: Some(30),
        result_sha256: Some("b".repeat(64)),
        ..running
    };
    let (with_success, _) = store
        .record_query_evidence_without_notification(blocked.revision, &success, Some(&running_id))
        .unwrap();
    let success_id = with_success.readonly_query_evidence[1].artifact_id.clone();
    let (with_report, _) = store
        .write_diagnostic_report_without_notification(
            with_success.revision,
            &task_id,
            generation,
            &with_success.plan.project_id,
            &DiagnosticReportInput {
                evidence_artifact_ids: vec![running_id, success_id],
                conclusion: "查询已成功并完成人工核对".into(),
                limitations: Vec::new(),
                pending_items: Vec::new(),
            },
        )
        .unwrap();
    assert!(with_report.diagnostic_reports.len() == 1);

    let retry_ticket = Ticket {
        task_id: task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: ticket.owner_id.clone(),
        generation,
        revision: snapshot.revision,
    };
    run_team_with_binary(
        &ledger,
        &retry_ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        Some("已补充完整排障报告".into()),
        &mut execute,
    )
    .unwrap();

    assert_eq!(prompts.borrow().len(), 2);
    assert!(prompts.borrow()[1].contains("\"canPass\":true"));
    assert!(prompts.borrow()[1].contains("已补充完整排障报告"));
    let completed = store.snapshot().unwrap();
    let latest = completed.events.last().unwrap();
    assert_eq!(latest.step_id, "team-reviewer");
    assert_eq!(latest.state, AttemptState::Reported);
    assert!(completed.evidence.is_some());
    assert!(store.evidence_valid_for_document(&completed));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::WaitingInput
    );
}

#[test]
fn reviewer_prompt_failure_after_dispatch_returns_waiting_input_without_a_running_start() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    let running = QueryEvidence {
        queried_at: "2026-12-30T08:00:00Z".into(),
        engine: "maxcompute".into(),
        scope: "dwd.table dt=20261230".into(),
        sql_sha256: "a".repeat(64),
        job_code: Some("diag-job".into()),
        status: "RUNNING".into(),
        total_rows: None,
        total_chars: None,
        result_sha256: None,
        error: None,
    };
    let initial = store.snapshot().unwrap();
    let (with_query, _) = store
        .record_query_evidence_without_notification(initial.revision, &running, None)
        .unwrap();
    let running_id = with_query.readonly_query_evidence[0].artifact_id.clone();
    let (with_report, _) = store
        .write_diagnostic_report_without_notification(
            with_query.revision,
            &task_id,
            generation,
            &with_query.plan.project_id,
            &DiagnosticReportInput {
                evidence_artifact_ids: vec![running_id],
                conclusion: "查询仍在运行".into(),
                limitations: Vec::new(),
                pending_items: vec!["等待原作业终态".into()],
            },
        )
        .unwrap();
    let report_id = with_report.diagnostic_reports[0].artifact_id.clone();
    let report_artifact = with_report
        .artifacts
        .iter()
        .find(|artifact| artifact.id == report_id)
        .unwrap();
    std::fs::write(
        std::path::PathBuf::from(&with_report.plan.output_dir).join(&report_artifact.relative_path),
        "tampered",
    )
    .unwrap();

    let calls = std::cell::Cell::new(0_u32);
    let result = run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls.set(calls.get() + 1);
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成", None),
                "4" => ("agent-2", "ready", "第二项已完成", None),
                other => panic!("prompt failure must not start reviewer role {other}"),
            };
            Ok(team_wire(
                &task_id,
                generation,
                event_id,
                step,
                status,
                summary,
                items,
                &format!("prompt-failure-{event_id}"),
            ))
        },
    );
    match result.unwrap_err() {
        RelayError::Document(message) => {
            assert!(message.contains("产物文件已变化"), "{message}");
        }
        other => panic!("unexpected reviewer failure: {other:?}"),
    }
    assert_eq!(calls.get(), 3);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::WaitingInput
    );
    let document = store.snapshot().unwrap();
    assert_eq!(document.events.len(), 6);
    assert!(
        document
            .events
            .iter()
            .all(|event| event.step_id != "team-reviewer")
    );
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "agent-2");
    assert_eq!(last.state, AttemptState::Reported);
}

#[test]
fn codex_team_flow_uses_read_only_protocol_and_fresh_sessions() {
    let (ledger, ticket, mut plan, _) = fixture();
    plan.worker = Cli::Codex;
    plan.reviewer = Cli::Codex;
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    let mut seen = Vec::new();
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("codex.exe"),
        None,
        |spec, _timeout, event_id| {
            assert_eq!(spec.binary, PathBuf::from("codex.exe"));
            assert!(
                spec.args
                    .windows(2)
                    .any(|pair| pair == ["--sandbox", "read-only"])
            );
            assert!(
                spec.args
                    .windows(2)
                    .any(|pair| pair == ["--web-search", "disabled"])
            );
            assert!(spec.args.iter().any(|arg| arg == "--no-subagents"));
            assert!(spec.args.iter().any(|arg| arg == "--json"));
            assert_eq!(spec.args.last().map(String::as_str), Some("-"));
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成", None),
                "4" => ("agent-2", "ready", "第二项已完成", None),
                "7" => ("team-reviewer", "pass", "审查意见：逐项满足验收", None),
                other => panic!("unexpected role {other}"),
            };
            seen.push(step);
            let session = format!("codex-session-{event_id}");
            Ok(team_codex_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        },
    )
    .unwrap();
    assert_eq!(seen, ["planner", "agent-1", "agent-2", "team-reviewer"]);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::WaitingInput
    );
    let document = store.snapshot().unwrap();
    let hashes: std::collections::HashSet<_> = document
        .events
        .iter()
        .filter_map(|event| {
            event
                .team
                .as_ref()
                .and_then(|team| team.session_hash.clone())
        })
        .collect();
    assert_eq!(hashes.len(), 4);
    assert!(
        !serde_json::to_string(&document)
            .unwrap()
            .contains("codex-session-")
    );
    assert_eq!(
        document
            .evidence
            .as_ref()
            .map(|evidence| evidence.checker_version.as_str()),
        Some(crate::task_document::TEAM_EVIDENCE_CHECKER_VERSION)
    );
    assert!(store.evidence_valid_for_document(&document));
}

#[test]
fn team_reused_session_stops_as_unknown_and_keeps_occupancy() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    let mut calls = 0;
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls += 1;
            let role = event_id.split(':').nth(2).unwrap();
            match role {
                "2" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "planner",
                    "ready",
                    "规划",
                    Some(assignments.clone()),
                    "planner-session",
                )),
                "3" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "agent-1",
                    "ready",
                    "第一项",
                    None,
                    "shared-session",
                )),
                "4" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "agent-2",
                    "ready",
                    "第二项",
                    None,
                    "shared-session",
                )),
                other => panic!("unexpected role {other}"),
            }
        },
    )
    .unwrap();
    assert_eq!(calls, 3);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
    let document = store.snapshot().unwrap();
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "agent-2");
    assert_eq!(last.state, AttemptState::Unknown);
    assert_eq!(last.team, Some(crate::task_document::TeamRecord::default()));
    assert!(
        !serde_json::to_string(&document)
            .unwrap()
            .contains("shared-session")
    );
    let recovered = document
        .events
        .iter()
        .filter(|event| event.state == AttemptState::Reported)
        .count();
    assert_eq!(recovered, 2);
}

#[test]
fn team_unverified_result_keeps_occupancy_without_replay() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = serde_json::json!([
        {"title": "唯一分工", "assignee": "执行者", "acceptance": "给出验证证据"}
    ]);
    let mut calls = 0;
    let result = run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls += 1;
            let role = event_id.split(':').nth(2).unwrap();
            match role {
                "2" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "planner",
                    "ready",
                    "规划",
                    Some(assignments.clone()),
                    "planner-session",
                )),
                "3" => Ok(b"not a verified report".to_vec()),
                other => panic!("unexpected role {other}"),
            }
        },
    );
    assert!(result.is_ok());
    assert_eq!(calls, 2);
    let snapshot = ledger.snapshot().unwrap();
    assert_eq!(
        snapshot.active.as_ref().unwrap().phase,
        Phase::RecoveryRequired
    );
    let document = store.snapshot().unwrap();
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "agent-1");
    assert_eq!(last.state, AttemptState::Unknown);
    assert_eq!(last.team, Some(crate::task_document::TeamRecord::default()));
    assert!(last.summary.contains("UnverifiedReport"));
    assert!(
        last.team
            .as_ref()
            .is_some_and(|team| team.session_hash.is_none())
    );
    assert!(team_next_step(&document, None).is_err());
    let next = Ticket {
        task_id: task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: ticket.owner_id.clone(),
        generation,
        revision: snapshot.revision,
    };
    let blocked = run_team_with_binary(
        &ledger,
        &next,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_, _, _| {
            calls += 1;
            panic!("must not replay an unknown team result")
        },
    );
    assert!(blocked.is_err());
    assert_eq!(calls, 2);
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
}

#[test]
fn team_reply_rounds_are_bounded_to_four_and_retry_only_the_blocked_step() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let owner_id = ticket.owner_id.clone();
    let generation = ticket.generation;
    let ticket_for = |revision: u64| Ticket {
        task_id: task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: owner_id.clone(),
        generation,
        revision,
    };
    let prompts = std::cell::RefCell::new(Vec::new());
    let calls = std::cell::Cell::new(0_usize);
    let mut execute =
        |spec: ProcessSpec, _timeout: Duration, event_id: &str| -> Result<Vec<u8>, RelayError> {
            calls.set(calls.get() + 1);
            let input = String::from_utf8(spec.input).unwrap();
            assert!(input.contains("\"stepId\":\"planner\""));
            prompts.borrow_mut().push(input);
            let session = format!("blocked-session-{event_id}");
            Ok(team_wire(
                &task_id,
                generation,
                event_id,
                "planner",
                "blocked",
                "请补充验收口径",
                None,
                &session,
            ))
        };
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        &mut execute,
    )
    .unwrap();
    assert_eq!(calls.get(), 1);
    assert!(!prompts.borrow()[0].contains("轮答复"));
    for round in 1..=4 {
        let snapshot = ledger.snapshot().unwrap();
        assert_eq!(snapshot.active.as_ref().unwrap().phase, Phase::WaitingInput);
        let reply = format!("第{round}轮答复 unique-reply-{round}");
        run_team_with_binary(
            &ledger,
            &ticket_for(snapshot.revision),
            &plan,
            &store,
            PathBuf::from("claude.exe"),
            Some(reply.clone()),
            &mut execute,
        )
        .unwrap();
        assert_eq!(calls.get(), 1 + round);
        let inputs = prompts.borrow();
        let input = inputs.last().unwrap();
        assert_eq!(input.matches(reply.as_str()).count(), 1);
        assert!(input.contains("请补充验收口径"));
        for earlier in 1..round {
            let token = format!("unique-reply-{earlier}");
            assert_eq!(input.matches(token.as_str()).count(), 1);
        }
        let document = store.snapshot().unwrap();
        let latest = document.events.last().unwrap();
        assert_eq!(latest.state, AttemptState::Blocked);
        let active = ledger.snapshot().unwrap().active.unwrap();
        assert_eq!(active.phase, Phase::WaitingInput);
    }
    let snapshot = ledger.snapshot().unwrap();
    let document = store.snapshot().unwrap();
    let recorded_replies: Vec<_> = document
        .events
        .iter()
        .filter_map(|event| event.team.as_ref().and_then(|team| team.reply.clone()))
        .collect();
    assert_eq!(recorded_replies.len(), 4);
    assert!(recorded_replies[3].starts_with("第4轮答复"));
    let fifth = run_team_with_binary(
        &ledger,
        &ticket_for(snapshot.revision),
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        Some("第5轮答复".into()),
        &mut execute,
    );
    assert_eq!(fifth.unwrap_err(), RelayError::InvalidPlan);
    assert_eq!(calls.get(), 5);
    assert_eq!(ledger.snapshot().unwrap(), snapshot);
    assert_eq!(store.snapshot().unwrap(), document);
    let silent = run_team_with_binary(
        &ledger,
        &ticket_for(snapshot.revision),
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        &mut execute,
    );
    assert_eq!(silent.unwrap_err(), RelayError::InvalidPlan);
    assert_eq!(calls.get(), 5);
}

#[test]
fn team_blocked_step_resumes_with_reply_and_produces_team_evidence() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let mut calls = 0;
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_, _, event_id| {
            calls += 1;
            Ok(team_wire(
                &task_id,
                generation,
                event_id,
                "planner",
                "blocked",
                "请补充验收口径",
                None,
                "planner-blocked-session",
            ))
        },
    )
    .unwrap();
    assert_eq!(calls, 1);
    let blocked = ledger.snapshot().unwrap();
    assert_eq!(blocked.active.as_ref().unwrap().phase, Phase::WaitingInput);
    let reply_ticket = Ticket {
        task_id: task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: ticket.owner_id.clone(),
        generation,
        revision: blocked.revision,
    };
    let assignments = serde_json::json!([
        {"title": "唯一分工", "assignee": "执行者", "acceptance": "给出验证证据"}
    ]);
    let mut steps = Vec::new();
    run_team_with_binary(
        &ledger,
        &reply_ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        Some("只核对给定材料".into()),
        |_, _, event_id| {
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "补充后形成唯一分工",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "已完成唯一分工", None),
                "7" => ("team-reviewer", "pass", "审查意见：满足验收", None),
                other => panic!("unexpected role {other}"),
            };
            steps.push(step);
            let session = format!("reply-session-{event_id}");
            Ok(team_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        },
    )
    .unwrap();
    assert_eq!(steps, ["planner", "agent-1", "team-reviewer"]);
    let document = store.snapshot().unwrap();
    assert_eq!(
        document
            .evidence
            .as_ref()
            .map(|evidence| evidence.checker_version.as_str()),
        Some(crate::task_document::TEAM_EVIDENCE_CHECKER_VERSION)
    );
    assert!(store.evidence_valid_for_document(&document));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::WaitingInput
    );
}

#[test]
fn team_review_rejects_a_real_artifact_changed_during_review() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let file_name = format!("{}-review-artifact.txt", ticket.task_id);
    store
        .write_text_artifact(&file_name, "审查产物", "before")
        .unwrap();
    let artifact_path = plan.project_dir.join(&file_name);
    let assignments = team_plan_assignments();
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_, _, event_id| {
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成", None),
                "4" => ("agent-2", "ready", "第二项已完成", None),
                "7" => {
                    std::fs::write(&artifact_path, "after").unwrap();
                    ("team-reviewer", "pass", "审查意见：满足验收", None)
                }
                other => panic!("unexpected role {other}"),
            };
            let session = format!("changed-artifact-{event_id}");
            Ok(team_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        },
    )
    .unwrap();
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
    let document = store.snapshot().unwrap();
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "team-reviewer");
    assert_eq!(last.state, AttemptState::Unknown);
    assert!(last.summary.contains("任务输入或产物已变化"));
    assert!(document.evidence.is_none());
    assert!(!store.evidence_valid_for_document(&document));
}

#[test]
fn team_review_rejects_an_artifact_appended_during_review() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_, _, event_id| {
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "形成两项有序规划",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "第一项已完成", None),
                "4" => ("agent-2", "ready", "第二项已完成", None),
                "7" => {
                    store
                        .write_text_artifact(
                            &format!("{}-appended.txt", ticket.task_id),
                            "追加产物",
                            "late",
                        )
                        .unwrap();
                    ("team-reviewer", "pass", "审查意见：满足验收", None)
                }
                other => panic!("unexpected role {other}"),
            };
            let session = format!("appended-artifact-{event_id}");
            Ok(team_wire(
                &task_id, generation, event_id, step, status, summary, items, &session,
            ))
        },
    )
    .unwrap();
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
    let document = store.snapshot().unwrap();
    assert_eq!(document.artifacts.len(), 1);
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "team-reviewer");
    assert_eq!(last.state, AttemptState::Unknown);
    assert!(last.summary.contains("任务输入或产物已变化"));
    assert!(document.evidence.is_none());
    assert!(!store.evidence_valid_for_document(&document));
}

#[test]
fn team_continues_after_cross_slot_revision_advance_and_records_events() {
    let (ledger, mut ticket, plan, _) = fixture();
    ledger
        .set_max_active_main_tasks(ticket.revision, 2)
        .unwrap();
    let other = ledger
        .claim("other-task", "project-other", "owner-other")
        .unwrap();
    ticket.revision = ledger
        .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
        .unwrap()
        .revision;
    ledger
        .set_phase_exact(
            "project-other",
            "owner-other",
            "other-task",
            other.generation,
            ticket.revision,
            Phase::Running,
        )
        .unwrap();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    let mut calls = 0_usize;
    let mut advanced_other = false;

    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls += 1;
            let role = event_id.split(':').nth(2).unwrap();
            let (step, status, summary, items) = match role {
                "2" => (
                    "planner",
                    "ready",
                    "规划两项分工",
                    Some(assignments.clone()),
                ),
                "3" => ("agent-1", "ready", "完成第一项", None),
                "4" => ("agent-2", "ready", "完成第二项", None),
                "7" => ("team-reviewer", "pass", "审查通过", None),
                other => panic!("unexpected team role {other}"),
            };
            if role == "2" {
                let current = ledger
                    .active_snapshot_exact("project-other", "other-task", other.generation)
                    .unwrap();
                ledger
                    .set_phase_exact(
                        "project-other",
                        "owner-other",
                        "other-task",
                        other.generation,
                        current.revision,
                        Phase::WaitingInput,
                    )
                    .unwrap();
                advanced_other = true;
            }
            Ok(team_wire(
                &task_id,
                generation,
                event_id,
                step,
                status,
                summary,
                items,
                &format!("cross-slot-{event_id}"),
            ))
        },
    )
    .unwrap();

    assert!(advanced_other);
    assert_eq!(calls, 4);
    let document = store.snapshot().unwrap();
    assert_eq!(
        document
            .events
            .iter()
            .step_by(2)
            .map(|event| event.step_id.as_str())
            .collect::<Vec<_>>(),
        vec!["planner", "agent-1", "agent-2", "team-reviewer"]
    );
    let mut previous_sequence = 0;
    for pair in document.events.chunks_exact(2) {
        assert_eq!(pair[0].attempt_id, pair[1].attempt_id);
        assert_eq!(pair[1].sequence, pair[0].sequence + 1);
        assert!(pair[0].sequence > previous_sequence);
        previous_sequence = pair[1].sequence;
    }
    assert_eq!(
        ledger
            .active_snapshot_exact(&ticket.project_id, &ticket.task_id, ticket.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::WaitingInput
    );
    assert_eq!(
        ledger
            .active_snapshot_exact("project-other", "other-task", other.generation)
            .unwrap()
            .active
            .unwrap()
            .phase,
        Phase::WaitingInput
    );
}

#[test]
fn team_pausing_keeps_result_recoverable_and_failed_review_stays_waiting() {
    let (ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    let task_id = ticket.task_id.clone();
    let owner_id = ticket.owner_id.clone();
    let generation = ticket.generation;
    let assignments = team_plan_assignments();
    let mut calls = 0_usize;
    let mut paused = false;
    run_team_with_binary(
        &ledger,
        &ticket,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls += 1;
            match event_id.split(':').nth(2).unwrap() {
                "2" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "planner",
                    "ready",
                    "规划",
                    Some(assignments.clone()),
                    "p-session",
                )),
                "3" => {
                    let snapshot = ledger.snapshot().unwrap();
                    ledger
                        .set_phase(
                            &owner_id,
                            &task_id,
                            generation,
                            snapshot.revision,
                            Phase::Pausing,
                        )
                        .unwrap();
                    paused = true;
                    Ok(team_wire(
                        &task_id,
                        generation,
                        event_id,
                        "agent-1",
                        "ready",
                        "第一项",
                        None,
                        "a1-session",
                    ))
                }
                other => panic!("unexpected role {other}"),
            }
        },
    )
    .unwrap();
    assert!(paused);
    assert_eq!(calls, 2);
    let snapshot = ledger.snapshot().unwrap();
    assert_eq!(
        snapshot.active.as_ref().unwrap().phase,
        Phase::RecoveryRequired
    );
    let document = store.snapshot().unwrap();
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "agent-1");
    assert_eq!(last.state, AttemptState::Reported);
    let resumed = ledger
        .resume_after_recovery(&owner_id, &task_id, generation, snapshot.revision)
        .unwrap();
    assert_eq!(
        resumed.active.as_ref().unwrap().phase,
        Phase::RecoveredReserved
    );
    let next = Ticket {
        task_id: task_id.clone(),
        project_id: ticket.project_id.clone(),
        owner_id: owner_id.clone(),
        generation,
        revision: resumed.revision,
    };
    run_team_with_binary(
        &ledger,
        &next,
        &plan,
        &store,
        PathBuf::from("claude.exe"),
        None,
        |_spec, _timeout, event_id| {
            calls += 1;
            match event_id.split(':').nth(2).unwrap() {
                "4" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "agent-2",
                    "ready",
                    "第二项",
                    None,
                    "a2-session",
                )),
                "7" => Ok(team_wire(
                    &task_id,
                    generation,
                    event_id,
                    "team-reviewer",
                    "fail",
                    "审查意见：尚未满足验收",
                    None,
                    "review-session",
                )),
                other => panic!("unexpected or replayed role {other}"),
            }
        },
    )
    .unwrap();
    assert_eq!(calls, 4);
    let snapshot = ledger.snapshot().unwrap();
    assert_eq!(snapshot.active.as_ref().unwrap().phase, Phase::WaitingInput);
    let document = store.snapshot().unwrap();
    assert_eq!(document.events.len(), 8);
    let last = document.events.last().unwrap();
    assert_eq!(last.step_id, "team-reviewer");
    assert_eq!(last.state, AttemptState::Failed);
    assert!(team_next_step(&document, None).is_err());
}

#[test]
fn team_reply_requires_the_latest_attempt_to_be_blocked() {
    let (_ledger, ticket, plan, _) = fixture();
    let store = team_store(&ticket, &plan);
    store
        .record(AttemptEvent {
            id: format!("{}:2:2:start", ticket.generation),
            sequence: 4,
            attempt_id: format!("{}:2:2", ticket.generation),
            step_id: "planner".into(),
            state: AttemptState::Running,
            summary: "记录规划意图".into(),
            process_identity: None,
            stop: None,
            team: Some(crate::task_document::TeamRecord::default()),
        })
        .unwrap();
    store
        .record(AttemptEvent {
            id: format!("{}:2:2:result", ticket.generation),
            sequence: 5,
            attempt_id: format!("{}:2:2", ticket.generation),
            step_id: "planner".into(),
            state: AttemptState::Reported,
            summary: "规划已完成".into(),
            process_identity: None,
            stop: Some(crate::task_document::StopEvidence {
                requested: false,
                confirmed: true,
                reason: "进程正常退出".into(),
            }),
            team: Some(crate::task_document::TeamRecord {
                assignments: vec![crate::task_document::Assignment {
                    title: "唯一分工".into(),
                    assignee: "执行者".into(),
                    acceptance: "给出验证证据".into(),
                }],
                reply: None,
                session_hash: Some("a".repeat(64)),
                input_sha256: None,
            }),
        })
        .unwrap();
    let document = store.snapshot().unwrap();
    assert_eq!(team_next_step(&document, None).unwrap(), "agent-1");
    assert_eq!(
        team_next_step(&document, Some("迟到的补充")).unwrap_err(),
        RelayError::InvalidPlan
    );
    assert!(team_next_step_for_command(&document, Some("迟到的补充")).is_err());
}

#[test]
fn team_failure_recovery_keeps_the_original_error_when_the_ledger_snapshot_fails() {
    let (ledger, ticket, plan, _) = fixture();
    std::fs::remove_file(plan.project_dir.join(format!("{}.log", ticket.task_id))).unwrap();
    let returned = super::team::finish_failed_team_run(
        &ledger,
        &ticket,
        Err(RelayError::Document("storage failure".into())),
    );
    assert_eq!(
        returned,
        Err(RelayError::Document("storage failure".into()))
    );
}

#[test]
fn team_start_recovery_keeps_the_original_error_when_the_ledger_snapshot_fails() {
    let (ledger, ticket, plan, _) = fixture();
    std::fs::remove_file(plan.project_dir.join(format!("{}.log", ticket.task_id))).unwrap();
    let returned =
        super::team::recover_failed_team_start(&ledger, &ticket, "storage failure".into());
    assert_eq!(returned, RelayError::Document("storage failure".into()));
}

#[test]
fn team_start_failure_recovery_still_marks_the_run_recovery_required() {
    let (ledger, ticket, _plan, _) = fixture();
    let returned =
        super::team::recover_failed_team_start(&ledger, &ticket, "storage failure".into());
    assert_eq!(returned, RelayError::Document("storage failure".into()));
    assert_eq!(
        ledger.snapshot().unwrap().active.unwrap().phase,
        Phase::RecoveryRequired
    );
}
