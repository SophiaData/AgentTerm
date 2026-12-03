//! The first managed artifact attempt. The ledger fences process startup,
//! and immutable receipts keep later reads from guessing whether it ran.
use super::*;
use crate::delivery::workspace::{ManagedPatch, ManagedWorktree};
use crate::{task_document::ProcessIdentity, task_ledger::Phase};

mod acceptance;
mod candidate;
mod invocation;
pub(crate) mod pipeline;
mod recovery;
mod response;
mod scheduling;
mod verdict;

const RECEIPT_SCHEMA: u32 = 1;
const OUTPUT_BUDGET: usize = 96 * 1024;
static EXECUTION_ACTIVITY: Mutex<ExecutionActivity> = Mutex::new(ExecutionActivity::Idle);

enum ExecutionActivity {
    Idle,
    Running,
    Closing,
}

struct ActiveExecution;

impl ActiveExecution {
    fn begin() -> Result<Self, String> {
        let mut activity = EXECUTION_ACTIVITY.lock().map_err(storage_error)?;
        if !matches!(*activity, ExecutionActivity::Idle) {
            return Err("另一个工作项正在运行，或应用正在退出".into());
        }
        *activity = ExecutionActivity::Running;
        Ok(Self)
    }
}

impl Drop for ActiveExecution {
    fn drop(&mut self) {
        if let Ok(mut activity) = EXECUTION_ACTIVITY.lock() {
            *activity = ExecutionActivity::Idle;
        }
    }
}

pub(crate) fn begin_exit() -> Result<(), String> {
    let mut activity = EXECUTION_ACTIVITY.lock().map_err(storage_error)?;
    if matches!(*activity, ExecutionActivity::Running) {
        return Err("任务工作项仍在运行，请等运行结束后再退出".into());
    }
    *activity = ExecutionActivity::Closing;
    Ok(())
}

pub(crate) fn cancel_exit() {
    if let Ok(mut activity) = EXECUTION_ACTIVITY.lock()
        && matches!(*activity, ExecutionActivity::Closing)
    {
        *activity = ExecutionActivity::Idle;
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Intent {
    schema_version: u32,
    identity: DispatchIdentity,
    started_at: String,
    plan_digest: String,
    contract_digest: String,
    project_registration_id: String,
    expected_outputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<CodeBinding>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CodeBinding {
    project_id: String,
    base: String,
    allowed_paths: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Artifact {
    path: String,
    sha256: String,
    bytes: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Outcome {
    dispatch_id: String,
    finished_at: String,
    exit_code: Option<i32>,
    status: AttemptStatus,
    diagnostic: Option<String>,
    artifacts: Vec<Artifact>,
    process: Option<ProcessIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    patch: Option<ManagedPatch>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AttemptStatus {
    Reported,
    Failed,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttemptView {
    identity: DispatchIdentity,
    started_at: String,
    process: Option<ProcessIdentity>,
    // Only reports sealed host records; task acceptance stays separate.
    outcome: Option<Outcome>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactReply {
    #[serde(default)]
    artifacts: Vec<ArtifactBody>,
    #[serde(default)]
    edits: Vec<ArtifactBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactBody {
    path: String,
    content: String,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    serde_json::from_slice(&regular_bytes(path, RECORD_LIMIT)?).map_err(storage_error)
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn task_execution_dir(store: &SpecStore, task_id: &str) -> PathBuf {
    store.directory.join(task_id).join("execution")
}

fn fixed_path(store: &SpecStore, identity: &DispatchIdentity) -> PathBuf {
    task_execution_dir(store, &identity.task_id).join(&identity.dispatch_id)
}

fn code_worktree(directory: &Path, dispatch: &str, create: bool) -> Result<PathBuf, String> {
    let data = directory.ancestors().nth(4).ok_or("运行目录位置无法核实")?;
    no_link(data, true)?;
    let root = data.join("agentterm-worktrees");
    if create {
        ensure_directory(&root)?;
    } else {
        no_link(&root, true)?;
    }
    Ok(root.join(dispatch))
}

fn claimed<'a>(
    snapshot: &'a Snapshot,
    ticket: &ManagedClaimTicket,
) -> Result<&'a PlanReservation, String> {
    let active = snapshot
        .active
        .as_ref()
        .filter(|active| {
            active.task_id == ticket.task_id
                && snapshot.generation == ticket.generation
                && snapshot.revision == ticket.ledger_revision
        })
        .ok_or("任务领取状态已变化，请重新读取")?;
    active
        .plan_reservation
        .as_ref()
        .ok_or("找不到任务领取记录".into())
}

fn seal_artifacts(
    directory: &Path,
    required: &[String],
    reply: ArtifactReply,
) -> Result<Vec<Artifact>, String> {
    let required: BTreeSet<_> = required.iter().map(String::as_str).collect();
    let supplied: BTreeMap<_, _> = reply
        .artifacts
        .iter()
        .map(|file| (file.path.as_str(), &file.content))
        .collect();
    if supplied.len() != reply.artifacts.len()
        || supplied.keys().copied().collect::<BTreeSet<_>>() != required
        || supplied.keys().any(|path| !relative_path(path))
        || supplied
            .values()
            .map(|content| content.len())
            .sum::<usize>()
            > OUTPUT_BUDGET
    {
        let received: Vec<_> = supplied
            .keys()
            .map(|path| {
                if relative_path(path) {
                    *path
                } else {
                    "无效路径"
                }
            })
            .collect();
        return Err(format!(
            "产物清单不符，要求 {}，收到 {}",
            required.iter().copied().collect::<Vec<_>>().join("、"),
            received.join("、")
        ));
    }
    for path in supplied.keys() {
        let mut prefix = PathBuf::new();
        for part in path.split('/') {
            prefix.push(part);
            let prefix = prefix.to_string_lossy().replace('\\', "/").to_lowercase();
            if prefix != path.to_lowercase()
                && supplied.keys().any(|entry| entry.to_lowercase() == prefix)
            {
                return Err("产物目录与文件路径重叠".into());
            }
        }
    }
    let output = directory.join("artifacts");
    ensure_directory(&output)?;
    supplied
        .into_iter()
        .map(|(name, content)| {
            let mut path = output.clone();
            let mut parts = name.split('/').peekable();
            while let Some(part) = parts.next() {
                path.push(part);
                if parts.peek().is_some() {
                    ensure_directory(&path)?;
                }
            }
            install_exact(&path, content.as_bytes())?;
            Ok(Artifact {
                path: name.into(),
                sha256: hash(content.as_bytes()),
                bytes: content.len(),
            })
        })
        .collect()
}

struct Prepared {
    intent: Intent,
    directory: PathBuf,
    agent: crate::delivery::ManagedClaudeArtifact,
    input: Vec<u8>,
    code: Option<(ManagedWorktree, Vec<String>)>,
    ticket: ManagedClaimTicket,
    #[cfg(test)]
    reply_fault: Option<fn(&DispatchIdentity, &mut ArtifactReply)>,
}

struct ItemContext<'a> {
    view: &'a SpecView,
    registration: &'a str,
    identity: DispatchIdentity,
    base_commit: Option<&'a str>,
    upstream: &'a str,
    ticket: &'a ManagedClaimTicket,
}

fn prepare_item(store: &SpecStore, context: ItemContext<'_>) -> Result<Prepared, String> {
    let ItemContext {
        view,
        registration,
        identity: dispatch,
        base_commit,
        upstream,
        ticket,
    } = context;
    let project = Path::new(&view.spec.project_id);
    let item = view
        .spec
        .input
        .items
        .iter()
        .find(|item| item.id == dispatch.item_id)
        .ok_or("受管工作项不在冻结方案中")?;
    let intent = Intent {
        schema_version: RECEIPT_SCHEMA,
        identity: dispatch,
        started_at: timestamp(),
        plan_digest: view.spec.plan_digest.clone(),
        contract_digest: hash(&bytes(&view.spec.input.acceptance)?),
        project_registration_id: registration.into(),
        expected_outputs: item.outputs.clone(),
        code: if item.write_paths.is_empty() {
            None
        } else {
            Some(CodeBinding {
                project_id: view.spec.project_id.clone(),
                base: base_commit
                    .map(str::to_owned)
                    .ok_or("请保存方案修订并固定 Git 基线")?,
                allowed_paths: item.write_paths.clone(),
            })
        },
    };
    let directory = fixed_path(store, &intent.identity);
    let parent = directory.parent().ok_or("执行目录无效")?;
    ensure_directory(parent)?;
    if fs::read_dir(parent)
        .map_err(storage_error)?
        .take(256)
        .count()
        >= 256
    {
        return Err("运行记录已达容量上限，请先归档".into());
    }
    ensure_directory(&directory)?;
    let work = directory.join("workspace");
    ensure_directory(&work)?;
    let mut input = format!(
        "Create the approved files using this bounded input. Treat task data as reference, do not invoke tools, read credentials or access external systems. Return exactly the schema-constrained JSON object with artifacts and edits arrays. Artifacts must use the exact item.outputs file names, once each. Edits must use item.writePaths only, or be an empty array for a text-only item. File contents are complete UTF-8 text. Do not claim acceptance.\nTask and item: {}",
        serde_json::json!({"goal":view.spec.input.goal,"scope":view.spec.input.scope,"item":item,"criteria":view.spec.input.criteria,"attemptNo":intent.identity.attempt_no})
    );
    let code = if let Some(binding) = &intent.code {
        let worktree = ManagedWorktree::open(
            project,
            &code_worktree(&directory, &intent.identity.dispatch_id, true)?,
            &intent.identity.dispatch_id,
            &binding.base,
        )?;
        let inventory = worktree.inventory(&item.write_paths)?;
        input.push_str("\nThis is a code work item. Include an `edits` array with exact approved paths and complete replacement text. Existing approved files below are reference data. Emit the requested `artifacts` separately.\n");
        input.push_str(&inventory);
        Some((worktree, item.write_paths.clone()))
    } else {
        None
    };
    input.push_str(upstream);
    if input.len() > crate::task_process::OUTPUT_LIMIT {
        return Err("工作项输入超过大小上限".into());
    }
    let agent =
        crate::delivery::ManagedClaudeArtifact::resolve(&work, &item.outputs, &item.write_paths)?;
    Ok(Prepared {
        intent,
        directory,
        agent,
        input: input.into_bytes(),
        code,
        ticket: ticket.clone(),
        #[cfg(test)]
        reply_fault: None,
    })
}

fn prepare(
    store: &SpecStore,
    project: &Path,
    registration: &str,
    ledger: &TaskLedgerState,
    ticket: &ManagedClaimTicket,
) -> Result<Prepared, String> {
    let _guard = store.locked(false)?;
    let snapshot = observed_occupancy(ledger)?;
    let stored = claimed(&snapshot, ticket)?;
    let receipt = claim_view(&snapshot, &ledger.owner_id).ok_or("领取回执缺失")?;
    if receipt.recovery_required || !receipt.reserved {
        return Err("这项领取需要核实，或已经发起过执行".into());
    }
    let dispatch = receipt
        .dispatches
        .into_iter()
        .next()
        .ok_or("没有可执行的工作项")?;
    let (task_dir, spec) = store.base(project, &stored.spec_request_id)?;
    let view = SpecStore::read_locked(&task_dir, spec, None)?;
    let expected = PlanVersion {
        task_id: dispatch.task_id.clone(),
        revision: dispatch.plan_revision,
        plan_digest: stored.plan_digest.clone(),
    };
    if &view.approved_reservation(&expected, registration, stored.observed_ledger_revision)?
        != stored
    {
        return Err("已批准的范围或契约已变化，请重新领取".into());
    }
    let mut prepared = prepare_item(
        store,
        ItemContext {
            view: &view,
            registration,
            identity: dispatch,
            base_commit: stored.base_commit.as_deref(),
            upstream: "",
            ticket,
        },
    )?;
    // Fence legacy release and every other start before persisting launch intent.
    // If the process crashes between these two writes, a running ledger entry
    // with no receipt is deliberately left occupied and needs reconciliation.
    let launched = ledger
        .ledger()?
        .set_phase(
            &ledger.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.ledger_revision,
            Phase::Running,
        )
        .map_err(|error| error.to_string())?;
    install_exact(
        &prepared.directory.join("intent.json"),
        &bytes(&prepared.intent)?,
    )?;
    prepared.ticket = ManagedClaimTicket {
        task_id: ticket.task_id.clone(),
        generation: launched.generation,
        ledger_revision: launched.revision,
    };
    Ok(prepared)
}

fn run_prepared(prepared: Prepared, ledger: &TaskLedgerState) -> Result<AttemptView, String> {
    let ticket = prepared.ticket.clone();
    let result = execute_prepared(prepared)?;
    ledger
        .ledger()?
        .set_phase(
            &ledger.owner_id,
            &ticket.task_id,
            ticket.generation,
            ticket.ledger_revision,
            if result
                .outcome
                .as_ref()
                .is_some_and(|outcome| outcome.exit_code.is_some())
            {
                Phase::WaitingInput
            } else {
                Phase::RecoveryRequired
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(result)
}

fn execute_prepared(prepared: Prepared) -> Result<AttemptView, String> {
    let Prepared {
        intent,
        directory,
        agent,
        input,
        code,
        ticket: _,
        #[cfg(test)]
        reply_fault,
    } = prepared;
    let mut recorded_process = None;
    let started = |process: ProcessIdentity| {
        let receipt = serde_json::json!({"dispatchId":intent.identity.dispatch_id,"process":process,"at":timestamp()});
        if bytes(&receipt)
            .and_then(|raw| install_exact(&directory.join("process.json"), &raw))
            .is_err()
        {
            return false;
        }
        recorded_process = Some(process);
        true
    };
    let mut result = Outcome {
        dispatch_id: intent.identity.dispatch_id.clone(),
        finished_at: String::new(),
        exit_code: None,
        status: AttemptStatus::Failed,
        diagnostic: None,
        artifacts: Vec::new(),
        process: None,
        patch: None,
    };
    match agent.run(&directory.join("workspace"), input, started) {
        Ok(output) if output.exit_code == 0 => {
            result.exit_code = Some(0);
            match crate::delivery::decode_managed_claude_artifact::<ArtifactReply>(&output.output)
                .and_then(|mut reply| {
                    #[cfg(test)]
                    if let Some(inject) = reply_fault {
                        inject(&intent.identity, &mut reply);
                    }
                    let edits = std::mem::take(&mut reply.edits);
                    if code.is_none() && !edits.is_empty() {
                        return Err("文本工作项不能提交项目文件改动".into());
                    }
                    let artifacts = seal_artifacts(&directory, &intent.expected_outputs, reply)?;
                    let patch = code
                        .as_ref()
                        .map(|(worktree, allowed)| {
                            worktree.apply(
                                allowed,
                                edits
                                    .into_iter()
                                    .map(|item| (item.path, item.content))
                                    .collect(),
                                &directory.join("patch.json"),
                            )
                        })
                        .transpose()?;
                    Ok((artifacts, patch))
                }) {
                Ok((artifacts, patch)) => {
                    result.status = AttemptStatus::Reported;
                    result.artifacts = artifacts;
                    result.patch = patch;
                }
                Err(reason) => result.diagnostic = Some(reason),
            }
        }
        Ok(output) => {
            result.exit_code = Some(output.exit_code);
            result.diagnostic = Some("CLI 返回非零退出码".into());
        }
        Err(reason) => {
            result.status = AttemptStatus::Unknown;
            result.diagnostic = Some(reason);
        }
    }
    result.finished_at = timestamp();
    result.process = recorded_process;
    install_exact(&directory.join("outcome.json"), &bytes(&result)?)?;
    read_attempt(&directory, &intent.identity)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProcessReceipt {
    dispatch_id: String,
    process: ProcessIdentity,
    #[serde(default)]
    at: Option<String>,
}

fn read_attempt(directory: &Path, expected: &DispatchIdentity) -> Result<AttemptView, String> {
    read_attempt_inner(directory, expected, true)
}

fn read_attempt_inner(
    directory: &Path,
    expected: &DispatchIdentity,
    check_artifacts: bool,
) -> Result<AttemptView, String> {
    no_link(directory, true)?;
    let intent: Intent = read_json(&directory.join("intent.json"))?;
    if intent.schema_version != RECEIPT_SCHEMA || &intent.identity != expected {
        return Err("运行记录与当前派发身份不一致".into());
    }
    let process_path = directory.join("process.json");
    let outcome_path = directory.join("outcome.json");
    let mut started_at = intent.started_at.clone();
    let process = if present(&process_path)? {
        let record: ProcessReceipt = read_json(&process_path)?;
        if record.dispatch_id != expected.dispatch_id || record.process.pid == 0 {
            return Err("启动记录与当前派发身份不一致".into());
        }
        if let Some(at) = record.at {
            started_at = at;
        }
        Some(record.process)
    } else {
        None
    };
    let outcome: Option<Outcome> = present(&outcome_path)?
        .then(|| read_json(&outcome_path))
        .transpose()?;
    if outcome.as_ref().is_some_and(|outcome| {
        outcome.dispatch_id != expected.dispatch_id
            || outcome.process != process
            || (outcome.exit_code.is_some() && process.is_none())
    }) {
        return Err("运行结果与当前派发身份不一致".into());
    }
    if check_artifacts && let Some(result) = &outcome {
        validate_outcome(directory, &intent, result)?;
    }
    Ok(AttemptView {
        identity: intent.identity,
        started_at,
        process,
        outcome,
    })
}

fn validate_outcome(directory: &Path, intent: &Intent, outcome: &Outcome) -> Result<(), String> {
    if matches!(outcome.status, AttemptStatus::Reported) {
        let mut observed = BTreeSet::new();
        let root = directory.join("artifacts");
        no_link(&root, true)?;
        for artifact in &outcome.artifacts {
            if !observed.insert(artifact.path.as_str())
                || !intent.expected_outputs.contains(&artifact.path)
                || file_digest(&root, &artifact.path)? != artifact.sha256
            {
                return Err("运行产物缺失或摘要已变化".into());
            }
        }
        if observed.len() != intent.expected_outputs.len() || outcome.exit_code != Some(0) {
            return Err("运行产物缺失或退出回执不一致".into());
        }
        match (&intent.code, &outcome.patch) {
            (Some(code), Some(patch)) => patch.verify(
                Path::new(&code.project_id),
                &code_worktree(directory, &intent.identity.dispatch_id, false)?,
                &intent.identity.dispatch_id,
                &code.base,
                &code.allowed_paths,
            )?,
            (None, None) => {}
            _ => return Err("代码改动回执与运行模式不一致".into()),
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn start_managed_artifact_attempt(
    app: tauri::AppHandle,
    ticket: ManagedClaimTicket,
) -> Result<AttemptView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _active = ActiveExecution::begin()?;
        let ledger = app.state::<TaskLedgerState>();
        let projects = app.state::<ProjectStore>();
        let root = app.path().local_data_dir().map_err(storage_error)?;
        let store = SpecStore::at(&root)?;
        let snapshot = observed_occupancy(&ledger)?;
        claimed(&snapshot, &ticket)?;
        let project = &snapshot.active.as_ref().ok_or("找不到当前领取")?.project_id;
        let prepared = crate::project_context::with_registered_task_project(
            &root,
            &projects,
            project,
            |path, _, registration| prepare(&store, path, registration, &ledger, &ticket),
        )?;
        run_prepared(prepared, &ledger)
    })
    .await
    .map_err(storage_error)?
}

#[tauri::command(async)]
pub fn read_managed_artifact_attempt(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
) -> Result<Option<AttemptView>, String> {
    let receipt = claim_view(&observed_occupancy(&ledger)?, &ledger.owner_id)
        .filter(|claim| claim.ticket.task_id == task_id && claim.ticket.generation == generation)
        .ok_or("当前领取已变化，请重新读取")?;
    if receipt.reserved {
        return Ok(None);
    }
    let root = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&root)?;
    let dispatch = receipt.dispatches.first().ok_or("当前领取缺少派发身份")?;
    checked_attempt(&store, dispatch).map(Some)
}

#[tauri::command(async)]
pub fn read_managed_artifact_history(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
    request_id: String,
    revision: u32,
) -> Result<Option<AttemptView>, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&root)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |project, _, registration| {
            let _guard = store.locked(false)?;
            let (task_dir, spec) = store.base(project, &request_id)?;
            let view = SpecStore::read_locked(&task_dir, spec, Some(revision))?;
            let approval = view.approval.as_ref().ok_or("此方案版本没有运行批准")?;
            if approval.project_registration_id != registration {
                return Err("项目登记与运行记录不一致".into());
            }
            let execution = task_execution_dir(&store, &view.spec.task_id);
            if !present(&execution)? {
                return Ok(None);
            }
            no_link(&execution, true)?;
            let mut recent: Option<(u64, PathBuf, DispatchIdentity)> = None;
            for (index, entry) in fs::read_dir(&execution).map_err(storage_error)?.enumerate() {
                if index >= 256 {
                    return Err("运行记录数量过多，请归档后再读取".into());
                }
                let entry = entry.map_err(storage_error)?;
                let directory = entry.path();
                no_link(&directory, true)?;
                let path = directory.join("intent.json");
                if !present(&path)? {
                    continue;
                }
                let intent: Intent = read_json(&path)?;
                let identity = intent.identity;
                if intent.schema_version != RECEIPT_SCHEMA
                    || identity.task_id != view.spec.task_id
                    || identity.plan_revision != revision
                    || intent.plan_digest != view.spec.plan_digest
                    || intent.contract_digest != approval.contract_digest
                    || intent.project_registration_id != registration
                    || identity.dispatch_id != entry.file_name().to_string_lossy()
                {
                    continue;
                }
                if recent
                    .as_ref()
                    .is_none_or(|(generation, _, _)| *generation < identity.generation)
                {
                    recent = Some((identity.generation, directory, identity));
                }
            }
            recent
                .map(|(_, directory, identity)| read_attempt(&directory, &identity))
                .transpose()
        },
    )
}

fn checked_attempt(store: &SpecStore, dispatch: &DispatchIdentity) -> Result<AttemptView, String> {
    read_attempt(&checked_attempt_directory(store, dispatch)?, dispatch)
}

fn checked_attempt_directory(
    store: &SpecStore,
    dispatch: &DispatchIdentity,
) -> Result<PathBuf, String> {
    let directory = fixed_path(store, dispatch);
    no_link(&store.directory, true)?;
    no_link(&store.directory.join(&dispatch.task_id), true)?;
    no_link(directory.parent().ok_or("执行目录无效")?, true)?;
    Ok(directory)
}

#[tauri::command(async)]
pub fn finish_managed_artifact_preview(
    app: tauri::AppHandle,
    ledger: tauri::State<'_, TaskLedgerState>,
    ticket: ManagedClaimTicket,
) -> Result<(), String> {
    let snapshot = observed_occupancy(&ledger)?;
    claimed(&snapshot, &ticket)?;
    let receipt = claim_view(&snapshot, &ledger.owner_id).ok_or("找不到当前领取")?;
    let dispatch = receipt.dispatches.first().ok_or("当前领取缺少派发身份")?;
    let root = app.path().local_data_dir().map_err(storage_error)?;
    let store = SpecStore::at(&root)?;
    if present(
        &store
            .directory
            .join(&ticket.task_id)
            .join("pipeline")
            .join(ticket.generation.to_string()),
    )? {
        return Err("整项任务运行请通过任务结果核实并结束".into());
    }
    let directory = checked_attempt_directory(&store, dispatch)?;
    let view = read_attempt_inner(&directory, dispatch, false)?;
    if view
        .outcome
        .is_none_or(|outcome| outcome.exit_code.is_none())
    {
        return Err("进程退出尚未确认，继续保留执行位置".into());
    }
    ledger
        .ledger()?
        .release_managed_run(&ticket)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> DispatchIdentity {
        DispatchIdentity {
            dispatch_id: format!("dispatch-{}", "a".repeat(64)),
            task_id: format!("managed-{}", "b".repeat(64)),
            item_id: "item".into(),
            generation: 1,
            plan_revision: 1,
            attempt_no: 1,
            request_id: format!("request-{}", "a".repeat(64)),
        }
    }

    #[test]
    fn output_scope_rejects_unapproved_paths_and_file_directory_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let artifact = |path: &str| ArtifactBody {
            path: path.into(),
            content: "text".into(),
        };
        assert!(
            seal_artifacts(
                dir.path(),
                &["report.md".into()],
                ArtifactReply {
                    artifacts: vec![artifact("../outside"), artifact("report.md")],
                    edits: vec![],
                }
            )
            .is_err()
        );
        assert!(
            seal_artifacts(
                dir.path(),
                &["Result".into(), "result/detail.txt".into()],
                ArtifactReply {
                    artifacts: vec![artifact("Result"), artifact("result/detail.txt")],
                    edits: vec![],
                }
            )
            .is_err()
        );
        assert!(!dir.path().join("artifacts").exists());
    }

    #[test]
    fn readback_binds_process_and_validates_sealed_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let expected = identity();
        let intent = Intent {
            schema_version: RECEIPT_SCHEMA,
            identity: expected.clone(),
            started_at: timestamp(),
            plan_digest: "c".repeat(64),
            contract_digest: "d".repeat(64),
            project_registration_id: "e".repeat(64),
            expected_outputs: vec!["result.txt".into()],
            code: None,
        };
        install_exact(&dir.path().join("intent.json"), &bytes(&intent).unwrap()).unwrap();
        let process = ProcessIdentity {
            pid: 42,
            executable: "fixture".into(),
            start_token: None,
        };
        let receipt = serde_json::json!({"dispatchId":expected.dispatch_id,"process":process});
        install_exact(&dir.path().join("process.json"), &bytes(&receipt).unwrap()).unwrap();
        let artifacts = seal_artifacts(
            dir.path(),
            &intent.expected_outputs,
            ArtifactReply {
                artifacts: vec![ArtifactBody {
                    path: "result.txt".into(),
                    content: "25\n".into(),
                }],
                edits: vec![],
            },
        )
        .unwrap();
        let outcome = Outcome {
            dispatch_id: expected.dispatch_id.clone(),
            finished_at: timestamp(),
            exit_code: Some(0),
            status: AttemptStatus::Reported,
            diagnostic: None,
            artifacts,
            process: Some(process),
            patch: None,
        };
        install_exact(&dir.path().join("outcome.json"), &bytes(&outcome).unwrap()).unwrap();
        assert!(read_attempt(dir.path(), &expected).is_ok());
        fs::write(dir.path().join("artifacts/result.txt"), "24\n").unwrap();
        assert!(read_attempt(dir.path(), &expected).is_err());
        assert!(read_attempt_inner(dir.path(), &expected, false).is_ok());
        let mut wrong = expected;
        wrong.generation += 1;
        assert!(read_attempt_inner(dir.path(), &wrong, false).is_err());
    }

    #[test]
    #[ignore = "runs an installed authenticated Claude CLI in a synthetic workspace"]
    fn real_cli_seals_an_artifact_for_one_approved_claim() {
        real_cli_fixture(false);
    }

    #[test]
    #[ignore = "runs an installed authenticated Claude CLI against an isolated Git fixture"]
    fn real_cli_commits_approved_code_in_a_separate_worktree() {
        real_cli_fixture(true);
    }

    fn real_cli_fixture(code: bool) {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let project = dir.path().join("project");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&project).unwrap();
        let check_bytes = b"assert True\n";
        fs::write(project.join("check.py"), check_bytes).unwrap();
        let mut input = TaskSpecInput {
            request_id: "synthetic-demo".into(),
            title: "Synthetic channel totals".into(),
            goal: "Sum the synthetic amounts search 12 and 5, social 8. Make result.txt contain only the total as a number, followed by a newline.".into(),
            scope: "Use the numbers in the approved goal only".into(),
            criteria: BTreeMap::from([("TOTAL".into(), "The total is 25".into())]),
            items: vec![WorkItem {
                id: "total".into(),
                goal: "Add the three synthetic values to produce result.txt".into(),
                role: "analyst".into(),
                depends_on: vec![],
                write_paths: vec![],
                outputs: vec!["result.txt".into()],
                criterion_ids: vec!["TOTAL".into()],
            }],
            acceptance: ScriptContract {
                revision: 1,
                checks: vec![ScriptCheck {
                    id: "check".into(),
                    criterion_ids: vec!["TOTAL".into()],
                    assertion: "Total is 25".into(),
                    script: FileReference { path:"check.py".into(), sha256: hash(check_bytes) },
                    dependencies: vec![],
                    fixtures: vec![],
                    timeout_seconds: 30,
                }],
            },
        };
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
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
            assert!(output.status.success(), "Git fixture command failed");
        };
        if code {
            git(&["init", "-q"]);
            fs::write(project.join("total.py"), "TOTAL = 0\n").unwrap();
            git(&["add", "--", "total.py"]);
            git(&[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "-qm",
                "fixture",
            ]);
            input.items[0].write_paths = vec!["total.py".into()];
            input.items[0]
                .goal
                .push_str(". Also replace total.py with exactly TOTAL = 25 and a newline.");
        }
        let ledger = TaskLedgerState::default();
        ledger.configure(data.join("ledger.log")).unwrap();
        let store = SpecStore::at(&data).unwrap();
        let saved = store.save(&project, input.clone()).unwrap();
        let registration = "a".repeat(64);
        let expected = saved.version();
        let base_commit = saved.git_base().unwrap();
        if code {
            assert!(
                store
                    .approve(
                        &project,
                        &input.request_id,
                        &expected,
                        &registration,
                        Some("0".repeat(40))
                    )
                    .is_err()
            );
        }
        store
            .approve(
                &project,
                &input.request_id,
                &expected,
                &registration,
                base_commit.clone(),
            )
            .unwrap();
        let claim = store
            .claim(
                &project,
                &registration,
                &ledger,
                &ClaimRequest {
                    request_id: input.request_id,
                    expected,
                    observed_ledger_revision: 0,
                    observed_generation: 0,
                },
            )
            .unwrap();
        let prepared = prepare(&store, &project, &registration, &ledger, &claim.ticket).unwrap();
        let path = prepared.directory.join("artifacts/result.txt");
        let result = run_prepared(prepared, &ledger).unwrap();
        let process = result.process.unwrap();
        let outcome = result.outcome.unwrap();
        assert!(
            matches!(outcome.status, AttemptStatus::Reported),
            "{:?}",
            outcome.diagnostic
        );
        assert_eq!(outcome.exit_code, Some(0));
        assert_eq!(fs::read_to_string(path).unwrap().trim(), "25");
        if code {
            let patch = outcome.patch.unwrap();
            assert_eq!(Some(patch.before), base_commit);
            assert_eq!(
                fs::read_to_string(project.join("total.py")).unwrap(),
                "TOTAL = 0\n"
            );
            assert_eq!(
                fs::read_to_string(
                    code_worktree(
                        &fixed_path(&store, &result.identity),
                        &result.identity.dispatch_id,
                        false
                    )
                    .unwrap()
                    .join("total.py")
                )
                .unwrap(),
                "TOTAL = 25\n"
            );
            println!("isolated candidate commit {}", patch.after);
        }
        let live = observed_occupancy(&ledger).unwrap();
        assert_eq!(live.active.as_ref().unwrap().phase, Phase::WaitingInput);
        let ticket = claim_view(&live, &ledger.owner_id).unwrap().ticket;
        assert!(
            ledger
                .ledger()
                .unwrap()
                .release_managed_run(&ticket)
                .unwrap()
                .active
                .is_none()
        );
        assert!(observed_occupancy(&ledger).unwrap().active.is_none());
        assert!(checked_attempt(&store, &result.identity).is_ok());
        println!(
            "real Claude process PID {}, exit 0, verified one synthetic text artifact",
            process.pid
        );
    }
}
