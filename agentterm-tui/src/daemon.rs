use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

fn runtime_dir() -> Result<PathBuf, String> {
    let root = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
    }
    .ok_or_else(|| "无法确定 AgentTerm 用户数据目录".to_string())?;
    Ok(root.join("AgentTerm").join("daemon"))
}

fn endpoint() -> Result<String, String> {
    let port = std::fs::read_to_string(runtime_dir()?.join("endpoint"))
        .map_err(|error| format!("无法读取 agenttermd 端口：{error}"))?;
    let port = port
        .trim()
        .parse::<u16>()
        .map_err(|_| "agenttermd 端口无效".to_string())?;
    Ok(format!("127.0.0.1:{port}"))
}

fn binary() -> String {
    std::env::var("AGENTTERM_DAEMON_BIN").unwrap_or_else(|_| {
        std::env::current_exe()
            .ok()
            .map(|path| {
                path.with_file_name(if cfg!(windows) {
                    "agenttermd.exe"
                } else {
                    "agenttermd"
                })
                .to_string_lossy()
                .into_owned()
            })
            .unwrap_or_else(|| "agenttermd".to_string())
    })
}

pub fn ensure_running() -> Result<(), String> {
    if let Ok(address) = endpoint()
        && TcpStream::connect_timeout(
            &address.parse().map_err(|_| "agenttermd 地址无效")?,
            Duration::from_millis(250),
        )
        .is_ok()
    {
        return Ok(());
    }
    Command::new(binary())
        .arg("--port")
        .arg("0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("无法自动拉起 agenttermd：{error}"))?;
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(50));
        if let Ok(address) = endpoint()
            && let Ok(address) = address.parse()
            && TcpStream::connect_timeout(&address, Duration::from_millis(250)).is_ok()
        {
            return Ok(());
        }
    }
    Err("agenttermd 启动后未在限定时间内就绪".to_string())
}
