use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;

use agentterm_core::journal;

const CHECKPOINT_SCHEMA: u32 = 1;
const CHECKPOINT_BYTES: u64 = 4 * 1024 * 1024;
const CHECKPOINT_LIMIT: usize = 128;
const SAFE_ERROR_SUMMARIES: [&str; 9] = [
    "daemon 后台 PTY 能力不可用",
    "daemon 会话身份不匹配或缺失",
    "daemon 回放窗口或偏移不一致",
    "daemon 停止结果未确认",
    "daemon 输出订阅失败",
    "daemon 输出流异常",
    "项目或 Worktree 校验失败",
    "本地会话状态存储失败",
    "后台会话状态待核实",
];

fn internal_error() -> &'static str {
    "桌面 daemon 会话 checkpoint 无效或损坏；保留原文件，需核实"
}

fn storage_error() -> String {
    "桌面 daemon 会话 checkpoint 读写失败；原文件不会自动重置".to_string()
}

fn invalid_checkpoint() -> String {
    internal_error().to_string()
}

fn companion(path: &Path, suffix: &str) -> PathBuf {
    journal::companion(path, suffix)
}

fn regular_or_missing(path: &Path) -> Result<bool, String> {
    journal::regular_or_missing(path)
        .map_err(|_| "桌面 daemon 会话 checkpoint 必须是普通文件，不能是链接".to_string())
}

pub(super) fn safe_error_summary(reason: &str) -> Option<String> {
    let lower = reason.to_ascii_lowercase();
    let summary = if lower.contains("pty/direct") || lower.contains("后台 pty 能力") {
        SAFE_ERROR_SUMMARIES[0]
    } else if lower.contains("未确认") || lower.contains("stop_unconfirmed") {
        SAFE_ERROR_SUMMARIES[3]
    } else if lower.contains("订阅") {
        SAFE_ERROR_SUMMARIES[4]
    } else if lower.contains("输出流")
        || lower.contains("1013")
        || lower.contains("overflow")
        || lower.contains("溢出")
    {
        SAFE_ERROR_SUMMARIES[5]
    } else if lower.contains("pid")
        || lower.contains("createdatms")
        || lower.contains("daemond")
        || lower.contains("daemonid")
        || lower.contains("身份")
        || lower.contains("缺失")
    {
        SAFE_ERROR_SUMMARIES[1]
    } else if lower.contains("偏移")
        || lower.contains("窗口")
        || lower.contains("回放")
        || lower.contains("base64")
    {
        SAFE_ERROR_SUMMARIES[2]
    } else if lower.contains("worktree") || lower.contains("项目") || lower.contains("归档") {
        SAFE_ERROR_SUMMARIES[6]
    } else if lower.contains("checkpoint") || lower.contains("存储") {
        SAFE_ERROR_SUMMARIES[7]
    } else {
        SAFE_ERROR_SUMMARIES[8]
    };
    Some(summary.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DaemonSessionCheckpoint {
    pub session_id: String,
    pub daemon_session_id: String,
    pub daemon_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub tool_id: String,
    pub tool_name: String,
    pub project_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_pid: Option<u32>,
    pub created_at_ms: u64,
    pub output_offset: u64,
    pub lifecycle_started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle_ended_at_ms: Option<u64>,
    pub lifecycle_state: DaemonCheckpointLifecycle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DaemonCheckpointLifecycle {
    Running,
    Exited,
    StopFailed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CheckpointFile {
    schema: u32,
    revision: u64,
    sessions: Vec<DaemonSessionCheckpoint>,
    sha256: String,
}

/// Strict bounded store for desktop-side daemon session metadata.
///
/// Every read verifies schema, unknown-field rejection, revision continuity,
/// checksum, path safety and field validation. Every write is a revision-CAS
/// replacement protected by a companion lock; corruption and links fail closed
/// without replacing the original file.
#[derive(Clone)]
pub struct DaemonCheckpointStore {
    path: Arc<Mutex<Option<PathBuf>>>,
}

impl Default for DaemonCheckpointStore {
    fn default() -> Self {
        Self {
            path: Arc::new(Mutex::new(None)),
        }
    }
}

impl DaemonCheckpointStore {
    pub fn configure(&self, path: PathBuf) -> Result<(), String> {
        let parent = path
            .parent()
            .filter(|parent| parent.is_dir())
            .ok_or_else(|| "桌面 daemon 会话 checkpoint 父目录必须已经存在".to_string())?;
        let parent = parent
            .canonicalize()
            .map_err(|_| "无法读取桌面 daemon 会话 checkpoint 目录".to_string())?;
        let name = path
            .file_name()
            .ok_or_else(|| "桌面 daemon 会话 checkpoint 路径无效".to_string())?;
        let resolved = parent.join(name);
        let state = store_path_state(&resolved)?;
        if state == StorePathState::Initialized {
            let _lock = journal::lock_with_retry(&companion(&resolved, ".lock"), false)
                .map_err(|_| "桌面 daemon 会话 checkpoint 正被另一操作使用，请重试".to_string())?;
            let (_, bytes) = read_locked(&resolved)?;
            decode_file(&bytes)?;
        }
        let mut slot = self
            .path
            .lock()
            .map_err(|_| "桌面 daemon 会话 checkpoint 暂时不可用".to_string())?;
        if slot.is_some() {
            return Err("桌面 daemon 会话 checkpoint 已经配置，不能切换".to_string());
        }
        *slot = Some(resolved);
        Ok(())
    }

    fn path(&self) -> Result<PathBuf, String> {
        self.path
            .lock()
            .map_err(|_| "桌面 daemon 会话 checkpoint 暂时不可用".to_string())?
            .clone()
            .ok_or_else(|| "桌面 daemon 会话 checkpoint 尚未配置".to_string())
    }

    pub fn snapshot(&self) -> Result<(u64, Vec<DaemonSessionCheckpoint>), String> {
        let path = self.path()?;
        match store_path_state(&path)? {
            StorePathState::Empty => Ok((0, Vec::new())),
            StorePathState::EmptyWithLock | StorePathState::Initialized => {
                let _lock =
                    journal::lock_with_retry(&companion(&path, ".lock"), false).map_err(|_| {
                        "桌面 daemon 会话 checkpoint 正被另一操作使用，请重试".to_string()
                    })?;
                let (state, _) = read_locked(&path)?;
                Ok((state.revision, state.sessions))
            }
        }
    }

    pub fn replace(
        &self,
        expected_revision: u64,
        sessions: Vec<DaemonSessionCheckpoint>,
    ) -> Result<u64, String> {
        let path = self.path()?;
        let state = store_path_state(&path)?;
        let _lock =
            journal::lock_with_retry(&companion(&path, ".lock"), state == StorePathState::Empty)
                .map_err(|_| "桌面 daemon 会话 checkpoint 正被另一操作使用，请重试".to_string())?;
        let (current, _) = read_locked(&path)?;
        if current.revision != expected_revision {
            return Err(
                "桌面 daemon 会话 checkpoint revision 已变化，请重新读取后再操作".to_string(),
            );
        }
        validate_sessions(&sessions)?;
        let revision = expected_revision
            .checked_add(1)
            .ok_or_else(invalid_checkpoint)?;
        let mut next = CheckpointFile {
            schema: CHECKPOINT_SCHEMA,
            revision,
            sessions,
            sha256: String::new(),
        };
        next.sha256 = fingerprint(&next)?;
        let bytes = serde_json::to_vec(&next)
            .map_err(|_| "桌面 daemon 会话 checkpoint 无法编码".to_string())?;
        if bytes.len() as u64 > CHECKPOINT_BYTES {
            return Err("桌面 daemon 会话 checkpoint 超过 4 MiB 上限".to_string());
        }
        write_new_regular_or_replace(&path, &bytes)?;
        Ok(revision)
    }

    pub fn remove(&self, session_id: &str) -> Result<(), String> {
        let path = self.path()?;
        match store_path_state(&path)? {
            StorePathState::Empty => return Ok(()),
            StorePathState::EmptyWithLock => {
                return Err(
                    "桌面 daemon 会话 checkpoint 存在孤立锁文件；保留原文件，需核实".to_string(),
                );
            }
            StorePathState::Initialized => {}
        }
        let _lock = journal::lock_with_retry(&companion(&path, ".lock"), false)
            .map_err(|_| "桌面 daemon 会话 checkpoint 正被另一操作使用，请重试".to_string())?;
        let (current, _) = read_locked(&path)?;
        if current
            .sessions
            .iter()
            .all(|item| item.session_id != session_id)
        {
            return Ok(());
        }
        let sessions = current
            .sessions
            .into_iter()
            .filter(|item| item.session_id != session_id)
            .collect();
        let revision = current
            .revision
            .checked_add(1)
            .ok_or_else(invalid_checkpoint)?;
        let mut next = CheckpointFile {
            schema: CHECKPOINT_SCHEMA,
            revision,
            sessions,
            sha256: String::new(),
        };
        next.sha256 = fingerprint(&next)?;
        let bytes = serde_json::to_vec(&next)
            .map_err(|_| "桌面 daemon 会话 checkpoint 无法编码".to_string())?;
        write_new_regular_or_replace(&path, &bytes)?;
        Ok(())
    }
}

#[derive(Default)]
struct CheckpointState {
    revision: u64,
    sessions: Vec<DaemonSessionCheckpoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StorePathState {
    Empty,
    EmptyWithLock,
    Initialized,
}

fn store_path_state(path: &Path) -> Result<StorePathState, String> {
    let data_exists = regular_or_missing(path)?;
    let lock_path = companion(path, ".lock");
    let lock_exists = regular_or_missing(&lock_path)?;
    if data_exists && !lock_exists {
        return Err("桌面 daemon 会话 checkpoint 缺少锁文件；保留原文件，需核实".to_string());
    }
    if data_exists {
        return Ok(StorePathState::Initialized);
    }
    if !lock_exists {
        return Ok(StorePathState::Empty);
    }
    let lock_metadata = std::fs::symlink_metadata(&lock_path)
        .map_err(|_| "无法读取桌面 daemon 会话 checkpoint 锁文件".to_string())?;
    if lock_metadata.len() != 0 {
        return Err("桌面 daemon 会话 checkpoint 存在孤立锁文件；保留原文件，需核实".to_string());
    }
    Ok(StorePathState::EmptyWithLock)
}

fn read_locked_or_direct(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = journal::read_bytes(path, CHECKPOINT_BYTES).map_err(|_| storage_error())?;
    Ok(bytes)
}

fn read_locked(path: &Path) -> Result<(CheckpointState, Vec<u8>), String> {
    if !regular_or_missing(path)? {
        return Ok((CheckpointState::default(), Vec::new()));
    }
    let bytes = read_locked_or_direct(path)?;
    let state = decode_file(&bytes)?;
    Ok((state, bytes))
}

fn decode_file(bytes: &[u8]) -> Result<CheckpointState, String> {
    if bytes.is_empty() {
        return Err(invalid_checkpoint());
    }
    let saved: CheckpointFile = serde_json::from_slice(bytes).map_err(|_| invalid_checkpoint())?;
    if saved.schema != CHECKPOINT_SCHEMA
        || saved.revision == 0
        || saved.sha256 != fingerprint(&saved)?
    {
        return Err(invalid_checkpoint());
    }
    validate_sessions(&saved.sessions)?;
    Ok(CheckpointState {
        revision: saved.revision,
        sessions: saved.sessions,
    })
}

fn fingerprint(file: &CheckpointFile) -> Result<String, String> {
    let value = serde_json::to_vec(&(file.schema, file.revision, file.sessions.clone()))
        .map_err(|_| invalid_checkpoint())?;
    Ok(format!("{:x}", Sha256::digest(value)))
}

fn validate_sessions(sessions: &[DaemonSessionCheckpoint]) -> Result<(), String> {
    if sessions.len() > CHECKPOINT_LIMIT {
        return Err("桌面 daemon 会话 checkpoint 数量超过上限".to_string());
    }
    let mut seen_session_ids = std::collections::HashSet::new();
    let mut seen_daemon_ids = std::collections::HashSet::new();
    for item in sessions {
        if item.session_id.is_empty()
            || item.session_id.len() > 256
            || item.daemon_session_id.is_empty()
            || item.daemon_session_id.len() > 256
            || item.daemon_id.is_empty()
            || item.daemon_id.len() > 128
            || !item
                .daemon_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            || item.tool_id.is_empty()
            || item.tool_id.len() > 256
            || item.tool_name.is_empty()
            || item.tool_name.len() > 256
            || !Path::new(&item.project_path).is_absolute()
            || item.project_path.len() > 4096
            || item.created_at_ms == 0
            || item.lifecycle_started_at_ms == 0
            || item.daemon_pid == Some(0)
            || item
                .lifecycle_ended_at_ms
                .is_some_and(|ended| ended < item.lifecycle_started_at_ms)
            || item
                .error_summary
                .as_deref()
                .is_some_and(|reason| safe_error_summary(reason).as_deref() != Some(reason))
            || !seen_session_ids.insert(item.session_id.as_str())
            || !seen_daemon_ids.insert(item.daemon_session_id.as_str())
        {
            return Err(invalid_checkpoint());
        }
        if let Some(title) = item.title.as_deref() {
            if crate::session_history::normalize_session_title(title)
                .ok()
                .as_deref()
                != Some(title)
            {
                return Err(invalid_checkpoint());
            }
        }
        if let Some(cli_id) = item.cli_session_id.as_deref() {
            if !crate::session_history::is_valid_cli_session_id(&item.tool_id, cli_id) {
                return Err(invalid_checkpoint());
            }
        }
        if let Some(worktree_id) = item.worktree_id.as_deref() {
            if worktree_id.is_empty()
                || worktree_id.len() > 256
                || worktree_id.chars().any(char::is_control)
            {
                return Err(invalid_checkpoint());
            }
        }
        match item.lifecycle_state {
            DaemonCheckpointLifecycle::Exited if item.lifecycle_ended_at_ms.is_none() => {
                return Err(invalid_checkpoint());
            }
            DaemonCheckpointLifecycle::Exited => {}
            _ if item.lifecycle_ended_at_ms.is_some() => return Err(invalid_checkpoint()),
            _ => {}
        }
        if item.session_id.chars().any(char::is_control)
            || item.daemon_session_id.chars().any(char::is_control)
            || item.tool_id.chars().any(char::is_control)
            || item.tool_name.chars().any(char::is_control)
            || item.project_path.chars().any(char::is_control)
        {
            return Err(invalid_checkpoint());
        }
    }
    Ok(())
}

fn write_new_regular_or_replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let exists = regular_or_missing(path)?;
    if !exists {
        journal::install_new(path, bytes).map_err(|_| storage_error())
    } else {
        let parent = path.parent().ok_or_else(|| storage_error())?;
        let mut candidate = None;
        for index in 0..8u32 {
            let temp = parent.join(format!(
                ".{}.{}.{}.checkpoint.tmp",
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("daemon"),
                std::process::id(),
                index
            ));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(mut file) => {
                    file.write_all(bytes).map_err(|_| storage_error())?;
                    file.sync_all().map_err(|_| storage_error())?;
                    candidate = Some(temp);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(storage_error()),
            }
        }
        let temporary = candidate.ok_or_else(storage_error)?;
        let replacement = replace_file(&temporary, path);
        if replacement.is_err() {
            let _ = std::fs::remove_file(&temporary);
            return Err(storage_error());
        }
        let _ = journal::sync_parent(path);
        Ok(())
    }
}

#[cfg(unix)]
fn replace_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::rename(temporary, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn temp_path(label: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "agentterm-daemon-checkpoint-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).unwrap();
        directory.join("daemon-sessions.json")
    }

    fn checkpoint(id: &str) -> DaemonSessionCheckpoint {
        DaemonSessionCheckpoint {
            session_id: id.to_string(),
            daemon_session_id: id.to_string(),
            daemon_id: "daemon-test".to_string(),
            title: Some("修复 会话".to_string()),
            tool_id: "codex".to_string(),
            tool_name: "Codex".to_string(),
            project_path: if cfg!(windows) {
                "E:\\AgentTerm"
            } else {
                "/tmp/AgentTerm"
            }
            .to_string(),
            worktree_id: Some("wt-1".to_string()),
            cli_session_id: Some("cli-session-1".to_string()),
            daemon_pid: Some(42),
            created_at_ms: 10,
            output_offset: 123,
            lifecycle_started_at_ms: 10,
            lifecycle_ended_at_ms: None,
            lifecycle_state: DaemonCheckpointLifecycle::Running,
            error_summary: None,
        }
    }

    fn open_store(label: &str) -> (DaemonCheckpointStore, PathBuf) {
        let path = temp_path(label);
        let store = DaemonCheckpointStore::default();
        store.configure(path.clone()).unwrap();
        (store, path)
    }

    #[test]
    fn roundtrip_revision_cas_and_unknown_fields_reject() {
        let (store, path) = open_store("roundtrip");
        let revision = store.replace(0, vec![checkpoint("s1")]).unwrap();
        assert_eq!(revision, 1);
        let (read_revision, sessions) = store.snapshot().unwrap();
        assert_eq!(read_revision, 1);
        assert_eq!(sessions, vec![checkpoint("s1")]);
        let before = fs::read(&path).unwrap();
        let error = store.replace(0, vec![]).unwrap_err();
        assert!(error.contains("revision"));
        assert_eq!(fs::read(&path).unwrap(), before);

        let mut saved: serde_json::Value = serde_json::from_slice(&before).unwrap();
        saved["unexpected"] = serde_json::json!(true);
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        let reopened = DaemonCheckpointStore::default();
        assert!(reopened.configure(path).unwrap_err().contains("无效或损坏"));
    }

    #[test]
    fn empty_store_remove_creates_no_files_and_reopens_cleanly() {
        let (store, path) = open_store("empty-remove");
        let lock = companion(&path, ".lock");

        store.remove("missing-session").unwrap();

        assert!(!path.exists());
        assert!(!lock.exists());
        assert_eq!(store.snapshot().unwrap(), (0, Vec::new()));

        let reopened = DaemonCheckpointStore::default();
        reopened.configure(path.clone()).unwrap();
        assert_eq!(reopened.snapshot().unwrap(), (0, Vec::new()));
        reopened.replace(0, vec![checkpoint("s1")]).unwrap();
        assert!(reopened.remove("s1").is_ok());
    }

    #[test]
    fn failed_first_replace_and_empty_lock_remain_recoverable() {
        let (store, path) = open_store("first-replace-recover");
        let lock = companion(&path, ".lock");

        let error = store.replace(1, Vec::new()).unwrap_err();
        assert!(error.contains("revision"));
        assert!(!path.exists());
        assert!(lock.exists());
        assert_eq!(store.snapshot().unwrap(), (0, Vec::new()));

        let mut invalid = checkpoint("bad-summary");
        invalid.error_summary = Some("raw backend stderr".to_string());
        assert!(store.replace(0, vec![invalid]).is_err());
        assert!(!path.exists());
        assert_eq!(store.snapshot().unwrap(), (0, Vec::new()));

        let reopened = DaemonCheckpointStore::default();
        reopened.configure(path.clone()).unwrap();
        assert_eq!(reopened.snapshot().unwrap(), (0, Vec::new()));
        reopened.replace(0, vec![checkpoint("s1")]).unwrap();
        assert_eq!(reopened.snapshot().unwrap().0, 1);
    }

    #[test]
    fn orphan_lock_is_rejected_by_remove_and_nonempty_lock_fails_closed() {
        let (store, path) = open_store("orphan-lock-remove");
        let lock = companion(&path, ".lock");
        fs::write(&lock, b"").unwrap();
        assert!(
            store
                .remove("missing-session")
                .unwrap_err()
                .contains("孤立锁")
        );
        assert_eq!(store.snapshot().unwrap(), (0, Vec::new()));

        fs::write(&lock, b"unexpected").unwrap();
        assert!(store.snapshot().is_err());
        let reopened = DaemonCheckpointStore::default();
        assert!(reopened.configure(path).is_err());
    }

    #[test]
    fn checksum_size_and_revision_zero_fail_closed_without_reset() {
        let (store, path) = open_store("integrity");
        store.replace(0, vec![checkpoint("s1")]).unwrap();
        let before = fs::read(&path).unwrap();
        let mut damaged = before.clone();
        let position = damaged.len() - 3;
        damaged[position] = if damaged[position] == b'0' {
            b'1'
        } else {
            b'0'
        };
        fs::write(&path, &damaged).unwrap();
        assert!(store.replace(1, vec![]).is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
        let reopened = DaemonCheckpointStore::default();
        assert!(reopened.configure(path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);

        let (store2, path2) = open_store("size");
        let oversized = vec![b' '; (CHECKPOINT_BYTES as usize) + 1];
        fs::write(&path2, &oversized).unwrap();
        fs::write(companion(&path2, ".lock"), b"").unwrap();
        assert!(store2.snapshot().is_err());

        let (store3, path3) = open_store("zero-revision");
        let mut row = CheckpointFile {
            schema: CHECKPOINT_SCHEMA,
            revision: 0,
            sessions: vec![checkpoint("s1")],
            sha256: String::new(),
        };
        row.sha256 = fingerprint(&row).unwrap();
        fs::write(&path3, serde_json::to_vec(&row).unwrap()).unwrap();
        fs::write(companion(&path3, ".lock"), b"").unwrap();
        assert!(store3.snapshot().is_err());
    }

    #[test]
    fn links_corrupt_data_and_missing_lock_fail_closed() {
        let (store, path) = open_store("links");
        store.replace(0, vec![checkpoint("s1")]).unwrap();
        #[cfg(unix)]
        {
            let link = path.with_file_name("daemon-sessions-link.json");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            let linked = DaemonCheckpointStore::default();
            assert!(linked.configure(link).is_err());
        }

        let lock = companion(&path, ".lock");
        fs::remove_file(&lock).unwrap();
        let reopened = DaemonCheckpointStore::default();
        assert!(reopened.configure(path).is_err());
    }

    #[test]
    fn lock_conflict_and_fixed_error_summary_whitelist() {
        let (store, path) = open_store("lock");
        store.replace(0, vec![checkpoint("s1")]).unwrap();
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .open(companion(&path, ".lock"))
            .unwrap();
        guard.try_lock().unwrap();
        let error = store.replace(1, vec![]).unwrap_err();
        assert!(error.contains("另一操作"), "got: {error}");
        for raw in [
            "failed Authorization: Bearer secret",
            "https://user:password@example.test/path?token=abc",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature",
            "COOKIE=session-value",
            "CLI stderr: arbitrary backend details",
        ] {
            let summary = safe_error_summary(raw).unwrap();
            assert!(SAFE_ERROR_SUMMARIES.contains(&summary.as_str()));
            assert!(!summary.contains("secret"));
            assert!(!summary.contains("password"));
            assert!(!summary.contains("eyJ"));
            assert!(!summary.contains("arbitrary"));
        }
        for summary in SAFE_ERROR_SUMMARIES {
            assert_eq!(safe_error_summary(summary).as_deref(), Some(summary));
        }
        let mut invalid = checkpoint("s-bad-summary");
        invalid.error_summary = Some("raw backend stderr".to_string());
        assert!(validate_sessions(&[invalid]).is_err());
    }

    #[test]
    fn allowed_metadata_serializes_without_secret_or_output_fields() {
        let value = serde_json::to_value(checkpoint("s1")).unwrap();
        let object = value.as_object().unwrap();
        for forbidden in [
            "output",
            "outputBase64",
            "input",
            "argv",
            "environment",
            "env",
            "modelOverride",
            "mcpToken",
            "schedulerToken",
            "cookie",
            "credentials",
        ] {
            assert!(
                !object.contains_key(forbidden),
                "unexpected field {forbidden}"
            );
        }
        for allowed in [
            "sessionId",
            "daemonSessionId",
            "daemonId",
            "title",
            "toolId",
            "toolName",
            "projectPath",
            "worktreeId",
            "cliSessionId",
            "daemonPid",
            "createdAtMs",
            "outputOffset",
            "lifecycleStartedAtMs",
            "lifecycleState",
        ] {
            assert!(object.contains_key(allowed), "missing field {allowed}");
        }
    }
}

#[cfg(windows)]
fn replace_file(temporary: &Path, destination: &Path) -> std::io::Result<()> {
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
