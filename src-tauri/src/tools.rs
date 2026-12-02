use serde::Serialize;
use serde_json::Value;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VERSION_TIMEOUT: Duration = Duration::from_secs(3);
const QUOTA_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_VERSION_OUTPUT: usize = 500;
const MAX_QUOTA_OUTPUT: u64 = 1024 * 1024;
const MAX_NVM_VERSIONS: usize = 16;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const WINDOWS_NATIVE_EXTENSIONS: &[&str] = &["exe", "com"];
const WINDOWS_BATCH_EXTENSIONS: &[&str] = &["cmd", "bat"];

pub struct ToolDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub binaries: &'static [&'static str],
    pub version_args: &'static [&'static str],
}

pub const TOOL_DEFINITIONS: &[ToolDefinition] = &[
    ToolDefinition {
        id: "claude",
        name: "Claude Code",
        binaries: &["claude"],
        version_args: &["--version"],
    },
    ToolDefinition {
        id: "codex",
        name: "Codex",
        binaries: &["codex"],
        version_args: &["--version"],
    },
    ToolDefinition {
        id: "agy",
        name: "Agy",
        binaries: &["agy"],
        version_args: &["--version"],
    },
    ToolDefinition {
        id: "dsh",
        name: "DeepSeek Harness",
        binaries: &["dsh"],
        version_args: &["--version"],
    },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub state: ToolState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolState {
    Installed {
        path: String,
        version: Option<String>,
    },
    Missing,
    NotExecutable {
        reason: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolveResult {
    Found(PathBuf),
    NotExecutable(PathBuf),
    Missing,
}

pub fn resolve_binary(binaries: &[&str], dirs: &[PathBuf]) -> ResolveResult {
    let mut blocked: Option<PathBuf> = None;

    for dir in dirs {
        for binary in binaries {
            for file_name in candidate_file_names(binary) {
                let candidate = dir.join(file_name);
                if !candidate.is_file() {
                    continue;
                }
                if is_executable(&candidate) {
                    return ResolveResult::Found(candidate);
                }
                if blocked.is_none() {
                    blocked = Some(candidate);
                }
            }
        }
    }

    match blocked {
        Some(path) => ResolveResult::NotExecutable(path),
        None => ResolveResult::Missing,
    }
}

fn candidate_file_names(binary: &str) -> Vec<String> {
    #[cfg(not(windows))]
    {
        vec![binary.to_string()]
    }

    #[cfg(windows)]
    {
        // Never select extensionless POSIX shell shims (e.g. npm `codex`) or `.ps1`
        // files on Windows; accept an explicit `.exe` name, and otherwise prefer
        // native executables over `.cmd`/`.bat` wrappers.
        let mut names = Vec::new();
        if Path::new(binary)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                WINDOWS_NATIVE_EXTENSIONS
                    .iter()
                    .chain(WINDOWS_BATCH_EXTENSIONS.iter())
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
        {
            names.push(binary.to_string());
        }
        let mut native = Vec::new();
        let mut batch = Vec::new();
        let mut seen = Vec::new();
        let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.COM;.CMD;.BAT".to_string());
        for extension in extensions
            .split(';')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            let lower = extension.trim_start_matches('.').to_ascii_lowercase();
            if seen.contains(&lower) {
                continue;
            }
            if WINDOWS_NATIVE_EXTENSIONS.contains(&lower.as_str()) {
                seen.push(lower.clone());
                native.push(format!("{binary}.{lower}"));
            } else if WINDOWS_BATCH_EXTENSIONS.contains(&lower.as_str()) {
                seen.push(lower.clone());
                batch.push(format!("{binary}.{lower}"));
            }
        }
        for fallback in ["exe", "com", "cmd", "bat"] {
            if !seen.contains(&fallback.to_string()) {
                if WINDOWS_NATIVE_EXTENSIONS.contains(&fallback) {
                    native.push(format!("{binary}.{fallback}"));
                } else {
                    batch.push(format!("{binary}.{fallback}"));
                }
            }
        }

        names.extend(native);
        names.extend(batch);
        names
    }
}

pub fn is_windows_batch(path: &Path) -> bool {
    cfg!(windows)
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                WINDOWS_BATCH_EXTENSIONS
                    .iter()
                    .any(|item| ext.eq_ignore_ascii_case(item))
            })
}

pub fn windows_cmd_executable() -> PathBuf {
    env::var_os("ComSpec")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cmd.exe"))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                WINDOWS_NATIVE_EXTENSIONS
                    .iter()
                    .chain(WINDOWS_BATCH_EXTENSIONS.iter())
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
}

pub fn candidate_search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();

    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path));
    }
    dirs.extend(platform_extra_dirs());

    deduplicate(dirs)
}

fn platform_extra_dirs() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();

    if cfg!(windows) {
        if let Some(app_data) = env::var_os("APPDATA") {
            dirs.push(PathBuf::from(app_data).join("npm"));
        }
        if let Some(local_data) = env::var_os("LOCALAPPDATA") {
            dirs.extend(windows_local_bin_dirs(Path::new(&local_data)));
        }
        if let Some(home) = &home {
            dirs.push(home.join(".bun").join("bin"));
        }
    } else {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from(
            "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin",
        ));
        if let Some(home) = &home {
            dirs.push(home.join(".local/bin"));
            dirs.push(home.join(".npm-global/bin"));
            dirs.push(home.join(".bun/bin"));
            dirs.push(home.join(".volta/bin"));
            dirs.push(home.join(".cargo/bin"));
            dirs.push(home.join(".local/share/pnpm"));
            dirs.extend(nvm_bin_dirs(home));
        }
    }

    dirs
}

fn windows_local_bin_dirs(local_data: &Path) -> [PathBuf; 3] {
    [
        local_data.join("pnpm"),
        local_data.join("agy").join("bin"),
        local_data
            .join("Programs")
            .join("DeepSeek Harness")
            .join("resources")
            .join("runtime")
            .join("cli")
            .join("bin"),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectCommandSpec {
    pub program: PathBuf,
    pub prefix_args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Resolves Windows `dsh.cmd` bundled with DeepSeek Harness Desktop into a direct
/// `DeepSeek Harness.exe` invocation with `ELECTRON_RUN_AS_NODE=1` so child I/O
/// and job-object termination avoid an intermediate `cmd.exe` wrapper.
pub fn resolve_direct_command(tool_id: &str, binary: &Path) -> Option<DirectCommandSpec> {
    if tool_id != "dsh" || !is_windows_batch(binary) {
        return None;
    }
    let bin_dir = binary.parent()?;
    let resources_dir = bin_dir.parent()?.parent()?.parent()?;
    let app_root = resources_dir.parent()?;
    let exe = app_root.join("DeepSeek Harness.exe");
    let app_asar = resources_dir.join("app.asar");
    // Electron reads `cli.js` directly out of the `app.asar` archive file.
    let cli = app_asar
        .join("dsh")
        .join("node_modules")
        .join("@deepseek-ai")
        .join("dsh-desktop-host")
        .join("lib")
        .join("cli.js");
    if exe.is_file() && app_asar.exists() {
        Some(DirectCommandSpec {
            program: exe,
            prefix_args: vec!["--expose-internals".to_string(), cli.display().to_string()],
            env: vec![("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string())],
        })
    } else {
        None
    }
}

fn nvm_bin_dirs(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".nvm/versions/node");
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("bin"))
        .filter(|path| path.is_dir())
        .take(MAX_NVM_VERSIONS)
        .collect();

    found.sort();
    found.reverse();
    found
}

fn deduplicate(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        if dir.as_os_str().is_empty() || unique.contains(&dir) {
            continue;
        }
        unique.push(dir);
    }

    unique
}

pub fn parse_version(output: &str) -> Option<String> {
    let separators = |character: char| {
        !(character.is_ascii_alphanumeric()
            || character == '.'
            || character == '-'
            || character == '+')
    };

    for token in output.split(separators) {
        let trimmed = token.trim_start_matches('v');
        if trimmed.is_empty() {
            continue;
        }
        if let Some(version) = normalize_version(trimmed) {
            return Some(version);
        }
    }

    None
}

fn normalize_version(token: &str) -> Option<String> {
    let core_end = token.find(['-', '+']).unwrap_or(token.len());
    let core = &token[..core_end];
    let parts: Vec<&str> = core.split('.').collect();

    if parts.len() < 2 {
        return None;
    }
    if !parts
        .iter()
        .all(|part| !part.is_empty() && part.chars().all(|character| character.is_ascii_digit()))
    {
        return None;
    }

    Some(token.to_string())
}

fn read_version(tool_id: &str, path: &Path, args: &[&str]) -> Option<String> {
    let mut command = if let Some(spec) = resolve_direct_command(tool_id, path) {
        let mut direct = Command::new(&spec.program);
        direct.args(&spec.prefix_args).args(args);
        for (key, value) in &spec.env {
            direct.env(key, value);
        }
        direct
    } else if is_windows_batch(path) {
        let mut wrapped = Command::new(windows_cmd_executable());
        wrapped.arg("/D").arg("/C").arg(path).args(args);
        wrapped
    } else {
        let mut direct = Command::new(path);
        direct.args(args);
        direct
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;

    let deadline = Instant::now() + VERSION_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }

    let output = child.wait_with_output().ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();

    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&output.stderr).into_owned();
    }

    let truncated: String = text.chars().take(MAX_VERSION_OUTPUT).collect();
    parse_version(&truncated)
}

pub fn detect_tool(definition: &ToolDefinition, dirs: &[PathBuf]) -> ToolStatus {
    let state = match resolve_binary(definition.binaries, dirs) {
        ResolveResult::Found(path) => {
            let version = read_version(definition.id, &path, definition.version_args);
            ToolState::Installed {
                path: path.display().to_string(),
                version,
            }
        }
        ResolveResult::NotExecutable(path) => ToolState::NotExecutable {
            reason: format!("已找到 {}，但没有执行权限", path.display()),
        },
        ResolveResult::Missing => ToolState::Missing,
    };

    ToolStatus {
        id: definition.id,
        name: definition.name,
        state,
    }
}

pub fn detect_all(dirs: &[PathBuf]) -> Vec<ToolStatus> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = TOOL_DEFINITIONS
            .iter()
            .map(|definition| scope.spawn(move || detect_tool(definition, dirs)))
            .collect();
        handles
            .into_iter()
            .zip(TOOL_DEFINITIONS.iter())
            .map(|(handle, definition)| {
                handle.join().unwrap_or(ToolStatus {
                    id: definition.id,
                    name: definition.name,
                    state: ToolState::Missing,
                })
            })
            .collect()
    })
}

#[tauri::command(async)]
pub fn detect_tools() -> Vec<ToolStatus> {
    detect_all(&candidate_search_dirs())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyQuotaWindow {
    pub window: String,
    pub name: String,
    pub remaining_percent: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyQuotaGroup {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<AgyQuotaWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly: Option<AgyQuotaWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyQuotaSnapshot {
    pub groups: Vec<AgyQuotaGroup>,
    pub fetched_at_ms: u64,
}

fn parse_quota_window(bucket: &Value) -> Option<AgyQuotaWindow> {
    let window = bucket.get("window").and_then(Value::as_str)?.trim();
    if window.is_empty() {
        return None;
    }
    let fraction = bucket.get("remaining_fraction").and_then(Value::as_f64)?;
    if !fraction.is_finite() {
        return None;
    }
    let remaining_percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u8;
    let name = bucket
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(window)
        .to_string();
    let reset_time = bucket
        .get("reset_time")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let description = bucket
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    Some(AgyQuotaWindow {
        window: window.to_string(),
        name,
        remaining_percent,
        reset_time,
        description,
    })
}

pub fn parse_agy_quota_json(raw: &str, fetched_at_ms: u64) -> Result<AgyQuotaSnapshot, String> {
    let value: Value =
        serde_json::from_str(raw.trim()).map_err(|_| "无法解析 Agy 限额输出".to_string())?;
    let status = value.get("status").and_then(Value::as_str);
    if status != Some("SUCCESS") {
        return Err("Agy 限额查询未返回成功状态".into());
    }
    let groups_raw = value
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
        .ok_or_else(|| "Agy 限额响应缺少分组信息".to_string())?;

    let mut groups = Vec::new();
    for group in groups_raw {
        let name = group
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .unwrap_or("Gemini Models")
            .to_string();
        let description = group
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        let mut five_hour = None;
        let mut weekly = None;
        if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
            for bucket in buckets {
                let Some(parsed) = parse_quota_window(bucket) else {
                    continue;
                };
                match parsed.window.as_str() {
                    "5h" if five_hour.is_none() => five_hour = Some(parsed),
                    "weekly" if weekly.is_none() => weekly = Some(parsed),
                    _ => {}
                }
            }
        }
        if five_hour.is_some() || weekly.is_some() {
            groups.push(AgyQuotaGroup {
                name,
                description,
                five_hour,
                weekly,
            });
        }
    }

    if groups.is_empty() {
        return Err("未获取到 Agy 5 小时或周限额数据".into());
    }
    Ok(AgyQuotaSnapshot {
        groups,
        fetched_at_ms,
    })
}

fn fetch_agy_quota_with_dirs(dirs: &[PathBuf]) -> Result<AgyQuotaSnapshot, String> {
    let binary = match resolve_binary(&["agy"], dirs) {
        ResolveResult::Found(path) => path,
        ResolveResult::NotExecutable(path) => {
            return Err(format!("Agy 没有执行权限：{}", path.display()));
        }
        ResolveResult::Missing => return Err("未安装 Agy，无法查询限额".into()),
    };

    let args = ["-p", "/usage", "--output-format", "json"];
    let mut command = if is_windows_batch(&binary) {
        let mut wrapped = Command::new(windows_cmd_executable());
        wrapped.arg("/D").arg("/C").arg(&binary).args(args);
        wrapped
    } else {
        let mut direct = Command::new(&binary);
        direct.args(args);
        direct
    };
    for key in crate::sessions::ENV_BLOCKLIST {
        command.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("无法启动 Agy 限额查询：{error}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取 Agy 限额输出".to_string())?;
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.take(MAX_QUOTA_OUTPUT).read_to_end(&mut buffer);
        buffer
    });

    let deadline = Instant::now() + QUOTA_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return Err("Agy 限额查询超时，请稍后重试".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(format!("等待 Agy 限额查询失败：{error}"));
            }
        }
    };

    let bytes = reader
        .join()
        .map_err(|_| "读取 Agy 限额输出线程异常".to_string())?;
    if !status.success() {
        return Err("Agy 限额查询失败，请确认已登录 Agy".into());
    }
    let raw = String::from_utf8_lossy(&bytes);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    parse_agy_quota_json(&raw, now_ms)
}

#[tauri::command]
pub async fn get_agy_quota() -> Result<AgyQuotaSnapshot, String> {
    tauri::async_runtime::spawn_blocking(|| fetch_agy_quota_with_dirs(&candidate_search_dirs()))
        .await
        .map_err(|error| format!("Agy 限额查询线程异常：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::{
        ResolveResult, TOOL_DEFINITIONS, ToolState, detect_all, detect_tool, parse_version,
        resolve_binary,
    };
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let unique = format!(
                "agentterm-tools-{label}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|value| value.as_nanos())
                    .unwrap_or_default()
            );
            let path = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(&path).expect("temp directory should be created");
            Self(path)
        }

        fn path(&self) -> PathBuf {
            self.0.clone()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    fn write_script(dir: &TempDir, name: &str, body: &str, executable: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.path().join(name);
        std::fs::write(&path, body).expect("script should be written");
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
            .expect("permissions should be set");
        path
    }

    #[test]
    fn registry_contains_the_supported_tools() {
        let ids: Vec<&str> = TOOL_DEFINITIONS
            .iter()
            .map(|definition| definition.id)
            .collect();
        assert_eq!(ids, vec!["claude", "codex", "agy", "dsh"]);
    }

    #[test]
    fn parse_version_handles_common_cli_output() {
        assert_eq!(
            parse_version("2.0.14 (Claude Code)"),
            Some("2.0.14".to_string())
        );
        assert_eq!(
            parse_version("codex-cli 0.20.0"),
            Some("0.20.0".to_string())
        );
        assert_eq!(parse_version("agy v1.2.3"), Some("1.2.3".to_string()));
        assert_eq!(
            parse_version("0.1.0-beta.2\n"),
            Some("0.1.0-beta.2".to_string())
        );
    }

    #[test]
    fn parse_version_returns_none_without_a_version_number() {
        assert_eq!(parse_version("unknown"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("build 2024"), None);
    }

    #[test]
    fn missing_binary_is_reported_as_missing() {
        let dir = TempDir::new("missing");

        assert_eq!(
            resolve_binary(&["claude"], &[dir.path()]),
            ResolveResult::Missing
        );
    }

    #[cfg(unix)]
    #[test]
    fn executable_binary_is_found_and_version_is_read() {
        let dir = TempDir::new("installed");
        let script = write_script(&dir, "codex", "#!/bin/sh\necho 'codex-cli 0.20.0'\n", true);

        assert_eq!(
            resolve_binary(&["codex"], &[dir.path()]),
            ResolveResult::Found(script.clone())
        );

        let definition = TOOL_DEFINITIONS
            .iter()
            .find(|item| item.id == "codex")
            .expect("codex definition should exist");
        let status = detect_tool(definition, &[dir.path()]);

        assert_eq!(
            status.state,
            ToolState::Installed {
                path: script.display().to_string(),
                version: Some("0.20.0".to_string()),
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_executable_binary_is_reported_without_running_it() {
        let dir = TempDir::new("blocked");
        let script = write_script(&dir, "agy", "#!/bin/sh\necho '1.0.0'\n", false);

        assert_eq!(
            resolve_binary(&["agy"], &[dir.path()]),
            ResolveResult::NotExecutable(script.clone())
        );

        let definition = TOOL_DEFINITIONS
            .iter()
            .find(|item| item.id == "agy")
            .expect("agy definition should exist");
        let status = detect_tool(definition, &[dir.path()]);

        match status.state {
            ToolState::NotExecutable { reason } => {
                assert!(reason.contains("没有执行权限"));
                assert!(reason.contains("agy"));
            }
            other => panic!("expected not executable, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn hang_version_command_does_not_block_detection() {
        let dir = TempDir::new("slow");
        write_script(&dir, "claude", "#!/bin/sh\nsleep 30\n", true);

        let definition = TOOL_DEFINITIONS
            .iter()
            .find(|item| item.id == "claude")
            .expect("claude definition should exist");
        let started = std::time::Instant::now();
        let status = detect_tool(definition, &[dir.path()]);

        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        match status.state {
            ToolState::Installed { version, .. } => assert_eq!(version, None),
            other => panic!("expected installed without version, got {other:?}"),
        }
    }

    #[test]
    fn detect_all_reports_every_registered_tool() {
        let dir = TempDir::new("all");
        let statuses = detect_all(&[dir.path()]);

        assert_eq!(statuses.len(), TOOL_DEFINITIONS.len());
        assert!(
            statuses
                .iter()
                .all(|status| status.state == ToolState::Missing)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_finds_agy_in_default_directory_without_a_path_entry() {
        let dir = TempDir::new("agy-default");
        let local_data = dir.path().join("Local App Data");
        let agy_dir = local_data.join("agy").join("bin");
        let dirs = super::windows_local_bin_dirs(&local_data);
        let agy = TOOL_DEFINITIONS
            .iter()
            .find(|tool| tool.id == "agy")
            .unwrap();
        assert_eq!(detect_tool(agy, &dirs).state, ToolState::Missing);

        std::fs::create_dir_all(&agy_dir).unwrap();
        let binary = agy_dir.join("agy.cmd");
        std::fs::write(&binary, "@echo off\r\necho 1.5.15\r\n").unwrap();
        assert_eq!(
            detect_tool(agy, &dirs).state,
            ToolState::Installed {
                path: binary.display().to_string(),
                version: Some("1.5.15".into()),
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_explicit_path_keeps_priority_over_default_agy_installation() {
        let dir = TempDir::new("agy-path-priority");
        let custom = dir.path().join("custom");
        let local_data = dir.path().join("local");
        let agy_dir = local_data.join("agy").join("bin");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::create_dir_all(&agy_dir).unwrap();
        let custom_binary = custom.join("agy.cmd");
        std::fs::write(&custom_binary, "@echo off\r\necho 2.0.0\r\n").unwrap();
        std::fs::write(agy_dir.join("agy.cmd"), "@echo off\r\necho 1.5.15\r\n").unwrap();
        let mut dirs = vec![custom];
        dirs.extend(super::windows_local_bin_dirs(&local_data));
        let agy = TOOL_DEFINITIONS
            .iter()
            .find(|tool| tool.id == "agy")
            .unwrap();
        assert_eq!(
            detect_tool(agy, &dirs).state,
            ToolState::Installed {
                path: custom_binary.display().to_string(),
                version: Some("2.0.0".into()),
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_skips_extensionless_and_ps1_shims_and_prefers_exe_over_cmd() {
        let dir = TempDir::new("win-shim");
        std::fs::write(dir.path().join("codex"), "#!/bin/sh\necho 0.0.1\n").unwrap();
        std::fs::write(dir.path().join("codex.ps1"), "Write-Output 0.0.1\n").unwrap();
        assert_eq!(
            resolve_binary(&["codex"], &[dir.path()]),
            ResolveResult::Missing
        );

        let cmd_path = dir.path().join("codex.cmd");
        std::fs::write(&cmd_path, "@echo off\r\necho codex-cli 0.169.0\r\n").unwrap();
        assert_eq!(
            resolve_binary(&["codex"], &[dir.path()]),
            ResolveResult::Found(cmd_path.clone())
        );
        let codex_def = TOOL_DEFINITIONS
            .iter()
            .find(|item| item.id == "codex")
            .expect("codex definition should exist");
        let status = detect_tool(codex_def, &[dir.path()]);
        assert_eq!(
            status.state,
            ToolState::Installed {
                path: cmd_path.display().to_string(),
                version: Some("0.169.0".to_string()),
            }
        );

        let exe_path = dir.path().join("codex.exe");
        std::fs::write(&exe_path, b"MZ").unwrap();
        assert_eq!(
            resolve_binary(&["codex"], &[dir.path()]),
            ResolveResult::Found(exe_path)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_resolves_bundled_dsh_to_direct_electron_node_command() {
        let root = TempDir::new("dsh-bundle");
        let app_dir = root.path().join("DeepSeek Harness");
        let resources_dir = app_dir.join("resources");
        let bin_dir = resources_dir.join("runtime").join("cli").join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let exe_path = app_dir.join("DeepSeek Harness.exe");
        let asar_path = resources_dir.join("app.asar");
        let cmd_path = bin_dir.join("dsh.cmd");
        std::fs::write(&exe_path, b"MZ").unwrap();
        std::fs::write(&asar_path, b"asar").unwrap();
        std::fs::write(&cmd_path, "@echo off\r\n").unwrap();

        let spec = super::resolve_direct_command("dsh", &cmd_path)
            .expect("bundled dsh should resolve directly");
        assert_eq!(spec.program, exe_path);
        assert_eq!(spec.prefix_args[0], "--expose-internals");
        assert!(spec.prefix_args[1].ends_with("cli.js"));
        assert_eq!(
            spec.env,
            vec![("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string())]
        );
    }

    #[test]
    fn parse_agy_quota_extracts_five_hour_and_weekly_windows() {
        let raw = r#"{
            "conversation_id": "",
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "description": "Models within this group: Gemini 4 Hydrogen",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "name": "Weekly Limit Remaining",
                                    "description": "You have used some of your weekly limit.",
                                    "window": "weekly",
                                    "remaining_fraction": 0.8733670115470886,
                                    "reset_time": "2026-12-08T08:25:34Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "description": "You have used some of your 5-hour limit.",
                                    "window": "5h",
                                    "remaining_fraction": 0.489438533782959,
                                    "reset_time": "2026-12-01T13:25:34Z"
                                }
                            ]
                        }
                    ]
                }
            }
        }"#;
        let parsed = super::parse_agy_quota_json(raw, 1_764_580_000_000).unwrap();
        assert_eq!(parsed.fetched_at_ms, 1_764_580_000_000);
        assert_eq!(parsed.groups.len(), 1);
        let group = &parsed.groups[0];
        assert_eq!(group.name, "Gemini Models");
        assert_eq!(
            group.description.as_deref(),
            Some("Models within this group: Gemini 4 Hydrogen")
        );
        let five_hour = group.five_hour.as_ref().unwrap();
        assert_eq!(five_hour.remaining_percent, 49);
        assert_eq!(
            five_hour.reset_time.as_deref(),
            Some("2026-12-01T13:25:34Z")
        );
        let weekly = group.weekly.as_ref().unwrap();
        assert_eq!(weekly.remaining_percent, 87);
        assert_eq!(weekly.reset_time.as_deref(), Some("2026-12-08T08:25:34Z"));
    }

    #[test]
    fn parse_agy_quota_rejects_non_success_or_empty_groups() {
        assert!(super::parse_agy_quota_json(r#"{"status":"ERROR"}"#, 1).is_err());
        assert!(
            super::parse_agy_quota_json(
                r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#,
                1
            )
            .is_err()
        );
    }
}
