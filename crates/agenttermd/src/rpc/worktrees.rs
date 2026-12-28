//! Worktree path validation and the implicit worktree creation used by
//! `workflow.dispatch` when the caller did not name a worktree.

use super::*;

pub(super) fn ensure_dispatch_worktree(
    mut dispatch: WorkflowDispatch,
    board: &BoardService,
) -> Result<WorkflowDispatch, RpcError> {
    let task_id = dispatch.task_id.clone();
    board.execute(
        None,
        ChangeKind::None,
        |_| Vec::new(),
        move |repository| repository.check_task_dependencies(&task_id),
    )?;
    if !dispatch.worktree_id.trim().is_empty() {
        return Ok(dispatch);
    }
    let initial = board.snapshot()?;
    let initial_task = initial
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    let lock = board.dispatch_lock(&format!("{}:{}", initial_task.project_id, initial_task.id));
    let _guard = lock
        .lock()
        .map_err(|_| protocol::error("INTERNAL", "Worktree 派发锁不可用", true))?;
    let snapshot = board.snapshot()?;
    let task = snapshot
        .tasks
        .iter()
        .find(|task| task.id == dispatch.task_id)
        .ok_or_else(|| protocol::error("NOT_FOUND", "任务不存在", false))?;
    if let Some(worktree) = snapshot
        .worktrees
        .iter()
        .find(|worktree| worktree.task_id == task.id && !worktree.archived)
    {
        dispatch.worktree_id = worktree.id.clone();
        return Ok(dispatch);
    }

    let project_root = canonical_project_root(&task.project_id)?;
    let short_hash = hex_prefix(&format!("{}:{}", dispatch.issue_id, task.id), 12);
    let worktree_root = crate::process::short_path(&project_root)
        .join(".agentterm")
        .join("wt");
    for directory in [project_root.join(".agentterm"), worktree_root.clone()] {
        if directory.exists() {
            let metadata = fs::symlink_metadata(&directory)
                .map_err(|_| invalid_params("Worktree 根目录无法访问"))?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(invalid_params(
                    "Worktree 根目录不能包含符号链接或 reparse point",
                ));
            }
        } else {
            fs::create_dir(&directory).map_err(|error| {
                protocol::error("INTERNAL", format!("无法创建 Worktree 目录：{error}"), true)
            })?;
        }
    }
    let worktree_path = worktree_root.join(&short_hash);
    if !worktree_path.join(".git").exists() {
        let branch = format!("agentterm/{short_hash}");
        let output = Command::new("git")
            .arg("-C")
            .arg(&project_root)
            .args(["-c", "core.longpaths=true", "worktree", "add", "-b"])
            .arg(&branch)
            .arg(&worktree_path)
            .arg("HEAD")
            .output()
            .map_err(|error| {
                protocol::error("INTERNAL", format!("无法启动 git worktree：{error}"), true)
            })?;
        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(protocol::error(
                "WORKTREE_CREATE_FAILED",
                if detail.is_empty() {
                    "无法创建独立 Worktree".into()
                } else {
                    detail
                },
                false,
            ));
        }
    }
    let canonical = fs::canonicalize(&worktree_path)
        .map_err(|_| invalid_params("新 Worktree 目录不存在或无法访问"))?;
    if !canonical.starts_with(&project_root) {
        return Err(invalid_params("Worktree 路径超出项目目录"));
    }
    let worktree_id = format!("wt-{short_hash}");
    let record = WorktreeRecord {
        id: worktree_id.clone(),
        task_id: task.id.clone(),
        path: canonical.to_string_lossy().into_owned(),
        branch: format!("agentterm/{short_hash}"),
        writer_lease_id: None,
        archived: false,
    };
    board.mutate(None, move |repository| repository.attach_worktree(&record))?;
    dispatch.worktree_id = worktree_id;
    Ok(dispatch)
}

pub(super) fn hex_prefix(value: &str, length: usize) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(length)
        .collect()
}

pub(super) fn canonical_project_root(raw: &str) -> Result<std::path::PathBuf, RpcError> {
    let path = Path::new(raw);
    if raw.trim().is_empty()
        || !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("任务项目路径必须是规范绝对路径"));
    }
    let canonical =
        fs::canonicalize(path).map_err(|_| invalid_params("任务项目目录不存在或无法访问"))?;
    if !same_windows_path(&canonical, path) || !plain_absolute_directory(path) {
        return Err(invalid_params(
            "任务项目路径必须是无符号链接或 reparse point 的目录",
        ));
    }
    Ok(canonical)
}

pub(super) fn path_has_no_links(root: &Path, relative: &Path) -> Result<bool, RpcError> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current)
            .map_err(|_| invalid_params("Worktree 路径不存在或无法访问"))?;
        if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
            return Ok(false);
        }
    }
    Ok(true)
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

pub(super) fn canonical_worktree_path(raw: &str) -> Result<std::path::PathBuf, RpcError> {
    let path = Path::new(raw);
    if raw.trim().is_empty()
        || !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(invalid_params("Worktree 路径必须是项目内规范绝对路径"));
    }
    let canonical =
        fs::canonicalize(path).map_err(|_| invalid_params("Worktree 路径不存在或无法访问"))?;
    if !same_windows_path(&canonical, path) || !plain_absolute_directory(path) {
        return Err(invalid_params(
            "Worktree 路径必须是无符号链接或 reparse point 的目录",
        ));
    }
    Ok(canonical)
}

fn plain_absolute_directory(path: &Path) -> bool {
    path.ancestors()
        .filter(|part| part.is_absolute())
        .all(|part| {
            fs::symlink_metadata(part).is_ok_and(|metadata| {
                metadata.is_dir()
                    && !metadata.file_type().is_symlink()
                    && !is_reparse_point(&metadata)
            })
        })
}

fn same_windows_path(canonical: &Path, requested: &Path) -> bool {
    #[cfg(windows)]
    {
        let (Some(canonical), Some(requested)) = (canonical.to_str(), requested.to_str()) else {
            return false;
        };
        let canonical = canonical.replace('/', "\\");
        let requested = requested.replace('/', "\\");
        let normalize = |value: &str| {
            let value = if let Some(rest) = value.strip_prefix(r#"\\?\UNC\"#) {
                format!(r#"\\{rest}"#)
            } else {
                value.strip_prefix(r#"\\?\"#).unwrap_or(value).to_owned()
            };
            value.trim_end_matches('\\').to_ascii_lowercase()
        };
        normalize(&canonical) == normalize(&requested)
    }
    #[cfg(not(windows))]
    {
        canonical == requested
    }
}

#[cfg(test)]
mod tests {
    use super::same_windows_path;
    use std::path::Path;

    #[test]
    fn accepts_the_same_directory_with_windows_canonical_prefix_and_case() {
        #[cfg(windows)]
        {
            assert!(same_windows_path(
                Path::new(r#"\\?\C:\AgentTerm\Project\"#),
                Path::new(r#"c:\agentterm\project"#),
            ));
        }
    }

    #[test]
    fn rejects_different_directories() {
        assert!(!same_windows_path(
            Path::new(r#"C:\AgentTerm\ProjectA"#),
            Path::new(r#"C:\AgentTerm\ProjectB"#),
        ));
    }
}
