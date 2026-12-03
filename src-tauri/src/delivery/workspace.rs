use super::{
    external,
    model::{self, Check, Config, FileChange, Workflow},
};
use crate::task_process::{self, ProcessSpec};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_FILE: u64 = 192 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(90);

fn git_path(path: &Path) -> Result<String, String> {
    let path = path.to_str().ok_or("Git 工作树路径须为 UTF-8")?;
    #[cfg(windows)]
    {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return Ok(format!(r"\\{unc}"));
        }
        // Git for Windows normalizes backslashes before opening .git. It
        // interprets a verbatim prefix as an invalid //?/ drive path.
        Ok(path.strip_prefix(r"\\?\").unwrap_or(path).into())
    }
    #[cfg(not(windows))]
    Ok(path.into())
}

fn verify_installed_files(worktree: &Path, paths: &[FileChange]) -> Result<(), String> {
    for change in paths {
        let actual = read_text(worktree, &change.path)?;
        if actual
            .as_deref()
            .is_none_or(|value| model::digest(value.as_bytes()) != change.digest)
        {
            return Err("工作树中的产物与该执行的已核实回执不一致".into());
        }
    }
    Ok(())
}

fn git(cwd: &Path, args: &[&str], input: Vec<u8>, index: Option<&Path>) -> Result<Vec<u8>, String> {
    let program = external::executable("git")?;
    let mut flags = external::strings(&[
        "--no-optional-locks",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "commit.gpgSign=false",
        "-c",
        "protocol.file.allow=never",
        "-c",
        "core.autocrlf=false",
        "-c",
        "core.longpaths=true",
    ]);
    flags.extend(external::strings(args));
    let mut env = vec![("GIT_TERMINAL_PROMPT".into(), OsString::from("0"))];
    if let Some(path) = index {
        env.push(("GIT_INDEX_FILE".into(), OsString::from(git_path(path)?)));
    }
    let output = task_process::run_tracked(
        ProcessSpec {
            binary: program,
            args: flags,
            cwd: cwd.into(),
            input,
            env,
            settle_helpers: true,
        },
        GIT_TIMEOUT,
        || false,
        |_| true,
        || true,
    )
    .map_err(|error| format!("Git {} 回执不明（{error:?}）", args[0]))?;
    if output.exit_code != 0 {
        return Err(format!("Git {} 返回退出码 {}", args[0], output.exit_code));
    }
    Ok(output.output)
}

fn utf8(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "Git 工作区返回了非 UTF-8 路径或属性".into())
}

fn commit(cwd: &Path, rev: &str) -> Result<String, String> {
    let rev = format!("{rev}^{{commit}}");
    let result = utf8(git(cwd, &["rev-parse", "--verify", &rev], vec![], None)?)?
        .trim()
        .to_owned();
    if !model::sha(&result) {
        return Err("交付工作区需要使用 SHA-1 Git 仓库".into());
    }
    Ok(result)
}

pub(super) fn project(config: &Config) -> Result<PathBuf, String> {
    let root = config
        .project_dir
        .canonicalize()
        .map_err(|_| "配置的 Git 项目目录不可用")?;
    let inside = utf8(git(&root, &["rev-parse", "--show-prefix"], vec![], None)?)?;
    let origin = utf8(git(&root, &["remote", "get-url", "origin"], vec![], None)?)?;
    let paths = [
        format!("https://github.com/{}", config.github_repo),
        format!("git@github.com:{}", config.github_repo),
        format!("ssh://git@github.com/{}", config.github_repo),
    ];
    if !inside.trim().is_empty()
        || !paths.iter().any(|candidate| {
            origin
                .trim()
                .trim_end_matches('/')
                .trim_end_matches(".git")
                .eq_ignore_ascii_case(candidate)
        })
    {
        return Err("接单项目必须是指定 GitHub 仓库的根目录，且 origin 与配置相符".into());
    }
    Ok(root)
}

pub(super) fn base(project: &Path, config: &Config) -> Result<String, String> {
    commit(project, &config.base_ref)
}

pub(super) fn python_check(
    project: &Path,
    base: &str,
    config: &Config,
    script: String,
) -> Result<Check, String> {
    if !model::safe_path(&script) || !script.ends_with(".py") || script.starts_with('-') {
        return Err("测试脚本须是仓库内的 .py 相对路径".into());
    }
    let folded = script.to_lowercase();
    if config.writable_roots.iter().any(|root| {
        let root = root.to_lowercase();
        folded == root
            || folded
                .strip_prefix(&root)
                .is_some_and(|rest| rest.starts_with('/'))
    }) {
        return Err("测试入口脚本应独立于 Agent 可改范围".into());
    }
    let output = git(
        project,
        &["--literal-pathspecs", "ls-tree", "-z", base, "--", &script],
        vec![],
        None,
    )?;
    if !output.starts_with(b"100") || !output.ends_with(format!("\t{script}\0").as_bytes()) {
        return Err("指定的 Git 基线中找不到该测试脚本".into());
    }
    Ok(Check {
        program: external::executable("python")?,
        args: vec!["-B".into(), format!("./{script}")],
    })
}

pub(super) fn branch(task: &str) -> String {
    format!("agentterm/{task}")
}

pub(super) fn prepare(project: &Path, task: &str, flow: &Workflow) -> Result<(), String> {
    prepare_worktree(project, task, &flow.worktree, &flow.base)?;
    verify(flow, task, true)
}

fn prepare_worktree(project: &Path, task: &str, worktree: &Path, base: &str) -> Result<(), String> {
    if !worktree.exists() {
        let directory = worktree.parent().ok_or("交付工作树目录无效")?;
        fs::create_dir_all(directory).map_err(|_| "无法创建专用交付工作树目录")?;
        let path = git_path(worktree)?;
        git(
            project,
            &["worktree", "add", "-b", &branch(task), "--", &path, base],
            vec![],
            None,
        )?;
    }
    Ok(())
}

pub(super) fn symbolic_head(flow: &Workflow, task: &str) -> Result<(), String> {
    verify_worktree_branch(
        &crate::projects::normalize_project_dir(&flow.project_id)?,
        &flow.worktree,
        task,
    )
}

fn verify_worktree_branch(root: &Path, path: &Path, task: &str) -> Result<(), String> {
    let worktree = path.canonicalize().map_err(|_| "交付工作树不存在")?;
    let config_dir = path.parent().ok_or("交付工作树目录无效")?;
    if worktree.parent()
        != Some(
            config_dir
                .canonicalize()
                .map_err(|_| "工作树父目录不明")?
                .as_path(),
        )
        || !path.join(".git").is_file()
    {
        return Err("交付工作树不在原登记位置".into());
    }
    let common = utf8(git(
        &worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        vec![],
        None,
    )?)?;
    let expected = utf8(git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        vec![],
        None,
    )?)?;
    let actual = PathBuf::from(common.trim())
        .canonicalize()
        .map_err(|_| "Git 公共目录不可核实")?;
    if actual
        != PathBuf::from(expected.trim())
            .canonicalize()
            .map_err(|_| "Git 项目目录不可核实")?
    {
        return Err("工作树已切换到其他 Git 仓库".into());
    }
    let active = utf8(git(&worktree, &["symbolic-ref", "HEAD"], vec![], None)?)?;
    if active.trim() != format!("refs/heads/{}", branch(task)) {
        return Err("工作树分支与本任务不匹配".into());
    }
    Ok(())
}

pub(super) fn head(flow: &Workflow) -> Result<String, String> {
    commit(&flow.worktree, "HEAD")
}

pub(super) fn verify(flow: &Workflow, task: &str, clean: bool) -> Result<(), String> {
    symbolic_head(flow, task)?;
    if head(flow)? != flow.head || (clean && !changes(&flow.worktree)?.is_empty()) {
        return Err("工作树 SHA 或内容已变化，交付暂停以核实原执行".into());
    }
    Ok(())
}

fn changes(worktree: &Path) -> Result<BTreeSet<String>, String> {
    let index = git(
        worktree,
        &["diff", "--cached", "--name-only", "-z", "--"],
        vec![],
        None,
    )?;
    if !index.is_empty() {
        return Err("交付工作树含未知的暂存改动".into());
    }
    let paths = utf8(git(
        worktree,
        &[
            "ls-files",
            "-z",
            "--modified",
            "--deleted",
            "--others",
            "--exclude-standard",
        ],
        vec![],
        None,
    )?)?;
    let mut changed = BTreeSet::new();
    for path in paths.split_terminator('\0').collect::<BTreeSet<_>>() {
        let key = format!("HEAD:{path}");
        let actual = read_text(worktree, path).ok().flatten();
        if let (Some(actual), Ok(expected)) = (
            actual,
            git(worktree, &["cat-file", "blob", &key], vec![], None),
        ) {
            // Earlier worktrees can contain checkout-converted CRLF bytes.
            // Files previously installed from an Agent receipt still match
            // the blob exactly. Accept the ordinary checkout representation.
            if actual.as_bytes() == expected || actual.replace("\r\n", "\n").as_bytes() == expected
            {
                continue;
            }
        }
        changed.insert(path.into());
    }
    Ok(changed)
}

fn regular_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    if !model::safe_path(path) {
        return Err("工作项文件路径无效".into());
    }
    let mut file = root.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        file.push(part);
        let leaf = parts.peek().is_none();
        match fs::symlink_metadata(&file) {
            Ok(meta) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        return Err("工作项文件不得经过重解析点".into());
                    }
                }
                if meta.file_type().is_symlink()
                    || (leaf && !meta.is_file())
                    || (!leaf && !meta.is_dir())
                {
                    return Err("工作项只允许普通文件及目录".into());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("无法核实工作项文件路径".into()),
        }
    }
    Ok(file)
}

pub(super) fn read_text(root: &Path, path: &str) -> Result<Option<String>, String> {
    let file = regular_path(root, path)?;
    if !file.exists() {
        return Ok(None);
    }
    let text =
        utf8(crate::journal::read_bytes(&file, MAX_FILE).map_err(|_| "工作项文件过大或不可读")?)?;
    if text.contains('\0') {
        return Err("工作项文件须为 UTF-8 文本".into());
    }
    Ok(Some(text))
}

pub(super) fn inventory(flow: &Workflow, paths: &[String]) -> Result<String, String> {
    file_inventory(&flow.worktree, paths)
}

pub(crate) fn file_inventory(worktree: &Path, paths: &[String]) -> Result<String, String> {
    let mut context = String::new();
    for path in paths {
        let text = read_text(worktree, path)?.unwrap_or_else(|| "<尚未创建>".into());
        context.push_str(&format!("\n文件 {path}:\n{text}\n"));
    }
    if context.len() > 128 * 1024 {
        return Err("工作项涉及的文件过多，请拆成更小的工作项".into());
    }
    Ok(context)
}

pub(super) fn file_list(flow: &Workflow, config: &Config) -> Result<String, String> {
    let files = utf8(git(&flow.worktree, &["ls-files", "-z"], vec![], None)?)?;
    Ok(files
        .split_terminator('\0')
        .filter(|path| config.allows(path))
        .take(300)
        .collect::<Vec<_>>()
        .join("\n"))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FileEdit {
    pub path: String,
    pub content: String,
}

pub(super) fn validate_edits(
    flow: &Workflow,
    allowed: &[String],
    edits: &[FileEdit],
) -> Result<Vec<FileChange>, String> {
    validate_text_edits(&flow.worktree, allowed, edits)
}

fn validate_text_edits(
    worktree: &Path,
    allowed: &[String],
    edits: &[FileEdit],
) -> Result<Vec<FileChange>, String> {
    let mut seen = BTreeSet::new();
    if edits.is_empty()
        || edits.len() > allowed.len()
        || edits.iter().any(|edit| {
            !allowed.contains(&edit.path)
                || edit.content.len() as u64 > MAX_FILE
                || edit.content.contains('\0')
                || !seen.insert(edit.path.to_lowercase())
        })
    {
        return Err("开发结果缺少变更或包含方案范围外的文件".into());
    }
    let tracked = utf8(git(
        worktree,
        &["ls-tree", "-r", "-z", "--name-only", "HEAD"],
        vec![],
        None,
    )?)?;
    for edit in edits {
        for existing in tracked.split_terminator('\0') {
            for (proposed_part, actual_part) in edit.path.split('/').zip(existing.split('/')) {
                if proposed_part.to_lowercase() != actual_part.to_lowercase() {
                    break;
                }
                if proposed_part != actual_part {
                    return Err("变更路径大小写与已有 Git 路径不一致，请使用原路径".into());
                }
            }
        }
    }
    let mut changes = Vec::new();
    for edit in edits {
        if read_text(worktree, &edit.path)?.as_deref() != Some(&edit.content) {
            changes.push(FileChange {
                path: edit.path.clone(),
                digest: model::digest(edit.content.as_bytes()),
            });
        }
    }
    if changes.is_empty() {
        return Err("开发结果未产生实际文件变更".into());
    }
    Ok(changes)
}

fn install_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("变更文件目录无效")?;
    let previous_mode = fs::metadata(path).ok().map(|meta| meta.permissions());
    fs::create_dir_all(parent).map_err(|_| "无法创建变更目录")?;
    let mut pending = tempfile::NamedTempFile::new_in(parent).map_err(|_| "无法创建变更文件")?;
    pending.write_all(bytes).map_err(|_| "无法写入变更文件")?;
    if let Some(mode) = previous_mode {
        pending
            .as_file()
            .set_permissions(mode)
            .map_err(|_| "无法保留文件权限")?;
    }
    pending
        .as_file()
        .sync_all()
        .map_err(|_| "无法保存变更文件")?;
    pending.persist(path).map_err(|_| "变更文件回执不明")?;
    crate::journal::sync_parent(path).map_err(|_| "变更目录回执不明")?;
    Ok(())
}

pub(super) fn save_patch(
    path: &Path,
    edits: &[FileEdit],
    changes: &[FileChange],
) -> Result<(), String> {
    use serde_json::json;
    let values: Vec<_> = changes
        .iter()
        .filter_map(|change| edits.iter().find(|edit| edit.path == change.path))
        .map(|edit| json!({"path":edit.path,"content":edit.content}))
        .collect();
    let mut bytes = serde_json::to_vec(&values).map_err(|_| "无法保存已核实的改动")?;
    bytes.push(b'\n');
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "已有同一尝试的改动回执，需核实")?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "无法保存改动回执")?;
    crate::journal::sync_parent(path).map_err(|_| "无法确认改动回执已保存")?;
    Ok(())
}

pub(super) fn patch_receipt(path: &Path, changes: &[FileChange]) -> Result<Vec<FileEdit>, String> {
    let edits: Vec<FileEdit> = model::read_json(path, task_process::OUTPUT_LIMIT as u64 * 2)?
        .ok_or("缺少上一执行的改动回执")?;
    if edits.len() != changes.len()
        || edits.iter().zip(changes).any(|(edit, change)| {
            edit.path != change.path || model::digest(edit.content.as_bytes()) != change.digest
        })
    {
        return Err("改动回执与持久化摘要不匹配".into());
    }
    Ok(edits)
}

fn changed_paths(worktree: &Path, before: &str, after: &str) -> Result<BTreeSet<String>, String> {
    let output = utf8(git(
        worktree,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            before,
            after,
            "--",
        ],
        vec![],
        None,
    )?)?;
    Ok(output.split_terminator('\0').map(str::to_owned).collect())
}

fn check_commit(
    worktree: &Path,
    commit_id: &str,
    changes: &[FileChange],
    parent: &str,
    marker: &str,
) -> Result<(), String> {
    let info = utf8(git(
        worktree,
        &["show", "-s", "--format=%P%n%s", commit_id, "--"],
        vec![],
        None,
    )?)?;
    let expected: BTreeSet<_> = changes.iter().map(|change| change.path.clone()).collect();
    if info.trim_end() != format!("{parent}\n{marker}")
        || changed_paths(worktree, parent, commit_id)? != expected
    {
        return Err("已存在提交的父提交、尝试标识或文件集合不匹配".into());
    }
    for change in changes {
        let key = format!("{commit_id}:{}", change.path);
        let bytes = git(worktree, &["cat-file", "blob", &key], vec![], None)?;
        if model::digest(&bytes) != change.digest {
            return Err("Git 提交中的文件与开发回执摘要不一致".into());
        }
    }
    Ok(())
}

/// Reconcile a known patch without invoking the Agent again. The attempt owns
/// its external index and only touches the explicit file list on the task worktree.
pub(super) fn apply_or_recover(
    flow: &Workflow,
    task: &str,
    receipt: &Path,
    expected: &[FileChange],
    marker: &str,
) -> Result<String, String> {
    symbolic_head(flow, task)?;
    apply_bound_patch(&flow.worktree, &flow.head, receipt, expected, marker)
}

fn apply_bound_patch(
    worktree: &Path,
    base: &str,
    receipt: &Path,
    expected: &[FileChange],
    marker: &str,
) -> Result<String, String> {
    let edits = patch_receipt(receipt, expected)?;
    let ref_head = commit(worktree, "HEAD")?;
    if ref_head != base {
        check_commit(worktree, &ref_head, expected, base, marker)?;
        verify_installed_files(worktree, expected)?;
        // A crash after updating HEAD and before syncing the working index
        // can leave the index at the recorded parent. Accept only that index.
        sync_index(worktree, base, &ref_head)?;
        if !changes(worktree)?.is_empty() {
            return Err("已存在提交，工作树仍有其他改动，需核实".into());
        }
        return Ok(ref_head);
    }
    let dirty = changes(worktree)?;
    for path in &dirty {
        let actual = read_text(worktree, path)?.ok_or("工作树文件被删除，需核实")?;
        if !expected
            .iter()
            .any(|change| &change.path == path && change.digest == model::digest(actual.as_bytes()))
        {
            return Err("工作树中已有不属于原尝试的改动，需核实".into());
        }
    }
    let index = tempfile::tempdir_in(worktree.parent().ok_or("工作树目录无效")?)
        .map_err(|_| "不能创建交付索引")?;
    let index_path = index.path().join("index");
    git(worktree, &["read-tree", base], vec![], Some(&index_path))?;
    for edit in &edits {
        let file = regular_path(worktree, &edit.path)?;
        let old = utf8(git(
            worktree,
            &["ls-tree", base, "--", &format!(":(literal){}", edit.path)],
            vec![],
            None,
        )?)?;
        let mode = old.split_whitespace().next().unwrap_or("100644");
        if !matches!(mode, "100644" | "100755") {
            return Err("禁止修改 Git 链接或特殊文件".into());
        }
        install_file(&file, edit.content.as_bytes())?;
        let blob = utf8(git(
            worktree,
            &["hash-object", "-w", "--stdin"],
            edit.content.as_bytes().to_vec(),
            None,
        )?)?;
        let entry = format!("{mode},{},{}", blob.trim(), edit.path);
        git(
            worktree,
            &["update-index", "--add", "--cacheinfo", &entry],
            vec![],
            Some(&index_path),
        )?;
    }
    let tree = utf8(git(worktree, &["write-tree"], vec![], Some(&index_path))?)?;
    let id = utf8(git(
        worktree,
        &[
            "-c",
            "user.name=AgentTerm",
            "-c",
            "user.email=agentterm@users.noreply.github.com",
            "commit-tree",
            tree.trim(),
            "-p",
            base,
            "-m",
            marker,
        ],
        vec![],
        None,
    )?)?;
    let id = id.trim().to_owned();
    if !model::sha(&id) {
        return Err("Git 未回传有效的产物 SHA".into());
    }
    check_commit(worktree, &id, expected, base, marker)?;
    git(worktree, &["update-ref", "HEAD", &id, base], vec![], None)?;
    sync_index(worktree, base, &id)?;
    if !changes(worktree)?.is_empty() {
        return Err("提交后仍有工作树改动，需核实".into());
    }
    Ok(id)
}

fn sync_index(worktree: &Path, base: &str, new_head: &str) -> Result<(), String> {
    let index_tree = utf8(git(worktree, &["write-tree"], vec![], None)?)?;
    let new_tree = utf8(git(
        worktree,
        &["rev-parse", &format!("{new_head}^{{tree}}")],
        vec![],
        None,
    )?)?;
    if index_tree.trim() == new_tree.trim() {
        return Ok(());
    }
    let old_tree = utf8(git(
        worktree,
        &["rev-parse", &format!("{base}^{{tree}}")],
        vec![],
        None,
    )?)?;
    if index_tree.trim() != old_tree.trim() {
        return Err("Git 暂存区已有其他改动，需核实".into());
    }
    git(worktree, &["read-tree", new_head], vec![], None)?;
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ManagedPatch {
    pub before: String,
    pub after: String,
    pub files: Vec<ManagedPatchFile>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ManagedPatchFile {
    pub path: String,
    pub sha256: String,
}

impl ManagedPatch {
    pub(crate) fn contents(&self, root: &Path) -> Result<Vec<(String, String)>, String> {
        self.files
            .iter()
            .map(|file| {
                let raw = git(
                    root,
                    &["cat-file", "blob", &format!("{}:{}", self.after, file.path)],
                    vec![],
                    None,
                )?;
                if model::digest(&raw) != file.sha256 {
                    return Err("提交产物摘要不一致".into());
                }
                Ok((file.path.clone(), utf8(raw)?))
            })
            .collect()
    }
    pub(crate) fn verify(
        &self,
        root: &Path,
        worktree: &Path,
        dispatch_id: &str,
        expected_base: &str,
        allowed: &[String],
    ) -> Result<(), String> {
        let mut unique = BTreeSet::new();
        if self.before != expected_base
            || !model::sha(&self.after)
            || self.files.is_empty()
            || self.files.iter().any(|file| {
                !allowed.contains(&file.path)
                    || !crate::task_acceptance::digest(&file.sha256)
                    || !unique.insert(file.path.to_lowercase())
            })
        {
            return Err("提交回执与冻结基线或批准文件不一致".into());
        }
        crate::task_acceptance::no_link(worktree, true)?;
        verify_worktree_branch(root, worktree, dispatch_id)?;
        if commit(worktree, "HEAD")? != self.after {
            return Err("独立工作树的提交已变化".into());
        }
        let changes: Vec<_> = self
            .files
            .iter()
            .map(|file| FileChange {
                path: file.path.clone(),
                digest: file.sha256.clone(),
            })
            .collect();
        check_commit(
            worktree,
            &self.after,
            &changes,
            expected_base,
            &format!("AgentTerm {dispatch_id}"),
        )
    }
}

pub(crate) struct ManagedWorktree {
    root: PathBuf,
    path: PathBuf,
    dispatch_id: String,
    base: String,
}

impl ManagedWorktree {
    pub(crate) fn open(
        root: &Path,
        path: &Path,
        dispatch_id: &str,
        base: &str,
    ) -> Result<Self, String> {
        let root_prefix = utf8(git(root, &["rev-parse", "--show-prefix"], vec![], None)?)?;
        if !root_prefix.trim().is_empty() || commit(root, base)? != base {
            return Err("代码工作项需要登记 Git 仓库根目录及有效基线提交".into());
        }
        if path.exists() {
            crate::task_acceptance::no_link(path, true)?;
        }
        prepare_worktree(root, dispatch_id, path, base)?;
        verify_worktree_branch(root, path, dispatch_id)?;
        if commit(path, "HEAD")? != base || !changes(path)?.is_empty() {
            return Err("工作树基线或内容已变化，请核实".into());
        }
        Ok(Self {
            root: root.into(),
            path: path.into(),
            dispatch_id: dispatch_id.into(),
            base: base.into(),
        })
    }

    pub(crate) fn inventory(&self, paths: &[String]) -> Result<String, String> {
        file_inventory(&self.path, paths)
    }

    pub(crate) fn apply(
        &self,
        allowed: &[String],
        edits: Vec<(String, String)>,
        receipt: &Path,
    ) -> Result<ManagedPatch, String> {
        let edits: Vec<_> = edits
            .into_iter()
            .map(|(path, content)| FileEdit { path, content })
            .collect();
        verify_worktree_branch(&self.root, &self.path, &self.dispatch_id)?;
        if commit(&self.path, "HEAD")? != self.base || !changes(&self.path)?.is_empty() {
            return Err("应用改动前工作树已变化，请核实".into());
        }
        for edit in &edits {
            let mut lower = edit.path.to_lowercase();
            while let Some((prefix, _)) = lower.rsplit_once('/') {
                if edits
                    .iter()
                    .any(|candidate| candidate.path.to_lowercase() == prefix)
                {
                    return Err("代码改动的文件与目录路径重叠".into());
                }
                lower = prefix.to_owned();
            }
        }
        let expected = validate_text_edits(&self.path, allowed, &edits)?;
        for change in &expected {
            let old = utf8(git(
                &self.path,
                &[
                    "ls-tree",
                    &self.base,
                    "--",
                    &format!(":(literal){}", change.path),
                ],
                vec![],
                None,
            )?)?;
            if !matches!(
                old.split_whitespace().next().unwrap_or("100644"),
                "100644" | "100755"
            ) {
                return Err("禁止修改 Git 链接或特殊文件".into());
            }
        }
        save_patch(receipt, &edits, &expected)?;
        let marker = format!("AgentTerm {}", self.dispatch_id);
        let after = apply_bound_patch(&self.path, &self.base, receipt, &expected, &marker)?;
        Ok(ManagedPatch {
            before: self.base.clone(),
            after,
            files: expected
                .into_iter()
                .map(|file| ManagedPatchFile {
                    path: file.path,
                    sha256: file.digest,
                })
                .collect(),
        })
    }
}

pub(crate) fn managed_git_base(root: &Path) -> Result<String, String> {
    if !utf8(git(root, &["rev-parse", "--show-prefix"], vec![], None)?)?
        .trim()
        .is_empty()
    {
        return Err("请登记 Git 仓库根目录以批准代码工作项".into());
    }
    commit(root, "HEAD")
}

pub(crate) fn verify_managed_candidate(
    worktree: &Path,
    expected: &str,
    artifacts: &BTreeSet<String>,
) -> Result<(), String> {
    if commit(worktree, "HEAD")? != expected
        || !git(
            worktree,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "HEAD",
                "--name-only",
                "--",
            ],
            vec![],
            None,
        )?
        .is_empty()
    {
        return Err("集成候选的提交或跟踪文件已变化".into());
    }
    let extra = utf8(git(
        worktree,
        &["ls-files", "--others", "-z"],
        vec![],
        None,
    )?)?;
    if extra
        .split_terminator('\0')
        .any(|path| !artifacts.contains(path))
    {
        return Err("候选目录出现未知文件".into());
    }
    Ok(())
}

pub(crate) fn managed_commit_is_valid(commit: &str) -> bool {
    model::sha(commit)
}

#[cfg(test)]
mod managed_tests {
    use super::*;

    #[test]
    fn managed_worktree_applies_only_approved_files_to_the_frozen_base() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("repo");
        fs::create_dir(&project).unwrap();
        git(&project, &["init", "-q"], vec![], None).unwrap();
        fs::write(project.join("main.py"), "VALUE = 12\n").unwrap();
        git(&project, &["add", "--", "main.py"], vec![], None).unwrap();
        git(
            &project,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "-qm",
                "initial",
            ],
            vec![],
            None,
        )
        .unwrap();
        let base = managed_git_base(&project).unwrap();
        fs::write(project.join("main.py"), "VALUE = 99\n").unwrap();
        let worktree_path = temp.path().join("attempt").join("worktree");
        fs::create_dir_all(worktree_path.parent().unwrap()).unwrap();
        let worktree_path = worktree_path
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap()
            .join("worktree");
        let checkout =
            ManagedWorktree::open(&project, &worktree_path, "dispatch-fixture", &base).unwrap();
        let receipt_dir = temp
            .path()
            .join("records")
            .join("a".repeat(64))
            .join("b".repeat(64))
            .join("c".repeat(48));
        fs::create_dir_all(&receipt_dir).unwrap();
        let receipt = receipt_dir.join("patch.json");
        let allowed = vec!["main.py".into()];
        assert!(checkout.inventory(&allowed).unwrap().contains("VALUE = 12"));
        assert!(
            checkout
                .apply(
                    &allowed,
                    vec![("unauthorized.txt".into(), "denied".into())],
                    &receipt
                )
                .is_err()
        );
        assert!(!receipt.exists());
        assert!(
            checkout
                .apply(
                    &["MAIN.py".into()],
                    vec![("MAIN.py".into(), "VALUE = 25\n".into())],
                    &receipt
                )
                .is_err()
        );
        assert!(!receipt.exists());
        let packet = checkout
            .apply(
                &allowed,
                vec![("main.py".into(), "VALUE = 25\n".into())],
                &receipt,
            )
            .unwrap();
        assert_eq!(packet.before, base);
        assert_ne!(packet.after, base);
        assert_eq!(managed_git_base(&project).unwrap(), base);
        assert_eq!(
            fs::read_to_string(project.join("main.py")).unwrap(),
            "VALUE = 99\n"
        );
        assert_eq!(
            fs::read_to_string(worktree_path.join("main.py")).unwrap(),
            "VALUE = 25\n"
        );
        packet
            .verify(
                &project,
                &worktree_path,
                "dispatch-fixture",
                &base,
                &allowed,
            )
            .unwrap();
        assert!(
            packet
                .verify(
                    &project,
                    &worktree_path,
                    "dispatch-fixture",
                    &base,
                    &["other.py".into()]
                )
                .is_err()
        );
        assert_eq!(
            changed_paths(&worktree_path, &base, &packet.after).unwrap(),
            BTreeSet::from(["main.py".into()])
        );
    }
}

pub(super) fn diff(flow: &Workflow) -> Result<String, String> {
    utf8(git(
        &flow.worktree,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            &flow.base,
            &flow.head,
            "--",
        ],
        vec![],
        None,
    )?)
}

/// Keep test-generated and ignored files away from the canonical worktree.
/// The fresh detached checkout runs the exact commit and remains inspectable.
pub(super) fn check_dir(flow: &Workflow, path: &Path) -> Result<PathBuf, String> {
    let root =
        fs::canonicalize(path.parent().ok_or("测试目录无效")?).map_err(|_| "测试目录不可用")?;
    let path = root.join(path.file_name().ok_or("测试目录无效")?);
    let target = git_path(&path)?;
    git(
        &flow.worktree,
        &["worktree", "add", "--detach", "--", &target, &flow.head],
        vec![],
        None,
    )?;
    if commit(&path, "HEAD")? != flow.head {
        return Err("测试目录与待验收 SHA 不一致".into());
    }
    Ok(path)
}

pub(super) fn verify_test(flow: &Workflow, checkout: &Path) -> Result<(), String> {
    if commit(checkout, "HEAD")? != flow.head
        || !git(
            checkout,
            &["diff", "HEAD", "--name-only", "--"],
            vec![],
            None,
        )?
        .is_empty()
    {
        return Err("测试执行期间修改了被验收的提交或跟踪文件".into());
    }
    Ok(())
}

pub(super) fn persist_receipt(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "执行回执已存在，需核实")?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "执行回执未完整保存")?;
    crate::journal::sync_parent(path).map_err(|_| "执行回执未完整保存")?;
    Ok(())
}
