//! Real-subprocess lifecycle E2E tests for the agenttermd binary.
//!
//! Every test spawns the compiled binary (CARGO_BIN_EXE_agenttermd) with a
//! random loopback port and an isolated temporary data directory, then talks
//! to it over real TCP HTTP / WebSocket connections. No in-process BoardService
//! is used here: the SQLite lock, the daemon single-instance lock, the worker
//! process handling and the restart recovery path are all exercised across a
//! real process boundary.
//!
//! The daemon is configured with AGENTTERM_CODER_BIN pointing at a sleeper
//! script so a dispatched Coder stays RUNNING until the test pauses the run
//! (or shuts the daemon down). Cleanup is guarded by Drop so a failing
//! assertion or a failed spawn cannot leak the daemon process or its temp
//! directory.

use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agentterm_core::automation::BotCommsQuery;
use agentterm_core::protocol;
use agentterm_core::repository::SqliteBoardRepository;
use serde_json::{Value, json};
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

const HEALTHZ_GOLDEN: &str = include_str!("../../../contracts/golden/healthz.json");
const CAPABILITIES_GOLDEN: &str = include_str!("../../../contracts/golden/capabilities.json");
const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const WAIT_TIMEOUT: Duration = Duration::from_secs(20);

struct Reply {
    status: u16,
    body: String,
}

/// Minimal HTTP/1.1 client: one new loopback connection per request, exactly
/// the framing the daemon's hand-written HTTP parser expects. Transport
/// failures are returned instead of panicking so startup probing can retry a
/// transient refused/reset connection while the listener is still coming up.
fn try_http_raw(
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> io::Result<Reply> {
    try_http_raw_with_timeout(port, method, path, token, body, Duration::from_secs(15))
}

/// Same one-shot loopback request, but bounded by a single wall-clock deadline:
/// connecting, writing the request and reading the whole response must all
/// finish before `timeout` has elapsed. The read loop re-arms the socket
/// timeout with the time left before the same deadline on every chunk, so a
/// server that trickles one byte at a time cannot keep the request alive
/// past it either. `DaemonHandle::drop` uses a short timeout so a daemon that
/// is alive and listening but wedged (or slow) cannot stall teardown for the
/// default 15 seconds.
fn try_http_raw_with_timeout(
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
    timeout: Duration,
) -> io::Result<Reply> {
    let deadline = Instant::now() + timeout;
    let remaining = || -> io::Result<Duration> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "HTTP request exceeded its wall-clock deadline",
            ))
        } else {
            Ok(left)
        }
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_write_timeout(Some(remaining()?))?;
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(body) = body {
        request.push_str("Content-Type: application/json\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    stream.write_all(request.as_bytes())?;
    let _ = stream.flush();
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        stream.set_read_timeout(Some(remaining()?))?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message.to_owned());
    let split = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| invalid("HTTP response has a header terminator"))?;
    let head =
        String::from_utf8(bytes[..split].to_vec()).map_err(|_| invalid("HTTP head is UTF-8"))?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| invalid("HTTP status line"))?;
    let body = String::from_utf8(bytes[split + 4..].to_vec())
        .map_err(|_| invalid("HTTP body is UTF-8"))?;
    Ok(Reply { status, body })
}

fn http_raw(port: u16, method: &str, path: &str, token: Option<&str>, body: Option<&str>) -> Reply {
    try_http_raw(port, method, path, token, body)
        .unwrap_or_else(|error| panic!("HTTP {method} {path} request failed: {error}"))
}

/// A JSON-RPC client over independent HTTP connections. Cloneable and Send so
/// concurrent-dispatch threads can each own their own connection.
#[derive(Clone)]
struct Client {
    port: u16,
    token: String,
}

impl Client {
    fn rpc(&self, method: &str, params: Value) -> Value {
        let request = json!({
            "jsonrpc": "2.0",
            "id": format!("e2e-{method}"),
            "method": method,
            "params": params,
        })
        .to_string();
        let reply = http_raw(self.port, "POST", "/rpc", Some(&self.token), Some(&request));
        assert_eq!(
            reply.status, 200,
            "{method} returned HTTP {}: {}",
            reply.status, reply.body
        );
        serde_json::from_str(&reply.body).unwrap_or_else(|error| {
            panic!("{method} returned invalid JSON ({error}): {}", reply.body)
        })
    }

    fn ok(&self, method: &str, params: Value) -> Value {
        let response = self.rpc(method, params);
        assert!(
            response.get("error").is_none(),
            "{method} failed: {response}"
        );
        response["result"]["value"].clone()
    }

    fn error(&self, method: &str, params: Value) -> Value {
        let response = self.rpc(method, params);
        response
            .get("error")
            .cloned()
            .unwrap_or_else(|| panic!("{method} unexpectedly succeeded: {response}"))
    }

    fn dashboard(&self) -> Value {
        self.ok(protocol::BOT_COMMS_LIST, json!({}))
    }
}

fn wait_until<T>(what: &str, timeout: Duration, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out after {timeout:?} waiting for {what}"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for_schedule_fixture_output(
    client: &Client,
    session_id: &str,
    marker: &str,
    timeout: Duration,
    terminal_queries_answered: &mut [bool; 3],
) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": session_id}),
        );
        let bytes = decode_base64(&snapshot);
        answer_pty_terminal_queries_in_bytes(
            client,
            session_id,
            &bytes,
            terminal_queries_answered,
        );
        let output = String::from_utf8_lossy(&bytes).into_owned();
        if output.contains(marker) {
            return output;
        }
        if Instant::now() >= deadline {
            let state = snapshot["session"]["state"].as_str().unwrap_or("unknown");
            let exit_code = snapshot["session"]["exitCode"].as_u64();
            panic!(
                "timed out after {timeout:?} waiting for schedule fixture marker {marker:?}: state={state}, exit_code={exit_code:?}, output={output:?}"
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Confirms the OS process recorded on a lease as `childPid` is gone, not
/// only that the dashboard stopped listing its lease. The daemon signals the
/// worker and drops its registration before the OS has necessarily finished
/// tearing the process down, so poll the process table with a bounded timeout.
fn wait_for_pid_exit(pid: u32, start_ts: u64, what: &str) {
    wait_until(what, WAIT_TIMEOUT, || {
        (!agenttermd::process::pid_alive(pid, start_ts)).then_some(())
    });
}

fn run_git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git -C {} {:?} failed:\nstdout: {}\nstderr: {}",
        cwd.display(),
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Owns the temporary directory tree for one E2E scenario: a project
/// directory, a separate seed git repository, the daemon data directory and
/// the sleeper coder script.
struct Harness {
    root: PathBuf,
    project: PathBuf,
    data_dir: PathBuf,
    sleeper: PathBuf,
}

impl Harness {
    fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "agenttermd-e2e-{label}-{}-{stamp}",
            std::process::id()
        ));
        let project = root.join("project");
        let data_dir = root.join("data");
        fs::create_dir_all(&project).expect("create project dir");
        fs::create_dir_all(&data_dir).expect("create data dir");
        let sleeper = if cfg!(windows) {
            let path = root.join("sleeper.cmd");
            fs::write(&path, "@echo off\r\nping -n 60 127.0.0.1 >NUL\r\n").expect("write sleeper");
            path
        } else {
            let path = root.join("sleeper.sh");
            fs::write(&path, "#!/bin/sh\nsleep 60\n").expect("write sleeper");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                    .expect("make sleeper executable");
            }
            path
        };
        Self {
            root,
            project,
            data_dir,
            sleeper,
        }
    }

    fn project_id(&self) -> String {
        fs::canonicalize(&self.project)
            .expect("canonical project dir")
            .to_string_lossy()
            .into_owned()
    }

    /// Seeds a git repository outside the project and attaches a linked
    /// worktree under the project directory. The project directory itself is
    /// intentionally not a git work tree: board/taskCreate then never triggers
    /// the background auto-dispatch (its git rev-parse check says no), so the
    /// test alone decides when workflow.dispatch runs.
    fn prepare_worktree(&self) -> String {
        let origin = self.seed_origin();
        self.add_worktree(&origin, "e2e/work", "wt")
    }

    /// Seeds the origin repository once and adds `count` linked worktrees,
    /// each on its own branch and directory, so concurrent dispatches do not
    /// all serialize on one worktree's lease. Returns (path, branch) pairs.
    fn prepare_worktrees(&self, count: usize) -> Vec<(String, String)> {
        let origin = self.seed_origin();
        (0..count)
            .map(|index| {
                let branch = format!("e2e/work-{index}");
                let path = self.add_worktree(&origin, &branch, &format!("wt-{index}"));
                (path, branch)
            })
            .collect()
    }

    fn seed_origin(&self) -> PathBuf {
        let origin = self.root.join("origin");
        fs::create_dir_all(&origin).expect("create origin repo dir");
        run_git(&origin, &["init", "-q"]);
        run_git(
            &origin,
            &["config", "user.email", "agentterm-e2e@example.test"],
        );
        run_git(&origin, &["config", "user.name", "AgentTerm E2E"]);
        fs::write(origin.join("README.md"), "agentterm e2e seed\n").expect("write seed file");
        run_git(&origin, &["add", "README.md"]);
        run_git(&origin, &["commit", "-q", "-m", "seed"]);
        origin
    }

    fn add_worktree(&self, origin: &Path, branch: &str, dir: &str) -> String {
        let worktree = self.project.join(dir);
        let output = Command::new("git")
            .arg("-C")
            .arg(origin)
            .args(["worktree", "add", "-q", "-b", branch])
            .arg(&worktree)
            .arg("HEAD")
            .output()
            .expect("run git worktree add");
        assert!(
            output.status.success(),
            "git worktree add failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::canonicalize(&worktree)
            .expect("canonical worktree dir")
            .to_string_lossy()
            .into_owned()
    }

    fn start_daemon(&self) -> DaemonHandle {
        self.start_daemon_with_env(&[])
    }

    fn start_daemon_with_background_pty(&self) -> DaemonHandle {
        self.start_daemon_with_env(&[("AGENTTERM_BACKGROUND_PTY", "1")])
    }

    fn start_daemon_with_env(&self, extra_env: &[(&str, &str)]) -> DaemonHandle {
        let runtime = self.data_dir.join("daemon");
        fs::create_dir_all(&runtime).expect("create daemon runtime dir");
        let endpoint_path = runtime.join("endpoint");
        let token_path = runtime.join("session.token");
        let _ = fs::remove_file(&endpoint_path);
        let _ = fs::remove_file(&token_path);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let log_path = self.root.join(format!("daemon-{stamp}.log"));
        let log = fs::File::create(&log_path).expect("create daemon log");
        let log_for_child = log.try_clone().expect("clone daemon log handle");
        drop(log);
        let mut command = Command::new(env!("CARGO_BIN_EXE_agenttermd"));
        command
            .arg("--port")
            .arg("0")
            .env("AGENTTERM_DAEMON_DATA_DIR", &self.data_dir)
            .env("AGENTTERM_MAX_CONCURRENT_WORKERS", "1")
            .env("AGENTTERM_CODER_BIN", &self.sleeper)
            .env("AGENTTERM_CODER_ARGS_JSON", "[]")
            .env_remove("AGENTTERM_BACKGROUND_PTY")
            .env_remove("AGENTTERM_SCHEDULE_TOKEN");
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_for_child))
            .spawn()
            .expect("spawn the agenttermd binary");
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if let Some(status) = child.try_wait().expect("poll daemon startup") {
                panic!(
                    "agenttermd exited during startup with {status}; log:\n{}",
                    fs::read_to_string(&log_path).unwrap_or_default()
                );
            }
            if endpoint_path.is_file() && token_path.is_file() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "agenttermd did not publish its endpoint; log:\n{}",
                fs::read_to_string(&log_path).unwrap_or_default()
            );
            thread::sleep(Duration::from_millis(20));
        }
        let port: u16 = fs::read_to_string(&endpoint_path)
            .expect("read endpoint file")
            .trim()
            .parse()
            .expect("endpoint file is a port number");
        let token = fs::read_to_string(&token_path)
            .expect("read session token")
            .trim()
            .to_owned();
        assert!(!token.is_empty(), "session token must not be empty");
        let mut handle = DaemonHandle {
            child: Some(child),
            port,
            token,
            daemon_id: String::new(),
            log_path,
            workers: Vec::new(),
        };
        let health = wait_until("agenttermd /healthz to answer", STARTUP_TIMEOUT, || {
            let reply =
                try_http_raw(handle.port, "GET", "/healthz", Some(&handle.token), None).ok()?;
            if reply.status != 200 {
                return None;
            }
            serde_json::from_str::<Value>(&reply.body).ok()
        });
        handle.daemon_id = health["daemonId"]
            .as_str()
            .expect("healthz daemonId")
            .to_owned();
        handle
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct DaemonHandle {
    child: Option<Child>,
    port: u16,
    token: String,
    daemon_id: String,
    log_path: PathBuf,
    /// `(childPid, childStartTs)` observed on a lease while the daemon ran.
    /// Drop uses them to stop a worker process group still alive after the
    /// daemon is gone, so an early panic cannot leak the 60s sleeper.
    workers: Vec<(u32, u64)>,
}

impl DaemonHandle {
    fn client(&self) -> Client {
        Client {
            port: self.port,
            token: self.token.clone(),
        }
    }

    /// The graceful stop the operator uses: the RPC only latches the stop
    /// flag, then the serve loop shuts the board down (terminating workers and
    /// joining the writer) and returns from the process entry point.
    fn stop(&mut self) {
        let response = self.client().rpc("daemon/stop", Value::Null);
        assert!(
            response.get("error").is_none(),
            "daemon/stop failed: {response}"
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = self
                .child
                .as_mut()
                .expect("daemon handle still owns its child")
                .try_wait()
                .expect("wait for agenttermd");
            match status {
                Some(status) => {
                    self.child = None;
                    assert!(
                        status.success(),
                        "agenttermd exited after daemon/stop with {status}; log:\n{}",
                        fs::read_to_string(&self.log_path).unwrap_or_default()
                    );
                    return;
                }
                None => {
                    assert!(
                        Instant::now() < deadline,
                        "agenttermd did not exit after daemon/stop; log:\n{}",
                        fs::read_to_string(&self.log_path).unwrap_or_default()
                    );
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
}

impl DaemonHandle {
    /// Records the real worker process shown on a lease (both `childPid` and
    /// `childStartTs`) so Drop can still stop it when a test panics before
    /// reaching `daemon.stop()`.
    fn track_worker(&mut self, lease: &Value) {
        let Some(pid) = lease["childPid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
        else {
            return;
        };
        // `WorktreeLease.child_start_ts` is `Option<u64>`: the daemon attaches
        // it wherever the platform reports a process start time (Windows,
        // Linux, macOS) and leaves it unset on other Unix targets. 0 is the
        // daemon's "no start-time check" value for `stop_orphan`, so cleanup
        // keeps working (and never panics) when the field is absent.
        let start_ts = lease["childStartTs"].as_u64().unwrap_or(0);
        if !self.workers.contains(&(pid, start_ts)) {
            self.workers.push((pid, start_ts));
        }
    }
}

impl Drop for DaemonHandle {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // Prefer the operator's bounded graceful stop over SIGKILL: the daemon
        // then terminates its workers (each is its own process group on Unix,
        // a Job Object on Windows) and joins its writer. Drop also runs while
        // a test is already unwinding, so every error here is ignored.
        let request = r#"{"jsonrpc":"2.0","id":"drop-stop","method":"daemon/stop","params":null}"#;
        // Start the graceful budget before sending the stop request and cap the
        // request itself: a daemon that still accepts connections on loopback
        // but is deadlocked must not be able to stretch teardown to the
        // default 15s HTTP timeout.
        let graceful = Instant::now() + Duration::from_secs(2);
        let _ = try_http_raw_with_timeout(
            self.port,
            "POST",
            "/rpc",
            Some(&self.token),
            Some(request),
            Duration::from_millis(500),
        );
        let mut exited = false;
        while Instant::now() < graceful {
            match child.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        // A killed daemon could not terminate its workers: the Unix worker is
        // its own process group, so the sleeper would otherwise outlive the
        // test for its full 60s. Stop every worker whose lease we recorded.
        for &(pid, start_ts) in &self.workers {
            if agenttermd::process::pid_alive(pid, start_ts) {
                agenttermd::process::stop_orphan(pid, start_ts);
            }
        }
    }
}

fn dispatch_params(issue_id: &str, task_id: &str, worktree_id: &str) -> Value {
    json!({
        "dispatch": {
            "issueId": issue_id,
            "taskId": task_id,
            "worktreeId": worktree_id,
            "budgets": {"maxLoops": 1, "maxTurns": 1, "maxWallSecs": 120},
        }
    })
}

fn create_task_via_rpc(client: &Client, task_id: &str, project_id: &str) {
    let task = json!({
        "id": task_id,
        "projectId": project_id,
        "title": format!("E2E task {task_id}"),
        "status": "Todo",
        "maxReviewRounds": 1,
        "reviewRound": 0,
        "humanApproved": false,
        "activeAttemptId": null,
        "writerLeaseId": null,
        "createdAt": 0,
        "updatedAt": 0,
    });
    let board = client.ok(protocol::BOARD_TASK_CREATE, json!({"task": task}));
    assert!(
        board["revision"].as_u64().is_some(),
        "taskCreate must return the new board snapshot: {board}"
    );
}

fn attach_worktree_via_rpc(
    client: &Client,
    worktree_id: &str,
    task_id: &str,
    path: &str,
    branch: &str,
) {
    let worktree = json!({
        "id": worktree_id,
        "taskId": task_id,
        "path": path,
        "branch": branch,
        "writerLeaseId": null,
        "archived": false,
    });
    let board = client.ok(
        protocol::BOARD_WORKTREE_ATTACH,
        json!({"worktree": worktree}),
    );
    assert!(
        board["worktrees"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["id"] == worktree_id)),
        "worktreeAttach must expose the attached worktree: {board}"
    );
}

/// Waits until the run is RUNNING and its lease shows the attached worker pid
/// (start_coder attaches the child after spawning and before returning).
fn wait_for_running_lease(client: &Client, run_id: &str) -> Value {
    wait_until(
        "the dispatched run to be RUNNING with a live-worker lease",
        WAIT_TIMEOUT,
        || {
            let snapshot = client.dashboard();
            let runs = snapshot["runs"].as_array()?;
            let leases = snapshot["leases"].as_array()?;
            let run = runs.iter().find(|run| run["id"] == run_id)?;
            if run["status"] != "RUNNING" {
                return None;
            }
            let lease = leases
                .iter()
                .find(|lease| lease["runId"] == run_id && lease["childPid"].is_u64())?;
            // `attach_lease_child` stores the pid and its start timestamp in
            // the same update. The lease field is optional only for Unix
            // targets without a start-time source; on the platforms this E2E
            // runs on, a missing/zero `childStartTs` would make orphan cleanup
            // skip the PID-reuse check, so wait for the real value too.
            if cfg!(any(windows, target_os = "linux", target_os = "macos"))
                && lease["childStartTs"].as_u64().is_none_or(|ts| ts == 0)
            {
                return None;
            }
            Some(lease.clone())
        },
    )
}

struct WsClient {
    socket: tungstenite::WebSocket<TcpStream>,
}

/// Why `WsClient::read` returned: a timeout must not be reported as a closed
/// socket (and vice versa), so diagnostics can tell which one happened.
enum WsRead {
    Message(Value),
    Closed,
    TimedOut,
}

impl WsClient {
    fn connect(port: u16, token: &str) -> Self {
        let address = format!("127.0.0.1:{port}");
        let mut request = format!("ws://{address}/ws")
            .into_client_request()
            .expect("build websocket request");
        request.headers_mut().insert(
            "Authorization",
            tungstenite::http::HeaderValue::from_str(&format!("Bearer {token}"))
                .expect("websocket authorization header"),
        );
        let stream = TcpStream::connect(&address).expect("connect websocket");
        let (mut socket, _response) =
            tungstenite::client::client(request, stream).expect("complete websocket handshake");
        socket
            .get_mut()
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("set websocket read timeout");
        Self { socket }
    }

    fn send(&mut self, value: Value) {
        self.socket
            .send(Message::Text(value.to_string().into()))
            .expect("send websocket message");
        let _ = self.socket.flush();
    }

    fn read(&mut self, timeout: Duration) -> WsRead {
        let deadline = Instant::now() + timeout;
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    return WsRead::Message(
                        serde_json::from_str(text.as_str()).expect("websocket text is JSON"),
                    );
                }
                Ok(Message::Close(_)) => return WsRead::Closed,
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return WsRead::Closed;
                }
                Err(error) => panic!("websocket read failed: {error}"),
            }
            if Instant::now() >= deadline {
                return WsRead::TimedOut;
            }
        }
    }

    fn hello(&mut self) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": "hello-e2e", "method": "hello", "params": {}}));
        let response = match self.read(Duration::from_secs(5)) {
            WsRead::Message(response) => response,
            WsRead::TimedOut => panic!("timed out waiting for the hello response"),
            WsRead::Closed => panic!("websocket closed before the hello response"),
        };
        assert_eq!(response["id"], "hello-e2e");
        assert!(response.get("error").is_none(), "hello failed: {response}");
        response
    }

    fn read_event(&mut self, method: &str, timeout: Duration) -> Value {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let message = match self.read(remaining) {
                WsRead::Message(message) => message,
                WsRead::TimedOut => {
                    panic!("timed out waiting for websocket event {method}")
                }
                WsRead::Closed => {
                    panic!("websocket closed while waiting for websocket event {method}")
                }
            };
            if message.get("method").and_then(Value::as_str) == Some(method) {
                return message;
            }
        }
    }

    fn request(&mut self, id: &str, method: &str, params: Value) -> Value {
        self.send(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let message = match self.read(remaining) {
                WsRead::Message(message) => message,
                WsRead::TimedOut => panic!("timed out waiting for websocket response {id}"),
                WsRead::Closed => panic!("websocket closed while waiting for response {id}"),
            };
            if message.get("id").and_then(Value::as_str) == Some(id) {
                return message;
            }
        }
    }

    fn close(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

fn read_ws_message(ws: &mut WsClient, what: &str) -> Value {
    match ws.read(WAIT_TIMEOUT) {
        WsRead::Message(message) => message,
        WsRead::TimedOut => panic!("timed out waiting for {what}"),
        WsRead::Closed => panic!("websocket closed while waiting for {what}"),
    }
}

fn decode_pty_output_event(
    message: &Value,
    session_id: &str,
    subscription_id: &str,
    next_offset: &mut u64,
) -> Vec<u8> {
    assert_eq!(message["method"], protocol::BACKGROUND_PTY_OUTPUT);
    let params = &message["params"];
    assert_eq!(params["sessionId"], session_id);
    assert_eq!(params["subscriptionId"], subscription_id);
    let start_offset = params["startOffset"].as_u64().expect("output startOffset");
    let end_offset = params["endOffset"].as_u64().expect("output endOffset");
    assert_eq!(
        start_offset, *next_offset,
        "stream offsets must be contiguous without gaps or duplicates"
    );
    let bytes = decode_base64(params);
    assert_eq!(bytes.len() as u64, end_offset - start_offset);
    assert!(bytes.len() <= agenttermd::background_pty::MAX_STREAM_CHUNK_BYTES);
    *next_offset = end_offset;
    bytes
}

#[test]
fn process_e2e_startup_auth_and_health_share_the_golden_contract() {
    let harness = Harness::new("health");
    // The shared golden pins the stable baseline contract. The default-on
    // background PTY capability is verified separately below.
    let mut daemon = harness.start_daemon_with_env(&[("AGENTTERM_BACKGROUND_PTY", "0")]);
    let golden_health: Value = serde_json::from_str(HEALTHZ_GOLDEN).expect("healthz golden JSON");
    let golden_caps: Value =
        serde_json::from_str(CAPABILITIES_GOLDEN).expect("capabilities golden JSON");

    // Missing or wrong Bearer tokens are rejected before any route runs.
    for path in ["/healthz", "/capabilities"] {
        let missing = http_raw(daemon.port, "GET", path, None, None);
        assert_eq!(
            missing.status, 401,
            "{path} without a token must be rejected: {}",
            missing.body
        );
        assert_eq!(
            serde_json::from_str::<Value>(&missing.body).expect("error body JSON")["error"],
            "需要有效的 Bearer token"
        );
        let wrong = http_raw(daemon.port, "GET", path, Some("not-the-token"), None);
        assert_eq!(
            wrong.status, 401,
            "{path} with a wrong token must be rejected: {}",
            wrong.body
        );
    }
    let anonymous_rpc = http_raw(
        daemon.port,
        "POST",
        "/rpc",
        None,
        Some(r#"{"jsonrpc":"2.0","id":"x","method":"hello","params":{}}"#),
    );
    assert_eq!(anonymous_rpc.status, 401);

    // /identity stays unauthenticated on purpose, but only exposes a digest.
    let identity = http_raw(daemon.port, "GET", "/identity", None, None);
    assert_eq!(identity.status, 200);
    let identity_json: Value = serde_json::from_str(&identity.body).expect("identity body JSON");
    assert_eq!(identity_json["daemonId"], daemon.daemon_id.as_str());

    // /healthz must equal the shared golden fixture once the runtime daemonId
    // is substituted for the fixture placeholder.
    let health_reply = http_raw(daemon.port, "GET", "/healthz", Some(&daemon.token), None);
    assert_eq!(health_reply.status, 200, "{}", health_reply.body);
    let mut health: Value = serde_json::from_str(&health_reply.body).expect("healthz JSON");
    assert_eq!(health["daemonId"], daemon.daemon_id.as_str());
    health["daemonId"] = golden_health["daemonId"].clone();
    assert_eq!(health, golden_health);

    let caps_reply = http_raw(
        daemon.port,
        "GET",
        "/capabilities",
        Some(&daemon.token),
        None,
    );
    assert_eq!(caps_reply.status, 200, "{}", caps_reply.body);
    let mut caps: Value = serde_json::from_str(&caps_reply.body).expect("capabilities JSON");
    let runtime_caps = caps.clone();
    assert_eq!(caps["daemonId"], daemon.daemon_id.as_str());
    caps["daemonId"] = golden_caps["daemonId"].clone();
    assert_eq!(caps, golden_caps);

    // /healthz and /capabilities agree on the protocol version and features.
    assert_eq!(health["protocolVersion"], caps["protocolVersion"]);
    assert_eq!(health["features"], caps["features"]);

    // The JSON-RPC handshake reports exactly what /capabilities advertises.
    let client = daemon.client();
    let hello = client.rpc("hello", json!({}));
    assert!(hello.get("error").is_none(), "hello failed: {hello}");
    assert_eq!(hello["result"]["kind"], "Capabilities");
    assert_eq!(hello["result"]["value"], runtime_caps);
    let capabilities_rpc = client.rpc("capabilities", json!({}));
    assert_eq!(capabilities_rpc["result"]["value"], runtime_caps);
    daemon.stop();
}

#[test]
fn process_e2e_concurrent_dispatch_over_real_http_connections_admits_only_one_run() {
    let harness = Harness::new("limit");
    let worktrees = harness.prepare_worktrees(4);
    let project_id = harness.project_id();
    let mut daemon = harness.start_daemon();
    let client = daemon.client();
    for (index, (path, branch)) in worktrees.iter().enumerate() {
        create_task_via_rpc(&client, &format!("task-limit-{index}"), &project_id);
        attach_worktree_via_rpc(
            &client,
            &format!("wt-limit-{index}"),
            &format!("task-limit-{index}"),
            path,
            branch,
        );
    }

    // Four independent HTTP clients (one fresh loopback connection each)
    // dispatch four different issues against four distinct worktrees at once,
    // released together by a barrier. The worktree leases never collide, so
    // the only shared limit is the global AGENTTERM_MAX_CONCURRENT_WORKERS=1.
    let barrier = Arc::new(Barrier::new(4));
    let responses: Vec<Value> = thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|index| {
                let client = daemon.client();
                let issue_id = format!("issue-limit-{index}");
                let task_id = format!("task-limit-{index}");
                let worktree_id = format!("wt-limit-{index}");
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    barrier.wait();
                    client.rpc(
                        protocol::WORKFLOW_DISPATCH,
                        dispatch_params(&issue_id, &task_id, &worktree_id),
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("dispatch thread"))
            .collect()
    });

    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for response in &responses {
        match response.get("error") {
            Some(error) => {
                assert_eq!(error["code"], protocol::ERR_LIMIT_EXCEEDED, "{error}");
                assert_eq!(error["retryable"], false);
                rejected.push(response.clone());
            }
            None => {
                assert_eq!(response["result"]["kind"], "WorkflowDispatch", "{response}");
                accepted.push(response["result"]["value"].clone());
            }
        }
    }
    assert_eq!(
        accepted.len(),
        1,
        "exactly one concurrent dispatch may be admitted: {responses:?}"
    );
    assert_eq!(rejected.len(), 3);
    let dispatch = &accepted[0];
    assert_eq!(dispatch["created"].as_bool(), Some(true));
    assert_eq!(dispatch["run"]["status"], "RUNNING");
    let run_id = dispatch["run"]["id"]
        .as_str()
        .expect("accepted dispatch run id")
        .to_owned();
    let lease_epoch = dispatch["lease"]["leaseEpoch"]
        .as_u64()
        .expect("accepted dispatch lease epoch");
    assert_eq!(dispatch["lease"]["runId"], run_id.as_str());
    // The admitted dispatch is one of the four distinct worktrees, and its
    // run, lease and worktree agree on the same index.
    let accepted_issue = dispatch["run"]["issueId"]
        .as_str()
        .expect("accepted dispatch issueId");
    let accepted_index = accepted_issue
        .strip_prefix("issue-limit-")
        .expect("accepted dispatch belongs to one of the four attempted issues");
    assert!(accepted_index.parse::<usize>().is_ok_and(|index| index < 4));
    let expected_task_id = format!("task-limit-{accepted_index}");
    let expected_worktree_id = format!("wt-limit-{accepted_index}");
    assert_eq!(dispatch["run"]["taskId"], expected_task_id.as_str());
    assert_eq!(dispatch["run"]["worktreeId"], expected_worktree_id.as_str());
    assert_eq!(
        dispatch["lease"]["worktreeId"],
        expected_worktree_id.as_str()
    );

    let lease = wait_for_running_lease(&client, &run_id);
    assert_eq!(lease["leaseEpoch"], lease_epoch);
    assert_eq!(lease["worktreeId"], expected_worktree_id.as_str());
    assert_eq!(lease["ownerRole"], "CODER");
    assert!(
        lease["childPid"].as_u64().is_some_and(|pid| pid > 0),
        "the real coder subprocess pid must be attached: {lease}"
    );
    daemon.track_worker(&lease);

    let snapshot = client.dashboard();
    let runs = snapshot["runs"].as_array().expect("runs array");
    let leases = snapshot["leases"].as_array().expect("leases array");
    assert_eq!(runs.len(), 1, "only one run may exist: {snapshot}");
    assert_eq!(leases.len(), 1, "only one lease may exist: {snapshot}");
    assert_eq!(runs[0]["id"], run_id.as_str());
    assert_eq!(runs[0]["status"], "RUNNING");
    assert_eq!(leases[0]["runId"], run_id.as_str());
    // No orphan lease (every lease has its run) and no orphan run (every run
    // has its lease).
    assert!(
        runs.iter()
            .all(|run| leases.iter().any(|lease| lease["runId"] == run["id"]))
    );
    assert!(
        leases
            .iter()
            .all(|lease| runs.iter().any(|run| run["id"] == lease["runId"]))
    );

    // Pausing with the current epoch stops the sleeper worker and releases
    // the lease; the real daemon then has no leftover run or lease.
    let paused = client.ok(
        protocol::WORKFLOW_PAUSE,
        json!({"runId": run_id, "leaseEpoch": lease_epoch, "reason": "E2E_DISPATCH_CLEANUP"}),
    );
    assert_eq!(paused["run"]["status"], "PAUSED");
    let after = client.dashboard();
    assert!(
        after["leases"]
            .as_array()
            .expect("leases array")
            .iter()
            .all(|lease| lease["runId"] != run_id.as_str()),
        "workflow.pause must release the lease: {after}"
    );
    let worker_pid = u32::try_from(lease["childPid"].as_u64().expect("worker pid"))
        .expect("worker pid fits u32");
    let worker_start_ts = lease["childStartTs"].as_u64().unwrap_or(0);
    wait_for_pid_exit(
        worker_pid,
        worker_start_ts,
        "the paused concurrent-dispatch worker process to exit",
    );
    daemon.stop();
}

#[test]
fn process_e2e_restart_recovers_a_retained_lease_into_an_interrupted_run() {
    let harness = Harness::new("restart");
    let worktree_path = harness.prepare_worktree();
    let project_id = harness.project_id();
    let mut daemon = harness.start_daemon();
    let first_daemon_id = daemon.daemon_id.clone();
    let client = daemon.client();
    create_task_via_rpc(&client, "task-restart", &project_id);
    attach_worktree_via_rpc(
        &client,
        "wt-restart",
        "task-restart",
        &worktree_path,
        "e2e/work",
    );
    let dispatch = client.ok(
        protocol::WORKFLOW_DISPATCH,
        dispatch_params("issue-restart", "task-restart", "wt-restart"),
    );
    let run_id = dispatch["run"]["id"]
        .as_str()
        .expect("dispatched run id")
        .to_owned();
    let lease_epoch = dispatch["lease"]["leaseEpoch"]
        .as_u64()
        .expect("dispatched lease epoch");
    let lease = wait_for_running_lease(&client, &run_id);
    assert_eq!(lease["leaseEpoch"], lease_epoch);
    assert_eq!(lease["worktreeId"], "wt-restart");
    daemon.track_worker(&lease);

    // Graceful stop terminates the worker but leaves the run RUNNING and its
    // lease row retained in SQLite: shutdown returns before any status write.
    daemon.stop();

    {
        let repository =
            SqliteBoardRepository::open(harness.data_dir.join("agentterm-board.sqlite3"))
                .expect("open the stopped daemon's SQLite file");
        let persisted = repository
            .list_bot_comms(&BotCommsQuery::default())
            .expect("read the persisted bot comms snapshot");
        let persisted = serde_json::to_value(&persisted).expect("snapshot to JSON");
        let persisted_run = persisted["runs"]
            .as_array()
            .expect("persisted runs")
            .iter()
            .find(|run| run["id"] == run_id.as_str())
            .expect("the run is persisted across the stop");
        assert_eq!(
            persisted_run["status"], "RUNNING",
            "shutdown must retain the run for recovery: {persisted_run}"
        );
        let persisted_lease = persisted["leases"]
            .as_array()
            .expect("persisted leases")
            .iter()
            .find(|lease| lease["runId"] == run_id.as_str())
            .expect("the lease must be retained while the daemon is stopped");
        assert_eq!(persisted_lease["leaseEpoch"], lease_epoch);
        assert_eq!(persisted_lease["worktreeId"], "wt-restart");
    }

    // A brand new daemon process pointed at the same data directory runs
    // orphan recovery during BoardService::open before it starts serving.
    let mut restarted = harness.start_daemon();
    assert_ne!(
        restarted.daemon_id, first_daemon_id,
        "a restart is a new daemon instance with its own token-derived id"
    );
    let client = restarted.client();
    let recovered = wait_until(
        "startup recovery to interrupt the run and delete its lease",
        WAIT_TIMEOUT,
        || {
            let snapshot = client.dashboard();
            let runs = snapshot["runs"].as_array()?;
            let run = runs.iter().find(|run| run["id"] == run_id.as_str())?;
            if run["status"] != "INTERRUPTED" {
                return None;
            }
            Some(snapshot)
        },
    );
    let runs = recovered["runs"].as_array().expect("runs array");
    let run = runs
        .iter()
        .find(|run| run["id"] == run_id.as_str())
        .expect("recovered run");
    assert_eq!(run["pauseReason"], "ORPHAN_RECOVERED");
    assert!(
        recovered["leases"]
            .as_array()
            .expect("leases array")
            .iter()
            .all(|lease| lease["runId"] != run_id.as_str()),
        "orphan recovery must delete the recovered lease: {recovered}"
    );
    let comms = recovered["comms"].as_array().expect("comms array");
    let orphan_comm = comms
        .iter()
        .find(|comm| {
            comm["idempotencyKey"]
                .as_str()
                .is_some_and(|key| key.starts_with("orphan-recovery:"))
        })
        .expect("orphan recovery must record a system comm");
    assert!(
        orphan_comm["idempotencyKey"]
            .as_str()
            .expect("orphan comm key")
            .starts_with(&format!("orphan-recovery:{}:", restarted.daemon_id)),
        "the idempotency key must name the recovering daemon: {orphan_comm}"
    );
    let payload: Value = serde_json::from_str(
        orphan_comm["payloadJson"]
            .as_str()
            .expect("orphan comm payload"),
    )
    .expect("orphan comm payload JSON");
    assert_eq!(payload["kind"], "orphan_lease_recovered");
    assert_eq!(payload["worktreeId"], "wt-restart");
    assert_eq!(payload["leaseEpoch"], lease_epoch);
    assert_eq!(payload["autoRestarted"], false);

    // The old epoch can never be replayed once its lease was recovered: the
    // pause is refused as stale and the recovered run stays INTERRUPTED.
    let replay = client.error(
        protocol::WORKFLOW_PAUSE,
        json!({"runId": run_id, "leaseEpoch": lease_epoch, "reason": "E2E_OLD_EPOCH_RETRY"}),
    );
    assert_eq!(replay["code"], protocol::ERR_STALE_LEASE);
    assert_eq!(replay["retryable"], false);
    let after_replay = client.dashboard();
    let run = after_replay["runs"]
        .as_array()
        .expect("runs array")
        .iter()
        .find(|run| run["id"] == run_id.as_str())
        .expect("recovered run")
        .clone();
    assert_eq!(run["status"], "INTERRUPTED");
    assert!(
        after_replay["leases"]
            .as_array()
            .expect("leases array")
            .iter()
            .all(|lease| lease["runId"] != run_id.as_str())
    );
    restarted.stop();
}

#[test]
fn process_e2e_same_epoch_expired_lease_is_released_by_workflow_pause() {
    let harness = Harness::new("expired");
    let worktree_path = harness.prepare_worktree();
    let project_id = harness.project_id();
    let mut daemon = harness.start_daemon();
    let client = daemon.client();
    create_task_via_rpc(&client, "task-expired", &project_id);
    attach_worktree_via_rpc(
        &client,
        "wt-expired",
        "task-expired",
        &worktree_path,
        "e2e/work",
    );
    let dispatch = client.ok(
        protocol::WORKFLOW_DISPATCH,
        dispatch_params("issue-expired", "task-expired", "wt-expired"),
    );
    let run_id = dispatch["run"]["id"]
        .as_str()
        .expect("dispatched run id")
        .to_owned();
    let lease_epoch = dispatch["lease"]["leaseEpoch"]
        .as_u64()
        .expect("dispatched lease epoch");
    let lease = wait_for_running_lease(&client, &run_id);
    assert_eq!(lease["leaseEpoch"], lease_epoch);
    assert_eq!(lease["worktreeId"], "wt-expired");
    daemon.track_worker(&lease);

    // Simulate the lease clock running past expires_at while the worker and
    // its registration are still alive. Setting expires_at to 0 also stops the
    // daemon heartbeat from renewing it (it only renews unexpired leases), so
    // the expired state is stable rather than a race with the heartbeat.
    {
        let repository =
            SqliteBoardRepository::open(harness.data_dir.join("agentterm-board.sqlite3"))
                .expect("open the daemon's SQLite file");
        let expired = repository
            .heartbeat_worktree_lease("wt-expired", &run_id, lease_epoch, 0, 0)
            .expect("force the retained lease to be expired");
        assert_eq!(expired.expires_at, 0);
        let observed = repository
            .assert_run_worktree_lease_allow_expired(&run_id, lease_epoch)
            .expect("the same-epoch lease is still readable when expired");
        assert_eq!(observed.lease_epoch, lease_epoch);
        assert_eq!(observed.expires_at, 0);
    }

    // A different epoch is still refused and leaves the retained lease alone.
    let wrong_epoch = client.error(
        protocol::WORKFLOW_PAUSE,
        json!({"runId": run_id, "leaseEpoch": lease_epoch + 1, "reason": "E2E_WRONG_EPOCH"}),
    );
    assert_eq!(wrong_epoch["code"], protocol::ERR_STALE_LEASE);
    let still = client.dashboard();
    let still_run = still["runs"]
        .as_array()
        .expect("runs array")
        .iter()
        .find(|run| run["id"] == run_id.as_str())
        .expect("the run is still present")
        .clone();
    assert_eq!(still_run["status"], "RUNNING");
    assert!(
        still["leases"]
            .as_array()
            .expect("leases array")
            .iter()
            .any(|lease| lease["runId"] == run_id.as_str() && lease["leaseEpoch"] == lease_epoch),
        "a wrong-epoch pause must not delete the expired retained lease: {still}"
    );

    // Retrying workflow.pause with the same runId and leaseEpoch is the
    // operator recovery for an expired retained lease: the live worker is
    // terminated, the run is paused and the lease is released.
    let paused = client.ok(
        protocol::WORKFLOW_PAUSE,
        json!({"runId": run_id, "leaseEpoch": lease_epoch, "reason": "E2E_EXPIRED_RETRY"}),
    );
    assert_eq!(paused["run"]["status"], "PAUSED");
    assert_eq!(paused["run"]["pauseReason"], "E2E_EXPIRED_RETRY");
    let after = client.dashboard();
    assert!(
        after["leases"]
            .as_array()
            .expect("leases array")
            .iter()
            .all(|lease| lease["runId"] != run_id.as_str()),
        "the same-epoch retry must release the expired retained lease: {after}"
    );
    let final_run = after["runs"]
        .as_array()
        .expect("runs array")
        .iter()
        .find(|run| run["id"] == run_id.as_str())
        .expect("the paused run")
        .clone();
    assert_eq!(final_run["status"], "PAUSED");
    assert_eq!(final_run["pauseReason"], "E2E_EXPIRED_RETRY");
    let worker_pid = u32::try_from(lease["childPid"].as_u64().expect("worker pid"))
        .expect("worker pid fits u32");
    let worker_start_ts = lease["childStartTs"].as_u64().unwrap_or(0);
    wait_for_pid_exit(
        worker_pid,
        worker_start_ts,
        "the expired-lease retry worker process to exit",
    );
    daemon.stop();
}

#[test]
fn process_e2e_websocket_events_resume_after_reconnect_and_restart_without_revision_loss() {
    let harness = Harness::new("websocket");
    let project_id = harness.project_id();
    let mut daemon = harness.start_daemon();
    let client = daemon.client();
    let initial = client.ok(protocol::BOARD_SNAPSHOT, json!({}));
    let r0 = initial["revision"].as_u64().expect("initial revision");
    assert_eq!(initial["tasks"].as_array().map(Vec::len), Some(0));

    // First connection: the server requires hello before forwarding events.
    let mut first = WsClient::connect(daemon.port, &daemon.token);
    let hello = first.hello();
    assert_eq!(hello["result"]["kind"], "Capabilities");
    assert_eq!(hello["result"]["value"]["protocolVersion"], 1);

    create_task_via_rpc(&client, "task-ws-1", &project_id);
    let event1 = first.read_event(protocol::BOARD_CHANGED, WAIT_TIMEOUT);
    assert_eq!(event1["params"]["revision"], r0 + 1);
    let seq1 = event1["params"]["seq"].as_u64().expect("event1 seq");
    assert_eq!(
        seq1,
        r0 + 1,
        "the first event consumes the next sequence slot"
    );

    create_task_via_rpc(&client, "task-ws-2", &project_id);
    let event2 = first.read_event(protocol::BOARD_CHANGED, WAIT_TIMEOUT);
    assert_eq!(event2["params"]["revision"], r0 + 2);
    let seq2 = event2["params"]["seq"].as_u64().expect("event2 seq");
    assert_eq!(
        seq2,
        seq1 + 1,
        "event seq is strictly monotonic on one connection"
    );

    // Drop the subscriber, then mutate while it is gone: these events are not
    // replayed, so a reconnecting client must catch up from a snapshot.
    drop(first);
    create_task_via_rpc(&client, "task-ws-3", &project_id);
    let missed = client.ok(protocol::BOARD_SNAPSHOT, json!({}));
    assert_eq!(missed["revision"], r0 + 3);
    assert_eq!(
        missed["tasks"].as_array().map(Vec::len),
        Some(3),
        "the snapshot carries the three tasks created before reconnect"
    );

    // Reconnect without restarting: new events resume at the next revision.
    let mut second = WsClient::connect(daemon.port, &daemon.token);
    let hello = second.hello();
    assert_eq!(hello["result"]["kind"], "Capabilities");
    create_task_via_rpc(&client, "task-ws-4", &project_id);
    let event4 = second.read_event(protocol::BOARD_CHANGED, WAIT_TIMEOUT);
    assert_eq!(event4["params"]["revision"], r0 + 4);
    let seq4 = event4["params"]["seq"].as_u64().expect("event4 seq");
    assert!(
        seq4 > seq2,
        "event seq keeps increasing across a client reconnect: seq2={seq2} seq4={seq4}"
    );
    assert_eq!(seq4, r0 + 4);
    drop(second);

    // Restart the daemon on the same data directory: the board revision is
    // persisted, and the fresh in-process sequence is seeded from it, so the
    // next event carries revision r0 + 5 without any gap or reset.
    daemon.stop();
    let mut restarted = harness.start_daemon();
    let client = restarted.client();
    let persisted = client.ok(protocol::BOARD_SNAPSHOT, json!({}));
    assert_eq!(persisted["revision"], r0 + 4);
    assert_eq!(persisted["tasks"].as_array().map(Vec::len), Some(4));

    let mut third = WsClient::connect(restarted.port, &restarted.token);
    let hello = third.hello();
    assert_eq!(hello["result"]["kind"], "Capabilities");
    create_task_via_rpc(&client, "task-ws-5", &project_id);
    let event5 = third.read_event(protocol::BOARD_CHANGED, WAIT_TIMEOUT);
    assert_eq!(event5["params"]["revision"], r0 + 5);
    assert_eq!(event5["params"]["seq"], r0 + 5);
    let final_snapshot = client.ok(protocol::BOARD_SNAPSHOT, json!({}));
    assert_eq!(final_snapshot["revision"], r0 + 5);
    assert_eq!(final_snapshot["tasks"].as_array().map(Vec::len), Some(5));
    drop(third);
    restarted.stop();
}

/// A loopback server that accepts the connection but never answers must not
/// keep `try_http_raw_with_timeout` (and therefore `DaemonHandle::drop`)
/// waiting for the default 15s timeout.
#[test]
fn try_http_raw_with_timeout_bounds_a_stalled_loopback_response() {
    use std::net::TcpListener;
    use std::sync::mpsc;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let silent_server = thread::spawn(move || {
        if let Ok((_stream, _peer)) = listener.accept() {
            let _ = release_rx.recv_timeout(Duration::from_secs(10));
        }
    });
    let started = Instant::now();
    let result = try_http_raw_with_timeout(
        port,
        "POST",
        "/rpc",
        None,
        Some("{}"),
        Duration::from_millis(150),
    );
    let elapsed = started.elapsed();
    let _ = release_tx.send(());
    silent_server.join().unwrap();
    assert!(result.is_err(), "a silent server must not produce a reply");
    assert!(
        elapsed < Duration::from_secs(2),
        "the bounded request should give up after ~150ms, took {elapsed:?}"
    );
}

/// A server that answers one byte at a time resets a per-read timeout on
/// every chunk. `try_http_raw_with_timeout` must still give up when the one
/// wall-clock deadline it was given has elapsed.
#[test]
fn try_http_raw_with_timeout_stops_a_trickling_loopback_response() {
    use std::net::TcpListener;
    use std::sync::mpsc;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let trickling_server = thread::spawn(move || {
        if let Ok((mut stream, _peer)) = listener.accept() {
            // Bounded on its own as well, so a client without an overall
            // deadline would finish this loop after ~4s and fail the timing
            // assertion instead of hanging the test forever.
            for _ in 0..100 {
                if release_rx.try_recv().is_ok() || stream.write_all(b"H").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(40));
            }
        }
    });
    let started = Instant::now();
    let result = try_http_raw_with_timeout(
        port,
        "POST",
        "/rpc",
        None,
        Some("{}"),
        Duration::from_millis(300),
    );
    let elapsed = started.elapsed();
    let _ = release_tx.send(());
    trickling_server.join().unwrap();
    assert!(
        result.is_err(),
        "a trickling server must not produce a reply before a complete head"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "the whole request must honour one deadline, took {elapsed:?}"
    );
}

fn json_features_contain(value: &Value, expected: &str) -> bool {
    value["features"]
        .as_array()
        .is_some_and(|features| features.iter().any(|item| item.as_str() == Some(expected)))
}

fn decode_base64(value: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(
            value["outputBase64"]
                .as_str()
                .expect("PTY snapshot outputBase64"),
        )
        .expect("valid base64 PTY output")
}

fn process_exists(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code = 0;
            let ok = GetExitCodeProcess(handle, &mut exit_code);
            CloseHandle(handle);
            ok != 0 && exit_code == STILL_ACTIVE as u32
        }
    }
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }
}

fn spawn_test_helper(name: &str, extra_env: &[(&str, &str)]) -> Child {
    let mut command = Command::new(std::env::current_exe().expect("current test executable"));
    command
        .args(["--exact", name, "--nocapture", "--quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    command
        .spawn()
        .unwrap_or_else(|error| panic!("spawn test helper {name}: {error}"))
}

fn pty_fixture_program() -> String {
    std::env::current_exe()
        .expect("current test executable")
        .to_string_lossy()
        .into_owned()
}

fn pty_fixture_args() -> Vec<String> {
    vec![
        "--exact".to_string(),
        "background_pty_fixture_root".to_string(),
        "--nocapture".to_string(),
        "--quiet".to_string(),
    ]
}

fn schedule_env_fixture_args() -> Vec<String> {
    vec![
        "--exact".to_string(),
        "background_pty_schedule_env_fixture".to_string(),
        "--nocapture".to_string(),
        "--quiet".to_string(),
    ]
}

fn read_pty_pids(path: &Path) -> Option<(u32, u32)> {
    let text = fs::read_to_string(path).ok()?;
    let mut parts = text.split_whitespace();
    let root = parts.next()?.parse::<u32>().ok()?;
    let child = parts.next()?.parse::<u32>().ok()?;
    Some((root, child))
}

fn answer_pty_terminal_queries(client: &Client, session_id: &str, answered: &mut [bool; 3]) {
    let snapshot = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": session_id}),
    );
    let bytes = decode_base64(&snapshot);
    answer_pty_terminal_queries_in_bytes(client, session_id, &bytes, answered);
}

fn answer_pty_terminal_queries_in_bytes(
    client: &Client,
    session_id: &str,
    bytes: &[u8],
    answered: &mut [bool; 3],
) {
    let queries: [(&[u8], &str); 3] = [
        (b"\x1b[6n".as_slice(), "\x1b[1;1R"),
        (b"\x1b[c".as_slice(), "\x1b[?1;2c"),
        (b"\x1b[>c".as_slice(), "\x1b[>0;0;0c"),
    ];
    for index in 0..queries.len() {
        let (query, response) = queries[index];
        if !answered[index] && bytes.windows(query.len()).any(|window| window == query) {
            client.ok(
                protocol::BACKGROUND_PTY_INPUT,
                json!({"sessionId": session_id, "data": response}),
            );
            answered[index] = true;
        }
    }
}

fn pty_rpc_body(method: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": format!("pty-auth-{method}"),
        "method": method,
        "params": {},
    })
    .to_string()
}

#[test]
fn background_pty_is_default_on_can_be_disabled_and_only_local_admin_can_call_it() {
    let harness = Harness::new("background-pty-auth");
    let mut daemon = harness.start_daemon_with_env(&[("AGENTTERM_BACKGROUND_PTY", "0")]);
    let client = daemon.client();
    let capabilities = client.ok("capabilities", json!({}));
    assert!(!json_features_contain(
        &capabilities,
        protocol::FEATURE_BACKGROUND_PTY
    ));
    assert!(!json_features_contain(
        &capabilities,
        protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN
    ));
    let disabled = client.error(protocol::BACKGROUND_PTY_LIST, json!({}));
    assert_eq!(disabled["code"], "METHOD_NOT_FOUND");
    daemon.stop();

    let mut daemon = harness.start_daemon();
    let client = daemon.client();
    let capabilities = client.ok("capabilities", json!({}));
    for expected in [
        protocol::FEATURE_BACKGROUND_PTY,
        protocol::FEATURE_BACKGROUND_PTY_SCHEDULE_TOKEN,
        protocol::BACKGROUND_PTY_START,
        protocol::BACKGROUND_PTY_LIST,
        protocol::BACKGROUND_PTY_SNAPSHOT,
        protocol::BACKGROUND_PTY_ATTACH,
        protocol::BACKGROUND_PTY_INPUT,
        protocol::BACKGROUND_PTY_RESIZE,
        protocol::BACKGROUND_PTY_STOP,
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        protocol::BACKGROUND_PTY_FORGET,
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        protocol::BACKGROUND_PTY_UNSUBSCRIBE,
    ] {
        assert!(
            json_features_contain(&capabilities, expected),
            "default daemon capabilities must advertise {expected}: {capabilities}"
        );
    }
    let health = http_raw(daemon.port, "GET", "/healthz", Some(&daemon.token), None);
    assert_eq!(health.status, 200, "{}", health.body);
    let health: Value = serde_json::from_str(&health.body).unwrap();
    assert_eq!(health["features"], capabilities["features"]);
    let caps_reply = http_raw(
        daemon.port,
        "GET",
        "/capabilities",
        Some(&daemon.token),
        None,
    );
    assert_eq!(caps_reply.status, 200, "{}", caps_reply.body);
    let caps_reply: Value = serde_json::from_str(&caps_reply.body).unwrap();
    assert_eq!(caps_reply["features"], capabilities["features"]);

    let body = pty_rpc_body(protocol::BACKGROUND_PTY_LIST);
    for token in [None, Some("not-the-admin-token")] {
        let reply = http_raw(daemon.port, "POST", "/rpc", token, Some(&body));
        assert_eq!(reply.status, 401, "{}", reply.body);
    }
    let mobile_token = client
        .ok("mobile/pairingCreate", json!({}))
        .as_str()
        .expect("mobile pairing token")
        .to_owned();
    for method in [
        protocol::BACKGROUND_PTY_LIST,
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        protocol::BACKGROUND_PTY_FORGET,
        protocol::BACKGROUND_PTY_SUBSCRIBE,
    ] {
        let body = pty_rpc_body(method);
        let mobile = http_raw(
            daemon.port,
            "POST",
            "/rpc",
            Some(&mobile_token),
            Some(&body),
        );
        assert_eq!(mobile.status, 403, "{}", mobile.body);
    }
    let subscribe_body = json!({
        "jsonrpc": "2.0",
        "id": "pty-subscribe-http",
        "method": protocol::BACKGROUND_PTY_SUBSCRIBE,
        "params": {"sessionId": "pty-test", "afterOffset": 0},
    })
    .to_string();
    let subscribe_http = http_raw(
        daemon.port,
        "POST",
        "/rpc",
        Some(&daemon.token),
        Some(&subscribe_body),
    );
    assert_eq!(subscribe_http.status, 200, "{}", subscribe_http.body);
    let subscribe_http: Value =
        serde_json::from_str(&subscribe_http.body).expect("subscribe HTTP response JSON");
    assert_eq!(subscribe_http["error"]["code"], "INVALID_REQUEST");
    daemon.stop();
}

#[test]
fn background_pty_schedule_token_is_optional_env_only_and_not_returned() {
    let harness = Harness::new("background-pty-schedule");
    let mut daemon = harness.start_daemon();
    let client = daemon.client();

    let start_missing = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "program": pty_fixture_program(),
            "args": schedule_env_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert!(!start_missing.to_string().contains("scheduleToken"));
    let missing_id = start_missing["sessionId"]
        .as_str()
        .expect("missing-token sessionId")
        .to_owned();
    let mut missing_terminal_queries_answered = [false; 3];
    let missing_output = wait_for_schedule_fixture_output(
        &client,
        &missing_id,
        "SCHEDULE_TOKEN_PRESENT=false",
        WAIT_TIMEOUT,
        &mut missing_terminal_queries_answered,
    );
    assert!(missing_output.contains("SCHEDULE_TOKEN_VALID=false"));
    assert!(missing_output.contains("SCHEDULE_TOKEN_IN_ARGV=false"));
    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": missing_id, "data": "quit\r"}),
    );
    wait_until("missing-token fixture exit", WAIT_TIMEOUT, || {
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": missing_id}),
        );
        (snapshot["session"]["state"] == "exited").then_some(())
    });
    client.ok(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": missing_id}),
    );

    let token = "0123456789abcdef".repeat(4);
    let start_valid = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "program": pty_fixture_program(),
            "args": schedule_env_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
            "scheduleToken": token,
        }),
    );
    assert!(!start_valid.to_string().contains(&token));
    assert!(!start_valid.to_string().contains("scheduleToken"));
    let valid_id = start_valid["sessionId"]
        .as_str()
        .expect("valid-token sessionId")
        .to_owned();
    let mut valid_terminal_queries_answered = [false; 3];
    let valid_output = wait_for_schedule_fixture_output(
        &client,
        &valid_id,
        "SCHEDULE_TOKEN_IN_ARGV=",
        WAIT_TIMEOUT,
        &mut valid_terminal_queries_answered,
    );
    assert!(valid_output.contains("SCHEDULE_TOKEN_PRESENT=true"));
    assert!(valid_output.contains("SCHEDULE_TOKEN_VALID=true"));
    assert!(valid_output.contains("SCHEDULE_TOKEN_IN_ARGV=false"));
    assert!(!valid_output.contains(&token));

    let snapshot = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": valid_id}),
    );
    assert!(!snapshot.to_string().contains(&token));
    let listed = client.ok(protocol::BACKGROUND_PTY_LIST, json!({}));
    assert!(!listed.to_string().contains(&token));
    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": valid_id, "data": "quit\r"}),
    );
    wait_until("valid-token fixture exit", WAIT_TIMEOUT, || {
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": valid_id}),
        );
        (snapshot["session"]["state"] == "exited").then_some(())
    });
    client.ok(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": valid_id}),
    );

    let invalid = client.error(
        protocol::BACKGROUND_PTY_START,
        json!({
            "program": "unused",
            "cwd": "unused",
            "scheduleToken": "not-a-valid-token",
        }),
    );
    assert_eq!(invalid["code"], "INVALID_PARAMS");
    assert!(!invalid.to_string().contains("not-a-valid-token"));

    let env_attempt = client.error(
        protocol::BACKGROUND_PTY_START,
        json!({
            "program": "unused",
            "cwd": "unused",
            "scheduleToken": "f".repeat(64),
            "env": {"AGENTTERM_SCHEDULE_TOKEN": "g".repeat(64)},
        }),
    );
    assert_eq!(env_attempt["code"], "INVALID_PARAMS");
    assert!(!env_attempt.to_string().contains("gggg"));
    daemon.stop();
}

#[test]
fn background_pty_owns_tree_replay_input_stop_confirmation_and_restart_liveness() {
    let harness = Harness::new("background-pty-service");
    let pid_file = harness.root.join("pty-pids.txt");
    let pid_file_text = pid_file.to_string_lossy().into_owned();

    let mut daemon = harness.start_daemon_with_env(&[
        ("AGENTTERM_BACKGROUND_PTY", "1"),
        ("AGENTTERM_PTY_FIXTURE_ROOT", "1"),
        ("AGENTTERM_PTY_FIXTURE_PID_FILE", &pid_file_text),
    ]);
    let client = daemon.client();

    let external_id = "external-terminal-process";
    client.ok(
        "session/register",
        json!({"id": external_id, "toolId": "external", "title": "external"}),
    );
    let mut external = spawn_test_helper(
        "background_pty_fixture_leaf",
        &[("AGENTTERM_PTY_FIXTURE_LEAF", "1")],
    );
    let external_pid = external.id();
    let started = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "program": pty_fixture_program(),
            "args": pty_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    let session_id = started["sessionId"]
        .as_str()
        .expect("background sessionId")
        .to_owned();
    assert!(session_id.starts_with("pty-"));
    let listed = client.ok(protocol::BACKGROUND_PTY_LIST, json!({}));
    let listed = listed.as_array().expect("session list");
    let _ = external.kill();
    let _ = external.wait();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["sessionId"].as_str(), Some(session_id.as_str()));
    assert!(listed.iter().all(|item| {
        item["sessionId"].as_str() != Some(external_id)
            && item["pid"].as_u64() != Some(u64::from(external_pid))
    }));

    let pid_deadline = Instant::now() + WAIT_TIMEOUT;
    let mut terminal_queries_answered = [false; 3];
    let (root_pid, child_pid) = loop {
        if let Some(ids) = read_pty_pids(&pid_file) {
            break ids;
        }
        answer_pty_terminal_queries(&client, &session_id, &mut terminal_queries_answered);
        if Instant::now() >= pid_deadline {
            let snapshot = client.ok(
                protocol::BACKGROUND_PTY_SNAPSHOT,
                json!({"sessionId": session_id}),
            );
            let output = String::from_utf8_lossy(&decode_base64(&snapshot)).into_owned();
            panic!(
                "timed out after {WAIT_TIMEOUT:?} waiting for PTY fixture process IDs: snapshot={snapshot}, output={output:?}"
            );
        }
        thread::sleep(Duration::from_millis(25));
    };
    wait_until("PTY output ready marker", WAIT_TIMEOUT, || {
        answer_pty_terminal_queries(&client, &session_id, &mut terminal_queries_answered);
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": session_id}),
        );
        let text = String::from_utf8_lossy(&decode_base64(&snapshot)).into_owned();
        text.contains("PTY_READY").then_some(())
    });

    let input = client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "hello\r"}),
    );
    assert_eq!(input["bytesWritten"], 6);
    wait_until("PTY input echo", WAIT_TIMEOUT, || {
        answer_pty_terminal_queries(&client, &session_id, &mut terminal_queries_answered);
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": session_id}),
        );
        let text = String::from_utf8_lossy(&decode_base64(&snapshot)).into_owned();
        text.contains("ECHO:hello").then_some(())
    });

    let resized = client.ok(
        protocol::BACKGROUND_PTY_RESIZE,
        json!({"sessionId": session_id, "rows": 40, "cols": 120}),
    );
    assert_eq!(resized["rows"], 40);
    assert_eq!(resized["cols"], 120);

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "burst\r"}),
    );
    let burst = wait_until("bounded PTY replay after burst", WAIT_TIMEOUT, || {
        answer_pty_terminal_queries(&client, &session_id, &mut terminal_queries_answered);
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": session_id}),
        );
        let offset = snapshot["session"]["offset"].as_u64()?;
        let text = String::from_utf8_lossy(&decode_base64(&snapshot)).into_owned();
        (offset > agenttermd::background_pty::MAX_REPLAY_BYTES as u64
            && text.contains("BURST_DONE"))
        .then_some(snapshot)
    });
    let replay_bytes = burst["session"]["replayBytes"].as_u64().unwrap();
    let replay_start = burst["session"]["replayStartOffset"].as_u64().unwrap();
    let offset = burst["session"]["offset"].as_u64().unwrap();
    assert_eq!(
        replay_bytes,
        agenttermd::background_pty::MAX_REPLAY_BYTES as u64
    );
    assert_eq!(replay_start + replay_bytes, offset);
    assert_eq!(decode_base64(&burst).len() as u64, replay_bytes);

    let gap = client.ok(
        protocol::BACKGROUND_PTY_ATTACH,
        json!({"sessionId": session_id, "afterOffset": replay_start.saturating_sub(1)}),
    );
    assert_eq!(gap["resetRequired"], true);
    let stable = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": session_id}),
    );
    let attached = client.ok(
        protocol::BACKGROUND_PTY_ATTACH,
        json!({"sessionId": session_id, "afterOffset": stable["session"]["offset"]}),
    );
    assert_eq!(attached["resetRequired"], false);
    assert_eq!(attached["requestedOffset"], stable["session"]["offset"]);

    let stopped = client.ok(
        protocol::BACKGROUND_PTY_STOP,
        json!({"sessionId": session_id}),
    );
    assert_eq!(stopped["state"], "exited");
    assert_eq!(stopped["exitReason"], "stopped");
    assert_eq!(stopped["inputBlocked"], true);
    wait_until("managed PTY root exit", WAIT_TIMEOUT, || {
        (!process_exists(root_pid)).then_some(())
    });
    wait_until("managed PTY descendant exit", WAIT_TIMEOUT, || {
        (!process_exists(child_pid)).then_some(())
    });
    assert_eq!(
        client.error(
            protocol::BACKGROUND_PTY_STOP,
            json!({"sessionId": session_id}),
        )["code"],
        "SESSION_EXITED"
    );
    assert_eq!(
        client.error(
            protocol::BACKGROUND_PTY_INPUT,
            json!({"sessionId": session_id, "data": "late"}),
        )["code"],
        "SESSION_EXITED"
    );
    assert_eq!(
        client.error(
            protocol::BACKGROUND_PTY_RESIZE,
            json!({"sessionId": session_id, "rows": 20, "cols": 80}),
        )["code"],
        "SESSION_EXITED"
    );
    let exited_snapshot = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": session_id}),
    );
    assert_eq!(exited_snapshot["session"]["state"], "exited");
    assert!(exited_snapshot["session"]["offset"].as_u64().unwrap() >= offset);

    let state_path = harness.data_dir.join("daemon/control-state.json");
    wait_until("persisted legacy Running metadata", WAIT_TIMEOUT, || {
        fs::read_to_string(&state_path)
            .ok()
            .is_some_and(|text| text.contains(external_id))
            .then_some(())
    });
    daemon.stop();
    let mut restarted = harness.start_daemon_with_background_pty();
    let restarted_client = restarted.client();
    let legacy_sessions = restarted_client.ok("session/list", json!({}));
    assert!(
        legacy_sessions.as_array().is_some_and(|sessions| sessions
            .iter()
            .any(|session| session["id"].as_str() == Some(external_id))),
        "legacy persisted Running metadata remains visible on the old metadata surface"
    );
    let restarted_list = restarted_client.ok(protocol::BACKGROUND_PTY_LIST, json!({}));
    assert_eq!(
        restarted_list.as_array().map(Vec::len),
        Some(0),
        "restart must not turn persisted Running metadata into a live PTY"
    );
    assert_eq!(
        restarted_client.error(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": session_id}),
        )["code"],
        "NOT_FOUND"
    );
    restarted.stop();
}

#[test]
fn background_pty_client_ids_block_input_forget_and_ordered_streaming() {
    let harness = Harness::new("background-pty-contract");
    let pid_file = harness.root.join("pty-contract-pids.txt");
    let pid_file_text = pid_file.to_string_lossy().into_owned();
    let mut daemon = harness.start_daemon_with_env(&[
        ("AGENTTERM_BACKGROUND_PTY", "1"),
        ("AGENTTERM_PTY_FIXTURE_ROOT", "1"),
        ("AGENTTERM_PTY_FIXTURE_PID_FILE", &pid_file_text),
    ]);
    let client = daemon.client();
    let explicit_id = "client-session-a";
    let started = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": explicit_id,
            "program": pty_fixture_program(),
            "args": pty_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(started["sessionId"], explicit_id);

    let missing_program = harness
        .root
        .join("agentterm-missing-background-pty-program")
        .to_string_lossy()
        .into_owned();
    let duplicate = client.error(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": explicit_id,
            "program": missing_program.clone(),
            "args": [],
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(duplicate["code"], "SESSION_EXISTS");
    let invalid = client.error(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": "invalid session id",
            "program": missing_program.clone(),
            "args": [],
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(invalid["code"], "INVALID_PARAMS");
    assert_eq!(
        client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": explicit_id}),
        )["session"]["state"],
        "running"
    );

    let mut terminal_queries_answered = [false; 3];
    wait_until("PTY stream fixture ready", WAIT_TIMEOUT, || {
        answer_pty_terminal_queries(&client, explicit_id, &mut terminal_queries_answered);
        let snapshot = client.ok(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": explicit_id}),
        );
        let text = String::from_utf8_lossy(&decode_base64(&snapshot)).into_owned();
        text.contains("PTY_READY").then_some(())
    });

    let mut ws = WsClient::connect(daemon.port, &daemon.token);
    ws.hello();
    let base_offset = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": explicit_id}),
    )["session"]["offset"]
        .as_u64()
        .expect("base output offset");
    let subscribe = ws.request(
        "pty-subscribe-a",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": explicit_id, "afterOffset": base_offset}),
    );
    assert!(subscribe.get("error").is_none(), "{subscribe}");
    assert_eq!(subscribe["result"]["kind"], "BackgroundPtySubscription");
    let subscription = &subscribe["result"]["value"];
    let subscription_id = subscription["subscriptionId"]
        .as_str()
        .expect("subscriptionId")
        .to_owned();
    assert_eq!(subscription["resetRequired"], false);
    assert_eq!(subscription["outputStartOffset"], base_offset);
    let mut next_offset = subscription["outputEndOffset"]
        .as_u64()
        .expect("outputEndOffset");
    let initial_bytes = decode_base64(subscription);
    assert_eq!(initial_bytes.len() as u64, next_offset - base_offset);
    answer_pty_terminal_queries_in_bytes(
        &client,
        explicit_id,
        &initial_bytes,
        &mut terminal_queries_answered,
    );
    let extra_subscription = ws.request(
        "pty-subscribe-extra",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": explicit_id, "afterOffset": base_offset}),
    );
    assert!(
        extra_subscription.get("error").is_none(),
        "{extra_subscription}"
    );
    let extra_subscription_id = extra_subscription["result"]["value"]["subscriptionId"]
        .as_str()
        .expect("extra subscription id")
        .to_owned();
    let unsubscribed = ws.request(
        "pty-unsubscribe-extra",
        protocol::BACKGROUND_PTY_UNSUBSCRIBE,
        json!({
            "sessionId": explicit_id,
            "subscriptionId": extra_subscription_id,
        }),
    );
    assert!(unsubscribed.get("error").is_none(), "{unsubscribed}");
    assert_eq!(unsubscribed["result"]["kind"], "Empty");
    let repeat_unsubscribe = ws.request(
        "pty-unsubscribe-extra-again",
        protocol::BACKGROUND_PTY_UNSUBSCRIBE,
        json!({
            "sessionId": explicit_id,
            "subscriptionId": extra_subscription_id,
        }),
    );
    assert_eq!(repeat_unsubscribe["error"]["code"], "NOT_FOUND");

    let mut other_ws = WsClient::connect(daemon.port, &daemon.token);
    other_ws.hello();
    let foreign_unsubscribe = other_ws.request(
        "pty-unsubscribe-foreign",
        protocol::BACKGROUND_PTY_UNSUBSCRIBE,
        json!({
            "sessionId": explicit_id,
            "subscriptionId": subscription_id,
        }),
    );
    assert_eq!(foreign_unsubscribe["error"]["code"], "NOT_FOUND");
    other_ws.close();
    drop(other_ws);

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": explicit_id, "data": "burst\r"}),
    );
    let mut stream_bytes = Vec::new();
    let mut saw_burst_done = false;
    while !saw_burst_done {
        let message = read_ws_message(&mut ws, "PTY burst output event");
        if message.get("method").and_then(Value::as_str) == Some(protocol::BACKGROUND_PTY_OUTPUT) {
            let bytes =
                decode_pty_output_event(&message, explicit_id, &subscription_id, &mut next_offset);
            answer_pty_terminal_queries_in_bytes(
                &client,
                explicit_id,
                &bytes,
                &mut terminal_queries_answered,
            );
            stream_bytes.extend_from_slice(&bytes);
            saw_burst_done = stream_bytes
                .windows(b"BURST_DONE".len())
                .any(|window| window == b"BURST_DONE");
        }
    }
    assert!(
        stream_bytes.len() > agenttermd::background_pty::MAX_REPLAY_BYTES,
        "continuous stream must receive more than the bounded replay window"
    );
    assert!(
        stream_bytes.iter().filter(|byte| **byte == b'A').count() >= 150_000,
        "continuous stream must preserve the full burst"
    );
    let trimmed_snapshot = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": explicit_id}),
    );
    assert!(
        trimmed_snapshot["session"]["replayStartOffset"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        trimmed_snapshot["session"]["replayBytes"].as_u64(),
        Some(agenttermd::background_pty::MAX_REPLAY_BYTES as u64)
    );

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": explicit_id, "data": "quit\r"}),
    );
    let exit_offset = loop {
        let message = read_ws_message(&mut ws, "PTY exit notification");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let bytes = decode_pty_output_event(
                    &message,
                    explicit_id,
                    &subscription_id,
                    &mut next_offset,
                );
                answer_pty_terminal_queries_in_bytes(
                    &client,
                    explicit_id,
                    &bytes,
                    &mut terminal_queries_answered,
                );
                stream_bytes.extend_from_slice(&bytes);
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => {
                assert_eq!(message["params"]["sessionId"], explicit_id);
                assert_eq!(message["params"]["subscriptionId"], subscription_id);
                assert_eq!(message["params"]["session"]["state"], "exited");
                let exit_offset = message["params"]["session"]["offset"]
                    .as_u64()
                    .expect("exit notification offset");
                assert_eq!(
                    exit_offset, next_offset,
                    "exit notification must follow every output event"
                );
                break exit_offset;
            }
            _ => {}
        }
    };
    assert!(exit_offset >= next_offset);

    let exited_snapshot = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({ "sessionId": explicit_id }),
    );
    assert_eq!(exited_snapshot["session"]["state"], "exited");
    assert_eq!(
        exited_snapshot["session"]["offset"].as_u64(),
        Some(exit_offset)
    );
    let exited_replay_start = exited_snapshot["session"]["replayStartOffset"]
        .as_u64()
        .expect("exited replayStartOffset");
    let exited_replay_bytes = exited_snapshot["session"]["replayBytes"]
        .as_u64()
        .expect("exited replayBytes");
    let exited_replay = decode_base64(&exited_snapshot);
    assert_eq!(exited_replay.len() as u64, exited_replay_bytes);
    assert_eq!(exited_replay_start + exited_replay_bytes, exit_offset);

    let duplicate_exited = client.error(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": explicit_id,
            "program": missing_program,
            "args": [],
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(duplicate_exited["code"], "SESSION_EXISTS");
    let forgot = client.rpc(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": explicit_id}),
    );
    assert!(forgot.get("error").is_none(), "{forgot}");
    assert_eq!(forgot["result"]["kind"], "Empty");
    assert_eq!(
        client.error(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": explicit_id}),
        )["code"],
        "NOT_FOUND"
    );

    let blocked_id = "client-block-b";
    let blocked_started = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": blocked_id,
            "program": pty_fixture_program(),
            "args": pty_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(blocked_started["sessionId"], blocked_id);
    let blocked = ws.request(
        "pty-block-b",
        protocol::BACKGROUND_PTY_BLOCK_INPUT,
        json!({"sessionId": blocked_id}),
    );
    assert!(blocked.get("error").is_none(), "{blocked}");
    assert_eq!(blocked["result"]["value"]["inputBlocked"], true);
    ws.close();
    drop(ws);

    let other_client = daemon.client();
    assert_eq!(
        other_client.error(
            protocol::BACKGROUND_PTY_INPUT,
            json!({"sessionId": blocked_id, "data": "late"}),
        )["code"],
        "INPUT_BLOCKED"
    );
    assert_eq!(
        other_client.error(
            protocol::BACKGROUND_PTY_FORGET,
            json!({"sessionId": blocked_id}),
        )["code"],
        "SESSION_RUNNING"
    );
    let stopped = other_client.ok(
        protocol::BACKGROUND_PTY_STOP,
        json!({"sessionId": blocked_id}),
    );
    assert_eq!(stopped["state"], "exited");
    let forgot_blocked = other_client.rpc(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": blocked_id}),
    );
    assert!(forgot_blocked.get("error").is_none(), "{forgot_blocked}");
    assert_eq!(forgot_blocked["result"]["kind"], "Empty");
    assert_eq!(
        other_client.error(
            protocol::BACKGROUND_PTY_SNAPSHOT,
            json!({"sessionId": blocked_id}),
        )["code"],
        "NOT_FOUND"
    );
    daemon.stop();
}

#[test]
fn background_pty_new_desktop_websocket_reattaches_tail_and_reports_trimmed_epoch() {
    let harness = Harness::new("background-pty-desktop-reattach");
    let pid_file = harness.root.join("pty-reattach-pids.txt");
    let pid_file_text = pid_file.to_string_lossy().into_owned();
    let mut daemon = harness.start_daemon_with_env(&[
        ("AGENTTERM_BACKGROUND_PTY", "1"),
        ("AGENTTERM_PTY_FIXTURE_ROOT", "1"),
        ("AGENTTERM_PTY_FIXTURE_PID_FILE", &pid_file_text),
    ]);
    let client = daemon.client();
    let session_id = "session-74-desktop-reattach";
    let started = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": session_id,
            "program": pty_fixture_program(),
            "args": pty_fixture_args(),
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(started["sessionId"], session_id);

    let mut first = WsClient::connect(daemon.port, &daemon.token);
    first.hello();
    let first_subscribe = first.request(
        "pty-reattach-first",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": session_id, "afterOffset": 0}),
    );
    assert!(first_subscribe.get("error").is_none(), "{first_subscribe}");
    let first_subscription = &first_subscribe["result"]["value"];
    let first_subscription_id = first_subscription["subscriptionId"]
        .as_str()
        .expect("first subscription id")
        .to_owned();
    assert_eq!(first_subscription["resetRequired"], false);
    let mut first_next_offset = first_subscription["outputEndOffset"]
        .as_u64()
        .expect("first output end");
    let mut first_bytes = decode_base64(first_subscription);
    let mut terminal_queries_answered = [false; 3];
    answer_pty_terminal_queries_in_bytes(
        &client,
        session_id,
        &first_bytes,
        &mut terminal_queries_answered,
    );
    while !first_bytes
        .windows(b"PTY_READY".len())
        .any(|window| window == b"PTY_READY")
    {
        let message = read_ws_message(&mut first, "initial PTY_READY output");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let bytes = decode_pty_output_event(
                    &message,
                    session_id,
                    &first_subscription_id,
                    &mut first_next_offset,
                );
                answer_pty_terminal_queries_in_bytes(
                    &client,
                    session_id,
                    &bytes,
                    &mut terminal_queries_answered,
                );
                first_bytes.extend_from_slice(&bytes);
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => panic!("PTY exited before ready"),
            _ => {}
        }
    }
    first.close();
    drop(first);

    let listed = client.ok(protocol::BACKGROUND_PTY_LIST, json!({}));
    let listed_session = listed
        .as_array()
        .expect("pty/list array")
        .iter()
        .find(|session| session["sessionId"] == session_id)
        .expect("reattachable session in list");
    assert_eq!(listed_session["state"], "running");
    assert_eq!(listed_session["pid"], started["pid"]);
    assert_eq!(listed_session["createdAtMs"], started["createdAtMs"]);
    let replay_start = listed_session["replayStartOffset"]
        .as_u64()
        .expect("replayStartOffset");
    let listed_offset = listed_session["offset"].as_u64().expect("listed offset");

    let mut second = WsClient::connect(daemon.port, &daemon.token);
    second.hello();
    let resumed = second.request(
        "pty-reattach-second",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": session_id, "afterOffset": replay_start}),
    );
    assert!(resumed.get("error").is_none(), "{resumed}");
    let resumed_subscription = &resumed["result"]["value"];
    let resumed_subscription_id = resumed_subscription["subscriptionId"]
        .as_str()
        .expect("resumed subscription id")
        .to_owned();
    assert_eq!(resumed_subscription["requestedOffset"], replay_start);
    assert_eq!(resumed_subscription["outputStartOffset"], replay_start);
    assert_eq!(resumed_subscription["outputEndOffset"], listed_offset);
    assert_eq!(resumed_subscription["resetRequired"], false);
    let mut next_offset = resumed_subscription["outputEndOffset"]
        .as_u64()
        .expect("resumed output end");
    let resumed_bytes = decode_base64(resumed_subscription);
    assert_eq!(
        resumed_bytes.len() as u64,
        next_offset
            - resumed_subscription["outputStartOffset"]
                .as_u64()
                .expect("resumed output start")
    );
    answer_pty_terminal_queries_in_bytes(
        &client,
        session_id,
        &resumed_bytes,
        &mut terminal_queries_answered,
    );

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "echo-after-reattach\r"}),
    );
    let mut echoed = Vec::new();
    while !echoed
        .windows(b"ECHO:echo-after-reattach".len())
        .any(|window| window == b"ECHO:echo-after-reattach")
    {
        let message = read_ws_message(&mut second, "reattached echo output");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let bytes = decode_pty_output_event(
                    &message,
                    session_id,
                    &resumed_subscription_id,
                    &mut next_offset,
                );
                answer_pty_terminal_queries_in_bytes(
                    &client,
                    session_id,
                    &bytes,
                    &mut terminal_queries_answered,
                );
                echoed.extend_from_slice(&bytes);
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => {
                panic!("reattached PTY exited before echo")
            }
            _ => {}
        }
    }

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "burst\r"}),
    );
    let mut burst_bytes = Vec::new();
    let mut burst_seen = false;
    while !burst_seen {
        let message = read_ws_message(&mut second, "reattached burst output");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let bytes = decode_pty_output_event(
                    &message,
                    session_id,
                    &resumed_subscription_id,
                    &mut next_offset,
                );
                answer_pty_terminal_queries_in_bytes(
                    &client,
                    session_id,
                    &bytes,
                    &mut terminal_queries_answered,
                );
                burst_bytes.extend_from_slice(&bytes);
                burst_seen = burst_bytes
                    .windows(b"BURST_DONE".len())
                    .any(|window| window == b"BURST_DONE");
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => {
                panic!("reattached PTY exited during burst")
            }
            _ => {}
        }
    }
    let trimmed = client.ok(
        protocol::BACKGROUND_PTY_SNAPSHOT,
        json!({"sessionId": session_id}),
    );
    let trimmed_start = trimmed["session"]["replayStartOffset"]
        .as_u64()
        .expect("trimmed replay start");
    assert!(trimmed_start > 0);
    assert_eq!(
        trimmed["session"]["replayBytes"].as_u64(),
        Some(agenttermd::background_pty::MAX_REPLAY_BYTES as u64)
    );
    second.close();
    drop(second);

    let mut third = WsClient::connect(daemon.port, &daemon.token);
    third.hello();
    let reset = third.request(
        "pty-reattach-trimmed",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": session_id, "afterOffset": 0}),
    );
    assert!(reset.get("error").is_none(), "{reset}");
    let reset_subscription = &reset["result"]["value"];
    let reset_subscription_id = reset_subscription["subscriptionId"]
        .as_str()
        .expect("reset subscription id")
        .to_owned();
    assert_eq!(reset_subscription["requestedOffset"], 0);
    assert_eq!(reset_subscription["resetRequired"], true);
    assert_eq!(reset_subscription["outputStartOffset"], trimmed_start);
    let mut reset_next_offset = reset_subscription["outputEndOffset"]
        .as_u64()
        .expect("reset output end");
    let reset_bytes = decode_base64(reset_subscription);
    assert_eq!(
        reset_bytes.len() as u64,
        agenttermd::background_pty::MAX_REPLAY_BYTES as u64
    );

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "quit\r"}),
    );
    loop {
        let message = read_ws_message(&mut third, "trimmed session exit");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let _ = decode_pty_output_event(
                    &message,
                    session_id,
                    &reset_subscription_id,
                    &mut reset_next_offset,
                );
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => {
                assert_eq!(message["params"]["sessionId"], session_id);
                assert_eq!(
                    message["params"]["session"]["offset"].as_u64(),
                    Some(reset_next_offset)
                );
                break;
            }
            _ => {}
        }
    }
    let forgot = client.rpc(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": session_id}),
    );
    assert!(forgot.get("error").is_none(), "{forgot}");
    daemon.stop();
}

#[test]
fn background_pty_adapter_contract_preserves_utf8_and_explicit_offsets() {
    let harness = Harness::new("background-pty-adapter-contract");
    let mut daemon = harness.start_daemon_with_env(&[
        ("AGENTTERM_BACKGROUND_PTY", "1"),
        ("AGENTTERM_PTY_UTF8_FIXTURE", "1"),
    ]);
    let health = http_raw(daemon.port, "GET", "/healthz", Some(&daemon.token), None);
    assert_eq!(health.status, 200);
    let health: Value = serde_json::from_str(&health.body).expect("healthz JSON");
    assert!(
        health["features"]
            .as_array()
            .expect("healthz feature list")
            .iter()
            .any(|feature| feature.as_str() == Some(protocol::FEATURE_BACKGROUND_PTY))
    );

    let client = daemon.client();
    let session_id = "session-73adapter-contract";
    let started = client.ok(
        protocol::BACKGROUND_PTY_START,
        json!({
            "sessionId": session_id,
            "program": pty_fixture_program(),
            "args": [
                "--exact",
                "background_pty_utf8_fixture",
                "--nocapture",
                "--quiet",
            ],
            "cwd": harness.project_id(),
            "rows": 24,
            "cols": 80,
        }),
    );
    assert_eq!(started["sessionId"], session_id);

    let mut ws = WsClient::connect(daemon.port, &daemon.token);
    ws.hello();
    let subscribe = ws.request(
        "pty-adapter-subscribe",
        protocol::BACKGROUND_PTY_SUBSCRIBE,
        json!({"sessionId": session_id, "afterOffset": 0}),
    );
    assert!(subscribe.get("error").is_none(), "{subscribe}");
    assert_eq!(subscribe["result"]["kind"], "BackgroundPtySubscription");
    let subscription = &subscribe["result"]["value"];
    let subscription_id = subscription["subscriptionId"]
        .as_str()
        .expect("adapter subscriptionId")
        .to_owned();
    assert_eq!(subscription["resetRequired"], false);
    assert_eq!(subscription["outputStartOffset"], 0);
    let mut next_offset = subscription["outputEndOffset"]
        .as_u64()
        .expect("adapter outputEndOffset");
    let mut all_bytes = decode_base64(subscription);
    assert_eq!(all_bytes.len() as u64, next_offset);
    let mut terminal_queries_answered = [false; 3];
    answer_pty_terminal_queries_in_bytes(
        &client,
        session_id,
        &all_bytes,
        &mut terminal_queries_answered,
    );

    let deadline = Instant::now() + WAIT_TIMEOUT;
    while !all_bytes
        .windows(b"UTF8_READY".len())
        .any(|window| window == b"UTF8_READY")
    {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("PTY adapter fixture ready before timeout");
        let event = ws.read_event(protocol::BACKGROUND_PTY_OUTPUT, remaining);
        let bytes = decode_pty_output_event(&event, session_id, &subscription_id, &mut next_offset);
        answer_pty_terminal_queries_in_bytes(
            &client,
            session_id,
            &bytes,
            &mut terminal_queries_answered,
        );
        all_bytes.extend_from_slice(&bytes);
    }

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "emit\r"}),
    );
    let mut emitted = Vec::new();
    while !emitted
        .windows(b"UTF8_DONE".len())
        .any(|window| window == b"UTF8_DONE")
    {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("PTY adapter UTF-8 stream before timeout");
        let event = ws.read_event(protocol::BACKGROUND_PTY_OUTPUT, remaining);
        let bytes = decode_pty_output_event(&event, session_id, &subscription_id, &mut next_offset);
        emitted.extend_from_slice(&bytes);
    }
    let emitted_text = String::from_utf8(emitted).expect("stream is valid UTF-8 when rejoined");
    let emitted_chinese_chars = emitted_text.chars().filter(|ch| *ch == '你').count();
    assert!(
        emitted_chinese_chars >= 4000,
        "unexpected PTY output prefix: {:?}",
        emitted_text.chars().take(160).collect::<String>()
    );
    assert!(!emitted_text.contains('\u{FFFD}'));

    client.ok(
        protocol::BACKGROUND_PTY_INPUT,
        json!({"sessionId": session_id, "data": "quit\r"}),
    );
    loop {
        let message = read_ws_message(&mut ws, "PTY adapter exit notification");
        match message.get("method").and_then(Value::as_str) {
            Some(protocol::BACKGROUND_PTY_OUTPUT) => {
                let _ = decode_pty_output_event(
                    &message,
                    session_id,
                    &subscription_id,
                    &mut next_offset,
                );
            }
            Some(protocol::BACKGROUND_PTY_EXIT) => {
                assert_eq!(message["params"]["sessionId"], session_id);
                assert_eq!(message["params"]["subscriptionId"], subscription_id);
                assert_eq!(
                    message["params"]["session"]["offset"].as_u64(),
                    Some(next_offset)
                );
                break;
            }
            _ => {}
        }
    }
    let forgot = client.rpc(
        protocol::BACKGROUND_PTY_FORGET,
        json!({"sessionId": session_id}),
    );
    assert!(forgot.get("error").is_none(), "{forgot}");
    daemon.stop();
}

#[test]
fn background_pty_schedule_env_fixture() {
    let args: Vec<String> = std::env::args().collect();
    let has_exact = args.iter().any(|arg| arg == "--exact");
    let has_test = args
        .iter()
        .any(|arg| arg == "background_pty_schedule_env_fixture");
    let has_nocapture = args.iter().any(|arg| arg == "--nocapture");
    if !has_exact || !has_test || !has_nocapture {
        return;
    }
    let token = std::env::var("AGENTTERM_SCHEDULE_TOKEN").ok();
    let present = token.is_some();
    let valid = token.as_deref().is_some_and(|value| {
        value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    let in_argv = token
        .as_deref()
        .is_some_and(|value| std::env::args().any(|arg| arg.contains(value)));
    let stdout = io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "SCHEDULE_TOKEN_PRESENT={present}").expect("write token presence");
    writeln!(output, "SCHEDULE_TOKEN_VALID={valid}").expect("write token validity");
    writeln!(output, "SCHEDULE_TOKEN_IN_ARGV={in_argv}").expect("write argv check");
    output.flush().expect("flush schedule fixture markers");

    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let count = input
            .read_line(&mut line)
            .expect("read schedule fixture line");
        if count == 0 {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        if line.trim() == "quit" {
            return;
        }
    }
}

#[test]
fn background_pty_fixture_leaf() {
    if std::env::var_os("AGENTTERM_PTY_FIXTURE_LEAF").is_none() {
        return;
    }
    thread::sleep(Duration::from_secs(60));
}

#[test]
fn background_pty_utf8_fixture() {
    if std::env::var_os("AGENTTERM_PTY_UTF8_FIXTURE").is_none() {
        return;
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn SetConsoleOutputCP(code_page: u32) -> i32;
            fn SetConsoleCP(code_page: u32) -> i32;
        }
        const CP_UTF8: u32 = 65001;
        unsafe {
            SetConsoleOutputCP(CP_UTF8);
            SetConsoleCP(CP_UTF8);
        }
    }
    let stdout = io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "UTF8_READY").expect("write UTF8_READY");
    output.flush().expect("flush UTF8_READY");
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let count = input.read_line(&mut line).expect("read UTF8 fixture line");
        if count == 0 {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        match line.trim() {
            "emit" => {
                output
                    .write_all("你".repeat(4000).as_bytes())
                    .expect("write UTF-8 fixture payload");
                output.write_all(b"UTF8_DONE\r\n").expect("write UTF8_DONE");
                output.flush().expect("flush UTF-8 fixture payload");
            }
            "quit" => return,
            _ => {}
        }
    }
}

#[test]
fn background_pty_fixture_root() {
    if std::env::var_os("AGENTTERM_PTY_FIXTURE_ROOT").is_none() {
        return;
    }
    let pid_file = std::env::var("AGENTTERM_PTY_FIXTURE_PID_FILE")
        .expect("PTY fixture pid file environment variable");
    let mut child = spawn_test_helper(
        "background_pty_fixture_leaf",
        &[("AGENTTERM_PTY_FIXTURE_LEAF", "1")],
    );
    fs::write(&pid_file, format!("{} {}", std::process::id(), child.id()))
        .expect("write PTY fixture process IDs");

    let stdout = io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "PTY_READY").expect("write PTY_READY");
    output.flush().expect("flush PTY_READY");

    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let count = input.read_line(&mut line).expect("read PTY fixture line");
        if count == 0 {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        let command = line.trim();
        if command == "quit" {
            break;
        }
        if command == "burst" {
            output
                .write_all(&vec![b'A'; 150_000])
                .expect("write PTY burst");
            writeln!(output, "\nBURST_DONE").expect("write BURST_DONE");
        } else {
            writeln!(output, "ECHO:{command}").expect("write PTY echo");
        }
        output.flush().expect("flush PTY fixture output");
    }
    let _ = child.kill();
    let _ = child.wait();
}
