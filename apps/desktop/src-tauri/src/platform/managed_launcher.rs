//! Tauri -> separate Windows managed-host adapter. Does not link SQLCipher.
//! Build pin + OS enrollment are native decisions, never renderer arguments.
//! Default releases fail closed until the full browser/deployment flow qualifies.
use crate::{trusted, Reply};
use ovg_desktop_managed_bridge::{
    auth::AuthorizationGate, enrolled_slot, Bridge, Command
};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{Emitter, Manager, State, WebviewWindow, AppHandle};

#[derive(Clone, Default)]
pub struct Managed {
    bridge: Arc<Bridge>,
    authorization: Arc<AuthorizationGate>,
}
impl Managed {
    pub fn close(&self) {
        self.authorization.cancel();
        self.bridge.close();
    }
}
#[derive(Serialize)]
pub struct ManagedStatus {
    pub candidate_enabled: bool,
    pub enrolled: bool,
    pub connected: bool,
    pub qualified_for_release: bool,
    pub reason: &'static str,
    pub authorization_status: &'static str,
    pub native_login_configured: bool,
}
fn pin() -> Option<&'static str> {
    // Fails closed without an explicit release-built EXE hash. The value is
    // compiled into the Tauri binary, never supplied by JS or an environment
    // variable at runtime.
    if cfg!(all(windows, feature = "managed-candidate")) {
        option_env!("OVG_MANAGED_SIDECAR_SHA256").filter(|s| {
            s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
        })
    } else { None }
}
fn enrollment_dir(window: &WebviewWindow) -> Reply<std::path::PathBuf> {
    window.app_handle().path().local_data_dir()
        .map(|p|p.join("OpenVietGIS").join("ManagedCandidate").join("v1"))
        .map_err(|_|"MANAGED_NOT_ENROLLED".to_owned())
}
#[tauri::command]
pub fn desktop_managed_candidate_status(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<ManagedStatus> {
    trusted(&window)?;
    let enabled = pin().is_some();
    let enrolled = enabled && enrollment_dir(&window).ok()
        .is_some_and(|root| enrolled_slot(&root).is_ok());
    Ok(ManagedStatus {
        candidate_enabled: enabled,
        enrolled,
        connected: state.bridge.active(),
        qualified_for_release: false,
        reason: if !enabled { "NATIVE_MANAGED_NOT_QUALIFIED" }
          else if !enrolled { "MANAGED_NOT_ENROLLED" }
          else { "CANDIDATE_ONLY_NOT_RELEASE_QUALIFIED" },
        authorization_status: state.authorization.status(),
        native_login_configured: enabled && option_env!("OVG_MANAGED_SERVER_ORIGIN").is_some(),
    })
}
#[tauri::command]
pub async fn desktop_managed_resume(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<Value> {
    trusted(&window)?;
    let sha = pin().ok_or("NATIVE_MANAGED_NOT_QUALIFIED")?;
    let root = enrollment_dir(&window)?;
    let slot = enrolled_slot(&root).map_err(str::to_owned)?;
    // The application resource location is trusted by the installed package.
    // The exact bytes are additionally checked against the build-time pin.
    let path = window.app_handle().path().resource_dir()
        .map_err(|_|"MANAGED_BINARY_UNAVAILABLE".to_owned())?
        .join("managed").join("OpenVietGIS-ManagedHost.exe");
    let actor = state.bridge.clone();
    tauri::async_runtime::spawn_blocking(move||actor.resume(&path,sha,slot))
        .await.map_err(|_|"MANAGED_SPAWN_FAILED".to_owned())?
        .map_err(str::to_owned)
}
#[tauri::command]
pub async fn desktop_managed_request(
    window: WebviewWindow, state: State<'_, Managed>, command: Command,
) -> Reply<Value> {
    trusted(&window)?;
    if pin().is_none() { return Err("NATIVE_MANAGED_NOT_QUALIFIED".into()); }
    if !command.valid() { return Err("MANAGED_INVALID_REQUEST".into()); }
    let actor = state.bridge.clone();
    tauri::async_runtime::spawn_blocking(move||actor.request(command))
        .await.map_err(|_|"MANAGED_PIPE_FAILED".to_owned())?
        .map_err(str::to_owned)
}

/// Only a candidate compiled with a fixed server origin and binary SHA may
/// open the system browser. No URL, token, callback, issuer or device can be
/// supplied by the JavaScript renderer. This step checks a one-time PKCE
/// callback; actual token exchange and signed enrollment remain separately
/// gated until reviewed by the native sidecar.
#[tauri::command]
pub fn desktop_managed_begin_login(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<&'static str> {
    trusted(&window)?;
    if pin().is_none() { return Err("NATIVE_MANAGED_NOT_QUALIFIED".into()); }
    let origin = option_env!("OVG_MANAGED_SERVER_ORIGIN")
        .ok_or("MANAGED_AUTH_NOT_CONFIGURED")?;
    let target = state.authorization.begin(origin, uuid::Uuid::new_v4())
        .map_err(str::to_owned)?;
    if let Err(error) = open_system_browser(target.as_str()) {
        state.authorization.cancel();
        return Err(error.to_owned());
    }
    Ok("WAITING_FOR_BROWSER")
}
#[tauri::command]
pub fn desktop_managed_cancel_login(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<()> {
    trusted(&window)?;
    state.authorization.cancel();
    Ok(())
}

#[cfg(windows)]
fn open_system_browser(url: &str) -> Result<(), &'static str> {
    use std::{ffi::{c_void, OsStr}, os::windows::ffi::OsStrExt, ptr::null};
    #[link(name = "Shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            owner: *mut c_void, verb: *const u16, file: *const u16,
            parameters: *const u16, directory: *const u16, show: i32,
        ) -> *mut c_void;
    }
    if !url.starts_with("https://") || url.len() > 4096 {
        return Err("MANAGED_AUTH_ORIGIN");
    }
    let wide = |s: &str| OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let verb=wide("open"); let target=wide(url);
    let value=unsafe { ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),target.as_ptr(),null(),null(),1) };
    if value as isize <= 32 { return Err("MANAGED_BROWSER_UNAVAILABLE"); }
    Ok(())
}
#[cfg(not(windows))]
fn open_system_browser(_: &str) -> Result<(), &'static str> {
    Err("MANAGED_BROWSER_UNAVAILABLE")
}
/// OS links may be launched by an attacker via argv/URI. The only accepted
/// link is an exact scheme/path/issuer with the native pending random PKCE
/// state. Never log or serialize the untrusted URI or one-time code.
#[cfg(all(windows,feature="managed-candidate"))]
pub fn receive_os_callback(app: &AppHandle, raw: &str) -> Reply<()> {
    if pin().is_none() { return Err("NATIVE_MANAGED_NOT_QUALIFIED".into()); }
    let managed=app.try_state::<Managed>().ok_or("MANAGED_NOT_READY")?;
    managed.authorization.accept_callback(raw).map_err(str::to_owned)?;
    // Fixed status only. The actual code/verifier remain in native memory.
    let _=app.emit("desktop-managed-auth-updated", "callback_validated");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_release_must_fail_closed_without_explicit_candidate_feature_and_sha() {
        if !cfg!(all(windows, feature = "managed-candidate")) {
            assert!(pin().is_none());
        }
    }
}
