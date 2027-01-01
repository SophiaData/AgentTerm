#[cfg(any(windows, target_os = "macos"))]
use super::{MAX_PROCESSES, ProcessIdentity};
use super::{ProcessEntry, ProcessSample};
use std::collections::HashMap;

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    pub(super) fn process_sample(pid: u32) -> Option<ProcessSample> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
            == 0
            || ticks(exited) != 0
        {
            return None;
        }
        let mut memory = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let size = memory.cb;
        if unsafe { K32GetProcessMemoryInfo(handle.0, &mut memory, size) } == 0 {
            return None;
        }
        let started_at = (ticks(created) / 10_000).checked_sub(11_644_473_600_000)?;
        Some(ProcessSample {
            identity: ProcessIdentity { pid, started_at },
            resident_bytes: memory.WorkingSetSize as u64,
            cpu_ns: ticks(kernel)
                .saturating_add(ticks(user))
                .saturating_mul(100),
        })
    }

    pub(super) fn process_birth(pid: u32) -> Option<u64> {
        process_sample(pid).map(|sample| sample.identity.started_at)
    }

    pub(super) fn process_table() -> Result<HashMap<u32, ProcessEntry>, String> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err("无法读取 Windows 进程树".into());
        }
        let snapshot = OwnedHandle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut result = HashMap::new();
        if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
            return Err("无法读取 Windows 进程树".into());
        }
        loop {
            if result.len() >= MAX_PROCESSES {
                return Err("进程数量超过采样上限".into());
            }
            let pid = entry.th32ProcessID;
            result.insert(
                pid,
                ProcessEntry {
                    parent_pid: entry.th32ParentProcessID,
                    sample: None,
                },
            );
            if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
                break;
            }
        }
        Ok(result)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&info) as i32;
        let written = unsafe {
            libc::proc_pidinfo(
                i32::try_from(pid).ok()?,
                libc::PROC_PIDTBSDINFO,
                0,
                std::ptr::from_mut(&mut info).cast(),
                size,
            )
        };
        (written == size && info.pbi_status != libc::SZOMB).then_some(info)
    }

    pub(super) fn process_sample(pid: u32) -> Option<ProcessSample> {
        let bsd = bsd_info(pid)?;
        let mut task: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&task) as i32;
        let written = unsafe {
            libc::proc_pidinfo(
                i32::try_from(pid).ok()?,
                libc::PROC_PIDTASKINFO,
                0,
                std::ptr::from_mut(&mut task).cast(),
                size,
            )
        };
        let confirmed = bsd_info(pid)?;
        if written != size
            || bsd.pbi_start_tvsec != confirmed.pbi_start_tvsec
            || bsd.pbi_start_tvusec != confirmed.pbi_start_tvusec
        {
            return None;
        }
        Some(ProcessSample {
            identity: ProcessIdentity {
                pid,
                started_at: crate::resource_usage::macos_process_started_at_ms(
                    bsd.pbi_start_tvsec,
                    bsd.pbi_start_tvusec,
                )?,
            },
            resident_bytes: task.pti_resident_size,
            cpu_ns: task.pti_total_user.saturating_add(task.pti_total_system),
        })
    }

    pub(super) fn process_birth(pid: u32) -> Option<u64> {
        let info = bsd_info(pid)?;
        crate::resource_usage::macos_process_started_at_ms(
            info.pbi_start_tvsec,
            info.pbi_start_tvusec,
        )
    }

    pub(super) fn process_table() -> Result<HashMap<u32, ProcessEntry>, String> {
        let mut pids = vec![0_i32; MAX_PROCESSES];
        let bytes = std::mem::size_of_val(pids.as_slice()) as i32;
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        if count <= 0 || count as usize >= pids.len() {
            return Err("无法完整读取 macOS 进程树".into());
        }
        let mut result = HashMap::new();
        for pid in pids.into_iter().take(count as usize).filter(|pid| *pid > 0) {
            if let Some(info) = bsd_info(pid as u32) {
                result.insert(
                    pid as u32,
                    ProcessEntry {
                        parent_pid: info.pbi_ppid,
                        sample: None,
                    },
                );
            }
        }
        Ok(result)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    fn boot_time_ms() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        for line in stat.lines() {
            if let Some(value) = line.strip_prefix("btime ")
                && let Ok(seconds) = value.trim().parse::<u64>()
            {
                return seconds.checked_mul(1_000);
            }
        }
        None
    }

    fn clock_ticks() -> Option<u64> {
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        (ticks > 0).then_some(ticks as u64)
    }

    fn start_ticks(text: &str) -> Option<u64> {
        let open = text.find('(')?;
        let close = text.rfind(')')?;
        if close <= open {
            return None;
        }
        text.get(close + 1..)?
            .split_whitespace()
            .nth(19)?
            .parse::<u64>()
            .ok()
    }

    pub(super) fn process_birth(pid: u32) -> Option<u64> {
        let boot_time_ms = boot_time_ms()?;
        let clock_ticks = clock_ticks()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let ticks = start_ticks(&stat)?;
        boot_time_ms.checked_add(ticks.saturating_mul(1_000) / clock_ticks)
    }

    pub(super) fn process_sample(_pid: u32) -> Option<ProcessSample> {
        None
    }

    pub(super) fn process_table() -> Result<HashMap<u32, ProcessEntry>, String> {
        Err("当前操作系统暂不支持资源采样".into())
    }
}

#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(windows)]
use windows as imp;

pub(super) fn process_birth(pid: u32) -> Option<u64> {
    imp::process_birth(pid)
}

pub(super) fn process_sample(pid: u32) -> Option<ProcessSample> {
    imp::process_sample(pid)
}

// Enumerate only PID/parent relationships across the system. Open resource
// counters solely for the registered roots and their reachable descendants.
pub(super) fn process_table(
    roots: &[super::ResourceRoot],
) -> Result<HashMap<u32, ProcessEntry>, String> {
    let mut table = imp::process_table()?;
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, entry) in &table {
        children.entry(entry.parent_pid).or_default().push(pid);
    }
    let boundaries = roots
        .iter()
        .filter_map(|root| root.pid)
        .collect::<std::collections::HashSet<_>>();
    let mut stack = roots
        .iter()
        .filter_map(|root| root.pid.zip(root.started_at))
        .map(|(pid, birth)| (pid, birth, true))
        .collect::<Vec<_>>();
    let mut visited = std::collections::HashSet::new();
    while let Some((pid, expected_birth, exact)) = stack.pop() {
        if !visited.insert(pid) {
            continue;
        }
        let Some(entry) = table.get_mut(&pid) else {
            continue;
        };
        let Some(sample) = process_sample(pid) else {
            continue;
        };
        if (exact && sample.identity.started_at != expected_birth)
            || sample.identity.started_at < expected_birth
        {
            continue;
        }
        entry.sample = Some(sample);
        if let Some(descendants) = children.get(&pid) {
            stack.extend(
                descendants
                    .iter()
                    .filter(|child| !boundaries.contains(*child))
                    .map(|child| (*child, sample.identity.started_at, false)),
            );
        }
    }
    Ok(table)
}
