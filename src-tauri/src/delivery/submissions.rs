//! Durable registration outbox. Execution stays in the existing delivery ledger.
use super::{Delivery, external, model::*};
use crate::journal;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path, sync::atomic::Ordering};

const FILE: &str = "agentterm-task-submissions.json";
const LIMIT: u64 = 4 * 1024 * 1024;
const CAPACITY: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Input {
    pub id: String,
    pub title: String,
    pub note: String,
    pub parent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_title: Option<String>,
    pub type_id: String,
}

impl Input {
    fn validate(&self) -> Result<(), String> {
        if self.id.len() != 32
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || !text(&self.title, 1024)
            || self.title.chars().any(char::is_control)
            || self.note.len() > 16_000
            || self
                .note
                .chars()
                .any(|c| c.is_control() && !"\r\n\t".contains(c))
            || !tb_id(&self.parent_id)
            || self
                .parent_title
                .as_ref()
                .is_some_and(|title| title.len() > 1024 || title.chars().any(char::is_control))
            || !tb_id(&self.type_id)
        {
            return Err("请填写有效的任务标题、说明、父任务和任务类型".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Status {
    Pending,
    Sending,
    Uncertain,
    Registered,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Entry {
    pub input: Input,
    pub status: Status,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub attempts: usize,
    pub retry_at: Option<DateTime<Utc>>,
    pub task_id: Option<String>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    executor_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Outbox {
    schema: u32,
    binding: String,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub context: String,
    pub entries: Vec<Entry>,
}

fn load(root: &Path, binding: &str) -> Result<Outbox, String> {
    let data: Outbox = read_json(&root.join(FILE), LIMIT)?.unwrap_or_else(|| Outbox {
        schema: 1,
        binding: binding.into(),
        entries: vec![],
    });
    if data.schema != 1 || data.binding != binding || data.entries.len() > CAPACITY {
        return Err("任务登记记录与当前来源不一致，原记录已保留".into());
    }
    let mut ids = BTreeSet::new();
    for entry in &data.entries {
        entry.input.validate()?;
        if !ids.insert(&entry.input.id)
            || entry.attempts > TRIES
            || entry.task_id.as_deref().is_some_and(|id| !tb_id(id))
            || entry.executor_id.as_deref().is_some_and(|id| !tb_id(id))
            || (entry.status == Status::Registered) != entry.task_id.is_some()
            || entry.updated_at < entry.created_at
        {
            return Err("任务登记记录损坏，原文件已保留".into());
        }
    }
    Ok(data)
}

fn save(root: &Path, data: &Outbox) -> Result<(), String> {
    if serde_json::to_vec(data)
        .map_err(|_| "登记记录不能序列化")?
        .len() as u64
        > LIMIT
    {
        return Err("任务登记记录已达容量上限，原记录已保留".into());
    }
    write_json(&root.join(FILE), data)
}

fn change<T>(
    root: &Path,
    binding: &str,
    f: impl FnOnce(&mut Outbox) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = journal::lock_with_retry(&journal::companion(&root.join(FILE), ".lock"), true)
        .map_err(|_| "登记记录正在更新，请重读后继续")?;
    let mut data = load(root, binding)?;
    let result = f(&mut data)?;
    save(root, &data)?;
    Ok(result)
}

pub(super) fn check_binding(root: &Path, config: &Config) -> Result<(), String> {
    load(root, &config.identity()?).map(|_| ())
}

pub(super) fn read(delivery: &Delivery) -> Result<View, String> {
    let config = delivery.config()?.ok_or("请先配置 Teambition 来源")?;
    let binding = config.identity()?;
    Ok(View {
        context: binding.clone(),
        entries: load(delivery.root()?, &binding)?.entries,
    })
}

pub(super) fn enqueue(
    delivery: &Delivery,
    context: &str,
    input: Input,
    now: DateTime<Utc>,
) -> Result<Entry, String> {
    input.validate()?;
    let root = delivery.root()?;
    let _config =
        journal::lock_with_retry(&journal::companion(&root.join(CONFIG_FILE), ".lock"), true)
            .map_err(|_| "接单设置正在更新，请重新读取")?;
    let config = delivery.config()?.ok_or("请先配置 Teambition 来源")?;
    let binding = config.identity()?;
    if binding != context {
        return Err("接单来源已变化，请重新打开新建任务".into());
    }
    change(root, &binding, |data| {
        if let Some(saved) = data.entries.iter().find(|entry| entry.input.id == input.id) {
            return if saved.input == input {
                Ok(saved.clone())
            } else {
                Err("同一登记请求不能更换内容，请先核实原回执".into())
            };
        }
        if data.entries.len() >= CAPACITY {
            return Err("登记队列已满，原记录已保留".into());
        }
        let entry = Entry {
            input,
            status: Status::Pending,
            created_at: now,
            updated_at: now,
            attempts: 0,
            retry_at: None,
            task_id: None,
            error: None,
            executor_id: None,
        };
        data.entries.push(entry.clone());
        Ok(entry)
    })
}

pub(super) fn retry(delivery: &Delivery, context: &str, id: &str) -> Result<(), String> {
    let config = delivery.config()?.ok_or("请先配置 Teambition 来源")?;
    if config.identity()? != context {
        return Err("接单来源已变化，请重新读取".into());
    }
    let root = delivery.root()?;
    let _worker = journal::lock(&root.join("agentterm-submission-worker.lock"), true)
        .map_err(|_| "登记正在核对，请稍后刷新")?;
    change(root, context, |data| {
        let entry = data
            .entries
            .iter_mut()
            .find(|entry| entry.input.id == id)
            .ok_or("找不到登记请求")?;
        if entry.status != Status::Registered {
            entry.attempts = 0;
            entry.retry_at = None;
        }
        Ok(())
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskType {
    id: String,
    name: String,
    required: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Parent {
    id: String,
    title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Options {
    pub types: Vec<TaskType>,
    pub parents: Vec<Parent>,
    pub next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    result: Vec<T>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct TypeDefinition {
    #[serde(rename = "_id")]
    id: String,
    name: String,
    scenariofields: Vec<Field>,
}
#[derive(Deserialize)]
struct Field {
    #[serde(rename = "fieldType")]
    kind: String,
    required: bool,
    payload: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteTask {
    #[serde(alias = "id")]
    task_id: String,
    project_id: String,
    parent_task_id: Option<String>,
    executor_id: Option<String>,
    content: String,
    is_done: bool,
    is_archived: bool,
    note: Option<String>,
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

struct Remote<'a> {
    api: external::Sources<'a>,
}
impl Remote<'_> {
    fn identity(&self) -> Result<external::Identity, String> {
        let identity = self.api.identity()?;
        let db = load_db(&self.api.cwd.join(STATE_FILE))?;
        if (!db.binding.is_empty() && db.binding != self.api.config.identity()?)
            || db
                .executor_id
                .as_ref()
                .is_some_and(|id| id != &identity.user_id)
        {
            return Err("Teambition 账户与原接单身份不一致，请核实".into());
        }
        Ok(identity)
    }
    fn call<T: serde::de::DeserializeOwned>(&self, arguments: Vec<String>) -> Result<T, String> {
        external::parse(
            &external::call(
                "teambition-cli",
                arguments,
                vec![],
                self.api.cwd,
                self.api.cancelled,
            )?,
            "Teambition",
        )
    }
    fn types(&self) -> Result<Vec<TaskType>, String> {
        let page: Page<TypeDefinition> = self.call(args(&[
            "project",
            "sfc-query",
            "--project-id",
            &self.api.config.source_project,
            "--json",
        ]))?;
        if page.next_page_token.is_some_and(|value| !value.is_empty()) {
            return Err("任务类型未读全，请在 Teambition 核对".into());
        }
        page.result
            .into_iter()
            .map(|item| {
                if !tb_id(&item.id) || !text(&item.name, 120) {
                    return Err("任务类型回执无效".into());
                }
                Ok(TaskType {
                    id: item.id,
                    name: item.name,
                    required: item
                        .scenariofields
                        .into_iter()
                        .filter(|field| {
                            field.required
                                || field
                                    .payload
                                    .as_ref()
                                    .and_then(|p| p.get("requiredByProject"))
                                    .and_then(|v| v.as_bool())
                                    == Some(true)
                        })
                        .map(|field| field.kind)
                        .collect(),
                })
            })
            .collect()
    }
    fn parent(&self, id: &str) -> Result<(), String> {
        let page: Page<RemoteTask> = self.call(args(&[
            "task",
            "query",
            "--task-id",
            id,
            "--fields",
            "taskId,projectId,parentTaskId,executorId,content,isDone,isArchived",
            "--json",
        ]))?;
        if page.next_page_token.is_some_and(|value| !value.is_empty()) {
            return Err("父任务回执不完整".into());
        }
        validate_parent(&page.result, id, &self.api.config.source_project)
    }
}

fn validate_parent(rows: &[RemoteTask], id: &str, project: &str) -> Result<(), String> {
    let [parent] = rows else {
        return Err("找不到唯一的父任务".into());
    };
    if parent.task_id != id || parent.project_id != project || parent.is_archived || parent.is_done
    {
        return Err("父任务须在当前项目内，且未完成、未归档".into());
    }
    Ok(())
}

fn validate_required(kind: &TaskType, input: &Input) -> Result<(), String> {
    for field in &kind.required {
        if !["content", "executor", "note"].contains(&field.as_str()) {
            return Err(format!(
                "此任务类型还要求填写 {field}，请在 Teambition 完成登记"
            ));
        }
        if field == "note" && input.note.trim().is_empty() {
            return Err("此任务类型必须填写说明".into());
        }
    }
    Ok(())
}

fn match_receipt(
    rows: &[RemoteTask],
    input: &Input,
    marker: &str,
    project: &str,
    executor: &str,
) -> Result<Option<String>, String> {
    let matched: Vec<_> = rows
        .iter()
        .filter(|task| {
            task.note
                .as_deref()
                .is_some_and(|note| note.contains(marker))
        })
        .collect();
    match matched.as_slice() {
        [] => Ok(None),
        [task]
            if tb_id(&task.task_id)
                && task.project_id == project
                && task.parent_task_id.as_deref() == Some(input.parent_id.as_str())
                && task.executor_id.as_deref() == Some(executor) =>
        {
            Ok(Some(task.task_id.clone()))
        }
        _ => Err("登记标记匹配到多张或归属已变化的任务，请核实原单".into()),
    }
}

pub(super) fn options(
    delivery: &Delivery,
    context: &str,
    cursor: Option<String>,
) -> Result<Options, String> {
    let config = delivery.config()?.ok_or("请先配置 Teambition 来源")?;
    if config.identity()? != context {
        return Err("接单来源已变化，请重新读取".into());
    }
    if scan_slot(Utc::now()).is_none() {
        return Err("夜间暂停，08:00 后可以读取父任务和任务类型".into());
    }
    if cursor
        .as_ref()
        .is_some_and(|token| token.len() > 4096 || token.chars().any(char::is_control))
    {
        return Err("分页标识无效".into());
    }
    let cancelled = || delivery.stopping.load(Ordering::Acquire) || scan_slot(Utc::now()).is_none();
    let api = external::Sources {
        config: &config,
        cwd: delivery.root()?,
        cancelled: &cancelled,
    };
    let remote = Remote { api };
    let identity = remote.identity()?;
    let mut arguments = args(&[
        "project",
        "task-query",
        "--project-id",
        &config.source_project,
        "--unfinished",
        "--assigned-to-me",
        "--page-size",
        "50",
        "--json",
    ]);
    if let Some(token) = cursor {
        arguments.extend(["--page-token".into(), token]);
    }
    let page: Page<RemoteTask> = remote.call(arguments)?;
    let parents = page
        .result
        .into_iter()
        .filter(|task| {
            task.project_id == config.source_project
                && task.executor_id.as_deref() == Some(identity.user_id.as_str())
                && !task.is_done
                && !task.is_archived
        })
        .map(|task| {
            if !tb_id(&task.task_id) || !text(&task.content, 1024) {
                return Err("父任务回执格式无效".into());
            }
            Ok(Parent {
                id: task.task_id,
                title: task.content,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Options {
        types: remote.types()?,
        parents,
        next_page_token: page.next_page_token.filter(|value| !value.is_empty()),
    })
}

trait Backend {
    fn prepare(&mut self, input: &Input) -> Result<String, String>;
    fn create(&mut self, input: &Input, marker: &str, executor: &str) -> Result<(), String>;
    fn find(
        &mut self,
        input: &Input,
        marker: &str,
        executor: Option<&str>,
    ) -> Result<Option<String>, String>;
}

fn check_executor(expected: Option<&str>, actual: &str) -> Result<(), String> {
    if expected.is_some_and(|id| id != actual) {
        return Err("Teambition 登录账号已变化，保留原创建意图待核实".into());
    }
    Ok(())
}

fn receipt_executor<'a>(
    recorded: Option<&'a str>,
    ledger_executor: Option<&'a str>,
) -> Result<&'a str, String> {
    recorded
        .or(ledger_executor)
        .ok_or_else(|| "旧登记记录缺少原账号标识，请人工核实原单".into())
}

impl Backend for Remote<'_> {
    fn prepare(&mut self, input: &Input) -> Result<String, String> {
        let identity = self.identity()?;
        self.parent(&input.parent_id)?;
        let types = self.types()?;
        let kind = types
            .iter()
            .find(|kind| kind.id == input.type_id)
            .ok_or("任务类型已变化，请重新核对")?;
        validate_required(kind, input)?;
        Ok(identity.user_id)
    }
    fn create(&mut self, input: &Input, marker: &str, executor: &str) -> Result<(), String> {
        let identity = self.identity()?;
        check_executor(Some(executor), &identity.user_id)?;
        let note = format!("{}\n\n{marker}", input.note);
        external::call(
            "teambition-cli",
            args(&[
                "task",
                "create",
                "--project-id",
                &self.api.config.source_project,
                "--content",
                &input.title,
                "--note",
                &note,
                "--parent-task-id",
                &input.parent_id,
                "--executor-id",
                &identity.user_id,
                "--sfc-id",
                &input.type_id,
                "--json",
            ]),
            vec![],
            self.api.cwd,
            self.api.cancelled,
        )?;
        Ok(())
    }
    fn find(
        &mut self,
        input: &Input,
        marker: &str,
        executor: Option<&str>,
    ) -> Result<Option<String>, String> {
        let identity = self.identity()?;
        let db = load_db(&self.api.cwd.join(STATE_FILE))?;
        let expected = receipt_executor(executor, db.executor_id.as_deref())?;
        check_executor(Some(expected), &identity.user_id)?;
        let page: Page<RemoteTask> = self.call(args(&[
            "task",
            "query",
            "--parent-task-id",
            &input.parent_id,
            "--fields",
            "taskId,projectId,parentTaskId,executorId,content,isDone,isArchived,note",
            "--json",
        ]))?;
        if page.next_page_token.is_some_and(|value| !value.is_empty()) {
            return Err("子任务未读全，保留创建回执待核实".into());
        }
        match_receipt(
            &page.result,
            input,
            marker,
            &self.api.config.source_project,
            &identity.user_id,
        )
    }
}

fn process(
    root: &Path,
    config: &Config,
    now: DateTime<Utc>,
    api: &mut dyn Backend,
    cancelled: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if !config.enabled || scan_slot(now).is_none() || cancelled() {
        return Ok(false);
    }
    let _worker = match journal::lock(&root.join("agentterm-submission-worker.lock"), true) {
        Ok(lock) => lock,
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
        Err(_) => return Err("无法核对登记执行锁".into()),
    };
    let binding = config.identity()?;
    let current: Config =
        read_json(&root.join(CONFIG_FILE), CONFIG_LIMIT)?.ok_or("接单配置不可用")?;
    if json_digest(&current)? != json_digest(config)? {
        return Ok(false);
    }
    let data = load(root, &binding)?;
    let Some(entry) = data
        .entries
        .iter()
        .find(|entry| {
            entry.status != Status::Registered
                && entry.attempts < TRIES
                && entry.retry_at.is_none_or(|at| at <= now)
        })
        .cloned()
    else {
        return Ok(false);
    };
    let marker = format!("<!-- agentterm-request:{binding}:{} -->", entry.input.id);
    let pending = entry.status == Status::Pending;
    let prepared = if pending {
        api.prepare(&entry.input).and_then(|id| {
            if tb_id(&id) {
                Ok(Some(id))
            } else {
                Err("Teambition 登录身份无效".into())
            }
        })
    } else {
        Ok(entry.executor_id.clone())
    };
    if cancelled() {
        return Ok(false);
    }
    // A durable Sending state fences every later attempt into reconciliation only.
    change(root, &binding, |data| {
        let saved = data
            .entries
            .iter_mut()
            .find(|saved| saved.input.id == entry.input.id)
            .ok_or("登记请求已变化")?;
        if pending && prepared.is_ok() {
            saved.status = Status::Sending;
            saved.executor_id = prepared.as_ref().ok().and_then(Clone::clone);
        }
        saved.attempts += 1;
        saved.updated_at = saved.updated_at.max(now);
        saved.retry_at = Some(now + chrono::Duration::seconds(60));
        Ok(())
    })?;
    let result = prepared.and_then(|executor| {
        if cancelled() {
            return Err("登记时段已结束，原创建意图留待核对".into());
        }
        if pending {
            api.create(
                &entry.input,
                &marker,
                executor.as_deref().ok_or("登记身份缺失")?,
            )?;
        }
        if cancelled() {
            return Err("登记时段已结束，回执留待核对".into());
        }
        let id = api
            .find(&entry.input, &marker, executor.as_deref())?
            .ok_or_else(|| "尚未找到唯一创建回执；保留原请求，只核对、不重新创建".to_string())?;
        if !tb_id(&id) {
            return Err("登记回执中的任务编号无效，保留原请求待核实".into());
        }
        Ok(id)
    });
    change(root, &binding, |data| {
        let saved = data
            .entries
            .iter_mut()
            .find(|saved| saved.input.id == entry.input.id)
            .ok_or("找不到登记请求")?;
        match result {
            Ok(id) => {
                saved.status = Status::Registered;
                saved.task_id = Some(id);
                saved.error = None;
                saved.retry_at = None;
            }
            Err(error) => {
                if saved.status == Status::Sending {
                    saved.status = Status::Uncertain;
                }
                saved.error = Some(error);
            }
        }
        Ok(())
    })?;
    Ok(true)
}

pub(super) fn tick(delivery: &Delivery, now: &dyn Fn() -> DateTime<Utc>) -> Result<bool, String> {
    let Ok(_scan) = delivery.scan_gate.try_lock() else {
        return Ok(false);
    };
    let Some(config) = delivery.config()? else {
        return Ok(false);
    };
    let cancelled = || delivery.stopping.load(Ordering::Acquire) || scan_slot(now()).is_none();
    let mut remote = Remote {
        api: external::Sources {
            config: &config,
            cwd: delivery.root()?,
            cancelled: &cancelled,
        },
    };
    process(delivery.root()?, &config, now(), &mut remote, &cancelled)
}

fn link_task(view: &View, context: &str, id: &str, parent: bool) -> Result<String, String> {
    if view.context != context {
        return Err("来源已变化，请重新读取".into());
    }
    let entry = view
        .entries
        .iter()
        .find(|entry| entry.input.id == id)
        .ok_or("找不到原登记请求")?;
    if parent {
        Ok(entry.input.parent_id.clone())
    } else {
        entry
            .task_id
            .clone()
            .ok_or("尚未取得 Teambition 原单回执".into())
    }
}

pub(super) fn open(
    delivery: &Delivery,
    context: &str,
    id: &str,
    parent: bool,
) -> Result<(), String> {
    let view = read(delivery)?;
    let task = link_task(&view, context, id, parent)?;
    let config = delivery.config()?.ok_or("接单配置不可用")?;
    if config.identity()? != context {
        return Err("来源已变化，请重新读取".into());
    }
    super::open_https(&format!(
        "https://www.teambition.com/project/{}/tasks/scrum/task/{task}",
        config.source_project
    ))
}

#[cfg(test)]
mod tests;
