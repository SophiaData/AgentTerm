//! Bounded task metadata journal. No directories, project writes or raw CLI logs.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::journal;

const HEADER: &str = "AGENTTERM_TASK_DOCUMENT\t1\n";
const JOURNAL_LIMIT: u64 = 8 * 1024 * 1024;
const FILE_LIMIT: u64 = 1024 * 1024;
const RECORD_LIMIT: usize = 512 * 1024;

/// Text artifacts a task may reference. Everything here is validated as UTF-8
/// and bounded by `FILE_LIMIT`; binary formats stay out of scope.
const TEXT_ARTIFACT_EXTENSIONS: &[&str] = &[
    "sql", "md", "txt", "json", "csv", "tsv", "log", "yml", "yaml", "xml", "html", "htm", "toml",
    "ini", "conf", "sh", "ps1", "py", "js", "ts", "tsx", "rs",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub assignee: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskPlan {
    pub task_id: String,
    pub generation: u64,
    pub project_id: String,
    pub goal: String,
    pub owner: String,
    pub scope: String,
    pub output_dir: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AttemptState {
    Running,
    Reported,
    Blocked,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub executable: String,
    /// OS start token where the platform exposes one (for example Linux
    /// `/proc/<pid>/stat` starttime). PID alone is never a stop proof.
    #[serde(default)]
    pub start_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopEvidence {
    pub requested: bool,
    pub confirmed: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttemptEvent {
    pub id: String,
    pub sequence: u64,
    pub attempt_id: String,
    pub step_id: String,
    pub state: AttemptState,
    pub summary: String,
    /// Added after the process is actually created. Missing on old documents
    /// means the launch boundary was never durably observed.
    #[serde(default)]
    pub process_identity: Option<ProcessIdentity>,
    /// Stop evidence is attached to the running start event when a stop was
    /// requested, and to the terminal event when the outcome is known.
    #[serde(default)]
    pub stop: Option<StopEvidence>,
    /// Wall time when the OS accepted the process. Missing means that moment
    /// was not observed. Never filled in after the fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<u64>,
    /// Wall time when that same process attempt returned. Missing means the
    /// end was not observed, so a duration must not be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
}

pub(crate) fn observed_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub relative_path: String,
    pub sha256: String,
    pub bytes: u64,
    pub version: u64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionLink {
    pub id: String,
    pub tool_id: String,
    pub tool_name: String,
    pub project_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceGate {
    pub checker_version: String,
    pub plan_sha256: String,
    pub attempt_sha256: String,
    pub artifact_sha256: String,
    pub generated_at_ms: u64,
    pub worker_passed: bool,
    pub reviewer_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowNode {
    pub id: String,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub cli: String,
    /// Canvas position in pixels. Missing means the node stays in the normal row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowEdge {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowSpec {
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    #[serde(default)]
    pub mode: String,
    /// One local group of the nodes on this graph. It does not add a machine
    /// or start a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub squad: Option<WorkflowSquad>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowSquad {
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Document {
    pub revision: u64,
    pub plan: TaskPlan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<WorkflowSpec>,
    pub events: Vec<AttemptEvent>,
    pub artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceGate>,
    #[serde(default)]
    pub session_link: Option<SessionLink>,
    /// Previous bindings are appended only after explicit recovery. Omit the
    /// empty field so hashes of documents written by older versions still match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_link_history: Vec<SessionLink>,
    /// Local remarks bound to this task. They are not execution records and
    /// never create an evidence gate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<TaskNote>,
    /// Local attention on this task. It does not start execution or write an
    /// evidence gate. Absent means the task is not being watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<TaskWatch>,
    /// A paused local schedule bound to this task. Enabled automations are
    /// rejected here so saving one cannot start a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<TaskAutomation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAutomation {
    pub schedule_id: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskWatch {
    pub watching: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskNote {
    pub id: String,
    pub author: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<TaskReply>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskReply {
    pub id: String,
    pub author: String,
    pub body: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    document: Document,
    sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactPreview {
    pub id: String,
    pub sha256: String,
    pub content: String,
}

#[derive(Clone)]
pub struct DocumentStore {
    path: PathBuf,
    guard: PathBuf,
}

fn io_error(_: impl std::fmt::Display) -> String {
    "任务文档读写失败；保留占用，请重新核实".into()
}
fn invalid() -> String {
    "任务文档版本未知、记录损坏或不符合契约；请核实原件".into()
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}
fn regular(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if !metadata.file_type().is_file() {
        return Err("只能读取普通文件，不能使用链接".into());
    }
    Ok(())
}

impl DocumentStore {
    /// Native binding only: storage location is derived from the fixed ledger
    /// directory, never a renderer-supplied storage path.
    pub fn at(directory: &Path, task_id: &str, generation: u64) -> Result<Self, String> {
        if !text(task_id, 1024) || generation == 0 || !directory.is_dir() {
            return Err(invalid());
        }
        let directory = directory.canonicalize().map_err(io_error)?;
        let name = format!(
            "agentterm-task-{}-{generation}.log",
            hash(task_id.as_bytes())
        );
        let path = directory.join(&name);
        let guard = directory.join(format!("{name}.lock"));
        Ok(Self { path, guard })
    }
    fn lock(&self, create: bool) -> Result<journal::JournalLock, String> {
        if self.guard.exists() || fs::symlink_metadata(&self.guard).is_ok() {
            regular(&self.guard)?;
        }
        journal::lock_with_retry(&self.guard, create)
            .map_err(|_| "任务文档正被其他操作占用，请重试".to_string())
    }
    fn open(&self) -> Result<File, String> {
        regular(&self.path)?;
        OpenOptions::new()
            .read(true)
            .append(true)
            .open(&self.path)
            .map_err(io_error)
    }
    pub fn exists(&self) -> bool {
        self.path.exists() || fs::symlink_metadata(&self.path).is_ok()
    }

    #[cfg(test)]
    pub(crate) fn path_for_test(&self) -> &Path {
        &self.path
    }

    pub fn create(&self, plan: TaskPlan) -> Result<Document, String> {
        validate_plan(&plan)?;
        validate_roots(&plan)?;
        let _guard = self.lock(true)?;
        if self.exists() {
            let existing = read(&mut self.open()?)?;
            if existing.plan == plan {
                return Ok(existing);
            }
            return Err("任务文档已经存在，不能覆盖原计划".into());
        }
        let document = Document {
            revision: 1,
            plan,
            workflow: None,
            events: vec![],
            artifacts: vec![],
            evidence: None,
            session_link: None,
            session_link_history: Vec::new(),
            notes: Vec::new(),
            watch: None,
            automation: None,
        };
        let line = encoded_record(&document)?;
        let mut bytes = Vec::with_capacity(HEADER.len() + line.len());
        bytes.extend_from_slice(HEADER.as_bytes());
        bytes.extend_from_slice(&line);
        journal::append(&self.path, &bytes, true).map_err(io_error)?;
        Ok(document)
    }
    pub fn snapshot(&self) -> Result<Document, String> {
        let _guard = self.lock(false)?;
        read(&mut self.open()?)
    }
    pub fn workflow(&self) -> Result<Option<WorkflowSpec>, String> {
        Ok(self.snapshot()?.workflow)
    }
    pub fn set_workflow(&self, workflow: WorkflowSpec) -> Result<Document, String> {
        validate_workflow(&workflow)?;
        // Save-only. Reading an older graph must not fail because its executor
        // or mode is outside the choices offered now.
        validate_workflow_for_save(&workflow)?;
        self.update(|document| {
            if document.workflow.as_ref() == Some(&workflow) {
                return Ok(false);
            }
            document.workflow = Some(workflow);
            document.evidence = None;
            Ok(true)
        })
    }

    /// Appends one local remark. Does not change the ledger phase or write an
    /// evidence gate. A blank or oversized body is rejected and nothing is stored.
    pub fn add_note(&self, body: &str) -> Result<Document, String> {
        let body = body.trim();
        if !text(body, 2000) {
            return Err("留言不能为空，也不能超过 2000 字节".into());
        }
        self.update(|document| {
            if document.notes.len() >= 50 {
                return Err("这项任务的留言已经达到 50 条".into());
            }
            let id = format!("note-{}", document.notes.len() + 1);
            document.notes.push(TaskNote {
                id,
                author: document.plan.owner.clone(),
                body: body.to_string(),
                replies: Vec::new(),
            });
            Ok(true)
        })
    }

    /// Appends a reply under one existing note. A missing note or a blank body
    /// stores nothing. Replies do not write an evidence gate.
    pub fn add_reply(&self, note_id: &str, body: &str) -> Result<Document, String> {
        let body = body.trim();
        if !text(note_id, 120) || !text(body, 2000) {
            return Err("回复不能为空，也不能超过 2000 字节".into());
        }
        self.update(|document| {
            let author = document.plan.owner.clone();
            let note = document
                .notes
                .iter_mut()
                .find(|note| note.id == note_id)
                .ok_or_else(|| "找不到要回复的留言".to_string())?;
            if note.replies.len() >= 20 {
                return Err("这条留言的回复已经达到 20 条".into());
            }
            let id = format!("{}-reply-{}", note.id, note.replies.len() + 1);
            note.replies.push(TaskReply {
                id,
                author,
                body: body.to_string(),
            });
            Ok(true)
        })
    }

    /// Turns local attention on or off. Does not change the ledger phase,
    /// start a run, or write an evidence gate.
    pub fn set_automation(&self, automation: TaskAutomation) -> Result<Document, String> {
        if automation.enabled || !text(&automation.name, 80) || !text(&automation.schedule_id, 120)
        {
            return Err("只能绑定已暂停、不会自动执行的自动化".into());
        }
        self.update(|document| {
            if document.automation.as_ref() == Some(&automation) {
                return Ok(false);
            }
            document.automation = Some(automation);
            Ok(true)
        })
    }

    pub fn set_watch(&self, enabled: bool) -> Result<Document, String> {
        self.update(|document| {
            let next = if enabled {
                Some(TaskWatch { watching: true })
            } else {
                None
            };
            if document.watch == next {
                return Ok(false);
            }
            document.watch = next;
            Ok(true)
        })
    }

    /// Associates one real AgentTerm session with the task record. The link is
    /// write-once so a task cannot silently jump between unrelated sessions.
    pub fn associate_session(&self, link: SessionLink) -> Result<Document, String> {
        validate_session_link(&link)?;
        self.update(|document| match &document.session_link {
            Some(existing) if existing == &link => Ok(false),
            Some(_) => Err("任务已经关联其他会话，不能静默换绑".into()),
            None => {
                document.session_link = Some(link);
                document.evidence = None;
                Ok(true)
            }
        })
    }
    fn update(
        &self,
        apply: impl FnOnce(&mut Document) -> Result<bool, String>,
    ) -> Result<Document, String> {
        let _guard = self.lock(false)?;
        let mut file = self.open()?;
        let mut document = read(&mut file)?;
        if apply(&mut document)? {
            document.revision = document.revision.checked_add(1).ok_or_else(invalid)?;
            validate_document(&document)?;
            drop(file);
            append_or_compact(&self.path, &document)?;
        }
        Ok(document)
    }
    /// Only the recovery command may call this while holding the ledger lock.
    pub(crate) fn reassociate_session(
        &self,
        expected_previous: &str,
        link: SessionLink,
    ) -> Result<Document, String> {
        validate_session_link(&link)?;
        self.update(|document| {
            let previous = document
                .session_link
                .as_ref()
                .ok_or_else(|| "原会话关联不存在，请刷新".to_string())?;
            if previous == &link {
                return Ok(false);
            }
            if previous.id != expected_previous
                || link.project_path != document.plan.project_id
                || link.tool_id != previous.tool_id
                || document.session_link_history.len() >= 32
                || document
                    .session_link_history
                    .iter()
                    .any(|item| item.id == link.id)
            {
                return Err("原关联已变化、工具不一致或关联历史已达上限，请核实".into());
            }
            document.session_link_history.push(previous.clone());
            document.session_link = Some(link);
            document.evidence = None;
            Ok(true)
        })
    }
    /// Native scheduler only. Renderer commands cannot inject run/report events.
    pub fn record(&self, event: AttemptEvent) -> Result<Document, String> {
        self.update(|document| {
            validate_event(&event, &document.plan, document.workflow.as_ref())?;
            if let Some(existing) = document.events.iter().find(|item| item.id == event.id) {
                if existing == &event {
                    return Ok(false);
                }
                return Err("事件标识已存在但内容不同，拒绝覆盖".into());
            }
            if document.events.len() >= 128
                || document
                    .events
                    .iter()
                    .any(|item| item.sequence == event.sequence)
            {
                return Err("事件序号冲突或已达到数量上限".into());
            }
            document.events.push(event);
            document.events.sort_by_key(|item| item.sequence);
            document.evidence = None;
            Ok(true)
        })
    }
    /// Fills the previously recorded start event after the OS accepted the
    /// child into its containment scope. A conflicting identity is rejected.
    pub fn record_process_identity(
        &self,
        event_id: &str,
        identity: ProcessIdentity,
    ) -> Result<Document, String> {
        validate_process_identity(&identity)?;
        self.update(|document| {
            let event = document
                .events
                .iter_mut()
                .find(|item| item.id == event_id)
                .ok_or_else(|| "启动事件不存在，不能写入进程身份".to_string())?;
            if event.state != AttemptState::Running {
                return Err("只有运行中的启动事件可以写入进程身份".into());
            }
            match &event.process_identity {
                Some(existing) if existing == &identity => Ok(false),
                Some(_) => Err("启动事件已有不同进程身份，拒绝覆盖".into()),
                None => {
                    event.process_identity = Some(identity);
                    if event.started_at_ms.is_none() {
                        let now = observed_millis();
                        if now > 0 {
                            event.started_at_ms = Some(now);
                        }
                    }
                    document.evidence = None;
                    Ok(true)
                }
            }
        })
    }
    /// Records an explicit stop request before the native process is asked to
    /// stop. Repeating the same request is idempotent; changing its reason is
    /// rejected so the journal cannot rewrite the request history.
    pub fn record_stop_request(&self, event_id: &str, reason: &str) -> Result<Document, String> {
        if !text(reason, 240) {
            return Err("停止原因不能为空且不得超过240字节".into());
        }
        self.update(|document| {
            let event = document
                .events
                .iter_mut()
                .find(|item| item.id == event_id)
                .ok_or_else(|| "启动事件不存在，不能记录停止请求".to_string())?;
            if event.state != AttemptState::Running {
                return Err("只有运行中的启动事件可以记录停止请求".into());
            }
            match &event.stop {
                Some(existing)
                    if existing.requested && !existing.confirmed && existing.reason == reason =>
                {
                    Ok(false)
                }
                Some(_) => Err("启动事件已有不同停止请求，拒绝覆盖".into()),
                None => {
                    event.stop = Some(StopEvidence {
                        requested: true,
                        confirmed: false,
                        reason: reason.into(),
                    });
                    document.evidence = None;
                    Ok(true)
                }
            }
        })
    }
    /// Change only the saved goal and scope. Does not start execution.
    pub fn revise_plan_text(&self, goal: &str, scope: &str) -> Result<Document, String> {
        let goal = goal.trim();
        let scope = scope.trim();
        if !text(goal, 8192) || !text(scope, 4096) {
            return Err("计划目标或范围无效".into());
        }
        self.update(|document| {
            if document.plan.goal == goal && document.plan.scope == scope {
                return Ok(false);
            }
            document.plan.goal = goal.to_string();
            document.plan.scope = scope.to_string();
            document.evidence = None;
            Ok(true)
        })
    }

    pub fn reference(&self, relative_path: &str, label: &str) -> Result<Document, String> {
        if !text(label, 120) {
            return Err("请输入不超过120字节的产物名称".into());
        }
        self.update(|document| {
            let (path, bytes) = artifact_bytes(&document.plan, relative_path)?;
            let relative_path = path
                .strip_prefix(&document.plan.output_dir)
                .map_err(io_error)?
                .to_string_lossy()
                .replace('\\', "/");
            let digest = hash(&bytes);
            if document
                .artifacts
                .iter()
                .any(|item| item.relative_path == relative_path && item.sha256 == digest)
            {
                return Ok(false);
            }
            if document.artifacts.len() >= 32 {
                return Err("产物版本数量达到上限32".into());
            }
            let version = document
                .artifacts
                .iter()
                .filter(|item| item.relative_path == relative_path)
                .map(|item| item.version)
                .max()
                .unwrap_or(0)
                + 1;
            let id = hash(format!("{relative_path}\0{digest}").as_bytes());
            document.artifacts.push(Artifact {
                id,
                relative_path,
                sha256: digest,
                bytes: bytes.len() as u64,
                version,
                label: label.into(),
            });
            document.evidence = None;
            Ok(true)
        })
    }
    pub fn record_evidence(
        &self,
        checker_version: &str,
        worker_passed: bool,
        reviewer_passed: bool,
    ) -> Result<Document, String> {
        if !text(checker_version, 120) || !worker_passed || !reviewer_passed {
            return Err("证据闸门必须包含通过的执行与验收结果".into());
        }
        self.update(|document| {
            let encoded_plan = serde_json::to_vec(&document.plan).map_err(io_error)?;
            let attempt_payload = document
                .events
                .iter()
                .map(|event| serde_json::to_vec(event).map_err(io_error))
                .collect::<Result<Vec<_>, _>>()?;
            let artifact_payload = document
                .artifacts
                .iter()
                .map(|artifact| serde_json::to_vec(artifact).map_err(io_error))
                .collect::<Result<Vec<_>, _>>()?;
            document.evidence = Some(EvidenceGate {
                checker_version: checker_version.into(),
                plan_sha256: hash(&encoded_plan),
                attempt_sha256: hash(&serde_json::to_vec(&attempt_payload).map_err(io_error)?),
                artifact_sha256: hash(&serde_json::to_vec(&artifact_payload).map_err(io_error)?),
                generated_at_ms: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                worker_passed,
                reviewer_passed,
            });
            Ok(true)
        })
    }

    pub fn evidence_valid(&self, checker_version: &str) -> bool {
        self.snapshot()
            .map(|document| self.evidence_valid_document(&document, checker_version))
            .unwrap_or(false)
    }

    pub fn evidence_valid_document(&self, document: &Document, checker_version: &str) -> bool {
        evidence_valid_document(document, checker_version)
            && document.artifacts.iter().all(|artifact| {
                artifact_bytes(&document.plan, &artifact.relative_path)
                    .map(|(_, bytes)| hash(&bytes) == artifact.sha256)
                    .unwrap_or(false)
            })
    }

    pub fn preview(&self, id: &str) -> Result<ArtifactPreview, String> {
        let document = self.snapshot()?;
        let artifact = document
            .artifacts
            .iter()
            .find(|item| item.id == id)
            .ok_or_else(|| "产物引用不存在".to_string())?;
        let (_, bytes) = artifact_bytes(&document.plan, &artifact.relative_path)?;
        if hash(&bytes) != artifact.sha256 {
            return Err("文件内容已变化，当前内容不再属于此版本；请登记新版本".into());
        }
        Ok(ArtifactPreview {
            id: id.into(),
            sha256: artifact.sha256.clone(),
            content: String::from_utf8(bytes).map_err(io_error)?,
        })
    }
}

impl Document {
    pub fn evidence_valid(&self, checker_version: &str) -> bool {
        evidence_valid_document(self, checker_version)
    }
}

fn evidence_valid_document(document: &Document, checker_version: &str) -> bool {
    let Some(evidence) = &document.evidence else {
        return false;
    };
    if evidence.checker_version != checker_version
        || evidence.generated_at_ms == 0
        || !evidence.worker_passed
        || !evidence.reviewer_passed
    {
        return false;
    }
    let Ok(plan) = serde_json::to_vec(&document.plan) else {
        return false;
    };
    let Ok(attempts) = document
        .events
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let Ok(artifacts) = document
        .artifacts
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    evidence.plan_sha256 == hash(&plan)
        && evidence.attempt_sha256 == hash(&serde_json::to_vec(&attempts).unwrap_or_default())
        && evidence.artifact_sha256 == hash(&serde_json::to_vec(&artifacts).unwrap_or_default())
}

pub fn validate_new_plan(plan: &TaskPlan) -> Result<(), String> {
    validate_plan(plan)?;
    validate_roots(plan)?;
    Ok(())
}
fn validate_plan(plan: &TaskPlan) -> Result<(), String> {
    if !text(&plan.task_id, 1024)
        || plan.generation == 0
        || !text(&plan.project_id, 4096)
        || !text(&plan.goal, 8192)
        || !text(&plan.owner, 120)
        || !text(&plan.scope, 4096)
        || !text(&plan.output_dir, 4096)
        || plan.steps.len() != 2
        || plan.steps[0].id != "worker"
        || plan.steps[1].id != "reviewer"
        || plan
            .steps
            .iter()
            .any(|step| !text(&step.title, 240) || !text(&step.assignee, 120))
    {
        return Err(invalid());
    }
    Ok(())
}
fn validate_workflow(workflow: &WorkflowSpec) -> Result<(), String> {
    if workflow.nodes.len() < 2 || workflow.nodes.len() > 32 || workflow.edges.len() > 128 {
        return Err(invalid());
    }
    let ids = workflow
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    if ids.len() != workflow.nodes.len()
        || workflow.nodes.iter().any(|node| {
            !text(&node.id, 120)
                || !text(&node.name, 240)
                || !text(&node.role, 120)
                || (!node.cli.is_empty() && !text(&node.cli, 120))
                || node.x.is_some_and(|value| !(0..=2000).contains(&value))
                || node.y.is_some_and(|value| !(0..=2000).contains(&value))
        })
        || workflow.edges.iter().any(|edge| {
            edge.from == edge.to
                || !ids.contains(edge.from.as_str())
                || !ids.contains(edge.to.as_str())
        })
        || workflow.squad.as_ref().is_some_and(|squad| {
            let member_ids = squad
                .members
                .iter()
                .collect::<std::collections::HashSet<_>>();
            !text(&squad.name, 80)
                || squad.members.len() < 2
                || member_ids.len() != squad.members.len()
                || squad.members.iter().any(|id| !ids.contains(id.as_str()))
        })
    {
        return Err(invalid());
    }
    let mut indegree = ids
        .iter()
        .map(|id| ((*id).to_string(), 0usize))
        .collect::<std::collections::HashMap<_, _>>();
    for edge in &workflow.edges {
        *indegree.get_mut(&edge.to).ok_or_else(invalid)? += 1;
    }
    let mut queue = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    let mut visited = 0usize;
    while let Some(id) = queue.pop() {
        visited += 1;
        for edge in workflow.edges.iter().filter(|edge| edge.from == id) {
            let degree = indegree.get_mut(&edge.to).ok_or_else(invalid)?;
            *degree -= 1;
            if *degree == 0 {
                queue.push(edge.to.clone());
            }
        }
    }
    if visited != ids.len() {
        return Err("工作流连线不能形成循环".into());
    }
    Ok(())
}

fn validate_workflow_for_save(workflow: &WorkflowSpec) -> Result<(), String> {
    if workflow
        .nodes
        .iter()
        .any(|node| !allowed_node_cli(&node.cli))
    {
        return Err("节点执行者只能是 Claude 或 Cursor。".into());
    }
    if !allowed_workflow_mode(&workflow.mode) {
        return Err("当前只接受串行工作流。".into());
    }
    Ok(())
}

fn allowed_node_cli(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value.eq_ignore_ascii_case("claude") || value.eq_ignore_ascii_case("cursor")
}

fn allowed_workflow_mode(value: &str) -> bool {
    let value = value.trim();
    value.is_empty() || value == "serial" || value == "manual"
}

fn validate_roots(plan: &TaskPlan) -> Result<PathBuf, String> {
    let project = Path::new(&plan.project_id);
    let output = Path::new(&plan.output_dir);
    if !project.is_absolute()
        || !output.is_absolute()
        || !project.is_dir()
        || !output.is_dir()
        || project.canonicalize().map_err(io_error)? != project
        || output.canonicalize().map_err(io_error)? != output
        || !output.starts_with(project)
    {
        return Err("产物目录须是项目内已存在且未改变的真实目录".into());
    }
    Ok(output.to_path_buf())
}
fn validate_event(
    event: &AttemptEvent,
    plan: &TaskPlan,
    workflow: Option<&WorkflowSpec>,
) -> Result<(), String> {
    let parts: Vec<&str> = event.attempt_id.split(':').collect();
    if parts.len() != 3
        || parts[0].parse::<u64>().ok() != Some(plan.generation)
        || !text(&event.summary, 8192)
    {
        return Err(invalid());
    }
    let revision = parts[1].parse::<u64>().map_err(|_| invalid())?;
    let index = parts[2].parse::<usize>().map_err(|_| invalid())?;
    let end = event.state != AttemptState::Running;
    if event.started_at_ms == Some(0) || event.finished_at_ms == Some(0) {
        return Err(invalid());
    }
    if let (Some(start), Some(finish)) = (event.started_at_ms, event.finished_at_ms) {
        if finish < start {
            return Err(invalid());
        }
    }
    let sequence = if let Some(spec) = workflow {
        let node_index = spec
            .nodes
            .iter()
            .position(|node| node.id == event.step_id)
            .ok_or_else(invalid)?;
        if node_index != index {
            return Err(invalid());
        }
        revision
            .checked_mul(256)
            .and_then(|v| v.checked_add((index as u64).checked_mul(2)?))
            .and_then(|v| v.checked_add(u64::from(end)))
            .ok_or_else(invalid)?
    } else {
        if !matches!(event.step_id.as_str(), "worker" | "reviewer") {
            return Err(invalid());
        }
        let expected = if event.step_id == "worker" { 0 } else { 1 };
        if index != expected {
            return Err(invalid());
        }
        revision
            .checked_mul(2)
            .and_then(|v| v.checked_add(u64::from(end)))
            .ok_or_else(invalid)?
    };
    let id = format!(
        "{}:{}",
        event.attempt_id,
        if end { "result" } else { "start" }
    );
    if revision == 0 || event.sequence != sequence || event.id != id {
        return Err(invalid());
    }
    if let Some(identity) = &event.process_identity {
        if event.state != AttemptState::Running {
            return Err(invalid());
        }
        validate_process_identity(identity)?;
    }
    if let Some(stop) = &event.stop
        && (!text(&stop.reason, 240)
            || (event.state == AttemptState::Running && (!stop.requested || stop.confirmed))
            || (stop.confirmed && !end))
    {
        return Err(invalid());
    }
    Ok(())
}

fn validate_process_identity(identity: &ProcessIdentity) -> Result<(), String> {
    if identity.pid == 0
        || !text(&identity.executable, 4096)
        || identity
            .start_token
            .as_deref()
            .is_some_and(|value| !text(value, 256))
    {
        return Err(invalid());
    }
    Ok(())
}
fn validate_session_link(link: &SessionLink) -> Result<(), String> {
    if !text(&link.id, 256)
        || !text(&link.tool_id, 120)
        || !text(&link.tool_name, 240)
        || !text(&link.project_path, 4096)
    {
        return Err(invalid());
    }
    let path = Path::new(&link.project_path);
    if !path.is_absolute() || !path.is_dir() || path.canonicalize().map_err(io_error)? != path {
        return Err("会话项目路径必须是已存在的真实目录".into());
    }
    Ok(())
}
fn validate_document(document: &Document) -> Result<(), String> {
    validate_plan(&document.plan)?;
    if let Some(workflow) = &document.workflow {
        validate_workflow(workflow)?;
    }
    if document.revision == 0
        || document.events.len() > 128
        || document.artifacts.len() > 32
        || document.session_link_history.len() > 32
    {
        return Err(invalid());
    }
    if let Some(evidence) = &document.evidence
        && (!text(&evidence.checker_version, 120)
            || evidence.generated_at_ms == 0
            || !evidence.worker_passed
            || !evidence.reviewer_passed
            || ![
                &evidence.plan_sha256,
                &evidence.attempt_sha256,
                &evidence.artifact_sha256,
            ]
            .iter()
            .all(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            }))
    {
        return Err(invalid());
    }
    if let Some(link) = &document.session_link {
        validate_session_link(link)?;
        if link.project_path != document.plan.project_id {
            return Err(invalid());
        }
    }
    let mut session_ids = std::collections::HashSet::new();
    for link in document
        .session_link_history
        .iter()
        .chain(document.session_link.iter())
    {
        validate_session_link(link)?;
        if link.project_path != document.plan.project_id || !session_ids.insert(&link.id) {
            return Err(invalid());
        }
    }
    let mut previous = 0;
    for event in &document.events {
        validate_event(event, &document.plan, document.workflow.as_ref())?;
        if event.sequence <= previous {
            return Err(invalid());
        }
        previous = event.sequence;
    }
    let mut ids = std::collections::HashSet::new();
    let mut versions = std::collections::HashMap::new();
    for artifact in &document.artifacts {
        let next = versions.entry(&artifact.relative_path).or_insert(0_u64);
        *next += 1;
        if !safe_relative(&artifact.relative_path)
            || !text(&artifact.label, 120)
            || artifact.sha256.len() != 64
            || !artifact
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || artifact.id
                != hash(format!("{}\0{}", artifact.relative_path, artifact.sha256).as_bytes())
            || artifact.version != *next
            || artifact.bytes > FILE_LIMIT
            || !ids.insert(&artifact.id)
        {
            return Err(invalid());
        }
    }
    Ok(())
}
fn read(file: &mut File) -> Result<Document, String> {
    if file.metadata().map_err(io_error)?.len() > JOURNAL_LIMIT {
        return Err(invalid());
    }
    file.seek(SeekFrom::Start(0)).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(JOURNAL_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    let text = std::str::from_utf8(&bytes).map_err(io_error)?;
    if bytes.len() as u64 > JOURNAL_LIMIT || !text.starts_with(HEADER) || !text.ends_with('\n') {
        return Err(invalid());
    }
    let mut last: Option<Document> = None;
    for line in text[HEADER.len()..].lines() {
        if line.len() > RECORD_LIMIT {
            return Err(invalid());
        }
        let record: Record = serde_json::from_str(line).map_err(|_| invalid())?;
        validate_document(&record.document)?;
        let encoded = serde_json::to_vec(&record.document).map_err(io_error)?;
        if hash(&encoded) != record.sha256 {
            return Err(invalid());
        }
        if let Some(before) = &last {
            if record.document.revision != before.revision + 1
                || !plan_identity_preserved(&before.plan, &record.document.plan)
                || !session_link_history_preserved(before, &record.document)
                || !before.events.iter().all(|old| {
                    record
                        .document
                        .events
                        .iter()
                        .any(|current| event_history_preserved(old, current))
                })
                || !record.document.artifacts.starts_with(&before.artifacts)
            {
                return Err(invalid());
            }
        } else if record.document.revision == 0
            || (record.document.revision == 1
                && (!record.document.events.is_empty()
                    || !record.document.artifacts.is_empty()
                    || record.document.session_link.is_some()
                    || !record.document.session_link_history.is_empty()))
        {
            return Err(invalid());
        }
        last = Some(record.document);
    }
    last.ok_or_else(invalid)
}
/// Goal and scope can be revised. The task, project, owner, output, and steps stay.
fn plan_identity_preserved(before: &TaskPlan, current: &TaskPlan) -> bool {
    before.task_id == current.task_id
        && before.generation == current.generation
        && before.project_id == current.project_id
        && before.owner == current.owner
        && before.output_dir == current.output_dir
        && before.steps == current.steps
}

fn session_link_history_preserved(old: &Document, current: &Document) -> bool {
    if old.session_link == current.session_link {
        return old.session_link_history == current.session_link_history;
    }
    match (&old.session_link, &current.session_link) {
        (None, Some(_)) => old.session_link_history == current.session_link_history,
        (Some(before), Some(after)) => {
            current.session_link_history.len() == old.session_link_history.len() + 1
                && current
                    .session_link_history
                    .starts_with(&old.session_link_history)
                && current.session_link_history.last() == Some(before)
                && before.tool_id == after.tool_id
                && before.id != after.id
        }
        _ => false,
    }
}
fn event_history_preserved(old: &AttemptEvent, current: &AttemptEvent) -> bool {
    if old == current {
        return true;
    }
    if old.id != current.id
        || old.sequence != current.sequence
        || old.attempt_id != current.attempt_id
        || old.step_id != current.step_id
        || old.state != current.state
        || old.summary != current.summary
        || old.state != AttemptState::Running
    {
        return false;
    }
    let identity_added = old.process_identity.is_none() && current.process_identity.is_some();
    let identity_preserved = old.process_identity == current.process_identity || identity_added;
    let stop_added = old.stop.is_none()
        && current
            .stop
            .as_ref()
            .is_some_and(|stop| stop.requested && !stop.confirmed);
    let stop_preserved = old.stop == current.stop || stop_added;
    identity_preserved && stop_preserved && (identity_added || stop_added)
}
fn encoded_record(document: &Document) -> Result<Vec<u8>, String> {
    let encoded = serde_json::to_vec(document).map_err(io_error)?;
    let record = Record {
        document: document.clone(),
        sha256: hash(&encoded),
    };
    let mut line = serde_json::to_vec(&record).map_err(io_error)?;
    line.push(b'\n');
    if line.len() > RECORD_LIMIT {
        return Err("任务文档容量已满，请人工归档".into());
    }
    Ok(line)
}

fn append_or_compact(path: &Path, document: &Document) -> Result<(), String> {
    let line = encoded_record(document)?;
    let existing_len = path.metadata().map_err(io_error)?.len();
    if existing_len.saturating_add(line.len() as u64) > JOURNAL_LIMIT {
        let mut compacted = Vec::with_capacity(HEADER.len() + line.len());
        compacted.extend_from_slice(HEADER.as_bytes());
        compacted.extend_from_slice(&line);
        journal::replace_and_archive(path, &compacted).map_err(io_error)?;
    } else {
        journal::append(path, &line, false).map_err(io_error)?;
    }
    Ok(())
}
fn safe_relative(raw: &str) -> bool {
    text(raw, 4096)
        && !raw.contains('\\')
        && !raw.contains(':')
        && Path::new(raw)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
fn artifact_bytes(plan: &TaskPlan, relative: &str) -> Result<(PathBuf, Vec<u8>), String> {
    let root = validate_roots(plan)?;
    if !safe_relative(relative) {
        return Err("只接受产物目录内的相对文件路径".into());
    }
    let requested = root.join(relative);
    regular(&requested)?;
    let path = requested.canonicalize().map_err(io_error)?;
    if !path.starts_with(&root) {
        return Err("文件真实路径超出产物目录".into());
    }
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !TEXT_ARTIFACT_EXTENSIONS.contains(&extension.as_str())
        || path
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with('.'))
    {
        return Err("仅支持普通文本产物（SQL、Markdown、CSV、JSON、日志与常见源码）".into());
    }
    let file = File::open(&path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file()
        || file.metadata().map_err(io_error)?.len() > FILE_LIMIT
    {
        return Err("产物须为不超过1MiB的普通文本文件".into());
    }
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > FILE_LIMIT || std::str::from_utf8(&bytes).is_err() {
        return Err("产物须为不超过1MiB的UTF-8文本".into());
    }
    Ok((path, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn workflow_rejects_cycles_and_accepts_dag() {
        let valid = WorkflowSpec {
            nodes: vec![
                WorkflowNode {
                    id: "a".into(),
                    name: "A".into(),
                    role: "worker".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
                WorkflowNode {
                    id: "b".into(),
                    name: "B".into(),
                    role: "reviewer".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
                WorkflowNode {
                    id: "c".into(),
                    name: "C".into(),
                    role: "result".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
            ],
            edges: vec![
                WorkflowEdge {
                    from: "a".into(),
                    to: "b".into(),
                },
                WorkflowEdge {
                    from: "b".into(),
                    to: "c".into(),
                },
            ],
            mode: "manual".into(),
            squad: None,
        };
        assert!(validate_workflow(&valid).is_ok());
        let mut cyclic = valid.clone();
        cyclic.edges.push(WorkflowEdge {
            from: "c".into(),
            to: "a".into(),
        });
        assert!(validate_workflow(&cyclic).is_err());
        let mut other_cli = valid.clone();
        other_cli.nodes[0].cli = "agy".into();
        assert!(validate_workflow(&other_cli).is_ok());
        assert_eq!(
            validate_workflow_for_save(&other_cli).unwrap_err(),
            "节点执行者只能是 Claude 或 Cursor。"
        );
        let mut parallel = valid.clone();
        parallel.mode = "parallel".into();
        assert!(validate_workflow(&parallel).is_ok());
        assert_eq!(
            validate_workflow_for_save(&parallel).unwrap_err(),
            "当前只接受串行工作流。"
        );
        other_cli.nodes[0].cli = "Cursor".into();
        other_cli.mode = "serial".into();
        assert!(validate_workflow(&other_cli).is_ok());
        let mut placed = valid.clone();
        placed.nodes[0].x = Some(40);
        placed.nodes[0].y = Some(80);
        assert!(validate_workflow(&placed).is_ok());
        placed.nodes[0].x = Some(-1);
        assert!(validate_workflow(&placed).is_err());
        placed.nodes[0].x = Some(2001);
        assert!(validate_workflow(&placed).is_err());
        let mut squad = valid.clone();
        squad.squad = Some(WorkflowSquad {
            name: "本机核对小队".into(),
            members: vec!["a".into(), "missing".into()],
        });
        assert!(validate_workflow(&squad).is_err());
        squad.squad = Some(WorkflowSquad {
            name: "本机核对小队".into(),
            members: vec!["a".into(), "b".into()],
        });
        assert!(validate_workflow(&squad).is_ok());
    }

    #[test]
    fn revise_plan_text_keeps_the_same_task_and_drops_evidence() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record_evidence("evidence-gate-v1", true, true).ok();
        let revised = store
            .revise_plan_text("修订后的目标只留在这项任务", "修订范围不派发")
            .unwrap();
        assert_eq!(revised.plan.goal, "修订后的目标只留在这项任务");
        assert_eq!(revised.plan.scope, "修订范围不派发");
        assert!(revised.evidence.is_none());
        let reread = store.snapshot().unwrap();
        assert_eq!(reread.plan.goal, "修订后的目标只留在这项任务");
        assert_eq!(reread.plan.scope, "修订范围不派发");
        assert_eq!(reread.plan.task_id, revised.plan.task_id);
        assert!(reread.evidence.is_none());
        assert!(store.revise_plan_text("  ", "修订范围不派发").is_err());
    }

    #[test]
    fn reread_rejects_a_line_that_changes_the_task() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let mut changed = store.snapshot().unwrap();
        changed.revision += 1;
        changed.plan.task_id = "other-task".into();
        let encoded = serde_json::to_vec(&changed).unwrap();
        let mut line = serde_json::to_vec(&serde_json::json!({
            "document": changed,
            "sha256": hash(&encoded),
        }))
        .unwrap();
        line.push(b'\n');
        std::fs::OpenOptions::new()
            .append(true)
            .open(&store.path)
            .unwrap()
            .write_all(&line)
            .unwrap();
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn an_already_saved_graph_still_reopens_when_save_would_refuse_it() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store
            .set_workflow(WorkflowSpec {
                nodes: vec![
                    WorkflowNode {
                        id: "a".into(),
                        name: "A".into(),
                        role: "worker".into(),
                        cli: "claude".into(),
                        x: None,
                        y: None,
                    },
                    WorkflowNode {
                        id: "b".into(),
                        name: "B".into(),
                        role: "reviewer".into(),
                        cli: "claude".into(),
                        x: None,
                        y: None,
                    },
                ],
                edges: vec![WorkflowEdge {
                    from: "a".into(),
                    to: "b".into(),
                }],
                mode: "serial".into(),
                squad: None,
            })
            .unwrap();
        let mut changed = store.snapshot().unwrap();
        changed.revision += 1;
        let workflow = changed.workflow.as_mut().unwrap();
        workflow.nodes[0].cli = "agy".into();
        workflow.mode = "parallel".into();
        let encoded = serde_json::to_vec(&changed).unwrap();
        let mut line = serde_json::to_vec(&serde_json::json!({
            "document": &changed,
            "sha256": hash(&encoded),
        }))
        .unwrap();
        line.push(b'\n');
        std::fs::OpenOptions::new()
            .append(true)
            .open(&store.path)
            .unwrap()
            .write_all(&line)
            .unwrap();
        let reread = store.snapshot().unwrap();
        assert_eq!(reread.plan.goal, "核对草稿");
        assert_eq!(reread.workflow.as_ref().unwrap().nodes[0].cli, "agy");
        assert_eq!(reread.workflow.as_ref().unwrap().mode, "parallel");
        assert!(
            store
                .set_workflow(reread.workflow.clone().unwrap())
                .is_err()
        );
        let kept = store.snapshot().unwrap();
        assert_eq!(kept.plan.goal, "核对草稿");
        assert_eq!(kept.workflow.as_ref().unwrap().nodes[0].cli, "agy");
    }

    fn fixture() -> (DocumentStore, TaskPlan) {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let id = format!(
            "document-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let plan = TaskPlan {
            task_id: id.clone(),
            generation: 1,
            project_id: root.to_string_lossy().into_owned(),
            goal: "核对草稿".into(),
            owner: "owner".into(),
            scope: "local only".into(),
            output_dir: root.to_string_lossy().into_owned(),
            steps: vec![
                Step {
                    id: "worker".into(),
                    title: "执行".into(),
                    assignee: "执行者".into(),
                },
                Step {
                    id: "reviewer".into(),
                    title: "审查".into(),
                    assignee: "验收者".into(),
                },
            ],
        };
        (DocumentStore::at(&root, &id, 1).unwrap(), plan)
    }
    fn event(end: bool) -> AttemptEvent {
        AttemptEvent {
            id: format!("1:2:0:{}", if end { "result" } else { "start" }),
            sequence: if end { 5 } else { 4 },
            attempt_id: "1:2:0".into(),
            step_id: "worker".into(),
            state: if end {
                AttemptState::Reported
            } else {
                AttemptState::Running
            },
            summary: "证据说明".into(),
            started_at_ms: None,
            finished_at_ms: None,
            process_identity: None,
            stop: None,
        }
    }
    #[test]
    fn workflow_survives_reopen_and_rejects_cycles() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let workflow = WorkflowSpec {
            nodes: vec![
                WorkflowNode {
                    id: "worker".into(),
                    name: "执行".into(),
                    role: "Worker".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
                WorkflowNode {
                    id: "reviewer".into(),
                    name: "审查".into(),
                    role: "Reviewer".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
                WorkflowNode {
                    id: "result".into(),
                    name: "结果".into(),
                    role: "Result".into(),
                    cli: "claude".into(),
                    x: None,
                    y: None,
                },
            ],
            edges: vec![
                WorkflowEdge {
                    from: "worker".into(),
                    to: "reviewer".into(),
                },
                WorkflowEdge {
                    from: "reviewer".into(),
                    to: "result".into(),
                },
            ],
            mode: "manual".into(),
            squad: None,
        };
        let saved = store.set_workflow(workflow.clone()).unwrap();
        assert_eq!(saved.workflow, Some(workflow));
        assert_eq!(
            DocumentStore::at(store.path.parent().unwrap(), &saved.plan.task_id, 1)
                .unwrap()
                .snapshot()
                .unwrap()
                .workflow,
            saved.workflow
        );
    }

    #[test]
    fn note_is_bound_to_the_task_and_does_not_write_evidence() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        assert!(store.add_note("  ").is_err());
        assert!(store.add_note(&"x".repeat(2001)).is_err());
        let saved = store.add_note("  先核对依据，再决定是否重做。  ").unwrap();
        assert!(saved.evidence.is_none());
        assert_eq!(saved.notes.len(), 1);
        assert_eq!(saved.notes[0].id, "note-1");
        assert_eq!(saved.notes[0].author, "owner");
        assert_eq!(saved.notes[0].body, "先核对依据，再决定是否重做。");
        let again = store.add_note("第二条只属于这项任务").unwrap();
        assert_eq!(again.notes[1].id, "note-2");
        assert!(again.evidence.is_none());
        let reopened = DocumentStore::at(store.path.parent().unwrap(), &again.plan.task_id, 1)
            .unwrap()
            .snapshot()
            .unwrap();
        assert_eq!(reopened.notes, again.notes);
        assert!(reopened.evidence.is_none());
        assert!(store.add_reply("missing", "回复").is_err());
        assert!(store.add_reply("note-1", " ").is_err());
        let replied = store.add_reply("note-1", " 同意先核对依据。 ").unwrap();
        assert!(replied.evidence.is_none());
        assert_eq!(replied.notes[0].replies.len(), 1);
        assert_eq!(replied.notes[0].replies[0].id, "note-1-reply-1");
        assert_eq!(replied.notes[0].replies[0].body, "同意先核对依据。");
        assert!(replied.notes[1].replies.is_empty());
        let reread = DocumentStore::at(store.path.parent().unwrap(), &replied.plan.task_id, 1)
            .unwrap()
            .snapshot()
            .unwrap();
        assert_eq!(reread.notes[0].replies, replied.notes[0].replies);
        assert!(reread.evidence.is_none());
    }

    #[test]
    fn watch_persists_without_writing_evidence() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let watched = store.set_watch(true).unwrap();
        assert_eq!(watched.watch, Some(TaskWatch { watching: true }));
        assert!(watched.evidence.is_none());
        assert!(watched.events.is_empty());
        let again = store.set_watch(true).unwrap();
        assert_eq!(again.revision, watched.revision);
        let reopened = DocumentStore::at(store.path.parent().unwrap(), &again.plan.task_id, 1)
            .unwrap()
            .snapshot()
            .unwrap();
        assert_eq!(reopened.watch, Some(TaskWatch { watching: true }));
        assert!(reopened.evidence.is_none());
        let stopped = store.set_watch(false).unwrap();
        assert!(stopped.watch.is_none());
        assert!(stopped.evidence.is_none());
        assert!(
            store
                .set_automation(TaskAutomation {
                    schedule_id: "sched-1".into(),
                    name: "暂停核对".into(),
                    enabled: true,
                })
                .is_err()
        );
        let bound = store
            .set_automation(TaskAutomation {
                schedule_id: "sched-1".into(),
                name: "暂停核对".into(),
                enabled: false,
            })
            .unwrap();
        assert!(!bound.automation.as_ref().unwrap().enabled);
        assert!(bound.evidence.is_none());
        assert_eq!(
            DocumentStore::at(store.path.parent().unwrap(), &bound.plan.task_id, 1)
                .unwrap()
                .snapshot()
                .unwrap()
                .automation,
            bound.automation
        );
    }

    #[test]
    fn plan_survives_reopen_and_cannot_be_overwritten() {
        let (store, plan) = fixture();
        assert!(!store.exists());
        assert!(store.snapshot().is_err());
        let created = store.create(plan.clone()).unwrap();
        let reopened = DocumentStore::at(store.path.parent().unwrap(), &plan.task_id, 1).unwrap();
        assert_eq!(reopened.snapshot().unwrap(), created);
        assert_eq!(store.create(plan.clone()).unwrap(), created);
        let mut changed = plan;
        changed.goal = "different".into();
        assert!(store.create(changed).is_err());
        assert_eq!(store.snapshot().unwrap(), created);
    }

    #[test]
    fn session_link_is_write_once_and_survives_reopen() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let link = SessionLink {
            id: "session-1".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: plan.project_id.clone(),
        };
        let linked = store.associate_session(link.clone()).unwrap();
        assert_eq!(linked.session_link, Some(link.clone()));
        assert_eq!(store.associate_session(link).unwrap(), linked);
        let different = SessionLink {
            id: "session-2".into(),
            ..linked.session_link.clone().unwrap()
        };
        assert!(store.associate_session(different).is_err());
        assert_eq!(store.snapshot().unwrap().session_link, linked.session_link);
    }

    #[test]
    fn explicit_reassociation_keeps_history_and_rejects_conflicts() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let first = SessionLink {
            id: "session-first".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: plan.project_id.clone(),
        };
        store.associate_session(first.clone()).unwrap();
        let second = SessionLink {
            id: "session-second".into(),
            ..first.clone()
        };
        assert!(store.associate_session(second.clone()).is_err());
        assert!(
            store
                .reassociate_session("stale-id", second.clone())
                .is_err()
        );
        assert!(
            store
                .reassociate_session(
                    &first.id,
                    SessionLink {
                        tool_id: "codex".into(),
                        ..second.clone()
                    }
                )
                .is_err()
        );
        let updated = store
            .reassociate_session(&first.id, second.clone())
            .unwrap();
        assert_eq!(updated.session_link_history, vec![first.clone()]);
        assert_eq!(updated.session_link, Some(second.clone()));
        assert_eq!(store.snapshot().unwrap(), updated);
        assert_eq!(
            store
                .reassociate_session(&first.id, second.clone())
                .unwrap(),
            updated
        );
        assert!(store.reassociate_session(&second.id, first).is_err());
        // A hash-valid history rewrite must still fail the append contract.
        let mut rewritten = updated.clone();
        rewritten.session_link_history.clear();
        assert!(!session_link_history_preserved(&updated, &rewritten));
    }
    #[test]
    fn evidence_is_bound_to_attempts_and_artifacts_and_expires_on_change() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let evidence_path = Path::new(&plan.output_dir).join("evidence.md");
        std::fs::write(&evidence_path, "original").unwrap();
        store.reference("evidence.md", "证据文件").unwrap();
        store.record(event(false)).unwrap();
        store.record(event(true)).unwrap();
        let evidenced = store
            .record_evidence("evidence-gate-v1", true, true)
            .unwrap();
        assert!(evidenced.evidence.is_some());
        assert!(evidenced.evidence_valid("evidence-gate-v1"));
        assert!(!evidenced.evidence_valid("evidence-gate-v2"));
        std::fs::write(&evidence_path, "changed").unwrap();
        assert!(!store.evidence_valid("evidence-gate-v1"));
    }

    #[test]
    fn duplicate_and_out_of_order_events_are_idempotent() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(true)).unwrap();
        let current = store.record(event(false)).unwrap();
        assert_eq!(current.events, vec![event(false), event(true)]);
        assert_eq!(store.record(event(true)).unwrap(), current);
        let mut conflict = event(true);
        conflict.summary = "changed".into();
        assert!(store.record(conflict).is_err());
        let mut wrong = event(true);
        wrong.attempt_id = "2:2:0".into();
        assert!(store.record(wrong).is_err());
    }

    #[test]
    fn process_identity_is_bound_to_running_event_and_cannot_be_replaced() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
        let identity = ProcessIdentity {
            pid: 42,
            executable: "C:/agent.exe".into(),
            start_token: Some("start-1".into()),
        };
        validate_process_identity(&identity).unwrap();
        let saved = store
            .record_process_identity("1:2:0:start", identity.clone())
            .unwrap();
        validate_document(&saved).unwrap();
        assert_eq!(saved.events[0].process_identity, Some(identity.clone()));
        assert_eq!(
            store
                .record_process_identity("1:2:0:start", identity.clone())
                .unwrap(),
            saved
        );
        let mut replacement = identity;
        replacement.pid = 43;
        assert!(
            store
                .record_process_identity("1:2:0:start", replacement)
                .is_err()
        );
    }

    #[test]
    fn stop_request_is_persisted_before_stop_and_is_idempotent() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        store.record(event(false)).unwrap();
        let saved = store
            .record_stop_request("1:2:0:start", "用户请求停止")
            .unwrap();
        assert_eq!(
            saved.events[0].stop,
            Some(StopEvidence {
                requested: true,
                confirmed: false,
                reason: "用户请求停止".into(),
            })
        );
        assert_eq!(
            store
                .record_stop_request("1:2:0:start", "用户请求停止")
                .unwrap(),
            saved
        );
        assert!(
            store
                .record_stop_request("1:2:0:start", "另一原因")
                .is_err()
        );
    }
    #[test]
    fn artifact_hash_is_verified_and_new_version_preserves_old_reference() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let name = format!("{}.sql", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(b"select 1;").unwrap();
        drop(file);
        let first = store.reference(&name, "SQL").unwrap();
        assert_eq!(store.reference(&name, "SQL").unwrap(), first);
        let artifact = &first.artifacts[0];
        assert_eq!(artifact.sha256, hash(b"select 1;"));
        assert_eq!(store.preview(&artifact.id).unwrap().content, "select 1;");
        fs::write(&path, b"select 2;").unwrap();
        assert!(
            store
                .preview(&artifact.id)
                .unwrap_err()
                .contains("内容已变化")
        );
        let second = store.reference(&name, "SQL").unwrap();
        assert_eq!(second.artifacts.len(), 2);
        assert_eq!(second.artifacts[1].version, 2);
        assert_eq!(second.artifacts[0], *artifact);
    }
    #[test]
    fn outside_missing_binary_or_oversized_artifacts_are_rejected() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        for path in [
            "../outside.sql",
            "/outside.sql",
            "C:/outside.sql",
            "missing.sql",
            "..\\outside.sql",
        ] {
            assert!(store.reference(path, "SQL").is_err());
        }
        let name = format!("{}.txt", plan.task_id);
        let path = Path::new(&plan.output_dir).join(&name);
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(store.reference(&name, "binary").is_err());
        fs::write(&path, vec![b'x'; FILE_LIMIT as usize + 1]).unwrap();
        assert!(store.reference(&name, "big").is_err());
        assert_eq!(store.snapshot().unwrap().revision, 1);
    }

    #[test]
    fn csv_and_source_artifacts_are_accepted() {
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        for (name, body) in [
            ("report.csv", "a,b\n1,2\n"),
            ("query.SQL", "select 1;\n"),
            ("notes.md", "# 说明\n"),
        ] {
            let path = Path::new(&plan.output_dir).join(name);
            fs::write(&path, body).unwrap();
            store.reference(name, name).unwrap();
        }
        assert_eq!(store.snapshot().unwrap().artifacts.len(), 3);
    }
    #[cfg(unix)]
    #[test]
    fn symlink_artifact_is_rejected() {
        use std::os::unix::fs::symlink;
        let (store, plan) = fixture();
        store.create(plan.clone()).unwrap();
        let target = store.path.clone();
        let name = format!("{}.sql", plan.task_id);
        symlink(target, Path::new(&plan.output_dir).join(&name)).unwrap();
        assert!(store.reference(&name, "link").is_err());
    }
    #[test]
    fn missing_parent_is_never_created() {
        let path = std::env::temp_dir().join(format!("missing-task-doc-{}", std::process::id()));
        assert!(DocumentStore::at(&path, "task", 1).is_err());
        assert!(!path.exists());
    }
    #[test]
    fn truncated_or_unknown_schema_is_not_repaired() {
        for content in [
            b"AGENTTERM_TASK_DOCUMENT\t99\n".as_slice(),
            b"AGENTTERM_TASK_DOCUMENT\t1\n{\"partial\"",
        ] {
            let (store, plan) = fixture();
            store.create(plan.clone()).unwrap();
            fs::write(&store.path, content).unwrap();
            assert!(store.snapshot().is_err());
            assert!(store.create(plan).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), content);
        }
    }
    #[test]
    fn damaged_checksum_fails_closed() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let text = fs::read_to_string(&store.path)
            .unwrap()
            .replace("核对草稿", "改变草稿");
        fs::write(&store.path, text).unwrap();
        assert!(store.snapshot().is_err());
    }
    #[test]
    fn occupied_guard_prevents_read_or_write() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let guard = store.lock(false).unwrap();
        assert!(store.snapshot().is_err());
        assert!(store.record(event(false)).is_err());
        drop(guard);
        assert_eq!(store.snapshot().unwrap().revision, 1);
    }

    #[test]
    fn short_lock_contention_is_retried_without_entering_recovery() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let worker = store.clone();
        let holder = std::thread::spawn(move || {
            let _guard = worker.lock(false).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
        });
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert_eq!(store.snapshot().unwrap().revision, 1);
        holder.join().unwrap();
    }
    #[test]
    fn document_unlock_does_not_wait_for_duplicated_handles() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let guard = store.lock(false).unwrap();
        let duplicate = guard.duplicate().unwrap();
        drop(guard);
        assert_eq!(store.snapshot().unwrap().revision, 1);
        drop(duplicate);
    }

    #[test]
    fn append_compaction_retains_current_revision_and_previous_journal() {
        let (store, plan) = fixture();
        store.create(plan).unwrap();
        let mut document = store.snapshot().unwrap();
        document.artifacts = (0..32)
            .map(|index| {
                let relative_path = format!("{index}/{}", "x".repeat(3900));
                Artifact {
                    id: hash(format!("{relative_path}\0{}", "0".repeat(64)).as_bytes()),
                    relative_path,
                    sha256: "0".repeat(64),
                    bytes: 1,
                    version: 1,
                    label: format!("artifact-{index}"),
                }
            })
            .collect();
        let mut bytes = HEADER.as_bytes().to_vec();
        for revision in 2..=58 {
            document.revision = revision;
            validate_document(&document).unwrap();
            bytes.extend_from_slice(&encoded_record(&document).unwrap());
        }
        fs::write(&store.path, bytes).unwrap();

        let link = SessionLink {
            id: "compaction-session".into(),
            tool_id: "claude".into(),
            tool_name: "Claude Code".into(),
            project_path: document.plan.project_id.clone(),
        };
        let updated = store.associate_session(link).unwrap();
        assert_eq!(updated.artifacts.len(), 32);
        assert!(fs::metadata(&store.path).unwrap().len() <= JOURNAL_LIMIT);
        assert!(
            fs::read_dir(store.path.parent().unwrap())
                .unwrap()
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().contains(".archive-"))
        );
    }
}
