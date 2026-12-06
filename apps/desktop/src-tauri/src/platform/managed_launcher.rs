//! Tauri -> separate Windows managed-host adapter. Does not link SQLCipher.
//! Build pin + OS enrollment are native decisions, never renderer arguments.
//! Default releases fail closed until the full browser/deployment flow qualifies.
use crate::{trusted, Reply};
use ovg_desktop_managed_bridge::{
    auth::AuthorizationGate, enrollment::EnrollmentProfile, Bridge, Command
};
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc,Mutex,atomic::{AtomicUsize,Ordering}};
use tauri::{Emitter, Manager, State, WebviewWindow, AppHandle};

#[derive(Clone, Default)]
pub struct Managed {
    bridge: Arc<Bridge>,
    authorization: Arc<AuthorizationGate>,
    callbacks_seen: Arc<AtomicUsize>,
    login_recovery: Arc<Mutex<Option<bool>>>,
}
impl Managed {
    pub fn close(&self) {
        self.authorization.cancel();
        if let Ok(mut mode)=self.login_recovery.lock(){mode.take();}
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
    pub enrollment_available: bool,
    pub recovery_available: bool,
    pub project_id: Option<String>,
    pub request_edit: bool,
    pub os_callback_count: usize,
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
    let profile=managed_profile()?;
    window.app_handle().path().local_data_dir()
        .map(|p|p.join(profile.relative_root()))
        .map_err(|_|"MANAGED_NOT_ENROLLED".to_owned())
}
fn managed_profile()->Reply<EnrollmentProfile>{
    if pin().is_none(){return Err("NATIVE_MANAGED_NOT_QUALIFIED".into())}
    EnrollmentProfile::configured().map_err(str::to_owned)
}
fn sidecar_path(window:&WebviewWindow)->Reply<std::path::PathBuf>{
    window.app_handle().path().resource_dir()
        .map_err(|_|"MANAGED_BINARY_UNAVAILABLE".to_owned())
        .map(|p|p.join("managed").join("OpenVietGIS-ManagedHost.exe"))
}
fn first_enrollment_available(window:&WebviewWindow)->bool{
    let Ok(root)=enrollment_dir(window) else{return false};
    match std::fs::symlink_metadata(&root){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>true,
        Ok(meta) if meta.is_dir()&&!meta.file_type().is_symlink()=>{
            // Any prior or incomplete workspace blocks new enrollment.
            std::fs::read_dir(&root).is_ok_and(|mut entries|entries.next().is_none())
        }
        _=>false,
    }
}
fn recovery_available(window:&WebviewWindow,profile:&EnrollmentProfile)->bool{
    let Ok(root)=enrollment_dir(window) else{return false};
    let slot=root.join(profile.slot().to_string());
    // Advisory availability only; the child validates complete native paths,
    // exclusive OS slot ownership, old escrow, new identity and signatures.
    ["authority.bin","workspace.db"].iter().all(|name|std::fs::symlink_metadata(slot.join(name)).is_ok_and(|m|m.is_file()&&!m.file_type().is_symlink()))
}
#[tauri::command]
pub fn desktop_managed_candidate_status(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<ManagedStatus> {
    trusted(&window)?;
    let enabled = pin().is_some();
    let profile=managed_profile().ok();
    let enrolled=profile.as_ref().is_some_and(|p|enrollment_dir(&window).ok()
        .is_some_and(|root|root.join(p.slot().to_string()).join("authority.bin").is_file()));
    Ok(ManagedStatus {
        candidate_enabled: enabled,
        enrolled,
        connected: state.bridge.active(),
        qualified_for_release: false,
        reason: if !enabled { "NATIVE_MANAGED_NOT_QUALIFIED" }
          else if !enrolled { "MANAGED_NOT_ENROLLED" }
          else { "CANDIDATE_ONLY_NOT_RELEASE_QUALIFIED" },
        authorization_status: state.authorization.status(),
        native_login_configured: profile.is_some(),
        enrollment_available: profile.is_some() && first_enrollment_available(&window),
        recovery_available: profile.as_ref().is_some_and(|p|recovery_available(&window,p))&&!state.bridge.active(),
        project_id: profile.as_ref().map(|p|p.project.to_string()),
        request_edit: profile.as_ref().is_some_and(|p|p.request_edit),
        os_callback_count: state.callbacks_seen.load(Ordering::Relaxed),
    })
}
#[tauri::command]
pub async fn desktop_managed_resume(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<Value> {
    trusted(&window)?;
    let sha = pin().ok_or("NATIVE_MANAGED_NOT_QUALIFIED")?;
    let profile=managed_profile()?;
    // The child rechecks its own independently compiled deployment profile
    // and selects the fixed enrollment slot; no arbitrary legacy slot.
    let path=sidecar_path(&window)?;
    let actor=state.bridge.clone();
    tauri::async_runtime::spawn_blocking(move||actor.resume_profile(&path,sha,&profile))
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
/// callback; the explicit completion command consumes the grant through
/// the isolated native sidecar and verifies the signed deployment package.
#[tauri::command]
pub fn desktop_managed_begin_login(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<&'static str> {
    trusted(&window)?;
    let profile=managed_profile()?;
    if state.bridge.active(){return Err("MANAGED_ALREADY_OPEN".into())}
    let recovery=recovery_available(&window,&profile);
    if !recovery&&!first_enrollment_available(&window){return Err("MANAGED_EXISTING_WORKSPACE".into())}
    let mut mode=state.login_recovery.lock().map_err(|_|"MANAGED_AUTH_LOCKED")?;
    mode.take();state.authorization.cancel();
    let sha=pin().ok_or("NATIVE_MANAGED_NOT_QUALIFIED")?;
    // A fresh login of an enrolled workspace keeps its sealed device ID: the server allowlist is per device.
    let device=if recovery{Bridge::enrolled_device(&sidecar_path(&window)?,sha,&profile).map_err(str::to_owned)?}
        else{Bridge::verify_profile(&sidecar_path(&window)?,sha,&profile).map_err(str::to_owned)?;uuid::Uuid::new_v4()};
    let target = state.authorization.begin(&profile.origin, device)
        .map_err(str::to_owned)?;
    if let Err(error) = launch_authorization_browser(&profile,target.as_str()) {
        state.authorization.cancel();
        return Err(error.to_owned());
    }
    *mode=Some(recovery);
    Ok("WAITING_FOR_BROWSER")
}
/// A deliberate user action after browser consent. No project, key, origin,
/// verifier, token or slot is accepted from the renderer.
#[tauri::command]
pub async fn desktop_managed_complete_enrollment(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<Value> {
    trusted(&window)?;
    let profile=managed_profile()?;
    if state.bridge.active(){return Err("MANAGED_ALREADY_OPEN".into())}
    let sha=pin().ok_or("NATIVE_MANAGED_NOT_QUALIFIED")?;
    let path=sidecar_path(&window)?;
    ovg_desktop_managed_bridge::trusted_binary(&path,sha).map_err(str::to_owned)?;
    let (recovery,grant)={
        let mut mode=state.login_recovery.lock().map_err(|_|"MANAGED_AUTH_LOCKED")?;
        let recovery=mode.take().ok_or("MANAGED_AUTH_NO_PENDING")?;
        if (recovery&&!recovery_available(&window,&profile))||(!recovery&&!first_enrollment_available(&window)){state.authorization.cancel();return Err("MANAGED_EXISTING_WORKSPACE".into())}
        (recovery,state.authorization.take_native_grant().map_err(str::to_owned)?)
    };
    let actor=state.bridge.clone();
    let result=tauri::async_runtime::spawn_blocking(move||if recovery{actor.recover_login(&path,sha,&profile,grant)}else{actor.enroll(&path,sha,&profile,grant)})
        .await.map_err(|_|"MANAGED_ENROLLMENT_FAILED".to_owned())?
        .map_err(str::to_owned);
    let _=window.emit("desktop-managed-auth-updated","enrollment_finished");
    result
}
#[tauri::command]
pub fn desktop_managed_cancel_login(
    window: WebviewWindow, state: State<'_, Managed>,
) -> Reply<()> {
    trusted(&window)?;
    let mut mode=state.login_recovery.lock().map_err(|_|"MANAGED_AUTH_LOCKED")?;
    state.authorization.cancel();mode.take();
    Ok(())
}

fn launch_authorization_browser(profile:&EnrollmentProfile,url:&str)->Result<(),&'static str>{
    if profile.qa_loopback().is_none(){return open_system_browser(url)}
    #[cfg(all(windows,debug_assertions))]
    {
        use std::{fs,path::Path,process::{Command as ProcessCommand,Stdio},os::windows::fs::MetadataExt};
        let qa=profile.qa_loopback().ok_or("MANAGED_QA_LOOPBACK")?;
        let ns=profile.qa_namespace().ok_or("MANAGED_QA_LOOPBACK")?;
        // Only the exact locally approved browser binary and a NEW private
        // QA browser profile; no normal user cookies, CA or DNS changes.
        let browser=Path::new(&qa.browser_exe);
        ovg_desktop_managed_bridge::trusted_binary(browser,&qa.browser_sha256)?;
        let host=profile.origin.strip_prefix("https://").ok_or("MANAGED_QA_LOOPBACK")?;
        if !host.ends_with(".invalid")||!url.starts_with(&format!("{}/desktop/authorize?",profile.origin)){return Err("MANAGED_QA_LOOPBACK")}
        let root=std::env::temp_dir().join(format!("OpenVietGIS-QA-Browser-{ns}"));
        if !root.exists(){fs::create_dir(&root).map_err(|_|"MANAGED_QA_BROWSER_STORAGE")?;}
        let meta=fs::symlink_metadata(&root).map_err(|_|"MANAGED_QA_BROWSER_STORAGE")?;
        if !meta.is_dir()||meta.file_attributes()&0x400!=0{return Err("MANAGED_QA_BROWSER_STORAGE")}
        let profile_dir=root.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir(&profile_dir).map_err(|_|"MANAGED_QA_BROWSER_STORAGE")?;
        ProcessCommand::new(browser)
            .arg(format!("--user-data-dir={}",profile_dir.display()))
            .args(["--remote-debugging-port=0","--remote-debugging-address=127.0.0.1",
                "--no-first-run","--no-default-browser-check","--disable-sync","--disable-background-networking",
                "--no-proxy-server","--disable-component-update"])
            .arg(format!("--host-resolver-rules=MAP {host}:443 127.0.0.1:{}, MAP * ~NOTFOUND, EXCLUDE localhost",qa.port))
            .arg(format!("--ignore-certificate-errors-spki-list={}",qa.leaf_spki_sha256))
            .arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
            .map_err(|_|"MANAGED_QA_BROWSER_UNAVAILABLE")?;
        return Ok(())
    }
    #[cfg(not(all(windows,debug_assertions)))]
    Err("MANAGED_QA_LOOPBACK")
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
    // Count delivery without exposing the URI, even if the grant is rejected.
    managed.callbacks_seen.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|Some(n.saturating_add(1))).ok();
    let result=managed.authorization.accept_callback(raw).map_err(str::to_owned);
    // Fixed status only. No untrusted callback payload crosses IPC.
    let _=app.emit("desktop-managed-auth-updated", if result.is_ok(){"callback_validated"}else{"callback_rejected"});
    result
}

/// Native command-line package preflight runs before the Tauri event loop.
    /// Verify both actual binaries against the parent's compiled profile/hash.
    /// Output is public package metadata only.
pub fn package_preflight()->Reply<Value>{
    let profile=managed_profile()?;
    let sha=pin().ok_or("NATIVE_MANAGED_NOT_QUALIFIED")?;
    let parent=std::env::current_exe().map_err(|_|"MANAGED_BINARY_UNAVAILABLE")?;
    let root=parent.parent().ok_or("MANAGED_BINARY_UNAVAILABLE")?;
    let path=root.join("managed").join("OpenVietGIS-ManagedHost.exe");
    let child=Bridge::verify_profile(&path,sha,&profile).map_err(str::to_owned)?;
    Ok(serde_json::json!({"kind":"managed-package-preflight","parent":profile.identity(),"child":child,"sidecar_sha256":sha,"release_qualified":false}))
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
