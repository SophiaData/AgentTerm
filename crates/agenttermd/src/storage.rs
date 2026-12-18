use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::rpc::{ControlState, SharedState};

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn data_dir() -> io::Result<PathBuf> {
    if let Some(override_dir) = std::env::var_os("AGENTTERM_DAEMON_DATA_DIR") {
        return Ok(PathBuf::from(override_dir));
    }
    let path = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定 AgentTerm 用户数据目录"))?;
    Ok(path.join("AgentTerm"))
}

pub fn runtime_dir() -> io::Result<PathBuf> {
    let directory = data_dir()?.join("daemon");
    fs::create_dir_all(&directory)?;
    Ok(directory)
}

pub fn token_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("session.token"))
}

pub fn lock_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("agenttermd.lock"))
}

pub fn endpoint_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("endpoint"))
}

pub fn state_path() -> io::Result<PathBuf> {
    Ok(runtime_dir()?.join("control-state.json"))
}

pub fn load_state() -> io::Result<ControlState> {
    let path = state_path()?;
    if !path.is_file() {
        return Ok(ControlState::default());
    }
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

pub fn save_state(state: &SharedState) -> io::Result<()> {
    let value = state
        .lock()
        .map_err(|_| io::Error::other("控制面状态不可用"))?;
    let bytes = serde_json::to_vec(&*value).map_err(io::Error::other)?;
    let path = state_path()?;
    let temporary = unique_temporary_path(&path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    replace_file(&temporary, &path)
}

pub fn write_token(path: &Path, token: &str) -> io::Result<()> {
    let temporary = unique_temporary_path(path)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    drop(file);
    replace_file(&temporary, path)?;
    Ok(())
}

fn unique_temporary_path(destination: &Path) -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let pid = std::process::id();
    let counter = format!(
        "{stamp:x}-{pid:x}-{:x}",
        TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let mut temporary = destination.to_path_buf();
    let extension = destination
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("data");
    temporary.set_extension(format!("{extension}.pending-{counter}"));
    Ok(temporary)
}

#[cfg(not(windows))]
fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(temporary, destination)
}

#[cfg(windows)]
fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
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
    if !destination.exists() {
        let result = unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        return if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
    }
    let replaced = unsafe {
        ReplaceFileW(
            to.as_ptr(),
            from.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_WRITE_THROUGH,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if replaced != 0 {
        return Ok(());
    }
    // ReplaceFileW can reject a destination briefly held by an indexing or
    // antivirus handle. MoveFileExW provides the same atomic replacement
    // contract for this local single-writer file and is the documented
    // Windows fallback.
    let fallback = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if fallback == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn read_token(path: &Path) -> io::Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "受保护文件必须是普通文件",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "受保护文件权限过宽",
            ));
        }
    }
    let mut token = String::new();
    File::open(path)?.read_to_string(&mut token)?;
    let token = token.trim().to_string();
    if token.is_empty()
        || token.len() > agentterm_core::limits::MAX_TOKEN_BYTES
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "daemon token 无效",
        ));
    }
    Ok(token)
}

pub fn random_token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let mut output = String::with_capacity(64);
    for byte in bytes {
        output.push_str(&format!("{byte:02x}"));
    }
    Ok(output)
}

pub fn daemon_id(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let id = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("daemon-{id}")
}

#[cfg(test)]
mod tests {
    use super::{daemon_id, random_token, save_state};
    use crate::rpc::new_state;
    use std::fs;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn generated_tokens_are_bounded_and_daemon_identity_is_derived() {
        let token = random_token().unwrap();
        assert_eq!(token.len(), 64);
        assert!(daemon_id(&token).starts_with("daemon-"));
    }

    #[test]
    fn save_state_replaces_the_same_file_repeatedly() {
        let _env = ENV_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("agenttermd-storage-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        unsafe {
            std::env::set_var("AGENTTERM_DAEMON_DATA_DIR", &root);
        }
        let state = new_state();
        save_state(&state).unwrap();
        state.lock().unwrap().revision = 2;
        save_state(&state).unwrap();
        let bytes = fs::read(root.join("daemon/control-state.json")).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["revision"], 2);
        unsafe {
            std::env::remove_var("AGENTTERM_DAEMON_DATA_DIR");
        }
        // The repository deletion policy keeps test directories recoverable;
        // this uniquely named directory is left for the OS temporary store.
    }
}
