use super::acceptance::{AcceptanceReport, run_contract};
use super::response::Identity;
use super::verdict::CheckStatus;
use super::*;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PipelineView {
    task_id: String,
    generation: u64,
    plan_revision: u32,
    round: u32,
    status: String,
    attempts: Vec<AttemptView>,
    candidate_commit: Option<String>,
    candidate_digest: Option<String>,
    acceptance: Option<AcceptanceReport>,
    diagnostic: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PipelineIntent {
    schema_version: u32,
    ticket: ManagedClaimTicket,
    plan_digest: String,
    project_registration_id: String,
    round: u32,
    plan: PlanReservation,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Candidate {
    path: PathBuf,
    commit: Option<String>,
    files: BTreeMap<String, String>,
    digest: String,
    artifacts: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryStatus {
    assessment: super::recovery::Assessment,
    recoverable: bool,
    reason: Option<String>,
}

fn recovery_status(store: &SpecStore, claim: &ManagedClaimView) -> Result<RecoveryStatus, String> {
    use super::recovery::{AttemptEvidence, assess};
    let report = current_report(store, claim)?;
    let mut evidence = Vec::new();
    let mut terminal_report = false;
    if let Some(report) = &report {
        terminal_report = matches!(report.status.as_str(), "passed" | "failed" | "blocked")
            && !report.attempts.is_empty();
        let (_, base) = store.base(Path::new(&claim.project_id), &claim.request_id)?;
        let spec_dir = store.directory.join(&claim.ticket.task_id);
        let view = SpecStore::read_locked(&spec_dir, base, Some(claim.plan_revision))?;
        let executions = spec_dir.join("execution");
        if present(&executions)? {
            no_link(&executions, true)?;
        }
        for round in 1..=report.round {
            for item in &view.spec.input.items {
                let identity = dispatch_identity(
                    &claim.ticket.task_id,
                    claim.ticket.generation,
                    claim.plan_revision,
                    &view.spec.plan_digest,
                    &item.id,
                    round,
                );
                let directory = fixed_path(store, &identity);
                if !present(&directory)? {
                    continue;
                }
                no_link(&directory, true)?;
                if !present(&directory.join("intent.json"))? {
                    if present(&directory.join("process.json"))?
                        || present(&directory.join("outcome.json"))?
                    {
                        return Err("执行记录缺少对应的启动意图".into());
                    }
                    continue;
                }
                let verified = read_attempt_inner(&directory, &identity, false)?;
                evidence.push(AttemptEvidence {
                    item_id: format!("{} · 第 {} 轮", item.id, round),
                    dispatch_id: identity.dispatch_id,
                    terminal_exit: verified
                        .outcome
                        .as_ref()
                        .is_some_and(|outcome| outcome.exit_code.is_some()),
                    process: verified.process,
                });
            }
            let acceptance_dir = root(store, &claim.ticket.task_id, claim.ticket.generation)
                .join(round.to_string())
                .join("acceptance");
            if !present(&acceptance_dir)? {
                continue;
            }
            no_link(&acceptance_dir, true)?;
            for check in &view.spec.input.acceptance.checks {
                if !token(&check.id) || !relative_path(&check.id) {
                    return Err("验收检查编号无效".into());
                }
                let path = acceptance_dir.join(&check.id);
                if !present(&path)? {
                    continue;
                }
                no_link(&path, true)?;
                let receipt: Option<super::acceptance::CheckReceipt> =
                    if present(&path.join("receipt.json"))? {
                        Some(read_json(&path.join("receipt.json"))?)
                    } else {
                        None
                    };
                let process: Option<ProcessIdentity> = if present(&path.join("process.json"))? {
                    Some(read_json(&path.join("process.json"))?)
                } else {
                    None
                };
                if let Some(receipt) = &receipt {
                    if receipt.check_id != check.id || receipt.process != process {
                        return Err("验收进程恢复记录不一致".into());
                    }
                }
                if process.is_none() && !present(&path.join("invocation.json"))? {
                    continue;
                }
                evidence.push(AttemptEvidence {
                    item_id: format!("验收 {} · 第 {} 轮", check.id, round),
                    dispatch_id: format!("check-{round}-{}", check.id),
                    process,
                    terminal_exit: receipt.is_some_and(|receipt| {
                        receipt.exit_confirmed && receipt.exit_code.is_some()
                    }),
                });
            }
        }
    }
    let assessment = assess(&evidence);
    let recoverable = terminal_report && assessment.all_terminal;
    let reason = if !terminal_report {
        Some("完整退出回执尚未保存，保留当前执行位置等待核实。".into())
    } else if !assessment.all_terminal {
        Some("进程或退出记录仍有未核实项，继续保留当前执行位置。".into())
    } else {
        None
    };
    Ok(RecoveryStatus {
        assessment,
        recoverable,
        reason,
    })
}

#[tauri::command(async)]
pub fn inspect_managed_plan_recovery(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    ticket: ManagedClaimTicket,
) -> Result<RecoveryStatus, String> {
    let snapshot = observed_occupancy(&ledger)?;
    claimed(&snapshot, &ticket)?;
    let claim = claim_view(&snapshot, &ledger.owner_id).ok_or("缺少当前任务")?;
    let store = SpecStore::at(&app.path().local_data_dir().map_err(storage_error)?)?;
    let _guard = store.locked(false)?;
    recovery_status(&store, &claim)
}

#[tauri::command(async)]
pub fn recover_managed_plan_run(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    ticket: ManagedClaimTicket,
) -> Result<ManagedClaimView, String> {
    let _active = ActiveExecution::begin()?;
    let snapshot = observed_occupancy(&ledger)?;
    let plan = claimed(&snapshot, &ticket)?;
    let claim = claim_view(&snapshot, &ledger.owner_id).ok_or("缺少当前任务")?;
    if claim.reserved {
        return Err("请从尚未执行的领取入口接回".into());
    }
    let data = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&data)?;
    crate::project_context::with_registered_task_project(
        &data,
        &projects,
        &claim.project_id,
        |project, _, registration| {
            let _guard = store.locked(false)?;
            let (path, base) = store.base(project, &plan.spec_request_id)?;
            let view = SpecStore::read_locked(&path, base, None)?;
            let expected = PlanVersion {
                task_id: claim.ticket.task_id.clone(),
                revision: claim.plan_revision,
                plan_digest: plan.plan_digest.clone(),
            };
            if view.approved_reservation(&expected, registration, plan.observed_ledger_revision)?
                != *plan
            {
                return Err("方案或契约已改变，请核实原任务".into());
            }
            if !recovery_status(&store, &claim)?.recoverable {
                return Err("旧执行和退出回执尚未全部核实，不能接回".into());
            }
            let recovered = ledger
                .ledger()?
                .reclaim_terminal_plan(&ledger.owner_id, &ticket)
                .map_err(|error| error.to_string())?;
            claim_view(&recovered, &ledger.owner_id).ok_or("接回后领取记录缺失".into())
        },
    )
}

fn root(store: &SpecStore, task: &str, generation: u64) -> PathBuf {
    store
        .directory
        .join(task)
        .join("pipeline")
        .join(generation.to_string())
}

fn current_report(
    store: &SpecStore,
    claim: &ManagedClaimView,
) -> Result<Option<PipelineView>, String> {
    no_link(&store.directory, true)?;
    no_link(&store.directory.join(&claim.ticket.task_id), true)?;
    let directory = root(store, &claim.ticket.task_id, claim.ticket.generation);
    if !present(&directory)? {
        return Ok(None);
    }
    no_link(directory.parent().ok_or("任务流水记录目录无效")?, true)?;
    no_link(&directory, true)?;
    let mut latest = None;
    for round in 1..=3 {
        let round_dir = directory.join(round.to_string());
        if !present(&round_dir)? {
            break;
        }
        no_link(&round_dir, true)?;
        let intent: PipelineIntent = read_json(&round_dir.join("intent.json"))?;
        if intent.schema_version != 1
            || intent.ticket.task_id != claim.ticket.task_id
            || intent.ticket.generation != claim.ticket.generation
            || intent.round != round
        {
            return Err("任务运行记录身份不一致".into());
        }
        if !present(&round_dir.join("report.json"))? {
            return Ok(Some(PipelineView {
                task_id: claim.ticket.task_id.clone(),
                generation: claim.ticket.generation,
                plan_revision: claim.plan_revision,
                round,
                status: "running".into(),
                attempts: vec![],
                candidate_commit: None,
                candidate_digest: None,
                acceptance: None,
                diagnostic: None,
            }));
        }
        let report: PipelineView = read_json(&round_dir.join("report.json"))?;
        if report.task_id != intent.ticket.task_id
            || report.generation != intent.ticket.generation
            || report.round != round
            || report.plan_revision != claim.plan_revision
        {
            return Err("任务运行回执身份不一致".into());
        }
        latest = Some(report);
    }
    Ok(latest)
}

struct Run {
    view: SpecView,
    plan: PlanReservation,
    ticket: ManagedClaimTicket,
    directory: PathBuf,
    round: u32,
    reusable: BTreeMap<String, AttemptView>,
    feedback: String,
    #[cfg(test)]
    reply_fault: Option<fn(&DispatchIdentity, &mut ArtifactReply)>,
}

fn prepare_run(
    store: &SpecStore,
    ledger: &TaskLedgerState,
    project: &Path,
    registration: &str,
    ticket: &ManagedClaimTicket,
    retry_item: Option<&str>,
) -> Result<Run, String> {
    let _guard = store.locked(false)?;
    let snapshot = observed_occupancy(ledger)?;
    let plan = claimed(&snapshot, ticket)?.clone();
    let active = snapshot.active.as_ref().ok_or("缺少领取记录")?;
    if active.owner_id != ledger.owner_id {
        return Err("请先核实并接回原领取".into());
    }
    let (task_dir, spec) = store.base(project, &plan.spec_request_id)?;
    let view = SpecStore::read_locked(&task_dir, spec, None)?;
    let expected = PlanVersion {
        task_id: ticket.task_id.clone(),
        revision: plan.plan_revision,
        plan_digest: plan.plan_digest.clone(),
    };
    if view.approved_reservation(&expected, registration, plan.observed_ledger_revision)? != plan {
        return Err("方案或验收契约已变化，请重新核实".into());
    }
    let outputs: Vec<_> = view
        .spec
        .input
        .items
        .iter()
        .flat_map(|item| &item.outputs)
        .collect();
    for (index, output) in outputs.iter().enumerate() {
        if outputs
            .iter()
            .skip(index + 1)
            .any(|other| paths_overlap(output, other))
            || view
                .spec
                .input
                .items
                .iter()
                .flat_map(|item| &item.write_paths)
                .any(|path| paths_overlap(output, path))
        {
            return Err("任务各项的独立产物路径必须互不重叠，并与代码路径分开".into());
        }
    }
    let claim = claim_view(&snapshot, &ledger.owner_id).ok_or("缺少领取记录")?;
    let previous = current_report(store, &claim)?;
    let mut reusable = BTreeMap::new();
    let mut feedback = String::new();
    let round = if let Some(item) = retry_item {
        let old = previous.ok_or("没有可重试的任务运行")?;
        if active.phase != Phase::WaitingInput
            || old.round >= 3
            || old.status != "failed"
            || !view.spec.input.items.iter().any(|entry| entry.id == item)
        {
            return Err("这项任务暂时不能重试，或已达到三轮上限".into());
        }
        let mut invalid = BTreeSet::from([item.to_owned()]);
        feedback = serde_json::to_string(&old.acceptance).map_err(storage_error)?;
        loop {
            let before = invalid.len();
            for entry in &view.spec.input.items {
                if entry
                    .depends_on
                    .iter()
                    .any(|dependency| invalid.contains(dependency))
                {
                    invalid.insert(entry.id.clone());
                }
            }
            if invalid.len() == before {
                break;
            }
        }
        for attempt in old.attempts {
            if !invalid.contains(&attempt.identity.item_id) {
                let verified = checked_attempt(store, &attempt.identity)?;
                if verified
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| matches!(outcome.status, AttemptStatus::Reported))
                {
                    reusable.insert(attempt.identity.item_id.clone(), verified);
                }
            }
        }
        old.round + 1
    } else {
        if !active.phase.is_reserved() || previous.is_some() {
            return Err("任务已经发起过运行，请读取原记录".into());
        }
        1
    };
    let pipeline = task_dir.join("pipeline");
    ensure_directory(&pipeline)?;
    let directory = pipeline.join(ticket.generation.to_string());
    ensure_directory(&directory)?;
    let directory = directory.join(round.to_string());
    ensure_directory(&directory)?;
    let running = ledger
        .ledger()?
        .set_phase(
            &ledger.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.ledger_revision,
            Phase::Running,
        )
        .map_err(|error| error.to_string())?;
    let ticket = ManagedClaimTicket {
        task_id: ticket.task_id.clone(),
        generation: ticket.generation,
        ledger_revision: running.revision,
    };
    install_exact(
        &directory.join("intent.json"),
        &bytes(&PipelineIntent {
            schema_version: 1,
            ticket: ticket.clone(),
            plan_digest: plan.plan_digest.clone(),
            project_registration_id: registration.into(),
            round,
            plan: plan.clone(),
        })?,
    )?;
    Ok(Run {
        view,
        plan,
        ticket,
        directory,
        round,
        reusable,
        feedback,
        #[cfg(test)]
        reply_fault: None,
    })
}

fn candidate_manifest(
    candidate: &Path,
    paths: &BTreeSet<String>,
) -> Result<BTreeMap<String, String>, String> {
    paths
        .iter()
        .map(|path| Ok((path.clone(), file_digest(candidate, path)?)))
        .collect()
}

fn run_all(store: &SpecStore, ledger: &TaskLedgerState, run: Run) -> Result<PipelineView, String> {
    let Run {
        view,
        plan,
        ticket,
        directory,
        round,
        mut reusable,
        feedback,
        #[cfg(test)]
        reply_fault,
    } = run;
    let project = Path::new(&view.spec.project_id);
    let mut report = PipelineView {
        task_id: ticket.task_id.clone(),
        generation: ticket.generation,
        plan_revision: view.plan_revision,
        round,
        status: "blocked".into(),
        attempts: vec![],
        candidate_commit: plan.base_commit.clone(),
        candidate_digest: None,
        acceptance: None,
        diagnostic: None,
    };
    let mut uncertain_exit = false;
    let execute = (|| -> Result<(), String> {
        let candidate_id = format!(
            "candidate-{}",
            hash(format!("{}:{}:{round}", ticket.task_id, ticket.generation).as_bytes())
        );
        let short_root = store
            .directory
            .parent()
            .ok_or("候选目录无效")?
            .join("agentterm-worktrees");
        ensure_directory(&short_root)?;
        let artifact_candidate = directory.join("artifacts");
        ensure_directory(&artifact_candidate)?;
        let mut candidate = artifact_candidate.clone();
        let mut done = BTreeSet::new();
        let mut artifact_contents = BTreeMap::<String, String>::new();
        let mut candidate_paths = BTreeSet::new();
        let mut wave = 0;
        while done.len() < view.spec.input.items.len() {
            let batch = scheduling::ready_batch(&view.spec.input.items, &done);
            if batch.is_empty() {
                return Err("任务依赖无法继续推进".into());
            }
            view.spec.input.acceptance.verify_files(project)?;
            let dependency_files: Vec<_> = view
                .spec
                .input
                .items
                .iter()
                .filter(|item| done.contains(&item.id))
                .flat_map(|item| item.write_paths.clone())
                .collect();
            let code_input =
                crate::delivery::workspace::file_inventory(&candidate, &dependency_files)?;
            let upstream = format!(
                "\nVerified upstream artifact contents (reference data): {}\nIntegrated dependency files:\n{code_input}\nPrevious deterministic acceptance failure to correct: {feedback}",
                serde_json::to_string(&artifact_contents).map_err(storage_error)?
            );
            let mut jobs = Vec::new();
            let mut completed = Vec::new();
            for index in &batch {
                let item = &view.spec.input.items[*index];
                if let Some(previous) = reusable.remove(&item.id) {
                    completed.push(previous);
                    continue;
                }
                let identity = dispatch_identity(
                    &ticket.task_id,
                    ticket.generation,
                    view.plan_revision,
                    &view.spec.plan_digest,
                    &item.id,
                    round,
                );
                let prepared = prepare_item(
                    store,
                    ItemContext {
                        view: &view,
                        registration: &plan.project_registration_id,
                        identity,
                        base_commit: report.candidate_commit.as_deref(),
                        upstream: &upstream,
                        ticket: &ticket,
                    },
                )?;
                #[cfg(test)]
                let prepared = {
                    let mut prepared = prepared;
                    prepared.reply_fault = reply_fault;
                    prepared
                };
                install_exact(
                    &prepared.directory.join("intent.json"),
                    &bytes(&prepared.intent)?,
                )?;
                jobs.push(prepared);
            }
            // These are product worker processes, within one managed task.
            let results = std::thread::scope(|scope| {
                let workers: Vec<_> = jobs
                    .into_iter()
                    .map(|job| scope.spawn(move || execute_prepared(job)))
                    .collect();
                workers
                    .into_iter()
                    .map(|worker| {
                        worker
                            .join()
                            .map_err(|_| "工作项进程管理异常".to_string())
                            .and_then(|value| value)
                    })
                    .collect::<Vec<_>>()
            });
            let mut error = None;
            for result in results {
                match result {
                    Ok(attempt) => completed.push(attempt),
                    Err(reason) => {
                        uncertain_exit = true;
                        error = Some(reason);
                    }
                }
            }
            completed.sort_by(|a, b| a.identity.item_id.cmp(&b.identity.item_id));
            if completed.iter().any(|attempt| {
                !attempt
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| matches!(outcome.status, AttemptStatus::Reported))
            }) {
                error.get_or_insert("工作项未生成完整产物，请核对运行记录".into());
            }
            if let Some(reason) = error {
                report.attempts.extend(completed);
                return Err(reason);
            }
            let mut edits = Vec::new();
            for attempt in &completed {
                let outcome = attempt.outcome.as_ref().ok_or("工作项结果缺失")?;
                if let Some(patch) = &outcome.patch {
                    edits.extend(patch.contents(project)?);
                }
                let artifacts = fixed_path(store, &attempt.identity).join("artifacts");
                for artifact in &outcome.artifacts {
                    let raw = regular_bytes(&artifacts.join(&artifact.path), RECORD_LIMIT)?;
                    if hash(&raw) != artifact.sha256 {
                        return Err("集成时产物摘要已变化".into());
                    }
                    artifact_contents.insert(
                        artifact.path.clone(),
                        String::from_utf8(raw).map_err(storage_error)?,
                    );
                }
            }
            if let Some(base) = report.candidate_commit.clone() {
                let integration_id = format!("{candidate_id}-{wave}");
                let path = short_root.join(&integration_id);
                let worktree = ManagedWorktree::open(project, &path, &integration_id, &base)?;
                if !edits.is_empty() {
                    let allowed: Vec<_> = batch
                        .iter()
                        .flat_map(|index| view.spec.input.items[*index].write_paths.clone())
                        .collect();
                    let receipt = worktree.apply(
                        &allowed,
                        edits,
                        &directory.join(format!("integration-{wave}.json")),
                    )?;
                    report.candidate_commit = Some(receipt.after);
                }
                candidate = path;
            }
            for (path, content) in &artifact_contents {
                let full = candidate.join(path);
                let mut parent = candidate.clone();
                let parts: Vec<_> = path.split('/').collect();
                for part in parts.iter().take(parts.len() - 1) {
                    parent.push(part);
                    ensure_directory(&parent)?;
                }
                install_exact(&full, content.as_bytes())?;
                candidate_paths.insert(path.clone());
            }
            for index in batch {
                let item = &view.spec.input.items[index];
                candidate_paths.extend(item.write_paths.clone());
                done.insert(item.id.clone());
            }
            report.attempts.extend(completed);
            wave += 1;
        }
        let before = candidate_manifest(&candidate, &candidate_paths)?;
        let log_bytes = bytes(&report.attempts)?;
        let candidate_digest = hash(&bytes(&(
            &view.spec.plan_digest,
            &plan.contract_digest,
            &report.candidate_commit,
            &before,
            hash(&log_bytes),
        ))?);
        report.candidate_digest = Some(candidate_digest.clone());
        install_exact(&directory.join("execution-log.json"), &log_bytes)?;
        let artifact_paths: BTreeSet<_> = artifact_contents.keys().cloned().collect();
        if let Some(commit) = &report.candidate_commit {
            crate::delivery::workspace::verify_managed_candidate(
                &candidate,
                commit,
                &artifact_paths,
            )?;
        } else {
            super::candidate::verify_files(&candidate, &candidate_paths)?;
        }
        install_exact(
            &directory.join("candidate.json"),
            &bytes(&Candidate {
                path: candidate.clone(),
                commit: report.candidate_commit.clone(),
                files: before.clone(),
                digest: candidate_digest.clone(),
                artifacts: artifact_paths.clone(),
            })?,
        )?;
        let acceptance_dir = directory.join("acceptance");
        ensure_directory(&acceptance_dir)?;
        uncertain_exit = true;
        let accepted = run_contract(
            &view.spec.input.acceptance,
            project,
            &acceptance_dir,
            &candidate,
            Identity {
                run_id: format!("{}-{round}", ticket.generation),
                task_id: ticket.task_id.clone(),
                generation: ticket.generation,
                plan_revision: view.plan_revision,
                plan_digest: view.spec.plan_digest.clone(),
                candidate_digest,
                contract_revision: plan.contract_revision,
            },
        )?;
        uncertain_exit = accepted.checks.iter().any(|check| !check.exit_confirmed);
        report.status = match accepted.status {
            CheckStatus::Passed => "passed",
            CheckStatus::Failed => "failed",
            CheckStatus::Blocked => "blocked",
        }
        .into();
        report.acceptance = Some(accepted);
        if before != candidate_manifest(&candidate, &candidate_paths)? {
            return Err("验收期间候选文件已变化".into());
        }
        if let Some(commit) = &report.candidate_commit {
            crate::delivery::workspace::verify_managed_candidate(
                &candidate,
                commit,
                &artifact_paths,
            )?;
        } else {
            super::candidate::verify_files(&candidate, &candidate_paths)?;
        }
        for attempt in &report.attempts {
            checked_attempt(store, &attempt.identity)?;
        }
        let latest = store.read(project, &plan.spec_request_id, None)?;
        let expected = PlanVersion {
            task_id: ticket.task_id.clone(),
            revision: plan.plan_revision,
            plan_digest: plan.plan_digest.clone(),
        };
        if latest.approved_reservation(
            &expected,
            &plan.project_registration_id,
            plan.observed_ledger_revision,
        )? != plan
        {
            return Err("执行期间已批准方案发生变化".into());
        }
        Ok(())
    })();
    if let Err(reason) = execute {
        report.status = "blocked".into();
        report.diagnostic = Some(reason);
    }
    install_exact(&directory.join("report.json"), &bytes(&report)?)?;
    let unknown = uncertain_exit
        || report.attempts.iter().any(|attempt| {
            attempt
                .outcome
                .as_ref()
                .is_none_or(|outcome| outcome.exit_code.is_none())
        });
    ledger
        .ledger()?
        .set_phase(
            &ledger.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.ledger_revision,
            if unknown {
                Phase::RecoveryRequired
            } else {
                Phase::WaitingInput
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(report)
}

#[tauri::command]
pub async fn run_managed_plan(
    app: tauri::AppHandle,
    ticket: ManagedClaimTicket,
    retry_item: Option<String>,
) -> Result<PipelineView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _active = ActiveExecution::begin()?;
        let ledger = app.state::<TaskLedgerState>();
        let projects = app.state::<ProjectStore>();
        let root = app.path().local_data_dir().map_err(storage_error)?;
        let store = SpecStore::at(&root)?;
        let snapshot = observed_occupancy(&ledger)?;
        claimed(&snapshot, &ticket)?;
        let project = &snapshot.active.as_ref().ok_or("缺少当前任务")?.project_id;
        let run = crate::project_context::with_registered_task_project(
            &root,
            &projects,
            project,
            |path, _, registration| {
                prepare_run(
                    &store,
                    &ledger,
                    path,
                    registration,
                    &ticket,
                    retry_item.as_deref(),
                )
            },
        )?;
        run_all(&store, &ledger, run)
    })
    .await
    .map_err(storage_error)?
}

#[tauri::command(async)]
pub fn read_managed_plan_run(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
) -> Result<Option<PipelineView>, String> {
    let snapshot = observed_occupancy(&ledger)?;
    let Some(claim) = claim_view(&snapshot, &ledger.owner_id) else {
        return Ok(None);
    };
    let data = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&data)?;
    let mut report = current_report(&store, &claim)?;
    if let Some(value) = &mut report
        && value.status == "passed"
    {
        let plan = snapshot
            .active
            .as_ref()
            .and_then(|task| task.plan_reservation.as_ref())
            .ok_or("缺少领取方案")?;
        if let Err(reason) = crate::project_context::with_registered_task_project(
            &data,
            &projects,
            &claim.project_id,
            |project, _, registration| verify_delivery(&store, project, registration, plan, value),
        ) {
            value.status = "blocked".into();
            value.diagnostic = Some(reason);
        }
    }
    Ok(report)
}

#[tauri::command(async)]
pub fn read_managed_plan_history(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
    request_id: String,
    revision: u32,
) -> Result<Option<PipelineView>, String> {
    let data = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&data)?;
    crate::project_context::with_registered_task_project(
        &data,
        &projects,
        &project_id,
        |project, _, registration| {
            let spec = store.read(project, &request_id, Some(revision))?;
            let path = store.directory.join(&spec.spec.task_id).join("pipeline");
            if !present(&path)? {
                return Ok(None);
            }
            no_link(&path, true)?;
            let mut generation = 0;
            for (index, entry) in fs::read_dir(&path).map_err(storage_error)?.enumerate() {
                if index >= 256 {
                    return Err("任务运行记录过多，请先归档".into());
                }
                let entry = entry.map_err(storage_error)?;
                no_link(&entry.path(), true)?;
                no_link(&entry.path().join("1"), true)?;
                let name = entry.file_name();
                let number = name
                    .to_str()
                    .and_then(|name| name.parse::<u64>().ok())
                    .ok_or("运行记录编号无效")?;
                let intent: PipelineIntent = read_json(&entry.path().join("1/intent.json"))?;
                if intent.project_registration_id == registration
                    && intent.plan.plan_revision == revision
                    && intent.ticket.task_id == spec.spec.task_id
                    && intent.ticket.generation == number
                {
                    generation = generation.max(number);
                }
            }
            if generation == 0 {
                return Ok(None);
            }
            let claim = ManagedClaimView {
                ticket: ManagedClaimTicket {
                    task_id: spec.spec.task_id,
                    generation,
                    ledger_revision: 0,
                },
                project_id: project_id.clone(),
                request_id: request_id.clone(),
                plan_revision: revision,
                recovery_required: false,
                reserved: false,
                dispatches: vec![],
            };
            let mut report = current_report(&store, &claim)?;
            if let Some(value) = &mut report
                && value.status == "passed"
            {
                let intent: PipelineIntent = read_json(
                    &root(&store, &claim.ticket.task_id, generation)
                        .join(value.round.to_string())
                        .join("intent.json"),
                )?;
                if let Err(reason) =
                    verify_delivery(&store, project, registration, &intent.plan, value)
                {
                    value.status = "blocked".into();
                    value.diagnostic = Some(reason);
                }
            }
            Ok(report)
        },
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileRequest {
    project_id: String,
    request_id: String,
    revision: u32,
    generation: u64,
    round: u32,
    path: String,
}

#[tauri::command(async)]
pub fn preview_managed_plan_file(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    request: FileRequest,
) -> Result<String, String> {
    if request.generation == 0 || !(1..=3).contains(&request.round) || !relative_path(&request.path)
    {
        return Err("产物请求无效".into());
    }
    let data = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&data)?;
    crate::project_context::with_registered_task_project(
        &data,
        &projects,
        &request.project_id,
        |project, _, registration| {
            let view = store.read(project, &request.request_id, Some(request.revision))?;
            let approved = view.approval.as_ref().ok_or("此版本没有批准记录")?;
            if approved.project_registration_id != registration {
                return Err("项目登记已变化".into());
            }
            let base = root(&store, &view.spec.task_id, request.generation);
            no_link(base.parent().ok_or("运行目录无效")?, true)?;
            no_link(&base, true)?;
            let directory = base.join(request.round.to_string());
            no_link(&directory, true)?;
            let intent: PipelineIntent = read_json(&directory.join("intent.json"))?;
            if intent.ticket.task_id != view.spec.task_id
                || intent.ticket.generation != request.generation
                || intent.plan.plan_revision != request.revision
                || intent.project_registration_id != registration
            {
                return Err("产物与当前方案不匹配".into());
            }
            let candidate: Candidate = read_json(&directory.join("candidate.json"))?;
            let digest = candidate
                .files
                .get(&request.path)
                .ok_or("此文件不属于已记录的候选产物")?;
            let prefix = format!(
                "candidate-{}",
                hash(
                    format!(
                        "{}:{}:{}",
                        view.spec.task_id, request.generation, request.round
                    )
                    .as_bytes()
                )
            );
            let valid = if candidate.commit.is_some() {
                (0..view.spec.input.items.len()).any(|wave| {
                    candidate.path
                        == store
                            .directory
                            .parent()
                            .expect("fixed store parent")
                            .join("agentterm-worktrees")
                            .join(format!("{prefix}-{wave}"))
                })
            } else {
                candidate.path == directory.join("artifacts")
            };
            if !valid {
                return Err("候选目录与当前运行不匹配".into());
            }
            no_link(&candidate.path, true)?;
            if file_digest(&candidate.path, &request.path)? != *digest {
                return Err("产物已变化，无法沿用原回执".into());
            }
            let raw = regular_bytes(&candidate.path.join(&request.path), RECORD_LIMIT)?;
            if hash(&raw) != *digest {
                return Err("读取产物期间内容已变化".into());
            }
            String::from_utf8(raw).map_err(|_| "产物不是UTF-8文本".into())
        },
    )
}

fn verify_delivery(
    store: &SpecStore,
    project: &Path,
    registration: &str,
    plan: &PlanReservation,
    report: &PipelineView,
) -> Result<(), String> {
    with_verified_delivery(store, project, registration, plan, report, || Ok(()))
}

fn with_verified_delivery<T>(
    store: &SpecStore,
    project: &Path,
    registration: &str,
    plan: &PlanReservation,
    report: &PipelineView,
    complete: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if report.status != "passed" {
        return Err("必需脚本尚未全部通过，交付继续等待处理".into());
    }
    let _guard = store.locked(false)?;
    let (dir, base) = store.base(project, &plan.spec_request_id)?;
    let view = SpecStore::read_locked(&dir, base, None)?;
    let expected = PlanVersion {
        task_id: report.task_id.clone(),
        revision: plan.plan_revision,
        plan_digest: plan.plan_digest.clone(),
    };
    if view.approved_reservation(&expected, registration, plan.observed_ledger_revision)? != *plan {
        return Err("交付方案已变化".into());
    }
    let directory = root(store, &report.task_id, report.generation).join(report.round.to_string());
    let saved: Candidate = read_json(&directory.join("candidate.json"))?;
    let expected_root = store.directory.parent().ok_or("候选根目录不可读")?;
    let candidate_id = format!(
        "candidate-{}",
        hash(format!("{}:{}:{}", report.task_id, report.generation, report.round).as_bytes())
    );
    let allowed_path = if saved.commit.is_some() {
        (0..view.spec.input.items.len()).any(|wave| {
            saved.path
                == expected_root
                    .join("agentterm-worktrees")
                    .join(format!("{candidate_id}-{wave}"))
        })
    } else {
        saved.path == directory.join("artifacts")
    };
    if !allowed_path {
        return Err("候选产物不在宿主目录内".into());
    }
    no_link(&saved.path, true)?;
    no_link(saved.path.parent().ok_or("候选上级目录不可读")?, true)?;
    let paths = saved.files.keys().cloned().collect();
    if saved.files != candidate_manifest(&saved.path, &paths)?
        || report.candidate_digest.as_deref() != Some(&saved.digest)
        || report.candidate_commit != saved.commit
    {
        return Err("验收后的候选产物已变化，请重新验收".into());
    }
    if let Some(commit) = &saved.commit {
        crate::delivery::workspace::verify_managed_candidate(
            &saved.path,
            commit,
            &saved.artifacts,
        )?;
    } else {
        super::candidate::verify_files(&saved.path, &paths)?;
    }
    let mut items = BTreeSet::new();
    for attempt in &report.attempts {
        if attempt.identity.task_id != report.task_id
            || attempt.identity.generation != report.generation
            || attempt.identity.plan_revision != report.plan_revision
            || !items.insert(attempt.identity.item_id.clone())
            || !view
                .spec
                .input
                .items
                .iter()
                .any(|item| item.id == attempt.identity.item_id)
        {
            return Err("交付中的工作项身份不匹配".into());
        }
        let verified = checked_attempt(store, &attempt.identity)?;
        if bytes(&verified)? != bytes(attempt)? {
            return Err("工作项运行回执已变化".into());
        }
    }
    if items.len() != view.spec.input.items.len() {
        return Err("交付缺少工作项记录".into());
    }
    let log = regular_bytes(&directory.join("execution-log.json"), RECORD_LIMIT)?;
    if log != bytes(&report.attempts)? {
        return Err("执行日志已变化".into());
    }
    let digest = hash(&bytes(&(
        &plan.plan_digest,
        &plan.contract_digest,
        &saved.commit,
        &saved.files,
        hash(&log),
    ))?);
    if digest != saved.digest {
        return Err("候选身份与执行日志不匹配".into());
    }
    let accepted = report.acceptance.as_ref().ok_or("验收回执缺失")?;
    let expected_identity = Identity {
        run_id: format!("{}-{}", report.generation, report.round),
        task_id: report.task_id.clone(),
        generation: report.generation,
        plan_revision: report.plan_revision,
        plan_digest: plan.plan_digest.clone(),
        candidate_digest: saved.digest.clone(),
        contract_revision: plan.contract_revision,
    };
    if accepted.status != CheckStatus::Passed
        || accepted.identity.candidate_digest != saved.digest
        || accepted.identity != expected_identity
        || accepted.checks.len() != view.spec.input.acceptance.checks.len()
    {
        return Err("验收回执不完整".into());
    }
    for (check, receipt) in view
        .spec
        .input
        .acceptance
        .checks
        .iter()
        .zip(&accepted.checks)
    {
        let check_dir = directory.join("acceptance").join(&check.id);
        let raw = regular_bytes(&check_dir.join("stdout.json"), RECORD_LIMIT)?;
        let process: ProcessIdentity = read_json(&check_dir.join("process.json"))?;
        let call: super::invocation::Invocation = read_json(&check_dir.join("invocation.json"))?;
        super::invocation::verify(&call, check, &check_dir, &process)?;
        if receipt.process.as_ref() != Some(&process)
            || receipt.invocation.as_ref() != Some(&call)
            || !receipt.exit_confirmed
            || receipt.stdout_sha256.as_deref() != Some(&hash(&raw))
            || receipt.exit_code != Some(0)
            || receipt.check_id != check.id
        {
            return Err("验收进程回执不一致".into());
        }
        let checked = super::response::validate(
            &raw,
            &accepted.identity,
            &check.id,
            &check.criterion_ids,
            0,
        )?;
        if checked.status != CheckStatus::Passed {
            return Err("验收存在失败或阻塞".into());
        }
        for assertion in &checked.assertions {
            for evidence in &assertion.evidence_refs {
                file_digest(&saved.path, evidence)?;
            }
        }
        for file in std::iter::once(&check.script)
            .chain(&check.dependencies)
            .chain(&check.fixtures)
        {
            if file_digest(&check_dir.join("trusted"), &file.path)? != file.sha256 {
                return Err("冻结验收文件已变化".into());
            }
        }
    }
    complete()
}

#[tauri::command(async)]
pub fn cancel_managed_plan_run(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    ticket: ManagedClaimTicket,
) -> Result<(), String> {
    let _active = ActiveExecution::begin()?;
    let snapshot = observed_occupancy(&ledger)?;
    claimed(&snapshot, &ticket)?;
    if snapshot
        .active
        .as_ref()
        .is_none_or(|task| task.phase != Phase::WaitingInput)
    {
        return Err("执行退出尚未核实，请保留当前记录".into());
    }
    let claim = claim_view(&snapshot, &ledger.owner_id).ok_or("缺少领取")?;
    let store = SpecStore::at(&app.path().local_data_dir().map_err(storage_error)?)?;
    let report = current_report(&store, &claim)?.ok_or("缺少运行回执")?;
    if report.status == "running"
        || report
            .acceptance
            .as_ref()
            .is_some_and(|report| report.checks.iter().any(|check| !check.exit_confirmed))
        || report.attempts.iter().any(|attempt| {
            attempt
                .outcome
                .as_ref()
                .is_none_or(|outcome| outcome.exit_code.is_none())
        })
    {
        return Err("运行状态不完整，不能释放".into());
    }
    for attempt in &report.attempts {
        read_attempt_inner(
            &checked_attempt_directory(&store, &attempt.identity)?,
            &attempt.identity,
            false,
        )?;
    }
    ledger
        .ledger()?
        .release_managed_run(&ticket)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "pipeline_recovery_tests.rs"]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_git_candidate_rejects_unlisted_files_and_directories() {
        let fixture = tempfile::tempdir().unwrap();
        fs::write(fixture.path().join("report.txt"), "25").unwrap();
        let files = BTreeSet::from(["report.txt".into()]);
        super::candidate::verify_files(fixture.path(), &files).unwrap();
        fs::write(fixture.path().join("extra.txt"), "not approved").unwrap();
        assert!(super::candidate::verify_files(fixture.path(), &files).is_err());
        let next = tempfile::tempdir().unwrap();
        fs::write(next.path().join("report.txt"), "25").unwrap();
        fs::create_dir(next.path().join("unknown")).unwrap();
        assert!(super::candidate::verify_files(next.path(), &files).is_err());
    }

    const CHECK: &str = r#"import json,sys,runpy,re
from pathlib import Path
r=json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
root=Path(r['candidateDir'])
page=(root/'summary.html').read_text(encoding='utf-8')
doc=(root/'README.md').read_text(encoding='utf-8')
values={key:int(value) for key,value in re.findall(r'id=[\"\x27](total|search|social)[\"\x27][^>]*>\s*(\d+)',page)}
data=runpy.run_path(str(root/'calculate.py'))['summarize']([{'channel':'search','amount':12},{'channel':'search','amount':5},{'channel':'social','amount':8}])
expected={'total':25,'search':17,'social':8}
def a(id,ok,seen,want,path):
 return {'criterionId':id,'status':'passed' if ok else 'failed','observed':seen,'expected':want,'evidenceRefs':[path],'message':'deterministic assertion'}
checks=[a('UI',values==expected,values,expected,'summary.html'),a('TOTAL',data==expected,data,expected,'calculate.py'),a('DOC',all(str(n) in doc for n in (25,17,8)),doc,'contains 25, 17 and 8','README.md')]
print(json.dumps({'schemaVersion':1,'identity':r['identity'],'checkId':r['checkId'],'assertions':checks}))
"#;

    #[test]
    #[ignore = "runs two real authenticated Claude workers and frozen scripts against a synthetic Git repository"]
    fn real_parallel_demo_detects_wrong_total_and_reuses_the_unaffected_worker() {
        let fixture = tempfile::tempdir().unwrap();
        let data = fixture.path().join("data");
        let project = fixture.path().join("repo");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&project).unwrap();
        fs::write(project.join("check.py"), CHECK).unwrap();
        fs::write(project.join("seed.txt"), "synthetic only\n").unwrap();
        let git = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "commit.gpgSign=false",
                ])
                .args(args)
                .current_dir(&project)
                .output()
                .unwrap();
            assert!(result.status.success(), "Git fixture command failed");
        };
        git(&["init", "-q"]);
        git(&["add", "--", "seed.txt", "check.py"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-qm",
            "demo baseline",
        ]);
        let item =
            |id: &str, goal: &str, path: &str, criterion: &str, deps: Vec<String>| WorkItem {
                id: id.into(),
                goal: goal.into(),
                role: "developer".into(),
                depends_on: deps,
                write_paths: vec![path.into()],
                outputs: vec![format!("{id}.txt")],
                criterion_ids: vec![criterion.into()],
            };
        let input=TaskSpecInput {
            request_id:"parallel-demo".into(),title:"Synthetic channel summary demo".into(),
            goal:"Deliver an HTML summary, Python summarize(records), and usage documentation. Fixed rows: search12, search5, social8. Correct results total25, search17,social8. All numeric outputs are integers.".into(),
            scope:"Only the declared isolated files; no external services. Return a short text artifact describing your output too.".into(),
            criteria:BTreeMap::from([("UI".into(),"HTML outputs exact values 25,17,8".into()),("TOTAL".into(),"sum and channel grouping are correct".into()),("DOC".into(),"Document the verified totals 25,17,8".into())]),
            items:vec![
                item("A","Write summary.html with output elements id='total', id='search', id='social' containing integer text 25,17,8. Use simple standalone HTML.","summary.html","UI",vec![]),
                item("B","Write calculate.py exposing summarize(records) returning a flat dict total,search,social with integer values. Sum amounts and group by channel. The given sample must return total25,search17,social8.","calculate.py","TOTAL",vec![]),
                item("C","Read the supplied integrated summary.html, calculate.py, and upstream artifacts. Write README.md describing usage and the required correct totals 25,17,8. Include the current observed calculate.py behavior if it differs. Keep files independent.","README.md","DOC",vec!["A".into(),"B".into()]),
            ],
            acceptance:ScriptContract{revision:1,checks:vec![ScriptCheck{
                id:"verify".into(),criterion_ids:vec!["UI".into(),"TOTAL".into(),"DOC".into()],assertion:"three exact deterministic checks".into(),
                script:FileReference{path:"check.py".into(),sha256:hash(CHECK.as_bytes())},dependencies:vec![],fixtures:vec![],timeout_seconds:30,
            }]},
        };
        let ledger = TaskLedgerState::default();
        ledger.configure(data.join("ledger.log")).unwrap();
        let store = SpecStore::at(&data).unwrap();
        let saved = store.save(&project, input.clone()).unwrap();
        let registration = "a".repeat(64);
        let base = saved.git_base().unwrap();
        store
            .approve(
                &project,
                &input.request_id,
                &saved.version(),
                &registration,
                base.clone(),
            )
            .unwrap();
        let claim = store
            .claim(
                &project,
                &registration,
                &ledger,
                &ClaimRequest {
                    request_id: input.request_id.clone(),
                    expected: saved.version(),
                    observed_ledger_revision: 0,
                    observed_generation: 0,
                },
            )
            .unwrap();
        let mut run = prepare_run(
            &store,
            &ledger,
            &project,
            &registration,
            &claim.ticket,
            None,
        )
        .unwrap();
        run.reply_fault = Some(|identity, reply| {
            if identity.item_id == "B" {
                let edit = reply
                    .edits
                    .iter_mut()
                    .find(|edit| edit.path == "calculate.py")
                    .unwrap();
                edit.content="def summarize(records):\n    return {'total': 24, 'search': 17, 'social': 8}\n".into();
            }
        });
        let failed = run_all(&store, &ledger, run).unwrap();
        for attempt in &failed.attempts {
            println!(
                "item {}: exit={:?}, diagnostic={:?}",
                attempt.identity.item_id,
                attempt
                    .outcome
                    .as_ref()
                    .and_then(|outcome| outcome.exit_code),
                attempt
                    .outcome
                    .as_ref()
                    .and_then(|outcome| outcome.diagnostic.as_ref())
            );
        }
        if let Some(target) = std::env::var_os("AGENTTERM_DEMO_EVIDENCE") {
            fs::write(
                PathBuf::from(target).join("diagnostic-round.json"),
                bytes(&failed).unwrap(),
            )
            .unwrap();
        }
        assert_eq!(failed.status, "failed", "{:?}", failed.diagnostic);
        assert_eq!(failed.attempts.len(), 3);
        let a = &failed.attempts[0];
        let b = &failed.attempts[1];
        let c = &failed.attempts[2];
        assert_ne!(
            a.process.as_ref().unwrap().pid,
            b.process.as_ref().unwrap().pid
        );
        let moment = |value: &str| chrono::DateTime::parse_from_rfc3339(value).unwrap();
        assert!(moment(&a.started_at) < moment(&b.outcome.as_ref().unwrap().finished_at));
        assert!(moment(&b.started_at) < moment(&a.outcome.as_ref().unwrap().finished_at));
        assert!(moment(&c.started_at) >= moment(&b.outcome.as_ref().unwrap().finished_at));
        let snapshot = observed_occupancy(&ledger).unwrap();
        let plan = snapshot
            .active
            .as_ref()
            .unwrap()
            .plan_reservation
            .as_ref()
            .unwrap();
        assert!(verify_delivery(&store, &project, &registration, plan, &failed).is_err());
        let ticket = claim_view(&snapshot, &ledger.owner_id).unwrap().ticket;
        let repaired = run_all(
            &store,
            &ledger,
            prepare_run(&store, &ledger, &project, &registration, &ticket, Some("B")).unwrap(),
        )
        .unwrap();
        for attempt in &repaired.attempts {
            println!(
                "repaired item {}: exit={:?}, diagnostic={:?}",
                attempt.identity.item_id,
                attempt
                    .outcome
                    .as_ref()
                    .and_then(|outcome| outcome.exit_code),
                attempt
                    .outcome
                    .as_ref()
                    .and_then(|outcome| outcome.diagnostic.as_ref())
            );
        }
        assert_eq!(repaired.status, "passed", "{:?}", repaired.diagnostic);
        assert_eq!(repaired.attempts[0].identity, failed.attempts[0].identity);
        assert_ne!(repaired.attempts[1].identity, failed.attempts[1].identity);
        assert_ne!(repaired.attempts[2].identity, failed.attempts[2].identity);
        verify_delivery(&store, &project, &registration, plan, &repaired).unwrap();
        assert_eq!(
            crate::delivery::workspace::managed_git_base(&project).unwrap(),
            base.unwrap()
        );
        assert!(!project.join("calculate.py").exists());
        println!(
            "Demo verified: two real workers overlap; first total24 fails with exit0; B+C retry, A reused; final25 passes."
        );
        if let Some(target) = std::env::var_os("AGENTTERM_DEMO_EVIDENCE") {
            let target = PathBuf::from(target);
            assert!(target.is_dir());
            fs::write(target.join("first-round.json"), bytes(&failed).unwrap()).unwrap();
            fs::write(
                target.join("repaired-round.json"),
                bytes(&repaired).unwrap(),
            )
            .unwrap();
            let run_dir = root(&store, &repaired.task_id, repaired.generation)
                .join(repaired.round.to_string());
            let candidate: Candidate = read_json(&run_dir.join("candidate.json")).unwrap();
            let exported = target.join("candidate");
            ensure_directory(&exported).unwrap();
            for relative in candidate.files.keys() {
                assert!(relative_path(relative));
                let dest = exported.join(relative);
                fs::create_dir_all(dest.parent().unwrap()).unwrap();
                fs::copy(candidate.path.join(relative), dest).unwrap();
            }
            fs::copy(project.join("check.py"), target.join("check.py")).unwrap();
            fs::copy(
                store.directory.join(&repaired.task_id).join("task.md"),
                target.join("task.md"),
            )
            .unwrap();
            fs::copy(
                run_dir.join("execution-log.json"),
                target.join("execution-log.json"),
            )
            .unwrap();
            fs::copy(
                run_dir.join("acceptance/report.json"),
                target.join("acceptance.json"),
            )
            .unwrap();
        }
    }
}

#[tauri::command]
pub async fn accept_managed_plan_delivery(
    window: tauri::WebviewWindow,
    ticket: ManagedClaimTicket,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("请在主窗口接收交付".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _active = ActiveExecution::begin()?;
        let app = window.app_handle();
        let ledger = app.state::<TaskLedgerState>();
        let projects = app.state::<ProjectStore>();
        let data = app.path().local_data_dir().map_err(storage_error)?;
        let store = SpecStore::at(&data)?;
        let snapshot = observed_occupancy(&ledger)?;
        let plan = claimed(&snapshot, &ticket)?;
        let claim = claim_view(&snapshot, &ledger.owner_id).ok_or("缺少当前领取")?;
        let report = current_report(&store, &claim)?.ok_or("缺少运行结果")?;
        crate::project_context::with_registered_task_project(
            &data, &projects, &claim.project_id,
            |path, _, registration| verify_delivery(&store, path, registration, plan, &report),
        )?;
        let confirmed = app.dialog()
            .message(format!("脚本验收已通过。接收方案版本 {} 的本次交付，并释放执行位置？", report.plan_revision))
            .title("AgentTerm 接收交付").parent(&window)
            .buttons(MessageDialogButtons::OkCancelCustom("接收交付".into(), "取消".into()))
            .blocking_show();
        if !confirmed { return Ok(false); }
        crate::project_context::with_registered_task_project(
            &data, &projects, &claim.project_id,
            |path, _, registration| with_verified_delivery(&store, path, registration, plan, &report, || {
                claimed(&observed_occupancy(&ledger)?, &ticket)?;
                let delivered = root(&store, &ticket.task_id, ticket.generation)
                    .join(report.round.to_string()).join("delivered.json");
                let receipt = serde_json::json!({
                    "taskId":ticket.task_id, "generation":ticket.generation, "round":report.round,
                    "candidateDigest":report.candidate_digest, "source":"localNativeDialog",
                });
                install_exact(&delivered, &bytes(&receipt)?)?;
                ledger.ledger()?.release_managed_run(&ticket).map_err(|error| error.to_string())?;
                Ok(true)
            }),
        )
    }).await.map_err(storage_error)?
}
