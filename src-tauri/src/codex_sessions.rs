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
const MAX_TURNS: usize = 20;
const MAX_FRAME: usize = 512 * 1024;
const DISCONNECTED: &str = "无法连接本地 Codex 服务。请确认已启动 app-server 并使用同一账号目录。";
const STALE: &str = "当前会话或轮次已变化，请重新核实后再操作。";
const INTERRUPT_UNKNOWN: &str = "中断结果待核实，请在原会话中核对。";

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
        Self::run_with_timeout(Duration::from_secs(8), action)
    }

    fn run_with_timeout<T: Send + 'static>(
        timeout: Duration,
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
        let result = receive.recv_timeout(timeout);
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

    fn receive(&mut self) -> Result<Option<Value>, String> {
        match self.socket.read().map_err(|_| DISCONNECTED)? {
            Message::Text(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|_| DISCONNECTED.into()),
            _ => Ok(None),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"id": id, "method": method, "params": params}))?;
        for _ in 0..128 {
            let Some(mut reply) = self.receive()? else {
                continue;
            };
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

    fn turn_status(&mut self, id: &str, turn: &str) -> Result<&'static str, String> {
        let response = self.call(
            "thread/turns/list",
            json!({"threadId": id, "limit": MAX_TURNS, "sortDirection": "desc",
                   "itemsView": "notLoaded"}),
        )?;
        turn_status_from_response(&response, turn)
    }

    fn require_active_turn(
        &mut self,
        project: &Path,
        thread: &str,
        turn: &str,
    ) -> Result<(), String> {
        if !self.loaded()?.iter().any(|id| id == thread)
            || thread_status(&self.read_thread(thread)?, thread, project) != Some("active")
            || self.active_turn(thread)? != turn
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn steer(&mut self, thread: &str, turn: &str, text: &str) -> Result<(), String> {
        let reply = self
            .call(
                "turn/steer",
                json!({"threadId": thread, "expectedTurnId": turn,
                   "input": [{"type": "text", "text": text, "text_elements": []}]}),
            )
            .map_err(|_| "指令结果待核实，请在原会话中确认。".to_string())?;
        if reply["turnId"] != turn {
            return Err("指令结果待核实，请在原会话中确认。".into());
        }
        Ok(())
    }

    fn interrupt(&mut self, thread: &str, turn: &str) -> Result<(), String> {
        accept_interrupt_reply(self.call(
            "turn/interrupt",
            json!({"threadId": thread, "turnId": turn}),
        ))
    }
}

fn accept_interrupt_reply(reply: Result<Value, String>) -> Result<(), String> {
    reply.map(|_| ()).map_err(|_| INTERRUPT_UNKNOWN.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedThread {
    id: String,
    status: &'static str,
    turn_id: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnVerification {
    thread_id: String,
    turn_id: String,
    status: &'static str,
}

fn thread_in_project(thread: &Value, id: &str, project: &Path) -> bool {
    if thread["id"] != id || thread["ephemeral"] != false || !is_valid_uuid(id) {
        return false;
    }
    let Some(cwd) = thread["cwd"].as_str() else {
        return false;
    };
    let cwd = Path::new(cwd);
    cwd.is_absolute() && cwd.canonicalize().ok().as_deref() == Some(project)
}

fn thread_status(thread: &Value, id: &str, project: &Path) -> Option<&'static str> {
    if !thread_in_project(thread, id, project) {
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

fn turn_status_from_response(response: &Value, turn: &str) -> Result<&'static str, String> {
    let turns = response["data"].as_array().ok_or(STALE)?;
    if turns.len() > MAX_TURNS {
        return Err(STALE.into());
    }
    let mut matches = turns.iter().filter(|entry| entry["id"] == turn);
    let Some(entry) = matches.next() else {
        return Ok("unverified");
    };
    if matches.next().is_some() {
        return Ok("unverified");
    }
    Ok(match entry["status"].as_str() {
        Some("inProgress") => "running",
        Some("completed") => "completed",
        Some("failed") => "failed",
        Some("interrupted") => "interrupted",
        _ => "unverified",
    })
}

fn verify_turn(
    client: &mut Client,
    project: &Path,
    thread: &str,
    turn: &str,
) -> Result<TurnVerification, String> {
    if !is_valid_uuid(thread) || !is_valid_uuid(turn) {
        return Err(STALE.into());
    }
    if !client.loaded()?.iter().any(|id| id == thread) {
        return Ok(TurnVerification {
            thread_id: thread.to_owned(),
            turn_id: turn.to_owned(),
            status: "unverified",
        });
    }
    if !thread_in_project(&client.read_thread(thread)?, thread, project) {
        return Err(STALE.into());
    }
    Ok(TurnVerification {
        thread_id: thread.to_owned(),
        turn_id: turn.to_owned(),
        status: client.turn_status(thread, turn)?,
    })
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
pub fn codex_verify_turn(
    projects: tauri::State<'_, ProjectStore>,
    project_path: String,
    thread_id: String,
    turn_id: String,
) -> Result<TurnVerification, String> {
    if !is_valid_uuid(&thread_id) || !is_valid_uuid(&turn_id) {
        return Err("请核对原项目、会话与轮次。".into());
    }
    let project = crate::projects::registered_project_dir(&projects, &project_path)?;
    Proxy::run(move |client| verify_turn(client, &project, &thread_id, &turn_id))
        .map_err(|error| {
            if error == DISCONNECTED {
                "无法连接本地 Codex 服务，无法核对原轮次。请确认 Codex CLI 已安装，原会话仍在运行且本机 app-server 使用同一账号目录，然后重试；不会自动重发指令。".into()
            } else if error == "未找到可执行的 Codex CLI" {
                "未找到可执行的 Codex CLI，无法核对原轮次。请确认 Codex CLI 已安装并在原环境中可用，然后重试；不会自动重发指令。".into()
            } else if error == "无法隔离 Codex 代理进程" {
                "无法建立安全的 Codex 代理连接，未核对原轮次。请检查本机进程权限后重试，不会自动重发指令。".into()
            } else if error == STALE {
                "原会话或轮次已变化，结果待核实。请回到原 Codex 会话确认，不会自动重发指令。".into()
            } else {
                error
            }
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
        client.require_active_turn(&project, &thread_id, &turn_id)?;
        let tasks = app.state::<crate::task_commands::TaskLedgerState>();
        tasks.with_free_dispatch_slot(|| client.steer(&thread_id, &turn_id, &text))
    })
    .map_err(|error| {
        if error == DISCONNECTED {
            "连接中断，指令结果待核实。请先在原会话中核对，避免重复发送。".into()
        } else {
            error
        }
    })
}

#[tauri::command(async)]
pub fn codex_interrupt_thread(
    app: tauri::AppHandle,
    projects: tauri::State<'_, ProjectStore>,
    project_path: String,
    thread_id: String,
    turn_id: String,
) -> Result<(), String> {
    if !is_valid_uuid(&thread_id) || !is_valid_uuid(&turn_id) {
        return Err("请核对会话与轮次。".into());
    }
    let project = crate::projects::registered_project_dir(&projects, &project_path)?;
    Proxy::run({
        let project = project.clone();
        let thread_id = thread_id.clone();
        let turn_id = turn_id.clone();
        move |client| client.require_active_turn(&project, &thread_id, &turn_id)
    })?;
    let approved = app
        .dialog()
        .message(format!(
            "项目 {}\n会话 {thread_id}\n轮次 {turn_id}",
            project.display()
        ))
        .title("中断正在运行的 Codex 轮次")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "中断".into(),
            "取消".into(),
        ))
        .blocking_show();
    if !approved {
        return Err("已取消中断".into());
    }
    if crate::projects::registered_project_dir(&projects, &project_path)? != project {
        return Err(STALE.into());
    }
    Proxy::run(move |client| {
        client.require_active_turn(&project, &thread_id, &turn_id)?;
        client.interrupt(&thread_id, &turn_id)
    })
    .map_err(|error| {
        if error == DISCONNECTED {
            "连接中断，中断结果待核实。请只读核对原轮次，不要重复提交。".into()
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

    #[test]
    fn verification_maps_known_turn_states_without_exposing_content() {
        let id = "11111111-1111-4111-8111-111111111111";
        let target = "33333333-3333-4333-8333-333333333333";
        let dir = std::env::current_dir().unwrap().canonicalize().unwrap();
        let thread = json!({"id": id, "cwd": dir, "ephemeral": false,
            "status": {"type": "active", "activeFlags": []}});
        assert!(thread_in_project(&thread, id, &dir));
        assert!(!thread_in_project(&thread, id, dir.parent().unwrap()));
        let mut ephemeral = thread;
        ephemeral["ephemeral"] = json!(true);
        assert!(!thread_in_project(&ephemeral, id, &dir));

        let cases = [
            ("inProgress", "running"),
            ("completed", "completed"),
            ("failed", "failed"),
            ("interrupted", "interrupted"),
            ("cancelled", "unverified"),
        ];
        for (status, expected) in cases {
            let response = json!({"data": [
                {"id": "22222222-2222-4222-8222-222222222222", "status": "completed", "items": []},
                {"id": target, "status": status, "items": [{"type": "agentMessage", "text": "hidden"}]}
            ]});
            assert_eq!(
                turn_status_from_response(&response, target).unwrap(),
                expected
            );
        }

        let missing = json!({"data": [{"id": target, "status": "completed"}]});
        assert_eq!(
            turn_status_from_response(&missing, "22222222-2222-4222-8222-222222222222").unwrap(),
            "unverified"
        );
        let conflicting = json!({"data": [
            {"id": target, "status": "completed"},
            {"id": target, "status": "inProgress"}
        ]});
        assert_eq!(
            turn_status_from_response(&conflicting, target).unwrap(),
            "unverified"
        );
        assert_eq!(
            turn_status_from_response(&json!({}), target),
            Err(STALE.into())
        );
        let too_many = json!({"data": vec![json!({}); MAX_TURNS + 1]});
        assert_eq!(
            turn_status_from_response(&too_many, target),
            Err(STALE.into())
        );

        let verification = TurnVerification {
            thread_id: id.to_owned(),
            turn_id: target.to_owned(),
            status: "completed",
        };
        assert_eq!(
            serde_json::to_value(&verification).unwrap(),
            json!({"threadId": id, "turnId": target, "status": "completed"})
        );
    }

    #[test]
    fn interrupt_maps_an_indeterminate_reply_to_a_verification_required_result() {
        assert_eq!(accept_interrupt_reply(Ok(json!({}))), Ok(()));
        assert_eq!(
            accept_interrupt_reply(Err(DISCONNECTED.into())),
            Err(INTERRUPT_UNKNOWN.into())
        );
        assert_eq!(
            accept_interrupt_reply(Err(STALE.into())),
            Err(INTERRUPT_UNKNOWN.into())
        );
    }

    #[test]
    #[ignore = "requires the isolated Codex app-server started by the CI probe"]
    fn native_turn_steering_and_persisted_resume() {
        let phase = std::env::var("AGENTTERM_CODEX_PROBE_PHASE").unwrap();
        if phase == "ready" {
            Proxy::run_with_timeout(Duration::from_secs(2), |client| client.loaded()).unwrap();
            return;
        }
        let project =
            std::path::PathBuf::from(std::env::var_os("AGENTTERM_CODEX_PROBE_PROJECT").unwrap())
                .canonicalize()
                .unwrap();
        let identity = project.parent().unwrap().join("probe-result.json");
        if phase == "resume" {
            let saved: Value = serde_json::from_slice(&std::fs::read(identity).unwrap()).unwrap();
            Proxy::run_with_timeout(Duration::from_secs(35), move |client| {
                let thread_id = saved["threadId"].as_str().unwrap();
                assert!(!client.loaded()?.iter().any(|id| id == thread_id));
                let reply = client.call("thread/resume", json!({"threadId": thread_id}))?;
                let thread = &reply["thread"];
                assert_eq!(thread["id"], thread_id);
                assert_eq!(thread_status(thread, thread_id, &project), Some("idle"));
                let history = thread["turns"].as_array().expect("restored turns");
                assert!(history.iter().any(|turn| {
                    turn["id"] == saved["turnId"]
                        && turn["status"] == "completed"
                        && turn["items"].as_array().is_some_and(|items| {
                            items.iter().any(|item| {
                                item["type"] == "agentMessage"
                                    && item["text"] == "agentterm-test-steer-consumed"
                            })
                        })
                }));
                assert_eq!(
                    verify_turn(
                        client,
                        &project,
                        thread_id,
                        saved["turnId"].as_str().unwrap()
                    )?
                    .status,
                    "completed"
                );
                assert!(history.iter().any(|turn| {
                    turn["id"] == saved["interruptedTurnId"] && turn["status"] == "interrupted"
                }));
                assert_eq!(
                    verify_turn(
                        client,
                        &project,
                        thread_id,
                        saved["interruptedTurnId"].as_str().unwrap()
                    )?
                    .status,
                    "interrupted"
                );
                Ok(())
            })
            .unwrap();
            println!("Codex original thread, steered output, and interrupted turn restored");
            return;
        }
        assert_eq!(phase, "steer");
        let saved = Proxy::run_with_timeout(Duration::from_secs(35), move |client| {
            let cwd = project.to_string_lossy();
            let started = client.call("thread/start", json!({"cwd": cwd, "ephemeral": false}))?;
            let thread = started["thread"]["id"]
                .as_str()
                .filter(|id| is_valid_uuid(id))
                .ok_or(STALE)?;
            let previous = start_probe_turn(client, thread, "agentterm-test-first")?;
            wait_for_probe_turn(client, thread, &previous)?;
            let turn = start_probe_turn(client, thread, "agentterm-test-active")?;
            assert_ne!(turn, previous);
            let sampling = project.parent().unwrap().join("sampling-started");
            let deadline = std::time::Instant::now() + Duration::from_secs(12);
            while !sampling.exists() {
                if std::time::Instant::now() >= deadline {
                    return Err("Codex 未开始模型请求".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                verify_turn(client, &project, thread, &previous)?.status,
                "completed"
            );
            assert_eq!(
                verify_turn(client, &project, thread, &turn)?.status,
                "running"
            );
            assert_eq!(
                verify_turn(client, project.parent().unwrap(), thread, &turn),
                Err(STALE.into())
            );
            assert_eq!(
                client.require_active_turn(project.parent().unwrap(), thread, &turn),
                Err(STALE.into())
            );
            assert_eq!(
                client.require_active_turn(&project, thread, &previous),
                Err(STALE.into())
            );
            client.require_active_turn(&project, thread, &turn)?;
            client.steer(thread, &turn, "agentterm-test-steer")?;
            wait_for_probe_turn(client, thread, &turn)?;
            assert_eq!(
                verify_turn(client, &project, thread, &turn)?.status,
                "completed"
            );
            assert_eq!(
                verify_turn(
                    client,
                    &project,
                    thread,
                    "22222222-2222-4222-8222-222222222222",
                )?
                .status,
                "unverified"
            );
            let history = client.call(
                "thread/read",
                json!({"threadId": thread, "includeTurns": true}),
            )?;
            let turns = history["thread"]["turns"].as_array().expect("thread turns");
            let current = turns
                .iter()
                .find(|entry| entry["id"] == turn)
                .expect("steered turn");
            let items = current["items"].as_array().expect("turn items");
            assert!(items.iter().any(|item| item["type"] == "agentMessage"
                && item["text"] == "agentterm-test-steer-consumed"));

            let interrupted_turn =
                start_probe_turn(client, thread, "agentterm-test-interrupt-active")?;
            assert_ne!(interrupted_turn, turn);
            let interrupt_sampling = project.parent().unwrap().join("interrupt-sampling-started");
            let deadline = std::time::Instant::now() + Duration::from_secs(12);
            while !interrupt_sampling.exists() {
                if std::time::Instant::now() >= deadline {
                    return Err("Codex 未开始可中断的模型请求".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                verify_turn(client, &project, thread, &interrupted_turn)?.status,
                "running"
            );
            assert_eq!(
                client.call(
                    "turn/interrupt",
                    json!({"threadId": thread, "turnId": turn}),
                ),
                Err(STALE.into())
            );
            assert_eq!(
                verify_turn(client, &project, thread, &interrupted_turn)?.status,
                "running"
            );
            client.require_active_turn(&project, thread, &interrupted_turn)?;
            let interrupt_reply = client.interrupt(thread, &interrupted_turn);
            if let Err(error) = &interrupt_reply {
                assert_eq!(error, INTERRUPT_UNKNOWN);
            }
            std::fs::write(
                project.parent().unwrap().join("interrupt-returned"),
                b"interrupt response received",
            )
            .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            loop {
                if verify_turn(client, &project, thread, &interrupted_turn)?.status == "interrupted"
                {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    return Err("Codex 未确认原轮次已中断".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                client.require_active_turn(&project, thread, &interrupted_turn),
                Err(STALE.into())
            );
            Ok(json!({
                "threadId": thread,
                "turnId": turn,
                "interruptedTurnId": interrupted_turn
            }))
        })
        .unwrap();
        std::fs::write(identity, serde_json::to_vec(&saved).unwrap()).unwrap();
        println!(
            "Codex steered the current turn, interrupted the exact next turn, and rejected stale targets"
        );
    }

    fn start_probe_turn(client: &mut Client, thread: &str, text: &str) -> Result<String, String> {
        let reply = client.call("turn/start", json!({"threadId": thread, "input": [{"type": "text", "text": text, "text_elements": []}]}))?;
        reply["turn"]["id"]
            .as_str()
            .filter(|id| is_valid_uuid(id))
            .map(str::to_owned)
            .ok_or_else(|| STALE.into())
    }

    fn wait_for_probe_turn(client: &mut Client, thread: &str, turn: &str) -> Result<(), String> {
        for _ in 0..128 {
            let Some(event) = client.receive()? else {
                continue;
            };
            let params = &event["params"];
            if event["method"] == "turn/completed"
                && params["threadId"] == thread
                && params["turn"]["id"] == turn
            {
                assert_eq!(params["turn"]["status"], "completed");
                return Ok(());
            }
        }
        Err("缺少同一轮次的完成事件".into())
    }
}
