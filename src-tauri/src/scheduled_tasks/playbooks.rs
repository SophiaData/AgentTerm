use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::journal;

use super::*;

pub(crate) const PLAYBOOK_TEMPLATE_LIMIT: usize = TEXT_LIMIT;
pub(crate) const PLAYBOOK_PARAMETER_LIMIT: usize = 8;
pub(crate) const PLAYBOOK_PARAMETER_VALUE_LIMIT: usize = 200;
const PLAYBOOK_NAME_LIMIT: usize = 80;
const PLAYBOOK_DESCRIPTION_LIMIT: usize = 300;
const PLAYBOOK_PARAMETER_LABEL_LIMIT: usize = 80;
const PLAYBOOK_PARAMETER_DESCRIPTION_LIMIT: usize = 200;
const PLAYBOOK_PARAMETER_NAME_LIMIT: usize = 32;
const PLAYBOOK_LIMIT: usize = 50;
pub(crate) const PLAYBOOK_VERSION_LIMIT: usize = 32;
const PLAYBOOK_STORE_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybookParameterKind {
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybookParameter {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub kind: PlaybookParameterKind,
    pub max_length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybookVersion {
    pub version: u64,
    pub revision: u64,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub template: String,
    pub parameters: Vec<PlaybookParameter>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Playbook {
    pub id: String,
    pub revision: u64,
    pub versions: Vec<PlaybookVersion>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybookDraft {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub template: String,
    #[serde(default)]
    pub parameters: Vec<PlaybookParameter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybookTaskBindingDraft {
    pub playbook_id: String,
    pub version: u64,
    pub revision: u64,
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduledTaskPlaybook {
    pub playbook_id: String,
    pub version: u64,
    pub revision: u64,
    pub parameters: BTreeMap<String, String>,
    pub parameters_sha256: String,
    pub template_sha256: String,
    pub prompt_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduledRunPlaybook {
    pub playbook_id: String,
    pub version: u64,
    pub revision: u64,
    pub parameters: BTreeMap<String, String>,
    pub parameters_sha256: String,
    pub template_sha256: String,
    pub prompt: String,
    pub prompt_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybookExpansion {
    pub playbook_id: String,
    pub version: u64,
    pub revision: u64,
    pub parameters: BTreeMap<String, String>,
    pub parameters_sha256: String,
    pub template_sha256: String,
    pub prompt: String,
    pub prompt_sha256: String,
}

#[derive(Debug)]
pub(crate) struct NormalizedPlaybookDraft {
    pub name: String,
    pub description: String,
    pub template: String,
    pub parameters: Vec<PlaybookParameter>,
}

#[derive(Debug)]
enum TemplatePart {
    Literal(String),
    Parameter(usize),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaybookStoreRecord {
    schema: u32,
    revision: u64,
    playbooks: Vec<Playbook>,
    sha256: String,
}

pub(crate) fn normalize_playbook_draft(
    draft: &PlaybookDraft,
) -> Result<NormalizedPlaybookDraft, String> {
    let name = clean_visible_text(&draft.name, "Playbook 名称", PLAYBOOK_NAME_LIMIT)?;
    ensure_no_embedded_credentials(&name, "Playbook 名称")?;
    let description = clean_optional_text(
        &draft.description,
        "Playbook 说明",
        PLAYBOOK_DESCRIPTION_LIMIT,
    )?;
    ensure_no_embedded_credentials(&description, "Playbook 说明")?;
    let template = clean_visible_text(&draft.template, "Playbook 模板", PLAYBOOK_TEMPLATE_LIMIT)?;
    ensure_no_embedded_credentials(&template, "Playbook 模板")?;
    if draft.parameters.len() > PLAYBOOK_PARAMETER_LIMIT {
        return Err(format!(
            "Playbook 最多声明 {PLAYBOOK_PARAMETER_LIMIT} 个文本参数"
        ));
    }
    let mut parameters = Vec::with_capacity(draft.parameters.len());
    let mut seen = HashSet::new();
    for parameter in &draft.parameters {
        let normalized = normalize_parameter(parameter)?;
        if !seen.insert(normalized.name.clone()) {
            return Err(format!("Playbook 参数名重复：{}", normalized.name));
        }
        parameters.push(normalized);
    }
    parse_template(&template, &parameters)?;
    Ok(NormalizedPlaybookDraft {
        name,
        description,
        template,
        parameters,
    })
}

pub(crate) fn validate_playbooks(playbooks: &[Playbook]) -> Result<(), String> {
    if playbooks.len() > PLAYBOOK_LIMIT {
        return Err("Playbook 数量超过上限".into());
    }
    let mut ids = HashSet::new();
    for playbook in playbooks {
        if !valid_playbook_id(&playbook.id)
            || !ids.insert(playbook.id.clone())
            || playbook.revision == 0
            || playbook.versions.is_empty()
            || playbook.versions.len() > PLAYBOOK_VERSION_LIMIT
        {
            return Err("Playbook 记录无效".into());
        }
        let mut previous_revision = 0;
        for (index, version) in playbook.versions.iter().enumerate() {
            if version.version != index as u64 + 1
                || version.revision <= previous_revision
                || version.revision > playbook.revision
            {
                return Err("Playbook 版本记录无效".into());
            }
            validate_playbook_version(version)?;
            previous_revision = version.revision;
        }
        if previous_revision != playbook.revision {
            return Err("Playbook revision 与最新版本不一致".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_playbook_version(version: &PlaybookVersion) -> Result<(), String> {
    if version.version == 0 || version.revision == 0 {
        return Err("Playbook 版本号或 revision 无效".into());
    }
    let normalized = NormalizedPlaybookDraft {
        name: version.name.clone(),
        description: version.description.clone(),
        template: version.template.clone(),
        parameters: version.parameters.clone(),
    };
    let draft = PlaybookDraft {
        name: normalized.name,
        description: normalized.description,
        template: normalized.template,
        parameters: normalized.parameters,
    };
    let clean = normalize_playbook_draft(&draft)?;
    if clean.name != version.name
        || clean.description != version.description
        || clean.template != version.template
        || clean.parameters != version.parameters
    {
        return Err("Playbook 版本内容不是规范格式".into());
    }
    Ok(())
}

pub(crate) fn find_playbook_version<'a>(
    playbooks: &'a [Playbook],
    playbook_id: &str,
    version: u64,
    revision: u64,
) -> Result<(&'a Playbook, &'a PlaybookVersion), String> {
    if !valid_playbook_id(playbook_id) || version == 0 || revision == 0 {
        return Err("Playbook ID、版本或 revision 无效".into());
    }
    let playbook = playbooks
        .iter()
        .find(|playbook| playbook.id == playbook_id)
        .ok_or_else(|| "Playbook 不存在".to_string())?;
    let stored = playbook
        .versions
        .iter()
        .find(|stored| stored.version == version)
        .ok_or_else(|| "Playbook 精确版本不存在".to_string())?;
    if stored.revision != revision {
        return Err("Playbook revision 已过期或与所选版本不匹配".into());
    }
    Ok((playbook, stored))
}

pub(crate) fn render_playbook(
    playbook: &Playbook,
    version: &PlaybookVersion,
    parameters: &BTreeMap<String, String>,
) -> Result<PlaybookExpansion, String> {
    validate_playbook_version(version)?;
    let normalized = normalize_parameter_values(version, parameters)?;
    let parts = parse_template(&version.template, &version.parameters)?;
    let mut prompt = String::new();
    for part in parts {
        match part {
            TemplatePart::Literal(text) => prompt.push_str(&text),
            TemplatePart::Parameter(index) => {
                prompt.push_str(&normalized[&version.parameters[index].name]);
            }
        }
    }
    if prompt.chars().count() > TEXT_LIMIT {
        return Err(format!("Playbook 展开后的指令超过 {TEXT_LIMIT} 个字符"));
    }
    if prompt.starts_with('-') {
        return Err("Playbook 展开后的指令不能以命令选项符号 - 开头".into());
    }
    let parameters_sha256 = parameters_digest(&normalized)?;
    let prompt_sha256 = sha256_hex(prompt.as_bytes());
    Ok(PlaybookExpansion {
        playbook_id: playbook.id.clone(),
        version: version.version,
        revision: version.revision,
        parameters: normalized,
        parameters_sha256,
        template_sha256: sha256_hex(version.template.as_bytes()),
        prompt,
        prompt_sha256,
    })
}

pub(crate) fn validate_task_playbook(
    binding: &ScheduledTaskPlaybook,
    prompt: &str,
) -> Result<(), String> {
    if !valid_playbook_id(&binding.playbook_id)
        || binding.version == 0
        || binding.revision == 0
        || !valid_sha256(&binding.parameters_sha256)
        || !valid_sha256(&binding.template_sha256)
        || !valid_sha256(&binding.prompt_sha256)
    {
        return Err("定时任务的 Playbook 绑定无效".into());
    }
    let normalized = validate_stored_parameters(&binding.parameters)?;
    if parameters_digest(&normalized)? != binding.parameters_sha256
        || sha256_hex(prompt.as_bytes()) != binding.prompt_sha256
        || prompt.chars().count() > TEXT_LIMIT
        || prompt.starts_with('-')
    {
        return Err("定时任务的 Playbook 绑定摘要或内容不一致".into());
    }
    Ok(())
}

pub(crate) fn validate_run_playbook(binding: &ScheduledRunPlaybook) -> Result<(), String> {
    if !valid_playbook_id(&binding.playbook_id)
        || binding.version == 0
        || binding.revision == 0
        || !valid_sha256(&binding.parameters_sha256)
        || !valid_sha256(&binding.template_sha256)
        || !valid_sha256(&binding.prompt_sha256)
    {
        return Err("运行记录的 Playbook 来源无效".into());
    }
    let normalized = validate_stored_parameters(&binding.parameters)?;
    if parameters_digest(&normalized)? != binding.parameters_sha256
        || sha256_hex(binding.prompt.as_bytes()) != binding.prompt_sha256
        || binding.prompt.chars().count() > TEXT_LIMIT
        || binding.prompt.starts_with('-')
    {
        return Err("运行记录的 Playbook 摘要或内容不一致".into());
    }
    Ok(())
}

pub(crate) fn task_binding_from_expansion(expansion: &PlaybookExpansion) -> ScheduledTaskPlaybook {
    ScheduledTaskPlaybook {
        playbook_id: expansion.playbook_id.clone(),
        version: expansion.version,
        revision: expansion.revision,
        parameters: expansion.parameters.clone(),
        parameters_sha256: expansion.parameters_sha256.clone(),
        template_sha256: expansion.template_sha256.clone(),
        prompt_sha256: expansion.prompt_sha256.clone(),
    }
}

pub(crate) fn run_playbook_source(task: &ScheduledTask) -> Option<ScheduledRunPlaybook> {
    task.playbook.as_ref().map(|binding| ScheduledRunPlaybook {
        playbook_id: binding.playbook_id.clone(),
        version: binding.version,
        revision: binding.revision,
        parameters: binding.parameters.clone(),
        parameters_sha256: binding.parameters_sha256.clone(),
        template_sha256: binding.template_sha256.clone(),
        prompt: task.prompt.clone(),
        prompt_sha256: binding.prompt_sha256.clone(),
    })
}

pub(crate) fn new_playbook_id(playbooks: &[Playbook]) -> Result<String, String> {
    for _ in 0..8 {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| format!("无法生成 Playbook 标识：{error}"))?;
        let id = format!("pb-{}", hex(&bytes));
        if playbooks.iter().all(|playbook| playbook.id != id) {
            return Ok(id);
        }
    }
    Err("无法生成唯一 Playbook 标识".into())
}

pub(crate) fn read_playbook_store(path: &Path) -> Result<Vec<Playbook>, String> {
    Ok(read_playbook_locked(path)?.1)
}

pub(crate) fn write_playbook_store(path: &Path, playbooks: &[Playbook]) -> Result<(), String> {
    validate_playbooks(playbooks)?;
    let _lock = lock_playbook_store(path)?;
    let existing_len = if journal::regular_or_missing(path).map_err(storage_error)? {
        path.metadata().map_err(storage_error)?.len()
    } else {
        0
    };
    let (revision, _) = read_playbook_existing_unlocked(path)?;
    let next_revision = revision
        .checked_add(1)
        .ok_or_else(|| "Playbook 版本号已耗尽".to_string())?;
    let record = PlaybookStoreRecord {
        schema: 1,
        revision: next_revision,
        sha256: playbook_hash(next_revision, playbooks)?,
        playbooks: playbooks.to_vec(),
    };
    let mut line = serde_json::to_vec(&record).map_err(|_| "Playbook 无法保存".to_string())?;
    line.push(b'\n');
    if line.len() as u64 > PLAYBOOK_STORE_BYTES {
        return Err("Playbook 有效内容超过 512 KiB，请减少参数或版本".into());
    }
    if existing_len.saturating_add(line.len() as u64) > PLAYBOOK_STORE_BYTES {
        journal::replace_and_archive(path, &line).map_err(storage_error)?;
        Ok(())
    } else {
        journal::append(path, &line, existing_len == 0).map_err(storage_error)
    }
}

fn read_playbook_locked(path: &Path) -> Result<(u64, Vec<Playbook>), String> {
    let _lock = lock_playbook_store(path)?;
    read_playbook_existing_unlocked(path)
}

fn read_playbook_existing_unlocked(path: &Path) -> Result<(u64, Vec<Playbook>), String> {
    if !path.exists() {
        return Ok((0, Vec::new()));
    }
    if !journal::regular_or_missing(path).map_err(storage_error)? {
        return Err("Playbook 存储不是普通文件".into());
    }
    let bytes = journal::read_bytes(path, journal::HARD_READ_LIMIT).map_err(storage_error)?;
    if bytes.is_empty() {
        return Ok((0, Vec::new()));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Playbook 存储不是有效文本".to_string())?;
    let complete = bytes.ends_with(b"\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let line_count = if complete {
        lines.len().saturating_sub(1)
    } else {
        lines.len()
    };
    let mut revision = None;
    let mut playbooks = Vec::new();
    let mut torn_tail = !complete;
    for (index, line) in lines.iter().take(line_count).enumerate() {
        let is_last = index + 1 == line_count;
        let record: PlaybookStoreRecord = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(_) if is_last => {
                torn_tail = true;
                break;
            }
            Err(_) => return Err("Playbook 存储校验失败".into()),
        };
        if record.schema != 1
            || !journal::revision_follows(revision, record.revision)
            || record.sha256 != playbook_hash(record.revision, &record.playbooks)?
        {
            return Err("Playbook 存储校验失败".into());
        }
        validate_playbooks(&record.playbooks)?;
        revision = Some(record.revision);
        playbooks = record.playbooks;
    }
    if torn_tail && let Err(error) = repair_playbook_store(path, revision, &playbooks) {
        eprintln!("AgentTerm could not repair the Playbook journal: {error}");
    }
    Ok((revision.unwrap_or_default(), playbooks))
}

fn repair_playbook_store(
    path: &Path,
    revision: Option<u64>,
    playbooks: &[Playbook],
) -> Result<(), String> {
    let revision = revision.unwrap_or_default().max(1);
    let record = PlaybookStoreRecord {
        schema: 1,
        revision,
        sha256: playbook_hash(revision, playbooks)?,
        playbooks: playbooks.to_vec(),
    };
    let mut line = serde_json::to_vec(&record).map_err(|_| "Playbook 无法保存".to_string())?;
    line.push(b'\n');
    journal::replace_and_archive(path, &line).map_err(storage_error)?;
    Ok(())
}

fn lock_playbook_store(path: &Path) -> Result<journal::JournalLock, String> {
    journal::lock(&journal::companion(path, ".lock"), true)
        .map_err(|_| "Playbook 正被另一操作使用，请重试".to_string())
}

fn playbook_hash(revision: u64, playbooks: &[Playbook]) -> Result<String, String> {
    let bytes =
        serde_json::to_vec(&(revision, playbooks)).map_err(|_| "Playbook 无法校验".to_string())?;
    Ok(sha256_hex(&bytes))
}

fn normalize_parameter(parameter: &PlaybookParameter) -> Result<PlaybookParameter, String> {
    let name = parameter.name.trim().to_string();
    if !valid_parameter_name(&name) {
        return Err(format!(
            "参数名只能以字母开头，只包含字母、数字和下划线，且最多 {PLAYBOOK_PARAMETER_NAME_LIMIT} 个字符"
        ));
    }
    if credential_name(&name) {
        return Err(format!("Playbook 参数不能承载凭据：{name}"));
    }
    let label = clean_visible_text(
        &parameter.label,
        &format!("参数 {name} 的显示名"),
        PLAYBOOK_PARAMETER_LABEL_LIMIT,
    )?;
    ensure_no_embedded_credentials(&label, &format!("参数 {name} 的显示名"))?;
    let description = clean_optional_text(
        &parameter.description,
        &format!("参数 {name} 的说明"),
        PLAYBOOK_PARAMETER_DESCRIPTION_LIMIT,
    )?;
    ensure_no_embedded_credentials(&description, &format!("参数 {name} 的说明"))?;
    if parameter.kind != PlaybookParameterKind::Text
        || !(1..=PLAYBOOK_PARAMETER_VALUE_LIMIT as u32).contains(&parameter.max_length)
    {
        return Err(format!(
            "参数 {name} 只支持 1 到 {PLAYBOOK_PARAMETER_VALUE_LIMIT} 个字符的文本类型"
        ));
    }
    Ok(PlaybookParameter {
        name,
        label,
        description,
        kind: PlaybookParameterKind::Text,
        max_length: parameter.max_length,
    })
}

fn normalize_parameter_values(
    version: &PlaybookVersion,
    parameters: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let declared: HashSet<&str> = version
        .parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    if parameters.len() != declared.len() {
        return Err(format!("Playbook 需要且仅需要 {} 个参数", declared.len()));
    }
    for name in parameters.keys() {
        if !declared.contains(name.as_str()) {
            return Err(format!("Playbook 包含未声明参数：{name}"));
        }
    }
    let mut normalized = BTreeMap::new();
    for parameter in &version.parameters {
        let value = parameters
            .get(&parameter.name)
            .ok_or_else(|| format!("缺少 Playbook 参数：{}", parameter.name))?;
        let text = clean_visible_text(
            value,
            &format!("Playbook 参数 {}", parameter.name),
            parameter.max_length as usize,
        )?;
        ensure_no_embedded_credentials(&text, &format!("Playbook 参数 {}", parameter.name))?;
        normalized.insert(parameter.name.clone(), text);
    }
    Ok(normalized)
}

fn validate_stored_parameters(
    parameters: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    if parameters.len() > PLAYBOOK_PARAMETER_LIMIT {
        return Err("Playbook 参数数量超过上限".into());
    }
    let mut normalized = BTreeMap::new();
    for (name, value) in parameters {
        if !valid_parameter_name(name) || credential_name(name) {
            return Err("Playbook 参数名无效".into());
        }
        let clean = clean_visible_text(
            value,
            &format!("Playbook 参数 {name}"),
            PLAYBOOK_PARAMETER_VALUE_LIMIT,
        )
        .map_err(|_| "Playbook 参数内容无效".to_string())?;
        if clean != *value {
            return Err("Playbook 参数内容不是规范格式".into());
        }
        ensure_no_embedded_credentials(&clean, &format!("Playbook 参数 {name}"))?;
        normalized.insert(name.clone(), clean);
    }
    Ok(normalized)
}

fn parse_template(
    template: &str,
    parameters: &[PlaybookParameter],
) -> Result<Vec<TemplatePart>, String> {
    let index: HashMap<&str, usize> = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| (parameter.name.as_str(), index))
        .collect();
    let mut referenced = HashSet::new();
    let mut parts = Vec::new();
    let mut cursor = 0;
    while cursor < template.len() {
        let rest = &template[cursor..];
        let next_open = rest.find("{{").map(|offset| cursor + offset);
        let next_close = rest.find("}}").map(|offset| cursor + offset);
        let open = match (next_open, next_close) {
            (None, None) => {
                parts.push(TemplatePart::Literal(rest.to_string()));
                break;
            }
            (Some(open), Some(close)) if close < open => {
                return Err("Playbook 模板包含未匹配的 }}".into());
            }
            (Some(open), _) => open,
            (None, Some(_)) => return Err("Playbook 模板包含未匹配的 }}".into()),
        };
        if open > cursor {
            parts.push(TemplatePart::Literal(template[cursor..open].to_string()));
        }
        let name_start = open + 2;
        let close = template[name_start..]
            .find("}}")
            .map(|offset| name_start + offset)
            .ok_or_else(|| "Playbook 模板包含未闭合的 {{".to_string())?;
        let raw_name = &template[name_start..close];
        if raw_name.contains("{{") {
            return Err("Playbook 模板占位符不能嵌套".into());
        }
        let Some(index) = index.get(raw_name).copied() else {
            return Err(format!("Playbook 模板引用了未声明参数：{raw_name}"));
        };
        referenced.insert(raw_name.to_string());
        parts.push(TemplatePart::Parameter(index));
        cursor = close + 2;
    }
    if cursor == template.len() && parts.is_empty() {
        parts.push(TemplatePart::Literal(template.to_string()));
    }
    for parameter in parameters {
        if !referenced.contains(&parameter.name) {
            return Err(format!("Playbook 参数 {} 未在模板中引用", parameter.name));
        }
    }
    Ok(parts)
}

fn clean_visible_text(value: &str, label: &str, limit: usize) -> Result<String, String> {
    let text = clean_text(value, label, limit)?;
    ensure_no_hidden_chars(&text, label)?;
    Ok(text)
}

fn clean_optional_text(value: &str, label: &str, limit: usize) -> Result<String, String> {
    let text = value.trim().replace("\r\n", "\n").replace('\r', "\n");
    if text.is_empty() {
        return Ok(String::new());
    }
    if text.chars().count() > limit
        || text
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
    {
        return Err(format!("{label}包含无效字符或超过 {limit} 个字符"));
    }
    ensure_no_hidden_chars(&text, label)?;
    Ok(text)
}

fn ensure_no_hidden_chars(value: &str, label: &str) -> Result<(), String> {
    if value.chars().any(is_hidden_char) {
        return Err(format!("{label}包含隐藏或双向控制字符"));
    }
    Ok(())
}

fn is_hidden_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00ad
            | 0x061c
            | 0x180e
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x206f
            | 0xfeff
            | 0xfff9..=0xfffb
    )
}

fn ensure_no_embedded_credentials(value: &str, label: &str) -> Result<(), String> {
    if contains_embedded_credentials(value) {
        return Err(format!(
            "{label}包含明显凭据样式；Playbook 不提供凭据字段，并拒绝 Bearer、password=、常见令牌前缀、Cookie 或私钥头等样式"
        ));
    }
    Ok(())
}

fn contains_embedded_credentials(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if [
        "bearer ",
        "password=",
        "passwd=",
        "token=",
        "secret=",
        "api_key=",
        "apikey=",
        "authorization:",
        "cookie=",
        "-----begin",
    ]
    .iter()
    .any(|needle| lower.contains(*needle))
    {
        return true;
    }
    ["ghp_", "github_pat_", "sk-", "xoxb-", "xoxp-", "akia"]
        .iter()
        .any(|prefix| has_token_prefix(&lower, prefix))
}

fn has_token_prefix(value: &str, prefix: &str) -> bool {
    value.match_indices(prefix).any(|(index, _)| {
        index == 0
            || !value[..index]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    })
}

fn credential_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "token",
        "secret",
        "cookie",
        "authorization",
        "apikey",
        "api_key",
        "access_key",
        "private_key",
        "credential",
    ]
    .iter()
    .any(|needle| lower.contains(*needle))
}

fn valid_parameter_name(value: &str) -> bool {
    let mut chars = value.chars();
    value.len() <= PLAYBOOK_PARAMETER_NAME_LIMIT
        && chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn valid_playbook_id(value: &str) -> bool {
    let mut chars = value.chars();
    !value.is_empty()
        && value.len() <= 64
        && chars.next().is_some_and(|ch| ch.is_ascii_alphanumeric())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || "._:-".contains(ch))
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parameters_digest(parameters: &BTreeMap<String, String>) -> Result<String, String> {
    let bytes =
        serde_json::to_vec(parameters).map_err(|_| "Playbook 参数无法计算摘要".to_string())?;
    Ok(sha256_hex(&bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let byte = *byte;
        output.push(DIGITS[usize::from(byte >> 4)] as char);
        output.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    output
}
