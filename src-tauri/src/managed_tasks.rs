//! M1 task specifications: immutable documents, script contracts and host logs.
//! Saving a specification grants neither execution nor approval.
use crate::{journal, projects::ProjectStore, task_acceptance::*};
use crate::{
    task_commands::TaskLedgerState,
    task_ledger::{LedgerError, ManagedClaimTicket, PlanReservation, Snapshot},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(crate) mod execution;

const RECORD_LIMIT: u64 = 1024 * 1024;
const LOG_LIMIT: u64 = 1024 * 1024;
const TASK_LIMIT: usize = 1000;
pub(crate) const PLAN_LIMIT: u32 = 32;
const PLAN_CONFLICT: &str = "方案已变化，请重新读取当前版本";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItem {
    pub id: String,
    pub goal: String,
    pub role: String,
    pub depends_on: Vec<String>,
    pub write_paths: Vec<String>,
    pub outputs: Vec<String>,
    pub criterion_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSpecInput {
    pub request_id: String,
    pub title: String,
    pub goal: String,
    pub scope: String,
    pub criteria: BTreeMap<String, String>,
    pub items: Vec<WorkItem>,
    pub acceptance: ScriptContract,
}

impl TaskSpecInput {
    pub fn validate(&self) -> Result<(), String> {
        if !token(&self.request_id)
            || !text(&self.title, 240)
            || !text(&self.goal, 8192)
            || !text(&self.scope, 4096)
            || !(1..=8).contains(&self.items.len())
            || self.criteria.values().any(|v| !text(v, 2048))
        {
            return Err("任务文档缺少目标、范围、验收条件或子项".into());
        }
        self.acceptance
            .validate(&self.criteria.keys().cloned().collect::<Vec<_>>())?;
        let ids: BTreeSet<_> = self.items.iter().map(|item| &item.id).collect();
        let names: BTreeSet<_> = self
            .items
            .iter()
            .map(|item| item.id.to_lowercase())
            .collect();
        if ids.len() != self.items.len() || names.len() != self.items.len() {
            return Err("工作项标识重复".into());
        }
        let mut covered = BTreeSet::new();
        for item in &self.items {
            if !token(&item.id)
                || !relative_path(&format!("{}.md", item.id))
                || !text(&item.goal, 4096)
                || !text(&item.role, 120)
                || item.write_paths.len() > 12
                || item.outputs.is_empty()
                || item.outputs.len() > 12
                || item.criterion_ids.is_empty()
                || item.criterion_ids.len() > 24
                || item.depends_on.len() > 8
            {
                return Err("工作项缺少角色、产物或验收条件".into());
            }
            for paths in [&item.write_paths, &item.outputs] {
                let mut unique = BTreeSet::new();
                if paths
                    .iter()
                    .any(|p| !relative_path(p) || !unique.insert(p.to_lowercase()))
                {
                    return Err("工作项文件路径无效或大小写重名".into());
                }
            }
            for check in &self.acceptance.checks {
                for file in std::iter::once(&check.script)
                    .chain(&check.dependencies)
                    .chain(&check.fixtures)
                {
                    if item
                        .write_paths
                        .iter()
                        .any(|path| paths_overlap(path, &file.path))
                    {
                        return Err("工作项不能修改验收脚本、依赖或基准文件，请调整可写范围".into());
                    }
                }
            }
            let mut dependencies = BTreeSet::new();
            if item
                .depends_on
                .iter()
                .any(|id| id == &item.id || !ids.contains(id) || !dependencies.insert(id))
            {
                return Err("工作项存在未知、重复或自依赖".into());
            }
            let mut criteria = BTreeSet::new();
            for id in &item.criterion_ids {
                if !self.criteria.contains_key(id) || !criteria.insert(id) {
                    return Err("工作项关联未知或重复验收条件".into());
                }
                covered.insert(id.clone());
            }
        }
        if covered != self.criteria.keys().cloned().collect() {
            return Err("任务验收条件未全部分配给工作项".into());
        }
        let mut visited = BTreeSet::new();
        loop {
            let before = visited.len();
            for item in &self.items {
                if item.depends_on.iter().all(|id| visited.contains(id)) {
                    visited.insert(item.id.clone());
                }
            }
            if visited.len() == self.items.len() {
                return Ok(());
            }
            if visited.len() == before {
                return Err("工作项依赖存在环".into());
            }
        }
    }
}

fn paths_overlap(left: &str, right: &str) -> bool {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    left == right
        || left.starts_with(&format!("{right}/"))
        || right.starts_with(&format!("{left}/"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSpec {
    pub schema_version: u32,
    pub task_id: String,
    pub project_id: String,
    pub plan_digest: String,
    pub created_at: String,
    pub input: TaskSpecInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostEvent {
    pub sequence: u64,
    pub task_id: String,
    pub plan_digest: String,
    pub at: String,
    pub kind: String,
    pub previous_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    change: Option<PlanChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum PlanChange {
    Revision {
        revision: u32,
        snapshot_digest: String,
        previous_plan_digest: String,
    },
    Approval {
        receipt: PlanApproval,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanApproval {
    plan: PlanVersion,
    project_registration_id: String,
    contract_revision: u32,
    contract_digest: String,
    source: ApprovalSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_commit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ApprovalSource {
    LocalNativeDialog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanVersion {
    task_id: String,
    revision: u32,
    plan_digest: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogRecord {
    event: HostEvent,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    spec: TaskSpec,
    sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecView {
    pub spec: TaskSpec,
    pub plan_revision: u32,
    pub latest_revision: u32,
    pub task_document: String,
    pub item_documents: BTreeMap<String, String>,
    pub events: Vec<HostEvent>,
    pub state: &'static str,
    pub acceptance_status: &'static str,
    pub contract_files_current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    approval: Option<PlanApproval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    claim_check: Option<ClaimCheck>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum ClaimCheck {
    Available { binding: ClaimBinding },
    Occupied,
    Unavailable { reason: String },
}

/// Version and ledger observation for a later claim. No generation has been
/// allocated, and this snapshot cannot authorize a dispatch.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaimBinding {
    plan: PlanVersion,
    project_registration_id: String,
    contract_revision: u32,
    contract_digest: String,
    observed_ledger_revision: u64,
    observed_generation: u64,
    initial_item_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClaimRequest {
    request_id: String,
    expected: PlanVersion,
    observed_ledger_revision: u64,
    observed_generation: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedClaimView {
    ticket: ManagedClaimTicket,
    project_id: String,
    request_id: String,
    plan_revision: u32,
    recovery_required: bool,
    reserved: bool,
    dispatches: Vec<DispatchIdentity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DispatchIdentity {
    dispatch_id: String,
    task_id: String,
    item_id: String,
    generation: u64,
    plan_revision: u32,
    attempt_no: u32,
    request_id: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecList {
    entries: Vec<SpecListEntry>,
    unavailable: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpecListEntry {
    request_id: String,
    title: String,
    #[serde(skip)]
    updated_at: String,
}

impl SpecView {
    fn git_base(&self) -> Result<Option<String>, String> {
        self.spec
            .input
            .items
            .iter()
            .any(|item| !item.write_paths.is_empty())
            .then(|| crate::delivery::workspace::managed_git_base(Path::new(&self.spec.project_id)))
            .transpose()
    }

    fn initial_item_ids(&self) -> Vec<String> {
        let mut ids = self
            .spec
            .input
            .items
            .iter()
            .filter(|item| item.depends_on.is_empty())
            .map(|item| item.id.clone())
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    }

    fn version(&self) -> PlanVersion {
        PlanVersion {
            task_id: self.spec.task_id.clone(),
            revision: self.plan_revision,
            plan_digest: self.spec.plan_digest.clone(),
        }
    }

    fn for_registration(mut self, registration: &str, ledger: &TaskLedgerState) -> Self {
        let Some(approval) = self.approval.as_ref().filter(|_| self.state == "approved") else {
            return self;
        };
        if approval.project_registration_id != registration {
            self.state = "approvalStale";
            return self;
        }
        self.claim_check = Some(match observed_occupancy(ledger) {
            Ok(snapshot) if snapshot.active.is_some() => ClaimCheck::Occupied,
            Ok(snapshot) => ClaimCheck::Available {
                binding: ClaimBinding {
                    plan: approval.plan.clone(),
                    project_registration_id: registration.into(),
                    contract_revision: approval.contract_revision,
                    contract_digest: approval.contract_digest.clone(),
                    observed_ledger_revision: snapshot.revision,
                    observed_generation: snapshot.generation,
                    initial_item_ids: self.initial_item_ids(),
                },
            },
            Err(reason) => ClaimCheck::Unavailable { reason },
        });
        self
    }

    fn approved_reservation(
        &self,
        expected: &PlanVersion,
        registration: &str,
        observed_ledger_revision: u64,
    ) -> Result<PlanReservation, String> {
        check_approval(self, expected, registration)?;
        let approval = self
            .approval
            .as_ref()
            .filter(|_| self.state == "approved")
            .ok_or("请确认当前方案后再领取任务")?;
        if self
            .spec
            .input
            .items
            .iter()
            .any(|item| !item.write_paths.is_empty())
            && approval.base_commit.is_none()
        {
            return Err("此批准未固定 Git 基线，请保存方案修订后重新批准".into());
        }
        Ok(PlanReservation {
            schema_version: 1,
            spec_request_id: self.spec.input.request_id.clone(),
            plan_revision: approval.plan.revision,
            plan_digest: approval.plan.plan_digest.clone(),
            project_registration_id: approval.project_registration_id.clone(),
            contract_revision: approval.contract_revision,
            contract_digest: approval.contract_digest.clone(),
            observed_ledger_revision,
            initial_item_ids: self.initial_item_ids(),
            base_commit: approval.base_commit.clone(),
        })
    }
}

fn dispatch_identity(
    task_id: &str,
    generation: u64,
    plan_revision: u32,
    plan_digest: &str,
    item_id: &str,
    attempt_no: u32,
) -> DispatchIdentity {
    let identity = hash(
        format!(
            "v1\0{task_id}\0{generation}\0{plan_revision}\0{plan_digest}\0{item_id}\0{attempt_no}"
        )
        .as_bytes(),
    );
    DispatchIdentity {
        dispatch_id: format!("dispatch-{identity}"),
        request_id: format!("request-{identity}"),
        task_id: task_id.into(),
        item_id: item_id.into(),
        generation,
        plan_revision,
        attempt_no,
    }
}

fn claim_view(snapshot: &Snapshot, owner: &str) -> Option<ManagedClaimView> {
    let active = snapshot.active.as_ref()?;
    let plan = active.plan_reservation.as_ref()?;
    let task_id = &active.task_id;
    let generation = snapshot.generation;
    let plan_revision = plan.plan_revision;
    let dispatches = plan
        .initial_item_ids
        .iter()
        .map(|item| {
            dispatch_identity(
                task_id,
                generation,
                plan_revision,
                &plan.plan_digest,
                item,
                1,
            )
        })
        .collect();
    Some(ManagedClaimView {
        ticket: ManagedClaimTicket {
            task_id: task_id.clone(),
            generation,
            ledger_revision: snapshot.revision,
        },
        project_id: active.project_id.clone(),
        request_id: plan.spec_request_id.clone(),
        plan_revision,
        recovery_required: active.owner_id != owner
            || active.phase == crate::task_ledger::Phase::RecoveryRequired,
        reserved: active.phase.is_reserved(),
        dispatches,
    })
}

fn observed_occupancy(ledger: &TaskLedgerState) -> Result<Snapshot, String> {
    match ledger.ledger()?.history_snapshot() {
        Ok(snapshot) => Ok(snapshot),
        Err(LedgerError::NotInitialized) => Ok(Snapshot::default()),
        Err(error) => Err(error.to_string()),
    }
}

pub struct SpecStore {
    directory: PathBuf,
}

fn storage_error(_: impl std::fmt::Display) -> String {
    "任务规格或日志读写失败，保留原件待核实".into()
}

fn bytes(value: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(storage_error)
}

fn regular_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    no_link(path, false)?;
    journal::read_bytes(path, limit).map_err(storage_error)
}

fn ensure_directory(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => journal::sync_parent(path).map_err(storage_error)?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(storage_error(error)),
    }
    no_link(path, true)
}

fn present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(storage_error(error)),
    }
}

/// Only missing files in an uncommitted save can be completed; conflicting
/// files and partial tails are never replaced or repaired automatically.
fn install_exact(path: &Path, contents: &[u8]) -> Result<(), String> {
    if present(path)? {
        if regular_bytes(path, RECORD_LIMIT)? != contents {
            return Err("已保存文件与任务规格不一致，拒绝覆盖".into());
        }
        return Ok(());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(storage_error)?;
    file.write_all(contents)
        .and_then(|_| file.sync_all())
        .map_err(storage_error)?;
    journal::sync_parent(path).map_err(storage_error)
}

pub(crate) fn task_identity(project: &str, request: &str) -> String {
    format!(
        "managed-{}",
        hash(format!("{project}\0{request}").as_bytes())
    )
}

fn contract_follows(previous: &TaskSpecInput, next: &TaskSpecInput) -> bool {
    let changed =
        previous.criteria != next.criteria || previous.acceptance.checks != next.acceptance.checks;
    previous.acceptance.revision.checked_add(u32::from(changed)) == Some(next.acceptance.revision)
}

fn make_record(project_id: String, input: TaskSpecInput) -> Result<Record, String> {
    let spec = TaskSpec {
        schema_version: 2,
        task_id: task_identity(&project_id, &input.request_id),
        project_id,
        plan_digest: hash(&bytes(&input)?),
        created_at: chrono::Utc::now().to_rfc3339(),
        input,
    };
    Ok(Record {
        sha256: hash(&bytes(&spec)?),
        spec,
    })
}

fn log_line(event: HostEvent) -> Result<Vec<u8>, String> {
    let mut encoded = bytes(&LogRecord {
        sha256: hash(&bytes(&event)?),
        event,
    })?;
    encoded.push(b'\n');
    Ok(encoded)
}

fn write_snapshot(dir: &Path, record: &Record) -> Result<(), String> {
    let encoded = bytes(record)?;
    if encoded.len() as u64 > RECORD_LIMIT {
        return Err("任务规格超出容量".into());
    }
    install_exact(&dir.join("spec.json"), &encoded)?;
    install_exact(
        &dir.join("task.md"),
        document(&record.spec, None).as_bytes(),
    )?;
    let items = dir.join("items");
    ensure_directory(&items)?;
    for item in &record.spec.input.items {
        install_exact(
            &items.join(format!("{}.md", item.id)),
            document(&record.spec, Some(item)).as_bytes(),
        )?;
    }
    install_exact(
        &dir.join("acceptance-contract.json"),
        &bytes(&record.spec.input.acceptance)?,
    )
}

fn document(spec: &TaskSpec, item: Option<&WorkItem>) -> String {
    let mut output = format!(
        "# {}\n\n任务：{}\n方案摘要：{}\n\n## 目标\n\n{}\n\n## 范围\n\n{}\n",
        spec.input.title,
        spec.task_id,
        spec.plan_digest,
        item.map_or(&spec.input.goal, |i| &i.goal),
        spec.input.scope
    );
    output.push_str("\n## 工作项\n\n");
    for entry in &spec.input.items {
        if item.is_none_or(|i| i.id == entry.id) {
            output.push_str(&format!(
                "- {}：{}；角色：{}；依赖：{}；允许写入：{}；产物：{}\n",
                entry.id,
                entry.goal,
                entry.role,
                entry.depends_on.join("、"),
                entry.write_paths.join("、"),
                entry.outputs.join("、")
            ));
        }
    }
    output.push_str("\n## 脚本验收条件\n\n");
    for (id, description) in &spec.input.criteria {
        if item.is_none_or(|i| i.criterion_ids.contains(id)) {
            output.push_str(&format!("- {id}：{description}\n"));
        }
    }
    for check in &spec.input.acceptance.checks {
        if item.is_none_or(|i| {
            check
                .criterion_ids
                .iter()
                .any(|id| i.criterion_ids.contains(id))
        }) {
            output.push_str(&format!(
                "- 脚本 {}（{}）：{}；摘要 {}\n",
                check.script.path, check.id, check.assertion, check.script.sha256
            ));
        }
    }
    output.push_str("\n## 状态\n\n方案已保存；尚未批准、执行或验收。模型意见不能产生验收通过。\n");
    output
}

impl SpecStore {
    /// The parent is the fixed application data directory, not a UI path.
    pub fn at(parent: &Path) -> Result<Self, String> {
        no_link(parent, true)?;
        Ok(Self {
            directory: parent
                .canonicalize()
                .map_err(storage_error)?
                .join("agentterm-managed-tasks"),
        })
    }

    fn locked(&self, create: bool) -> Result<journal::JournalLock, String> {
        if create {
            ensure_directory(&self.directory)?;
        }
        no_link(&self.directory, true)?;
        let lock = self.directory.join("store.lock");
        if present(&lock)? {
            no_link(&lock, false)?;
        } else {
            let has_records = fs::read_dir(&self.directory)
                .map_err(storage_error)?
                .next()
                .is_some();
            if has_records {
                // Another first writer may just have installed the lock.
                // Existing records without any lock still fail closed.
                no_link(&lock, false).map_err(|_| "已有任务规格但锁文件缺失，保留原件待核实")?;
            }
        }
        journal::lock_with_retry(&lock, create)
            .map_err(|_| "任务规格正被另一操作使用，请重试".into())
    }

    pub fn save(&self, project: &Path, input: TaskSpecInput) -> Result<SpecView, String> {
        input.validate()?;
        if input.acceptance.revision != 1 {
            return Err("初始验收契约必须从版本 1 开始".into());
        }
        no_link(project, true)?;
        let project = project.canonicalize().map_err(storage_error)?;
        let project_id = project.to_string_lossy().into_owned();
        let id = task_identity(&project_id, &input.request_id);
        let _lock = self.locked(true)?;
        let dir = self.directory.join(&id);
        if !present(&dir)? {
            let entries = fs::read_dir(&self.directory).map_err(storage_error)?;
            let mut count = 0;
            for entry in entries.take(TASK_LIMIT + 2) {
                let entry = entry.map_err(storage_error)?;
                if entry.file_name() != "store.lock" {
                    count += 1;
                }
            }
            if count >= TASK_LIMIT {
                return Err("任务规格已达容量上限，请先归档".into());
            }
        }
        ensure_directory(&dir)?;
        let record_path = dir.join("spec.json");
        let record = if present(&record_path)? {
            let previous = read_record(&record_path)?;
            if previous.spec.input != input || previous.spec.project_id != project_id {
                return Err("同一请求已有不同方案，拒绝覆盖或重复创建".into());
            }
            previous
        } else {
            // Check declared files before the first intent is durable. No
            // scripts, model processes, sources or execution slots are touched.
            input.acceptance.verify_files(&project)?;
            make_record(project_id, input)?
        };
        if present(&dir.join("ready"))? {
            return Self::read_locked(&dir, record.spec, None);
        }
        record.spec.input.acceptance.verify_files(&project)?;
        write_snapshot(&dir, &record)?;
        let log = log_line(HostEvent {
            sequence: 1,
            task_id: id,
            plan_digest: record.spec.plan_digest.clone(),
            at: record.spec.created_at.clone(),
            kind: "specSaved".into(),
            previous_digest: "0".repeat(64),
            change: None,
        })?;
        install_exact(&dir.join("events.jsonl"), &log)?;
        // Final marker commits the multi-file snapshot. Its absence is an
        // incomplete save, never an empty/successful task.
        install_exact(&dir.join("ready"), record.sha256.as_bytes())?;
        Self::read_locked(&dir, record.spec, None)
    }

    fn base(&self, project: &Path, request_id: &str) -> Result<(PathBuf, TaskSpec), String> {
        if !token(request_id) {
            return Err("任务请求标识无效".into());
        }
        no_link(project, true)?;
        let project_id = project
            .canonicalize()
            .map_err(storage_error)?
            .to_string_lossy()
            .into_owned();
        let dir = self.directory.join(task_identity(&project_id, request_id));
        no_link(&dir, true)?;
        let record = read_record(&dir.join("spec.json"))?;
        if record.spec.project_id != project_id
            || record.spec.input.request_id != request_id
            || record.spec.input.acceptance.revision != 1
        {
            return Err("任务与项目或请求身份不一致".into());
        }
        Ok((dir, record.spec))
    }

    pub fn read(
        &self,
        project: &Path,
        request_id: &str,
        revision: Option<u32>,
    ) -> Result<SpecView, String> {
        let _lock = self.locked(false)?;
        let (dir, spec) = self.base(project, request_id)?;
        Self::read_locked(&dir, spec, revision)
    }

    fn claim(
        &self,
        project: &Path,
        registration: &str,
        ledger: &TaskLedgerState,
        request: &ClaimRequest,
    ) -> Result<ManagedClaimView, String> {
        let _lock = self.locked(false)?;
        let (dir, spec) = self.base(project, &request.request_id)?;
        let view = Self::read_locked(&dir, spec, None)?;
        let plan = view.approved_reservation(
            &request.expected,
            registration,
            request.observed_ledger_revision,
        )?;
        let snapshot = ledger
            .ledger()?
            .claim_plan(
                &view.spec.task_id,
                &view.spec.project_id,
                &ledger.owner_id,
                request.observed_generation,
                plan,
            )
            .map_err(|error| error.to_string())?;
        claim_view(&snapshot, &ledger.owner_id).ok_or("领取回执缺失，请重新读取".into())
    }

    fn recover_claim(
        &self,
        project: &Path,
        registration: &str,
        ledger: &TaskLedgerState,
        ticket: &ManagedClaimTicket,
        stored_plan: &PlanReservation,
    ) -> Result<ManagedClaimView, String> {
        let _lock = self.locked(false)?;
        let (dir, spec) = self.base(project, &stored_plan.spec_request_id)?;
        let view = Self::read_locked(&dir, spec, None)?;
        let expected = PlanVersion {
            task_id: ticket.task_id.clone(),
            revision: stored_plan.plan_revision,
            plan_digest: stored_plan.plan_digest.clone(),
        };
        if &view.approved_reservation(
            &expected,
            registration,
            stored_plan.observed_ledger_revision,
        )? != stored_plan
        {
            return Err("原领取的方案或验收契约已变化，请核实后取消原领取".into());
        }
        let snapshot = ledger
            .ledger()?
            .change_plan_reservation(&ledger.owner_id, ticket, false)
            .map_err(|error| error.to_string())?;
        claim_view(&snapshot, &ledger.owner_id).ok_or("接回回执缺失，请重新读取".into())
    }

    fn list(&self, project: &Path) -> Result<SpecList, String> {
        let mut list = SpecList::default();
        if !present(&self.directory)? {
            return Ok(list);
        }
        let _lock = self.locked(false)?;
        let project_id = project.to_str().ok_or("项目目录无效")?;
        let directories = fs::read_dir(&self.directory).map_err(storage_error)?;
        for (index, entry) in directories.enumerate() {
            if index > TASK_LIMIT {
                return Err("任务目录超出容量，无法读取完整列表".into());
            }
            let entry = entry.map_err(storage_error)?;
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .filter(|name| name.strip_prefix("managed-").is_some_and(digest))
            else {
                continue;
            };
            match list_entry(&entry.path(), id, project_id) {
                Ok(Some(entry)) => list.entries.push(entry),
                Ok(None) => {}
                Err(_) => list.unavailable += 1,
            }
        }
        list.entries.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then(a.request_id.cmp(&b.request_id))
        });
        Ok(list)
    }

    fn revise(
        &self,
        project: &Path,
        expected: &PlanVersion,
        input: TaskSpecInput,
    ) -> Result<SpecView, String> {
        input.validate()?;
        let _lock = self.locked(false)?;
        let (dir, base) = self.base(project, &input.request_id)?;
        let current = Self::read_locked(&dir, base.clone(), None)?;
        if current.version() != *expected {
            // A lost response can be recovered only for the immediate
            // transition from the exact original version and payload.
            if current.spec.task_id == expected.task_id
                && current.spec.input == input
                && expected.revision.checked_add(1) == Some(current.plan_revision)
                && current.events.iter().any(|event| {
                    matches!(&event.change,
                        Some(PlanChange::Revision { revision, previous_plan_digest, .. })
                            if *revision == current.plan_revision
                                && previous_plan_digest == &expected.plan_digest)
                })
            {
                return Ok(current);
            }
            return Err(PLAN_CONFLICT.into());
        }
        if current.spec.input == input {
            return Ok(current);
        }
        if !contract_follows(&current.spec.input, &input) {
            return Err("变更验收条件或脚本时，契约版本必须递增一次".into());
        }
        if current.plan_revision == PLAN_LIMIT {
            return Err("任务方案已达修订上限，请归档后建立新任务".into());
        }
        input.acceptance.verify_files(project)?;
        let revision = current.plan_revision + 1;
        let revisions = dir.join("revisions");
        ensure_directory(&revisions)?;
        let snapshot = revisions.join(revision.to_string());
        ensure_directory(&snapshot)?;
        let record_path = snapshot.join("spec.json");
        let record = if present(&record_path)? {
            let record = read_record(&record_path)?;
            if record.spec.input != input || record.spec.project_id != base.project_id {
                return Err("存在不同的未提交修订，保留原件待核实".into());
            }
            record
        } else {
            make_record(base.project_id.clone(), input)?
        };
        let candidate = record.spec.plan_digest.clone();
        write_snapshot(&snapshot, &record)?;
        install_exact(&snapshot.join("ready"), record.sha256.as_bytes())?;
        append_event(
            &dir,
            &current,
            candidate,
            "specRevised",
            record.spec.created_at,
            PlanChange::Revision {
                revision,
                snapshot_digest: record.sha256,
                previous_plan_digest: expected.plan_digest.clone(),
            },
        )?;
        Self::read_locked(&dir, base, None)
    }

    fn approve(
        &self,
        project: &Path,
        request_id: &str,
        expected: &PlanVersion,
        registration: &str,
        base_commit: Option<String>,
    ) -> Result<SpecView, String> {
        let _lock = self.locked(false)?;
        let (dir, base) = self.base(project, request_id)?;
        let current = Self::read_locked(&dir, base.clone(), None)?;
        check_approval(&current, expected, registration)?;
        if current.approval.is_some() {
            return Ok(current);
        }
        if current.git_base()? != base_commit {
            return Err("确认期间 Git 基线已变化，请重新确认方案".into());
        }
        let acceptance = &current.spec.input.acceptance;
        let receipt = PlanApproval {
            plan: expected.clone(),
            project_registration_id: registration.into(),
            contract_revision: acceptance.revision,
            contract_digest: hash(&bytes(acceptance)?),
            source: ApprovalSource::LocalNativeDialog,
            base_commit,
        };
        append_event(
            &dir,
            &current,
            expected.plan_digest.clone(),
            "planApproved",
            chrono::Utc::now().to_rfc3339(),
            PlanChange::Approval { receipt },
        )?;
        Self::read_locked(&dir, base, None)
    }

    fn read_locked(
        dir: &Path,
        mut spec: TaskSpec,
        requested_revision: Option<u32>,
    ) -> Result<SpecView, String> {
        verify_ready(dir, &spec)?;
        let mut snapshot = dir.to_path_buf();
        let mut revision = 1;
        let mut approval = None;
        let mut requested = None;
        let events = read_events(dir, &spec)?;
        for event in events.iter().skip(1) {
            match (&*event.kind, &event.change) {
                (
                    "specRevised",
                    Some(PlanChange::Revision {
                        revision: next,
                        snapshot_digest,
                        previous_plan_digest,
                    }),
                ) if *next == revision + 1
                    && *next <= PLAN_LIMIT
                    && previous_plan_digest == &spec.plan_digest =>
                {
                    let documents = read_documents(&snapshot, &spec)?;
                    if requested_revision == Some(revision) {
                        requested = Some((spec.clone(), approval.take(), documents));
                    }
                    let revisions = dir.join("revisions");
                    no_link(&revisions, true)?;
                    snapshot = revisions.join(next.to_string());
                    no_link(&snapshot, true)?;
                    let record = read_record(&snapshot.join("spec.json"))?;
                    if &record.sha256 != snapshot_digest
                        || record.spec.task_id != spec.task_id
                        || record.spec.project_id != spec.project_id
                        || record.spec.input.request_id != spec.input.request_id
                        || record.spec.input == spec.input
                        || record.spec.plan_digest != event.plan_digest
                        || record.spec.created_at != event.at
                        || !contract_follows(&spec.input, &record.spec.input)
                    {
                        return Err("任务修订身份或验收契约版本损坏".into());
                    }
                    verify_ready(&snapshot, &record.spec)?;
                    spec = record.spec;
                    revision = *next;
                    approval = None;
                }
                ("planApproved", Some(PlanChange::Approval { receipt }))
                    if approval.is_none()
                        && receipt.plan.task_id == spec.task_id
                        && receipt.plan.revision == revision
                        && receipt.plan.plan_digest == spec.plan_digest
                        && event.plan_digest == spec.plan_digest
                        && digest(&receipt.project_registration_id)
                        && receipt.contract_revision == spec.input.acceptance.revision
                        && receipt.contract_digest == hash(&bytes(&spec.input.acceptance)?)
                        && receipt
                            .base_commit
                            .as_deref()
                            .is_none_or(crate::delivery::workspace::managed_commit_is_valid) =>
                {
                    approval = Some(receipt.clone());
                }
                _ => return Err("任务日志包含错误版本或未知生命周期事件".into()),
            }
        }
        let latest_revision = revision;
        let plan_revision = requested_revision.unwrap_or(revision);
        let documents = read_documents(&snapshot, &spec)?;
        let (spec, approval, (task_document, item_documents)) = if plan_revision == revision {
            (spec, approval, documents)
        } else {
            requested.ok_or("指定任务版本不存在")?
        };
        let contract_files_current = spec
            .input
            .acceptance
            .verify_files(Path::new(&spec.project_id))
            .is_ok();
        let state = match (plan_revision == latest_revision, approval.is_some()) {
            (false, _) => "superseded",
            (true, true) if !contract_files_current => "approvalStale",
            (true, true) => "approved",
            (true, false) => "saved",
        };
        Ok(SpecView {
            spec,
            plan_revision,
            latest_revision,
            task_document,
            item_documents,
            events,
            state,
            acceptance_status: "notRun",
            contract_files_current,
            approval,
            claim_check: None,
        })
    }
}

fn list_entry(dir: &Path, id: &str, project_id: &str) -> Result<Option<SpecListEntry>, String> {
    no_link(dir, true)?;
    if !present(&dir.join("ready"))? {
        return Ok(None);
    }
    let base = read_record(&dir.join("spec.json"))?.spec;
    if base.project_id != project_id {
        return Ok(None);
    }
    if base.task_id != id || base.input.acceptance.revision != 1 {
        return Err(storage_error("task directory identity"));
    }
    verify_ready(dir, &base)?;
    let events = read_events(dir, &base)?;
    let spec = if let Some((revision, checksum, event_digest)) =
        events.iter().rev().find_map(|event| match &event.change {
            Some(PlanChange::Revision {
                revision,
                snapshot_digest,
                ..
            }) => Some((*revision, snapshot_digest, &event.plan_digest)),
            _ => None,
        }) {
        if !(2..=PLAN_LIMIT).contains(&revision) {
            return Err(storage_error("task revision"));
        }
        let revisions = dir.join("revisions");
        no_link(&revisions, true)?;
        let snapshot = revisions.join(revision.to_string());
        no_link(&snapshot, true)?;
        let record = read_record(&snapshot.join("spec.json"))?;
        if &record.sha256 != checksum
            || &record.spec.plan_digest != event_digest
            || record.spec.task_id != id
            || record.spec.project_id != project_id
            || record.spec.input.request_id != base.input.request_id
        {
            return Err(storage_error("task revision identity"));
        }
        verify_ready(&snapshot, &record.spec)?;
        record.spec
    } else {
        base
    };
    Ok(Some(SpecListEntry {
        request_id: spec.input.request_id,
        title: spec.input.title,
        updated_at: spec.created_at,
    }))
}

fn check_approval(
    view: &SpecView,
    expected: &PlanVersion,
    registration: &str,
) -> Result<(), String> {
    if view.version() != *expected {
        return Err(PLAN_CONFLICT.into());
    }
    if !view.contract_files_current {
        return Err("验收文件未匹配冻结契约，请核实后再批准".into());
    }
    if !digest(registration)
        || view
            .approval
            .as_ref()
            .is_some_and(|approval| approval.project_registration_id != registration)
    {
        return Err("项目登记身份已变化，请修订方案后重新批准".into());
    }
    Ok(())
}

fn verify_ready(dir: &Path, spec: &TaskSpec) -> Result<(), String> {
    if regular_bytes(&dir.join("ready"), 64)? != hash(&bytes(spec)?).as_bytes() {
        return Err("任务保存未完成或确认摘要不一致".into());
    }
    Ok(())
}

fn read_documents(
    dir: &Path,
    spec: &TaskSpec,
) -> Result<(String, BTreeMap<String, String>), String> {
    let task_document = document(spec, None);
    if regular_bytes(&dir.join("task.md"), RECORD_LIMIT)? != task_document.as_bytes()
        || regular_bytes(&dir.join("acceptance-contract.json"), RECORD_LIMIT)?
            != bytes(&spec.input.acceptance)?
    {
        return Err("任务文档或冻结验收契约已缺失或改变".into());
    }
    let items = dir.join("items");
    no_link(&items, true)?;
    let mut item_documents = BTreeMap::new();
    for item in &spec.input.items {
        let expected = document(spec, Some(item));
        if regular_bytes(&items.join(format!("{}.md", item.id)), RECORD_LIMIT)?
            != expected.as_bytes()
        {
            return Err("子任务文档已缺失或改变".into());
        }
        item_documents.insert(item.id.clone(), expected);
    }
    Ok((task_document, item_documents))
}

fn read_events(dir: &Path, base: &TaskSpec) -> Result<Vec<HostEvent>, String> {
    let raw = regular_bytes(&dir.join("events.jsonl"), LOG_LIMIT)?;
    let log = std::str::from_utf8(&raw).map_err(storage_error)?;
    if !log.ends_with('\n') {
        return Err("任务日志存在未完成尾部".into());
    }
    let mut events = Vec::new();
    let mut previous = "0".repeat(64);
    for (index, line) in log.split_terminator('\n').enumerate() {
        let record: LogRecord = serde_json::from_str(line).map_err(storage_error)?;
        if record.event.sequence != index as u64 + 1
            || index >= 2 * PLAN_LIMIT as usize
            || record.event.task_id != base.task_id
            || record.event.previous_digest != previous
            || record.sha256 != hash(&bytes(&record.event)?)
            || chrono::DateTime::parse_from_rfc3339(&record.event.at).is_err()
        {
            return Err("任务日志身份、序号或摘要不一致".into());
        }
        previous = record.sha256;
        events.push(record.event);
    }
    if !events.first().is_some_and(|first| {
        first.kind == "specSaved"
            && first.change.is_none()
            && first.plan_digest == base.plan_digest
            && first.at == base.created_at
    }) {
        return Err("任务日志缺少有效的初始保存事件".into());
    }
    Ok(events)
}

fn append_event(
    dir: &Path,
    current: &SpecView,
    plan_digest: String,
    kind: &str,
    at: String,
    change: PlanChange,
) -> Result<(), String> {
    let previous = current.events.last().ok_or("任务日志缺少初始事件")?;
    let line = log_line(HostEvent {
        sequence: previous.sequence + 1,
        task_id: current.spec.task_id.clone(),
        plan_digest,
        at,
        kind: kind.into(),
        previous_digest: hash(&bytes(previous)?),
        change: Some(change),
    })?;
    journal::append(&dir.join("events.jsonl"), &line, false).map_err(storage_error)
}

fn read_record(path: &Path) -> Result<Record, String> {
    let record: Record =
        serde_json::from_slice(&regular_bytes(path, RECORD_LIMIT)?).map_err(storage_error)?;
    if record.spec.schema_version != 2
        || record.sha256 != hash(&bytes(&record.spec)?)
        || record.spec.plan_digest != hash(&bytes(&record.spec.input)?)
        || record.spec.task_id
            != task_identity(&record.spec.project_id, &record.spec.input.request_id)
        || chrono::DateTime::parse_from_rfc3339(&record.spec.created_at).is_err()
    {
        return Err("任务规格版本未知或身份/摘要损坏".into());
    }
    record.spec.input.validate()?;
    Ok(record)
}

#[tauri::command(async)]
pub fn list_managed_task_specs(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
) -> Result<SpecList, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |path, _, _| SpecStore::at(&root)?.list(path),
    )
}

#[tauri::command(async)]
pub fn read_managed_task_file_digests(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
    paths: Vec<String>,
) -> Result<BTreeMap<String, String>, String> {
    // 24 checks, each with a script, up to 16 dependencies and 16 fixtures.
    if paths.len() > 24 * 33 || paths.iter().any(|path| !relative_path(path)) {
        return Err("验收文件清单过长或含无效路径".into());
    }
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |root, _, _| {
            paths
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|path| {
                    let sha256 =
                        file_digest(root, &path).map_err(|reason| format!("{path}：{reason}"))?;
                    Ok((path, sha256))
                })
                .collect()
        },
    )
}

#[tauri::command(async)]
pub fn save_managed_task_spec(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    ledger: tauri::State<'_, TaskLedgerState>,
    project_id: String,
    input: TaskSpecInput,
) -> Result<SpecView, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |path, _, registration| {
            Ok(SpecStore::at(&root)?
                .save(path, input)?
                .for_registration(registration, &ledger))
        },
    )
}

#[tauri::command(async)]
pub fn read_managed_task_spec(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    ledger: tauri::State<'_, TaskLedgerState>,
    project_id: String,
    request_id: String,
    revision: Option<u32>,
) -> Result<SpecView, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |path, _, registration| {
            Ok(SpecStore::at(&root)?
                .read(path, &request_id, revision)?
                .for_registration(registration, &ledger))
        },
    )
}

#[tauri::command(async)]
pub fn revise_managed_task_spec(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    ledger: tauri::State<'_, TaskLedgerState>,
    project_id: String,
    expected: PlanVersion,
    input: TaskSpecInput,
) -> Result<SpecView, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |path, _, registration| {
            Ok(SpecStore::at(&root)?
                .revise(path, &expected, input)?
                .for_registration(registration, &ledger))
        },
    )
}

#[tauri::command(async)]
pub fn read_managed_task_claim(
    ledger: tauri::State<'_, TaskLedgerState>,
) -> Result<Option<ManagedClaimView>, String> {
    Ok(claim_view(&observed_occupancy(&ledger)?, &ledger.owner_id))
}

#[tauri::command(async)]
pub fn claim_managed_task(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    ledger: tauri::State<'_, TaskLedgerState>,
    project_id: String,
    request: ClaimRequest,
) -> Result<ManagedClaimView, String> {
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &project_id,
        |path, _, registration| SpecStore::at(&root)?.claim(path, registration, &ledger, &request),
    )
}

#[tauri::command(async)]
pub fn recover_managed_task_claim(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    ledger: tauri::State<'_, TaskLedgerState>,
    ticket: ManagedClaimTicket,
) -> Result<ManagedClaimView, String> {
    let snapshot = observed_occupancy(&ledger)?;
    let active = snapshot
        .active
        .as_ref()
        .filter(|active| {
            active.task_id == ticket.task_id
                && snapshot.generation == ticket.generation
                && snapshot.revision == ticket.ledger_revision
        })
        .ok_or("领取状态已变化，请重新读取")?;
    let stored_plan = active
        .plan_reservation
        .as_ref()
        .ok_or("找不到已领取的任务方案")?;
    let root = app.path().local_data_dir().map_err(storage_error)?;
    crate::project_context::with_registered_task_project(
        &root,
        &projects,
        &active.project_id,
        |path, _, registration| {
            SpecStore::at(&root)?.recover_claim(path, registration, &ledger, &ticket, stored_plan)
        },
    )
}

#[tauri::command(async)]
pub fn cancel_managed_task_claim(
    ledger: tauri::State<'_, TaskLedgerState>,
    ticket: ManagedClaimTicket,
) -> Result<(), String> {
    ledger
        .ledger()?
        .change_plan_reservation(&ledger.owner_id, &ticket, true)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn confirm_managed_task_plan(
    window: tauri::WebviewWindow,
    project_id: String,
    request_id: String,
    expected: PlanVersion,
) -> Result<Option<SpecView>, String> {
    if window.label() != "main" {
        return Err("请在 AgentTerm 主窗口确认方案".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        // Do not hold storage or registry locks while awaiting a human answer.
        // A second request cannot open another approval prompt over this one.
        static CONFIRMATION: Mutex<()> = Mutex::new(());
        let _dialog = CONFIRMATION
            .try_lock()
            .map_err(|_| "已有方案确认窗口，请先处理")?;
        let app = window.app_handle();
        let root = app.path().local_data_dir().map_err(storage_error)?;
        let projects = app.state::<ProjectStore>();
        let ledger = app.state::<TaskLedgerState>();
        let store = SpecStore::at(&root)?;
        let (view, name, registration, base_commit) =
            crate::project_context::with_registered_task_project(
                &root,
                &projects,
                &project_id,
                |path, name, registration| {
                    let view = store.read(path, &request_id, None)?;
                    check_approval(&view, &expected, registration)?;
                    let base_commit = if view.approval.is_none() {
                        view.git_base()?
                    } else {
                        None
                    };
                    Ok((
                        view.for_registration(registration, &ledger),
                        name.to_owned(),
                        registration.to_owned(),
                        base_commit,
                    ))
                },
            )?;
        if view.approval.is_some() {
            return Ok(Some(view));
        }
        let approved = app
            .dialog()
            .message(match &base_commit {
                Some(base) => format!("{}\nGit 基线：{base}", confirmation_message(&view, &name)),
                None => confirmation_message(&view, &name),
            })
            .title("AgentTerm 方案确认")
            .parent(&window)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "批准方案".into(),
                "取消".into(),
            ))
            .blocking_show();
        if !approved {
            return Ok(None);
        }
        crate::project_context::with_registered_task_project(
            &root,
            &projects,
            &project_id,
            |path, _, current_registration| {
                if registration != current_registration {
                    return Err("确认期间项目登记已变化，请重新读取方案".into());
                }
                store
                    .approve(
                        path,
                        &request_id,
                        &expected,
                        current_registration,
                        base_commit,
                    )
                    .map(|view| Some(view.for_registration(current_registration, &ledger)))
            },
        )
    })
    .await
    .map_err(storage_error)?
}

fn confirmation_message(view: &SpecView, project_name: &str) -> String {
    let title = view
        .spec
        .input
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let project = project_name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let directory = view.spec.project_id.replace(['\r', '\n', '\t'], " ");
    format!(
        "请确认是否批准当前任务方案。\n\n\
         项目：{project}\n目录：{directory}\n任务：{title}\n请求：{}\n方案版本：{}\n\
         验收契约版本：{}\n方案摘要：{}",
        view.spec.input.request_id,
        view.plan_revision,
        view.spec.input.acceptance.revision,
        view.spec.plan_digest,
    )
}

#[cfg(test)]
#[path = "managed_tasks_tests.rs"]
mod tests;
