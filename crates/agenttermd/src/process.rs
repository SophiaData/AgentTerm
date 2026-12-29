use std::fs::OpenOptions;
use std::io;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command};

pub struct ManagedChild {
    child: Child,
    start_ts: Option<u64>,
    reaped: bool,
    diagnostic: Option<std::sync::mpsc::Receiver<crate::workflow_runtime::CliOutput>>,
    stderr_drain: Option<std::sync::mpsc::Receiver<()>>,
    review_output: Option<std::sync::mpsc::Receiver<io::Result<String>>>,
    pub(crate) usage_attempt_id: Option<String>,
    #[cfg(windows)]
    job: JobHandle,
}

fn write_input(mut stdin: impl Write, input: &[u8]) -> io::Result<()> {
    stdin.write_all(input)
}

#[cfg(windows)]
fn stop_suspended_child(child: &mut Child) {
    if let Err(error) = child.kill().and_then(|()| child.wait()) {
        eprintln!("AgentTerm suspended worker cleanup failed: {error}");
    }
}

impl ManagedChild {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        Self::spawn_with_input(command, None)
    }

    pub fn spawn_with_input(command: &mut Command, input: Option<&[u8]>) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
        }
        let child = command.spawn()?;
        #[cfg(windows)]
        let mut child = child;
        let start_ts = process_start_ts(child.id());
        #[cfg(windows)]
        let job = match JobHandle::attach(&child) {
            Ok(job) => job,
            Err(error) => {
                stop_suspended_child(&mut child);
                return Err(error);
            }
        };
        #[cfg(windows)]
        if let Err(error) = resume_suspended_primary_thread(child.id()) {
            stop_suspended_child(&mut child);
            return Err(error);
        }
        let mut managed = Self {
            child,
            start_ts,
            reaped: false,
            diagnostic: None,
            stderr_drain: None,
            review_output: None,
            usage_attempt_id: None,
            #[cfg(windows)]
            job,
        };
        if let Some(input) = input {
            let stdin = managed.child.stdin.take().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "子进程未配置标准输入管道")
            })?;
            let input = input.to_vec();
            std::thread::Builder::new()
                .name("agentterm-stdin-writer".into())
                .spawn(move || {
                    if let Err(error) = write_input(stdin, &input) {
                        eprintln!("AgentTerm worker stdin write failed: {:?}", error.kind());
                    }
                })?;
        }
        Ok(managed)
    }

    pub(crate) fn drain_stdout(
        &mut self,
        classify: impl FnOnce(std::process::ChildStdout) -> crate::workflow_runtime::CliOutput
        + Send
        + 'static,
    ) -> io::Result<()> {
        let stdout = self.child.stdout.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "子进程未配置标准输出管道")
        })?;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("agentterm-cli-diagnostic".into())
            .spawn(move || {
                let _ = sender.send(classify(stdout));
            })?;
        self.diagnostic = Some(receiver);
        Ok(())
    }

    pub(crate) fn take_cli_output(&mut self) -> Option<crate::workflow_runtime::CliOutput> {
        // Descendants may retain the write end after the CLI itself exits.
        self.diagnostic
            .take()?
            .recv_timeout(std::time::Duration::from_millis(500))
            .ok()
    }

    pub(crate) fn drain_stderr(&mut self, path: PathBuf, limit: usize) -> io::Result<()> {
        let stderr = self.child.stderr.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "子进程未配置标准错误管道")
        })?;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("agentterm-cli-stderr".into())
            .spawn(move || {
                drain_bounded_stderr(stderr, &path, limit);
                let _ = sender.send(());
            })?;
        self.stderr_drain = Some(receiver);
        Ok(())
    }

    pub(crate) fn finish_stderr(&mut self) {
        if let Some(receiver) = self.stderr_drain.take() {
            let _ = receiver.recv_timeout(std::time::Duration::from_millis(500));
        }
    }

    pub(crate) fn drain_review_output(&mut self, limit: u64) -> io::Result<()> {
        let stdout = self.child.stdout.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "子进程未配置标准输出管道")
        })?;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("agentterm-review-output".into())
            .spawn(move || {
                let _ = sender.send(read_complete_output(stdout, limit));
            })?;
        self.review_output = Some(receiver);
        Ok(())
    }

    pub(crate) fn take_review_output(&mut self) -> Option<String> {
        self.review_output
            .take()?
            .recv_timeout(std::time::Duration::from_millis(500))
            .ok()?
            .ok()
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn start_ts(&self) -> Option<u64> {
        self.start_ts
    }

    pub fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status)
    }

    pub fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }

    pub fn terminate(&mut self) -> io::Result<()> {
        if self.reaped {
            return Ok(());
        }
        #[cfg(windows)]
        unsafe {
            if windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job.0, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(());
        }
        #[cfg(unix)]
        if valid_process_group_id(self.child.id()) {
            let result = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
            if result == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(error);
        }
        #[cfg(not(any(unix, windows)))]
        {
            return self.child.kill();
        }
        #[allow(unreachable_code)]
        self.child.kill()
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        match self.child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {}
            Err(error) => {
                eprintln!("AgentTerm worker status unavailable: {error}");
                return;
            }
        }
        if let Err(error) = self.terminate() {
            eprintln!("AgentTerm worker scope termination failed: {error}");
            if let Err(error) = self.child.kill() {
                eprintln!("AgentTerm worker kill failed: {error}");
                return;
            }
        }
        if let Err(error) = self.child.wait() {
            eprintln!("AgentTerm worker reap failed: {error}");
        }
    }
}

fn read_complete_output(mut stream: impl Read, limit: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    (&mut stream)
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        // Drain excess bytes so a verbose reviewer can exit normally.
        io::copy(&mut stream, &mut io::sink())?;
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "review output exceeds its byte limit",
        ));
    }
    String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn drain_bounded_stderr(stderr: ChildStderr, path: &Path, limit: usize) {
    drain_bounded_stream(stderr, path, limit, TRUNCATION_MARKER);
}

fn drain_bounded_stream(mut stream: impl Read, path: &Path, limit: usize, marker: &[u8]) {
    let mut tail = Vec::with_capacity(limit);
    let mut buffer = [0_u8; 4096];
    let mut truncated = false;
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => {
                tail.extend_from_slice(&buffer[..size]);
                let tail_limit = limit.saturating_sub(marker.len());
                if tail.len() > tail_limit {
                    let remove = tail.len() - tail_limit;
                    tail.drain(..remove);
                    truncated = true;
                }
                write_bounded_file(path, &tail, truncated, marker);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    write_bounded_file(path, &tail, truncated, marker);
}

fn write_bounded_file(path: &Path, tail: &[u8], truncated: bool, marker: &[u8]) {
    let Ok(mut file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
    else {
        return;
    };
    if truncated {
        let _ = file.write_all(marker);
    }
    let _ = file.write_all(tail);
}

const TRUNCATION_MARKER: &[u8] = b"[AgentTerm stderr truncated; showing the tail]\n";

#[cfg(windows)]
struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for JobHandle {}

#[cfg(windows)]
impl JobHandle {
    fn attach(child: &Child) -> io::Result<Self> {
        use std::mem::size_of;
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            return Err(io::Error::last_os_error());
        }
        let assigned = unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as _) };
        if assigned == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(5) {
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "无法将子进程加入隔离 Job Object：当前进程不允许嵌套 Job 或权限不足（ERROR_ACCESS_DENIED）：{error}"
                    ),
                ));
            }
            return Err(error);
        }
        Ok(job)
    }
}

#[cfg(windows)]
fn resume_suspended_primary_thread(pid: u32) -> io::Result<()> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        if unsafe { Thread32First(snapshot, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            if entry.th32OwnerProcessID == pid {
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let resumed = unsafe { ResumeThread(thread) };
                unsafe {
                    CloseHandle(thread);
                }
                if resumed == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            if unsafe { Thread32Next(snapshot, &mut entry) } == 0 {
                break;
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("无法定位已挂起子进程 {pid} 的主线程"),
        ))
    })();
    unsafe {
        CloseHandle(snapshot);
    }
    result
}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

pub fn pid_alive(pid: u32, start_ts: u64) -> bool {
    if !process_alive(pid) {
        return false;
    }
    start_ts == 0 || process_start_ts(pid).is_some_and(|actual| actual.abs_diff(start_ts) <= 20)
}

#[cfg(windows)]
pub fn stop_orphan(pid: u32, start_ts: u64) -> bool {
    use std::thread;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

    if !process_alive(pid) {
        return true;
    }
    // Fail closed like the Unix branch: when the caller pinned a start time
    // and we cannot read the candidate's own start time, refusing to terminate
    // is safer than killing a process whose PID may have been reused.
    if start_ts != 0 {
        let Some(actual) = process_start_ts(pid) else {
            return true;
        };
        if actual.abs_diff(start_ts) > 20 {
            return true;
        }
    }
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return !process_alive(pid);
    }
    let _ = unsafe { TerminateProcess(handle, 1) };
    unsafe {
        CloseHandle(handle);
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while process_alive(pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    !process_alive(pid)
}

#[cfg(unix)]
pub fn stop_orphan(pid: u32, start_ts: u64) -> bool {
    use std::thread;
    use std::time::{Duration, Instant};

    if !valid_process_group_id(pid) || !process_group_alive(pid) {
        return true;
    }
    if start_ts != 0 {
        let Some(actual) = process_start_ts(pid) else {
            return true;
        };
        if actual.abs_diff(start_ts) > 20 {
            return true;
        }
    }
    let group = -(pid as i32);
    unsafe {
        libc::kill(group, libc::SIGTERM);
    }
    let graceful = Instant::now() + Duration::from_millis(500);
    while process_group_alive(pid) && Instant::now() < graceful {
        reap_if_own_child(pid);
        thread::sleep(Duration::from_millis(20));
    }
    if process_group_alive(pid) {
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
        let forced = Instant::now() + Duration::from_secs(1);
        while process_group_alive(pid) && Instant::now() < forced {
            reap_if_own_child(pid);
            thread::sleep(Duration::from_millis(20));
        }
    }
    reap_if_own_child(pid);
    !process_group_alive(pid)
}

#[cfg(unix)]
fn reap_if_own_child(pid: u32) {
    let mut status = 0;
    unsafe {
        libc::waitpid(pid as i32, &mut status, libc::WNOHANG);
    }
}

#[cfg(not(any(unix, windows)))]
pub fn stop_orphan(_: u32, _: u64) -> bool {
    true
}

#[cfg(windows)]
pub(crate) fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let mut exit_code = 0;
    let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) };
    unsafe {
        CloseHandle(handle);
    }
    ok != 0 && exit_code == STILL_ACTIVE as u32
}

#[cfg(windows)]
pub(crate) fn process_start_ts(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 {
        return None;
    }
    let ticks = u64::from(created.dwLowDateTime) | (u64::from(created.dwHighDateTime) << 32);
    ticks
        .checked_div(10_000)
        .and_then(|millis| millis.checked_sub(11_644_473_600_000))
}

#[cfg(all(unix, target_os = "linux"))]
pub(crate) fn process_alive(pid: u32) -> bool {
    if !valid_process_group_id(pid) {
        return false;
    }
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .and_then(|(_, fields)| fields.split_whitespace().next())
        .is_some_and(|state| !matches!(state, "Z" | "X"))
}

/// Real process state from libproc. `None` means the kernel has no such
/// process (or refused to describe it); a zombie still yields a record with
/// `pbi_status == SZOMB` until its parent reaps it.
#[cfg(target_os = "macos")]
fn macos_process_info(pid: u32) -> Option<libc::proc_bsdinfo> {
    if !valid_process_group_id(pid) {
        return None;
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            std::ptr::from_mut(&mut info).cast(),
            size,
        )
    };
    (written == size).then_some(info)
}

#[cfg(target_os = "macos")]
pub(crate) fn process_alive(pid: u32) -> bool {
    // `kill(pid, 0)` also succeeds for a zombie; `proc_pidinfo` reports the
    // process state, so exclude `SZOMB` just like the Linux `/proc/<pid>/stat`
    // check and the Windows exit-code check do.
    macos_process_info(pid).is_some_and(|info| info.pbi_status != libc::SZOMB)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn process_alive(pid: u32) -> bool {
    if !valid_process_group_id(pid) {
        return false;
    }
    let result = unsafe { libc::kill(pid as i32, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(unix)]
fn process_group_alive(pid: u32) -> bool {
    if !valid_process_group_id(pid) {
        return false;
    }
    let result = unsafe { libc::kill(-(pid as i32), 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(unix)]
fn valid_process_group_id(pid: u32) -> bool {
    pid != 0 && pid <= i32::MAX as u32
}

#[cfg(all(unix, target_os = "linux"))]
pub(crate) fn process_start_ts(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    let ticks = fields.get(19)?.parse::<u64>().ok()?;
    let uptime = std::fs::read_to_string("/proc/stat").ok()?;
    let boot_seconds = uptime
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse::<u64>()
        .ok()?;
    let clock_ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if clock_ticks <= 0 {
        return None;
    }
    Some(
        boot_seconds
            .saturating_mul(1_000)
            .saturating_add(ticks.saturating_mul(1_000) / clock_ticks as u64),
    )
}

#[cfg(target_os = "macos")]
pub(crate) fn process_start_ts(pid: u32) -> Option<u64> {
    let info = macos_process_info(pid)?;
    // Same epoch-millisecond unit as the Linux btime+tick and Windows FILETIME
    // paths, so the shared 20ms PID-reuse tolerance means the same thing here.
    Some(
        info.pbi_start_tvsec
            .saturating_mul(1_000)
            .saturating_add(info.pbi_start_tvusec / 1_000),
    )
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn process_start_ts(_: u32) -> Option<u64> {
    None
}

#[cfg(windows)]
pub fn short_path(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let text = path.to_string_lossy();
    let normalized = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.into_owned()
    };
    let input = Path::new(&normalized)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let required = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
    if required == 0 {
        return path.to_path_buf();
    }
    let mut output = vec![0_u16; required as usize];
    let written = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), required) };
    if written == 0 || written >= required {
        return path.to_path_buf();
    }
    output.truncate(written as usize);
    PathBuf::from(OsString::from_wide(&output))
}

#[cfg(not(windows))]
pub fn short_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    #[test]
    fn incomplete_worker_input_reports_write_failure() {
        let mut buffer = [0_u8; 2];
        let error = write_input(&mut buffer[..], b"input").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
    }

    #[test]
    fn bounded_stderr_writer_marks_and_replaces_truncated_tail() {
        let path = std::env::temp_dir().join(format!(
            "agentterm-bounded-stderr-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        write_bounded_file(&path, b"tail", true, TRUNCATION_MARKER);
        let output = fs::read_to_string(&path).unwrap();
        assert!(output.starts_with("[AgentTerm stderr truncated;"));
        assert!(output.ends_with("tail"));
        assert!(output.len() <= 8 * 1024);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn review_output_accepts_the_exact_limit_and_drains_past_it() {
        let approval = br#"{"decision":"APPROVE","summary":"checked"}"#;
        let limit = approval.len() as u64;
        let complete = read_complete_output(approval.as_slice(), limit).unwrap();
        assert_eq!(complete.as_bytes(), approval);

        let oversized = [b"prefix\n".as_slice(), approval].concat();
        let mut stream = oversized.as_slice();
        let error = read_complete_output(&mut stream, limit).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(stream.is_empty());
    }

    #[test]
    fn review_output_rejects_invalid_encoding_and_read_failure() {
        let invalid = read_complete_output(&[0xff][..], 64).unwrap_err();
        assert_eq!(invalid.kind(), io::ErrorKind::InvalidData);
        let approval = br#"{"decision":"APPROVE","summary":"checked"}"#;
        let stream = approval.as_slice().chain(FailedRead);
        assert!(read_complete_output(stream, 64).is_err());
    }

    struct FailedRead;

    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("incomplete reviewer output"))
        }
    }

    #[test]
    fn dropping_a_managed_child_terminates_its_process_scope() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        let child = ManagedChild::spawn(&mut command).unwrap();
        let pid = child.pid();
        let start_ts = child.start_ts().unwrap_or(0);
        assert!(pid_alive(pid, start_ts));
        drop(child);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && pid_alive(pid, start_ts) {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(!pid_alive(pid, start_ts));
    }

    #[test]
    fn startup_recovery_can_stop_an_orphan_process_scope() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        let child = ManagedChild::spawn(&mut command).unwrap();
        let pid = child.pid();
        let start_ts = child.start_ts().unwrap_or(0);
        assert!(stop_orphan(pid, start_ts));
        assert!(!pid_alive(pid, start_ts));
        drop(child);
    }

    #[test]
    fn large_stdin_input_does_not_block_spawn() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 3 127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 2"]);
            command
        };
        command.stdin(std::process::Stdio::piped());
        let input = vec![b'x'; 1024 * 1024];
        let started = Instant::now();
        let child = ManagedChild::spawn_with_input(&mut command, Some(&input)).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "spawn blocked while writing {} bytes",
            input.len()
        );
        drop(child);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn pid_alive_reports_the_current_process_and_its_start_timestamp() {
        let pid = std::process::id();
        let start_ts =
            process_start_ts(pid).expect("the current process reports a start timestamp");
        assert!(start_ts > 0, "start timestamp must be non-zero: {start_ts}");
        assert!(pid_alive(pid, start_ts));
        // Zero means "do not check the start time".
        assert!(pid_alive(pid, 0));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn pid_alive_rejects_a_mismatched_start_timestamp() {
        let pid = std::process::id();
        let start_ts =
            process_start_ts(pid).expect("the current process reports a start timestamp");
        assert!(!pid_alive(pid, start_ts.saturating_add(100_000)));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn pid_alive_is_false_for_an_exited_child_even_before_it_is_reaped() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "exit 0"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "exit 0"]);
            command
        };
        let mut child = command.spawn().unwrap();
        let pid = child.id();
        let start_ts = process_start_ts(pid).unwrap_or(0);
        // The parent has not called wait() yet, so on Unix the child is a
        // zombie: it must already count as dead instead of lingering alive.
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && pid_alive(pid, start_ts) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !pid_alive(pid, start_ts),
            "an exited child must not be reported alive before it is reaped"
        );
        child.wait().unwrap();
        assert!(!pid_alive(pid, start_ts));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn stop_orphan_refuses_to_kill_a_process_with_a_different_start_timestamp() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "sleep 30"]);
            command
        };
        let child = ManagedChild::spawn(&mut command).unwrap();
        let pid = child.pid();
        let start_ts = child
            .start_ts()
            .expect("a live ManagedChild reports its start timestamp");
        assert!(start_ts > 0);
        let wrong_start_ts = start_ts.saturating_add(100_000);
        assert!(!pid_alive(pid, wrong_start_ts));
        // `true` here means "nothing left to stop for that identity": the
        // mismatched start time must make stop_orphan leave the process alone.
        assert!(stop_orphan(pid, wrong_start_ts));
        assert!(
            pid_alive(pid, start_ts),
            "a process with a different start timestamp must never be terminated"
        );
        drop(child);
    }
}
