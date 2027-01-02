//! Strict read-only GitHub Issue lookup through the user's existing `gh` CLI.
//!
//! This module never builds shell command strings, accepts only a canonical
//! `owner/repo#number` reference, and discards raw command output after parsing.

use crate::task_document::GitHubIssueSource;
use crate::task_process::{
    BoundedCaptureOutput, BoundedCaptureSpec, ProcessError, capture_bounded,
};
use crate::tools::{ResolveResult, candidate_search_dirs, is_windows_batch, resolve_binary};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

pub(crate) const GITHUB_HOST: &str = "github.com";
const GH_TIMEOUT: Duration = Duration::from_secs(15);
const STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const STDERR_LIMIT: usize = 64 * 1024;
const MAX_RAW_TITLE_BYTES: usize = 4 * 1024;
const MAX_STORED_TITLE_BYTES: usize = 1024;
const MAX_RAW_BODY_BYTES: usize = 256 * 1024;
const MAX_STORED_BODY_BYTES: usize = 48 * 1024;
const MAX_LABELS: usize = 30;
const MAX_ASSIGNEES: usize = 30;
const MAX_LIFECYCLE_FIELD_BYTES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitHubIssueReference {
    pub owner: String,
    pub repository: String,
    pub number: u64,
}

impl GitHubIssueReference {
    pub(crate) fn canonical(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repository, self.number)
    }

    fn repository_full_name(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }

    fn api_path(&self) -> String {
        format!(
            "/repos/{}/{}/issues/{}",
            self.owner, self.repository, self.number
        )
    }

    fn canonical_html_url(&self) -> String {
        format!(
            "https://{GITHUB_HOST}/{}/{}/issues/{}",
            self.owner, self.repository, self.number
        )
    }

    fn api_url(&self) -> String {
        format!(
            "https://api.github.com/repos/{}/{}/issues/{}",
            self.owner, self.repository, self.number
        )
    }

    fn repository_url(&self) -> String {
        format!(
            "https://api.github.com/repos/{}/{}",
            self.owner, self.repository
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitHubIssueSnapshot {
    pub reference: GitHubIssueReference,
    pub task_id: String,
    pub issue: GitHubIssueSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitHubIssueError {
    InvalidReference,
    Unavailable,
    Authentication,
    RateLimited,
    Network,
    NotFound,
    Timeout,
    OutputLimit,
    ReadFailed,
    InvalidResponse,
    PullRequest,
}

impl GitHubIssueError {
    pub(crate) fn user_message(self) -> &'static str {
        match self {
            Self::InvalidReference => {
                "GitHub Issue 引用必须是规范的 owner/repo#number，且编号与仓库名合法。"
            }
            Self::Unavailable => "未找到可安全执行的 GitHub CLI（gh）；仅支持本机原生 gh。",
            Self::Authentication => "GitHub CLI 未登录或认证不可用，请先在用户环境中完成 gh 登录。",
            Self::RateLimited => "GitHub 只读接口暂时限流，请稍后重试。",
            Self::Network => "读取 GitHub Issue 时网络不可用，请检查本机网络后重试。",
            Self::NotFound => "GitHub Issue 不存在，或当前账号无权只读访问。",
            Self::Timeout => "读取 GitHub Issue 超时，请稍后重试。",
            Self::OutputLimit => "GitHub Issue 响应超过允许上限，已拒绝读取。",
            Self::ReadFailed => "无法只读读取 GitHub Issue，请稍后重试。",
            Self::InvalidResponse => "GitHub Issue 响应格式不完整或来源字段不一致，已拒绝。",
            Self::PullRequest => "该引用指向 Pull Request，不是可接入的 Issue。",
        }
    }
}

pub(crate) trait GitHubIssueRunner {
    fn run(&self, args: &[String]) -> Result<BoundedCaptureOutput, ProcessError>;
}

pub(crate) struct GhCliRunner {
    binary: PathBuf,
}

impl GhCliRunner {
    pub(crate) fn resolve() -> Result<Self, GitHubIssueError> {
        let binary = match resolve_binary(&["gh"], &candidate_search_dirs()) {
            ResolveResult::Found(path) => path,
            ResolveResult::NotExecutable(_) | ResolveResult::Missing => {
                return Err(GitHubIssueError::Unavailable);
            }
        };
        if is_windows_batch(&binary)
            || (cfg!(windows)
                && !binary
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case("exe")))
        {
            return Err(GitHubIssueError::Unavailable);
        }
        Ok(Self { binary })
    }
}

impl GitHubIssueRunner for GhCliRunner {
    fn run(&self, args: &[String]) -> Result<BoundedCaptureOutput, ProcessError> {
        capture_bounded(
            BoundedCaptureSpec {
                binary: self.binary.clone(),
                args: args.to_vec(),
                cwd: std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir()),
                stdout_limit: STDOUT_LIMIT,
                stderr_limit: STDERR_LIMIT,
                env: vec![
                    ("GH_PROMPT_DISABLED".into(), "1".into()),
                    ("GH_PAGER".into(), "cat".into()),
                    ("PAGER".into(), "cat".into()),
                    ("NO_COLOR".into(), "1".into()),
                    ("CLICOLOR".into(), "0".into()),
                    ("TERM".into(), "dumb".into()),
                    ("GIT_TERMINAL_PROMPT".into(), "0".into()),
                ],
            },
            GH_TIMEOUT,
        )
    }
}

pub(crate) fn read_github_issue(reference: &str) -> Result<GitHubIssueSnapshot, GitHubIssueError> {
    let runner = GhCliRunner::resolve()?;
    read_github_issue_with_runner(reference, &runner)
}

pub(crate) fn read_github_issue_with_runner(
    reference: &str,
    runner: &dyn GitHubIssueRunner,
) -> Result<GitHubIssueSnapshot, GitHubIssueError> {
    let parsed = parse_issue_reference(reference)?;
    let args = gh_issue_get_args(&parsed);
    let captured = runner.run(&args).map_err(map_process_error)?;
    if captured.exit_code != 0 {
        return Err(classify_failure(&captured.stderr));
    }
    parse_issue_response(&parsed, &captured.stdout)
}

pub(crate) fn parse_issue_reference(value: &str) -> Result<GitHubIssueReference, GitHubIssueError> {
    if value.is_empty() || value.len() > 256 || value.chars().any(char::is_whitespace) {
        return Err(GitHubIssueError::InvalidReference);
    }
    let (repository, number_text) = value
        .rsplit_once('#')
        .ok_or(GitHubIssueError::InvalidReference)?;
    if number_text.contains('#') {
        return Err(GitHubIssueError::InvalidReference);
    }
    let mut segments = repository.split('/');
    let owner = segments.next().ok_or(GitHubIssueError::InvalidReference)?;
    let repository = segments.next().ok_or(GitHubIssueError::InvalidReference)?;
    if segments.next().is_some() {
        return Err(GitHubIssueError::InvalidReference);
    }
    if !valid_owner(owner) || !valid_repository(repository) {
        return Err(GitHubIssueError::InvalidReference);
    }
    if number_text.is_empty()
        || number_text.len() > 10
        || number_text.starts_with('0')
        || !number_text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(GitHubIssueError::InvalidReference);
    }
    let number = number_text
        .parse::<u64>()
        .map_err(|_| GitHubIssueError::InvalidReference)?;
    if !(1..=2_147_483_647).contains(&number) {
        return Err(GitHubIssueError::InvalidReference);
    }
    Ok(GitHubIssueReference {
        owner: owner.to_owned(),
        repository: repository.to_owned(),
        number,
    })
}

fn valid_owner(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 39
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

fn valid_repository(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub(crate) fn gh_issue_get_args(reference: &GitHubIssueReference) -> Vec<String> {
    vec![
        "api".into(),
        "--method".into(),
        "GET".into(),
        "--hostname".into(),
        GITHUB_HOST.into(),
        reference.api_path(),
    ]
}

fn map_process_error(error: ProcessError) -> GitHubIssueError {
    match error {
        ProcessError::Timeout => GitHubIssueError::Timeout,
        ProcessError::OutputLimit => GitHubIssueError::OutputLimit,
        ProcessError::Start => GitHubIssueError::Unavailable,
        _ => GitHubIssueError::ReadFailed,
    }
}

fn classify_failure(stderr: &[u8]) -> GitHubIssueError {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if text.contains("rate limit")
        || text.contains("secondary rate")
        || text.contains("http 429")
        || text.contains("status: 429")
    {
        return GitHubIssueError::RateLimited;
    }
    if text.contains("not logged")
        || text.contains("authentication")
        || text.contains("bad credentials")
        || text.contains("gh auth login")
        || text.contains("http 401")
        || text.contains("status: 401")
    {
        return GitHubIssueError::Authentication;
    }
    if text.contains("http 403")
        || text.contains("status: 403")
        || text.contains("forbidden")
        || text.contains("resource not accessible")
    {
        return GitHubIssueError::Authentication;
    }
    if text.contains("http 404") || text.contains("status: 404") || text.contains("not found") {
        return GitHubIssueError::NotFound;
    }
    if text.contains("could not resolve")
        || text.contains("connection")
        || text.contains("network")
        || text.contains("tls")
        || text.contains("dial tcp")
        || text.contains("timed out")
    {
        return GitHubIssueError::Network;
    }
    GitHubIssueError::ReadFailed
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CanonicalIssueSnapshot<'a> {
    host: &'static str,
    repository: &'a str,
    issue_number: u64,
    issue_id: u64,
    node_id: &'a str,
    state: &'a str,
    title: &'a str,
    body: Option<&'a str>,
    labels: &'a [String],
    assignees: &'a [String],
    html_url: &'a str,
    created_at: &'a str,
    updated_at: &'a str,
}

fn parse_issue_response(
    reference: &GitHubIssueReference,
    stdout: &[u8],
) -> Result<GitHubIssueSnapshot, GitHubIssueError> {
    let value: serde_json::Value =
        serde_json::from_slice(stdout).map_err(|_| GitHubIssueError::InvalidResponse)?;
    let object = value.as_object().ok_or(GitHubIssueError::InvalidResponse)?;
    if object.contains_key("pull_request") {
        return Err(GitHubIssueError::PullRequest);
    }
    let issue_id = required_u64(object, "id")?;
    if issue_id == 0 {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let node_id = required_string(object, "node_id", 128)?;
    if !node_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'='))
    {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let number = required_u64(object, "number")?;
    if number != reference.number {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let response_repository_url = required_string(object, "repository_url", 512)?;
    let response_api_url = required_string(object, "url", 512)?;
    let response_html_url = required_string(object, "html_url", 512)?;
    let (canonical_owner, canonical_repository) =
        parse_canonical_repository_url(&response_repository_url)
            .ok_or(GitHubIssueError::InvalidResponse)?;
    if !canonical_owner.eq_ignore_ascii_case(&reference.owner)
        || !canonical_repository.eq_ignore_ascii_case(&reference.repository)
    {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let canonical_reference = GitHubIssueReference {
        owner: canonical_owner.to_owned(),
        repository: canonical_repository.to_owned(),
        number,
    };
    if response_repository_url != canonical_reference.repository_url()
        || response_api_url != canonical_reference.api_url()
        || response_html_url != canonical_reference.canonical_html_url()
    {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let state = required_string(object, "state", 16)?;
    if !matches!(state.as_str(), "open" | "closed") {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let raw_title = required_string(object, "title", MAX_RAW_TITLE_BYTES)?;
    if raw_title.trim().is_empty() {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let raw_body = match object.get("body") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(body)) if body.len() <= MAX_RAW_BODY_BYTES => {
            Some(body.as_str())
        }
        _ => return Err(GitHubIssueError::InvalidResponse),
    };
    let raw_labels = string_list_from_objects(object, "labels", "name", MAX_LABELS)?;
    let raw_assignees = string_list_from_objects(object, "assignees", "login", MAX_ASSIGNEES)?;
    let created_at = required_string(object, "created_at", MAX_LIFECYCLE_FIELD_BYTES)?;
    let updated_at = required_string(object, "updated_at", MAX_LIFECYCLE_FIELD_BYTES)?;
    if chrono::DateTime::parse_from_rfc3339(&created_at).is_err()
        || chrono::DateTime::parse_from_rfc3339(&updated_at).is_err()
    {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let repository = canonical_reference.repository_full_name();
    let html_url = canonical_reference.canonical_html_url();
    let canonical = CanonicalIssueSnapshot {
        host: GITHUB_HOST,
        repository: &repository,
        issue_number: number,
        issue_id,
        node_id: &node_id,
        state: &state,
        title: &raw_title,
        body: raw_body,
        labels: &raw_labels,
        assignees: &raw_assignees,
        html_url: &html_url,
        created_at: &created_at,
        updated_at: &updated_at,
    };
    let canonical_bytes =
        serde_json::to_vec(&canonical).map_err(|_| GitHubIssueError::InvalidResponse)?;
    let content_sha256 = format!("{:x}", Sha256::digest(&canonical_bytes));
    let title = sanitize_inline_text(&raw_title, MAX_STORED_TITLE_BYTES);
    if title.trim().is_empty() {
        return Err(GitHubIssueError::InvalidResponse);
    }
    let body = raw_body.map(|value| sanitize_multiline_text(value, MAX_STORED_BODY_BYTES));
    let labels = sanitize_string_list(&raw_labels, MAX_LABELS, 128)?;
    let assignees = sanitize_string_list(&raw_assignees, MAX_ASSIGNEES, 128)?;
    let issue = GitHubIssueSource {
        source_system: "github".into(),
        host: GITHUB_HOST.into(),
        repository,
        issue_number: number,
        issue_id,
        node_id: node_id.clone(),
        state,
        title,
        body,
        labels,
        assignees,
        html_url,
        created_at,
        updated_at,
        content_sha256,
    };
    let task_id = github_issue_plan_task_id(&node_id);
    Ok(GitHubIssueSnapshot {
        reference: canonical_reference,
        task_id,
        issue,
    })
}

fn required_u64(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<u64, GitHubIssueError> {
    object
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .ok_or(GitHubIssueError::InvalidResponse)
}

fn required_string(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    limit: usize,
) -> Result<String, GitHubIssueError> {
    let value = object
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or(GitHubIssueError::InvalidResponse)?;
    if value.is_empty() || value.len() > limit {
        return Err(GitHubIssueError::InvalidResponse);
    }
    Ok(value.to_owned())
}

fn parse_canonical_repository_url(value: &str) -> Option<(&str, &str)> {
    let repository = value.strip_prefix("https://api.github.com/repos/")?;
    let (owner, repository) = repository.split_once('/')?;
    if repository.contains('/') || !valid_owner(owner) || !valid_repository(repository) {
        return None;
    }
    Some((owner, repository))
}

fn string_list_from_objects(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    field: &str,
    limit: usize,
) -> Result<Vec<String>, GitHubIssueError> {
    let items = object
        .get(key)
        .and_then(serde_json::Value::as_array)
        .ok_or(GitHubIssueError::InvalidResponse)?;
    if items.len() > limit {
        return Err(GitHubIssueError::InvalidResponse);
    }
    items
        .iter()
        .map(|item| {
            let value = item
                .as_object()
                .and_then(|object| object.get(field))
                .and_then(serde_json::Value::as_str)
                .ok_or(GitHubIssueError::InvalidResponse)?;
            if value.is_empty() || value.len() > 512 {
                return Err(GitHubIssueError::InvalidResponse);
            }
            Ok(value.to_owned())
        })
        .collect()
}

fn sanitize_string_list(
    values: &[String],
    limit: usize,
    item_limit: usize,
) -> Result<Vec<String>, GitHubIssueError> {
    if values.len() > limit {
        return Err(GitHubIssueError::InvalidResponse);
    }
    values
        .iter()
        .map(|value| {
            let sanitized = sanitize_inline_text(value, item_limit);
            if sanitized.trim().is_empty() {
                Err(GitHubIssueError::InvalidResponse)
            } else {
                Ok(sanitized)
            }
        })
        .collect()
}

fn sanitize_inline_text(value: &str, limit: usize) -> String {
    let normalized = normalize_untrusted_text(value, false);
    let redacted = redact_layout_preserving(&normalized);
    let linked = neutralize_dangerous_links(&redacted);
    truncate_utf8(&linked.replace('\n', " "), limit).replace('\n', " ")
}

fn sanitize_multiline_text(value: &str, limit: usize) -> String {
    let normalized = normalize_untrusted_text(value, true);
    let redacted = redact_layout_preserving(&normalized);
    truncate_utf8(&neutralize_dangerous_links(&redacted), limit)
}

fn normalize_untrusted_text(value: &str, multiline: bool) -> String {
    let mut output = String::with_capacity(value.len());
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                output.push(if multiline { '\n' } else { ' ' });
            }
            '\n' if multiline => output.push('\n'),
            '\t' if multiline => output.push('\t'),
            character
                if matches!(
                    character,
                    '\u{061C}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{FEFF}'
                ) =>
            {
                output.push_str("[隐藏字符]");
            }
            character if character.is_control() => output.push_str("[控制字符]"),
            character => output.push(character),
        }
    }
    output
}

fn redact_layout_preserving(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut in_private_key = false;
    for (index, line) in value.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let lower = line.to_ascii_lowercase();
        if in_private_key {
            output.push_str("[REDACTED]");
            if lower.contains("-----end") {
                in_private_key = false;
            }
            continue;
        }
        if lower.contains("-----begin") {
            in_private_key = !lower.contains("-----end");
            output.push_str("[REDACTED]");
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let mut remaining = line;
        let mut first = true;
        while !remaining.is_empty() {
            let end = floor_char_boundary(remaining, 1_800);
            if !first {
                output.push(' ');
            }
            output.push_str(&agentterm_core::automation::redact_sensitive_text(
                &remaining[..end],
            ));
            first = false;
            remaining = &remaining[end..];
        }
    }
    output
}

fn neutralize_dangerous_links(value: &str) -> String {
    let mut output = value.to_owned();
    loop {
        let lowercase = output.to_ascii_lowercase();
        let found = ["javascript:", "vbscript:", "data:text/html", "file:"]
            .into_iter()
            .filter_map(|needle| lowercase.find(needle))
            .min();
        let Some(index) = found else {
            return output;
        };
        let length = ["javascript:", "vbscript:", "data:text/html", "file:"]
            .into_iter()
            .filter(|needle| lowercase[index..].starts_with(needle))
            .map(str::len)
            .max()
            .unwrap_or(0);
        if length == 0 {
            return output;
        }
        output.replace_range(index..index + length, "[危险链接已移除]");
    }
}

fn truncate_utf8(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let suffix = "\n[内容已截断]";
    if limit <= suffix.len() {
        return value[..floor_char_boundary(value, limit)].to_owned();
    }
    let end = floor_char_boundary(value, limit - suffix.len());
    let mut output = value[..end].to_owned();
    output.push_str(suffix);
    output
}

fn floor_char_boundary(value: &str, limit: usize) -> usize {
    let mut end = limit.min(value.len());
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    end
}

pub(crate) fn github_issue_plan_task_id(node_id: &str) -> String {
    let digest = Sha256::digest(format!("github-issue-plan\0{GITHUB_HOST}\0{node_id}").as_bytes());
    format!("github-issue-plan:{digest:x}")
}

pub(crate) fn valid_sanitized_inline_text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= limit
        && !value
            .chars()
            .any(|character| character.is_control() || hidden_or_bidi(character))
}

pub(crate) fn valid_sanitized_multiline_text(value: &str, limit: usize) -> bool {
    value.len() <= limit
        && !value.chars().any(|character| {
            (character.is_control() && !matches!(character, '\n' | '\t'))
                || hidden_or_bidi(character)
        })
}

pub(crate) fn validate_issue_source(source: &GitHubIssueSource) -> Result<(), String> {
    if source.source_system != "github" || source.host != GITHUB_HOST {
        return Err("来源任务身份无效或超出范围".into());
    }
    if !(1..=2_147_483_647).contains(&source.issue_number) || source.issue_id == 0 {
        return Err("来源任务身份无效或超出范围".into());
    }
    let reference_text = format!("{}#{}", source.repository, source.issue_number);
    let reference = parse_issue_reference(&reference_text)
        .map_err(|_| "来源任务身份无效或超出范围".to_string())?;
    if reference.canonical() != reference_text {
        return Err("来源任务身份无效或超出范围".into());
    }
    if source.node_id.is_empty()
        || source.node_id.len() > 128
        || !source
            .node_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'='))
        || !matches!(source.state.as_str(), "open" | "closed")
        || !valid_sanitized_inline_text(&source.title, MAX_STORED_TITLE_BYTES)
        || source
            .body
            .as_ref()
            .is_some_and(|body| !valid_sanitized_multiline_text(body, MAX_STORED_BODY_BYTES + 32))
        || source.labels.len() > MAX_LABELS
        || source.assignees.len() > MAX_ASSIGNEES
        || source
            .labels
            .iter()
            .chain(source.assignees.iter())
            .any(|item| !valid_sanitized_inline_text(item, 128))
        || source.html_url != reference.canonical_html_url()
        || !crate::external_links::is_safe_external_url(&source.html_url)
        || source.created_at.len() > MAX_LIFECYCLE_FIELD_BYTES
        || source.updated_at.len() > MAX_LIFECYCLE_FIELD_BYTES
        || chrono::DateTime::parse_from_rfc3339(&source.created_at).is_err()
        || chrono::DateTime::parse_from_rfc3339(&source.updated_at).is_err()
        || source.content_sha256.len() != 64
        || !source
            .content_sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("来源任务身份无效或超出范围".into());
    }
    if serde_json::to_vec(source)
        .map_err(|_| "来源任务身份无效或超出范围".to_string())?
        .len()
        > 128 * 1024
    {
        return Err("来源任务资料序列化后超出 128 KiB 上限".into());
    }
    Ok(())
}

fn hidden_or_bidi(character: char) -> bool {
    matches!(
        character,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::task_process::capture_bounded;
    use std::io::Write;

    const EXPECTED_ARGS: [&str; 6] = [
        "api",
        "--method",
        "GET",
        "--hostname",
        "github.com",
        "/repos/octocat/hello-world/issues/42",
    ];
    const CASE_EXPECTED_ARGS: [&str; 6] = [
        "api",
        "--method",
        "GET",
        "--hostname",
        "github.com",
        "/repos/sophiadata/agentterm/issues/42",
    ];
    const REQUEST_ENV: &str = "AGENTTERM_GH_TEST_REQUEST";
    const MODE_ENV: &str = "AGENTTERM_GH_TEST_MODE";
    const STDOUT_MARKER: &[u8] = b"<<<AGENTTERM_GH_STDOUT>>>";

    pub(crate) struct SameBinaryRunner {
        pub(crate) mode: &'static str,
    }

    impl SameBinaryRunner {
        pub(crate) fn new(mode: &'static str) -> Self {
            Self { mode }
        }
    }

    impl GitHubIssueRunner for SameBinaryRunner {
        fn run(&self, args: &[String]) -> Result<BoundedCaptureOutput, ProcessError> {
            let request = serde_json::to_string(args).unwrap();
            let helper_name = format!(
                "{}::gh_fixture",
                module_path!()
                    .split("::")
                    .skip(1)
                    .collect::<Vec<_>>()
                    .join("::")
            );
            let captured = capture_bounded(
                BoundedCaptureSpec {
                    binary: std::env::current_exe().unwrap(),
                    args: vec![
                        "--ignored".into(),
                        "--exact".into(),
                        helper_name,
                        "--nocapture".into(),
                    ],
                    cwd: std::env::temp_dir(),
                    stdout_limit: STDOUT_LIMIT,
                    stderr_limit: STDERR_LIMIT,
                    env: vec![
                        (REQUEST_ENV.into(), request),
                        (MODE_ENV.into(), self.mode.into()),
                    ],
                },
                if self.mode == "hang" {
                    Duration::from_millis(250)
                } else {
                    Duration::from_secs(15)
                },
            )?;
            if captured.exit_code == 0
                && let Some(index) = captured
                    .stdout
                    .windows(STDOUT_MARKER.len())
                    .position(|window| window == STDOUT_MARKER)
            {
                let stdout = captured.stdout[index + STDOUT_MARKER.len()..].to_vec();
                return Ok(BoundedCaptureOutput {
                    exit_code: captured.exit_code,
                    stdout,
                    stderr: captured.stderr,
                });
            }
            Ok(captured)
        }
    }

    fn fixture_json() -> String {
        r#"{
            "id": 1234567890,
            "node_id": "I_kwDOExample_42",
            "number": 42,
            "repository_url": "https://api.github.com/repos/octocat/hello-world",
            "url": "https://api.github.com/repos/octocat/hello-world/issues/42",
            "html_url": "https://github.com/octocat/hello-world/issues/42",
            "state": "open",
            "title": "排查\u202e异常 sk-live-secret-value",
            "body": "正文\u0007 [危险](javascript:alert(1))\nAuthorization: Bearer opaque-value",
            "labels": [{"name": "bug"}],
            "assignees": [{"login": "octocat"}],
            "created_at": "2027-01-01T00:00:00Z",
            "updated_at": "2027-01-02T00:00:00Z"
        }"#
        .to_owned()
    }

    fn emit_stdout_fixture(body: &[u8]) -> ! {
        let stdout = std::io::stdout();
        let mut stdout = stdout.lock();
        let _ = stdout.write_all(STDOUT_MARKER);
        let _ = stdout.write_all(body);
        let _ = stdout.flush();
        std::process::exit(0);
    }

    #[test]
    fn parses_only_canonical_references() {
        let parsed = parse_issue_reference("octocat/hello-world#42").unwrap();
        assert_eq!(parsed.canonical(), "octocat/hello-world#42");
        for invalid in [
            "",
            "octocat/hello-world",
            "octocat/hello-world#0",
            "octocat/hello-world#042",
            "octocat/hello-world#4294967296",
            "https://github.com/octocat/hello-world/issues/42",
            "github.com/octocat/hello-world/issues/42",
            "octocat/hello-world/issues/42?x=1",
            "octocat/../repo#42",
            "octocat/repo/extra#42",
            "octocat/repo#42#1",
            "user@octocat/repo#42",
            "octocat/repo%2Fother#42",
            "octocat/repo#42?redirect=x",
            "octocat/repo#42#fragment",
            " octocat/repo#42",
        ] {
            assert_eq!(
                parse_issue_reference(invalid),
                Err(GitHubIssueError::InvalidReference),
                "{invalid}"
            );
        }
    }

    #[test]
    fn sanitizes_untrusted_content_and_computes_a_canonical_digest() {
        let snapshot = parse_issue_response(
            &parse_issue_reference("octocat/hello-world#42").unwrap(),
            fixture_json().as_bytes(),
        )
        .unwrap();
        assert_eq!(snapshot.issue.node_id, "I_kwDOExample_42");
        assert_eq!(
            snapshot.task_id,
            github_issue_plan_task_id("I_kwDOExample_42")
        );
        assert!(snapshot.issue.title.contains("[隐藏字符]"));
        assert!(snapshot.issue.title.contains("[REDACTED]"));
        assert!(!snapshot.issue.title.contains("sk-live-secret-value"));
        assert!(
            snapshot
                .issue
                .body
                .as_deref()
                .unwrap()
                .contains("[控制字符]")
        );
        assert!(
            snapshot
                .issue
                .body
                .as_deref()
                .unwrap()
                .contains("[危险链接已移除]")
        );
        assert!(
            snapshot
                .issue
                .body
                .as_deref()
                .unwrap()
                .contains("[REDACTED]")
        );
        assert!(
            !snapshot
                .issue
                .body
                .as_deref()
                .unwrap()
                .contains("opaque-value")
        );
        assert_eq!(snapshot.issue.content_sha256.len(), 64);
    }

    #[test]
    fn rejects_pull_requests_identity_mismatches_and_missing_fields() {
        let reference = parse_issue_reference("octocat/hello-world#42").unwrap();
        let valid = fixture_json();

        let mut pull_request: serde_json::Value = serde_json::from_str(&valid).unwrap();
        pull_request["pull_request"] = serde_json::json!({});
        assert_eq!(
            parse_issue_response(&reference, &serde_json::to_vec(&pull_request).unwrap()),
            Err(GitHubIssueError::PullRequest)
        );

        for field in ["id", "node_id", "number", "repository_url", "html_url"] {
            let mut value: serde_json::Value = serde_json::from_str(&valid).unwrap();
            value.as_object_mut().unwrap().remove(field);
            assert_eq!(
                parse_issue_response(&reference, &serde_json::to_vec(&value).unwrap()),
                Err(GitHubIssueError::InvalidResponse),
                "missing {field}"
            );
        }

        for (field, replacement) in [
            ("id", serde_json::json!(0)),
            ("node_id", serde_json::json!("")),
            ("number", serde_json::json!(43)),
            (
                "repository_url",
                serde_json::json!("https://api.github.com/repos/other/repo"),
            ),
            (
                "html_url",
                serde_json::json!("https://github.com/octocat/hello-world/issues/42?x=1"),
            ),
        ] {
            let mut value: serde_json::Value = serde_json::from_str(&valid).unwrap();
            value[field] = replacement;
            assert_eq!(
                parse_issue_response(&reference, &serde_json::to_vec(&value).unwrap()),
                Err(GitHubIssueError::InvalidResponse),
                "{field}"
            );
        }

        for repository_url in [
            "https://api.github.com/repos/octocat/hello-world/",
            "https://api.github.com/repos/octocat/hello-world/extra",
            "https://api.github.com/repos/octocat/hello%2Dworld",
            "https://github.com/octocat/hello-world",
            "https://api.github.com/repos/octocat/hello-world?x=1",
        ] {
            let mut value: serde_json::Value = serde_json::from_str(&valid).unwrap();
            value["repository_url"] = serde_json::json!(repository_url);
            assert_eq!(
                parse_issue_response(&reference, &serde_json::to_vec(&value).unwrap()),
                Err(GitHubIssueError::InvalidResponse),
                "{repository_url}"
            );
        }
    }

    #[test]
    fn title_changes_the_digest_while_immutable_node_id_keeps_the_task_identity() {
        let first_ref = parse_issue_reference("octocat/hello-world#42").unwrap();
        let first = parse_issue_response(&first_ref, fixture_json().as_bytes()).unwrap();
        let second = parse_issue_response(
            &first_ref,
            fixture_json().replace("排查", "已重命名").as_bytes(),
        )
        .unwrap();
        assert_eq!(first.task_id, second.task_id);
        assert_ne!(first.issue.content_sha256, second.issue.content_sha256);
        let renamed_ref = parse_issue_reference("octocat/renamed-repository#42").unwrap();
        let renamed = parse_issue_response(
            &renamed_ref,
            fixture_json()
                .replace("hello-world", "renamed-repository")
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(first.task_id, renamed.task_id);
        assert_ne!(first.issue.content_sha256, renamed.issue.content_sha256);
    }

    #[test]
    fn same_binary_process_fixture_reads_a_real_bound_process_output() {
        let snapshot = read_github_issue_with_runner(
            "octocat/hello-world#42",
            &SameBinaryRunner { mode: "valid" },
        )
        .unwrap();
        assert_eq!(snapshot.issue.issue_number, 42);
        assert_eq!(snapshot.issue.labels, vec!["bug"]);
    }

    #[test]
    fn lowercase_request_accepts_canonical_response_repository_case() {
        let snapshot = read_github_issue_with_runner(
            "sophiadata/agentterm#42",
            &SameBinaryRunner::new("case"),
        )
        .unwrap();
        assert_eq!(snapshot.reference.canonical(), "SophiaData/AgentTerm#42");
        assert_eq!(snapshot.issue.repository, "SophiaData/AgentTerm");
        assert_eq!(
            snapshot.issue.html_url,
            "https://github.com/SophiaData/AgentTerm/issues/42"
        );
        assert_eq!(
            snapshot.task_id,
            github_issue_plan_task_id("I_kwDOExample_42")
        );
    }

    #[test]
    fn same_binary_process_fixture_rejects_any_argument_deviation() {
        let runner = SameBinaryRunner { mode: "valid" };
        for (index, replacement) in [
            (2, "POST"),
            (4, "example.com"),
            (5, "https://github.com/octocat/hello-world/issues/42"),
            (5, "/repos/octocat/hello-world/issues/43"),
        ] {
            let mut wrong = EXPECTED_ARGS
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            wrong[index] = replacement.into();
            let captured = runner.run(&wrong).unwrap();
            assert_ne!(captured.exit_code, 0, "{replacement}");
        }
        let mut extra = EXPECTED_ARGS
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        extra.push("--include".into());
        assert_ne!(runner.run(&extra).unwrap().exit_code, 0);
    }

    #[test]
    fn process_fixture_maps_failure_classes_without_returning_raw_stderr() {
        for (mode, expected) in [
            ("auth", GitHubIssueError::Authentication),
            ("ratelimit", GitHubIssueError::RateLimited),
            ("network", GitHubIssueError::Network),
            ("notfound", GitHubIssueError::NotFound),
            ("invalid", GitHubIssueError::InvalidResponse),
            ("pr", GitHubIssueError::PullRequest),
            ("oversize", GitHubIssueError::OutputLimit),
        ] {
            assert_eq!(
                read_github_issue_with_runner(
                    "octocat/hello-world#42",
                    &SameBinaryRunner { mode },
                )
                .unwrap_err(),
                expected,
                "{mode}"
            );
        }
    }

    #[test]
    fn process_fixture_timeout_is_bounded() {
        let started = std::time::Instant::now();
        assert_eq!(
            read_github_issue_with_runner(
                "octocat/hello-world#42",
                &SameBinaryRunner { mode: "hang" },
            )
            .unwrap_err(),
            GitHubIssueError::Timeout
        );
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    #[ignore = "subprocess fixture invoked by GitHub Issue tests"]
    fn gh_fixture() {
        let request = std::env::var(REQUEST_ENV).unwrap_or_default();
        let mode = std::env::var(MODE_ENV).unwrap_or_default();
        let expected_args = if mode == "case" {
            &CASE_EXPECTED_ARGS
        } else {
            &EXPECTED_ARGS
        };
        let expected = serde_json::to_string(
            &expected_args
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        if request != expected {
            let _ = std::io::stdout().write_all(b"unexpected fake gh arguments\n");
            std::process::exit(9);
        }
        match mode.as_str() {
            "valid" => emit_stdout_fixture(fixture_json().as_bytes()),
            "case" => emit_stdout_fixture(
                fixture_json()
                    .replace("octocat/hello-world", "SophiaData/AgentTerm")
                    .as_bytes(),
            ),
            "auth" => {
                let _ = std::io::stderr().write_all(b"authentication failed but secret");
                std::process::exit(1);
            }
            "ratelimit" => {
                let _ = std::io::stderr().write_all(b"API rate limit exceeded");
                std::process::exit(1);
            }
            "network" => {
                let _ = std::io::stderr().write_all(b"dial tcp: network unavailable");
                std::process::exit(1);
            }
            "notfound" => {
                let _ = std::io::stderr().write_all(b"HTTP 404: Not Found");
                std::process::exit(1);
            }
            "invalid" => emit_stdout_fixture(b"{not json"),
            "pr" => {
                let mut value: serde_json::Value = serde_json::from_str(&fixture_json()).unwrap();
                value["pull_request"] = serde_json::json!({});
                emit_stdout_fixture(serde_json::to_string(&value).unwrap().as_bytes());
            }
            "changed" => emit_stdout_fixture(fixture_json().replace("排查", "已变更").as_bytes()),
            "oversize" => emit_stdout_fixture(&vec![b'x'; STDOUT_LIMIT + 1]),
            "hang" => std::thread::sleep(Duration::from_secs(30)),
            _ => std::process::exit(5),
        }
    }
}
