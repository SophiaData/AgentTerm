//! Approval gate shims that route high-risk tool calls through the inbox.
//!
//! While a Coder worker runs, AgentTerm prepends generated PATH shims and a git
//! pre-push hook. They write approval request files that the workflow runtime
//! turns into inbox approvals while it waits on the worker.

use super::*;

/// High-risk tools that receive PATH shims so their calls go through the approval gate.
const GATE_TOOLS: &[&str] = &["git", "gh", "npm", "pnpm", "cargo", "docker"];

pub(super) struct ApprovalGate {
    root: PathBuf,
    pub(super) bin_dir: PathBuf,
    pub(super) hooks_dir: PathBuf,
    pub(super) request_dir: PathBuf,
    pub(super) use_file: PathBuf,
}

pub(super) struct GateWait<'a> {
    pub(super) request_dir: &'a Path,
    pub(super) run_id: &'a str,
    pub(super) lease_epoch: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GateApprovalRequest {
    pub(super) action_type: String,
    pub(super) command: String,
}

impl ApprovalGate {
    /// Autopilot runs are unattended: a missing gate would silently start the
    /// Coder without approval shims, so refuse to start it instead.
    pub(super) fn require_unattended_gate(
        issue_id: &str,
        gate: Option<Self>,
    ) -> Result<Option<Self>, String> {
        // ASCII case-insensitive: "Autopilot:" must not slip past the marker.
        let unattended = issue_id
            .trim_start()
            .as_bytes()
            .get(.."autopilot:".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"autopilot:"));
        if gate.is_none() && unattended {
            return Err(
                "无人值守 Autopilot 运行必须启用审批门禁，但当前找不到 agenttermd 审批 gate 或可包装的受控工具；已拒绝启动 Coder"
                    .into(),
            );
        }
        Ok(gate)
    }

    pub(super) fn prepare(run_id: &str, lease_epoch: u64) -> Result<Option<Self>, String> {
        let Some(gate_binary) = gate_binary() else {
            return Ok(None);
        };
        let root = crate::storage::data_dir()
            .map_err(|error| error.to_string())?
            .join("workflow-approval-gates")
            .join(short_hash(run_id))
            .join(format!("epoch-{lease_epoch}"));
        let bin_dir = root.join("bin");
        let hooks_dir = root.join("hooks");
        let request_dir = root.join("requests");
        fs::create_dir_all(&bin_dir).map_err(|error| error.to_string())?;
        fs::create_dir_all(&hooks_dir).map_err(|error| error.to_string())?;
        fs::create_dir_all(&request_dir).map_err(|error| error.to_string())?;
        let mut wrapped = false;
        for tool in GATE_TOOLS {
            let Some(real) = resolve_on_path(&OsString::from(tool)) else {
                continue;
            };
            write_gate_shim(&bin_dir, tool, &gate_binary, &real)?;
            wrapped = true;
        }
        if !wrapped {
            // Nothing to wrap: do not leave the empty gate directories behind.
            remove_empty_gate_dirs(&root, &bin_dir, &hooks_dir, &request_dir);
            return Ok(None);
        }
        write_git_pre_push_hook(&hooks_dir, &gate_binary)?;
        Ok(Some(Self {
            use_file: root.join("approval.used"),
            root,
            bin_dir,
            hooks_dir,
            request_dir,
        }))
    }

    fn cleanup(&self) {
        for tool in GATE_TOOLS {
            let _ = fs::remove_file(shim_path(&self.bin_dir, tool));
        }
        let _ = fs::remove_file(self.hooks_dir.join("pre-push"));
        if let Ok(entries) = fs::read_dir(&self.request_dir) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|file_type| file_type.is_file()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let _ = fs::remove_file(&self.use_file);
        remove_empty_gate_dirs(
            &self.root,
            &self.bin_dir,
            &self.hooks_dir,
            &self.request_dir,
        );
    }
}

/// Removes the gate directories only while they are empty; never deletes files.
pub(super) fn remove_empty_gate_dirs(
    root: &Path,
    bin_dir: &Path,
    hooks_dir: &Path,
    request_dir: &Path,
) {
    let _ = fs::remove_dir(request_dir);
    let _ = fs::remove_dir(hooks_dir);
    let _ = fs::remove_dir(bin_dir);
    let _ = fs::remove_dir(root);
}

impl Drop for ApprovalGate {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn gate_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AGENTTERM_APPROVAL_GATE_BIN") {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let current = std::env::current_exe().ok()?;
    let stem = current.file_stem()?.to_string_lossy();
    (stem == "agenttermd").then_some(current)
}

fn shim_path(directory: &Path, tool: &str) -> PathBuf {
    #[cfg(windows)]
    {
        directory.join(format!("{tool}.cmd"))
    }
    #[cfg(not(windows))]
    {
        directory.join(tool)
    }
}

fn write_gate_shim(directory: &Path, tool: &str, gate: &Path, real: &Path) -> Result<(), String> {
    let path = shim_path(directory, tool);
    #[cfg(windows)]
    {
        let script = format!(
            "@echo off\r\n\"{}\" --approval-gate --real \"{}\" --name {tool} -- %*\r\nexit /b %ERRORLEVEL%\r\n",
            gate.display(),
            real.display()
        );
        fs::write(path, script).map_err(|error| error.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let script = format!(
            "#!/bin/sh\nexec '{}' --approval-gate --real '{}' --name {tool} -- \"$@\"\n",
            shell_quote(&gate.to_string_lossy()),
            shell_quote(&real.to_string_lossy())
        );
        fs::write(&path, script).map_err(|error| error.to_string())?;
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&path)
                .map_err(|error| error.to_string())?
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn write_git_pre_push_hook(directory: &Path, gate: &Path) -> Result<(), String> {
    let gate = gate
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\nif [ -n \"$AGENTTERM_APPROVAL_IN_PROGRESS\" ]; then exit 0; fi\nexec '{gate}' --approval-gate --approval-git-push \"$1\" \"$2\"\n"
    );
    let path = directory.join("pre-push");
    fs::write(&path, script).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&path)
            .map_err(|error| error.to_string())?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(unix)]
fn shell_quote(value: &str) -> String {
    value.replace('\'', "'\\''")
}

pub(super) fn read_gate_request(directory: &Path) -> Option<(GateApprovalRequest, String)> {
    let mut entries = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|file_type| file_type.is_file())
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let metadata = entry.metadata().ok()?;
        if metadata.len() > 32 * 1024 {
            continue;
        }
        let bytes = fs::read(entry.path()).ok()?;
        let Ok(request) = serde_json::from_slice::<GateApprovalRequest>(&bytes) else {
            continue;
        };
        let command = strip_terminal_sequences(&request.command)
            .trim()
            .chars()
            .take(4_096)
            .collect::<String>();
        if command.is_empty() {
            continue;
        }
        return Some((
            GateApprovalRequest {
                action_type: request.action_type,
                command,
            },
            entry.file_name().to_string_lossy().into_owned(),
        ));
    }
    None
}
