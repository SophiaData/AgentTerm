//! Git checkpoint, review snapshot and repository helpers for workflow runs.
//!
//! Checkpoints capture the Coder commit and its diff digest; review snapshots
//! are detached worktrees created for the reviewer role.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

use super::*;

pub(super) struct CoderCheckpoint {
    pub(super) commit_sha: String,
    pub(super) diff_sha: String,
}

pub(super) fn reviewer_snapshot(
    context: &RunContext,
    loop_index: u32,
    commit_sha: &str,
) -> Result<PathBuf, String> {
    let long_review_root =
        ensure_plain_parent(&context.project_root, Path::new(".agentterm/review"))?;
    let review_root = crate::process::short_path(&long_review_root);
    let path = review_root.join(format!(
        "{}-{}-loop-{}",
        short_hash(&context.run_id),
        short_hash(commit_sha),
        loop_index
    ));
    if !path.join(".git").exists() {
        let path_text = path.to_string_lossy();
        git_text(
            &context.worktree_path,
            true,
            &["worktree", "add", "--detach", &path_text, commit_sha],
        )?;
    }
    verify_snapshot(&path, commit_sha)?;
    Ok(path)
}

fn check_coder_head(path: &Path, branch: &str, base: &str) -> Result<(), String> {
    if !path.join(".git").is_file() {
        return Err("CHECKPOINT_LINKED_WORKTREE_REQUIRED".into());
    }
    let head = git_text(path, true, &["symbolic-ref", "-q", "HEAD"])
        .map_err(|_| "CHECKPOINT_BRANCH_CHANGED".to_owned())?;
    let task_branch = branch.starts_with("agentterm/") || branch.starts_with("agent/");
    if !task_branch || head != format!("refs/heads/{branch}") {
        return Err("CHECKPOINT_BRANCH_CHANGED".into());
    }
    if git_text(path, true, &["rev-parse", "HEAD"])? != base {
        return Err("CHECKPOINT_SHA_CHANGED".into());
    }
    Ok(())
}

pub(super) fn verify_coder_start(path: &Path, branch: &str, base: &str) -> Result<(), String> {
    check_coder_head(path, branch, base)?;
    verify_snapshot(path, base)
}

pub(crate) fn verify_resume_worktree(path: &Path, branch: &str) -> Result<String, String> {
    let head = git_text(path, true, &["rev-parse", "HEAD"])?;
    verify_coder_start(path, branch, &head)?;
    Ok(head)
}

/// The file-only Coder cannot run Git. The daemon owns the local commit on
/// the leased task branch. The ordinary checkpoint and review gates still apply.
pub(super) fn commit_file_edits(path: &Path, branch: &str, base: &str) -> Result<(), String> {
    check_coder_head(path, branch, base)?;
    let changes = git_bytes(path, true, &["status", "--porcelain=v1", "-z", "-uall"])?;
    if changes.is_empty() {
        return Ok(());
    }
    let records = changes.split(|b| *b == 0).filter(|r| !r.is_empty());
    let mut paths = Vec::new();
    for record in records {
        let unstaged = record.starts_with(b" M ") || record.starts_with(b" D ");
        if !unstaged && !record.starts_with(b"?? ") {
            return Err("CHECKPOINT_UNEXPECTED_INDEX".into());
        }
        let file = &record[3..];
        let name = std::str::from_utf8(file).map_err(|_| "CHECKPOINT_UNSAFE_PATH")?;
        if name.split('/').any(forbidden_checkpoint_component) {
            return Err("CHECKPOINT_UNSAFE_PATH".into());
        }
        let affected = path.join(name);
        if let Ok(info) = fs::symlink_metadata(affected)
            && (!info.is_file() || is_reparse_point(&info))
        {
            return Err("CHECKPOINT_UNSAFE_PATH".into());
        }
        paths.push(name);
    }
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(path)
            .arg("--literal-pathspecs")
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|_| "CHECKPOINT_GIT_FAILED".to_owned())
    };
    let mut stage = vec!["add", "-A", "--"];
    stage.extend(paths);
    if !git(&stage)?.status.success() {
        return Err("CHECKPOINT_STAGE_FAILED".into());
    }
    check_coder_head(path, branch, base)?;
    if !git(&["diff", "--cached", "--check", base])?
        .status
        .success()
    {
        return Err("CHECKPOINT_DIFF_CHECK_FAILED".into());
    }
    let tree = git_text(path, true, &["write-tree"])?;
    check_coder_head(path, branch, base)?;
    let commit = git(&["commit", "-m", "AgentTerm-checkpoint"])?;
    if !commit.status.success() {
        return Err("CHECKPOINT_COMMIT_FAILED".into());
    }
    let new_head = git_text(path, true, &["rev-parse", "HEAD"])?;
    check_coder_head(path, branch, &new_head)?;
    if git_text(path, true, &["rev-parse", "HEAD^"])? != base
        || git_text(path, true, &["rev-parse", "HEAD^{tree}"])? != tree
    {
        return Err("CHECKPOINT_SHA_CHANGED".into());
    }
    Ok(())
}

pub(super) fn forbidden_checkpoint_component(component: &str) -> bool {
    let lower = component.to_ascii_lowercase();
    let private = [
        ".git",
        ".agentterm",
        ".ssh",
        ".npmrc",
        "id_rsa",
        "id_ed25519",
        "credentials.json",
        "credentials.toml",
    ];
    private.contains(&lower.as_str())
        || lower.starts_with(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
}

pub(super) fn coder_checkpoint(
    context: &RunContext,
    loop_index: u32,
    base_sha: &str,
) -> Result<CoderCheckpoint, String> {
    let commit_sha = git_text(&context.worktree_path, false, &["rev-parse", "HEAD"])?;
    verify_snapshot(&context.worktree_path, &commit_sha)?;
    if base_sha != commit_sha {
        git_text(
            &context.worktree_path,
            true,
            &["merge-base", "--is-ancestor", base_sha, &commit_sha],
        )
        .map_err(|_| "CHECKPOINT_NOT_DESCENDANT".to_string())?;
    }
    git_text(
        &context.worktree_path,
        true,
        &["diff", "--check", base_sha, &commit_sha],
    )
    .map_err(|_| "CHECKPOINT_DIFF_CHECK_FAILED".to_string())?;
    let checkpoint_ref = format!(
        "refs/agentterm/checkpoints/{}/loop-{loop_index}",
        context.thread_id
    );
    git_text(
        &context.worktree_path,
        false,
        &["update-ref", &checkpoint_ref, &commit_sha],
    )?;
    let diff = git_bytes(
        &context.worktree_path,
        true,
        &["diff", "--binary", base_sha, &commit_sha],
    )?;
    Ok(CoderCheckpoint {
        commit_sha,
        diff_sha: hex_digest(&diff),
    })
}

/// Deterministic Git validation for the exact reviewed tree. A clean worktree
/// is essential because the detached Reviewer cannot see uncommitted edits.
pub(crate) fn verify_snapshot(path: &Path, commit_sha: &str) -> Result<(), String> {
    if git_text(path, true, &["rev-parse", "HEAD"])? != commit_sha {
        return Err("CHECKPOINT_SHA_CHANGED".into());
    }
    if !git_bytes(
        path,
        true,
        &["status", "--porcelain=v1", "--untracked-files=all"],
    )?
    .is_empty()
    {
        return Err("CHECKPOINT_WORKTREE_DIRTY".into());
    }
    Ok(())
}

fn ensure_plain_parent(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Worktree 根目录超出项目目录".into());
    }
    let mut current = fs::canonicalize(root).map_err(|error| error.to_string())?;
    for component in relative.components() {
        current.push(component.as_os_str());
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // Parallel reviewers can race to create a shared parent.
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error.to_string()),
                }
                fs::symlink_metadata(&current).map_err(|error| error.to_string())?
            }
            Err(error) => return Err(error.to_string()),
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
            return Err("Worktree 根目录必须是无链接的目录".into());
        }
    }
    Ok(current)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

fn git_bytes(
    directory: &Path,
    disable_optional_locks: bool,
    args: &[&str],
) -> Result<Vec<u8>, String> {
    let mut command = Command::new("git");
    if disable_optional_locks {
        command.arg("--no-optional-locks");
    }
    command
        .arg("-C")
        .arg(directory)
        .args(["-c", "core.longpaths=true"])
        .args(args);
    let output = command
        .output()
        .map_err(|error| format!("无法启动 git：{error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if detail.is_empty() {
            "git 命令失败".into()
        } else {
            detail
        })
    }
}

pub(super) fn git_text(
    directory: &Path,
    disable_optional_locks: bool,
    args: &[&str],
) -> Result<String, String> {
    String::from_utf8(git_bytes(directory, disable_optional_locks, args)?)
        .map(|text| text.trim().to_owned())
        .map_err(|_| "git 输出不是 UTF-8".into())
}

pub(super) fn short_hash(value: &str) -> String {
    hex_digest(value.as_bytes()).chars().take(12).collect()
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn parallel_reviewers_share_only_plain_parent_directories() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-parallel-review-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir(&root).unwrap();
        let expected = root.canonicalize().unwrap().join(".agentterm/review");
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let create = || {
                barrier.wait();
                ensure_plain_parent(&root, Path::new(".agentterm/review"))
            };
            let first = scope.spawn(create);
            let second = scope.spawn(create);
            assert_eq!(first.join().unwrap().unwrap(), expected);
            assert_eq!(second.join().unwrap().unwrap(), expected);
        });
        fs::write(expected.join("file"), "fixture").unwrap();
        assert!(ensure_plain_parent(&root, Path::new(".agentterm/review/file")).is_err());
    }

    #[test]
    fn review_parent_creates_missing_directories_and_rejects_escape() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-review-parent-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir(&root).unwrap();
        let result = ensure_plain_parent(&root, Path::new(".agentterm/review")).unwrap();
        assert_eq!(
            result,
            root.canonicalize().unwrap().join(".agentterm/review")
        );
        assert!(result.is_dir());
        assert!(ensure_plain_parent(&root, Path::new("../escape")).is_err());
        assert!(ensure_plain_parent(&root, &root).is_err());
        fs::write(result.join("file"), "fixture").unwrap();
        assert!(ensure_plain_parent(&root, Path::new(".agentterm/review/file/child")).is_err());
    }
}
