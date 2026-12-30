use super::WinChild;
use crate::cmdbuilder::CommandBuilder;
use crate::win::procthreadattr::ProcThreadAttributeList;
use anyhow::{bail, ensure, Error};
use filedescriptor::{FileDescriptor, OwnedHandle};
use lazy_static::lazy_static;
use shared_library::shared_library;
use std::ffi::{OsString, c_void};
use std::io::Error as IoError;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::sync::Mutex;
use std::{mem, ptr};
use winapi::shared::minwindef::DWORD;
use winapi::shared::winerror::{HRESULT, S_OK};
use winapi::um::handleapi::*;
use winapi::um::processthreadsapi::*;
use winapi::um::winbase::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    STARTF_USESTDHANDLES, STARTUPINFOEXW,
};
use winapi::um::wincon::COORD;
use winapi::um::winnt::HANDLE;

const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: DWORD = 0x00002000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
const JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION: i32 = 1;
const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;

#[repr(C)]
#[derive(Default)]
struct BasicLimits {
    process_time: i64,
    job_time: i64,
    flags: DWORD,
    min_working_set: usize,
    max_working_set: usize,
    active_limit: DWORD,
    affinity: usize,
    priority: DWORD,
    scheduling: DWORD,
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
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[repr(C)]
#[derive(Default)]
struct BasicAccounting {
    total_user_time: i64,
    total_kernel_time: i64,
    this_period_user_time: i64,
    this_period_kernel_time: i64,
    total_page_fault_count: DWORD,
    total_process_count: DWORD,
    active_process_count: DWORD,
    total_terminated_process_count: DWORD,
}

unsafe extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(
        job: HANDLE,
        info_class: i32,
        data: *const c_void,
        length: DWORD,
    ) -> i32;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> i32;
    fn IsProcessInJob(process: HANDLE, job: HANDLE, result: *mut i32) -> i32;
    fn QueryInformationJobObject(
        job: HANDLE,
        info_class: i32,
        data: *mut c_void,
        length: DWORD,
        return_length: *mut DWORD,
    ) -> i32;
    fn TerminateJobObject(job: HANDLE, exit_code: u32) -> i32;
}

pub struct WinJob {
    handle: HANDLE,
}

unsafe impl Send for WinJob {}
unsafe impl Sync for WinJob {}

impl WinJob {
    fn new() -> Result<Self, IoError> {
        let handle = unsafe { CreateJobObjectW(ptr::null_mut(), ptr::null()) };
        if handle.is_null() {
            return Err(IoError::last_os_error());
        }
        let limits = ExtendedLimits {
            basic: BasicLimits {
                flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..Default::default()
            },
            ..Default::default()
        };
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&limits as *const ExtendedLimits).cast(),
                mem::size_of::<ExtendedLimits>() as DWORD,
            )
        };
        if ok == 0 {
            let error = IoError::last_os_error();
            unsafe { CloseHandle(handle) };
            return Err(error);
        }
        Ok(Self { handle })
    }

    fn assign_and_verify(&self, process: HANDLE) -> Result<(), IoError> {
        if unsafe { AssignProcessToJobObject(self.handle, process) } == 0 {
            return Err(IoError::last_os_error());
        }
        let mut in_job = 0;
        if unsafe { IsProcessInJob(process, self.handle, &mut in_job) } == 0 {
            return Err(IoError::last_os_error());
        }
        if in_job == 0 {
            return Err(IoError::other(
                "process was not assigned to the Job Object",
            ));
        }
        let mut accounting = BasicAccounting::default();
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle,
                JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION,
                (&mut accounting as *mut BasicAccounting).cast(),
                mem::size_of::<BasicAccounting>() as DWORD,
                ptr::null_mut(),
            )
        };
        if ok == 0 || accounting.active_process_count != 1 {
            return Err(if ok == 0 {
                IoError::last_os_error()
            } else {
                IoError::other("Job Object did not account for the suspended root process")
            });
        }
        Ok(())
    }

    fn contains(&self, pid: u32) -> bool {
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return false;
        }
        let mut in_job = 0;
        let ok = unsafe { IsProcessInJob(process, self.handle, &mut in_job) };
        unsafe { CloseHandle(process) };
        ok != 0 && in_job != 0
    }

    fn active_process_count(&self) -> std::io::Result<u32> {
        let mut accounting = BasicAccounting::default();
        let ok = unsafe {
            QueryInformationJobObject(
                self.handle,
                JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION,
                (&mut accounting as *mut BasicAccounting).cast(),
                mem::size_of::<BasicAccounting>() as DWORD,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(IoError::last_os_error());
        }
        Ok(accounting.active_process_count)
    }
}

impl crate::JobControl for WinJob {
    fn terminate(&self) {
        unsafe {
            TerminateJobObject(self.handle, 1);
        }
    }

    fn contains_process(&self, pid: u32) -> bool {
        self.contains(pid)
    }

    fn active_process_count(&self) -> std::io::Result<u32> {
        WinJob::active_process_count(self)
    }
}

impl Drop for WinJob {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

pub type HPCON = HANDLE;

pub const PSUEDOCONSOLE_INHERIT_CURSOR: DWORD = 0x1;
pub const PSEUDOCONSOLE_RESIZE_QUIRK: DWORD = 0x2;
pub const PSEUDOCONSOLE_WIN32_INPUT_MODE: DWORD = 0x4;
#[allow(dead_code)]
pub const PSEUDOCONSOLE_PASSTHROUGH_MODE: DWORD = 0x8;

shared_library!(ConPtyFuncs,
    pub fn CreatePseudoConsole(
        size: COORD,
        hInput: HANDLE,
        hOutput: HANDLE,
        flags: DWORD,
        hpc: *mut HPCON
    ) -> HRESULT,
    pub fn ResizePseudoConsole(hpc: HPCON, size: COORD) -> HRESULT,
    pub fn ClosePseudoConsole(hpc: HPCON),
);

fn load_conpty() -> ConPtyFuncs {
    // If the kernel doesn't export these functions then their system is
    // too old and we cannot run.
    let kernel = ConPtyFuncs::open(Path::new("kernel32.dll")).expect(
        "this system does not support conpty.  Windows 10 October 2018 or newer is required",
    );

    // We prefer to use a sideloaded conpty.dll and openconsole.exe host deployed
    // alongside the application.  We check for this after checking for kernel
    // support so that we don't try to proceed and do something crazy.
    if let Ok(sideloaded) = ConPtyFuncs::open(Path::new("conpty.dll")) {
        sideloaded
    } else {
        kernel
    }
}

lazy_static! {
    static ref CONPTY: ConPtyFuncs = load_conpty();
}

pub struct PsuedoCon {
    con: HPCON,
}

unsafe impl Send for PsuedoCon {}
unsafe impl Sync for PsuedoCon {}

impl Drop for PsuedoCon {
    fn drop(&mut self) {
        unsafe { (CONPTY.ClosePseudoConsole)(self.con) };
    }
}

impl PsuedoCon {
    pub fn new(size: COORD, input: FileDescriptor, output: FileDescriptor) -> Result<Self, Error> {
        let mut con: HPCON = INVALID_HANDLE_VALUE;
        let result = unsafe {
            (CONPTY.CreatePseudoConsole)(
                size,
                input.as_raw_handle() as _,
                output.as_raw_handle() as _,
                PSUEDOCONSOLE_INHERIT_CURSOR
                    | PSEUDOCONSOLE_RESIZE_QUIRK
                    | PSEUDOCONSOLE_WIN32_INPUT_MODE,
                &mut con,
            )
        };
        ensure!(
            result == S_OK,
            "failed to create psuedo console: HRESULT {}",
            result
        );
        Ok(Self { con })
    }

    pub fn resize(&self, size: COORD) -> Result<(), Error> {
        let result = unsafe { (CONPTY.ResizePseudoConsole)(self.con, size) };
        ensure!(
            result == S_OK,
            "failed to resize console to {}x{}: HRESULT: {}",
            size.X,
            size.Y,
            result
        );
        Ok(())
    }

    pub fn spawn_command(&self, cmd: CommandBuilder) -> anyhow::Result<WinChild> {
        self.spawn_command_inner(cmd, None)
    }

    pub fn spawn_command_in_job(&self, cmd: CommandBuilder) -> anyhow::Result<(WinChild, WinJob)> {
        let job = WinJob::new()?;
        let child = self.spawn_command_inner(cmd, Some(&job))?;
        Ok((child, job))
    }

    fn spawn_command_inner(
        &self,
        cmd: CommandBuilder,
        job: Option<&WinJob>,
    ) -> anyhow::Result<WinChild> {
        let mut si: STARTUPINFOEXW = unsafe { mem::zeroed() };
        si.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
        // Explicitly set the stdio handles as invalid handles otherwise
        // we can end up with a weird state where the spawned process can
        // inherit the explicitly redirected output handles from its parent.
        // For example, when daemonizing wezterm-mux-server, the stdio handles
        // are redirected to a log file and the spawned process would end up
        // writing its output there instead of to the pty we just created.
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdError = INVALID_HANDLE_VALUE;

        let mut attrs = ProcThreadAttributeList::with_capacity(1)?;
        attrs.set_pty(self.con)?;
        si.lpAttributeList = attrs.as_mut_ptr();

        let mut pi: PROCESS_INFORMATION = unsafe { mem::zeroed() };

        let (mut exe, mut cmdline) = cmd.cmdline()?;
        let cmd_os = OsString::from_wide(&cmdline);

        let cwd = cmd.current_directory();

        let creation_flags = EXTENDED_STARTUPINFO_PRESENT
            | CREATE_UNICODE_ENVIRONMENT
            | if job.is_some() { CREATE_SUSPENDED } else { 0 };
        let res = unsafe {
            CreateProcessW(
                exe.as_mut_slice().as_mut_ptr(),
                cmdline.as_mut_slice().as_mut_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                creation_flags,
                cmd.environment_block().as_mut_slice().as_mut_ptr() as *mut _,
                cwd.as_ref()
                    .map(|c| c.as_slice().as_ptr())
                    .unwrap_or(ptr::null()),
                &mut si.StartupInfo,
                &mut pi,
            )
        };
        if res == 0 {
            let err = IoError::last_os_error();
            let msg = format!(
                "CreateProcessW `{:?}` in cwd `{:?}` failed: {}",
                cmd_os,
                cwd.as_ref().map(|c| OsString::from_wide(c)),
                err
            );
            log::error!("{}", msg);
            bail!("{}", msg);
        }

        let proc = unsafe { OwnedHandle::from_raw_handle(pi.hProcess as _) };
        let main_thread = unsafe { OwnedHandle::from_raw_handle(pi.hThread as _) };

        if let Some(job) = job {
            if let Err(error) = job.assign_and_verify(pi.hProcess) {
                unsafe {
                    TerminateProcess(pi.hProcess, 1);
                }
                return Err(error.into());
            }
            if unsafe { ResumeThread(main_thread.as_raw_handle() as _) } == u32::MAX {
                let error = IoError::last_os_error();
                unsafe {
                    TerminateProcess(pi.hProcess, 1);
                }
                return Err(error.into());
            }
        }

        Ok(WinChild {
            proc: Mutex::new(proc),
        })
    }
}
