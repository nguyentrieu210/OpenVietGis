//! Set process limits in the dedicated, single-threaded decoder before opening input.
use std::io;
const MEMORY: usize = 512 * 1024 * 1024;

#[cfg(unix)]
pub(crate) fn apply(cpu: u64, file_size: usize) -> io::Result<()> {
    // SAFETY: this is the child CLI, before the database or an async runtime is opened.
    unsafe {
        if libc::geteuid() == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        for (resource, soft, hard) in [
            (libc::RLIMIT_AS, MEMORY, MEMORY),
            (libc::RLIMIT_CPU, cpu as usize, (cpu + cpu / 5) as usize),
            (libc::RLIMIT_FSIZE, file_size, file_size),
        ] {
            let limit = libc::rlimit {
                rlim_cur: soft as libc::rlim_t,
                rlim_max: hard as libc::rlim_t,
            };
            if libc::setrlimit(resource, &limit) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn apply(cpu: u64, file_size: usize) -> io::Result<std::os::windows::io::OwnedHandle> {
    let _ = file_size;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    // SAFETY: the owned job outlives decoding. All Win32 pointers reference initialized
    // structures and the only process assigned is the current child.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_PROCESS_TIME;
        info.ProcessMemoryLimit = MEMORY;
        info.BasicLimitInformation.PerProcessUserTimeLimit = cpu as i64 * 10_000_000;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, GetCurrentProcess()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}
