//! M1 task specifications: immutable documents, script contracts and host logs.
//! Saving a specification grants neither execution nor approval. Legacy tasks
//! and the global execution ledger are deliberately not migrated here.
use crate::{journal, projects::ProjectStore, task_acceptance::*};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::Manager;

const RECORD_LIMIT: u64 = 1024 * 1024;
const LOG_LIMIT: u64 = 1024 * 1024;
const TASK_LIMIT: usize = 1000;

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
    pub task_document: String,
    pub item_documents: BTreeMap<String, String>,
    pub events: Vec<HostEvent>,
    pub state: &'static str,
    pub acceptance_status: &'static str,
    pub contract_files_current: bool,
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

fn task_identity(project: &str, request: &str) -> String {
    format!(
        "managed-{}",
        hash(format!("{project}\0{request}").as_bytes())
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
            let spec = TaskSpec {
                schema_version: 2,
                task_id: id.clone(),
                project_id,
                plan_digest: hash(&bytes(&input)?),
                created_at: chrono::Utc::now().to_rfc3339(),
                input,
            };
            Record {
                sha256: hash(&bytes(&spec)?),
                spec,
            }
        };
        if present(&dir.join("ready"))? {
            return self.read_locked(&dir, &record.spec);
        }
        record.spec.input.acceptance.verify_files(&project)?;
        let encoded = bytes(&record)?;
        if encoded.len() as u64 > RECORD_LIMIT {
            return Err("任务规格超出容量".into());
        }
        install_exact(&record_path, &encoded)?;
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
        )?;
        let event = HostEvent {
            sequence: 1,
            task_id: id,
            plan_digest: record.spec.plan_digest.clone(),
            at: record.spec.created_at.clone(),
            kind: "specSaved".into(),
            previous_digest: "0".repeat(64),
        };
        let mut log = bytes(&LogRecord {
            sha256: hash(&bytes(&event)?),
            event,
        })?;
        log.push(b'\n');
        install_exact(&dir.join("events.jsonl"), &log)?;
        // Final marker commits the multi-file snapshot. Its absence is an
        // incomplete save, never an empty/successful task.
        install_exact(&dir.join("ready"), record.sha256.as_bytes())?;
        self.read_locked(&dir, &record.spec)
    }

    pub fn read(&self, project: &Path, request_id: &str) -> Result<SpecView, String> {
        if !token(request_id) {
            return Err("任务请求标识无效".into());
        }
        no_link(project, true)?;
        let project_id = project
            .canonicalize()
            .map_err(storage_error)?
            .to_string_lossy()
            .into_owned();
        let _lock = self.locked(false)?;
        let dir = self.directory.join(task_identity(&project_id, request_id));
        no_link(&dir, true)?;
        let record = read_record(&dir.join("spec.json"))?;
        if record.spec.project_id != project_id || record.spec.input.request_id != request_id {
            return Err("任务与项目或请求身份不一致".into());
        }
        self.read_locked(&dir, &record.spec)
    }

    fn read_locked(&self, dir: &Path, spec: &TaskSpec) -> Result<SpecView, String> {
        no_link(dir, true)?;
        if regular_bytes(&dir.join("ready"), 64)? != hash(&bytes(spec)?).as_bytes() {
            return Err("任务保存未完成或确认摘要不一致".into());
        }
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
                || record.event.task_id != spec.task_id
                || record.event.plan_digest != spec.plan_digest
                || record.event.previous_digest != previous
                || record.sha256 != hash(&bytes(&record.event)?)
                || record.event.kind != "specSaved"
                || record.event.at != spec.created_at
            {
                return Err("任务日志身份、序号或摘要不一致".into());
            }
            previous = record.sha256;
            events.push(record.event);
        }
        if events.len() != 1 {
            return Err("任务日志缺失或包含未知生命周期事件".into());
        }
        Ok(SpecView {
            spec: spec.clone(),
            task_document,
            item_documents,
            events,
            state: "saved",
            acceptance_status: "notRun",
            contract_files_current: spec
                .input
                .acceptance
                .verify_files(Path::new(&spec.project_id))
                .is_ok(),
        })
    }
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

fn project_path(projects: &ProjectStore, id: &str) -> Result<PathBuf, String> {
    let project = projects
        .list()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("项目未登记")?;
    let path = Path::new(&project.path);
    no_link(path, true)?;
    let canonical = path.canonicalize().map_err(storage_error)?;
    if canonical.to_string_lossy() != id {
        return Err("项目真实路径已变化".into());
    }
    Ok(canonical)
}

#[tauri::command(async)]
pub fn save_managed_task_spec(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
    input: TaskSpecInput,
) -> Result<SpecView, String> {
    let project = project_path(&projects, &project_id)?;
    SpecStore::at(&app.path().local_data_dir().map_err(storage_error)?)?.save(&project, input)
}

#[tauri::command(async)]
pub fn read_managed_task_spec(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_id: String,
    request_id: String,
) -> Result<SpecView, String> {
    let project = project_path(&projects, &project_id)?;
    SpecStore::at(&app.path().local_data_dir().map_err(storage_error)?)?.read(&project, &request_id)
}

#[cfg(test)]
#[path = "managed_tasks_tests.rs"]
mod tests;
