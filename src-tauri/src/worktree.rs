use crate::projects::ProjectStore;
use crate::sessions::SessionManager;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::Manager;

const MAX_TASK_ID: usize = 80;
const MAX_MESSAGE: usize = 2_000;
const MAX_ANNOTATION: usize = 4_000;
const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_DIFF_LINES: usize = 50_000;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const NETWORK_COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
static METADATA_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub id: String,
    pub project_id: String,
    pub project_path: String,
    pub path: String,
    pub branch: String,
    pub base_sha: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeAnnotation {
    pub file_path: String,
    pub line: u32,
    pub side: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeReview {
    pub worktree: WorktreeInfo,
    pub files: Vec<DiffFile>,
    pub untracked_files: Vec<String>,
    pub annotations: Vec<WorktreeAnnotation>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachedWorktree {
    pub id: String,
    pub path: String,
    pub branch: String,
}

#[derive(Debug, Clone)]
struct Entry {
    info: WorktreeInfo,
    task_key: String,
}

#[derive(Default)]
pub struct WorktreeManager {
    base_dir: Mutex<Option<PathBuf>>,
    entries: Mutex<HashMap<String, Entry>>,
    annotations: Mutex<HashMap<String, Vec<WorktreeAnnotation>>>,
    writer_leases: Mutex<HashMap<String, String>>,
}

impl WorktreeManager {
    pub fn configure(&self, base_dir: PathBuf) -> Result<(), String> {
        let parent = base_dir
            .parent()
            .ok_or_else(|| "Worktree 数据目录无效".to_string())?;
        if !parent.is_dir() {
            return Err("Worktree 数据目录父目录必须已经存在".to_string());
        }
        let mut configured = self
            .base_dir
            .lock()
            .map_err(|_| "Worktree 配置暂时不可用".to_string())?;
        if configured.is_some() {
            return Err("Worktree 数据目录已经绑定".to_string());
        }
        *configured = Some(base_dir);
        Ok(())
    }

    fn base_dir(&self) -> Result<PathBuf, String> {
        self.base_dir
            .lock()
            .map_err(|_| "Worktree 配置暂时不可用".to_string())?
            .clone()
            .ok_or_else(|| "Worktree 数据目录尚未配置".to_string())
    }

    fn entry(&self, id: &str) -> Result<Entry, String> {
        self.entries
            .lock()
            .map_err(|_| "Worktree 状态暂时不可用".to_string())?
            .get(id)
            .cloned()
            .ok_or_else(|| "Worktree 不存在，请先创建或重新读取".to_string())
    }

    fn insert(&self, entry: Entry) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|_| "Worktree 状态暂时不可用".to_string())?
            .insert(entry.info.id.clone(), entry);
        Ok(())
    }

    fn annotations(&self, id: &str) -> Result<Vec<WorktreeAnnotation>, String> {
        Ok(self
            .annotations
            .lock()
            .map_err(|_| "Worktree 批注暂时不可用".to_string())?
            .get(id)
            .cloned()
            .unwrap_or_default())
    }

    fn add_annotation(
        &self,
        id: &str,
        annotation: WorktreeAnnotation,
    ) -> Result<Vec<WorktreeAnnotation>, String> {
        let mut annotations = self
            .annotations
            .lock()
            .map_err(|_| "Worktree 批注暂时不可用".to_string())?;
        let list = annotations.entry(id.to_string()).or_default();
        if !list.contains(&annotation) {
            if list.len() >= 200 {
                return Err("批注数量已达到上限，请先处理已有批注".to_string());
            }
            list.push(annotation);
        }
        Ok(list.clone())
    }

    fn remove_annotation(
        &self,
        id: &str,
        annotation: &WorktreeAnnotation,
    ) -> Result<Vec<WorktreeAnnotation>, String> {
        let mut annotations = self
            .annotations
            .lock()
            .map_err(|_| "Worktree 批注暂时不可用".to_string())?;
        let list = annotations
            .get_mut(id)
            .ok_or_else(|| "找不到这条 Worktree 批注".to_string())?;
        let Some(index) = list.iter().position(|item| item == annotation) else {
            return Err("找不到这条 Worktree 批注".to_string());
        };
        list.remove(index);
        Ok(list.clone())
    }

    fn claim_writer(
        &self,
        worktree_id: &str,
        session_id: &str,
        sessions: &SessionManager,
    ) -> Result<(), String> {
        sessions.session_info(session_id)?;
        if self.entry(worktree_id)?.info.status == "archived" {
            return Err("该 Worktree 已归档，保留目录和分支但不可继续写入".to_string());
        }
        let mut leases = self
            .writer_leases
            .lock()
            .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?;
        if let Some(owner) = leases.get(worktree_id)
            && owner != session_id
            && sessions.session_info(owner).is_ok()
        {
            return Err("该 Worktree 已由另一个运行会话持有唯一编码写者".to_string());
        }
        leases.insert(worktree_id.to_string(), session_id.to_string());
        drop(leases);
        let entry = self.entry(worktree_id)?;
        persist_metadata(
            self,
            &entry.info,
            self.annotations(worktree_id)?,
            &entry.task_key,
        )?;
        Ok(())
    }

    fn require_writer(
        &self,
        worktree_id: &str,
        session_id: &str,
        sessions: &SessionManager,
    ) -> Result<(), String> {
        sessions.session_info(session_id)?;
        if self.entry(worktree_id)?.info.status == "archived" {
            return Err("该 Worktree 已归档，保留目录和分支但不可继续写入".to_string());
        }
        let leases = self
            .writer_leases
            .lock()
            .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?;
        if leases
            .get(worktree_id)
            .is_some_and(|owner| owner == session_id)
        {
            Ok(())
        } else {
            Err("当前会话没有该 Worktree 的编码写者租约".to_string())
        }
    }

    fn transfer_writer(
        &self,
        worktree_id: &str,
        from_session_id: &str,
        to_session_id: &str,
        sessions: &SessionManager,
    ) -> Result<(), String> {
        if from_session_id == to_session_id {
            return self.require_writer(worktree_id, from_session_id, sessions);
        }
        sessions.session_info(to_session_id)?;
        self.require_writer(worktree_id, from_session_id, sessions)?;
        {
            let mut leases = self
                .writer_leases
                .lock()
                .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?;
            if leases.get(worktree_id).map(String::as_str) != Some(from_session_id) {
                return Err("Worktree 写者租约已变化，拒绝移交".to_string());
            }
            leases.insert(worktree_id.to_string(), to_session_id.to_string());
        }
        let entry = self.entry(worktree_id)?;
        if let Err(error) = persist_metadata(
            self,
            &entry.info,
            self.annotations(worktree_id)?,
            &entry.task_key,
        ) {
            if let Ok(mut leases) = self.writer_leases.lock()
                && leases.get(worktree_id).map(String::as_str) == Some(to_session_id)
            {
                leases.insert(worktree_id.to_string(), from_session_id.to_string());
            }
            return Err(error);
        }
        Ok(())
    }

    fn restore_writer_after_failed_handoff(
        &self,
        worktree_id: &str,
        from_session_id: &str,
        to_session_id: &str,
    ) -> Result<(), String> {
        {
            let mut leases = self
                .writer_leases
                .lock()
                .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?;
            if leases.get(worktree_id).map(String::as_str) != Some(to_session_id) {
                return Err("Worktree 写者租约已变化，无法撤销未送达的接力".to_string());
            }
            leases.insert(worktree_id.to_string(), from_session_id.to_string());
        }
        let entry = self.entry(worktree_id)?;
        persist_metadata(
            self,
            &entry.info,
            self.annotations(worktree_id)?,
            &entry.task_key,
        )
    }

    fn metadata_path(&self, project_id: &str, task_id: &str) -> Result<PathBuf, String> {
        let root = self.base_dir()?;
        let mut digest = Sha256::new();
        digest.update(project_id.as_bytes());
        Ok(root
            .join(format!("{:x}", digest.finalize()))
            .join(format!("{task_id}.json")))
    }

    pub fn launch_path(&self, worktree_id: &str, project_path: &str) -> Result<PathBuf, String> {
        let entry = self.entry(worktree_id)?;
        if entry.info.status == "archived" {
            return Err("该 Worktree 已归档，不能启动新的 Handoff 会话".to_string());
        }
        let project = PathBuf::from(project_path)
            .canonicalize()
            .map_err(|_| "项目路径不存在，拒绝启动 Worktree 会话".to_string())?;
        if entry.info.project_path != project.display().to_string() {
            return Err("Worktree 不属于当前已登记项目".to_string());
        }
        managed_worktree_path(self, &project, &entry.info.path)
            .map_err(|_| "Worktree 路径校验失败，拒绝启动会话".to_string())
    }

    /// Validate a daemon session's persisted worktree before re-attaching after
    /// a desktop restart. This never launches or creates a worktree.
    pub(crate) fn reattach_path(
        &self,
        worktree_id: &str,
        project_path: &str,
    ) -> Result<PathBuf, String> {
        validate_token(worktree_id, "Worktree 标识")?;
        let root = PathBuf::from(project_path)
            .canonicalize()
            .map_err(|_| "项目路径不存在，拒绝重附着 Worktree 会话".to_string())?;
        let metadata_root = canonical_worktree_base(self)?;
        let mut project_ids = vec![root.display().to_string()];
        let stripped = crate::sessions::strip_windows_verbatim(&root)
            .display()
            .to_string();
        if !project_ids.contains(&stripped) {
            project_ids.push(stripped);
        }
        let mut metadata_dirs = Vec::new();
        for project_id in &project_ids {
            let mut digest = Sha256::new();
            digest.update(project_id.as_bytes());
            let directory = metadata_root.join(format!("{:x}", digest.finalize()));
            if !metadata_dirs.contains(&directory) {
                metadata_dirs.push(directory);
            }
        }

        let mut matched = None;
        let mut invalid = false;
        for directory in metadata_dirs {
            let directory_metadata = match fs::symlink_metadata(&directory) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err("无法读取 Worktree 元数据目录".to_string()),
            };
            if is_link_or_reparse(&directory_metadata) || !directory_metadata.file_type().is_dir() {
                return Err("Worktree 元数据目录不能是链接或非目录".to_string());
            }
            let entries =
                fs::read_dir(&directory).map_err(|_| "无法读取 Worktree 元数据目录".to_string())?;
            for entry in entries {
                let path = entry
                    .map_err(|_| "无法读取 Worktree 元数据目录".to_string())?
                    .path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                    continue;
                }
                let file_metadata = fs::symlink_metadata(&path)
                    .map_err(|_| "无法读取 Worktree 元数据文件".to_string())?;
                if is_link_or_reparse(&file_metadata) || !file_metadata.file_type().is_file() {
                    return Err("Worktree 元数据必须是普通文件，不能是链接".to_string());
                }
                if file_metadata.len() > 256 * 1024 {
                    invalid = true;
                    continue;
                }
                let Ok(bytes) = fs::read(&path) else {
                    invalid = true;
                    continue;
                };
                if bytes.len() > 256 * 1024 {
                    invalid = true;
                    continue;
                }
                let Ok(metadata) = serde_json::from_slice::<WorktreeMetadata>(&bytes) else {
                    invalid = true;
                    continue;
                };
                if metadata.info.id != worktree_id {
                    continue;
                }
                if matched.is_some() {
                    return Err("存在重复的 Worktree 元数据，拒绝自动重附着".to_string());
                }
                if !project_ids.contains(&metadata.info.project_id)
                    || !project_ids.contains(&metadata.info.project_path)
                    || metadata.info.status == "archived"
                {
                    return Err("Worktree 元数据不属于当前项目或已归档，拒绝重附着会话".to_string());
                }
                validate_managed_worktree_components(self, &root, &metadata.info.path)?;
                let expected_path = PathBuf::from(&metadata.info.path)
                    .canonicalize()
                    .map_err(|_| "Worktree 路径不存在".to_string())?;
                let actual = managed_worktree_path(self, &root, &metadata.info.path)
                    .map_err(|_| "Worktree 路径校验失败，拒绝重附着会话".to_string())?;
                if actual != expected_path {
                    return Err("Worktree 路径身份不一致，拒绝重附着会话".to_string());
                }
                let listed = run_command("git", &root, &["worktree", "list", "--porcelain"])?;
                let registered = listed
                    .lines()
                    .filter_map(|line| line.strip_prefix("worktree "))
                    .filter_map(|path| PathBuf::from(path).canonicalize().ok())
                    .any(|path| path == actual);
                if !registered {
                    return Err("目标目录不是当前项目已登记的 Git Worktree".to_string());
                }
                let branch = run_command("git", &actual, &["branch", "--show-current"])?
                    .trim()
                    .to_string();
                if branch != metadata.info.branch {
                    return Err("Worktree 分支与登记身份不一致".to_string());
                }
                matched = Some(actual);
            }
        }
        if invalid {
            return Err("Worktree 元数据损坏，拒绝自动重附着".to_string());
        }
        matched.ok_or_else(|| "未找到已登记的 Worktree，拒绝重附着会话".to_string())
    }
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn validate_directory_chain_no_links(path: &Path, label: &str) -> Result<(), String> {
    let normalized = crate::sessions::strip_windows_verbatim(path);
    if !normalized.is_absolute()
        || normalized.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        return Err(format!("{label}路径无效"));
    }
    for ancestor in normalized.ancestors() {
        let metadata =
            fs::symlink_metadata(ancestor).map_err(|_| format!("{label}不存在或无法访问"))?;
        if is_link_or_reparse(&metadata) {
            return Err(format!("{label}路径不能包含符号链接或重解析点"));
        }
        if !metadata.file_type().is_dir() {
            return Err(format!("{label}必须是目录"));
        }
    }
    Ok(())
}

fn canonical_worktree_base(manager: &WorktreeManager) -> Result<PathBuf, String> {
    let raw = manager.base_dir()?;
    validate_directory_chain_no_links(&raw, "Worktree 数据目录")?;
    let canonical = raw
        .canonicalize()
        .map_err(|_| "Worktree 数据目录不可用".to_string())?;
    validate_directory_chain_no_links(&canonical, "Worktree 数据目录")?;
    Ok(canonical)
}

fn validate_managed_worktree_components(
    manager: &WorktreeManager,
    project_root: &Path,
    raw_path: &str,
) -> Result<(), String> {
    let raw = PathBuf::from(raw_path);
    if raw_path.trim().is_empty() || raw_path.contains('\0') || !raw.is_absolute() {
        return Err("Worktree 路径必须是绝对路径".to_string());
    }
    validate_directory_chain_no_links(&raw, "Worktree 路径")?;
    let canonical_base = canonical_worktree_base(manager)?;
    let canonical_root = project_root
        .canonicalize()
        .map_err(|_| "项目路径不存在".to_string())?;
    let canonical = raw
        .canonicalize()
        .map_err(|_| "Worktree 路径不存在或无法访问".to_string())?;
    if canonical == canonical_base
        || canonical == canonical_root
        || (!canonical.starts_with(&canonical_base) && !canonical.starts_with(&canonical_root))
    {
        return Err("Worktree 路径不在受管目录内，拒绝重附着会话".to_string());
    }
    Ok(())
}

fn validate_token(value: &str, label: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_TASK_ID {
        return Err(format!("{label}为空或超过长度上限"));
    }
    if !trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err(format!("{label}只能包含字母、数字、连字符、下划线和点"));
    }
    Ok(())
}

fn validate_message(value: &str, label: &str, limit: usize) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() || value.len() > limit || value.contains('\0') {
        return Err(format!("{label}为空、过长或包含非法字符"));
    }
    Ok(value.to_string())
}

fn validate_relative_path(value: &str) -> Result<String, String> {
    let value = value.trim().replace('\\', "/");
    let bytes = value.as_bytes();
    let has_windows_drive_prefix =
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\0')
        || has_windows_drive_prefix
    {
        return Err("文件路径必须是 Worktree 内的相对路径".to_string());
    }
    let path = Path::new(&value);
    if path.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::RootDir
        )
    }) {
        return Err("文件路径不能跳出 Worktree".to_string());
    }
    Ok(value)
}

fn worktree_id(project_id: &str, task_id: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(project_id.as_bytes());
    digest.update([0]);
    digest.update(task_id.as_bytes());
    format!("wt-{:x}", digest.finalize())[..19].to_string()
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorktreeMetadata {
    info: WorktreeInfo,
    annotations: Vec<WorktreeAnnotation>,
    #[serde(default)]
    writer_session_id: Option<String>,
}

fn run_command(program: &str, cwd: &Path, args: &[&str]) -> Result<String, String> {
    run_command_timeout(program, cwd, args, COMMAND_TIMEOUT)
}

fn run_command_timeout(
    program: &str,
    cwd: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    let output = output_with_timeout(program, args, cwd, timeout)?;
    bounded_output(&output, program, args)
}

fn run_command_owned(program: &str, cwd: &Path, args: &[String]) -> Result<String, String> {
    run_command_owned_timeout(program, cwd, args, COMMAND_TIMEOUT)
}

fn run_command_owned_timeout(
    program: &str,
    cwd: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<String, String> {
    let output = output_with_timeout(program, args, cwd, timeout)?;
    bounded_output(&output, program, &[])
}

fn timeout_label(timeout: Duration) -> String {
    if timeout.as_millis() < 1000 {
        format!("{} 毫秒", timeout.as_millis())
    } else {
        format!("{} 秒", timeout.as_secs())
    }
}

fn output_with_timeout(
    program: &str,
    args: &[impl AsRef<OsStr>],
    cwd: &Path,
    timeout: Duration,
) -> Result<Output, String> {
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group so a timeout can kill the whole tree (git spawns
        // helpers such as git-remote-https and ssh).
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 {program}：{error}"))?;
    #[cfg(windows)]
    let job = {
        use std::os::windows::io::AsRawHandle;
        match crate::sessions::WinJob::attach(child.as_raw_handle()) {
            Ok(job) => Some(job),
            Err(error) => {
                eprintln!("AgentTerm 无法把 {program} 加入 Windows Job：{error}");
                None
            }
        }
    };
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stdout_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    #[cfg(unix)]
                    crate::sessions::kill_process_group(Some(child.id() as libc::pid_t));
                    #[cfg(windows)]
                    if let Some(job) = job.as_ref() {
                        job.terminate();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    // Do not join the pipe readers here: a grandchild that
                    // inherited the handles could keep them open forever.
                    return Err(format!(
                        "{program} 执行超时（{}），已终止；请检查网络、凭据或仓库状态后重试",
                        timeout_label(timeout)
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                #[cfg(unix)]
                crate::sessions::kill_process_group(Some(child.id() as libc::pid_t));
                #[cfg(windows)]
                if let Some(job) = job.as_ref() {
                    job.terminate();
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待 {program} 结束失败：{error}"));
            }
        }
    };
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn bounded_output(output: &Output, program: &str, args: &[&str]) -> Result<String, String> {
    let mut bytes = output.stdout.clone();
    if !output.status.success() {
        bytes.extend_from_slice(&output.stderr);
        let detail = String::from_utf8_lossy(&bytes);
        let command = if args.is_empty() {
            program.to_string()
        } else {
            format!("{program} {}", args.join(" "))
        };
        return Err(format!("{command} 执行失败：{}", trim_output(&detail)));
    }
    if bytes.len() > MAX_OUTPUT {
        return Err("Git 输出超过上限，已拒绝继续处理".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "Git 输出不是有效 UTF-8".to_string())
}

fn trim_output(value: &str) -> String {
    let value = value.trim();
    value.chars().take(1_000).collect()
}

fn project_root(projects: &ProjectStore, project_id: &str) -> Result<PathBuf, String> {
    let project = projects
        .list()?
        .into_iter()
        .find(|project| project.id == project_id)
        .ok_or_else(|| "项目未登记，请先选择已有项目".to_string())?;
    let root = crate::projects::normalize_project_dir(&project.path)?;
    if !root.join(".git").exists() {
        return Err("项目必须是 Git 工作区".to_string());
    }
    Ok(root)
}

fn registered_worktree_path(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("项目路径不存在：{error}"))?;
    let candidate = PathBuf::from(raw.trim());
    if raw.trim().is_empty() || raw.contains('\0') || !candidate.is_absolute() {
        return Err("Worktree 路径必须是项目内绝对路径".to_string());
    }
    let canonical = candidate
        .canonicalize()
        .map_err(|_| "Worktree 路径不存在或无法访问".to_string())?;
    if canonical == canonical_root
        || !canonical.starts_with(&canonical_root)
        || !canonical.is_dir()
        || !canonical.join(".git").exists()
    {
        return Err("Worktree 路径必须是项目内无符号链接的独立工作树".to_string());
    }
    let raw_root = candidate
        .ancestors()
        .find(|path| {
            path.canonicalize()
                .is_ok_and(|resolved| resolved == canonical_root)
        })
        .ok_or_else(|| "Worktree 路径无法映射到项目目录".to_string())?;
    let relative = candidate
        .strip_prefix(raw_root)
        .map_err(|_| "Worktree 路径无法映射到项目目录".to_string())?;
    let mut current = raw_root.to_path_buf();
    for component in relative.components() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err("Worktree 相对子路径包含非法路径段".to_string());
        }
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current)
            .map_err(|_| "Worktree 路径不存在或无法访问".to_string())?;
        if is_link_or_reparse(&metadata) {
            return Err("Worktree 相对子路径不能包含符号链接或重解析点".to_string());
        }
    }
    let listed = run_command("git", &canonical_root, &["worktree", "list", "--porcelain"])?;
    let registered = listed
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .filter_map(|path| PathBuf::from(path).canonicalize().ok())
        .any(|path| path == canonical);
    if !registered {
        return Err("目标目录不是当前项目已登记的 Git Worktree".to_string());
    }
    Ok(canonical)
}

fn managed_worktree_path(
    manager: &WorktreeManager,
    project_root: &Path,
    raw: &str,
) -> Result<PathBuf, String> {
    let path = PathBuf::from(raw);
    if raw.trim().is_empty() || raw.contains('\0') || !path.is_absolute() {
        return Err("Worktree 路径必须是绝对路径".to_string());
    }
    validate_directory_chain_no_links(&path, "Worktree 路径")?;
    let canonical = path
        .canonicalize()
        .map_err(|_| "Worktree 路径不存在".to_string())?;
    let canonical_base = canonical_worktree_base(manager)?;
    if canonical != canonical_base
        && canonical.starts_with(&canonical_base)
        && canonical.join(".git").exists()
    {
        return Ok(canonical);
    }
    registered_worktree_path(project_root, raw)
}

fn status(root: &Path) -> Result<String, String> {
    run_command("git", root, &["status", "--porcelain=v1", "--branch"])
}

fn status_label(root: &Path) -> Result<String, String> {
    let output = status(root)?;
    if output.lines().skip(1).any(|line| !line.trim().is_empty()) {
        Ok("modified".to_string())
    } else {
        Ok("clean".to_string())
    }
}

fn entry_info(
    project_id: &str,
    root: &Path,
    path: PathBuf,
    task_id: &str,
    base_sha: String,
) -> Result<WorktreeInfo, String> {
    let id = worktree_id(project_id, task_id);
    let branch = format!("agent/{task_id}");
    Ok(WorktreeInfo {
        id,
        project_id: project_id.to_string(),
        project_path: root.display().to_string(),
        path: path.display().to_string(),
        branch,
        base_sha,
        status: status_label(&path)?,
    })
}

fn info_from_existing(
    manager: &WorktreeManager,
    projects: &ProjectStore,
    project_id: &str,
    task_id: &str,
) -> Result<Option<(WorktreeInfo, WorktreeMetadata)>, String> {
    let root = project_root(projects, project_id)?;
    let metadata_path = manager.metadata_path(project_id, task_id)?;
    if !metadata_path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&metadata_path)
        .map_err(|error| format!("无法读取 Worktree 元数据：{error}"))?;
    if bytes.len() > 256 * 1024 {
        return Err("Worktree 元数据超过上限".to_string());
    }
    let metadata: WorktreeMetadata = serde_json::from_slice(&bytes)
        .map_err(|_| "Worktree 元数据损坏，拒绝自动接管".to_string())?;
    let archived = metadata.info.status == "archived";
    let expected_id = worktree_id(project_id, task_id);
    let path = managed_worktree_path(manager, &root, &metadata.info.path)
        .map_err(|_| "已登记 Worktree 路径校验失败".to_string())?;
    if metadata.info.id != expected_id
        || metadata.info.project_id != project_id
        || metadata.info.project_path != root.display().to_string()
    {
        return Err("Worktree 元数据身份或路径校验失败".to_string());
    }
    let branch = run_command("git", &path, &["branch", "--show-current"])?
        .trim()
        .to_string();
    if branch != metadata.info.branch {
        return Err("Worktree 分支与登记身份不一致".to_string());
    }
    let mut info = metadata.info.clone();
    if !archived {
        info.status = status_label(&path)?;
    }
    Ok(Some((info, metadata)))
}

fn persist_metadata(
    manager: &WorktreeManager,
    info: &WorktreeInfo,
    annotations: Vec<WorktreeAnnotation>,
    task_id: &str,
) -> Result<(), String> {
    let path = manager.metadata_path(&info.project_id, task_id)?;
    let parent = path
        .parent()
        .ok_or_else(|| "Worktree 元数据目录无效".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("无法准备 Worktree 元数据目录：{error}"))?;
    let bytes = serde_json::to_vec(&WorktreeMetadata {
        info: info.clone(),
        annotations,
        writer_session_id: manager
            .writer_leases
            .lock()
            .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?
            .get(&info.id)
            .cloned(),
    })
    .map_err(|_| "无法编码 Worktree 元数据".to_string())?;
    if bytes.len() > 256 * 1024 {
        return Err("Worktree 元数据超过上限".to_string());
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| "Worktree 元数据文件名无效".to_string())?
        .to_string_lossy();
    let mut temporary = None;
    for _ in 0..8 {
        let sequence = METADATA_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{file_name}.{}.{}.pending",
            std::process::id(),
            sequence
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("无法创建 Worktree 临时元数据：{error}")),
        }
    }
    let (temporary_path, mut file) =
        temporary.ok_or_else(|| "无法创建唯一的 Worktree 临时元数据".to_string())?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        replace_metadata_file(&temporary_path, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result.map_err(|error| format!("无法安装 Worktree 元数据：{error}"))
}

#[cfg(unix)]
fn replace_metadata_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(temporary, destination)?;
    let parent = destination
        .parent()
        .ok_or_else(|| std::io::Error::other("Worktree 元数据目录无效"))?;
    // The rename is visible already. Report durability loss without retrying the write.
    if let Err(error) = fs::File::open(parent).and_then(|directory| directory.sync_all()) {
        eprintln!("AgentTerm Worktree metadata directory sync failed: {error}");
    }
    Ok(())
}

#[cfg(windows)]
fn replace_metadata_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_WRITE_THROUGH,
        ReplaceFileW,
    };

    let from: Vec<u16> = temporary
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = if destination.exists() {
        unsafe {
            ReplaceFileW(
                to.as_ptr(),
                from.as_ptr(),
                std::ptr::null(),
                REPLACEFILE_WRITE_THROUGH,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        }
    } else {
        unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn parse_number(value: &str) -> Option<u32> {
    value.split(',').next()?.parse().ok()
}

pub fn parse_diff(input: &str) -> Result<Vec<DiffFile>, String> {
    let mut files = Vec::new();
    let mut current: Option<DiffFile> = None;
    let mut hunk: Option<DiffHunk> = None;
    let mut old_line = 0u32;
    let mut new_line = 0u32;
    let mut line_count = 0usize;

    let flush_hunk = |current: &mut Option<DiffFile>, hunk: &mut Option<DiffHunk>| {
        if let (Some(file), Some(value)) = (current.as_mut(), hunk.take()) {
            file.hunks.push(value);
        }
    };
    let flush_file =
        |files: &mut Vec<DiffFile>, current: &mut Option<DiffFile>, hunk: &mut Option<DiffHunk>| {
            flush_hunk(current, hunk);
            if let Some(file) = current.take() {
                files.push(file);
            }
        };

    for line in input.lines() {
        line_count += 1;
        if line_count > MAX_DIFF_LINES {
            return Err("Diff 行数超过上限".to_string());
        }
        if let Some(raw) = line.strip_prefix("diff --git a/") {
            flush_file(&mut files, &mut current, &mut hunk);
            let path = raw
                .split_once(" b/")
                .map(|(_, path)| path.to_string())
                .unwrap_or_else(|| raw.to_string());
            current = Some(DiffFile {
                path,
                hunks: Vec::new(),
            });
            continue;
        }
        if let Some(raw) = line.strip_prefix("@@ ") {
            flush_hunk(&mut current, &mut hunk);
            let mut parts = raw.split_whitespace();
            let old = parts.next().and_then(|value| value.strip_prefix('-'));
            let new = parts.next().and_then(|value| value.strip_prefix('+'));
            old_line = old.and_then(parse_number).unwrap_or(0);
            new_line = new.and_then(parse_number).unwrap_or(0);
            hunk = Some(DiffHunk {
                header: format!("@@ {raw}"),
                lines: Vec::new(),
            });
            continue;
        }
        let Some(active) = hunk.as_mut() else {
            continue;
        };
        let (kind, old, new) = match line.as_bytes().first().copied() {
            Some(b'+') if !line.starts_with("+++") => {
                let value = ("add".to_string(), None, Some(new_line));
                new_line = new_line.saturating_add(1);
                value
            }
            Some(b'-') if !line.starts_with("---") => {
                let value = ("del".to_string(), Some(old_line), None);
                old_line = old_line.saturating_add(1);
                value
            }
            Some(b' ') => {
                let value = ("context".to_string(), Some(old_line), Some(new_line));
                old_line = old_line.saturating_add(1);
                new_line = new_line.saturating_add(1);
                value
            }
            Some(b'\\') => ("meta".to_string(), None, None),
            _ => continue,
        };
        active.lines.push(DiffLine {
            kind,
            old_line: old,
            new_line: new,
            text: line.get(1..).unwrap_or(line).to_string(),
        });
    }
    flush_file(&mut files, &mut current, &mut hunk);
    if files.len() > MAX_FILES {
        return Err("Diff 文件数超过上限".to_string());
    }
    Ok(files)
}

#[derive(Clone, Copy)]
enum DiffScope {
    Unstaged,
    LoopCheckpoint,
    BranchBase,
}

impl DiffScope {
    fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.unwrap_or("unstaged") {
            "unstaged" => Ok(Self::Unstaged),
            "loopCheckpoint" => Ok(Self::LoopCheckpoint),
            "branchBase" => Ok(Self::BranchBase),
            _ => Err("不支持的 Diff Scope".into()),
        }
    }
}

fn diff(info: &WorktreeInfo, scope: DiffScope) -> Result<Vec<DiffFile>, String> {
    let output = match scope {
        DiffScope::Unstaged => run_command(
            "git",
            Path::new(&info.path),
            &[
                "--no-pager",
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--unified=3",
            ],
        )?,
        DiffScope::LoopCheckpoint => {
            let refs = run_command(
                "git",
                Path::new(&info.path),
                &[
                    "for-each-ref",
                    "--sort=-creatordate",
                    "--format=%(objectname)",
                    "refs/agentterm/checkpoints/",
                ],
            )?;
            let Some(commit) = refs.lines().map(str::trim).find(|line| !line.is_empty()) else {
                return Ok(Vec::new());
            };
            if !valid_commit_sha(commit) {
                return Err("AgentTerm checkpoint ref 指向无效提交".into());
            }
            run_command(
                "git",
                Path::new(&info.path),
                &[
                    "--no-pager",
                    "show",
                    "--format=",
                    "--root",
                    "--no-ext-diff",
                    "--no-color",
                    "--unified=3",
                    commit,
                ],
            )?
        }
        DiffScope::BranchBase => {
            let base = info.base_sha.trim();
            if !valid_commit_sha(base) {
                return Err("Worktree 缺少可验证的 Base SHA".into());
            }
            let range = format!("{base}...HEAD");
            run_command_owned(
                "git",
                Path::new(&info.path),
                &[
                    "--no-pager".into(),
                    "diff".into(),
                    "--no-ext-diff".into(),
                    "--no-color".into(),
                    "--unified=3".into(),
                    range,
                ],
            )?
        }
    };
    parse_diff(&output)
}

fn valid_commit_sha(value: &str) -> bool {
    (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn untracked_files(info: &WorktreeInfo) -> Result<Vec<String>, String> {
    let output = run_command(
        "git",
        Path::new(&info.path),
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?;
    parse_untracked_files(&output)
}

fn parse_untracked_files(output: &str) -> Result<Vec<String>, String> {
    let files = output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(validate_relative_path)
        .collect::<Result<Vec<_>, _>>()?;
    if files.len() > MAX_FILES {
        return Err("未跟踪文件数超过上限".to_string());
    }
    Ok(files)
}

fn review(
    manager: &WorktreeManager,
    entry: &Entry,
    scope: DiffScope,
) -> Result<WorktreeReview, String> {
    Ok(WorktreeReview {
        worktree: entry.info.clone(),
        files: diff(&entry.info, scope)?,
        untracked_files: if matches!(scope, DiffScope::Unstaged) {
            untracked_files(&entry.info)?
        } else {
            Vec::new()
        },
        annotations: manager.annotations(&entry.info.id)?,
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn worktree_open_or_create(
    app: tauri::AppHandle,
    project_id: String,
    task_id: String,
    session_id: String,
    attached_worktree: Option<AttachedWorktree>,
    scope: Option<String>,
) -> Result<WorktreeReview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let projects = app.state::<ProjectStore>();
        let projects = projects.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let info = if let Some(attached) = attached_worktree {
            open_attached_worktree(manager, projects, &project_id, &task_id, &attached)?
        } else {
            create_worktree(manager, projects, &project_id, &task_id)?
        };
        if info.status != "archived" {
            manager.claim_writer(&info.id, &session_id, sessions)?;
        }
        let entry = manager.entry(&info.id)?;
        review(manager, &entry, DiffScope::parse(scope.as_deref())?)
    })
    .await
    .map_err(|error| format!("Worktree 打开中断：{error}"))?
}

fn open_attached_worktree(
    manager: &WorktreeManager,
    projects: &ProjectStore,
    project_id: &str,
    task_key: &str,
    attached: &AttachedWorktree,
) -> Result<WorktreeInfo, String> {
    validate_token(task_key, "任务标识")?;
    validate_token(&attached.id, "Worktree 标识")?;
    if attached.id != task_key {
        return Err("Worktree 标识与任务标识不一致".to_string());
    }
    let root = project_root(projects, project_id)?;
    let path = registered_worktree_path(&root, &attached.path)?;
    let branch = run_command("git", &path, &["branch", "--show-current"])?
        .trim()
        .to_string();
    let expected_branch = validate_message(&attached.branch, "Worktree 分支", 255)?;
    if branch != expected_branch {
        return Err("看板登记的 Worktree 分支与磁盘状态不一致".to_string());
    }
    let base_sha = run_command("git", &path, &["rev-parse", "HEAD"])?
        .trim()
        .to_string();
    let mut info = WorktreeInfo {
        id: worktree_id(project_id, task_key),
        project_id: project_id.to_string(),
        project_path: root.display().to_string(),
        path: path.display().to_string(),
        branch,
        base_sha,
        status: status_label(&path)?,
    };
    let mut annotations = Vec::new();
    let mut writer_session_id = None;
    let metadata_path = manager.metadata_path(project_id, task_key)?;
    if metadata_path.is_file() {
        let bytes = fs::read(&metadata_path)
            .map_err(|error| format!("无法读取 Worktree 元数据：{error}"))?;
        if bytes.len() > 256 * 1024 {
            return Err("Worktree 元数据超过上限".to_string());
        }
        let metadata: WorktreeMetadata = serde_json::from_slice(&bytes)
            .map_err(|_| "Worktree 元数据损坏，拒绝打开".to_string())?;
        if metadata.info.id != info.id
            || metadata.info.project_id != info.project_id
            || metadata.info.project_path != info.project_path
            || metadata.info.path != info.path
            || metadata.info.branch != info.branch
        {
            return Err("Worktree 元数据身份与看板上下文不一致".to_string());
        }
        annotations = metadata.annotations;
        writer_session_id = metadata.writer_session_id;
        if metadata.info.status == "archived" {
            info.status = "archived".to_string();
        }
    }
    if let Some(entry) = manager
        .entries
        .lock()
        .map_err(|_| "Worktree 状态暂时不可用".to_string())?
        .get(&info.id)
        .cloned()
    {
        if entry.info.project_id != info.project_id
            || entry.info.path != info.path
            || entry.info.branch != info.branch
        {
            return Err("已打开的 Worktree 与看板上下文不一致".to_string());
        }
        return Ok(entry.info);
    }
    manager
        .annotations
        .lock()
        .map_err(|_| "Worktree 批注暂时不可用".to_string())?
        .insert(info.id.clone(), annotations);
    if let Some(owner) = writer_session_id {
        manager
            .writer_leases
            .lock()
            .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?
            .insert(info.id.clone(), owner);
    }
    manager.insert(Entry {
        info: info.clone(),
        task_key: task_key.to_string(),
    })?;
    Ok(info)
}

fn create_worktree(
    manager: &WorktreeManager,
    projects: &ProjectStore,
    project_id: &str,
    task_id: &str,
) -> Result<WorktreeInfo, String> {
    validate_token(task_id, "任务标识")?;
    let root = project_root(projects, project_id)?;
    let id = worktree_id(project_id, task_id);
    if let Ok(entry) = manager.entry(&id) {
        return Ok(entry.info);
    }
    if let Some((info, metadata)) = info_from_existing(manager, projects, project_id, task_id)? {
        manager
            .annotations
            .lock()
            .map_err(|_| "Worktree 批注暂时不可用".to_string())?
            .insert(info.id.clone(), metadata.annotations);
        if let Some(owner) = metadata.writer_session_id {
            manager
                .writer_leases
                .lock()
                .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?
                .insert(info.id.clone(), owner);
        }
        manager.insert(Entry {
            info: info.clone(),
            task_key: task_id.to_string(),
        })?;
        return Ok(info);
    }
    let worktree_root = manager.base_dir()?.join(worktree_id(project_id, task_id));
    std::fs::create_dir_all(&worktree_root)
        .map_err(|error| format!("无法准备 Worktree 目录：{error}"))?;
    let path = worktree_root.join(task_id);
    if path.exists() {
        return Err("目标 Worktree 路径已存在，拒绝覆盖".to_string());
    }
    let branch = format!("agent/{task_id}");
    let base_sha = run_command("git", &root, &["rev-parse", "HEAD"])?
        .trim()
        .to_string();
    let path_text = path.display().to_string();
    run_command_owned(
        "git",
        &root,
        &[
            "worktree".into(),
            "add".into(),
            "-b".into(),
            branch,
            path_text,
            base_sha.clone(),
        ],
    )?;
    let info = entry_info(project_id, &root, path, task_id, base_sha)?;
    persist_metadata(manager, &info, Vec::new(), task_id)?;
    manager.insert(Entry {
        info: info.clone(),
        task_key: task_id.to_string(),
    })?;
    Ok(info)
}

pub fn build_handoff(review: &WorktreeReview) -> String {
    let mut output = format!(
        "## Worktree Small Handoff\n- Worktree: `{}`\n- Branch: `{}`\n- Base: `{}`\n- Status: `{}`\n",
        review.worktree.path,
        review.worktree.branch,
        review.worktree.base_sha,
        review.worktree.status
    );
    if review.annotations.is_empty() {
        output.push_str("- 批注：无\n");
    } else {
        output.push_str("\n### 行级批注\n");
        for annotation in &review.annotations {
            output.push_str(&format!(
                "- `{}`:{} ({})：{}\n",
                annotation.file_path, annotation.line, annotation.side, annotation.text
            ));
        }
    }
    output
        .push_str("\n请在当前 Worktree 继续处理上述批注，完成后回报测试结果和新的 commit SHA。\n");
    output
}

#[tauri::command]
pub async fn worktree_create(
    app: tauri::AppHandle,
    project_id: String,
    task_id: String,
    session_id: String,
) -> Result<WorktreeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let projects = app.state::<ProjectStore>();
        let projects = projects.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let info = create_worktree(manager, projects, &project_id, &task_id)?;
        if info.status != "archived" {
            manager.claim_writer(&info.id, &session_id, sessions)?;
        }
        Ok(info)
    })
    .await
    .map_err(|error| format!("Worktree 创建中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_archive(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
) -> Result<WorktreeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let projects = app.state::<ProjectStore>();
        let projects = projects.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let mut entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let root = project_root(projects, &entry.info.project_id)?;
        let path = managed_worktree_path(manager, &root, &entry.info.path)
            .map_err(|_| "Worktree 路径校验失败，拒绝归档".to_string())?;
        status(&path)?;
        entry.info.status = "archived".to_string();
        manager
            .writer_leases
            .lock()
            .map_err(|_| "Worktree 写者租约暂时不可用".to_string())?
            .remove(&worktree_id);
        persist_metadata(
            manager,
            &entry.info,
            manager.annotations(&worktree_id)?,
            &entry.task_key,
        )?;
        manager.insert(entry.clone())?;
        Ok(entry.info)
    })
    .await
    .map_err(|error| format!("Worktree 归档中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_snapshot(
    app: tauri::AppHandle,
    worktree_id: String,
    scope: Option<String>,
) -> Result<WorktreeReview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let entry = manager.entry(&worktree_id)?;
        review(manager, &entry, DiffScope::parse(scope.as_deref())?)
    })
    .await
    .map_err(|error| format!("Worktree 快照中断：{error}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn worktree_add_annotation(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
    file_path: String,
    line: u32,
    side: String,
    text: String,
) -> Result<WorktreeReview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let file_path = validate_relative_path(&file_path)?;
        if line == 0 {
            return Err("批注行号必须大于 0".to_string());
        }
        let side = match side.trim() {
            "old" | "new" => side.trim().to_string(),
            _ => return Err("批注侧只能是 old 或 new".to_string()),
        };
        let text = validate_message(&text, "批注", MAX_ANNOTATION)?;
        manager.add_annotation(
            &worktree_id,
            WorktreeAnnotation {
                file_path,
                line,
                side,
                text,
            },
        )?;
        let annotations = manager.annotations(&worktree_id)?;
        persist_metadata(manager, &entry.info, annotations, &entry.task_key)?;
        review(manager, &entry, DiffScope::Unstaged)
    })
    .await
    .map_err(|error| format!("Worktree 批注中断：{error}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn worktree_remove_annotation(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
    file_path: String,
    line: u32,
    side: String,
    text: String,
) -> Result<WorktreeReview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let annotation = WorktreeAnnotation {
            file_path: validate_relative_path(&file_path)?,
            line,
            side: match side.trim() {
                "old" | "new" => side.trim().to_string(),
                _ => return Err("批注侧只能是 old 或 new".to_string()),
            },
            text: validate_message(&text, "批注", MAX_ANNOTATION)?,
        };
        if annotation.line == 0 {
            return Err("批注行号必须大于 0".to_string());
        }
        let annotations = manager.remove_annotation(&worktree_id, &annotation)?;
        persist_metadata(manager, &entry.info, annotations, &entry.task_key)?;
        review(manager, &entry, DiffScope::Unstaged)
    })
    .await
    .map_err(|error| format!("Worktree 批注中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_commit(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
    message: String,
) -> Result<WorktreeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let mut entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let message = validate_message(&message, "提交说明", MAX_MESSAGE)?;
        run_command("git", Path::new(&entry.info.path), &["add", "--all"])?;
        run_command_owned(
            "git",
            Path::new(&entry.info.path),
            &["commit".into(), "-m".into(), message],
        )?;
        entry.info.status = status_label(Path::new(&entry.info.path))?;
        persist_metadata(
            manager,
            &entry.info,
            manager.annotations(&worktree_id)?,
            &entry.task_key,
        )?;
        manager.insert(entry.clone())?;
        Ok(entry.info)
    })
    .await
    .map_err(|error| format!("Worktree 提交中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_push(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
) -> Result<WorktreeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let mut entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        run_command_owned_timeout(
            "git",
            Path::new(&entry.info.path),
            &[
                "push".into(),
                "--set-upstream".into(),
                "origin".into(),
                entry.info.branch.clone(),
            ],
            NETWORK_COMMAND_TIMEOUT,
        )?;
        entry.info.status = status_label(Path::new(&entry.info.path))?;
        persist_metadata(
            manager,
            &entry.info,
            manager.annotations(&worktree_id)?,
            &entry.task_key,
        )?;
        manager.insert(entry.clone())?;
        Ok(entry.info)
    })
    .await
    .map_err(|error| format!("Worktree 推送中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_create_pr(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
    title: String,
    body: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let title = validate_message(&title, "PR 标题", MAX_MESSAGE)?;
        let body = validate_message(&body, "PR 描述", MAX_OUTPUT.min(60_000))?;
        run_command_owned_timeout(
            "gh",
            Path::new(&entry.info.path),
            &[
                "pr".into(),
                "create".into(),
                "--draft".into(),
                "--head".into(),
                entry.info.branch,
                "--title".into(),
                title,
                "--body".into(),
                body,
            ],
            NETWORK_COMMAND_TIMEOUT,
        )
    })
    .await
    .map_err(|error| format!("创建 PR 中断：{error}"))?
}

#[tauri::command]
pub async fn worktree_handoff(
    app: tauri::AppHandle,
    worktree_id: String,
    session_id: String,
    target_session_id: Option<String>,
    mode: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<WorktreeManager>();
        let manager = manager.inner();
        let sessions = app.state::<SessionManager>();
        let sessions = sessions.inner();
        let entry = manager.entry(&worktree_id)?;
        manager.require_writer(&worktree_id, &session_id, sessions)?;
        let handoff = build_handoff(&review(manager, &entry, DiffScope::Unstaged)?);
        if let Some(target_session_id) = target_session_id
            && target_session_id != session_id
        {
            manager.transfer_writer(&worktree_id, &session_id, &target_session_id, sessions)?;
            if let Err(error) =
                sessions.send_handoff(&app, &target_session_id, &handoff, mode.trim())
            {
                let restore = manager.restore_writer_after_failed_handoff(
                    &worktree_id,
                    &session_id,
                    &target_session_id,
                );
                return match restore {
                    Ok(()) => Err(error),
                    Err(restore_error) => Err(format!(
                        "发送 Small Handoff 失败：{error}；写者租约恢复失败：{restore_error}"
                    )),
                };
            }
        } else {
            sessions.send_handoff(&app, &session_id, &handoff, mode.trim())?;
        }
        Ok(handoff)
    })
    .await
    .map_err(|error| format!("Worktree 交接中断：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::{
        DiffFile, WorktreeAnnotation, WorktreeInfo, WorktreeManager, WorktreeMetadata,
        WorktreeReview, build_handoff, create_worktree, parse_diff, parse_untracked_files,
        persist_metadata, registered_worktree_path, run_command, validate_relative_path,
        validate_token,
    };
    use crate::projects::ProjectStore;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            // Unix 先解析系统临时目录别名；Windows 保留普通绝对路径，避免 \\?\ 前缀传给 git。
            #[cfg(windows)]
            let temp_dir = std::env::temp_dir();
            #[cfg(not(windows))]
            let temp_dir = std::env::temp_dir().canonicalize().unwrap();
            let path = temp_dir.join(format!(
                "agentterm-worktree-{label}-{}-{nonce}-{seq}",
                std::process::id()
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn create_directory_link(link: &std::path::Path, target: &std::path::Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let link_arg = link.display().to_string();
            let target_arg = target.display().to_string();
            let status = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J", &link_arg, &target_arg])
                .status()
                .unwrap();
            assert!(status.success(), "failed to create Windows test junction");
        }
    }

    fn remove_directory_link(link: &std::path::Path) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(link);
        #[cfg(windows)]
        let _ = std::fs::remove_dir(link);
    }

    #[test]
    fn rejects_tokens_and_paths_that_escape_scope() {
        assert!(validate_token("agent-1", "任务").is_ok());
        assert!(validate_token("../oops", "任务").is_err());
        assert!(validate_relative_path("src/main.rs").is_ok());
        assert!(validate_relative_path("../secret").is_err());
        assert!(validate_relative_path("C:/secret").is_err());
    }

    #[test]
    fn attached_worktree_must_be_a_registered_child_of_the_project() {
        let directory = TempDir::new("attached");
        let project = directory.0.join("project");
        let worktree = project.join(".worktrees").join("linked");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(project.join(".worktrees")).unwrap();
        run_command("git", &project, &["init"]).unwrap();
        std::fs::write(project.join("README.md"), "base\n").unwrap();
        run_command("git", &project, &["add", "README.md"]).unwrap();
        run_command(
            "git",
            &project,
            &[
                "-c",
                "user.name=AgentTerm",
                "-c",
                "user.email=agentterm@example.test",
                "commit",
                "-m",
                "base",
            ],
        )
        .unwrap();
        let raw_worktree_path = worktree.display().to_string();
        run_command(
            "git",
            &project,
            &[
                "worktree",
                "add",
                "-b",
                "feature/linked",
                &raw_worktree_path,
                "HEAD",
            ],
        )
        .unwrap();
        let canonical_worktree = worktree.canonicalize().unwrap();

        assert_eq!(
            registered_worktree_path(&project, &raw_worktree_path).unwrap(),
            canonical_worktree
        );
        assert!(registered_worktree_path(&project, "linked").is_err());
        assert!(registered_worktree_path(&project, &project.display().to_string()).is_err());
    }

    #[test]
    fn parses_hunks_and_line_numbers() {
        let diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -2,2 +2,3 @@\n old\n+new\n context\n";
        let files = parse_diff(diff).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src/lib.rs");
        assert_eq!(files[0].hunks[0].lines[1].new_line, Some(3));
        assert_eq!(files[0].hunks[0].lines[1].kind, "add");
    }

    #[test]
    fn lists_untracked_files_from_nul_delimited_git_output() {
        assert_eq!(
            parse_untracked_files("src/new.rs\0docs/new file.md\0").unwrap(),
            vec!["src/new.rs", "docs/new file.md"]
        );
        assert!(parse_untracked_files("../outside\0").is_err());
    }

    #[test]
    fn repeated_metadata_writes_atomically_replace_the_existing_file() {
        let directory = TempDir::new("metadata-repeat");
        let manager = WorktreeManager::default();
        manager.configure(directory.0.join("worktrees")).unwrap();
        let mut info = WorktreeInfo {
            id: "wt-metadata".into(),
            project_id: "project".into(),
            project_path: directory.0.display().to_string(),
            path: directory.0.join("worktree").display().to_string(),
            branch: "agent/review".into(),
            base_sha: "base".into(),
            status: "clean".into(),
        };
        let first = WorktreeAnnotation {
            file_path: "src/lib.rs".into(),
            line: 3,
            side: "new".into(),
            text: "先写入的批注".into(),
        };
        persist_metadata(&manager, &info, vec![first], "review").unwrap();

        info.status = "archived".into();
        let second = WorktreeAnnotation {
            file_path: "src/main.rs".into(),
            line: 8,
            side: "old".into(),
            text: "覆盖后的批注".into(),
        };
        persist_metadata(&manager, &info, vec![second.clone()], "review").unwrap();

        let path = manager.metadata_path("project", "review").unwrap();
        let bytes = std::fs::read(path).unwrap();
        let metadata: WorktreeMetadata = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(metadata.info.status, "archived");
        assert_eq!(metadata.annotations, vec![second]);
    }

    #[test]
    fn saved_annotation_can_be_removed_by_its_full_identity() {
        let manager = WorktreeManager::default();
        let annotation = WorktreeAnnotation {
            file_path: "src/lib.rs".into(),
            line: 3,
            side: "new".into(),
            text: "删除这一条".into(),
        };
        manager.add_annotation("wt-1", annotation.clone()).unwrap();
        assert!(
            manager
                .remove_annotation("wt-1", &annotation)
                .unwrap()
                .is_empty()
        );
        assert!(manager.remove_annotation("wt-1", &annotation).is_err());
    }

    #[test]
    fn handoff_is_bounded_structured_text() {
        let review = WorktreeReview {
            worktree: WorktreeInfo {
                id: "wt-1".into(),
                project_id: "p".into(),
                project_path: "/tmp/p".into(),
                path: "/tmp/p/.agentterm/worktrees/t".into(),
                branch: "agent/t".into(),
                base_sha: "abc".into(),
                status: "modified".into(),
            },
            files: vec![DiffFile {
                path: "src/lib.rs".into(),
                hunks: vec![],
            }],
            untracked_files: vec![],
            annotations: vec![],
        };
        let handoff = build_handoff(&review);
        assert!(handoff.contains("agent/t"));
        assert!(handoff.contains("批注：无"));
    }

    #[test]
    fn timed_out_command_is_killed_and_reports_a_readable_error() {
        let dir = std::env::temp_dir();
        #[cfg(windows)]
        let result = super::run_command_timeout(
            "cmd",
            &dir,
            &["/C", "ping -n 30 127.0.0.1 > nul"],
            std::time::Duration::from_millis(150),
        );
        #[cfg(unix)]
        let result = super::run_command_timeout(
            "sh",
            &dir,
            &["-c", "sleep 30"],
            std::time::Duration::from_millis(150),
        );
        let error = result.expect_err("a command sleeping past its timeout must fail");
        assert!(error.contains("超时"), "got: {error}");
        assert!(error.contains("已终止"), "got: {error}");
    }

    #[test]
    fn fast_command_still_returns_its_output() {
        let dir = std::env::temp_dir();
        #[cfg(windows)]
        let result = super::run_command_timeout(
            "cmd",
            &dir,
            &["/C", "echo hello"],
            std::time::Duration::from_secs(5),
        );
        #[cfg(unix)]
        let result = super::run_command_timeout(
            "sh",
            &dir,
            &["-c", "echo hello"],
            std::time::Duration::from_secs(5),
        );
        assert!(result.unwrap().contains("hello"));
    }

    #[test]
    fn reattach_rejects_linked_worktree_base_and_ancestor() {
        let directory = TempDir::new("reattach-linked-base");
        let project = directory.0.join("project");
        std::fs::create_dir_all(&project).unwrap();
        run_command("git", &project, &["init"]).unwrap();
        std::fs::write(project.join("README.md"), "base\n").unwrap();
        run_command("git", &project, &["add", "README.md"]).unwrap();
        run_command(
            "git",
            &project,
            &[
                "-c",
                "user.name=AgentTerm",
                "-c",
                "user.email=agentterm@example.test",
                "commit",
                "-m",
                "base",
            ],
        )
        .unwrap();

        let projects = ProjectStore::default();
        let registered = projects.add(&project.display().to_string()).unwrap();
        let base = directory.0.join("worktrees");
        let manager = WorktreeManager::default();
        manager.configure(base.clone()).unwrap();
        let info = create_worktree(&manager, &projects, &registered.id, "task-linked").unwrap();

        let linked_base = directory.0.join("linked-worktrees");
        create_directory_link(&linked_base, &base);
        let linked_manager = WorktreeManager::default();
        linked_manager.configure(linked_base.clone()).unwrap();
        let error = linked_manager
            .reattach_path(&info.id, &registered.path)
            .unwrap_err();
        assert!(
            error.contains("链接") || error.contains("重解析点"),
            "unexpected error: {error}"
        );
        remove_directory_link(&linked_base);

        let linked_parent = directory.0.join("linked-parent");
        create_directory_link(&linked_parent, &directory.0);
        let parent_manager = WorktreeManager::default();
        parent_manager
            .configure(linked_parent.join("worktrees"))
            .unwrap();
        let error = parent_manager
            .reattach_path(&info.id, &registered.path)
            .unwrap_err();
        assert!(
            error.contains("链接") || error.contains("重解析点"),
            "unexpected error: {error}"
        );
        remove_directory_link(&linked_parent);
    }

    #[test]
    fn reattach_validates_registered_git_worktree_branch_and_metadata_integrity() {
        let directory = TempDir::new("reattach-validation");
        let project = directory.0.join("project");
        std::fs::create_dir_all(&project).unwrap();
        run_command("git", &project, &["init"]).unwrap();
        std::fs::write(project.join("README.md"), "base\n").unwrap();
        run_command("git", &project, &["add", "README.md"]).unwrap();
        run_command(
            "git",
            &project,
            &[
                "-c",
                "user.name=AgentTerm",
                "-c",
                "user.email=agentterm@example.test",
                "commit",
                "-m",
                "base",
            ],
        )
        .unwrap();

        let projects = ProjectStore::default();
        let registered = projects.add(&project.display().to_string()).unwrap();
        let base = directory.0.join("worktrees");
        let manager = WorktreeManager::default();
        manager.configure(base.clone()).unwrap();
        let info = create_worktree(&manager, &projects, &registered.id, "task-reattach").unwrap();

        let restarted = WorktreeManager::default();
        restarted.configure(base.clone()).unwrap();
        let resolved = restarted.reattach_path(&info.id, &registered.path).unwrap();
        assert_eq!(resolved, PathBuf::from(&info.path).canonicalize().unwrap());

        let metadata_dir = manager
            .metadata_path(&registered.id, "task-reattach")
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        std::fs::write(metadata_dir.join("corrupt.json"), b"{").unwrap();
        let corrupt_restart = WorktreeManager::default();
        corrupt_restart.configure(base.clone()).unwrap();
        assert!(
            corrupt_restart
                .reattach_path(&info.id, &registered.path)
                .unwrap_err()
                .contains("损坏")
        );

        run_command(
            "git",
            Path::new(&info.path),
            &["branch", "-m", "agent/changed"],
        )
        .unwrap();
        let branch_restart = WorktreeManager::default();
        branch_restart.configure(base.clone()).unwrap();
        assert!(
            branch_restart
                .reattach_path(&info.id, &registered.path)
                .unwrap_err()
                .contains("分支")
        );

        run_command(
            "git",
            Path::new(&info.path),
            &["branch", "-m", &info.branch],
        )
        .unwrap();
        let mut archived = info;
        archived.status = "archived".to_string();
        persist_metadata(&manager, &archived, Vec::new(), "task-reattach").unwrap();
        let archived_restart = WorktreeManager::default();
        archived_restart.configure(base).unwrap();
        assert!(
            archived_restart
                .reattach_path(&archived.id, &registered.path)
                .unwrap_err()
                .contains("已归档")
        );
    }
}
