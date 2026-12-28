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
    let long_review_root = context.project_root.join(".agentterm").join("review");
    ensure_plain_parent(&context.project_root, &long_review_root)?;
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

fn ensure_plain_parent(root: &Path, target: &Path) -> Result<(), String> {
    let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    let mut current = root.clone();
    let relative = target
        .strip_prefix(root)
        .map_err(|_| "Worktree 根目录超出项目目录".to_string())?;
    for component in relative.components() {
        current.push(component.as_os_str());
        if current.exists() {
            let metadata = fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err("Worktree 根目录不能包含符号链接或 reparse point".into());
            }
        } else {
            fs::create_dir(&current).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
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
