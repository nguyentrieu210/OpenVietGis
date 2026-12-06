//! Separate SQLCipher process. A pinned candidate may enroll its first vault
//! using a single-use grant over the trusted native parent pipe.
//! Tauri must never link this crate into its bundled SQLite process.
#[cfg(target_os = "windows")]
fn run() -> Result<(), ()> {
    use ovg_desktop_managed_bridge::enrollment::{read_grant, EnrollmentProfile};
    use ovg_desktop_managed_host::{enrollment, ipc, platform, session::vault};
    use std::io;
    let args: Vec<_> = std::env::args_os().collect();
    let mode = args.get(1).and_then(|s| s.to_str()).ok_or(())?;
    platform::verify_pipes().map_err(|_| ())?;
    let mut input = io::stdin().lock();
    let profile = EnrollmentProfile::configured();
    // One bounded public answer over the inherited pipe, then exit.
    let info = |bytes: Vec<u8>| -> Result<(), ()> {
        use std::io::Write;
        if bytes.len() > 1024 {
            return Err(());
        }
        let mut output = io::stdout().lock();
        output
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .map_err(|_| ())?;
        output.write_all(&bytes).map_err(|_| ())?;
        output.flush().map_err(|_| ())
    };
    // Public build identity only, no vault/auth/credential access. Parent
    // validates this through a bounded inherited pipe before using the child.
    if mode == "--profile-info" && args.len() == 2 {
        let identity = profile.map_err(|_| ())?.identity();
        return info(serde_json::to_vec(&identity).map_err(|_| ())?);
    }
    // The enrolled device ID only, so a fresh login keeps the server's device allowlist entry.
    if mode == "--device-info" && args.len() == 2 {
        let device = vault::registered_device(&profile.map_err(|_| ())?).map_err(|_| ())?;
        return info(serde_json::to_vec(&device).map_err(|_| ())?);
    }
    let workspace = match mode {
        "--enroll" if args.len() == 2 => {
            let profile = profile.map_err(|_| ())?;
            let grant = read_grant(&mut input, &profile).map_err(|_| ())?;
            enrollment::enroll_registered(grant, &profile).map_err(|_| ())?
        }
        "--recover-login" if args.len() == 2 => {
            let profile = profile.map_err(|_| ())?;
            let grant = read_grant(&mut input, &profile).map_err(|_| ())?;
            enrollment::recover_registered(grant, &profile).map_err(|_| ())?
        }
        "--resume-profile" if args.len() == 2 => {
            let profile = profile.map_err(|_| ())?;
            vault::resume_registered_profile(&profile).map_err(|_| ())?
        }
        "--resume" if args.len() == 3 && !EnrollmentProfile::configuration_present() => {
            // Legacy isolated fixtures only. A pinned enrollment build cannot
            // skip its own deployment profile by selecting an arbitrary slot.
            let value = args[2].to_str().ok_or(())?;
            let slot = uuid::Uuid::parse_str(value).map_err(|_| ())?;
            if slot.is_nil() || slot.to_string() != value {
                return Err(());
            }
            vault::resume_registered(slot).map_err(|_| ())?
        }
        _ => return Err(()),
    };
    let mut handler = workspace.into_handler().map_err(|_| ())?;
    let served = ipc::serve(&mut input, &mut io::stdout().lock(), &mut handler).map_err(|_| ());
    // Only an accepted Unlink leaves anything to do: a bounded in-memory server revoke. The reply has been written,
    // so release the protocol pipes first; otherwise the parent would wait on a process that only lingers for
    // retries while the server is unreachable.
    if handler.revoke_pending() {
        drop(input);
        platform::release_pipes();
        handler.finish_revoke();
    }
    served
}
#[cfg(not(target_os = "windows"))]
fn run() -> Result<(), ()> {
    Err(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // Fixed diagnostic only: never print native paths, URLs, SQL or secrets.
        Err(()) => {
            eprintln!("MANAGED_HOST_LOCKED");
            std::process::ExitCode::from(1)
        }
    }
}
