use super::MAX_MEMORY;
use crate::Result;
use ovg_module_sdk::wasm_guest::{AdmittedGuest, GUEST_TIMEOUT_MS, MAX_GUEST_BYTES};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

const REQUEST_MAGIC: &[u8; 8] = b"OVGWASM1";
const MAX_GUEST_IO: usize = 64 * 1024;
const MAX_WORKER_MEMORY: usize = 512 * 1024 * 1024;
const GUEST_FUEL: u64 = 10_000_000;
const MAX_WORKERS: usize = 2;
static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

// The worker reports only these codes, never guest text or process diagnostics.
const WORKER_ERRORS: &[&str] = &[
    "SANDBOX_WORKER_PROTOCOL",
    "SANDBOX_WORKER_LIMIT",
    "SANDBOX_ENGINE",
    "SANDBOX_MODULE",
    "SANDBOX_IMPORT_DENIED",
    "SANDBOX_FUEL",
    "SANDBOX_INSTANTIATION",
    "SANDBOX_ABI",
    "SANDBOX_INPUT",
    "SANDBOX_TRAP",
    "SANDBOX_OUTPUT",
    "SANDBOX_TIMEOUT",
];

struct WorkerSlot;

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        ACTIVE_WORKERS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Runs an SDK-admitted guest in the host's bundled worker. The trusted host
/// resolves the absolute worker path from its installation and supplies only
/// data within `guest.scope()`. Invoke off the UI or async reactor thread
/// and treat the returned bytes as untrusted guest output.
pub fn run_signed_guest(worker: &Path, guest: AdmittedGuest, input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > MAX_GUEST_IO {
        return Err("SANDBOX_INPUT");
    }
    if !worker.is_absolute() || !worker.is_file() {
        return Err("SANDBOX_WORKER_UNAVAILABLE");
    }
    if ACTIVE_WORKERS.fetch_add(1, Ordering::Relaxed) >= MAX_WORKERS {
        ACTIVE_WORKERS.fetch_sub(1, Ordering::Relaxed);
        return Err("SANDBOX_WORKER_BUSY");
    }
    let _slot = WorkerSlot;
    let deadline = Instant::now() + Duration::from_millis(GUEST_TIMEOUT_MS.into());
    let mut command = Command::new(worker);
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|_| "SANDBOX_WORKER_START")?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        terminate(&mut child);
        return Err("SANDBOX_WORKER_IO");
    };

    thread::scope(|scope| {
        let io = thread::Builder::new().spawn_scoped(scope, || {
            let sent = write_request(&mut stdin, guest.wasm(), input);
            drop(stdin);
            let mut response = Vec::new();
            stdout
                .take((MAX_GUEST_IO + 1) as u64)
                .read_to_end(&mut response)?;
            sent.map(|()| response)
        });
        let Ok(io) = io else {
            terminate(&mut child);
            return Err("SANDBOX_WORKER_IO");
        };
        let status = wait_until(&mut child, deadline);
        let response = io.join().map_err(|_| "SANDBOX_WORKER_IO")?;
        let status = status?;
        if !status.success() {
            return Err(status
                .code()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|n| WORKER_ERRORS.get(n).copied())
                .unwrap_or("SANDBOX_WORKER_EXIT"));
        }
        let response = response.map_err(|_| "SANDBOX_WORKER_IO")?;
        if response.len() > MAX_GUEST_IO {
            return Err("SANDBOX_OUTPUT");
        }
        Ok(response)
    })
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            terminate(child);
            return Err("SANDBOX_TIMEOUT");
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => thread::sleep(remaining.min(Duration::from_millis(5))),
            Err(_) => {
                terminate(child);
                return Err("SANDBOX_WORKER_EXIT");
            }
        }
    }
}

fn write_request(mut out: impl Write, wasm: &[u8], input: &[u8]) -> io::Result<()> {
    out.write_all(REQUEST_MAGIC)?;
    out.write_all(&(wasm.len() as u32).to_le_bytes())?;
    out.write_all(&(input.len() as u32).to_le_bytes())?;
    out.write_all(wasm)?;
    out.write_all(input)
}

fn read_request(mut input: impl Read) -> Result<(Vec<u8>, Vec<u8>)> {
    const BAD_FRAME: &str = "SANDBOX_WORKER_PROTOCOL";
    let mut magic = [0; REQUEST_MAGIC.len()];
    let mut wasm_len = [0; 4];
    let mut input_len = [0; 4];
    input.read_exact(&mut magic).map_err(|_| BAD_FRAME)?;
    input.read_exact(&mut wasm_len).map_err(|_| BAD_FRAME)?;
    input.read_exact(&mut input_len).map_err(|_| BAD_FRAME)?;
    let wasm_len = u32::from_le_bytes(wasm_len) as usize;
    let input_len = u32::from_le_bytes(input_len) as usize;
    if &magic != REQUEST_MAGIC
        || !(8..=MAX_GUEST_BYTES).contains(&wasm_len)
        || input_len > MAX_GUEST_IO
    {
        return Err(BAD_FRAME);
    }
    let mut wasm = vec![0; wasm_len];
    let mut data = vec![0; input_len];
    input.read_exact(&mut wasm).map_err(|_| BAD_FRAME)?;
    input.read_exact(&mut data).map_err(|_| BAD_FRAME)?;
    if input.read(&mut [0]).map_err(|_| BAD_FRAME)? != 0 {
        return Err(BAD_FRAME);
    }
    Ok((wasm, data))
}

/// Entry point of the private one-request worker executable.
#[doc(hidden)]
pub fn signed_worker_stdio() -> ExitCode {
    match serve_once() {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(worker_error_code(code)),
    }
}

fn worker_error_code(code: &str) -> u8 {
    WORKER_ERRORS
        .iter()
        .position(|e| *e == code)
        .map_or(125, |i| (i + 1) as u8)
}

fn serve_once() -> Result<()> {
    apply_worker_limits()?;
    let (finished, watchdog) = mpsc::channel::<()>();
    // Retain a deadline even if the supervising host exits unexpectedly.
    let guard = thread::Builder::new()
        .spawn(move || {
            let limit = Duration::from_millis(GUEST_TIMEOUT_MS.into());
            if watchdog.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                std::process::exit(i32::from(worker_error_code("SANDBOX_TIMEOUT")));
            }
        })
        .map_err(|_| "SANDBOX_WORKER_LIMIT")?;
    let result = read_request(io::stdin().lock())
        .and_then(|(wasm, input)| execute(&wasm, &input))
        .and_then(|response| {
            io::stdout()
                .lock()
                .write_all(&response)
                .map_err(|_| "SANDBOX_OUTPUT")
        });
    drop(finished);
    guard.join().map_err(|_| "SANDBOX_WORKER_LIMIT")?;
    result
}

fn execute(wasm: &[u8], input: &[u8]) -> Result<Vec<u8>> {
    let mut config = Config::new();
    // Use a small reservation so the guest and compiler fit the worker's OS cap.
    config
        .consume_fuel(true)
        .memory_reservation(MAX_MEMORY as u64)
        .memory_reservation_for_growth(0)
        .memory_guard_size(64 * 1024);
    let engine = Engine::new(&config).map_err(|_| "SANDBOX_ENGINE")?;
    let module = Module::from_binary(&engine, wasm).map_err(|_| "SANDBOX_MODULE")?;
    if module.imports().next().is_some() {
        return Err("SANDBOX_IMPORT_DENIED");
    }
    let mut store = Store::new(
        &engine,
        StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .instances(1)
            .memories(1)
            .tables(1)
            .table_elements(1024)
            .trap_on_grow_failure(true)
            .build(),
    );
    store.limiter(|limits: &mut StoreLimits| limits);
    store.set_fuel(GUEST_FUEL).map_err(|_| "SANDBOX_FUEL")?;
    let instance = Instance::new(&mut store, &module, &[]).map_err(|_| "SANDBOX_INSTANTIATION")?;
    let memory = instance
        .get_memory(&mut store, "input")
        .ok_or("SANDBOX_ABI")?;
    memory
        .write(&mut store, 0, input)
        .map_err(|_| "SANDBOX_INPUT")?;
    let length = instance
        .get_typed_func::<i32, i32>(&mut store, "run")
        .map_err(|_| "SANDBOX_ABI")?
        .call(&mut store, input.len() as i32)
        .map_err(|_| "SANDBOX_TRAP")?;
    let length = usize::try_from(length)
        .ok()
        .filter(|&length| length <= MAX_GUEST_IO)
        .ok_or("SANDBOX_OUTPUT")?;
    let output = memory.data(&store).get(..length).ok_or("SANDBOX_OUTPUT")?;
    Ok(output.to_vec())
}

#[cfg(target_os = "linux")]
fn apply_worker_limits() -> Result<()> {
    let cap = MAX_WORKER_MEMORY as libc::rlim_t;
    let limits = libc::rlimit {
        rlim_cur: cap,
        rlim_max: cap,
    };
    // SAFETY: limits points to an initialized rlimit for this process.
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &limits) } != 0 {
        return Err("SANDBOX_WORKER_LIMIT");
    }
    Ok(())
}

#[cfg(windows)]
fn apply_worker_limits() -> Result<()> {
    use std::{mem::size_of, ptr};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.ProcessMemoryLimit = MAX_WORKER_MEMORY;
    // SAFETY: all Job Object handles and pointers are owned by this child.
    let applied = unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err("SANDBOX_WORKER_LIMIT");
        }
        let applied = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        CloseHandle(job);
        applied
    };
    applied.then_some(()).ok_or("SANDBOX_WORKER_LIMIT")
}

#[cfg(not(any(windows, target_os = "linux")))]
fn apply_worker_limits() -> Result<()> {
    Err("SANDBOX_WORKER_LIMIT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_rejects_oversized_and_trailing_input() {
        let mut frame = Vec::new();
        assert!(write_request(&mut frame, &[0; 8], b"").is_ok());
        assert!(read_request(frame.as_slice()).is_ok());
        frame.push(1);
        assert_eq!(
            read_request(frame.as_slice()),
            Err("SANDBOX_WORKER_PROTOCOL")
        );
        frame[8..12].copy_from_slice(&((MAX_GUEST_BYTES + 1) as u32).to_le_bytes());
        assert_eq!(
            read_request(frame.as_slice()),
            Err("SANDBOX_WORKER_PROTOCOL")
        );
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn deadline_terminates_and_reaps_busy_process() {
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new("powershell.exe");
            command
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Sleep -Seconds 30",
                ])
                .creation_flags(0x0800_0000);
            command
        };
        #[cfg(target_os = "linux")]
        let mut command = {
            let mut command = Command::new("/bin/sleep");
            command.arg("30");
            command
        };
        let mut child = command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_millis(50);
        assert_eq!(wait_until(&mut child, deadline), Err("SANDBOX_TIMEOUT"));
        assert!(child.try_wait().unwrap().is_some());
    }
}
