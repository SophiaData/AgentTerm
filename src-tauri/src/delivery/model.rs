use crate::{journal, task_document::ProcessIdentity};
use chrono::{DateTime, FixedOffset, Timelike, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) const TRIES: usize = 3;
pub(super) const PREFIX: &str = "teambition-";
pub(super) const CONFIG_FILE: &str = "agentterm-delivery-config.json";
pub(super) const CONFIG_LIMIT: u64 = 64 * 1024;
pub(super) const STATE_FILE: &str = "agentterm-delivery-state.json";
pub(super) const SCAN_FILE: &str = "agentterm-delivery-intake.json";

pub(super) fn scan_slot(now: DateTime<Utc>) -> Option<i64> {
    let local = now.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8"));
    (8..23)
        .contains(&local.hour())
        .then(|| now.timestamp().div_euclid(3600))
}

pub(super) fn tb_id(value: &str) -> bool {
    value.len() == 24
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn digest(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))
}

pub(super) fn json_digest(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_vec(value)
        .map(|bytes| digest(&bytes))
        .map_err(|_| "无法计算交付证据摘要".into())
}

pub(super) fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !matches!(value, "." | "..")
}

/// Git paths have a single spelling, no control characters, Windows device
/// aliases, config files or filesystem indirection. Config roots use this too.
pub(super) fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 240
        && path.split('/').all(|part| {
            let lower = part.to_ascii_lowercase();
            let stem = lower.split('.').next().unwrap_or_default();
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "\\:<>|?*\"".contains(c))
                && !matches!(stem, "con" | "prn" | "aux" | "nul")
                && !["com", "lpt"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|suffix| {
                        suffix.chars().count() == 1
                            && suffix
                                .chars()
                                .any(|c| c.is_ascii_digit() || "¹²³".contains(c))
                    })
                })
                && !matches!(lower.as_str(), "credentials" | "secrets" | "cookies")
                && ![".pem", ".key", ".pfx", ".env", ".p12"]
                    .iter()
                    .any(|ext| lower.ends_with(ext))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Agent {
    Claude,
    Codex,
    Dsh,
}

impl Agent {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Dsh => "DSH",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Role {
    Frontend,
    Backend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Agents {
    #[serde(default = "default_planner")]
    pub planner: Agent,
    pub frontend: Agent,
    pub backend: Agent,
    pub reviewer: Agent,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            planner: Agent::Claude,
            frontend: Agent::Dsh,
            backend: Agent::Codex,
            reviewer: Agent::Claude,
        }
    }
}

fn default_planner() -> Agent {
    Agent::Claude
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Check {
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Config {
    pub enabled: bool,
    #[serde(default)]
    pub preview_only: bool,
    pub source_project: String,
    pub source_executor: String,
    pub github_repo: String,
    #[serde(default)]
    pub project_dir: PathBuf,
    pub data_dir: Option<PathBuf>,
    #[serde(default)]
    pub base_ref: String,
    #[serde(default)]
    pub writable_roots: Vec<String>,
    #[serde(default)]
    pub agents: Agents,
    #[serde(default)]
    pub unit: Check,
    #[serde(default)]
    pub integration: Check,
    #[serde(default)]
    pub only_task_ids: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
}

impl Config {
    pub(super) fn preview(
        source_project: String,
        source_executor: String,
        github_repo: String,
    ) -> Self {
        Self {
            enabled: true,
            preview_only: true,
            source_project,
            source_executor,
            github_repo,
            project_dir: PathBuf::new(),
            data_dir: None,
            base_ref: String::new(),
            writable_roots: Vec::new(),
            agents: Agents::default(),
            unit: Check::default(),
            integration: Check::default(),
            only_task_ids: Vec::new(),
            timeout_seconds: default_timeout(),
        }
    }
}

fn default_timeout() -> u64 {
    900
}

impl Config {
    pub(super) fn validate(&self) -> Result<(), String> {
        let valid_repo = self
            .github_repo
            .split_once('/')
            .is_some_and(|(a, b)| slug(a) && slug(b));
        if !tb_id(&self.source_project) {
            return Err("Teambition 项目 ID 应为 24 位小写十六进制字符".into());
        }
        if !text(&self.source_executor, 120) || self.source_executor.chars().any(char::is_control) {
            return Err("请输入当前 Teambition 登录用户的姓名".into());
        }
        if !valid_repo {
            return Err("GitHub 仓库请填写 owner/repo".into());
        }
        if self.only_task_ids.len() > 100 || self.only_task_ids.iter().any(|id| !tb_id(id)) {
            return Err("指定子任务须使用 24 位任务 ID，最多 100 张".into());
        }
        if !self.preview_only {
            return self.validate_execution();
        }
        Ok(())
    }

    pub(super) fn validate_execution(&self) -> Result<(), String> {
        let valid_ref = self.base_ref.starts_with("refs/")
            && self.base_ref.len() <= 160
            && self.base_ref.split('/').all(slug)
            && !self.base_ref.contains("..");
        if !valid_ref
            || !self.project_dir.is_absolute()
            || self
                .data_dir
                .as_ref()
                .is_some_and(|path| !path.is_absolute())
        {
            return Err("请在交付配置填写本机 Git 根目录和完整基线 ref".into());
        }
        if self.writable_roots.is_empty()
            || self.writable_roots.len() > 32
            || self.writable_roots.iter().any(|root| !safe_path(root))
        {
            return Err("请在交付配置填写可改目录或文件".into());
        }
        if !(1..=3600).contains(&self.timeout_seconds)
            || ![&self.unit, &self.integration].iter().all(|check| {
                check.program.is_absolute()
                    && !check.args.is_empty()
                    && check.args.len() <= 64
                    && check
                        .args
                        .iter()
                        .all(|arg| arg.len() < 4096 && !arg.contains('\0'))
            })
        {
            return Err("请核对自动化测试、集成测试的程序绝对路径、参数和超时".into());
        }
        Ok(())
    }

    pub(super) fn identity(&self) -> Result<String, String> {
        json_digest(&(
            &self.source_project,
            &self.source_executor,
            &self.github_repo,
        ))
    }

    pub(super) fn intake_scope(&self) -> Result<String, String> {
        let ids: BTreeSet<_> = self.only_task_ids.iter().collect();
        if self.preview_only {
            json_digest(&("preview", ids))
        } else {
            json_digest(&ids)
        }
    }

    pub(super) fn contract(&self) -> Result<String, String> {
        json_digest(&(
            &self.project_dir,
            &self.data_dir,
            &self.base_ref,
            &self.writable_roots,
            &self.unit,
            &self.integration,
        ))
    }

    pub(super) fn agent(&self, role: Role) -> Agent {
        match role {
            Role::Frontend => self.agents.frontend,
            Role::Backend => self.agents.backend,
        }
    }

    pub(super) fn allows(&self, path: &str) -> bool {
        safe_path(path)
            && self.writable_roots.iter().any(|root| {
                path == root
                    || path
                        .strip_prefix(root)
                        .is_some_and(|extra| extra.starts_with('/'))
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Source {
    pub id: String,
    pub title: String,
    pub note: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Issue {
    pub number: u64,
    pub url: String,
    pub closed: bool,
    #[serde(default)]
    pub agentterm_owned: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(super) enum Registration {
    #[default]
    Pending,
    Posting,
    Ambiguous,
    Linked {
        issue: Issue,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Item {
    pub id: String,
    pub role: Role,
    pub instruction: String,
    pub paths: Vec<String>,
    pub acceptance: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Plan {
    pub interface_contract: String,
    pub items: Vec<Item>,
    pub acceptance: Vec<String>,
}

impl Plan {
    pub(super) fn validate(&self, config: &Config) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        if !text(&self.interface_contract, 8192)
            || !checklist(&self.acceptance)
            || !(1..=8).contains(&self.items.len())
            || self.items.iter().any(|item| {
                !slug(&item.id)
                    || !ids.insert(&item.id)
                    || !text(&item.instruction, 4096)
                    || !checklist(&item.acceptance)
                    || !(1..=12).contains(&item.paths.len())
                    || item.paths.iter().any(|path| !config.allows(path))
            })
        {
            return Err("方案缺少接口约定、明确的工作项、允许修改的文件或验收清单".into());
        }
        Ok(())
    }

    pub(super) fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }
}

pub(super) fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.contains('\0')
}

fn checklist(values: &[String]) -> bool {
    (1..=24).contains(&values.len()) && values.iter().all(|value| text(value, 1024))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Stage {
    Plan,
    PlanApproval,
    Build,
    Unit,
    Review,
    Integration,
    Report,
    ReleaseApproval,
    Approved,
    Released,
    Abandoned,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Approval {
    pub target: String,
    pub at: DateTime<Utc>,
    pub method: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlanHistory {
    pub version: String,
    pub plan: Plan,
    pub approval: Option<Approval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_context: Option<crate::project_context::ProjectExecutionContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Outcome {
    Running,
    Processing,
    Passed,
    Failed,
    Interrupted,
    Uncertain,
}

impl Outcome {
    pub(super) fn unresolved(&self) -> bool {
        matches!(self, Self::Running | Self::Processing | Self::Uncertain)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Attempt {
    pub step: String,
    pub number: usize,
    pub runner: String,
    pub timestamp: DateTime<Utc>,
    pub base: String,
    pub process: Option<ProcessIdentity>,
    pub outcome: Outcome,
    pub summary: String,
    pub exit_code: Option<i32>,
    pub output_digest: Option<String>,
    pub commit: Option<String>,
    pub patch: Option<Vec<FileChange>>,
    #[serde(default)]
    pub acceptance: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FileChange {
    pub path: String,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CheckEvidence {
    pub commit: String,
    pub command: Check,
    pub exit_code: i32,
    pub output_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    pub marker: String,
    pub body: String,
    pub posting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Workflow {
    pub contract: String,
    pub project_id: String,
    pub generation: u64,
    pub worktree: PathBuf,
    pub base: String,
    pub head: String,
    pub stage: Stage,
    pub plan: Option<Plan>,
    pub plan_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_context: Option<crate::project_context::ProjectExecutionContext>,
    pub plan_approval: Option<Approval>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prior_plans: Vec<PlanHistory>,
    pub item: Option<String>,
    pub done_items: BTreeSet<String>,
    pub unit: Option<CheckEvidence>,
    pub review: Option<String>,
    pub review_notes: Vec<String>,
    pub integration: Option<CheckEvidence>,
    pub release_approval: Option<Approval>,
    pub reported: Option<String>,
    pub report: Option<Report>,
    pub attempts: Vec<Attempt>,
    /// Attempt log offset immediately after the last human rejection of a plan.
    #[serde(default)]
    pub plan_cycle_start: usize,
    pub feedback: Option<String>,
    pub hold: Option<String>,
    pub disposition: Option<String>,
    pub revision: u64,
}

impl Workflow {
    pub(super) fn new(
        config: &Config,
        project_id: String,
        base: String,
        worktree: PathBuf,
    ) -> Result<Self, String> {
        Ok(Self {
            contract: config.contract()?,
            project_id,
            generation: 0,
            worktree,
            head: base.clone(),
            base,
            stage: Stage::Plan,
            plan: None,
            plan_base: None,
            project_context: None,
            plan_approval: None,
            prior_plans: Vec::new(),
            item: None,
            done_items: BTreeSet::new(),
            unit: None,
            review: None,
            review_notes: Vec::new(),
            integration: None,
            release_approval: None,
            reported: None,
            report: None,
            attempts: Vec::new(),
            plan_cycle_start: 0,
            feedback: None,
            hold: None,
            disposition: None,
            revision: 1,
        })
    }

    pub(super) fn plan_version(&self, source: &Source) -> Result<String, String> {
        match (&self.plan, &self.plan_base) {
            (Some(plan), Some(base)) if self.project_context.is_some() => {
                json_digest(&(source, base, &self.contract, plan, &self.project_context))
            }
            (Some(plan), Some(base)) => json_digest(&(source, base, &self.contract, plan)),
            _ => Err("当前任务还没有可确认的方案".into()),
        }
    }

    pub(super) fn plan_is_approved(&self, source: &Source) -> bool {
        self.plan_version(source).ok().is_some_and(|version| {
            self.plan_approval
                .as_ref()
                .is_some_and(|approval| approval.target == version)
        })
    }

    pub(super) fn tested(&self) -> bool {
        self.unit
            .as_ref()
            .is_some_and(|result| result.commit == self.head && result.exit_code == 0)
            && self.review.as_ref() == Some(&self.head)
            && self
                .integration
                .as_ref()
                .is_some_and(|result| result.commit == self.head && result.exit_code == 0)
    }

    pub(super) fn publication_is_approved(&self) -> bool {
        self.stage == Stage::Approved
            && self.tested()
            && self
                .release_approval
                .as_ref()
                .is_some_and(|approval| approval.target == self.head)
    }

    pub(super) fn invalidate_checks(&mut self) {
        self.unit = None;
        self.review = None;
        self.review_notes.clear();
        self.integration = None;
        self.reported = None;
        self.report = None;
        self.release_approval = None;
    }

    pub(super) fn next_item(&mut self) -> Result<(), String> {
        let plan = self.plan.as_ref().ok_or("未找到已确认方案")?;
        self.item = plan
            .items
            .iter()
            .find(|item| !self.done_items.contains(&item.id))
            .map(|item| item.id.clone());
        self.stage = if self.item.is_some() {
            Stage::Build
        } else {
            Stage::Unit
        };
        Ok(())
    }

    pub(super) fn repair(&mut self, id: &str, reason: String) -> Result<(), String> {
        if self.plan.as_ref().and_then(|plan| plan.item(id)).is_none() {
            return Err("退回的工作项不在已确认方案中".into());
        }
        self.done_items.remove(id);
        self.invalidate_checks();
        self.stage = Stage::Build;
        self.item = Some(id.into());
        self.feedback = Some(reason);
        Ok(())
    }

    pub(super) fn tries(&self, step: &str) -> usize {
        let start = if step == "plan" {
            self.plan_cycle_start
        } else {
            0
        };
        self.attempts
            .get(start..)
            .unwrap_or(&self.attempts)
            .iter()
            .filter(|attempt| attempt.step == step && attempt.outcome != Outcome::Interrupted)
            .count()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Task {
    pub source: Source,
    pub eligible: bool,
    pub known_issue_number: Option<u64>,
    pub registration: Registration,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_error: Option<String>,
    pub flow: Option<Workflow>,
}

impl Task {
    pub(super) fn id(&self) -> String {
        format!("{PREFIX}{}", self.source.id)
    }

    pub(super) fn issue(&self) -> Result<&Issue, String> {
        match &self.registration {
            Registration::Linked { issue } => Ok(issue),
            _ => Err("尚未核实关联 Issue".into()),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Db {
    pub schema: u32,
    pub binding: String,
    pub executor_id: Option<String>,
    pub scanned_slot: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconciled_scan_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub intake_scope: String,
    pub tasks: BTreeMap<String, Task>,
}

impl Db {
    pub(super) fn needs_scan(&self, slot: i64) -> bool {
        self.scanned_slot != Some(slot)
    }
}

pub(super) fn read_json<T: DeserializeOwned>(path: &Path, limit: u64) -> Result<Option<T>, String> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
            let bytes = journal::read_bytes(path, limit).map_err(|_| "交付记录不可读或超过容量")?;
            serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| "交付配置或记录格式无效，需核实".into())
        }
        _ => Err("交付配置和记录必须是本机普通文件".into()),
    }
}

pub(super) fn transact<T>(
    path: &Path,
    apply: impl FnOnce(&mut Db) -> Result<T, String>,
) -> Result<T, String> {
    let lock_path = journal::companion(path, ".lock");
    let _lock = journal::lock_with_retry(&lock_path, true).map_err(|_| "交付记录正在更新")?;
    let mut db = load_db(path)?;
    let result = apply(&mut db)?;
    write_json(path, &db)?;
    Ok(result)
}

pub(super) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "交付记录不能序列化")?;
    if bytes.len() as u64 > journal::HARD_READ_LIMIT {
        return Err("交付记录已达容量上限，保留原记录".into());
    }
    let parent = path.parent().ok_or("交付记录目录不存在")?;
    let mut candidate = tempfile::NamedTempFile::new_in(parent).map_err(|_| "无法保存交付记录")?;
    candidate
        .write_all(&bytes)
        .and_then(|_| candidate.as_file().sync_all())
        .map_err(|_| "无法保存交付记录")?;
    candidate
        .persist(path)
        .map_err(|_| "交付记录回执不明，需重新读取")?;
    journal::sync_parent(path).map_err(|_| "无法核实交付记录已保存".into())
}

pub(super) fn load_db(path: &Path) -> Result<Db, String> {
    let saved: Option<Db> = read_json(path, journal::HARD_READ_LIMIT)?;
    match saved {
        Some(db) if db.schema == 1 => Ok(db),
        Some(_) => Err("交付记录版本未知，需核实".into()),
        None => Ok(Db {
            schema: 1,
            ..Db::default()
        }),
    }
}
