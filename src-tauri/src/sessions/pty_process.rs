//! PTY process backend for sessions: command construction, spawning, output
//! pumping/UTF-8 buffering, Windows job objects and process-group teardown.
//!
//! Moved verbatim from `sessions.rs`; helpers used only here stay private, shared ones are `pub(super)`.

use super::*;

pub(super) fn has_utf8_locale(value: Option<&std::ffi::OsStr>) -> bool {
    value.and_then(|item| item.to_str()).is_some_and(|text| {
        let lower = text.to_ascii_lowercase();
        lower.contains("utf-8") || lower.contains("utf8")
    })
}

#[cfg(windows)]
fn windows_console_codepage_utf8() {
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

/// Builds the command and environment for `spawn_pty` so command selection
/// (including Windows `.cmd`/`.bat` wrappers), verbatim path stripping, and
/// UTF-8 locale setup can be unit-tested without opening a ConPTY host.
pub(super) fn build_pty_command(
    binary: &std::path::Path,
    cwd: &std::path::Path,
    additional_args: &[String],
    additional_env: &[(String, String)],
) -> CommandBuilder {
    let clean_binary = strip_windows_verbatim(binary);
    let clean_cwd = strip_windows_verbatim(cwd);
    let mut command = if is_windows_batch(&clean_binary) {
        let mut wrapped = CommandBuilder::new(windows_cmd_executable());
        wrapped.arg("/D");
        wrapped.arg("/C");
        wrapped.arg(&clean_binary);
        wrapped
    } else {
        CommandBuilder::new(&clean_binary)
    };
    for argument in additional_args {
        command.arg(argument);
    }
    for (key, value) in additional_env {
        command.env(key, value);
    }
    command.cwd(clean_cwd.as_os_str());
    for (key, _) in std::env::vars() {
        if ENV_BLOCKLIST.contains(&key.as_str()) {
            command.env_remove(&key);
        }
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("PYTHONUTF8", "1");
    command.env("PYTHONIOENCODING", "utf-8");
    if !has_utf8_locale(std::env::var_os("LANG").as_deref()) {
        command.env("LANG", "C.UTF-8");
    }
    if !has_utf8_locale(std::env::var_os("LC_ALL").as_deref()) {
        command.env("LC_ALL", "C.UTF-8");
    }
    command
}

pub(crate) fn strip_windows_verbatim(path: &std::path::Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

pub fn spawn_pty(
    binary: &std::path::Path,
    cwd: &std::path::Path,
    rows: u16,
    cols: u16,
    additional_args: &[String],
    additional_env: &[(String, String)],
) -> Result<SpawnedPty, String> {
    #[cfg(windows)]
    windows_console_codepage_utf8();
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|error| format!("无法创建终端：{error}"))?;

    let command = build_pty_command(binary, cwd, additional_args, additional_env);

    #[cfg(windows)]
    let (child, job) = match pair.slave.spawn_command_in_job(command.clone()) {
        Ok((child, job)) => (child, Some(job)),
        Err(error) => {
            eprintln!("AgentTerm 无法在 CLI 启动前绑定 Windows Job，回退为非隔离启动：{error}");
            let child = pair
                .slave
                .spawn_command(command)
                .map_err(|error| format!("无法启动终端进程：{error}"))?;
            // No Job handle means no isolation proof; recovery remains blocked.
            (child, None)
        }
    };
    #[cfg(not(windows))]
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| format!("无法启动终端进程：{error}"))?;
    drop(pair.slave);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| format!("无法读取终端输出：{error}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| format!("无法写入终端：{error}"))?;

    Ok(SpawnedPty {
        master: pair.master,
        child,
        writer,
        reader,
        #[cfg(windows)]
        job,
    })
}

/// Incremental UTF-8 decoder for PTY reads.
///
/// A single `read()` is not guaranteed to end on a character boundary: a 3-byte
/// Chinese character or 4-byte emoji can be split across two reads. Decoding each
/// chunk independently with `from_utf8_lossy` would permanently replace the
/// half-character with U+FFFD (#16). Instead we keep the trailing incomplete
/// bytes and prepend them to the next chunk, so every character is decoded once
/// and only when it is complete.
#[derive(Default)]
pub(super) struct Utf8Stream {
    /// Bytes of a character whose remaining bytes have not arrived yet.
    pending: Vec<u8>,
}

impl Utf8Stream {
    /// Feed raw bytes, return only the complete, valid UTF-8 text available now.
    /// Any trailing incomplete character is buffered for the next call.
    pub(super) fn push(&mut self, bytes: &[u8]) -> String {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);

        let mut out = String::new();
        let mut rest: &[u8] = &data;
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&rest[..valid]));
                    match error.error_len() {
                        // Genuinely invalid bytes: replace them and keep scanning
                        // so valid bytes after them are not lost.
                        Some(len) => {
                            out.push('\u{FFFD}');
                            rest = &rest[valid + len..];
                        }
                        // Incomplete character at the end: keep it for next read.
                        None => {
                            self.pending = rest[valid..].to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// Flush any buffered bytes at EOF. An incomplete character here is truly
    /// truncated, so it is decoded lossily exactly once.
    pub(super) fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let bytes = std::mem::take(&mut self.pending);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

const ESCAPE_SCAN_LIMIT: usize = 8 * 1024;

pub(super) fn trim_buffer_front(data: &mut String, max_bytes: usize) {
    if data.len() <= max_bytes {
        return;
    }
    let cut = data.len() - max_bytes;
    let mut boundary = data
        .char_indices()
        .map(|(index, _)| index)
        .find(|index| *index >= cut)
        .unwrap_or(data.len());
    // Prefer starting on a fresh line shortly after `cut` so we never slice
    // through an ANSI CSI/OSC escape sequence and leave raw control garbage.
    let search_end = data
        .char_indices()
        .map(|(index, _)| index)
        .find(|index| *index >= boundary.saturating_add(16 * 1024))
        .unwrap_or(data.len());
    if let Some(newline_rel) = data[boundary..search_end].find('\n') {
        boundary = boundary + newline_rel + 1;
    } else if let Some(esc_rel) = data[..boundary].rfind('\x1b') {
        let between = &data.as_bytes()[esc_rel..boundary];
        if between.len() <= ESCAPE_SCAN_LIMIT && !escape_sequence_complete(between) {
            // Skip the incomplete escape payload rather than replaying `[38;2;...m`.
            if let Some(tail_end) = find_escape_end(between, &data.as_bytes()[boundary..]) {
                let candidate = boundary + tail_end;
                if data.is_char_boundary(candidate) {
                    boundary = candidate;
                }
            }
        }
    }
    data.drain(..boundary);
}

fn escape_sequence_complete(slice: &[u8]) -> bool {
    if slice.len() < 2 || slice[0] != 0x1b {
        return true;
    }
    match slice[1] {
        b'[' => slice[2..].iter().any(|byte| (0x40..=0x7e).contains(byte)),
        b']' => {
            slice[2..].contains(&0x07) || slice[2..].windows(2).any(|pair| pair == [0x1b, b'\\'])
        }
        _ => slice.len() >= 3,
    }
}

/// Find the first byte after an escape sequence that started before the
/// truncation boundary. `prefix` holds the sequence from ESC up to the
/// boundary; `rest` starts at the boundary. OSC payloads (ESC ] ...) may
/// contain printable bytes, so they must be terminated by BEL or ST
/// (ESC backslash), never by the first printable byte.
fn find_escape_end(prefix: &[u8], rest: &[u8]) -> Option<usize> {
    let limit = rest.len().min(ESCAPE_SCAN_LIMIT);
    let rest = &rest[..limit];
    match prefix.get(1) {
        Some(b']') => rest.iter().enumerate().find_map(|(index, byte)| {
            if *byte == 0x07 {
                return Some(index + 1);
            }
            if *byte == 0x1b && rest.get(index + 1) == Some(&b'\\') {
                return Some(index + 2);
            }
            None
        }),
        Some(b'[') => rest
            .iter()
            .position(|byte| (0x40..=0x7e).contains(byte))
            .map(|index| index + 1),
        _ => rest.iter().position(|byte| *byte == 0x07 || *byte == b'\n'),
    }
}

/// The PTY read loop, extracted from the spawned thread so the exact product
/// code path can be unit-tested with a controlled reader and event ordering.
///
/// `sink` receives each decoded chunk; returning false stops the loop (used for
/// emit failures). After `archived` is set, no further chunks are produced, so a
/// descendant that keeps the PTY open cannot inject output into a finished
/// session (#15).
pub(super) fn pump_reader(
    reader: &mut dyn Read,
    buffer: &Mutex<OutputBuffer>,
    archived: &std::sync::atomic::AtomicBool,
    sink: &mut dyn FnMut(SessionOutput) -> bool,
) {
    let mut chunk = [0u8; READ_BUFFER_SIZE];
    let mut decoder = Utf8Stream::default();
    loop {
        if archived.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => {
                let text = decoder.push(&chunk[..count]);
                if text.is_empty() {
                    continue; // only a partial character so far
                }
                // The archive decision and buffer update still share the lock;
                // the watcher takes this same lock before marking the session
                // archived (#19). The live delivery happens after the guard is
                // dropped so an app event can never block the archive path.
                let Ok(mut guard) = buffer.lock() else {
                    break;
                };
                if archived.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                guard.end_offset += text.len() as u64;
                guard.data.push_str(&text);
                trim_buffer_front(&mut guard.data, MAX_BUFFER_CHARS);
                let event = SessionOutput {
                    data: text,
                    end_offset: guard.end_offset,
                };
                drop(guard);
                if !sink(event) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    // Flush any character left incomplete at EOF so it is not silently lost (it
    // is genuinely truncated by then, so lossy is correct).
    let tail = decoder.finish();
    if !tail.is_empty() {
        let Ok(mut guard) = buffer.lock() else {
            return;
        };
        if !archived.load(std::sync::atomic::Ordering::Acquire) {
            guard.end_offset += tail.len() as u64;
            guard.data.push_str(&tail);
            let event = SessionOutput {
                data: tail,
                end_offset: guard.end_offset,
            };
            drop(guard);
            let _ = sink(event);
        }
    }
}

/// Forcefully terminate the child's whole process group. Used only on the
/// drain-timeout path, when a descendant still holds the PTY output end and the
/// reader cannot reach EOF (#15). The child is its own session leader (portable-pty
/// calls setsid), so a negative pid targets only that terminal's processes.
#[cfg(unix)]
pub(crate) fn kill_process_group(pgid: Option<libc::pid_t>) {
    if let Some(pgid) = pgid
        && pgid > 1
    {
        // Safety: never signal our own process group.
        let own_pgid = unsafe { libc::getpgrp() };
        if pgid == own_pgid {
            return;
        }
        // SIGKILL cannot be caught, so descendants cannot keep the PTY open.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

/// Attach-after-spawn Job Object used by non-PTY helper processes.
/// Direct CLI PTY sessions use `spawn_command_in_job` instead so descendants
/// cannot escape before the root process is assigned and verified.
#[cfg(windows)]
pub struct WinJob {
    handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
unsafe impl Send for WinJob {}
#[cfg(windows)]
unsafe impl Sync for WinJob {}

#[cfg(windows)]
impl WinJob {
    pub(crate) fn attach(process_handle: std::os::windows::io::RawHandle) -> std::io::Result<Self> {
        use std::ffi::c_void;
        #[repr(C)]
        #[derive(Default)]
        struct BasicLimits {
            process_time: i64,
            job_time: i64,
            flags: u32,
            min_ws: usize,
            max_ws: usize,
            active_limit: u32,
            affinity: usize,
            priority: u32,
            scheduling: u32,
        }
        #[repr(C)]
        #[derive(Default)]
        struct IoCounters {
            data: [u64; 6],
        }
        #[repr(C)]
        #[derive(Default)]
        struct ExtendedLimits {
            basic: BasicLimits,
            io: IoCounters,
            process_mem: usize,
            job_mem: usize,
            peak_process_mem: usize,
            peak_job_mem: usize,
        }
        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
        type Handle = *mut c_void;
        unsafe extern "system" {
            fn CreateJobObjectW(attributes: Handle, name: *const u16) -> Handle;
            fn SetInformationJobObject(
                job: Handle,
                class: i32,
                data: *const c_void,
                size: u32,
            ) -> i32;
            fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
            fn CloseHandle(handle: Handle) -> i32;
        }

        let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut limits = ExtendedLimits::default();
        limits.basic.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION as i32,
                (&limits as *const ExtendedLimits).cast(),
                std::mem::size_of::<ExtendedLimits>() as u32,
            )
        } == 0
        {
            let error = std::io::Error::last_os_error();
            unsafe { CloseHandle(job) };
            return Err(error);
        }
        if unsafe { AssignProcessToJobObject(job, process_handle.cast()) } == 0 {
            let error = std::io::Error::last_os_error();
            unsafe { CloseHandle(job) };
            return Err(error);
        }
        Ok(Self { handle: job })
    }

    pub(crate) fn terminate(&self) {
        unsafe extern "system" {
            fn TerminateJobObject(job: *mut std::ffi::c_void, exit_code: u32) -> i32;
        }
        if !self.handle.is_null() {
            unsafe {
                TerminateJobObject(self.handle, 1);
            }
        }
    }
}

#[cfg(windows)]
impl Drop for WinJob {
    fn drop(&mut self) {
        unsafe extern "system" {
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

/// Terminate a child, distinguishing "already exited" from "termination failed".
/// Extracted so the failure path can be exercised with a fake child (#17).
pub(super) fn terminate_child(child: &mut dyn portable_pty::Child) -> Result<(), String> {
    match child.try_wait() {
        Ok(Some(_)) => Ok(()), // already exited: stopping is a no-op success
        Ok(None) => child
            .kill()
            .map_err(|error| format!("无法结束会话：{error}")),
        Err(error) => Err(format!("无法确认会话状态：{error}")),
    }
}

/// Returns true if the reader finished within the deadline, false on timeout.
/// Extracted so the timeout path (#12) can be unit-tested with a short deadline.
pub(super) fn wait_for_drain(
    read_done: &(Mutex<bool>, std::sync::Condvar),
    timeout: std::time::Duration,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    let Ok(mut done) = read_done.0.lock() else {
        return false;
    };
    while !*done {
        let now = std::time::Instant::now();
        if now >= deadline {
            return false;
        }
        let remaining = deadline.saturating_duration_since(now);
        let step = remaining.min(std::time::Duration::from_millis(500));
        match read_done.1.wait_timeout(done, step) {
            Ok((guard, _)) => done = guard,
            Err(_) => return false,
        }
    }
    true
}

pub(super) struct SessionReservation {
    pub(super) pending: Arc<Mutex<HashMap<String, Option<String>>>>,
    pub(super) id: String,
    pub(super) recovery_source_id: Option<String>,
}

impl Drop for SessionReservation {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&self.id);
        }
    }
}

#[cfg(all(test, windows))]
mod windows_job_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    fn process_is_alive(pid: u32) -> bool {
        let process = unsafe { OpenProcess(0x1000, 0, pid) };
        if process.is_null() {
            return false;
        }
        let mut code = 0;
        let ok = unsafe { GetExitCodeProcess(process, &mut code) };
        unsafe { CloseHandle(process) };
        ok != 0 && code == 259
    }

    fn wait_until(label: &str, timeout: Duration, mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + timeout;
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {label}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn drain_pty_process(
        mut reader: Box<dyn Read + Send>,
        mut writer: Box<dyn std::io::Write + Send>,
    ) -> Result<(), String> {
        let mut data = [0; 8192];
        let mut decoder = Utf8Stream::default();
        let mut terminal = String::new();
        loop {
            let read = match reader.read(&mut data) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => return Ok(()),
                Err(error) => return Err(format!("PTY reader failed: {error}")),
            };
            if read == 0 {
                return Ok(());
            }
            terminal.push_str(&decoder.push(&data[..read]));
            let mut answered = false;
            for (query, response) in [
                ("\x1b[6n", "\x1b[1;1R"),
                ("\x1b[c", "\x1b[?1;2c"),
                ("\x1b[>c", "\x1b[>0;0;0c"),
            ] {
                while let Some(index) = terminal.find(query) {
                    terminal.replace_range(index..index + query.len(), "");
                    writer
                        .write_all(response.as_bytes())
                        .map_err(|error| format!("PTY query response failed: {error}"))?;
                    answered = true;
                }
            }
            if answered {
                writer
                    .flush()
                    .map_err(|error| format!("PTY query flush failed: {error}"))?;
            }
        }
    }

    #[test]
    #[ignore = "spawned only by windows PTY job test"]
    fn windows_pty_descendant_helper() {
        let pid_file = std::path::PathBuf::from(
            std::env::var_os("AGENTTERM_PTY_TEST_PIDFILE")
                .expect("descendant helper requires AGENTTERM_PTY_TEST_PIDFILE"),
        );
        let staged_pid_file = pid_file.with_extension("pid.tmp");
        std::fs::write(&staged_pid_file, format!("{}\n", std::process::id())).unwrap();
        std::fs::rename(&staged_pid_file, &pid_file).unwrap();
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn windows_cmd_descendant_stays_in_job_and_dies_when_job_closes() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-pty-job-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let pid_file = root.join("descendant.pid");
        let staged_pid_file = root.join("descendant.pid.tmp");
        let test_binary = std::env::current_exe().unwrap();
        let wrapper = root.join("start-cli.cmd");
        std::fs::write(
            &wrapper,
            concat!(
                "@echo off\r\n",
                "\"%AGENTTERM_PTY_TEST_CHILD_EXE%\" --ignored --nocapture --exact ",
                "sessions::pty_process::windows_job_tests::windows_pty_descendant_helper\r\n",
                "exit /b %ERRORLEVEL%\r\n",
            ),
        )
        .unwrap();
        let pty = spawn_pty(
            &wrapper,
            &root,
            24,
            80,
            &[],
            &[
                (
                    "AGENTTERM_PTY_TEST_PIDFILE".to_string(),
                    pid_file.to_string_lossy().into_owned(),
                ),
                (
                    "AGENTTERM_PTY_TEST_CHILD_EXE".to_string(),
                    test_binary.to_string_lossy().into_owned(),
                ),
            ],
        )
        .unwrap();
        let SpawnedPty {
            master,
            mut child,
            writer,
            reader,
            job,
        } = pty;
        let job = job.expect("Windows Job must exist");
        let drain = std::thread::spawn(move || drain_pty_process(reader, writer));
        let pid_deadline = Instant::now() + Duration::from_secs(20);
        let descendant_pid = loop {
            if let Ok(text) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = text.trim().parse::<u32>()
                && pid > 0
            {
                break pid;
            }
            if Instant::now() >= pid_deadline {
                let root_exited = child.try_wait().ok().flatten().is_some();
                panic!(
                    "timed out waiting for descendant pid file; rootExited={root_exited}, \
                     pidFilePresent={}, stagedPidPresent={}",
                    pid_file.is_file(),
                    staged_pid_file.is_file(),
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(
            job.contains_process(descendant_pid),
            "cmd.exe descendant escaped the Kill-on-Close Job"
        );
        assert!(process_is_alive(descendant_pid));

        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
        }
        wait_until("root cmd.exe exit", Duration::from_secs(10), || {
            child.try_wait().unwrap().is_some()
        });
        assert!(
            job.contains_process(descendant_pid),
            "descendant left the Job when the root cmd.exe exited"
        );
        assert!(
            process_is_alive(descendant_pid),
            "descendant died when only the root cmd.exe exited"
        );

        drop(job);
        wait_until(
            "Job close to terminate descendant",
            Duration::from_secs(10),
            || !process_is_alive(descendant_pid),
        );
        drop(master);
        let drain_deadline = Instant::now() + Duration::from_secs(3);
        while !drain.is_finished() && Instant::now() < drain_deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            drain.is_finished(),
            "PTY reader did not finish after Job close"
        );
        drain
            .join()
            .map_err(|_| "PTY reader panicked".to_string())
            .and_then(|result| result)
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
