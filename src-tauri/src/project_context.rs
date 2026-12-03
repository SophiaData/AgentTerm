use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use crate::journal;
use crate::projects::{Project, ProjectStore, remove_project_from_list};
use tauri::{AppHandle, Manager, State};

const REGISTRY: &str = "agentterm-projects.json";
const REGISTRY_LIMIT: u64 = 4 * 1024 * 1024;
const CONTEXT_LIMIT: u64 = 256 * 1024;
const CORRUPT: &str = "项目资料格式或校验异常，已保留原记录。";
const UNREGISTERED: &str = "项目未登记或已移除，请刷新项目列表。";
const CONFLICT: &str = "项目资料版本已变化，请重新读取并核对草稿。";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ProjectResource {
    LocalDirectory {
        name: String,
        path: String,
    },
    GithubRepo {
        name: String,
        repo: String,
        #[serde(rename = "ref")]
        git_ref: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalRole {
    Lead,
    Contributor,
    Reviewer,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LocalMember {
    pub name: String,
    pub role: LocalRole,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectContextDraft {
    pub description: String,
    pub execution_context: String,
    pub resources: Vec<ProjectResource>,
    pub members: Vec<LocalMember>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContext {
    pub project: Project,
    pub registration_id: String,
    pub version: String,
    #[serde(flatten)]
    pub draft: ProjectContextDraft,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectExecutionContext {
    pub project_id: String,
    pub project_path: PathBuf,
    pub registration_id: String,
    pub version: String,
    pub description: String,
    pub execution_context: String,
    pub resources: Vec<ProjectResource>,
    pub members: Vec<LocalMember>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextFile {
    schema: u8,
    project_id: String,
    registration_id: String,
    revision: u64,
    draft: ProjectContextDraft,
    checksum: String,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn checksum(
    project: &str,
    registration: &str,
    rev: u64,
    draft: &ProjectContextDraft,
) -> Result<String, String> {
    serde_json::to_vec(&(1_u8, project, registration, rev, draft))
        .map(|v| hash(&v))
        .map_err(|_| CORRUPT.into())
}

fn context_file(root: &Path, registration: &str) -> PathBuf {
    root.join(format!("agentterm-project-context-{registration}.json"))
}

fn lock_context(path: &Path) -> Result<journal::JournalLock, String> {
    let lock = journal::companion(path, ".lock");
    plain(&lock)?;
    journal::lock_with_retry(&lock, true).map_err(|_| "项目资料正在更新，请重新读取。".into())
}

fn plain(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err("本机项目存储不可读或不是普通文件。".into()),
    }
}

fn single_line(s: &str, max: usize) -> bool {
    !s.is_empty() && s == s.trim() && s.chars().count() <= max && !s.chars().any(char::is_control)
}

fn body_text(s: &str, limit: usize) -> bool {
    s.len() <= limit
        && !s
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
}

fn relative_directory(path: &str) -> bool {
    single_line(path, 1024)
        && path.split('/').all(|part| {
            single_line(part, 255)
                && !matches!(part, "." | "..")
                && !part.ends_with('.')
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        })
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn valid_repo(repo: &str) -> bool {
    let slug = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && !matches!(s, "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    repo.split_once('/')
        .is_some_and(|(owner, repo)| slug(owner) && slug(repo))
}

fn validate(draft: &ProjectContextDraft) -> Result<(), String> {
    if !body_text(&draft.description, 16 * 1024) || !body_text(&draft.execution_context, 32 * 1024)
    {
        return Err("项目说明或执行上下文过长，或含有无效字符。".into());
    }
    if draft.resources.len() > 32 || draft.members.len() > 64 {
        return Err("每个项目最多登记 32 项资源和 64 名本机成员。".into());
    }
    let mut directories = HashSet::new();
    let mut repos = HashSet::new();
    for resource in &draft.resources {
        let name = match resource {
            ProjectResource::LocalDirectory { name, path } => {
                if !relative_directory(path) || !directories.insert(path) {
                    return Err("目录资源须为唯一的项目内相对路径，请用 / 分隔。".into());
                }
                name
            }
            ProjectResource::GithubRepo {
                name,
                repo,
                git_ref,
            } => {
                if !valid_repo(repo)
                    || git_ref.as_ref().is_some_and(|s| !single_line(s, 200))
                    || !repos.insert((repo.to_ascii_lowercase(), git_ref))
                {
                    return Err("请填写唯一的 GitHub owner/repo 和有效的引用。".into());
                }
                name
            }
        };
        if !single_line(name, 100) {
            return Err("资源名称须为 1 至 100 个字符。".into());
        }
    }
    let mut names = HashSet::new();
    for member in &draft.members {
        if !single_line(&member.name, 80) || !names.insert(member.name.to_lowercase()) {
            return Err("本机成员姓名须为 1 至 80 个字符，同一姓名只能登记一次。".into());
        }
    }
    Ok(())
}

// Preserve the exact stored id. Normalize only known OS spellings for directory
// comparisons. Arbitrary symlinks and similarly named projects remain distinct.
fn comparison_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    #[cfg(windows)]
    if let Some(raw) = path.to_str() {
        if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc}")).into();
        }
        if let Some(drive) = raw.strip_prefix(r"\\?\")
            && matches!(Path::new(drive).components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        {
            return PathBuf::from(drive).into();
        }
    }
    #[cfg(target_os = "macos")]
    if ["/var", "/tmp", "/etc"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return Path::new("/private")
            .join(path.strip_prefix("/").unwrap_or(path))
            .into();
    }
    path.into()
}

fn project_dir(project: &Project) -> Result<PathBuf, String> {
    let registered = Path::new(&project.path);
    if project.id != project.path || !registered.is_absolute() {
        return Err("项目登记身份与目录不一致。".into());
    }
    let actual = fs::canonicalize(registered).map_err(|_| "登记的项目目录已不可访问。")?;
    if comparison_path(&actual) != comparison_path(registered) || !actual.is_dir() {
        return Err("项目目录已移动或指向发生变化，请核实登记。".into());
    }
    Ok(actual)
}

fn verify_directories(base: &Path, resources: &[ProjectResource]) -> Result<(), String> {
    for resource in resources {
        if let ProjectResource::LocalDirectory { path, .. } = resource {
            let actual = fs::canonicalize(base.join(path))
                .map_err(|_| format!("目录资源“{path}”不可访问。"))?;
            if actual == base || !actual.starts_with(base) || !actual.is_dir() {
                return Err(format!("目录资源“{path}”必须位于登记的项目内。"));
            }
        }
    }
    Ok(())
}

fn load(path: &Path, id: &str, registration: &str) -> Result<(u64, ProjectContextDraft), String> {
    if !plain(path)? {
        return Ok((0, ProjectContextDraft::default()));
    }
    let bytes = journal::read_bytes(path, CONTEXT_LIMIT).map_err(|_| CORRUPT)?;
    let record: ContextFile = serde_json::from_slice(&bytes).map_err(|_| CORRUPT)?;
    if record.schema != 1
        || record.revision == 0
        || record.project_id != id
        || record.registration_id != registration
        || checksum(id, registration, record.revision, &record.draft)? != record.checksum
    {
        return Err(CORRUPT.into());
    }
    validate(&record.draft).map_err(|_| CORRUPT)?;
    Ok((record.revision, record.draft))
}

fn persist(
    path: &Path,
    project_id: &str,
    registration: &str,
    revision: u64,
    draft: ProjectContextDraft,
) -> Result<(), String> {
    let record = ContextFile {
        schema: 1,
        project_id: project_id.into(),
        registration_id: registration.into(),
        revision,
        checksum: checksum(project_id, registration, revision, &draft)?,
        draft,
    };
    let bytes = serde_json::to_vec(&record).map_err(|_| CORRUPT)?;
    if bytes.len() as u64 > CONTEXT_LIMIT {
        return Err("项目资料超过存储上限。".into());
    }
    let mut candidate = tempfile::NamedTempFile::new_in(path.parent().ok_or("项目资料目录无效。")?)
        .map_err(|_| "无法创建项目资料临时文件。")?;
    candidate
        .write_all(&bytes)
        .and_then(|()| candidate.as_file().sync_all())
        .map_err(|_| "无法写入项目资料。")?;
    candidate
        .persist(path)
        .map_err(|_| "无法替换项目资料，请重新读取。")?;
    journal::sync_parent(path).map_err(|_| "项目资料写入回执未确认，请重新读取。")?;
    Ok(())
}

// ProjectStore::list validates the registry (including legacy records) under its own OS
// lock. Compare bytes on either side, then retain that same OS lock through the
// context operation so a concurrent removal cannot race a context save or read.
fn registry_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if !plain(path)? {
        return Ok(None);
    }
    journal::read_bytes(path, REGISTRY_LIMIT)
        .map(Some)
        .map_err(|_| "项目列表读取失败。".into())
}

const REGISTRY_BUSY: &str = "项目登记正在写入，稍后重试。";
const REGISTRY_CHANGED: &str = "核对期间项目登记已更新，稍后重试。";
// ProjectStore currently uses a single message for OS lock errors. Probe its
// same lock to distinguish contention from e.g. denied access or a missing lock.
const STORE_LOCK_ERROR: &str = "项目列表正被另一操作使用，请重试";

pub(crate) fn retryable_context_read(error: &str) -> bool {
    matches!(error, REGISTRY_BUSY | REGISTRY_CHANGED)
}

fn lock_error(error: std::io::Error) -> String {
    if error.kind() == ErrorKind::WouldBlock
        || cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
    {
        REGISTRY_BUSY.into()
    } else {
        "项目登记锁不可用，请核实本机存储。".into()
    }
}

fn registry_lock(path: &Path) -> Result<Option<journal::JournalLock>, String> {
    let lock = journal::companion(path, ".lock");
    if !plain(&lock)? {
        return Ok(None);
    }
    journal::lock_with_retry(&lock, false)
        .map(Some)
        .map_err(lock_error)
}

fn registry_bytes_before_list(path: &Path) -> Result<Option<Vec<u8>>, String> {
    // Writers keep this lock across both archive renames. Release it before
    // ProjectStore::list takes the same lock to validate its own snapshot.
    let Some(_guard) = registry_lock(path)? else {
        // The store distinguishes first use from a persisted registry missing its lock.
        return Ok(None);
    };
    registry_bytes(path)
}

// A re-registration at the same path has a different birth revision. Follow the
// registry's contiguous archived snapshots if a compaction cut through this lifetime.
struct Window {
    first: u64,
    last: u64,
    start: Option<u64>,
    projects: Vec<Project>,
}

fn registration_window(bytes: &[u8], id: &str, archive: bool) -> Result<Window, String> {
    #[derive(Deserialize)]
    struct Row {
        schema: u8,
        revision: Option<u64>,
        projects: Vec<Project>,
        sha256: Option<String>,
    }
    let invalid = "项目登记历史无法核对。";
    let mut window = Window {
        first: 0,
        last: 0,
        start: None,
        projects: Vec::new(),
    };
    let mut previous = None;
    for row in serde_json::Deserializer::from_slice(bytes).into_iter::<Row>() {
        let row = row.map_err(|_| invalid)?;
        let revision = match (row.schema, row.revision) {
            (1, None) if previous.is_none() => 0,
            (2, Some(n)) if journal::revision_follows(previous, n) => n,
            _ => return Err(invalid.into()),
        };
        if archive && row.schema == 2 {
            let bytes = serde_json::to_vec(&(revision, &row.projects)).map_err(|_| invalid)?;
            if row.sha256.as_deref() != Some(hash(&bytes).as_str()) {
                return Err(invalid.into());
            }
        }
        if previous.is_none() {
            window.first = revision;
        }
        window.last = revision;
        if row.projects.iter().any(|p| p.id == id) {
            window.start.get_or_insert(revision);
        } else {
            window.start = None;
        }
        window.projects = row.projects;
        previous = Some(revision);
    }
    if previous.is_none() {
        return Err(invalid.into());
    }
    Ok(window)
}

fn registration_stamp(
    registry: &Path,
    bytes: &[u8],
    id: &str,
    registered: &[Project],
) -> Result<(u64, String), String> {
    let mut window = registration_window(bytes, id, false)?;
    if window.projects != registered {
        return Err("项目目录绑定与本机登记记录不一致。".into());
    }
    let latest = window.last;
    let mut start = window.start.ok_or(UNREGISTERED)?;
    if start == window.first && start > 1 {
        let missing = "缺少连续的项目登记历史，请核实本机项目记录。";
        let parent = registry.parent().ok_or(missing)?;
        let mut archives = Vec::new();
        for entry in fs::read_dir(parent).map_err(|_| missing)? {
            let entry = entry.map_err(|_| missing)?;
            if let Some(nonce) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_prefix("agentterm-projects.json.archive-"))
                .and_then(|s| s.parse::<u128>().ok())
            {
                archives.push((nonce, entry.path()));
            }
        }
        archives.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
        let mut archives = archives.into_iter();
        while start == window.first && start > 1 {
            let (_, path) = archives.next().ok_or(missing)?;
            let archived = registry_bytes(&path)?.ok_or(missing)?;
            window = registration_window(&archived, id, true)?;
            if window.last.checked_add(1) != Some(start) {
                return Err(missing.into());
            }
            let Some(earlier) = window.start else { break };
            start = earlier;
        }
    }
    // The unversioned v1 baseline and its first compacted v2 snapshot share an identity.
    Ok((latest, start.max(1).to_string()))
}

struct RegistrySnapshot<'a> {
    path: &'a Path,
    bytes: Option<&'a [u8]>,
    revision: u64,
    projects: Vec<Project>,
}

fn unique_registration(rows: &[Project], id: &str, compare_paths: bool) -> Result<Project, String> {
    let requested = comparison_path(Path::new(id));
    let mut matching = rows.iter().filter(|project| {
        project.id == id || (compare_paths && comparison_path(Path::new(&project.id)) == requested)
    });
    let project = matching.next().ok_or(UNREGISTERED)?;
    if matching.next().is_some() {
        return Err("有多条登记对应同一工作流目录，请核实项目身份。".into());
    }
    Ok(project.clone())
}

/// Return the original stored id for a uniquely registered checkout. When a
/// workflow already has an id, verify that it still identifies this checkout.
pub(crate) fn registered_execution_project(
    projects: &ProjectStore,
    directory: &Path,
    previous_id: Option<&str>,
) -> Result<Project, String> {
    let requested = directory
        .to_str()
        .filter(|_| directory.is_absolute())
        .ok_or("工作流目录无效。")?;
    let project = unique_registration(&projects.list()?, requested, true)?;
    if previous_id
        .is_some_and(|id| comparison_path(Path::new(id)) != comparison_path(Path::new(&project.id)))
    {
        return Err("已有工作流的项目身份与当前登记不一致。".into());
    }
    let actual = project_dir(&project)?;
    if directory.canonicalize().ok().as_ref() != Some(&actual) {
        return Err("工作流目录与项目登记不一致。".into());
    }
    Ok(project)
}

fn with_registration<T>(
    root: &Path,
    projects: &ProjectStore,
    id: &str,
    execution_lookup: bool,
    use_project: impl FnOnce(Project, &str, RegistrySnapshot<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let registry = root.join(REGISTRY);
    let previous = registry_bytes_before_list(&registry)?;
    let rows = projects.list().map_err(|reason| {
        if reason != STORE_LOCK_ERROR {
            return reason;
        }
        match journal::lock(&journal::companion(&registry, ".lock"), false) {
            Ok(_) => REGISTRY_CHANGED.into(),
            Err(error) => lock_error(error),
        }
    })?;
    let project = unique_registration(&rows, id, execution_lookup)?;
    let guard = registry_lock(&registry)?;
    let current = registry_bytes(&registry)?;
    if (current.is_some() && guard.is_none())
        || plain(&journal::companion(&registry, ".pending"))?
        || plain(&journal::companion(&registry, ".compacting"))?
    {
        return Err("项目登记缺少锁或存在未完成写入，请核实原记录。".into());
    }
    if previous != current {
        return Err(REGISTRY_CHANGED.into());
    }
    let (revision, stamp) = current
        .as_deref()
        .map(|bytes| registration_stamp(&registry, bytes, &project.id, &rows))
        .transpose()?
        .unwrap_or_else(|| (0, "memory".into()));
    let registration = hash(&serde_json::to_vec(&(&project.id, stamp)).map_err(|_| CORRUPT)?);
    use_project(
        project,
        &registration,
        RegistrySnapshot {
            path: &registry,
            bytes: current.as_deref(),
            revision,
            projects: rows,
        },
    )
}

/// Keep a registered path and its identity stable through a local task write.
pub(crate) fn with_registered_task_project<T>(
    root: &Path,
    projects: &ProjectStore,
    id: &str,
    operation: impl FnOnce(&Path, &str, &str) -> Result<T, String>,
) -> Result<T, String> {
    with_registration(root, projects, id, false, |project, registration, _| {
        crate::task_acceptance::no_link(Path::new(&project.path), true)?;
        let path = project_dir(&project)?;
        if path.to_str() != Some(id) {
            return Err("项目真实路径已变化".into());
        }
        operation(&path, &project.name, registration)
    })
}

fn receipt(
    project: Project,
    registration: &str,
    revision: u64,
    draft: ProjectContextDraft,
) -> Result<ProjectContext, String> {
    Ok(ProjectContext {
        version: checksum(&project.id, registration, revision, &draft)?,
        project,
        registration_id: registration.into(),
        draft,
    })
}

fn read(root: &Path, projects: &ProjectStore, id: &str) -> Result<ProjectContext, String> {
    with_registration(root, projects, id, false, |project, registration, _| {
        let (revision, draft) = load(&context_file(root, registration), id, registration)?;
        receipt(project, registration, revision, draft)
    })
}

fn save(
    root: &Path,
    projects: &ProjectStore,
    id: &str,
    expected: &str,
    draft: ProjectContextDraft,
) -> Result<ProjectContext, String> {
    with_registration(root, projects, id, false, |project, registration, _| {
        // Also protects explicitly configured in-memory ProjectStore callers.
        let path = context_file(root, registration);
        let _lock = lock_context(&path)?;
        let (revision, old) = load(&path, id, registration)?;
        if checksum(id, registration, revision, &old)? != expected {
            return Err(CONFLICT.into());
        }
        validate(&draft)?;
        let directory = project_dir(&project)?;
        verify_directories(&directory, &draft.resources)?;
        if old != draft {
            persist(
                &path,
                id,
                registration,
                revision.checked_add(1).ok_or("项目资料版本已耗尽。")?,
                draft,
            )?;
        }
        let (revision, draft) = load(&path, id, registration)?;
        receipt(project, registration, revision, draft)
    })
}

fn execution_snapshot(
    root: &Path,
    project: Project,
    registration: &str,
    expected_project_dir: &Path,
) -> Result<ProjectExecutionContext, String> {
    let path = project_dir(&project)?;
    if !expected_project_dir.is_absolute()
        || fs::canonicalize(expected_project_dir).ok().as_ref() != Some(&path)
    {
        return Err("工作流目录与所选登记项目不一致。".into());
    }
    let (revision, draft) = load(&context_file(root, registration), &project.id, registration)?;
    verify_directories(&path, &draft.resources)?;
    Ok(ProjectExecutionContext {
        version: checksum(&project.id, registration, revision, &draft)?,
        project_id: project.id,
        project_path: path,
        registration_id: registration.into(),
        description: draft.description,
        execution_context: draft.execution_context,
        resources: draft.resources,
        members: draft.members,
    })
}

/// Obtain the context to freeze when preparing the plan. Roles and resources are
/// local reference data; authorization and write roots belong to the workflow.
pub fn read_execution_context(
    root: &Path,
    projects: &ProjectStore,
    project_id: &str,
    expected_project_dir: &Path,
) -> Result<ProjectExecutionContext, String> {
    with_registration(
        root,
        projects,
        project_id,
        true,
        |project, registration, _| {
            execution_snapshot(root, project, registration, expected_project_dir)
        },
    )
}

/// Read the native context and keep its registration and version stable through
/// a short local transition. Do not open a dialog, run a process or reenter the
/// project store in the callback. Perform those operations outside these locks.
pub fn with_current_execution_context<T>(
    root: &Path,
    projects: &ProjectStore,
    project_id: &str,
    expected_project_dir: &Path,
    planned: &ProjectExecutionContext,
    accept: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    with_registration(
        root,
        projects,
        project_id,
        true,
        |project, registration, _| {
            let path = context_file(root, registration);
            let _guard = lock_context(&path)?;
            let snapshot = execution_snapshot(root, project, registration, expected_project_dir)?;
            if &snapshot != planned {
                return Err(CONFLICT.into());
            }
            accept()
        },
    )
}

// This is the same schema-2 snapshot and size limit as projects::persisted.
// ProjectStore has no versioned removal entry point. Keep its registry lock
// through the comparison, the append/compaction and the receipt read.
fn remove_registration(
    root: &Path,
    projects: &ProjectStore,
    id: &str,
    expected_registration: &str,
    expected_version: &str,
    confirmed: bool,
) -> Result<Project, String> {
    if !confirmed {
        return Err("请先确认移除项目登记。".into());
    }
    with_registration(
        root,
        projects,
        id,
        false,
        |project, registration, mut registry| {
            if registration != expected_registration {
                return Err(CONFLICT.into());
            }
            let existing = registry.bytes.ok_or("需要持久化的项目列表才能移除登记。")?;
            let (revision, draft) = load(&context_file(root, registration), id, registration)?;
            if checksum(id, registration, revision, &draft)? != expected_version {
                return Err(CONFLICT.into());
            }
            let removed = remove_project_from_list(&mut registry.projects, &project.id)?;
            let revision = registry
                .revision
                .checked_add(1)
                .ok_or("项目登记版本已耗尽。")?;
            let sha256 =
                hash(&serde_json::to_vec(&(revision, &registry.projects)).map_err(|_| CORRUPT)?);
            let mut line = serde_json::to_vec(&serde_json::json!({
                "schema": 2, "revision": revision, "projects": &registry.projects, "sha256": sha256,
            }))
            .map_err(|_| "项目登记无法序列化。")?;
            line.push(b'\n');
            let needs_separator = !existing.ends_with(b"\n");
            // A legacy snapshot may be pretty-printed. Appending to it would break the v2 line reader.
            if registry.revision == 0
                || existing.len() + line.len() + needs_separator as usize > REGISTRY_LIMIT as usize
            {
                journal::replace_and_archive(registry.path, &line)
                    .map_err(|_| "项目登记替换回执未确认，请核对项目列表。")?;
            } else {
                if needs_separator {
                    line.insert(0, b'\n');
                }
                journal::append(registry.path, &line, false)
                    .map_err(|_| "项目登记写入回执未确认，请核对项目列表。")?;
            }
            let bytes = registry_bytes(registry.path)?.ok_or("项目列表读回失败。")?;
            let state = registration_window(&bytes, id, true)?;
            if state.last != revision
                || state.start.is_some()
                || state.projects != registry.projects
            {
                return Err("项目移除结果无法核对。".into());
            }
            Ok(removed)
        },
    )
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .local_data_dir()
        .map_err(|_| "无法定位 AgentTerm 本机项目资料。".into())
}

#[tauri::command(async)]
pub fn get_project_context(
    app: AppHandle,
    projects: State<'_, ProjectStore>,
    project_id: String,
) -> Result<ProjectContext, String> {
    read(&root(&app)?, &projects, &project_id)
}

#[tauri::command(async)]
pub fn save_project_context(
    app: AppHandle,
    projects: State<'_, ProjectStore>,
    project_id: String,
    expected_version: String,
    draft: ProjectContextDraft,
) -> Result<ProjectContext, String> {
    save(
        &root(&app)?,
        &projects,
        &project_id,
        &expected_version,
        draft,
    )
}

#[tauri::command(async)]
pub fn remove_project_registration(
    app: AppHandle,
    projects: State<'_, ProjectStore>,
    project_id: String,
    expected_registration_id: String,
    expected_version: String,
    confirmed: bool,
) -> Result<Project, String> {
    remove_registration(
        &root(&app)?,
        &projects,
        &project_id,
        &expected_registration_id,
        &expected_version,
        confirmed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    struct Fixture {
        dir: tempfile::TempDir,
        store: ProjectStore,
        project: Project,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = ProjectStore::default();
            store.configure(dir.path().join(REGISTRY)).unwrap();
            let checkout = dir.path().join("sample");
            fs::create_dir(&checkout).unwrap();
            fs::create_dir(checkout.join("docs")).unwrap();
            let project = store.add(checkout.to_str().unwrap()).unwrap();
            Self {
                dir,
                store,
                project,
            }
        }
        fn read(&self) -> ProjectContext {
            read(self.dir.path(), &self.store, &self.project.id).unwrap()
        }
        fn save(
            &self,
            version: &str,
            draft: ProjectContextDraft,
        ) -> Result<ProjectContext, String> {
            save(
                self.dir.path(),
                &self.store,
                &self.project.id,
                version,
                draft,
            )
        }
    }
    fn draft() -> ProjectContextDraft {
        ProjectContextDraft {
            description: "交付工程".into(),
            execution_context: "先核对文档中的验收条件。".into(),
            resources: vec![
                ProjectResource::LocalDirectory {
                    name: "文档".into(),
                    path: "docs".into(),
                },
                ProjectResource::GithubRepo {
                    name: "仓库".into(),
                    repo: "example/demo".into(),
                    git_ref: Some("main".into()),
                },
            ],
            members: vec![LocalMember {
                name: "本机登记甲".into(),
                role: LocalRole::Reviewer,
            }],
        }
    }

    #[test]
    fn round_trip_reopen_and_read_trusted_execution_snapshot() {
        let f = Fixture::new();
        let blank = f.read();
        assert!(blank.draft.members.is_empty());
        assert!(!context_file(f.dir.path(), &blank.registration_id).exists());
        let saved = f.save(&blank.version, draft()).unwrap();
        let restarted = ProjectStore::default();
        restarted.configure(f.dir.path().join(REGISTRY)).unwrap();
        let reopened = read(f.dir.path(), &restarted, &f.project.id).unwrap();
        assert_eq!(saved.version, reopened.version);
        assert_eq!(reopened.draft, draft());
        let path = Path::new(&f.project.path);
        let execution =
            read_execution_context(f.dir.path(), &restarted, &f.project.id, path).unwrap();
        assert_eq!(execution.execution_context, draft().execution_context);
        assert_eq!(execution.description, draft().description);
        assert_eq!(execution.resources, draft().resources);
        assert_eq!(execution.members, draft().members);
        assert_eq!(execution.project_id, f.project.id);
        assert_eq!(execution.project_path, path);
        assert_eq!(execution.version, saved.version);
        let frozen: ProjectExecutionContext =
            serde_json::from_slice(&serde_json::to_vec(&execution).unwrap()).unwrap();
        assert_eq!(frozen, execution);
        assert!(
            read_execution_context(f.dir.path(), &restarted, &f.project.id, f.dir.path()).is_err()
        );
        assert!(read_execution_context(f.dir.path(), &restarted, "missing", path).is_err());
        let json = serde_json::to_value(reopened).unwrap();
        assert_eq!(json["executionContext"], draft().execution_context);
        assert_eq!(json["resources"][0]["kind"], "localDirectory");
    }

    #[test]
    fn remove_only_unregisters_and_old_editor_cannot_write_to_a_reregistration() {
        let f = Fixture::new();
        let marker = Path::new(&f.project.path).join("keep.txt");
        fs::write(&marker, b"keep").unwrap();
        let initial = f.read();
        let saved = f.save(&initial.version, draft()).unwrap();
        let version = saved.version;
        let remove = |registration: &str, version: &str, confirmed: bool| {
            remove_registration(
                f.dir.path(),
                &f.store,
                &f.project.id,
                registration,
                version,
                confirmed,
            )
        };
        assert!(remove(&saved.registration_id, &version, false).is_err());
        assert!(remove(&saved.registration_id, &initial.version, true).is_err());
        assert_eq!(
            remove(&saved.registration_id, &version, true).unwrap(),
            f.project
        );
        assert!(read(f.dir.path(), &f.store, &f.project.id).is_err());
        assert!(f.save(&version, draft()).is_err());
        assert!(
            read_execution_context(
                f.dir.path(),
                &f.store,
                &f.project.id,
                Path::new(&f.project.path)
            )
            .is_err()
        );
        assert_eq!(fs::read(&marker).unwrap().as_slice(), b"keep");
        f.store.add(&f.project.path).unwrap();
        let new = f.read();
        assert_ne!(new.registration_id, saved.registration_id);
        assert_ne!(new.version, version);
        assert!(remove(&saved.registration_id, &new.version, true).is_err());
        assert_eq!(f.store.list().unwrap(), vec![f.project.clone()]);
        assert_eq!(f.read().draft, ProjectContextDraft::default());
        assert!(f.save(&version, ProjectContextDraft::default()).is_err());
    }

    #[test]
    fn other_projects_and_two_concurrent_editors_are_isolated() {
        let f = Fixture::new();
        let base = f.read().version;
        let other_path = f.dir.path().join("other");
        fs::create_dir(&other_path).unwrap();
        let other = f.store.add(other_path.to_str().unwrap()).unwrap();
        assert_eq!(base, f.read().version);
        let gate = Barrier::new(2);
        let try_save = |name: &str| {
            gate.wait();
            f.save(
                &base,
                ProjectContextDraft {
                    description: name.into(),
                    ..Default::default()
                },
            )
        };
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| try_save("A"));
            let b = s.spawn(|| try_save("B"));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(a.is_ok(), b.is_ok());
        assert!(a.err().or_else(|| b.err()).unwrap().contains("版本"));
        assert_eq!(
            read(f.dir.path(), &f.store, &other.id).unwrap().draft,
            ProjectContextDraft::default()
        );
        assert!(save(f.dir.path(), &f.store, &other.id, &base, draft()).is_err());
    }

    #[test]
    fn invalid_inputs_stale_resources_and_corrupt_records_fail_closed() {
        let f = Fixture::new();
        let base = f.read().version;
        for path in [
            "..",
            "../other",
            "C:/other",
            "/other",
            "missing",
            "docs\\\\..",
        ] {
            let mut data = draft();
            data.resources = vec![ProjectResource::LocalDirectory {
                name: "目录".into(),
                path: path.into(),
            }];
            assert!(f.save(&base, data).is_err());
        }
        let mut invalid = draft();
        invalid.members.push(invalid.members[0].clone());
        assert!(f.save(&base, invalid).is_err());
        let v = f.save(&base, draft()).unwrap().version;
        fs::rename(
            Path::new(&f.project.path).join("docs"),
            Path::new(&f.project.path).join("previous"),
        )
        .unwrap();
        assert_eq!(f.read().version, v);
        assert!(
            read_execution_context(
                f.dir.path(),
                &f.store,
                &f.project.id,
                Path::new(&f.project.path)
            )
            .is_err()
        );
        let file = context_file(f.dir.path(), &f.read().registration_id);
        let mut malformed: ContextFile = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        malformed.draft.description.push('改');
        let original = serde_json::to_vec(&malformed).unwrap();
        fs::write(&file, &original).unwrap();
        assert!(read(f.dir.path(), &f.store, &f.project.id).is_err());
        assert!(f.save(&v, ProjectContextDraft::default()).is_err());
        assert_eq!(fs::read(file).unwrap(), original);
    }

    #[test]
    fn changed_or_forged_planned_context_never_enters_the_approval_callback() {
        let f = Fixture::new();
        let path = Path::new(&f.project.path);
        let planned = read_execution_context(f.dir.path(), &f.store, &f.project.id, path).unwrap();
        let saved = f.save(&planned.version, draft()).unwrap();
        let current = read_execution_context(f.dir.path(), &f.store, &f.project.id, path).unwrap();
        assert_eq!(current.version, saved.version);
        let mut forged = current.clone();
        forged.execution_context = "不是本次冻结的正文".into();
        let called = std::cell::Cell::new(false);
        for stale in [&planned, &forged] {
            let result = with_current_execution_context(
                f.dir.path(),
                &f.store,
                &f.project.id,
                path,
                stale,
                || {
                    called.set(true);
                    Ok(())
                },
            );
            assert!(result.unwrap_err().contains("版本"));
        }
        assert!(!called.get());
        assert_eq!(
            with_current_execution_context(
                f.dir.path(),
                &f.store,
                &f.project.id,
                path,
                &current,
                || Ok(7)
            )
            .unwrap(),
            7
        );
    }

    #[test]
    fn approval_holds_registration_and_context_until_the_local_transaction_returns() {
        use std::sync::mpsc;
        use std::time::Duration;
        let f = Fixture::new();
        let root = f.dir.path();
        let id = f.project.id.as_str();
        let path = Path::new(&f.project.path);
        let store = &f.store;
        let planned = read_execution_context(root, store, id, path).unwrap();
        let independent = ProjectStore::default();
        independent.configure(root.join(REGISTRY)).unwrap();
        std::thread::scope(|threads| {
            let (entered, ready) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let frozen = &planned;
            let worker = threads.spawn(move || {
                with_current_execution_context(root, store, id, path, frozen, || {
                    entered.send(()).unwrap();
                    released.recv_timeout(Duration::from_secs(8)).unwrap();
                    Ok(42)
                })
            });
            ready.recv_timeout(Duration::from_secs(8)).unwrap();
            assert!(
                journal::lock(&journal::companion(&root.join(REGISTRY), ".lock"), false).is_err()
            );
            assert!(
                journal::lock(
                    &journal::companion(&context_file(root, &planned.registration_id), ".lock"),
                    false
                )
                .is_err()
            );
            assert!(save(root, &independent, id, &planned.version, draft()).is_err());
            assert!(
                remove_registration(
                    root,
                    &independent,
                    id,
                    &planned.registration_id,
                    &planned.version,
                    true
                )
                .is_err()
            );
            release.send(()).unwrap();
            assert_eq!(worker.join().unwrap().unwrap(), 42);
        });
        assert_eq!(
            read(root, &independent, id).unwrap().version,
            planned.version
        );
        assert_ne!(
            save(root, &independent, id, &planned.version, draft())
                .unwrap()
                .version,
            planned.version
        );
    }

    #[test]
    fn planning_retries_between_archive_renames_and_reads_the_installed_snapshot() {
        let f = Fixture::new();
        let root = f.dir.path();
        let registry = root.join(REGISTRY);
        let checkout = Path::new(&f.project.path);
        let read_plan = || read_execution_context(root, &f.store, &f.project.id, checkout);
        let planned = read_plan().unwrap();
        let candidate = journal::companion(&registry, ".compact-1.tmp");
        let archive = journal::companion(&registry, ".archive-1");
        let marker = journal::companion(&registry, ".compacting");
        {
            let _writer = journal::lock(&journal::companion(&registry, ".lock"), false).unwrap();
            let projects = std::slice::from_ref(&f.project);
            let revision = 2_u64;
            let row = serde_json::json!({ "schema": 2, "revision": revision, "projects": projects,
                "sha256": hash(&serde_json::to_vec(&(revision, projects)).unwrap()) });
            let mut bytes = serde_json::to_vec(&row).unwrap();
            bytes.push(b'\n');
            fs::write(&candidate, bytes).unwrap();
            fs::write(
                &marker,
                format!("{REGISTRY}.compact-1.tmp\n{REGISTRY}.archive-1\n"),
            )
            .unwrap();
            // Reproduce the former reader's metadata check and open on opposite sides of the rename.
            assert!(plain(&registry).unwrap());
            fs::rename(&registry, &archive).unwrap();
            assert_eq!(
                journal::read_bytes(&registry, REGISTRY_LIMIT)
                    .unwrap_err()
                    .kind(),
                ErrorKind::NotFound
            );

            assert_eq!(
                registry_bytes_before_list(&registry).unwrap_err(),
                REGISTRY_BUSY
            );
            assert!(retryable_context_read(&read_plan().unwrap_err()));
            assert!(!registry.exists() && candidate.is_file() && archive.is_file());
            journal::recover_interrupted(&registry).unwrap();
        }
        assert_eq!(read_plan().unwrap(), planned);
    }

    #[test]
    fn missing_registry_missing_lock_and_unregistered_project_keep_their_errors() {
        let f = Fixture::new();
        let root = f.dir.path();
        let registry = root.join(REGISTRY);
        let checkout = Path::new(&f.project.path);
        let read_plan = |id: &str| read_execution_context(root, &f.store, id, checkout);
        assert_eq!(read_plan("absent").unwrap_err(), UNREGISTERED);

        let lock = journal::companion(&registry, ".lock");
        let saved_registry = root.join("saved-registry");
        fs::rename(&registry, &saved_registry).unwrap();
        assert_eq!(read_plan(&f.project.id).unwrap_err(), UNREGISTERED);
        fs::rename(&lock, root.join("saved-lock")).unwrap();
        assert_eq!(read_plan(&f.project.id).unwrap_err(), UNREGISTERED);
        assert!(!registry.exists() && !lock.exists());

        fs::rename(saved_registry, &registry).unwrap();
        let error = read_plan(&f.project.id).unwrap_err();
        assert!(error.contains("缺少锁文件"));
        assert!(!retryable_context_read(&error));
    }

    #[test]
    fn persistent_permission_errors_are_not_retryable() {
        assert!(!retryable_context_read(&lock_error(
            ErrorKind::PermissionDenied.into()
        )));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = Fixture::new();
            let path = f.dir.path().join(REGISTRY);
            let original = fs::metadata(&path).unwrap().permissions();
            fs::set_permissions(&path, fs::Permissions::from_mode(0)).unwrap();
            // A privileged test runner can read mode-000 files.
            if fs::File::open(&path).is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
            {
                let error = read_execution_context(
                    f.dir.path(),
                    &f.store,
                    &f.project.id,
                    Path::new(&f.project.path),
                )
                .unwrap_err();
                assert_eq!(error, "项目列表读取失败。");
                assert!(!retryable_context_read(&error));
            }
            fs::set_permissions(path, original).unwrap();
        }
    }

    #[test]
    fn registry_compaction_preserves_registration_and_legacy_rows_remove_via_cas() {
        let f = Fixture::new();
        let registry = f.dir.path().join(REGISTRY);
        let guard = journal::companion(&registry, ".lock");
        {
            let _lock = journal::lock(&guard, false).unwrap();
            let old = serde_json::json!({ "schema": 1, "projects": [&f.project] });
            fs::write(&registry, serde_json::to_vec(&old).unwrap()).unwrap();
        }
        let saved = f.save(&f.read().version, draft()).unwrap();
        let sibling = f.dir.path().join("sibling");
        fs::create_dir(&sibling).unwrap();
        let sibling = f.store.add(sibling.to_str().unwrap()).unwrap();
        let projects = f.store.list().unwrap();
        {
            let _lock = journal::lock(&guard, false).unwrap();
            let rev = 2_u64;
            let row = serde_json::json!({ "schema": 2, "revision": rev, "projects": &projects,
                "sha256": hash(&serde_json::to_vec(&(rev, &projects)).unwrap()) });
            let mut line = serde_json::to_vec(&row).unwrap();
            line.push(b'\n');
            journal::replace_and_archive(&registry, &line).unwrap();
        }
        assert_eq!(f.read().registration_id, saved.registration_id);
        assert_eq!(f.read().version, saved.version);
        remove_registration(
            f.dir.path(),
            &f.store,
            &f.project.id,
            &saved.registration_id,
            &saved.version,
            true,
        )
        .unwrap();
        assert_eq!(f.store.list().unwrap(), vec![sibling]);
    }

    #[test]
    fn removing_from_pretty_legacy_registry_preserves_the_remaining_identity_and_directory() {
        let f = Fixture::new();
        let sibling = f.dir.path().join("sibling");
        fs::create_dir(&sibling).unwrap();
        let other = f.store.add(sibling.to_str().unwrap()).unwrap();
        let all = f.store.list().unwrap();
        let registry = f.dir.path().join(REGISTRY);
        {
            let _guard = journal::lock(&journal::companion(&registry, ".lock"), false).unwrap();
            fs::write(
                &registry,
                serde_json::to_vec_pretty(&serde_json::json!({ "schema": 1, "projects": all }))
                    .unwrap(),
            )
            .unwrap();
        }
        let before = read(f.dir.path(), &f.store, &other.id).unwrap();
        let chosen = f.read();
        remove_registration(
            f.dir.path(),
            &f.store,
            &f.project.id,
            &chosen.registration_id,
            &chosen.version,
            true,
        )
        .unwrap();
        assert_eq!(f.store.list().unwrap(), vec![other.clone()]);
        assert_eq!(
            read(f.dir.path(), &f.store, &other.id).unwrap().version,
            before.version
        );
        assert!(Path::new(&f.project.path).is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn windows_plain_and_verbatim_drive_and_unc_share_only_the_directory_comparison() {
        assert_eq!(
            comparison_path(Path::new(r"\\?\UNC\sample\share\project")),
            comparison_path(Path::new(r"\\sample\share\project"))
        );
        assert_ne!(
            comparison_path(Path::new(r"\\?\UNC\sample\share\project")),
            comparison_path(Path::new(r"\\sample\other\project"))
        );
        let f = Fixture::new();
        let canonical = Path::new(&f.project.path);
        let plain = comparison_path(canonical).into_owned();
        let legacy = Project {
            id: plain.to_str().unwrap().into(),
            name: f.project.name.clone(),
            path: plain.to_str().unwrap().into(),
        };
        check_legacy_execution_registration(f.dir.path(), &f.store, legacy, canonical);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_aliases_compare_against_the_same_canonical_checkout() {
        assert_eq!(
            comparison_path(Path::new("/var/sample")),
            comparison_path(Path::new("/private/var/sample"))
        );
        assert_eq!(
            comparison_path(Path::new("/tmp/sample")),
            comparison_path(Path::new("/private/tmp/sample"))
        );
        assert_ne!(
            comparison_path(Path::new("/tmp/sample")),
            comparison_path(Path::new("/private/tmp/other"))
        );
        let temp = tempfile::Builder::new()
            .prefix("project-registration-")
            .tempdir_in("/tmp")
            .unwrap();
        let registry = temp.path().join(REGISTRY);
        let legacy_path = temp.path().join("sample");
        fs::create_dir(&legacy_path).unwrap();
        let canonical = fs::canonicalize(&legacy_path).unwrap();
        let legacy = Project {
            id: legacy_path.to_str().unwrap().into(),
            name: "sample".into(),
            path: legacy_path.to_str().unwrap().into(),
        };
        let store = ProjectStore::default();
        store.configure(registry).unwrap();
        check_legacy_execution_registration(temp.path(), &store, legacy, &canonical);
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn check_legacy_execution_registration(
        root: &Path,
        store: &ProjectStore,
        legacy: Project,
        canonical: &Path,
    ) {
        let canonical_id = canonical.to_str().unwrap();
        assert_ne!(legacy.id, canonical_id);
        let registry = root.join(REGISTRY);
        let write_rows = |rows: &[Project]| {
            let _lock = journal::lock(&journal::companion(&registry, ".lock"), true).unwrap();
            let json = serde_json::json!({ "schema": 1, "projects": rows });
            fs::write(&registry, serde_json::to_vec(&json).unwrap()).unwrap();
        };
        write_rows(std::slice::from_ref(&legacy));
        for previous in [None, Some(legacy.id.as_str()), Some(canonical_id)] {
            let selected = registered_execution_project(store, canonical, previous).unwrap();
            assert_eq!(selected, legacy);
        }
        assert_eq!(
            registered_execution_project(store, Path::new(&legacy.path), None).unwrap(),
            legacy
        );
        assert!(registered_execution_project(store, canonical, root.to_str()).is_err());
        let snapshot = read_execution_context(root, store, canonical_id, canonical).unwrap();
        assert_eq!(snapshot.project_id, legacy.id);
        assert_eq!(snapshot.project_path, canonical);

        let duplicate = Project {
            id: canonical_id.into(),
            path: canonical_id.into(),
            name: legacy.name.clone(),
        };
        write_rows(&[legacy, duplicate]);
        assert!(
            registered_execution_project(store, canonical, Some(canonical_id))
                .unwrap_err()
                .contains("多条登记")
        );
        assert!(read_execution_context(root, store, canonical_id, canonical).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn directory_symlink_outside_project_refuses_save_and_workflow_read() {
        let f = Fixture::new();
        let path = Path::new(&f.project.path);
        let v = f.save(&f.read().version, draft()).unwrap().version;
        fs::rename(path.join("docs"), path.join("old-docs")).unwrap();
        std::os::unix::fs::symlink(f.dir.path(), path.join("docs")).unwrap();
        assert!(f.save(&v, draft()).is_err());
        assert!(read_execution_context(f.dir.path(), &f.store, &f.project.id, path).is_err());
    }
}
