//! Per-attempt telemetry. Only these typed projections can reach disk or the renderer.
use super::{
    Delivery,
    model::{self, Agent, Attempt, Config, Outcome, Stage, Task},
};
use crate::{journal, task_process::ProcessError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_TOOLS: usize = 96;
const MAX_BYTES: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    scope: String,
    task_id: String,
    step: String,
    number: usize,
    timestamp: DateTime<Utc>,
    base: String,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    request: Request,
    generation: u64,
    contract: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Tool {
    Command,
    Mcp,
    FileChange,
    WebSearch,
    Collaboration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Started,
    Updated,
    Completed,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ToolLog {
    AwaitingOutput,
    Unavailable,
    Observed,
    Partial,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Artifact {
    Plan,
    Patch,
    Commit,
    Review,
    TestReceipt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Failure {
    Start,
    Input,
    Timeout,
    OutputLimit,
    OutputRead,
    NonZero,
    Descendants,
    StopUnconfirmed,
    StopRequested,
    StopRequestUnconfirmed,
    StopRequestUnrecorded,
    StartIdentityUnrecorded,
}
impl From<ProcessError> for Failure {
    fn from(error: ProcessError) -> Self {
        match error {
            ProcessError::Start => Self::Start,
            ProcessError::Input => Self::Input,
            ProcessError::Timeout => Self::Timeout,
            ProcessError::OutputLimit => Self::OutputLimit,
            ProcessError::OutputRead => Self::OutputRead,
            ProcessError::NonZero => Self::NonZero,
            ProcessError::Descendants => Self::Descendants,
            ProcessError::StopUnconfirmed => Self::StopUnconfirmed,
            ProcessError::StopRequested => Self::StopRequested,
            ProcessError::StopRequestUnconfirmed => Self::StopRequestUnconfirmed,
            ProcessError::StopRequestUnrecorded => Self::StopRequestUnrecorded,
            ProcessError::StartIdentityUnrecorded => Self::StartIdentityUnrecorded,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Event {
    Started {
        pid: u32,
    },
    Tool {
        tool: Tool,
        phase: Phase,
    },
    Exit {
        code: Option<i32>,
        output_digest: String,
        elapsed_ms: Option<u64>,
    },
    ProcessError {
        reason: Failure,
    },
    Artifact {
        artifact: Artifact,
        digest: String,
        count: Option<usize>,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    sequence: usize,
    at: Option<DateTime<Utc>>,
    event: Event,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Trace {
    schema: u8,
    identity: Identity,
    plan_version: Option<String>,
    tools: ToolLog,
    omitted_tools: usize,
    events: Vec<Record>,
}
impl Trace {
    fn push(&mut self, at: Option<DateTime<Utc>>, event: Event) {
        self.events.push(Record {
            sequence: self.events.len() + 1,
            at,
            event,
        });
    }
    fn check(&self, id: &Identity) -> Result<(), String> {
        let mut artifacts = Vec::new();
        let mut started = false;
        let mut ended = false;
        let mut tool_count = 0;
        let valid = self.schema == 1
            && &self.identity == id
            && self.events.len() <= MAX_TOOLS + 8
            && self.plan_version.as_deref().is_none_or(hash)
            && self.events.iter().enumerate().all(|(i, r)| {
                if r.sequence != i + 1 || (r.at.is_none() != matches!(r.event, Event::Tool { .. }))
                {
                    return false;
                }
                match &r.event {
                    Event::Started { pid } => {
                        let ok = !started && !ended && *pid > 0;
                        started = true;
                        ok
                    }
                    Event::Tool { .. } => {
                        tool_count += 1;
                        !ended && tool_count <= MAX_TOOLS
                    }
                    Event::Exit { output_digest, .. } => {
                        let ok = !ended && hash(output_digest);
                        ended = true;
                        ok
                    }
                    Event::ProcessError { .. } => {
                        let ok = !ended;
                        ended = true;
                        ok
                    }
                    Event::Artifact {
                        artifact, digest, ..
                    } => {
                        let ok = !artifacts.contains(artifact)
                            && if *artifact == Artifact::Commit {
                                model::sha(digest)
                            } else {
                                hash(digest)
                            };
                        artifacts.push(*artifact);
                        ok
                    }
                }
            });
        if valid
            && (self.omitted_tools == 0 || self.tools == ToolLog::Partial)
            && (tool_count == 0 || matches!(self.tools, ToolLog::Observed | ToolLog::Partial))
        {
            Ok(())
        } else {
            Err("轨迹版本、事件或执行身份不符".into())
        }
    }

    fn check_receipts(&self, attempt: &Attempt) -> Result<(), String> {
        for row in &self.events {
            let matches = match &row.event {
                Event::Started { pid } => attempt
                    .process
                    .as_ref()
                    .is_none_or(|process| process.pid == *pid),
                Event::Exit {
                    code,
                    output_digest,
                    ..
                } => {
                    attempt
                        .exit_code
                        .is_none_or(|exit| (exit != -1).then_some(exit) == *code)
                        && attempt
                            .output_digest
                            .as_ref()
                            .is_none_or(|saved| saved == output_digest)
                }
                Event::Artifact {
                    artifact: Artifact::Commit,
                    digest,
                    ..
                } => attempt.commit.as_ref().is_none_or(|saved| saved == digest),
                Event::Artifact {
                    artifact: Artifact::Patch,
                    digest,
                    count,
                } if attempt.patch.is_some() => {
                    let changes = attempt.patch.as_deref().unwrap_or_default();
                    model::json_digest(&changes)? == *digest && *count == Some(changes.len())
                }
                _ => true,
            };
            if !matches {
                return Err("轨迹与本轮已保存的进程或产物回执不一致".into());
            }
        }
        Ok(())
    }
}
fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// The deserializer skips command text, arguments, results, message text, environment and prompts.
#[derive(Deserialize)]
struct CliEvent<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    item: Option<CliItem<'a>>,
}
#[derive(Deserialize)]
struct CliItem<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    status: Option<&'a str>,
}
fn tools_from_output(agent: Option<Agent>, output: &[u8]) -> (ToolLog, Vec<Event>, usize) {
    if agent != Some(Agent::Codex) {
        return (ToolLog::Unavailable, Vec::new(), 0);
    }
    let mut events = Vec::new();
    let mut partial = false;
    let mut completed = false;
    let mut omitted = 0;
    for line in output
        .split(|b| *b == b'\n')
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
    {
        let Ok(event) = serde_json::from_slice::<CliEvent<'_>>(line) else {
            partial = true;
            continue;
        };
        let mut phase = match event.kind {
            "item.started" => Phase::Started,
            "item.updated" => Phase::Updated,
            "item.completed" => Phase::Completed,
            "turn.completed" => {
                completed = true;
                continue;
            }
            "thread.started" | "turn.started" => continue,
            _ => {
                partial = true;
                continue;
            }
        };
        let Some(item) = event.item else {
            partial = true;
            continue;
        };
        let tool = match item.kind {
            "command_execution" => Tool::Command,
            "mcp_tool_call" => Tool::Mcp,
            "file_change" => Tool::FileChange,
            "web_search" => Tool::WebSearch,
            "collab_tool_call" => Tool::Collaboration,
            "agent_message" | "reasoning" | "todo_list" => continue,
            _ => {
                partial = true;
                continue;
            }
        };
        if item.status == Some("failed") {
            phase = Phase::Failed;
        }
        if events.len() < MAX_TOOLS {
            events.push(Event::Tool { tool, phase });
        } else {
            omitted += 1;
        }
    }
    let coverage = if partial || !completed || omitted > 0 {
        ToolLog::Partial
    } else {
        ToolLog::Observed
    };
    (coverage, events, omitted)
}

pub(super) struct Recorder {
    file: PathBuf,
    identity: Identity,
}
impl Recorder {
    pub(super) fn for_attempt(
        root: &Path,
        scope: String,
        task: &Task,
        attempt: &Attempt,
    ) -> Option<Self> {
        let flow = task.flow.as_ref()?;
        let request = Request {
            scope,
            task_id: task.source.id.clone(),
            step: attempt.step.clone(),
            number: attempt.number,
            timestamp: attempt.timestamp,
            base: attempt.base.clone(),
        };
        if !model::tb_id(&request.task_id)
            || !hash(&request.scope)
            || !hash(&flow.contract)
            || !model::sha(&request.base)
        {
            return None;
        }
        let identity = Identity {
            request,
            generation: flow.generation,
            contract: flow.contract.clone(),
        };
        let key = model::json_digest(&identity).ok()?;
        Some(Self {
            file: root.join(format!("agentterm-run-trace-{key}.json")),
            identity,
        })
    }
    fn load(&self) -> Result<Option<Trace>, String> {
        let trace: Option<Trace> =
            model::read_json(&self.file, MAX_BYTES).map_err(|_| "执行轨迹不可读或损坏，请重试")?;
        if let Some(t) = &trace {
            t.check(&self.identity)?;
        }
        Ok(trace)
    }
    fn change(
        &self,
        initial: Option<Trace>,
        edit: impl FnOnce(&mut Trace) -> bool,
    ) -> Result<(), String> {
        // The business process can proceed immediately if another observer owns this sidecar.
        let _lock = journal::lock(&journal::companion(&self.file, ".lock"), true)
            .map_err(|_| "执行轨迹正在更新")?;
        let Some(mut trace) = self.load()?.or(initial) else {
            return Ok(());
        };
        if edit(&mut trace) {
            trace.check(&self.identity)?;
            model::write_json(&self.file, &trace)?;
        }
        Ok(())
    }
    pub(super) fn begin(&self, plan_version: Option<String>, agent: Option<Agent>) {
        let trace = Trace {
            schema: 1,
            identity: self.identity.clone(),
            plan_version,
            events: vec![],
            omitted_tools: 0,
            tools: if agent == Some(Agent::Codex) {
                ToolLog::AwaitingOutput
            } else {
                ToolLog::Unavailable
            },
        };
        let _ = self.change(Some(trace), |_| true);
    }
    pub(super) fn started(&self, at: DateTime<Utc>, pid: u32) {
        let _ = self.change(None, |t| {
            t.push(Some(at), Event::Started { pid });
            true
        });
    }
    pub(super) fn exited(
        &self,
        at: DateTime<Utc>,
        elapsed_ms: Option<u64>,
        agent: Option<Agent>,
        output: &[u8],
        code: i32,
        digest: &str,
    ) {
        let (tools, events, omitted_tools) = tools_from_output(agent, output);
        let _ = self.change(None, |t| {
            t.tools = tools;
            t.omitted_tools = omitted_tools;
            for event in events {
                t.push(None, event);
            }
            t.push(
                Some(at),
                Event::Exit {
                    code: (code != -1).then_some(code),
                    output_digest: digest.to_owned(),
                    elapsed_ms,
                },
            );
            true
        });
    }
    pub(super) fn error(&self, at: DateTime<Utc>, error: ProcessError) {
        let _ = self.change(None, |t| {
            if t.tools == ToolLog::AwaitingOutput {
                t.tools = ToolLog::Unavailable;
            }
            t.push(
                Some(at),
                Event::ProcessError {
                    reason: error.into(),
                },
            );
            true
        });
    }
    fn artifact(
        &self,
        at: DateTime<Utc>,
        artifact: Artifact,
        digest: String,
        count: Option<usize>,
    ) {
        let _ = self.change(None, |t| {
            if t.events
                .iter()
                .any(|r| matches!(r.event,Event::Artifact{artifact:prior,..} if prior==artifact))
            {
                return false;
            }
            t.push(
                Some(at),
                Event::Artifact {
                    artifact,
                    digest,
                    count,
                },
            );
            true
        });
    }
}

pub(super) fn for_task(root: &Path, config: &Config, task: &Task) -> Option<Recorder> {
    let attempt = task.flow.as_ref()?.attempts.last()?;
    Recorder::for_attempt(root, config.identity().ok()?, task, attempt)
}

// Called only after a successful business save. No recovered artifact can manufacture a process exit.
pub(super) fn artifacts(root: &Path, config: &Config, task: &Task, at: DateTime<Utc>) {
    let Some(flow) = &task.flow else {
        return;
    };
    let Some(a) = flow.attempts.last() else {
        return;
    };
    if !matches!(
        a.outcome,
        Outcome::Passed | Outcome::Failed | Outcome::Processing
    ) {
        return;
    }
    let Some(log) = for_task(root, config, task) else {
        return;
    };
    if a.step == "plan"
        && a.outcome == Outcome::Passed
        && flow.stage == Stage::PlanApproval
        && let Ok(version) = flow.plan_version(&task.source)
    {
        log.artifact(at, Artifact::Plan, version, None);
    }
    if let Some(patch) = &a.patch
        && let Ok(digest) = model::json_digest(patch)
    {
        log.artifact(at, Artifact::Patch, digest, Some(patch.len()));
    }
    if let Some(commit) = &a.commit {
        log.artifact(at, Artifact::Commit, commit.clone(), None);
    }
    if a.step == "review"
        && !a.acceptance.is_empty()
        && let Ok(digest) = model::json_digest(&a.acceptance)
    {
        log.artifact(at, Artifact::Review, digest, Some(a.acceptance.len()));
    }
}
pub(super) fn test_receipt(
    root: &Path,
    config: &Config,
    task: &Task,
    at: DateTime<Utc>,
    bytes: &[u8],
) {
    if let Some(log) = for_task(root, config, task) {
        log.artifact(at, Artifact::TestReceipt, model::digest(bytes), None);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    request: Request,
    trace: Option<Trace>,
}

fn read(delivery: &Delivery, request: Request) -> Result<View, String> {
    let root = delivery.root()?;
    // Freeze the source and its business record for the lookup. The filename is derived exclusively from that record.
    let _config = journal::lock_with_retry(
        &journal::companion(&root.join(model::CONFIG_FILE), ".lock"),
        true,
    )
    .map_err(|_| "来源正在变更，请重试")?;
    let binding = delivery
        .config()?
        .ok_or("无法核实当前接单来源")?
        .identity()?;
    if request.scope != binding || !model::tb_id(&request.task_id) {
        return Err("运行来源与当前工作区不符".into());
    }
    let state_path = root.join(model::STATE_FILE);
    let _state = journal::lock_with_retry(&journal::companion(&state_path, ".lock"), true)
        .map_err(|_| "运行记录正在更新，请重试")?;
    let db = model::load_db(&state_path)?;
    if db.binding != binding {
        return Err("运行来源与任务账本不符".into());
    }
    let task = db
        .tasks
        .get(&request.task_id)
        .filter(|t| t.source.id == request.task_id)
        .ok_or("原任务已变化，请重新选择")?;
    let flow = task.flow.as_ref().ok_or("没有对应的执行流程")?;
    let mut matches = flow.attempts.iter().filter(|a| {
        a.step == request.step
            && a.number == request.number
            && a.timestamp == request.timestamp
            && a.base == request.base
    });
    let attempt = matches.next().ok_or("原运行版本已变化，请重新选择")?;
    if matches.next().is_some() {
        return Err("同一运行标识存在冲突".into());
    }
    let trace = match Recorder::for_attempt(root, binding, task, attempt) {
        Some(log) => log.load()?,
        None => None,
    };
    if let Some(log) = &trace {
        log.check_receipts(attempt)?;
    }
    Ok(View { request, trace })
}

#[tauri::command(async)]
pub(crate) fn delivery_run_trace(
    delivery: tauri::State<'_, Delivery>,
    request: Request,
) -> Result<View, String> {
    read(&delivery, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_document::ProcessIdentity;
    use model::{Db, Registration, Source, Workflow};
    use std::fs;
    const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
    fn at() -> DateTime<Utc> {
        "2026-12-01T01:02:03Z".parse().unwrap()
    }
    fn task(root: &Path, config: &Config) -> Task {
        let base = "1".repeat(40);
        let mut flow =
            Workflow::new(config, "test-project".into(), base.clone(), root.into()).unwrap();
        flow.generation = 4;
        flow.attempts.push(Attempt {
            step: "unit".into(),
            number: 1,
            runner: "本地测试".into(),
            timestamp: at(),
            base,
            process: None,
            outcome: Outcome::Running,
            summary: String::new(),
            exit_code: None,
            output_digest: None,
            commit: None,
            patch: None,
            acceptance: vec![],
        });
        Task {
            source: Source {
                id: ID.into(),
                title: "测试任务".into(),
                note: String::new(),
                url: String::new(),
            },
            eligible: true,
            known_issue_number: None,
            registration: Registration::Pending,
            registration_error: None,
            flow: Some(flow),
        }
    }
    fn fixture() -> (tempfile::TempDir, Delivery, Config, Task, Recorder) {
        let tmp = tempfile::tempdir().unwrap();
        let delivery = Delivery::default();
        delivery.configure(tmp.path().into()).unwrap();
        let config = Config::preview("a".repeat(24), "联测执行人".into(), "example/repo".into());
        let item = task(tmp.path(), &config);
        model::write_json(&tmp.path().join(model::CONFIG_FILE), &config).unwrap();
        let binding = config.identity().unwrap();
        let db = Db {
            schema: 1,
            binding,
            tasks: std::collections::BTreeMap::from([(ID.into(), item.clone())]),
            ..Db::default()
        };
        model::write_json(&tmp.path().join(model::STATE_FILE), &db).unwrap();
        let log = for_task(tmp.path(), &config, &item).unwrap();
        (tmp, delivery, config, item, log)
    }

    #[test]
    fn only_allowlisted_cli_event_metadata_survives_serialization() {
        let (_root, delivery, _config, _task, log) = fixture();
        let bytes=br#"{"type":"thread.started","thread_id":"private-synthetic-fixture"}
{"type":"item.started","item":{"id":"private-synthetic-fixture","type":"mcp_tool_call","tool":"private-synthetic-fixture","arguments":{"text":"private-synthetic-fixture"}}}
{"type":"item.completed","item":{"type":"command_execution","command":"private-synthetic-fixture","aggregated_output":"private-synthetic-fixture","status":"failed"}}
{"type":"item.completed","item":{"type":"agent_message","text":"private-synthetic-fixture"}}
{"type":"turn.completed"}"#;
        log.begin(None, Some(Agent::Codex));
        log.started(at(), 42);
        log.exited(
            at(),
            Some(123),
            Some(Agent::Codex),
            bytes,
            1,
            &model::digest(bytes),
        );
        let view = read(&delivery, log.identity.request.clone()).unwrap();
        let trace = view.trace.unwrap();
        assert_eq!(trace.tools, ToolLog::Observed);
        assert_eq!(trace.events.len(), 4);
        assert!(matches!(
            trace.events[1].event,
            Event::Tool {
                tool: Tool::Mcp,
                phase: Phase::Started
            }
        ));
        assert!(matches!(
            trace.events[2].event,
            Event::Tool {
                tool: Tool::Command,
                phase: Phase::Failed
            }
        ));
        assert!(trace.events[1].at.is_none() && trace.events[2].at.is_none());
        assert!(matches!(
            trace.events[3].event,
            Event::Exit {
                code: Some(1),
                elapsed_ms: Some(123),
                ..
            }
        ));
        assert!(
            !fs::read_to_string(&log.file)
                .unwrap()
                .contains("private-synthetic-fixture")
        );
    }

    #[test]
    fn malformed_unknown_omitted_and_unavailable_tool_events_are_explicit() {
        let mut bytes =
            b"broken\n{\"type\":\"item.completed\",\"item\":{\"type\":\"unknown\"}}\n".to_vec();
        for _ in 0..MAX_TOOLS + 3 {
            bytes.extend_from_slice(
                b"{\"type\":\"item.completed\",\"item\":{\"type\":\"file_change\"}}\n",
            );
        }
        bytes.extend_from_slice(b"{\"type\":\"turn.completed\"}");
        let (status, items, omitted) = tools_from_output(Some(Agent::Codex), &bytes);
        assert_eq!(
            (status, items.len(), omitted),
            (ToolLog::Partial, MAX_TOOLS, 3)
        );
        for agent in [None, Some(Agent::Claude), Some(Agent::Dsh)] {
            let (status, items, _) = tools_from_output(agent, &bytes);
            assert_eq!(status, ToolLog::Unavailable);
            assert!(items.is_empty());
        }
        assert_eq!(
            tools_from_output(Some(Agent::Codex), b"").0,
            ToolLog::Partial
        );
    }

    #[test]
    fn old_running_and_failed_attempts_cannot_fabricate_an_exit_or_duration() {
        let (_root, delivery, _config, _task, log) = fixture();
        assert!(
            read(&delivery, log.identity.request.clone())
                .unwrap()
                .trace
                .is_none()
        );
        log.begin(None, Some(Agent::Codex));
        assert!(log.load().unwrap().unwrap().events.is_empty());
        log.error(at(), ProcessError::Start);
        let t = log.load().unwrap().unwrap();
        assert_eq!(t.tools, ToolLog::Unavailable);
        assert!(matches!(
            &t.events[..],
            [Record {
                event: Event::ProcessError {
                    reason: Failure::Start
                },
                ..
            }]
        ));
    }

    #[test]
    fn stale_versions_and_foreign_sources_cannot_read_another_attempt() {
        let (root, delivery, config, mut task, log) = fixture();
        let req = log.identity.request.clone();
        log.begin(None, None);
        log.started(at(), 12);
        for wrong in [
            Request {
                scope: "c".repeat(64),
                ..req.clone()
            },
            Request {
                base: "b".repeat(40),
                ..req.clone()
            },
            Request {
                number: req.number + 1,
                ..req.clone()
            },
        ] {
            assert!(read(&delivery, wrong).is_err());
        }
        let mut wrong = req.clone();
        wrong.timestamp += chrono::Duration::seconds(1);
        assert!(read(&delivery, wrong).is_err());
        task.flow.as_mut().unwrap().generation += 1;
        let next = for_task(root.path(), &config, &task).unwrap();
        assert_ne!(log.file, next.file);
        let (path, other) = (log.file, next.identity);
        let bytes = fs::read(&path).unwrap();
        let mut trace: Trace = serde_json::from_slice(&bytes).unwrap();
        trace.identity = other;
        fs::write(&path, serde_json::to_vec(&trace).unwrap()).unwrap();
        assert!(read(&delivery, req).is_err());
    }

    #[test]
    fn corruption_or_unavailable_trace_never_modifies_the_business_record_or_creates_a_retry() {
        let (root, delivery, config, mut task, log) = fixture();
        let ledger = root.path().join(model::STATE_FILE);
        let original = fs::read(&ledger).unwrap();
        fs::write(&log.file, b"damaged synthetic trace").unwrap();
        log.begin(None, None);
        log.started(at(), 7);
        log.error(at(), ProcessError::Timeout);
        test_receipt(root.path(), &config, &task, at(), b"test receipt");
        assert!(read(&delivery, log.identity.request.clone()).is_err());
        assert_eq!(fs::read(&log.file).unwrap(), b"damaged synthetic trace");
        assert_eq!(fs::read(&ledger).unwrap(), original);
        let a = task.flow.as_mut().unwrap().attempts.last_mut().unwrap();
        assert_eq!(a.number, 1);
        a.process = Some(ProcessIdentity {
            pid: 7,
            executable: "private-synthetic-path".into(),
            start_token: Some("private-synthetic-token".into()),
        });
        assert_eq!(
            for_task(root.path(), &config, &task).unwrap().file,
            log.file
        );
    }

    #[test]
    fn recorder_ignores_contended_storage_and_read_rejects_a_conflicting_exit_receipt() {
        let (root, delivery, _, _, log) = fixture();
        log.begin(None, None);
        let held = journal::lock(&journal::companion(&log.file, ".lock"), true).unwrap();
        log.started(at(), 91);
        assert!(log.load().unwrap().unwrap().events.is_empty());
        drop(held);
        let digest = model::digest(b"mock");
        log.exited(at(), None, None, b"mock", 1, &digest);
        let path = root.path().join(model::STATE_FILE);
        let mut db = model::load_db(&path).unwrap();
        let a = db
            .tasks
            .get_mut(ID)
            .unwrap()
            .flow
            .as_mut()
            .unwrap()
            .attempts
            .last_mut()
            .unwrap();
        a.exit_code = Some(0);
        model::write_json(&path, &db).unwrap();
        assert!(
            read(&delivery, log.identity.request.clone())
                .err()
                .unwrap()
                .contains("不一致")
        );
    }

    #[test]
    fn recorded_os_process_and_saved_test_artifact_can_be_read_after_reopening() {
        use crate::task_process::{ProcessSpec, run_tracked};
        use std::time::{Duration, Instant};
        let (root, delivery, _, _, log) = fixture();
        let spec = ProcessSpec {
            binary: std::env::current_exe().unwrap(),
            args: [
                "--ignored",
                "--exact",
                "task_process::tests::process_fixture",
                "--nocapture",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            env: vec![],
            cwd: root.path().into(),
            input: b"trace-process-fixture".to_vec(),
            settle_helpers: false,
        };
        let mut process = None;
        let mut started = None;
        log.begin(None, None);
        let output = run_tracked(
            spec,
            Duration::from_secs(10),
            || false,
            |identity| {
                started = Some(Instant::now());
                log.started(Utc::now(), identity.pid);
                process = Some(identity);
                true
            },
            || true,
        )
        .unwrap();
        assert_eq!(output.exit_code, 0);
        assert!(String::from_utf8_lossy(&output.output).contains("INPUT=trace-process-fixture"));
        let digest = model::digest(&output.output);
        let elapsed = u64::try_from(started.unwrap().elapsed().as_millis()).unwrap();
        log.exited(
            Utc::now(),
            Some(elapsed),
            None,
            &output.output,
            output.exit_code,
            &digest,
        );
        let pid = process.as_ref().unwrap().pid;
        let path = root.path().join(model::STATE_FILE);
        let mut db = model::load_db(&path).unwrap();
        let saved = db.tasks.get_mut(ID).unwrap();
        let a = saved.flow.as_mut().unwrap().attempts.last_mut().unwrap();
        a.process = process;
        a.output_digest = Some(digest.clone());
        a.exit_code = Some(output.exit_code);
        a.outcome = Outcome::Passed;
        let bytes = serde_json::to_vec(
            &serde_json::json!({"commit":a.base,"exitCode":output.exit_code,"digest":digest}),
        )
        .unwrap();
        let receipt = root.path().join("fixture-test.json");
        super::super::workspace::persist_receipt(&receipt, &bytes).unwrap();
        let config = delivery.config().unwrap().unwrap();
        test_receipt(root.path(), &config, saved, Utc::now(), &bytes);
        model::write_json(&path, &db).unwrap();
        let reopened = Delivery::default();
        reopened.configure(root.path().into()).unwrap();
        let trace = read(&reopened, log.identity.request.clone())
            .unwrap()
            .trace
            .unwrap();
        assert!(matches!(trace.events[0].event,Event::Started{pid:p} if p==pid));
        assert!(
            matches!(&trace.events[1].event,Event::Exit{code:Some(0),elapsed_ms:Some(ms),output_digest} if *ms==elapsed && output_digest==&digest)
        );
        assert!(
            matches!(&trace.events[2].event,Event::Artifact{artifact:Artifact::TestReceipt,digest,..} if digest==&model::digest(&fs::read(&receipt).unwrap()))
        );
    }

    #[test]
    fn recovered_artifacts_are_idempotent_and_do_not_invent_process_events() {
        let (root, _delivery, config, mut task, log) = fixture();
        log.begin(None, None);
        let a = task.flow.as_mut().unwrap().attempts.last_mut().unwrap();
        a.step = "unit".into();
        a.outcome = Outcome::Passed;
        test_receipt(root.path(), &config, &task, at(), b"saved receipt");
        test_receipt(root.path(), &config, &task, at(), b"saved receipt");
        let t = log.load().unwrap().unwrap();
        assert!(matches!(
            &t.events[..],
            [Record {
                event: Event::Artifact {
                    artifact: Artifact::TestReceipt,
                    ..
                },
                ..
            }]
        ));
    }
}
