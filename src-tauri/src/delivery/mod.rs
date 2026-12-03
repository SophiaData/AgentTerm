//! Windows Teambition intake and serial delivery with two local human gates.
mod agents;
mod discussion;
mod engine;
mod external;
mod intake;
mod model;
pub(crate) mod pull_requests;
pub(crate) mod run_trace;
mod submissions;
#[cfg(test)]
mod tests;
pub(crate) mod work_inbox;
pub(crate) mod workspace;

use crate::{
    projects::ProjectStore,
    task_commands::TaskLedgerState,
    task_process::{ProcessObservation, observe_process},
};
use chrono::{DateTime, Utc};
use engine::Engine;
use model::{
    Agents, Approval, CONFIG_FILE, CONFIG_LIMIT, Config, Db, Outcome, Registration, SCAN_FILE,
    STATE_FILE, Stage, Task, load_db, read_json, scan_slot, transact, write_json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};

pub(crate) struct ManagedClaudeArtifact(model::Check);

pub(crate) fn managed_script_binary() -> Result<PathBuf, String> {
    external::executable("python")
}

impl ManagedClaudeArtifact {
    pub(crate) fn resolve(
        work: &Path,
        artifacts: &[String],
        writes: &[String],
    ) -> Result<Self, String> {
        let mut command = agents::command(model::Agent::Claude, work)?;
        let position = command
            .args
            .iter()
            .position(|argument| argument == "--json-schema")
            .ok_or("Claude 结果格式参数缺失")?;
        command.args[position + 1] = artifact_schema(artifacts, writes).to_string();
        Ok(Self(command))
    }

    pub(crate) fn run(
        self,
        work: &Path,
        input: Vec<u8>,
        started: impl FnOnce(crate::task_document::ProcessIdentity) -> bool,
    ) -> Result<crate::task_process::CapturedProcessOutput, String> {
        external::tracked(
            self.0,
            work,
            input,
            Duration::from_secs(240),
            &|| false,
            started,
        )
        .map_err(|error| format!("CLI 运行异常：{error:?}"))
    }
}

pub(crate) fn decode_managed_claude_artifact<T: serde::de::DeserializeOwned>(
    output: &[u8],
) -> Result<T, String> {
    let response: serde_json::Value =
        serde_json::from_slice(output).map_err(|_| "Claude 运行回执无法解析")?;
    if response["type"] != "result"
        || response["subtype"] != "success"
        || response["is_error"] != false
    {
        return Err("Claude 未返回成功的结构化运行回执".into());
    }
    serde_json::from_value(response["structured_output"].clone())
        .map_err(|_| "Claude 产物格式与约定不符".into())
}

fn artifact_schema(artifacts: &[String], writes: &[String]) -> serde_json::Value {
    let files = |paths: &[String], minimum: usize| {
        let path = if paths.is_empty() {
            serde_json::json!({"type":"string"})
        } else {
            serde_json::json!({"type":"string","enum":paths})
        };
        serde_json::json!({"type":"array","minItems":minimum,"maxItems":paths.len(),"items":{
            "type":"object","properties":{"path":path,"content":{"type":"string"}},"required":["path","content"],"additionalProperties":false
        }})
    };
    serde_json::json!({"type":"object","properties":{
        "artifacts":files(artifacts,artifacts.len()),"edits":files(writes,usize::from(!writes.is_empty()))
    },"required":["artifacts","edits"],"additionalProperties":false})
}

pub(crate) fn is_managed(task: &str) -> bool {
    task.starts_with(model::PREFIX)
}

pub(crate) fn require_manual(task: &str) -> Result<(), String> {
    if is_managed(task) {
        Err("接单任务请在 Teambition 交付卡片中操作".into())
    } else {
        Ok(())
    }
}

fn worker_lock(root: &std::path::Path) -> Result<crate::journal::JournalLock, String> {
    crate::journal::lock(&root.join("agentterm-delivery-worker.lock"), true)
        .map_err(|_| "另一 AgentTerm 正在更新同一接单队列".into())
}

#[derive(Default)]
pub(crate) struct Delivery {
    root: OnceLock<PathBuf>,
    gate: Mutex<()>,
    stopping: AtomicBool,
    error: Mutex<Option<String>>,
    scan_error: Mutex<Option<String>>,
    submission_error: Mutex<Option<String>>,
    scan_gate: Mutex<()>,
    scanning: AtomicBool,
    notice: Mutex<String>,
    scan_backoff: Mutex<Option<(i64, Instant)>>,
    paused: Mutex<Option<bool>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeliveryView {
    supported: bool,
    enabled: bool,
    workspace_scope: Option<String>,
    config_path: PathBuf,
    settings: Option<SettingsView>,
    config_error: Option<String>,
    scan_error: Option<String>,
    scanning: bool,
    paused: bool,
    last_scan_slot: Option<i64>,
    last_scan_at: Option<DateTime<Utc>>,
    error: Option<String>,
    occupancy: Option<Occupancy>,
    ledger_error: Option<String>,
    active: Option<TaskView>,
    entries: Vec<TaskView>,
    parent_ids: BTreeMap<String, String>,
    submissions: Option<submissions::View>,
    submission_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    version: String,
    preview_only: bool,
    source_project: String,
    source_executor: String,
    github_repo: String,
    project_dir: PathBuf,
    base_ref: String,
    writable_roots: Vec<String>,
    only_task_ids: Vec<String>,
    agents: Agents,
    configured_checks: bool,
}

impl SettingsView {
    fn from_config(config: &Config) -> Result<Self, String> {
        Ok(Self {
            version: model::json_digest(config)?,
            preview_only: config.preview_only,
            source_project: config.source_project.clone(),
            source_executor: config.source_executor.clone(),
            github_repo: config.github_repo.clone(),
            project_dir: config.project_dir.clone(),
            base_ref: config.base_ref.clone(),
            writable_roots: config.writable_roots.clone(),
            only_task_ids: config.only_task_ids.clone(),
            agents: config.agents.clone(),
            configured_checks: config.validate_execution().is_ok(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Occupancy {
    task_id: String,
    generation: u64,
    project_id: String,
    owner: Option<String>,
    managed: bool,
    plan_task: bool,
    phase: &'static str,
    title: Option<String>,
    recovery_required: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetupRequest {
    version: Option<String>,
    preview_only: bool,
    source_project: String,
    source_executor: String,
    github_repo: String,
    only_task_ids: Vec<String>,
    project_id: Option<String>,
    base_ref: String,
    writable_roots: Vec<String>,
    agents: Agents,
    unit_script: Option<String>,
    integration_script: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IntakeLookup {
    id: String,
    title: Option<String>,
    reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskView {
    id: String,
    task: Task,
    plan_version: Option<String>,
    observed_only: bool,
}

impl TaskView {
    fn new(id: String, task: Task) -> Self {
        let plan_version = task
            .flow
            .as_ref()
            .and_then(|flow| flow.plan_version(&task.source).ok());
        Self {
            id,
            task,
            plan_version,
            observed_only: false,
        }
    }

    fn observed(source: model::Source, issues: &[model::Issue]) -> Self {
        let (registration, registration_error) = match issues {
            [] => (Registration::Pending, None),
            [issue] => (
                Registration::Linked {
                    issue: issue.clone(),
                },
                None,
            ),
            _ => (
                Registration::Ambiguous,
                Some("同一子任务匹配到多张 Issue".into()),
            ),
        };
        Self {
            id: source.id.clone(),
            task: Task {
                source,
                eligible: true,
                registration,
                known_issue_number: None,
                registration_error,
                flow: None,
            },
            plan_version: None,
            observed_only: true,
        }
    }
}

impl Delivery {
    pub(crate) fn configure(&self, root: PathBuf) -> Result<(), String> {
        self.root
            .set(root)
            .map_err(|_| "交付工作台目录已绑定".into())
    }

    fn root(&self) -> Result<&std::path::Path, String> {
        self.root
            .get()
            .map(PathBuf::as_path)
            .ok_or_else(|| "交付工作台本机数据目录不可用".into())
    }

    fn config(&self) -> Result<Option<Config>, String> {
        let config: Option<Config> = read_json(&self.root()?.join(CONFIG_FILE), CONFIG_LIMIT)?;
        if let Some(config) = &config {
            config.validate()?;
        }
        Ok(config)
    }

    fn change_settings(
        &self,
        version: Option<&str>,
        change: impl FnOnce(Option<Config>, &Db) -> Result<Config, String>,
    ) -> Result<(), String> {
        let _worker_gate = self
            .gate
            .try_lock()
            .map_err(|_| "交付步骤正在运行，结束后可以更改接单设置")?;
        let _scan_gate = self
            .scan_gate
            .try_lock()
            .map_err(|_| "正在扫描，结束后可以更改接单设置")?;
        let root = self.root()?;
        let _worker = worker_lock(root)?;
        let _submission =
            crate::journal::lock(&root.join("agentterm-submission-worker.lock"), true)
                .map_err(|_| "正在登记任务，回执核对后可以修改接单设置")?;
        let path = root.join(CONFIG_FILE);
        let lock = crate::journal::companion(&path, ".lock");
        let _config =
            crate::journal::lock_with_retry(&lock, true).map_err(|_| "另一操作正在保存接单设置")?;
        let previous = self.config()?;
        let previous_version = previous.as_ref().map(model::json_digest).transpose()?;
        if previous_version.as_deref() != version {
            return Err("接单设置已变化，请重新读取后再保存".into());
        }
        let db = load_db(&root.join(STATE_FILE))?;
        let next = change(previous, &db)?;
        next.validate()?;
        submissions::check_binding(root, &next)?;
        if !db.binding.is_empty() && db.binding != next.identity()? && !db.tasks.is_empty() {
            return Err("来源、执行人或 Issue 仓库已有交付记录，需先核实原绑定".into());
        }
        if !next.preview_only {
            let contract = next.contract()?;
            if db.tasks.values().any(|task| {
                task.flow.as_ref().is_some_and(|flow| {
                    !matches!(flow.stage, Stage::Released | Stage::Abandoned)
                        && flow.contract != contract
                })
            }) {
                return Err(
                    "当前单使用原有目录、基线、测试和写入范围，先在工作台处理当前任务".into(),
                );
            }
        }
        if serde_json::to_vec(&next)
            .map_err(|_| "接单设置无法保存")?
            .len() as u64
            > CONFIG_LIMIT
        {
            return Err("接单设置超出容量".into());
        }
        write_json(&path, &next)?;
        if let Ok(mut error) = self.error.lock() {
            *error = None;
        }
        if let Ok(mut error) = self.scan_error.lock() {
            *error = None;
        }
        if let Ok(mut backoff) = self.scan_backoff.lock() {
            *backoff = None;
        }
        Ok(())
    }

    fn setup(
        &self,
        projects: &ProjectStore,
        window: &tauri::WebviewWindow,
        request: SetupRequest,
    ) -> Result<(), String> {
        self.change_settings(request.version.as_deref(), |previous, _db| {
            let mut config = previous.clone().unwrap_or_else(|| Config::preview(
                request.source_project.clone(), request.source_executor.clone(), request.github_repo.clone(),
            ));
            config.source_project = request.source_project;
            config.source_executor = request.source_executor;
            config.github_repo = request.github_repo;
            config.only_task_ids = request.only_task_ids;
            config.preview_only = request.preview_only;
            config.enabled = true;
            if let Some(project_id) = request.project_id.filter(|_| !request.preview_only) {
                let selected = crate::project_context::registered_execution_project(
                    projects, Path::new(&project_id), None,
                )?;
                let selected_dir = PathBuf::from(selected.path);
                let canonical = selected_dir.canonicalize().map_err(|_| "选定的项目目录已不可访问。")?;
                // Preserve the existing contract spelling when it still resolves to this checkout.
                if !config.project_dir.is_absolute() || config.project_dir.canonicalize().ok().as_ref() != Some(&canonical) {
                    config.project_dir = selected_dir;
                }
            }
            if !request.preview_only {
                config.base_ref = request.base_ref;
                config.writable_roots = request.writable_roots;
                config.agents = request.agents;
            }
            if !config.preview_only {
                let project = workspace::project(&config)?;
                let base = workspace::base(&project, &config)?;
                if let Some(script) = request.unit_script {
                    config.unit = workspace::python_check(&project, &base, &config, script)?;
                }
                if let Some(script) = request.integration_script {
                    config.integration = workspace::python_check(&project, &base, &config, script)?;
                }
                config.validate()?;
                external::verify_checks(&config)?;
                crate::project_context::registered_execution_project(projects, &project, None)?;
                let scope = if config.only_task_ids.is_empty() {
                    "符合条件的全部未完成子任务".to_owned()
                } else {
                    format!("指定的 {} 张未完成子任务", config.only_task_ids.len())
                };
                confirm_in_native_dialog(window, &format!(
                    "启用自动接单\n{} · {}\n范围 {scope}\n扫描后登记或复用 GitHub Issue，执行位置空闲时交给 {} 制定方案。\n开工与上线仍需分别确认。",
                    config.source_executor, config.github_repo, config.agents.planner.label(),
                ))?;
            }
            Ok(config)
        })
    }

    fn engine<'a>(
        &'a self,
        path: &'a std::path::Path,
        config: &'a Config,
        project: &'a std::path::Path,
        app: &'a tauri::AppHandle,
    ) -> Result<Engine<'a>, String> {
        Ok(Engine {
            root: self.root()?,
            path,
            config,
            project,
            projects: app.state::<ProjectStore>().inner(),
            state: app.state::<TaskLedgerState>().inner(),
            now: &Utc::now,
            stopping: &|| false,
            changed: &|| {},
            #[cfg(test)]
            after_test_receipt: &|| Ok(()),
        })
    }

    pub(crate) fn tick(&self, app: &tauri::AppHandle) {
        if !cfg!(windows) || self.stopping.load(Ordering::Acquire) {
            return;
        }
        let slot = scan_slot(Utc::now());
        let is_paused = slot.is_none();
        if let Ok(mut previous) = self.paused.lock()
            && *previous != Some(is_paused)
        {
            *previous = Some(is_paused);
            let _ = app.emit("teambition-delivery-changed", ());
        }
        let Some(slot) = slot else {
            return;
        };
        let Ok(_guard) = self.gate.try_lock() else {
            return;
        };
        let result = (|| {
            if self.stopping.load(Ordering::Acquire) {
                return Ok(());
            }
            let Some(config) = self
                .config()?
                .filter(|config| config.enabled && !config.preview_only)
            else {
                return Ok(());
            };
            let _worker = worker_lock(self.root()?)?;
            let project = workspace::project(&config)?;
            external::verify_checks(&config)?;
            let path = self.root()?.join(STATE_FILE);
            let stopping = || self.stopping.load(Ordering::Acquire);
            let changed = || {
                let _ = app.emit("teambition-delivery-changed", ());
            };
            let engine = Engine {
                stopping: &stopping,
                changed: &changed,
                ..self.engine(&path, &config, &project, app)?
            };
            engine.cycle(slot)
        })();
        if let Ok(mut last) = self.error.lock() {
            *last = result.err();
        }
        self.update(app);
    }

    /// The intake clock drains explicitly queued registrations and collects source tasks.
    /// It never touches execution occupancy or GitHub; the worker owns reconciliation.
    pub(crate) fn scan_tick(&self, app: &tauri::AppHandle) {
        if !cfg!(windows) {
            return;
        }
        let result = submissions::tick(self, &Utc::now);
        let changed = result.as_ref().copied().unwrap_or(true);
        if let Ok(mut error) = self.submission_error.lock() {
            *error = result.err();
        }
        if changed {
            self.update(app);
        }
        if self
            .collect_scan(&Utc::now, false, &|| {
                let _ = app.emit("teambition-delivery-changed", ());
            })
            .unwrap_or(true)
        {
            self.update(app);
        }
    }

    #[cfg(all(test, windows))]
    fn collect_due_scan(&self, now: &dyn Fn() -> chrono::DateTime<Utc>) -> bool {
        self.collect_scan(now, false, &|| {}).unwrap_or(true)
    }

    fn collect_scan(
        &self,
        now: &dyn Fn() -> DateTime<Utc>,
        manual: bool,
        started: &dyn Fn(),
    ) -> Result<bool, String> {
        if self.stopping.load(Ordering::Acquire) {
            return Ok(false);
        }
        let Some(slot) = scan_slot(now()) else {
            return if manual {
                Err("夜间暂停，08:00 后可以扫描".into())
            } else {
                Ok(false)
            };
        };
        let Ok(_guard) = self.scan_gate.try_lock() else {
            return if manual {
                Err("正在扫描，请查看本次扫描结果".into())
            } else {
                Ok(false)
            };
        };
        let Ok(mut backoff) = self.scan_backoff.lock() else {
            return Err("扫描调度暂时不可用".into());
        };
        if !manual
            && backoff.is_some_and(|(previous, retry)| previous == slot && Instant::now() < retry)
        {
            return Ok(false);
        }
        let result: Result<bool, String> = (|| {
            let Some(config) = self.config()?.filter(|config| config.enabled) else {
                if manual {
                    return Err("请先保存接单来源或恢复扫描".into());
                }
                return Ok(false);
            };
            let root = self.root()?;
            let db = load_db(&root.join(STATE_FILE))?;
            let binding = config.identity()?;
            let scope = config.intake_scope()?;
            if (db.binding.is_empty() || db.binding != binding) && !db.tasks.is_empty() {
                return Err("接单来源、负责人或 Issue 仓库与原记录不一致".into());
            }
            let path = root.join(SCAN_FILE);
            // This file coordinates collector processes, independently of the workbench lock.
            let _lock =
                crate::journal::lock_with_retry(&crate::journal::companion(&path, ".lock"), true)
                    .map_err(|_| "另一 AgentTerm 正在读取 Teambition 子任务")?;
            let collected = !manual
                && intake::read_scan(&path)?
                    .is_some_and(|scan| scan.valid_for(&db, &binding, &scope, slot));
            if !manual
                && !scan_required(
                    &db,
                    &config,
                    &scope,
                    slot,
                    collected,
                    backoff.map(|(previous, _)| previous),
                )
            {
                return Ok(false);
            }
            let cancelled =
                || self.stopping.load(Ordering::Acquire) || scan_slot(now()) != Some(slot);
            let api = external::Sources {
                config: &config,
                cwd: root,
                cancelled: &cancelled,
            };
            self.scanning.store(true, Ordering::Release);
            started();
            let mut snapshot = intake::collect(&db, &api, slot)?;
            if cancelled() {
                return Ok(false);
            }
            snapshot.collected_at = Some(now());
            write_json(&path, &snapshot)?;
            Ok(true)
        })();
        self.scanning.store(false, Ordering::Release);
        match result {
            Ok(false) => Ok(false),
            Ok(true) => {
                *backoff = None;
                if let Ok(mut last) = self.scan_error.lock() {
                    *last = None;
                }
                Ok(true)
            }
            Err(error) => {
                *backoff = Some((slot, Instant::now() + Duration::from_secs(60)));
                if let Ok(mut last) = self.scan_error.lock() {
                    *last = Some(error.clone());
                }
                Err(error)
            }
        }
    }

    fn update(&self, app: &tauri::AppHandle) {
        let ledger = app.state::<TaskLedgerState>();
        if let Ok(true) = work_inbox::capture(self, ledger.inner()) {
            let _ = app.emit("work-inbox-changed", ());
        }
        let view = self.view(ledger.inner());
        let _ = app.emit("teambition-delivery-changed", ());
        let Ok(view) = view else {
            return;
        };
        if !view.enabled {
            if let Ok(mut notice) = self.notice.lock()
                && !notice.is_empty()
            {
                notice.clear();
                let _ = app.emit("teambition-delivery-attention", "");
            }
            return;
        }
        let active = view.active.as_ref().and_then(|item| {
            let flow = item.task.flow.as_ref()?;
            if let Some(reason) = &flow.hold {
                Some(format!("{} · {reason}", item.task.source.title))
            } else if !item.task.eligible || item.task.issue().is_err() {
                Some(format!("{} · 来源或 Issue 需核实", item.task.source.title))
            } else if matches!(flow.stage, Stage::PlanApproval | Stage::ReleaseApproval) {
                Some(format!(
                    "{} · 等待{}审批",
                    item.task.source.title,
                    if flow.stage == Stage::PlanApproval {
                        "开工"
                    } else {
                        "上线"
                    }
                ))
            } else {
                None
            }
        });
        let ambiguous = view
            .entries
            .iter()
            .find(|entry| matches!(entry.task.registration, Registration::Ambiguous))
            .map(|entry| format!("{} · Issue 登记待核实", entry.task.source.title));
        let submission = view.submissions.as_ref().and_then(|submissions| {
            submissions
                .entries
                .iter()
                .find(|entry| entry.attempts >= model::TRIES && entry.task_id.is_none())
                .map(|entry| format!("{} · 任务登记已挂起，请核对原请求", entry.input.title))
        });
        let text = active
            .or(ambiguous)
            .or(submission)
            .or(view.submission_error)
            .or(view.error)
            .or(view.scan_error)
            .or(view.ledger_error)
            .unwrap_or_default();
        if let Ok(mut last) = self.notice.lock()
            && *last != text
        {
            *last = text.clone();
            let _ = app.emit("teambition-delivery-attention", &text);
            if !text.is_empty()
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.show();
                let _ =
                    window.request_user_attention(Some(tauri::UserAttentionType::Informational));
            }
        }
    }

    fn view(&self, ledger: &TaskLedgerState) -> Result<DeliveryView, String> {
        let root = self.root()?;
        let (config, mut config_error) = match self.config() {
            Ok(config) => (config, None),
            Err(error) => (None, Some(error)),
        };
        let supported = cfg!(windows);
        let enabled = supported && config.as_ref().is_some_and(|config| config.enabled);
        let error = self.error.lock().ok().and_then(|value| value.clone());
        let mut scan_error = self.scan_error.lock().ok().and_then(|value| value.clone());
        let mut db = load_db(&root.join(STATE_FILE))?;
        let binding = config.as_ref().map(Config::identity).transpose()?;
        if !db.tasks.is_empty() && binding.as_deref() != Some(db.binding.as_str()) {
            config_error
                .get_or_insert_with(|| "交付记录与当前接单来源不符，请核对接单设置。".into());
            db = Db::default();
        }
        let workspace_scope = config_error
            .is_none()
            .then(|| binding.unwrap_or_else(|| "local".into()));
        let (snapshot, ledger_error) =
            match ledger
                .ledger()
                .and_then(|ledger| match ledger.snapshot_with_retry() {
                    Ok(snapshot) => Ok(snapshot),
                    Err(crate::task_ledger::LedgerError::NotInitialized) => Ok(Default::default()),
                    Err(error) => Err(error.to_string()),
                }) {
                Ok(snapshot) => (snapshot, None),
                Err(error) => (crate::task_ledger::Snapshot::default(), Some(error)),
            };
        let active_id = snapshot
            .active
            .as_ref()
            .and_then(|task| task.task_id.strip_prefix(model::PREFIX));
        let occupancy = snapshot
            .active
            .as_ref()
            .filter(|_| active_id.is_none() || workspace_scope.is_some())
            .map(|task| {
                let plan_task = task.plan_reservation.is_some();
                let document = if !plan_task && active_id.is_none() {
                    ledger
                        .document_store(&task.task_id, snapshot.generation)
                        .ok()
                        .and_then(|store| store.snapshot().ok())
                } else {
                    None
                };
                let title = if let Some(id) = active_id {
                    db.tasks.get(id).map(|task| task.source.title.clone())
                } else {
                    document.as_ref().map(|document| document.plan.goal.clone())
                };
                Occupancy {
                    task_id: task.task_id.clone(),
                    generation: snapshot.generation,
                    project_id: task.project_id.clone(),
                    owner: document.map(|document| document.plan.owner),
                    managed: active_id.is_some() || plan_task,
                    plan_task,
                    phase: task.phase.name(),
                    title,
                    recovery_required: task.owner_id != ledger.owner_id
                        || task.phase == crate::task_ledger::Phase::RecoveryRequired,
                }
            });
        let scan =
            match self.current_scan(&db, config.as_ref().filter(|_| workspace_scope.is_some())) {
                Ok(scan) => scan,
                Err(error) => {
                    scan_error = Some(error);
                    None
                }
            };
        let last_scan_slot = scan.as_ref().map(|scan| scan.slot).or(db.scanned_slot);
        let last_scan_at = scan
            .as_ref()
            .and_then(|scan| scan.collected_at)
            .or(db.reconciled_scan_at);
        let mut active = None;
        let mut entries = std::collections::BTreeMap::new();
        for (id, task) in db.tasks {
            if active_id == Some(id.as_str()) {
                active = Some(TaskView::new(id, task));
            } else if task.eligible || task.flow.is_some() {
                entries.insert(id.clone(), TaskView::new(id, task));
            }
        }
        let mut parent_ids = BTreeMap::new();
        if let Some(scan) = scan {
            parent_ids = scan.parent_ids;
            for source in scan.entries {
                if active_id != Some(source.id.as_str()) {
                    let issues = scan
                        .preview_issues
                        .get(&source.id)
                        .map_or(&[][..], Vec::as_slice);
                    entries
                        .entry(source.id.clone())
                        .or_insert_with(|| TaskView::observed(source, issues));
                }
            }
        }
        let (submissions, read_submission_error) = if config.is_some() && workspace_scope.is_some()
        {
            match submissions::read(self) {
                Ok(view) if Some(&view.context) == workspace_scope.as_ref() => (Some(view), None),
                Ok(_) => (None, Some("登记来源已变化，请重新读取工作台。".into())),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        Ok(DeliveryView {
            supported,
            enabled,
            workspace_scope,
            config_path: root.join(CONFIG_FILE),
            settings: config.as_ref().map(SettingsView::from_config).transpose()?,
            config_error,
            scan_error,
            scanning: self.scanning.load(Ordering::Acquire),
            paused: scan_slot(Utc::now()).is_none(),
            last_scan_slot,
            last_scan_at,
            error,
            occupancy,
            ledger_error,
            active,
            entries: entries.into_values().collect(),
            parent_ids,
            submissions,
            submission_error: read_submission_error.or_else(|| {
                self.submission_error
                    .lock()
                    .ok()
                    .and_then(|error| error.clone())
            }),
        })
    }

    fn issue_number(&self, db: &Db, config: &Config, id: &str) -> Result<u64, String> {
        let bound = db.binding == config.identity()?;
        if !model::tb_id(id) || (!db.binding.is_empty() && !bound) {
            return Err("接单链接与当前配置不一致".into());
        }
        if let Some(task) = db.tasks.get(id).filter(|_| bound) {
            return Ok(task.issue()?.number);
        }
        let scan = self
            .current_scan(db, Some(config))?
            .ok_or("尚未核对 Issue")?;
        let Some([issue]) = scan.preview_issues.get(id).map(Vec::as_slice) else {
            return Err("没有唯一匹配的 Issue".into());
        };
        Ok(issue.number)
    }

    fn current_scan(
        &self,
        db: &Db,
        config: Option<&Config>,
    ) -> Result<Option<intake::Scan>, String> {
        let Some(config) = config else {
            return Ok(None);
        };
        let binding = config.identity()?;
        let scope = config.intake_scope()?;
        Ok(intake::read_scan(&self.root()?.join(SCAN_FILE))?
            .filter(|scan| scan.matches_scope(db, &binding, &scope)))
    }

    pub(crate) fn shutdown(&self, timeout: Duration) -> Result<(), String> {
        self.stopping.store(true, Ordering::Release);
        let deadline = Instant::now() + timeout;
        loop {
            match self.gate.try_lock() {
                Ok(_) if self.scan_gate.try_lock().is_ok() => return Ok(()),
                Err(TryLockError::Poisoned(_)) => break,
                _ if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
                _ => break,
            }
        }
        self.stopping.store(false, Ordering::Release);
        Err("AgentTerm 接单仍在保存回执，请稍后重试退出".into())
    }
}

fn scan_required(
    db: &Db,
    config: &Config,
    scope: &str,
    slot: i64,
    collected: bool,
    failed_slot: Option<i64>,
) -> bool {
    failed_slot == Some(slot)
        || (!collected && (config.preview_only || db.needs_scan(slot) || db.intake_scope != scope))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    ConfirmPlan,
    ApproveRelease,
    RecordPublication,
    Recheck,
    RetryExited,
    RepublishPlan,
    Abandon,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    revision: u64,
    target: String,
    action: Action,
    #[serde(default)]
    detail: String,
}

const REPLAN_WITH_PROJECT: &str = "这版方案缺少项目资料快照，请退回方案，按当前项目资料重新制定";

fn validate_request(db: &Db, request: &Request) -> Result<Task, String> {
    let task = db.tasks.get(&request.id).ok_or("接单任务已变化，请刷新")?;
    let flow = task.flow.as_ref().ok_or("任务尚未领取")?;
    if flow.revision != request.revision {
        return Err("交付记录已变化，请刷新后再确认".into());
    }
    let healthy = task.eligible
        && task.issue().is_ok()
        && flow.hold.is_none()
        && flow
            .attempts
            .last()
            .is_none_or(|attempt| !attempt.outcome.unresolved());
    let valid = match request.action {
        Action::ConfirmPlan => {
            if flow.stage == Stage::PlanApproval && flow.project_context.is_none() {
                return Err(REPLAN_WITH_PROJECT.into());
            }
            healthy
                && flow.stage == Stage::PlanApproval
                && flow.plan_version(&task.source)? == request.target
        }
        Action::ApproveRelease => {
            healthy
                && flow.stage == Stage::ReleaseApproval
                && flow.plan_is_approved(&task.source)
                && flow.tested()
                && flow.reported.as_ref() == Some(&flow.head)
                && flow.head == request.target
        }
        Action::RecordPublication => {
            flow.hold.is_none()
                && flow.publication_is_approved()
                && flow.head == request.target
                && model::text(&request.detail, 512)
        }
        Action::Recheck => flow.hold.is_some() && flow.head == request.target,
        Action::RetryExited => {
            flow.hold.is_some()
                && flow.head == request.target
                && flow.attempts.last().is_some_and(|attempt| {
                    attempt.outcome == Outcome::Uncertain
                        && flow.tries(&attempt.step) < model::TRIES
                })
        }
        Action::RepublishPlan => {
            healthy
                && flow.stage == Stage::PlanApproval
                && flow.plan_version(&task.source)? == request.target
        }
        Action::Abandon => {
            !matches!(flow.stage, Stage::Released | Stage::Abandoned)
                && flow.head == request.target
                && model::text(&request.detail, 512)
        }
    };
    if !valid {
        return Err("任务状态、方案版本或提交 SHA 不满足本次操作，请刷新核实".into());
    }
    Ok(task.clone())
}

fn verify_absence(task: &Task) -> Result<(), String> {
    let flow = task.flow.as_ref().ok_or("任务尚未领取")?;
    if let Some(attempt) = flow
        .attempts
        .last()
        .filter(|attempt| attempt.outcome.unresolved())
        && attempt.process.as_ref().map(observe_process) != Some(ProcessObservation::Exited)
    {
        return Err("旧执行进程未核实退出，保留原占用".into());
    }
    Ok(())
}

impl Delivery {
    fn action(
        &self,
        app: &tauri::AppHandle,
        window: &tauri::WebviewWindow,
        request: &Request,
    ) -> Result<(), String> {
        if !cfg!(windows) || window.label() != "main" || self.stopping.load(Ordering::Acquire) {
            return Err("接单审批只在 Windows 本机主窗口可用".into());
        }
        let _guard = self
            .gate
            .try_lock()
            .map_err(|_| "交付正在更新，稍后刷新再操作")?;
        let _worker = worker_lock(self.root()?)?;
        let config = self
            .config()?
            .filter(|config| config.enabled && !config.preview_only)
            .ok_or("请先启用 Teambition 接单")?;
        let path = self.root()?.join(STATE_FILE);
        let state = app.state::<TaskLedgerState>();
        let ledger = state.ledger()?;
        let mut snapshot = ledger.snapshot().map_err(|error| error.to_string())?;
        let active = snapshot.active.as_ref().ok_or("当前没有接单任务")?;
        let db = load_db(&path)?;
        let task = validate_request(&db, request)?;
        let flow = task.flow.as_ref().ok_or("任务尚未领取")?;
        if active.task_id != task.id()
            || snapshot.generation != flow.generation
            || db.binding != config.identity()?
            || flow.contract != config.contract()?
        {
            return Err("账本、配置与当前任务不一致".into());
        }
        if matches!(
            request.action,
            Action::Recheck | Action::RetryExited | Action::Abandon
        ) {
            verify_absence(&task)?;
        }
        let action = match request.action {
            Action::ConfirmPlan => "确认开工方案",
            Action::ApproveRelease => "批准上线",
            Action::RecordPublication => "记录已手动发布并释放任务",
            Action::Recheck => "核实旧执行并接回",
            Action::RetryExited => "放弃缺失的旧回执并重试原步骤",
            Action::RepublishPlan => "退回当前方案，要求重新制定",
            Action::Abandon => "结束任务并释放占用",
        };
        let title: String = task
            .source
            .title
            .chars()
            .filter(|character| !character.is_control())
            .take(60)
            .collect();
        let message = format!("{action}\n任务 {title}\n版本 {}", request.target);
        confirm_in_native_dialog(window, &message)?;
        let current_config = self.config()?.ok_or("接单配置已变化，请重新核实")?;
        if model::json_digest(&current_config)? != model::json_digest(&config)? {
            return Err("接单配置已变化，请重新核实".into());
        }
        let project = workspace::project(&config)?;
        let engine = self.engine(&path, &config, &project, app)?;
        let approval = Approval {
            target: request.target.clone(),
            at: Utc::now(),
            method: "nativeWindowsDialog".into(),
        };
        if matches!(request.action, Action::ConfirmPlan | Action::ApproveRelease)
            || matches!(request.action, Action::RetryExited)
        {
            workspace::verify(flow, &task.id(), true)?;
            let stopped = || self.stopping.load(Ordering::Acquire);
            let api = engine.api(&stopped);
            let identity = api.identity()?;
            if db.executor_id.as_ref() != Some(&identity.user_id) {
                return Err("登录身份已变化，无法确认任务版本".into());
            }
            if api
                .source(&task.source.id, &identity)?
                .as_ref()
                .map(model::json_digest)
                .transpose()?
                != Some(model::json_digest(&task.source)?)
            {
                return Err("Teambition 任务已改动、改派或完结，请刷新后审批".into());
            }
            api.verify_issue(&task)?;
            workspace::verify(flow, &task.id(), true)?;
        }
        if matches!(request.action, Action::RecordPublication) {
            workspace::verify(flow, &task.id(), true)?;
        }
        if matches!(
            request.action,
            Action::Recheck | Action::RetryExited | Action::Abandon
        ) {
            verify_absence(&task)?;
        }
        if !matches!(request.action, Action::Recheck) {
            let stopped = || self.stopping.load(Ordering::Acquire);
            let api = engine.api(&stopped);
            snapshot = engine.reown_with(&ledger, snapshot, &task, &api)?;
        }
        let persist_action = || transact(&path, |db| apply_verified_action(db, request, approval));
        if matches!(request.action, Action::ConfirmPlan) {
            let planned = flow.project_context.as_ref().ok_or(REPLAN_WITH_PROJECT)?;
            crate::project_context::with_current_execution_context(
                engine.root,
                engine.projects,
                &flow.project_id,
                &project,
                planned,
                persist_action,
            )?;
        } else {
            persist_action()?;
        }
        if matches!(request.action, Action::RecordPublication | Action::Abandon) {
            let db = load_db(&path)?;
            let task = db.tasks.get(&request.id).ok_or("交付终态记录缺失")?;
            engine.release(&ledger, snapshot, task)?;
        }
        Ok(())
    }
}

fn apply_verified_action(db: &mut Db, request: &Request, approval: Approval) -> Result<(), String> {
    let mut task = validate_request(db, request)?;
    let flow = task.flow.as_mut().ok_or("任务尚未领取")?;
    match request.action {
        Action::ConfirmPlan => {
            flow.plan_approval = Some(approval);
            flow.next_item()?;
        }
        Action::ApproveRelease => {
            flow.release_approval = Some(approval);
            flow.stage = Stage::Approved;
        }
        Action::RecordPublication => {
            flow.stage = Stage::Released;
            flow.disposition = Some(request.detail.clone());
        }
        Action::Recheck => {
            if let Some(attempt) = flow.attempts.last_mut()
                && attempt.outcome == Outcome::Uncertain
            {
                attempt.outcome = Outcome::Running;
            }
            flow.hold = None;
        }
        Action::RetryExited => {
            let attempt = flow.attempts.last_mut().ok_or("缺少待核实的执行尝试")?;
            attempt.outcome = Outcome::Failed;
            attempt.summary = "已核实旧进程退出。用户选择在同一基线上重试原步骤".into();
            flow.hold = None;
            if flow.stage != Stage::Plan && !flow.plan_is_approved(&task.source) {
                intake::restart_plan(flow, &task.source);
            }
        }
        Action::RepublishPlan => {
            intake::restart_plan(flow, &task.source);
            flow.plan_cycle_start = flow.attempts.len();
            flow.feedback = Some("用户退回了原方案，请修订接口、任务项或验收清单".into());
        }
        Action::Abandon => {
            if let Some(attempt) = flow
                .attempts
                .last_mut()
                .filter(|attempt| attempt.outcome.unresolved())
            {
                attempt.outcome = Outcome::Interrupted;
                attempt.summary = "已核实旧进程退出；用户结束任务".into();
            }
            flow.stage = Stage::Abandoned;
            flow.hold = None;
            flow.disposition = Some(request.detail.clone());
        }
    }
    flow.revision += 1;
    db.tasks.insert(request.id.clone(), task);
    Ok(())
}

#[cfg(windows)]
fn confirm_in_native_dialog(window: &tauri::WebviewWindow, message: &str) -> Result<(), String> {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            IDOK, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MB_SETFOREGROUND, MessageBoxW,
        },
        core::{HSTRING, PCWSTR, w},
    };
    let hwnd = window.hwnd().map_err(|_| "无法取得当前审批窗口")?;
    let message = HSTRING::from(message);
    let result = unsafe {
        MessageBoxW(
            Some(hwnd),
            PCWSTR(message.as_ptr()),
            w!("AgentTerm 人工审批"),
            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        )
    };
    if result == IDOK {
        Ok(())
    } else {
        Err("本次人工操作已取消".into())
    }
}

#[cfg(not(windows))]
fn confirm_in_native_dialog(_: &tauri::WebviewWindow, _: &str) -> Result<(), String> {
    Err("本机人工审批需要 Windows".into())
}

#[tauri::command(async)]
pub(crate) fn delivery_view(
    delivery: tauri::State<'_, Delivery>,
    ledger: tauri::State<'_, TaskLedgerState>,
) -> Result<DeliveryView, String> {
    delivery.view(&ledger)
}

fn require_window(window: &tauri::WebviewWindow) -> Result<(), String> {
    if !cfg!(windows) || window.label() != "main" {
        return Err("接单设置及扫描只在 Windows 本机主窗口可用".into());
    }
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn delivery_discussion(
    delivery: tauri::State<'_, Delivery>,
    id: String,
) -> Result<discussion::View, String> {
    discussion::read(&delivery, &id)
}

#[tauri::command(async)]
pub(crate) fn post_delivery_message(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    request: discussion::Post,
) -> Result<discussion::View, String> {
    require_window(&window)?;
    let view = discussion::post(&delivery, request, Utc::now())?;
    let _ = app.emit("teambition-discussion-changed", ());
    Ok(view)
}

#[tauri::command(async)]
pub(crate) fn setup_delivery(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    projects: tauri::State<'_, ProjectStore>,
    request: SetupRequest,
) -> Result<(), String> {
    require_window(&window)?;
    delivery.setup(&projects, &window, request)?;
    delivery.update(&app);
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn set_delivery_enabled(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    enabled: bool,
    version: String,
) -> Result<(), String> {
    require_window(&window)?;
    delivery.change_settings(Some(&version), |previous, _| {
        let mut config = previous.ok_or("请先配置接单来源")?;
        if enabled && !config.preview_only {
            confirm_in_native_dialog(&window, "恢复自动接单并处理当前配置范围内的子任务？")?;
        }
        config.enabled = enabled;
        Ok(config)
    })?;
    delivery.update(&app);
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn scan_delivery_now(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
) -> Result<(), String> {
    require_window(&window)?;
    let result = delivery.collect_scan(&Utc::now, true, &|| {
        let _ = app.emit("teambition-delivery-changed", ());
    });
    delivery.update(&app);
    result.map(|_| ())
}

fn task_id_from_input(input: &str) -> Option<&str> {
    let trimmed = input.trim();
    if model::tb_id(trimmed) {
        return Some(trimmed);
    }
    let path = trimmed
        .strip_prefix("https://www.teambition.com/")
        .or_else(|| trimmed.strip_prefix("https://teambition.com/"))?;
    let path = path.split(['?', '#']).next()?.trim_end_matches('/');
    let (prefix, id) = path
        .rsplit_once("/task/")
        .or_else(|| path.strip_prefix("task/").map(|id| ("", id)))?;
    (model::tb_id(id) && (prefix.is_empty() || prefix.starts_with("project/"))).then_some(id)
}

#[tauri::command(async)]
pub(crate) fn task_creation_options(
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    context: String,
    cursor: Option<String>,
) -> Result<submissions::Options, String> {
    require_window(&window)?;
    submissions::options(&delivery, &context, cursor)
}

#[tauri::command(async)]
pub(crate) fn submit_delivery_task(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    context: String,
    input: submissions::Input,
) -> Result<submissions::Entry, String> {
    require_window(&window)?;
    let entry = submissions::enqueue(&delivery, &context, input, Utc::now())?;
    delivery.update(&app);
    Ok(entry)
}

#[tauri::command(async)]
pub(crate) fn retry_task_submission(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    context: String,
    id: String,
) -> Result<(), String> {
    require_window(&window)?;
    submissions::retry(&delivery, &context, &id)?;
    delivery.update(&app);
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn open_task_submission(
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    context: String,
    id: String,
    parent: Option<bool>,
) -> Result<(), String> {
    require_window(&window)?;
    submissions::open(&delivery, &context, &id, parent.unwrap_or(false))
}

#[tauri::command(async)]
pub(crate) fn lookup_delivery_task(
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    input: String,
) -> Result<IntakeLookup, String> {
    require_window(&window)?;
    let id = task_id_from_input(&input).ok_or("请输入 Teambition 原单链接或任务 ID")?;
    let config = delivery.config()?.ok_or("请先保存接单来源")?;
    let Some(slot) = scan_slot(Utc::now()) else {
        return Err("夜间暂停，08:00 后可以核对原单".into());
    };
    let _guard = delivery
        .scan_gate
        .try_lock()
        .map_err(|_| "正在扫描，请等本次扫描结束")?;
    let version = model::json_digest(&config)?;
    if delivery
        .config()?
        .as_ref()
        .map(model::json_digest)
        .transpose()?
        .as_deref()
        != Some(version.as_str())
    {
        return Err("接单设置已变化，请重新查找".into());
    }
    let api = external::Sources {
        config: &config,
        cwd: delivery.root()?,
        cancelled: &|| {
            delivery.stopping.load(Ordering::Acquire) || scan_slot(Utc::now()) != Some(slot)
        },
    };
    let (reason, title) = api.inspect(id)?;
    Ok(IntakeLookup {
        id: id.into(),
        title,
        reason,
    })
}

#[tauri::command(async)]
pub(crate) fn delivery_action(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    request: Request,
) -> Result<DeliveryView, String> {
    delivery.action(&app, &window, &request)?;
    delivery.update(&app);
    delivery.view(app.state::<TaskLedgerState>().inner())
}

#[tauri::command(async)]
pub(crate) fn reveal_delivery_worktree(
    delivery: tauri::State<'_, Delivery>,
    id: String,
    commit: String,
) -> Result<(), String> {
    let config = delivery.config()?.ok_or("接单配置不可用")?;
    let db = load_db(&delivery.root()?.join(STATE_FILE))?;
    if !model::tb_id(&id) || db.binding != config.identity()? {
        return Err("交付任务与当前配置不一致".into());
    }
    let task = db.tasks.get(&id).ok_or("找不到接单任务")?;
    let flow = task.flow.as_ref().ok_or("工作树尚未创建")?;
    let expected = intake::worktree_path(
        config.data_dir.as_deref().unwrap_or(delivery.root()?),
        &task.id(),
    );
    if flow.head != commit || flow.worktree != expected {
        return Err("当前提交或交付目录已变化，请刷新后核对".into());
    }
    workspace::verify(flow, &task.id(), true)?;
    crate::project_files::open_directory(&flow.worktree)
}

#[tauri::command(async)]
pub(crate) fn open_delivery_link(
    delivery: tauri::State<'_, Delivery>,
    id: String,
    issue: bool,
) -> Result<(), String> {
    let config = delivery.config()?.ok_or("接单配置不可用")?;
    let db = load_db(&delivery.root()?.join(STATE_FILE))?;
    let bound = db.binding == config.identity()?;
    if !model::tb_id(&id) || (!db.binding.is_empty() && !bound) {
        return Err("接单链接与当前配置不一致".into());
    }
    let url = if issue {
        let number = delivery.issue_number(&db, &config, &id)?;
        format!(
            "https://github.com/{}/issues/{}",
            config.github_repo, number
        )
    } else {
        let known = bound && db.tasks.contains_key(&id);
        if !known
            && !delivery
                .current_scan(&db, Some(&config))?
                .is_some_and(|scan| scan.entries.iter().any(|source| source.id == id))
        {
            return Err("找不到接单任务".into());
        }
        format!(
            "https://www.teambition.com/project/{}/tasks/scrum/task/{id}",
            config.source_project
        )
    };
    open_https(&url)
}

#[cfg(windows)]
fn open_https(url: &str) -> Result<(), String> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR, w},
    };
    let url = HSTRING::from(url);
    let code = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if code.0 as isize <= 32 {
        Err("系统无法打开任务链接".into())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn open_https(_: &str) -> Result<(), String> {
    Err("Teambition 接单链接在 Windows 工作台打开".into())
}
