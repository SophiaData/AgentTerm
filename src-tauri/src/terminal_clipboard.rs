//! Terminal paste helpers for CLI agents that read attachments from disk.
//!
//! Codex CLI accepts images and files by path. The system clipboard only gives
//! the webview plain text, so clipboard images and files are materialised as
//! temp files here and the terminal pastes the quoted path (#126).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static PASTE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
const MAX_PASTED_FILE_BYTES: usize = 64 * 1024 * 1024;
const PASTE_FILE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

fn paste_directory() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("agentterm-paste");
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|error| format!("无法创建临时粘贴目录：{error}"))?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(&dir).map_err(|error| format!("无法创建临时粘贴目录：{error}"))?;
    Ok(dir)
}

/// Remove leftover paste attachments older than 24 hours. Called at startup and
/// before every write so the temp directory cannot grow without bound.
pub(crate) fn cleanup_stale_paste_files() {
    let Ok(dir) = paste_directory() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("agentterm-paste-") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let stale = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > PASTE_FILE_MAX_AGE);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn unique_paste_path(extension: &str) -> Result<PathBuf, String> {
    cleanup_stale_paste_files();
    let dir = paste_directory()?;
    let sequence = PASTE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let extension = if extension.is_empty() {
        "bin"
    } else {
        extension
    };
    Ok(dir.join(format!("agentterm-paste-{stamp}-{sequence}.{extension}")))
}

/// Only keep a short ASCII extension from the dropped file name; the temp
/// directory and the generated stem are always ours.
fn safe_extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 16
                && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_else(|| "bin".to_string())
}

fn store_dropped_file(name: Option<&str>, bytes: &[u8]) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("拖入的文件是空的，没有可粘贴的路径".to_string());
    }
    if bytes.len() > MAX_PASTED_FILE_BYTES {
        return Err("拖入的文件超过 64 MB，无法作为临时附件粘贴".to_string());
    }
    let extension = name
        .map(safe_extension)
        .unwrap_or_else(|| "bin".to_string());
    let path = unique_paste_path(&extension)?;
    std::fs::write(&path, bytes).map_err(|error| format!("无法保存拖入的文件：{error}"))?;
    Ok(path)
}

/// Encode raw RGBA pixels as a PNG file the CLI can read by path.
fn write_png(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "剪贴板图片尺寸无效".to_string())?;
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err("剪贴板图片数据不完整，无法保存".to_string());
    }
    let file = std::fs::File::create(path).map_err(|error| format!("无法创建临时图片：{error}"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("无法写入 PNG 头：{error}"))?;
    writer
        .write_image_data(rgba)
        .map_err(|error| format!("无法写入 PNG 图片：{error}"))?;
    writer
        .finish()
        .map_err(|error| format!("无法完成 PNG 图片：{error}"))?;
    Ok(())
}

#[tauri::command]
pub async fn save_terminal_dropped_file(
    name: Option<String>,
    bytes: Vec<u8>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        store_dropped_file(name.as_deref(), &bytes).map(|path| path.to_string_lossy().to_string())
    })
    .await
    .map_err(|error| format!("保存拖入文件中断：{error}"))?
}

/// Read a clipboard image (screenshot etc.) as RGBA, store it as a temp PNG and
/// return its path. Returns `None` when the clipboard holds no image.
#[tauri::command]
pub async fn save_terminal_clipboard_image(
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        let clipboard = app.clipboard();
        match clipboard.read_image() {
            Ok(image) => {
                let path = unique_paste_path("png")?;
                write_png(&path, image.rgba(), image.width(), image.height())?;
                Ok(Some(path.to_string_lossy().to_string()))
            }
            Err(_) => Ok(None),
        }
    })
    .await
    .map_err(|error| format!("读取剪贴板图片中断：{error}"))?
}

#[tauri::command]
pub async fn read_terminal_clipboard_files() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(clipboard_files)
        .await
        .map_err(|error| format!("读取剪贴板文件中断：{error}"))?
}

#[cfg(windows)]
fn clipboard_files() -> Result<Vec<String>, String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::UI::Shell::DragQueryFileW;
    // CF_HDROP is the Explorer file-list clipboard format.
    const CF_HDROP: u32 = 15;

    // Safety: the clipboard is opened and closed on this thread before any
    // handle returned by GetClipboardData is read; the HGLOBAL stays owned by
    // the clipboard while it is open.
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Ok(Vec::new());
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("无法读取剪贴板文件列表：剪贴板正被其他程序占用".to_string());
        }
        let mut files = Vec::new();
        let handle = GetClipboardData(CF_HDROP);
        if !handle.is_null() {
            let hdrop = handle as windows_sys::Win32::UI::Shell::HDROP;
            let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
            for index in 0..count {
                let length = DragQueryFileW(hdrop, index, std::ptr::null_mut(), 0) as usize;
                if length == 0 {
                    continue;
                }
                let mut buffer = vec![0u16; length + 1];
                let written =
                    DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), buffer.len() as u32) as usize;
                if written == 0 {
                    continue;
                }
                buffer.truncate(written);
                files.push(String::from_utf16_lossy(&buffer));
            }
        }
        CloseClipboard();
        Ok(files)
    }
}

#[cfg(target_os = "macos")]
fn clipboard_files() -> Result<Vec<String>, String> {
    const SCRIPT: &str = r#"
set out to ""
try
  set theList to (the clipboard as list)
  repeat with itemPath in theList
    try
      set out to out & (POSIX path of (itemPath as alias)) & linefeed
    end try
  end repeat
on error
  try
    set out to (POSIX path of (the clipboard as «class furl»)) & linefeed
  on error
    return ""
  end try
end try
return out
"#;
    let mut child = std::process::Command::new("osascript")
        .arg("-e")
        .arg(SCRIPT)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("无法读取剪贴板文件列表：{error}"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("读取剪贴板文件列表超时（3 秒）".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("无法读取剪贴板文件列表：{error}"));
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("无法读取剪贴板文件列表：{error}"))?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn clipboard_files() -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_extension_keeps_only_ascii_names() {
        assert_eq!(safe_extension("photo.PNG"), "png");
        assert_eq!(safe_extension("notes.v2.md"), "md");
        assert_eq!(safe_extension("no-extension"), "bin");
        assert_eq!(safe_extension("bad.ot/../x"), "bin");
        assert_eq!(safe_extension(""), "bin");
    }

    #[test]
    fn dropped_file_is_written_and_keeps_its_bytes() {
        let path = store_dropped_file(Some("shot.png"), &[1, 2, 3, 250]).unwrap();
        assert!(path.exists());
        assert_eq!(std::fs::read(&path).unwrap(), vec![1, 2, 3, 250]);
        assert_eq!(path.extension().unwrap(), "png");
        assert!(store_dropped_file(None, &[]).is_err());
    }

    #[test]
    fn png_encoder_writes_a_valid_header_and_rgb_pixels() {
        let path = std::env::temp_dir().join(format!(
            "agentterm-paste-png-test-{}.png",
            PASTE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let rgba = [
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        write_png(&path, &rgba, 2, 2).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&bytes[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 2);
        assert!(write_png(&path, &[0, 0, 0], 2, 2).is_err());
    }

    #[test]
    fn stale_paste_files_older_than_24h_are_cleaned() {
        let path = unique_paste_path("txt").unwrap();
        std::fs::write(&path, b"stale").unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 60 * 60);
        file.set_times(std::fs::FileTimes::new().set_modified(old))
            .unwrap();
        drop(file);
        cleanup_stale_paste_files();
        assert!(!path.exists());
    }
}
