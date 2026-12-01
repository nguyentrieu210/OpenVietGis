//! Separate SQLCipher process. The trusted native parent enrolls a slot and owns
//! the private inherited pipe pair; this executable has no enrollment endpoint.
//! Tauri must never link this crate into its bundled SQLite process.
#[cfg(target_os = "windows")]
fn run() -> Result<(), ()> {
    use ovg_desktop_managed_host::{ipc, platform, session::vault};
    use std::io;
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 3 || args[1] != "--resume" {
        return Err(());
    }
    let value = args[2].to_str().ok_or(())?;
    let slot = uuid::Uuid::parse_str(value).map_err(|_| ())?;
    if slot.is_nil() || slot.to_string() != value {
        return Err(());
    }
    platform::verify_pipes().map_err(|_| ())?;
    let workspace = vault::resume_registered(slot).map_err(|_| ())?;
    let mut handler = workspace.into_handler().map_err(|_| ())?;
    ipc::serve(
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        &mut handler,
    )
    .map_err(|_| ())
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
