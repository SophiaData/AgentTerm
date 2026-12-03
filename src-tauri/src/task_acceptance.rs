//! Frozen script contracts. These checks validate the contract, not task success.
//! M1 has no process runner and no API accepting a model-owned verdict.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileReference {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScriptCheck {
    pub id: String,
    pub criterion_ids: Vec<String>,
    pub assertion: String,
    pub script: FileReference,
    pub dependencies: Vec<FileReference>,
    pub fixtures: Vec<FileReference>,
    pub timeout_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScriptContract {
    pub revision: u32,
    pub checks: Vec<ScriptCheck>,
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(crate) fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= limit
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

pub(crate) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn relative_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 240
        && value.split('/').all(|part| {
            let lower = part.to_lowercase();
            let stem = lower.split('.').next().unwrap_or_default();
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "\\:<>|?*\"".contains(c))
                && !matches!(
                    stem,
                    "con" | "prn" | "aux" | "nul" | "credentials" | "secrets" | "cookies"
                )
                && !["pem", "key", "pfx", "p12", "env"]
                    .iter()
                    .any(|ext| lower.ends_with(&format!(".{ext}")))
                && !["com", "lpt"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|s| {
                        s.chars().count() == 1
                            && s.chars().any(|c| c.is_ascii_digit() || "¹²³".contains(c))
                    })
                })
        })
}

pub(crate) fn no_link(path: &Path, directory: bool) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|_| "记录或证据路径不可读")?;
    if meta.file_type().is_symlink()
        || (directory && !meta.is_dir())
        || (!directory && !meta.is_file())
    {
        return Err("记录或证据路径必须为普通文件或目录".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("记录或证据路径不能为重解析点".into());
        }
    }
    Ok(())
}

impl ScriptContract {
    pub fn validate(&self, criteria: &[String]) -> Result<(), String> {
        if self.revision == 0
            || criteria.is_empty()
            || criteria.len() > 24
            || self.checks.is_empty()
            || self.checks.len() > 24
        {
            return Err("验收契约缺少必需规则或版本不支持".into());
        }
        let expected: BTreeSet<_> = criteria.iter().cloned().collect();
        if expected.len() != criteria.len() || criteria.iter().any(|id| !token(id)) {
            return Err("验收条件标识无效或重复".into());
        }
        let mut ids = BTreeSet::new();
        let mut covered = BTreeSet::new();
        for check in &self.checks {
            if !token(&check.id)
                || !ids.insert(&check.id)
                || !text(&check.assertion, 4096)
                || check.criterion_ids.is_empty()
                || check.criterion_ids.len() > 24
                || !(1..=3600).contains(&check.timeout_seconds)
                || check.dependencies.len() > 16
                || check.fixtures.len() > 16
            {
                return Err("脚本检查的标识、断言或执行预算无效".into());
            }
            let mut bound = BTreeSet::new();
            for id in &check.criterion_ids {
                if !expected.contains(id) || !bound.insert(id) {
                    return Err("脚本检查关联了未知或重复验收条件".into());
                }
                covered.insert(id.clone());
            }
            let extension = Path::new(&check.script.path)
                .extension()
                .and_then(|v| v.to_str());
            if !matches!(extension, Some("py" | "js" | "mjs" | "ps1" | "sh")) {
                return Err("验收脚本类型不支持".into());
            }
            let mut paths = BTreeSet::new();
            for file in std::iter::once(&check.script)
                .chain(&check.dependencies)
                .chain(&check.fixtures)
            {
                if !relative_path(&file.path)
                    || !digest(&file.sha256)
                    || !paths.insert(file.path.to_lowercase())
                {
                    return Err("验收文件路径、摘要无效或存在重名引用".into());
                }
            }
        }
        if covered != expected {
            return Err("必需验收条件未全部关联到脚本".into());
        }
        Ok(())
    }

    /// Re-read only explicitly declared files. Never execute or copy scripts.
    pub fn verify_files(&self, root: &Path) -> Result<(), String> {
        no_link(root, true)?;
        let root = root.canonicalize().map_err(|_| "项目目录不可读")?;
        for check in &self.checks {
            for reference in std::iter::once(&check.script)
                .chain(&check.dependencies)
                .chain(&check.fixtures)
            {
                if !digest(&reference.sha256) {
                    return Err("验收文件引用无效".into());
                }
                if file_digest(&root, &reference.path)? != reference.sha256 {
                    return Err("验收脚本、依赖或基准数据已变化，必须重新确认契约".into());
                }
            }
        }
        Ok(())
    }
}

/// The caller supplies a canonical, verified project root.
pub(crate) fn file_digest(root: &Path, relative: &str) -> Result<String, String> {
    if !relative_path(relative) {
        return Err("验收文件引用无效".into());
    }
    let mut path = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        no_link(&path, parts.peek().is_some())?;
    }
    let bytes =
        crate::journal::read_bytes(&path, 1024 * 1024).map_err(|_| "验收文件不可读或超出容量")?;
    Ok(hash(&bytes))
}
