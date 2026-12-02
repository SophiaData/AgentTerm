use super::model::{self, Check, Config, Issue, Source, Task};
use crate::task_document::ProcessIdentity;
use crate::task_process::{self, CapturedProcessOutput, ProcessError, ProcessSpec};
use crate::tools::{self, ResolveResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const TB_FIELDS: &str = "taskId,parentTaskId,projectId,executorId,isDone,isArchived,content";
const ISSUE_MARKER: &str = "<!-- agentterm-teambition-delivery -->";

fn native(path: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    path.canonicalize().ok().filter(|path| path.is_file())
}

pub(super) fn executable(name: &str) -> Result<PathBuf, String> {
    let dirs = tools::candidate_search_dirs();
    let ResolveResult::Found(path) = tools::resolve_binary(&[name], &dirs) else {
        return Err(format!("找不到可直接启动的 {name} 程序"));
    };
    if let Some(binary) = native(path.clone()) {
        return Ok(binary);
    }
    #[cfg(windows)]
    if tools::is_windows_batch(&path)
        && let Some(dir) = path.parent()
    {
        if let Some(direct) = tools::resolve_direct_command(name, &path) {
            return native(direct.program).ok_or_else(|| format!("找不到可直接启动的 {name} 程序"));
        }
        let modules = dir.join("node_modules");
        let bundled = match name {
                "teambition-cli" => Some(modules.join("@tng/teambition-mcp-cli/vendor/teambition-cli.exe")),
                "codex" => Some(modules.join("@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe")),
                _ => None,
            };
        if let Some(binary) = bundled.and_then(native) {
            return Ok(binary);
        }
    }
    Err(format!("找不到可直接启动的 {name} 程序"))
}

pub(super) fn verify_checks(config: &Config) -> Result<(), String> {
    for check in [&config.unit, &config.integration] {
        if native(check.program.clone()).is_none() {
            return Err("测试命令须指定本机可直接执行的程序".into());
        }
    }
    Ok(())
}

pub(super) fn tracked(
    check: Check,
    cwd: &Path,
    input: Vec<u8>,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
    started: impl FnOnce(ProcessIdentity) -> bool,
) -> Result<CapturedProcessOutput, ProcessError> {
    let mut spec = ProcessSpec {
        binary: check.program,
        args: check.args,
        cwd: cwd.into(),
        input,
        env: vec![],
        settle_helpers: true,
    };
    if spec.binary.file_name().and_then(|name| name.to_str()) == Some("DeepSeek Harness.exe") {
        let binary = spec
            .binary
            .canonicalize()
            .map_err(|_| ProcessError::Start)?;
        let shim = binary
            .parent()
            .ok_or(ProcessError::Start)?
            .join("resources/runtime/cli/bin/dsh.cmd");
        let direct = tools::resolve_direct_command("dsh", &shim).ok_or(ProcessError::Start)?;
        spec.args.splice(..0, direct.prefix_args);
        spec.env = direct
            .env
            .into_iter()
            .map(|(key, value)| (key, value.into()))
            .collect();
    }
    task_process::run_tracked(spec, timeout, cancelled, started, || true)
}

pub(super) fn call(
    name: &str,
    args: Vec<String>,
    input: Vec<u8>,
    cwd: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    if cancelled() {
        return Err("交付时段已结束，等待下个时段核实".into());
    }
    let check = Check {
        program: executable(name)?,
        args,
    };
    match tracked(check, cwd, input, CALL_TIMEOUT, cancelled, |_| true) {
        Ok(result) if result.exit_code == 0 => Ok(result.output),
        Ok(result) => Err(format!("{name} 返回失败，退出码 {}", result.exit_code)),
        Err(error) => Err(format!("{name} 调用未取得有效回执（{error:?}）")),
    }
}

pub(super) fn parse<T: serde::de::DeserializeOwned>(
    output: &[u8],
    label: &str,
) -> Result<T, String> {
    serde_json::from_slice(output).map_err(|_| format!("{label} 返回格式无效"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Identity {
    pub user_id: String,
    name: String,
    is_disabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TbPage {
    result: Vec<TbTask>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TbTask {
    task_id: String,
    parent_task_id: Option<String>,
    project_id: String,
    executor_id: Option<String>,
    is_done: bool,
    is_archived: bool,
    content: String,
    note: Option<String>,
}

pub(super) struct ListedTask {
    pub source: Source,
    pub parent_id: String,
}

impl TbTask {
    fn eligible(&self, config: &Config, identity: &Identity) -> bool {
        self.project_id == config.source_project
            && self.executor_id.as_deref() == Some(&identity.user_id)
            && !self.is_done
            && !self.is_archived
            && model::tb_id(&self.task_id)
            && self.parent_task_id.as_deref().is_some_and(model::tb_id)
            && (config.only_task_ids.is_empty() || config.only_task_ids.contains(&self.task_id))
    }

    fn listed(self) -> Result<ListedTask, String> {
        let note = self.note.unwrap_or_default();
        if !model::text(&self.content, 1024) || note.len() > 32 * 1024 {
            return Err("Teambition 任务标题或描述超出自动交付上限".into());
        }
        let url = format!(
            "https://www.teambition.com/project/{}/tasks/scrum/task/{}",
            self.project_id, self.task_id
        );
        Ok(ListedTask {
            source: Source {
                id: self.task_id,
                title: self.content,
                note,
                url,
            },
            parent_id: self
                .parent_task_id
                .filter(|id| model::tb_id(id))
                .ok_or("子任务缺少父任务编号")?,
        })
    }
}

pub(super) struct Sources<'a> {
    pub config: &'a Config,
    pub cwd: &'a Path,
    pub cancelled: &'a dyn Fn() -> bool,
}

impl Sources<'_> {
    pub(super) fn identity(&self) -> Result<Identity, String> {
        let output = call(
            "teambition-cli",
            strings(&["user", "me", "--json"]),
            vec![],
            self.cwd,
            self.cancelled,
        )?;
        let identity: Identity = parse(&output, "Teambition 当前用户")?;
        if identity.name != self.config.source_executor
            || identity.is_disabled
            || !model::tb_id(&identity.user_id)
        {
            return Err("Teambition 登录身份与接单负责人不匹配".into());
        }
        Ok(identity)
    }

    pub(super) fn list(&self, identity: &Identity) -> Result<Vec<ListedTask>, String> {
        let tql = format!(
            "projectId = \"{}\" AND executorId = me() AND isDone = false ORDER BY updated DESC",
            self.config.source_project
        );
        let mut token = None;
        let mut seen = BTreeSet::new();
        let mut eligible = Vec::new();
        for _ in 0..1000 {
            let mut args = strings(&[
                "task",
                "query",
                "--tql",
                &tql,
                "--fields",
                TB_FIELDS,
                "--page-size",
                "50",
                "--json",
            ]);
            if let Some(value) = token.take() {
                args.extend(["--page-token".into(), value]);
            }
            let output = call("teambition-cli", args, vec![], self.cwd, self.cancelled)?;
            let page: TbPage = parse(&output, "Teambition 任务列表")?;
            let previous = seen.len();
            for row in page.result {
                if seen.insert(row.task_id.clone()) && row.eligible(self.config, identity) {
                    eligible.push(row.listed()?);
                }
            }
            token = page.next_page_token.filter(|value| !value.is_empty());
            if token.is_none() {
                eligible.sort_by(|a, b| a.source.id.cmp(&b.source.id));
                return Ok(eligible);
            }
            if seen.len() == previous {
                return Err("Teambition 分页未前进，保留上次接单状态".into());
            }
        }
        Err("Teambition 分页超出上限，保留上次接单状态".into())
    }

    fn details(&self, ids: &[&str], fields: &str) -> Result<Vec<TbTask>, String> {
        if ids.iter().any(|id| !model::tb_id(id)) {
            return Err("Teambition 任务编号无效".into());
        }
        let ids_arg = ids.join(",");
        let args = strings(&[
            "task",
            "query",
            "--task-id",
            &ids_arg,
            "--fields",
            fields,
            "--json",
        ]);
        let output = call("teambition-cli", args, vec![], self.cwd, self.cancelled)?;
        let page: TbPage = parse(&output, "Teambition 任务详情")?;
        let mut seen = BTreeSet::new();
        if page
            .result
            .iter()
            .any(|row| !ids.contains(&row.task_id.as_str()) || !seen.insert(row.task_id.as_str()))
            || page.next_page_token.is_some_and(|token| !token.is_empty())
        {
            return Err("Teambition 详情与请求的任务不匹配".into());
        }
        Ok(page.result)
    }

    pub(super) fn sources(
        &self,
        ids: &[&str],
        identity: &Identity,
    ) -> Result<Vec<ListedTask>, String> {
        let fields = format!("{TB_FIELDS},note");
        self.details(ids, &fields)?
            .into_iter()
            .filter(|row| row.eligible(self.config, identity))
            .map(TbTask::listed)
            .collect()
    }

    pub(super) fn source(&self, id: &str, identity: &Identity) -> Result<Option<Source>, String> {
        Ok(self
            .sources(&[id], identity)?
            .pop()
            .map(|entry| entry.source))
    }

    pub(super) fn inspect(&self, id: &str) -> Result<(String, Option<String>), String> {
        let identity = self.identity()?;
        let Some(row) = self.details(&[id], TB_FIELDS)?.pop() else {
            return Ok((
                "Teambition 中没有找到这张任务，或当前账号无权查看".into(),
                None,
            ));
        };
        if row.project_id != self.config.source_project {
            return Ok(("这张任务不在已配置的 Teambition 项目中".into(), None));
        }
        if row.executor_id.as_deref() != Some(&identity.user_id) {
            return Ok(("这张任务的执行人不是当前接单账号".into(), None));
        }
        let reason = if row.is_done || row.is_archived {
            "这张任务已完成或已归档"
        } else if !row.parent_task_id.as_deref().is_some_and(model::tb_id) {
            "这是父任务。自动接单范围是分配给你的未完成子任务"
        } else if !self.config.only_task_ids.is_empty()
            && !self.config.only_task_ids.iter().any(|task| task == id)
        {
            "这张子任务不在当前指定的任务范围内"
        } else {
            "符合接单条件。可立即扫描查看当前队列和 Issue"
        };
        Ok((reason.into(), Some(row.content)))
    }
}

#[derive(Deserialize)]
struct GithubIssue {
    number: u64,
    html_url: String,
    title: String,
    body: Option<String>,
    state: String,
    pull_request: Option<Value>,
    #[serde(default)]
    agentterm_owned: bool,
}

fn issue_key(row: &GithubIssue) -> Option<String> {
    if row.pull_request.is_some() {
        return None;
    }
    let rest = row.title.strip_prefix("[TB:")?;
    let (id, _) = rest.split_once(']')?;
    let id = id.to_ascii_lowercase();
    model::tb_id(&id).then_some(id)
}

impl Sources<'_> {
    fn issue_from(&self, row: &GithubIssue) -> Result<Issue, String> {
        let expected = format!(
            "https://github.com/{}/issues/{}",
            self.config.github_repo, row.number
        );
        if row.number == 0
            || !row.html_url.eq_ignore_ascii_case(&expected)
            || !matches!(row.state.as_str(), "open" | "closed")
        {
            return Err("GitHub Issue 回执无法核实".into());
        }
        Ok(Issue {
            number: row.number,
            url: row.html_url.clone(),
            closed: row.state == "closed",
            agentterm_owned: row.agentterm_owned
                || row
                    .body
                    .as_deref()
                    .is_some_and(|body| body.contains(ISSUE_MARKER)),
        })
    }

    fn gh(&self, args: Vec<String>, input: Vec<u8>) -> Result<Vec<u8>, String> {
        call("gh", args, input, self.cwd, self.cancelled)
    }

    pub(super) fn issues(
        &self,
        ids: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Vec<Issue>>, String> {
        let mut matched: BTreeMap<String, Vec<Issue>> = BTreeMap::new();
        if ids.is_empty() {
            return Ok(matched);
        }
        for page in 1..=1000 {
            // A bounded transport page is independent of the number of issues
            // in the repo. Retrieve only identity fields and the marker flag.
            let path = format!(
                "repos/{}/issues?state=all&sort=created&direction=asc&per_page=25&page={page}",
                self.config.github_repo
            );
            let jq = format!(
                "map({{number,html_url,title,state,pull_request: (if has(\"pull_request\") then true else null end), agentterm_owned: ((.body // \"\") | contains(\"{ISSUE_MARKER}\"))}})"
            );
            let output = self.gh(strings(&["api", &path, "--jq", &jq]), vec![])?;
            let rows: Vec<GithubIssue> = parse(&output, "GitHub Issue 列表")?;
            for row in &rows {
                if let Some(id) = issue_key(row).filter(|id| ids.contains(id)) {
                    let issue = self.issue_from(row)?;
                    let issues = matched.entry(id).or_default();
                    if !issues.iter().any(|seen| seen.number == issue.number) {
                        issues.push(issue);
                    }
                }
            }
            if rows.len() < 25 {
                return Ok(matched);
            }
        }
        Err("GitHub Issue 分页超出上限，需核实后再登记".into())
    }

    pub(super) fn create(&self, source: &Source) -> Result<Issue, String> {
        let title: String = source
            .title
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        let body = format!(
            "{ISSUE_MARKER}\n\n[Teambition 原子任务]({})\n\nTeambition taskId `{}`\n\n由 AgentTerm 工作台交付。",
            source.url, source.id
        );
        let input = json!({ "title": format!("[TB:{}] {title}", source.id), "body": body });
        let path = format!("repos/{}/issues", self.config.github_repo);
        let output = self.gh(
            strings(&["api", "--method", "POST", &path, "--input", "-"]),
            input.to_string().into_bytes(),
        )?;
        let row: GithubIssue = parse(&output, "新建 Issue")?;
        if issue_key(&row).as_deref() != Some(source.id.as_str())
            || !row
                .body
                .as_deref()
                .is_some_and(|body| body.contains(&source.url))
        {
            return Err("新建 Issue 与来源不匹配，等待重新核实".into());
        }
        self.issue_from(&row)
    }

    pub(super) fn verify_issue(&self, task: &Task) -> Result<Issue, String> {
        let issue = task.issue()?;
        let path = format!("repos/{}/issues/{}", self.config.github_repo, issue.number);
        let jq = format!(
            "{{number,html_url,title,state,pull_request:(if has(\"pull_request\") then true else null end),agentterm_owned:((.body // \"\") | contains(\"{ISSUE_MARKER}\"))}}"
        );
        let output = self.gh(strings(&["api", &path, "--jq", &jq]), vec![])?;
        let row: GithubIssue = parse(&output, "关联 Issue")?;
        if issue_key(&row).as_deref() != Some(task.source.id.as_str()) {
            return Err("关联 Issue 与原任务的标识不一致".into());
        }
        let current = self.issue_from(&row)?;
        if !current.agentterm_owned {
            return Err("Issue 的 AgentTerm 归属标记未核实，等待接单检查".into());
        }
        Ok(current)
    }

    pub(super) fn claim_existing(&self, source: &Source, issue: &Issue) -> Result<Issue, String> {
        if issue.agentterm_owned {
            return Ok(issue.clone());
        }
        let path = format!("repos/{}/issues/{}", self.config.github_repo, issue.number);
        const VIEW: &str = "{number,html_url,title,state,body,pull_request:(if has(\"pull_request\") then true else null end)}";
        let row: GithubIssue = parse(
            &self.gh(strings(&["api", &path, "--jq", VIEW]), vec![])?,
            "交接 Issue",
        )?;
        if self.issue_from(&row)?.number != issue.number
            || issue_key(&row).as_deref() != Some(&source.id)
        {
            return Err("交接前无法核实 Issue 与原子任务关系".into());
        }
        let old = row.body.unwrap_or_default();
        if old.contains(ISSUE_MARKER) {
            return Ok(Issue {
                agentterm_owned: true,
                closed: row.state == "closed",
                ..issue.clone()
            });
        }
        let body = format!(
            "{old}\n\n{ISSUE_MARKER}\n\n[Teambition 原子任务]({})",
            source.url
        );
        let payload = json!({"body": body}).to_string().into_bytes();
        let output = self.gh(
            strings(&[
                "api", "--method", "PATCH", &path, "--input", "-", "--jq", VIEW,
            ]),
            payload,
        )?;
        let saved: GithubIssue = parse(&output, "交接 Issue")?;
        if issue_key(&saved).as_deref() != Some(&source.id)
            || saved.body.as_deref() != Some(body.as_str())
        {
            return Err("Issue 交接回执未核实".into());
        }
        let linked = self.issue_from(&saved)?;
        if linked.number != issue.number || !linked.agentterm_owned {
            return Err("Issue 交接标识未核实".into());
        }
        Ok(linked)
    }

    pub(super) fn comment_exists(&self, issue: &Issue, marker: &str) -> Result<bool, String> {
        for page in 1..=1000 {
            let path = format!(
                "repos/{}/issues/{}/comments?per_page=20&page={page}",
                self.config.github_repo, issue.number
            );
            let key = serde_json::to_string(marker).map_err(|_| "交付回执标识无效")?;
            let filter = format!("map(.body | startswith({key}))");
            let output = self.gh(strings(&["api", &path, "--jq", &filter]), vec![])?;
            let rows: Vec<bool> = parse(&output, "GitHub 交付回执")?;
            if rows.iter().any(|value| *value) {
                return Ok(true);
            }
            if rows.len() < 20 {
                return Ok(false);
            }
        }
        Err("GitHub 交付回执分页超出上限".into())
    }

    pub(super) fn comment(&self, issue: &Issue, body: &str) -> Result<(), String> {
        let path = format!(
            "repos/{}/issues/{}/comments",
            self.config.github_repo, issue.number
        );
        let payload = json!({ "body": body }).to_string().into_bytes();
        let output = self.gh(
            strings(&[
                "api", "--method", "POST", &path, "--input", "-", "--jq", ".body",
            ]),
            payload,
        )?;
        if String::from_utf8_lossy(&output).trim_end() != body.trim_end() {
            return Err("GitHub 交付回执内容无法核实".into());
        }
        Ok(())
    }
}

pub(super) fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}
