//! Tauri -> separate Windows managed-host adapter. Does not link SQLCipher.
//! Build pin + OS enrollment are native decisions, never renderer arguments.
//! Default releases fail closed until the full browser/deployment flow qualifies.
use crate::{trusted, Reply};
use ovg_desktop_managed_bridge::{enrolled_slot, Bridge, Command};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{Manager, State, WebviewWindow};

#[derive(Clone, Default)]
pub struct Managed {
    bridge: Arc<Bridge>,
}
impl Managed {
    pub fn close(&self) { self.bridge.close(); }
}
#[derive(Serialize)]
pub struct ManagedStatus {
    pub candidate_enabled: bool,
    pub enrolled: bool,
    pub connected: bool,
    pub qualified_for_release: bool,
    pub reason: &'static str,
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
