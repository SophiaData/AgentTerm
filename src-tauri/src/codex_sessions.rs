//! One-shot connections to an existing local Codex app-server. The proxy
//! owns only its transport, never the server, the original terminal or a turn.
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tungstenite::protocol::{Message, WebSocket, WebSocketConfig};

use crate::projects::ProjectStore;
use crate::session_history::is_valid_uuid;
use crate::tools::{
    ResolveResult, candidate_search_dirs, is_windows_batch, resolve_binary, windows_cmd_executable,
};

const MAX_THREADS: usize = 50;
const MAX_FRAME: usize = 512 * 1024;
const DISCONNECTED: &str = "无法连接本地 Codex 服务。请确认已启动 app-server 并使用同一账号目录。";
const STALE: &str = "当前会话或轮次已变化，请重新核实后再操作。";

struct Pipe {
    input: ChildStdin,
    output: ChildStdout,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.output.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.input.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.input.flush()
    }
}

struct Proxy {
    child: Child,
    #[cfg(windows)]
    job: crate::sessions::WinJob,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Proxy {
    fn start() -> Result<Self, String> {
        let ResolveResult::Found(binary) = resolve_binary(&["codex"], &candidate_search_dirs())
        else {
            return Err("未找到可执行的 Codex CLI".into());
        };
        let mut command = if is_windows_batch(&binary) {
            let mut cmd = Command::new(windows_cmd_executable());
            cmd.args(["/D", "/C"]).arg(binary);
            cmd
        } else {
            Command::new(binary)
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let child = command
            .args(["app-server", "proxy"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| DISCONNECTED)?;
        #[cfg(windows)]
        let (child, job) = {
            use std::os::windows::io::AsRawHandle;
            let mut child = child;
            let job = crate::sessions::WinJob::attach(child.as_raw_handle()).map_err(|_| {
                let _ = child.kill();
                let _ = child.wait();
                "无法隔离 Codex 代理进程"
            })?;
            (child, job)
        };
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }

    fn run<T: Send + 'static>(
        action: impl FnOnce(&mut Client) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let mut proxy = Self::start()?;
        let pipe = Pipe {
            input: proxy.child.stdin.take().ok_or(DISCONNECTED)?,
            output: proxy.child.stdout.take().ok_or(DISCONNECTED)?,
        };
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = Client::connect(pipe).and_then(|mut client| action(&mut client));
            let _ = send.send(result);
        });
        let result = receive.recv_timeout(Duration::from_secs(8));
        drop(proxy);
        result.map_err(|_| DISCONNECTED.to_string())?
    }
}

struct Client {
    socket: WebSocket<Pipe>,
    next_id: u32,
}

impl Client {
    fn connect(pipe: Pipe) -> Result<Self, String> {
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME))
            .max_write_buffer_size(MAX_FRAME * 2);
        let (socket, _) =
            tungstenite::client::client_with_config("ws://localhost", pipe, Some(config))
                .map_err(|_| DISCONNECTED)?;
        let mut client = Self { socket, next_id: 0 };
        client.call(
            "initialize",
            json!({"clientInfo": {"name": "agentterm", "version": env!("CARGO_PKG_VERSION")}}),
        )?;
        client.send(json!({"method": "initialized"}))?;
        Ok(client)
    }

    fn send(&mut self, value: Value) -> Result<(), String> {
        self.socket
            .send(Message::Text(value.to_string().into()))
            .map_err(|_| DISCONNECTED.to_string())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"id": id, "method": method, "params": params}))?;
        for _ in 0..128 {
            let message = self.socket.read().map_err(|_| DISCONNECTED)?;
            let Message::Text(text) = message else {
                continue;
            };
            let mut reply: Value = serde_json::from_str(&text).map_err(|_| DISCONNECTED)?;
            if reply.get("method").is_some() || reply["id"].as_u64() != Some(id.into()) {
                continue;
            }
            if reply.get("error").is_some() {
                return Err(STALE.into());
            }
            return reply
                .get_mut("result")
                .map(Value::take)
                .ok_or_else(|| STALE.into());
        }
        Err(DISCONNECTED.into())
    }

    fn loaded(&mut self) -> Result<Vec<String>, String> {
        let response = self.call("thread/loaded/list", json!({"limit": MAX_THREADS}))?;
        let ids = response["data"].as_array().ok_or(STALE)?;
        if ids.len() > MAX_THREADS || !response["nextCursor"].is_null() {
            return Err("已加载会话过多，请先在 Codex 中关闭闲置会话再刷新。".into());
        }
        ids.iter()
            .map(|id| {
                id.as_str()
                    .filter(|id| is_valid_uuid(id))
                    .map(str::to_string)
                    .ok_or_else(|| STALE.into())
            })
            .collect()
    }

    fn read_thread(&mut self, id: &str) -> Result<Value, String> {
        let mut reply = self.call(
            "thread/read",
            json!({"threadId": id, "includeTurns": false}),
        )?;
        Ok(reply["thread"].take())
    }

    fn active_turn(&mut self, id: &str) -> Result<String, String> {
        let response = self.call(
            "thread/turns/list",
            json!({"threadId": id, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded"}),
        )?;
        let turn = &response["data"][0];
        if turn["status"] != "inProgress" {
            return Err(STALE.into());
        }
        turn["id"]
            .as_str()
            .filter(|id| is_valid_uuid(id))
            .map(str::to_owned)
            .ok_or_else(|| STALE.into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedThread {
    id: String,
    status: &'static str,
    turn_id: Option<String>,
}

fn thread_status(thread: &Value, id: &str, project: &Path) -> Option<&'static str> {
    if thread["id"] != id || thread["ephemeral"] != false || !is_valid_uuid(id) {
        return None;
    }
    let cwd = Path::new(thread["cwd"].as_str()?);
    if !cwd.is_absolute() || cwd.canonicalize().ok()?.as_path() != project {
        return None;
    }
    let status = &thread["status"];
    match status["type"].as_str()? {
        "idle" => Some("idle"),
        "active" => match status["activeFlags"].as_array()?.as_slice() {
            [] => Some("active"),
            flags if flags.iter().any(|flag| flag == "waitingOnApproval") => Some("approval"),
            flags if flags.iter().any(|flag| flag == "waitingOnUserInput") => Some("input"),
            _ => Some("unknown"),
        },
        _ => Some("unknown"),
    }
}

#[tauri::command(async)]
pub fn codex_connected_threads(
    projects: tauri::State<'_, ProjectStore>,
    project_path: String,
) -> Result<Vec<ConnectedThread>, String> {
    let project = crate::projects::registered_project_dir(&projects, &project_path)?;
    Proxy::run(move |client| {
        let mut result = Vec::new();
        for id in client.loaded()? {
            let thread = client.read_thread(&id)?;
            let Some(status) = thread_status(&thread, &id, &project) else {
                continue;
            };
            let turn_id = if status == "active" {
                client.active_turn(&id).ok()
            } else {
                None
            };
            result.push(ConnectedThread {
                id,
                status,
                turn_id,
            });
        }
        Ok(result)
    })
}

#[tauri::command(async)]
pub fn codex_steer_thread(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_path: String,
    thread_id: String,
    turn_id: String,
    text: String,
) -> Result<(), String> {
    if !is_valid_uuid(&thread_id)
        || !is_valid_uuid(&turn_id)
        || text.trim().is_empty()
        || text.chars().count() > 1000
        || text.chars().any(|ch| ch.is_control() && ch != '\n')
    {
        return Err("请核对会话、轮次及追加指令，最多 1000 字。".into());
    }
    let project = crate::projects::registered_project_dir(&projects, &project_path)?;
    let approved = app
        .dialog()
        .message(format!(
            "项目 {}\n会话 {thread_id}\n轮次 {turn_id}\n\n{text}",
            project.display()
        ))
        .title("向正在运行的 Codex 会话追加指令")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "发送".into(),
            "取消".into(),
        ))
        .blocking_show();
    if !approved {
        return Err("已取消发送".into());
    }
    if crate::projects::registered_project_dir(&projects, &project_path)? != project {
        return Err(STALE.into());
    }
    Proxy::run(move |client| {
        if !client.loaded()?.contains(&thread_id)
            || thread_status(&client.read_thread(&thread_id)?, &thread_id, &project)
                != Some("active")
            || client.active_turn(&thread_id)? != turn_id
        {
            return Err(STALE.into());
        }
        let tasks = app.state::<crate::task_commands::TaskLedgerState>();
        let reply = tasks.with_free_dispatch_slot(|| {
            client.call(
                "turn/steer",
                json!({"threadId": thread_id, "expectedTurnId": turn_id,
                       "input": [{"type": "text", "text": text, "text_elements": []}]}),
            )
        })?;
        if reply["turnId"] != turn_id {
            return Err("指令结果待核实，请在原会话中确认。".into());
        }
        Ok(())
    })
    .map_err(|error| {
        if error == DISCONNECTED {
            "连接中断，指令结果待核实。请先在原会话中核对，避免重复发送。".into()
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_requires_the_exact_project_and_thread_and_preserves_approval_state() {
        let id = "11111111-1111-4111-8111-111111111111";
        let dir = std::env::current_dir().unwrap().canonicalize().unwrap();
        let mut thread = json!({"id": id, "cwd": dir, "ephemeral": false,
            "status": {"type": "active", "activeFlags": ["waitingOnApproval"]}});
        assert_eq!(thread_status(&thread, id, &dir), Some("approval"));
        thread["status"]["activeFlags"] = json!([]);
        assert_eq!(thread_status(&thread, id, &dir), Some("active"));
        assert_eq!(thread_status(&thread, "other", &dir), None);
        assert_eq!(thread_status(&thread, id, dir.parent().unwrap()), None);
        thread["ephemeral"] = json!(true);
        assert_eq!(thread_status(&thread, id, &dir), None);
    }
}
