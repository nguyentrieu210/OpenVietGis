//! Tauri-side managed-host process bridge. Deliberately has NO SQLite, SQLCipher,
//! token, server trust, filesystem path, or auth bootstrap IPC exposed to JS.
//! The native app selects an installed binary by a build-pinned SHA256 and an
//! enrolled Windows slot. The *child* independently verifies OS authority.
pub mod auth;
pub mod enrollment;
pub mod workbench;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_RESPONSE: usize = 5 * 1024 * 1024;
const MAX_ID: u64 = (1 << 53) - 1;
const MAX_EXE: u64 = 32 * 1024 * 1024;
// The host can use five 30 s revoke attempts and 15 s of retry delays.
const UNLINK_CHILD_LIMIT: Duration = Duration::from_secs(180);
pub type Result<T> = std::result::Result<T, &'static str>;
const UNAVAILABLE: &str = "MANAGED_NOT_ENROLLED";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub operation: Uuid,
    pub layer: Uuid,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub edits: Vec<Edit>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op_type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Create {
        feature_id: String,
        geometry: Geometry,
        properties: Map<String, Value>,
    },
    Update {
        feature_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        geometry: Option<Geometry>,
        #[serde(skip_serializing_if = "Option::is_none")]
        properties: Option<Map<String, Value>>,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Geometry {
    Point {
        coordinates: Vec<f64>,
    },
    MultiPoint {
        coordinates: Vec<Vec<f64>>,
    },
    LineString {
        coordinates: Vec<Vec<f64>>,
    },
    MultiLineString {
        coordinates: Vec<Vec<Vec<f64>>>,
    },
    Polygon {
        coordinates: Vec<Vec<Vec<f64>>>,
    },
    MultiPolygon {
        coordinates: Vec<Vec<Vec<Vec<f64>>>>,
    },
}
fn valid_feature_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn revision(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn position(p: &[f64]) -> bool {
    p.len() == 2
        && p.iter().all(|v| v.is_finite())
        && (-180.0..=180.0).contains(&p[0])
        && (-90.0..=90.0).contains(&p[1])
}
fn line(v: &[Vec<f64>]) -> bool {
    v.len() >= 2 && v.iter().all(|p| position(p))
}
fn polygon(v: &[Vec<Vec<f64>>]) -> bool {
    !v.is_empty()
        && v.iter()
            .all(|r| r.len() >= 4 && line(r) && r.first() == r.last())
}
impl Geometry {
    fn valid(&self) -> bool {
        match self {
            Self::Point { coordinates } => position(coordinates),
            Self::MultiPoint { coordinates } => {
                !coordinates.is_empty() && coordinates.iter().all(|p| position(p))
            }
            Self::LineString { coordinates } => line(coordinates),
            Self::MultiLineString { coordinates } => {
                !coordinates.is_empty() && coordinates.iter().all(|r| line(r))
            }
            Self::Polygon { coordinates } => polygon(coordinates),
            Self::MultiPolygon { coordinates } => {
                !coordinates.is_empty() && coordinates.iter().all(|p| polygon(p))
            }
        }
    }
}
impl Intent {
    fn valid(&self) -> bool {
        !self.operation.is_nil()
            && !self.layer.is_nil()
            && revision(&self.base_content_revision)
            && revision(&self.base_schema_revision)
            && (1..=16).contains(&self.edits.len())
            && self.edits.iter().all(|edit| match edit {
                Edit::Create {
                    feature_id,
                    geometry,
                    ..
                } => valid_feature_id(feature_id) && geometry.valid(),
                Edit::Update {
                    feature_id,
                    geometry,
                    properties,
                } => {
                    valid_feature_id(feature_id)
                        && (geometry.is_some() || properties.is_some())
                        && geometry.as_ref().is_none_or(Geometry::valid)
                }
            })
            && {
                let mut ids = std::collections::HashSet::new();
                self.edits.iter().all(|edit| {
                    ids.insert(match edit {
                        Edit::Create { feature_id, .. } | Edit::Update { feature_id, .. } => {
                            feature_id.as_str()
                        }
                    })
                })
            }
    }
}
/// Full historical IDs are accepted only by the read-only recovery commands.
pub fn historical_operation(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("desktop-") else {
        return false;
    };
    if rest.len() != 73 || rest.as_bytes()[36] != b'-' {
        return false;
    }
    let canonical =
        |s: &str| Uuid::parse_str(s).is_ok_and(|id| !id.is_nil() && id.to_string() == s);
    rest.get(..36).is_some_and(canonical) && rest.get(37..).is_some_and(canonical)
}

/// The only commands a renderer can request. It cannot provide a token, key,
/// origin, clock, SQL, OS slot, path, or device identity. The native host also
/// validates every request and binds all IDs to the signed current session.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Status {},
    WorkbenchGet {},
    WorkbenchSave {
        expected: u64,
        state: workbench::WorkspaceState,
    },
    WorkbenchSubmit {
        expected: u64,
    },
    /// Request a fresh signed lease for the same native identity. The
    /// renderer provides only the last durably acknowledged UI revision.
    Renew {
        expected: u64,
    },
    LayerPins {
        layer: Uuid,
    },
    Feature {
        layer: Uuid,
        feature: String,
    },
    Features {
        layer: Uuid,
        after: Option<String>,
        limit: usize,
    },
    Outbox {
        after: Option<Uuid>,
        limit: usize,
    },
    RecoveryList {
        after: Option<String>,
        limit: usize,
    },
    RecoveryInspect {
        operation: String,
    },
    RecoveryReconcile {
        operation: String,
    },
    RecoveryPrepare {
        operation: String,
    },
    RecoveryReview {
        operation: String,
    },
    RecoveryReplace {
        operation: String,
        replacement: Intent,
    },
    RecoveryDraftGet {},
    RecoveryDraftBegin {
        operation: String,
        expected: u64,
    },
    RecoveryDraftSave {
        expected: u64,
        raw: String,
    },
    RecoveryDraftRecheck {
        expected: u64,
    },
    RecoveryDraftDiscard {
        expected: u64,
    },
    RecoveryDraftSubmit {
        expected: u64,
    },

    State {
        operation: Uuid,
    },
    Inspect {
        operation: Uuid,
    },
    Queue {
        intent: Intent,
    },
    ReplaceConflict {
        operation: Uuid,
        replacement: Intent,
    },
    Discard {
        operation: Uuid,
    },
    Pull {},
    /// Local status only; does not establish network connectivity.
    SyncStatus {},
    /// One bounded foreground sync cycle. New upload requires explicit opt-in.
    SyncStep {
        allow_upload: bool,
    },
    ConnectionStatus {},
    SetOffline {
        offline: bool,
    },
    ConfigureSync {
        enabled: bool,
        allow_upload: bool,
    },
    SyncTick {},
    Send {
        operation: Uuid,
    },
    Recover {
        operation: Uuid,
    },
    /// Explicit retry of an uncertain intent with its exact stored bytes and operation ID.
    Resend {
        operation: Uuid,
    },
    Close {},
    Lock {},
    /// Explicit user unlink; the native host refuses while any unresolved work remains.
    Unlink {},
}
impl Command {
    pub fn valid(&self) -> bool {
        match self {
            Self::Status {}
            | Self::WorkbenchGet {}
            | Self::Pull {}
            | Self::SyncStatus {}
            | Self::SyncStep { .. }
            | Self::ConnectionStatus {}
            | Self::SetOffline { .. }
            | Self::SyncTick {}
            | Self::Close {}
            | Self::Lock {}
            | Self::Unlink {} => true,
            Self::ConfigureSync {
                enabled,
                allow_upload,
            } => *enabled || !*allow_upload,
            Self::WorkbenchSave { expected, state } => {
                *expected < workbench::MAX_REVISION && state.valid()
            }
            Self::WorkbenchSubmit { expected } => (1..workbench::MAX_REVISION).contains(expected),
            Self::Renew { expected } => *expected < workbench::MAX_REVISION,
            Self::LayerPins { layer } => !layer.is_nil(),
            Self::Feature { layer, feature } => !layer.is_nil() && valid_feature_id(feature),
            Self::Features {
                layer,
                after,
                limit,
            } => {
                !layer.is_nil()
                    && (1..=50).contains(limit)
                    && after.as_deref().is_none_or(valid_feature_id)
            }
            Self::RecoveryList { after, limit } => {
                (1..=100).contains(limit) && after.as_deref().is_none_or(historical_operation)
            }
            Self::RecoveryDraftGet {} => true,
            Self::RecoveryDraftBegin {
                operation,
                expected,
            } => historical_operation(operation) && *expected < workbench::MAX_REVISION,
            Self::RecoveryDraftSave { expected, raw } => {
                (1..workbench::MAX_REVISION).contains(expected) && raw.len() <= 32 * 1024
            }
            Self::RecoveryDraftRecheck { expected }
            | Self::RecoveryDraftDiscard { expected }
            | Self::RecoveryDraftSubmit { expected } => {
                (1..workbench::MAX_REVISION).contains(expected)
            }
            Self::RecoveryReplace {
                operation,
                replacement,
            } => historical_operation(operation) && replacement.valid(),
            Self::RecoveryInspect { operation }
            | Self::RecoveryReconcile { operation }
            | Self::RecoveryPrepare { operation }
            | Self::RecoveryReview { operation } => historical_operation(operation),
            Self::Outbox { after, limit } => {
                (1..=100).contains(limit) && after.as_ref().is_none_or(|v| !v.is_nil())
            }
            Self::State { operation }
            | Self::Inspect { operation }
            | Self::Discard { operation }
            | Self::Send { operation }
            | Self::Recover { operation }
            | Self::Resend { operation } => !operation.is_nil(),
            Self::Queue { intent } => intent.valid(),
            Self::ReplaceConflict {
                operation,
                replacement,
            } => !operation.is_nil() && *operation != replacement.operation && replacement.valid(),
        }
    }
    fn closes(&self) -> bool {
        matches!(self, Self::Close {} | Self::Lock {})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    version: u16,
    id: u64,
    outcome: Outcome,
}
#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Outcome {
    Ok { data: Value },
    Error { code: String },
}
pub fn trusted_binary(exe: &Path, sha256: &str) -> Result<()> {
    if !exe.is_absolute() || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("MANAGED_BINARY_UNTRUSTED");
    }
    let meta = fs::symlink_metadata(exe).map_err(|_| "MANAGED_BINARY_UNAVAILABLE")?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() == 0 || meta.len() > MAX_EXE {
        return Err("MANAGED_BINARY_UNTRUSTED");
    }
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
        return Err("MANAGED_BINARY_UNTRUSTED");
    }
    let mut f = fs::File::open(exe).map_err(|_| "MANAGED_BINARY_UNAVAILABLE")?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 16 * 1024];
    let mut size = 0u64;
    loop {
        let n = f
            .read(&mut buffer)
            .map_err(|_| "MANAGED_BINARY_UNTRUSTED")?;
        if n == 0 {
            break;
        }
        size = size
            .checked_add(n as u64)
            .ok_or("MANAGED_BINARY_UNTRUSTED")?;
        if size > MAX_EXE {
            return Err("MANAGED_BINARY_UNTRUSTED");
        }
        hash.update(&buffer[..n]);
    }
    if size != meta.len() || format!("{:x}", hash.finalize()) != sha256.to_ascii_lowercase() {
        return Err("MANAGED_BINARY_UNTRUSTED");
    }
    Ok(())
}
pub fn enrolled_slot(root: &Path) -> Result<Uuid> {
    if !root.is_absolute() {
        return Err(UNAVAILABLE);
    }
    let base = fs::symlink_metadata(root).map_err(|_| UNAVAILABLE)?;
    if !base.is_dir() || base.file_type().is_symlink() {
        return Err(UNAVAILABLE);
    }
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&base) & 0x400 != 0 {
        return Err(UNAVAILABLE);
    }
    let mut matches = Vec::new();
    let entries = fs::read_dir(root).map_err(|_| UNAVAILABLE)?;
    for (index, item) in entries.enumerate() {
        if index >= 128 {
            return Err(UNAVAILABLE);
        }
        let item = item.map_err(|_| UNAVAILABLE)?;
        let file_name = item.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Ok(slot) = Uuid::parse_str(name) else {
            continue;
        };
        if slot.is_nil() || slot.to_string() != name {
            continue;
        }
        let meta = fs::symlink_metadata(item.path()).map_err(|_| UNAVAILABLE)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(UNAVAILABLE);
        }
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err(UNAVAILABLE);
        }
        let authority = item.path().join("authority.bin");
        let Ok(marker) = fs::symlink_metadata(&authority) else {
            continue;
        };
        if !marker.is_file() || marker.file_type().is_symlink() {
            return Err(UNAVAILABLE);
        }
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&marker) & 0x400 != 0 {
            return Err(UNAVAILABLE);
        }
        matches.push(slot);
    }
    match matches.as_slice() {
        [only] => Ok(*only),
        _ => Err(UNAVAILABLE),
    }
}
/// Translate only a trusted OS-delivered candidate deep link back to the
/// exact HTTPS callback that the separate native PKCE owner expects. This
/// function DOES NOT grant authority: Pending::consume must still validate the
/// one-time state, issuer and cryptographic code before any token exchange.
pub fn canonical_desktop_callback(candidate: &str, trusted_origin: &str) -> Result<String> {
    if candidate.len() > 4096 || trusted_origin.len() > 512 {
        return Err("MANAGED_INVALID_CALLBACK");
    }
    let origin = url::Url::parse(trusted_origin).map_err(|_| "MANAGED_INVALID_CALLBACK")?;
    if origin.scheme() != "https"
        || origin.origin().ascii_serialization() != trusted_origin
        || origin.port_or_known_default() != Some(443)
        || !origin.username().is_empty()
        || origin.password().is_some()
    {
        return Err("MANAGED_INVALID_CALLBACK");
    }
    let link = url::Url::parse(candidate).map_err(|_| "MANAGED_INVALID_CALLBACK")?;
    if link.scheme() != "openvietgis-desktop"
        || link.host_str() != Some("auth")
        || link.path() != "/callback"
        || link.port().is_some()
        || !link.username().is_empty()
        || link.password().is_some()
        || link.query().is_some()
    {
        return Err("MANAGED_INVALID_CALLBACK");
    }
    let fragment = link.fragment().ok_or("MANAGED_INVALID_CALLBACK")?;
    let mut code = None;
    let mut state = None;
    let mut issuer = None;
    for (key, value) in url::form_urlencoded::parse(fragment.as_bytes()) {
        let target = match key.as_ref() {
            "code" => &mut code,
            "state" => &mut state,
            "iss" => &mut issuer,
            _ => return Err("MANAGED_INVALID_CALLBACK"),
        };
        if target.replace(value.into_owned()).is_some() {
            return Err("MANAGED_INVALID_CALLBACK");
        }
    }
    let code = code.ok_or("MANAGED_INVALID_CALLBACK")?;
    let state = state.ok_or("MANAGED_INVALID_CALLBACK")?;
    let issuer = issuer.ok_or("MANAGED_INVALID_CALLBACK")?;
    if code.len() != 50
        || !code.starts_with("ovg_mc_")
        || !code[7..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        || state.len() != 43
        || !state
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        || issuer != trusted_origin
    {
        return Err("MANAGED_INVALID_CALLBACK");
    }
    let mut verified = origin
        .join("/desktop/callback")
        .map_err(|_| "MANAGED_INVALID_CALLBACK")?;
    // Serialize only recognized parameters, once each, in a fixed order.
    let pairs = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("code", &code)
        .append_pair("state", &state)
        .append_pair("iss", &issuer)
        .finish();
    verified.set_fragment(Some(&pairs));
    Ok(verified.to_string())
}
struct NativeChild(Child);

impl NativeChild {
    fn reap_after_unlink(mut self) {
        let deadline = Instant::now() + UNLINK_CHILD_LIMIT;
        while matches!(self.0.try_wait(), Ok(None)) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            thread::sleep(remaining.min(Duration::from_millis(100)));
        }
    }
}

impl Drop for NativeChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

struct Native {
    child: NativeChild,
    stdin: ChildStdin,
    stdout: ChildStdout,
    last_id: u64,
}
impl Native {
    fn spawn(exe: &Path, sha256: &str, slot: Uuid) -> Result<Self> {
        if slot.is_nil() {
            return Err(UNAVAILABLE);
        }
        Self::spawn_mode(exe, sha256, "--resume", Some(slot))
    }
    fn spawn_mode(exe: &Path, sha256: &str, mode: &str, slot: Option<Uuid>) -> Result<Self> {
        trusted_binary(exe, sha256)?;
        let mut cmd = ProcessCommand::new(exe);
        cmd.arg(mode);
        if let Some(slot) = slot {
            cmd.arg(slot.to_string());
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|_| "MANAGED_SPAWN_FAILED")?;
        let stdin = child.stdin.take().ok_or("MANAGED_SPAWN_FAILED")?;
        let stdout = child.stdout.take().ok_or("MANAGED_SPAWN_FAILED")?;
        Ok(Self {
            child: NativeChild(child),
            stdin,
            stdout,
            last_id: 0,
        })
    }
    /// One small public answer of an info mode: framed like a reply, at most 1 KiB.
    fn info<T: serde::de::DeserializeOwned>(&mut self, error: &'static str) -> Result<T> {
        let mut header = [0u8; 4];
        self.stdout.read_exact(&mut header).map_err(|_| error)?;
        let len = u32::from_be_bytes(header) as usize;
        if !(1..=1024).contains(&len) {
            return Err(error);
        }
        let mut bytes = vec![0u8; len];
        self.stdout.read_exact(&mut bytes).map_err(|_| error)?;
        serde_json::from_slice(&bytes).map_err(|_| error)
    }
    fn request(&mut self, command: Command) -> Result<Value> {
        if !command.valid() || self.last_id >= MAX_ID {
            return Err("MANAGED_INVALID_REQUEST");
        }
        let unlink = matches!(command, Command::Unlink {});
        let id = self.last_id + 1;
        let bytes = serde_json::to_vec(&serde_json::json!({"version":1,"id":id,"command":command}))
            .map_err(|_| "MANAGED_INVALID_REQUEST")?;
        if bytes.is_empty() || bytes.len() > MAX_REQUEST {
            return Err("MANAGED_INVALID_REQUEST");
        }
        self.stdin
            .write_all(&(bytes.len() as u32).to_be_bytes())
            .map_err(|_| "MANAGED_PIPE_FAILED")?;
        self.stdin
            .write_all(&bytes)
            .map_err(|_| "MANAGED_PIPE_FAILED")?;
        self.stdin.flush().map_err(|_| "MANAGED_PIPE_FAILED")?;
        let mut header = [0u8; 4];
        self.stdout
            .read_exact(&mut header)
            .map_err(|_| "MANAGED_PIPE_FAILED")?;
        let len = u32::from_be_bytes(header) as usize;
        if len == 0 || len > MAX_RESPONSE {
            return Err("MANAGED_PROTOCOL_FAILED");
        }
        let mut out = vec![0u8; len];
        self.stdout
            .read_exact(&mut out)
            .map_err(|_| "MANAGED_PIPE_FAILED")?;
        let reply: Reply = serde_json::from_slice(&out).map_err(|_| "MANAGED_PROTOCOL_FAILED")?;
        if reply.version != 1 || reply.id != id {
            return Err("MANAGED_PROTOCOL_FAILED");
        }
        self.last_id = id;
        match reply.outcome {
            Outcome::Ok { data } => {
                if unlink && data.get("kind").and_then(Value::as_str) != Some("closed") {
                    return Err("MANAGED_PROTOCOL_FAILED");
                }
                Ok(data)
            }
            Outcome::Error { code } => Err(match code.as_str() {
                "invalid" => "MANAGED_INVALID_REQUEST",
                "locked" => "MANAGED_LOCKED",
                "offline" => "MANAGED_OFFLINE",
                "conflict" => "MANAGED_CONFLICT",
                "unknown" => "MANAGED_UNKNOWN",
                "reset" => "MANAGED_RESET",
                "more" => "MANAGED_MORE",
                "unlink_blocked" => "MANAGED_UNLINK_BLOCKED",
                "storage" => "MANAGED_STORAGE_FAILED",
                _ => "MANAGED_PROTOCOL_FAILED",
            }),
        }
    }

    fn finish_unlink(self) {
        let Self {
            child,
            stdin,
            stdout,
            ..
        } = self;
        drop(stdin);
        drop(stdout);
        // If creating the reaper fails, dropping its closure still kills and waits for the child.
        let _ = thread::Builder::new()
            .name("managed-unlink-reaper".into())
            .spawn(move || child.reap_after_unlink());
    }
}
/// Serializes all requests on the same authenticated native child, discards
/// broken connections, and never silently resends an upload after pipe loss.
#[derive(Default)]
pub struct Bridge {
    inner: Mutex<Option<Native>>,
}
impl Bridge {
    /// Check the exact child build's public identity independently of the
    /// parent profile. No credentials are sent until this succeeds.
    pub fn verify_profile(
        exe: &Path,
        sha256: &str,
        profile: &enrollment::EnrollmentProfile,
    ) -> Result<enrollment::PackageIdentity> {
        let mut native = Native::spawn_mode(exe, sha256, "--profile-info", None)?;
        let actual: enrollment::PackageIdentity = native.info("MANAGED_PROFILE_MISMATCH")?;
        if actual != profile.identity() {
            return Err("MANAGED_PROFILE_MISMATCH");
        }
        Ok(actual)
    }
    /// Device ID sealed in the enrolled vault. A fresh login presents it again so the server's
    /// per-device allowlist (org/project/user/device) keeps matching; no credential leaves the child.
    pub fn enrolled_device(
        exe: &Path,
        sha256: &str,
        profile: &enrollment::EnrollmentProfile,
    ) -> Result<Uuid> {
        Self::verify_profile(exe, sha256, profile)?;
        let mut native = Native::spawn_mode(exe, sha256, "--device-info", None)?;
        let device: Uuid = native.info("MANAGED_RECOVERY_UNAVAILABLE")?;
        if device.is_nil() {
            return Err("MANAGED_RECOVERY_UNAVAILABLE");
        }
        Ok(device)
    }
    pub fn active(&self) -> bool {
        self.inner.lock().is_ok_and(|v| v.is_some())
    }
    pub fn resume(&self, exe: &Path, pinned_sha256: &str, slot: Uuid) -> Result<Value> {
        let mut guard = self.inner.lock().map_err(|_| "MANAGED_LOCKED")?;
        if guard.is_some() {
            return Err("MANAGED_ALREADY_OPEN");
        }
        let mut native = Native::spawn(exe, pinned_sha256, slot)?;
        let status = native.request(Command::Status {})?;
        if status.get("kind").and_then(Value::as_str) != Some("status") {
            return Err("MANAGED_PROTOCOL_FAILED");
        }
        *guard = Some(native);
        Ok(status)
    }
    /// Consume one PKCE grant over inherited pipes, then accept only a normal
    /// verified workspace status from the independently pinned native host.
    pub fn enroll(
        &self,
        exe: &Path,
        pinned_sha256: &str,
        profile: &enrollment::EnrollmentProfile,
        grant: auth::NativeGrant,
    ) -> Result<Value> {
        self.authorize(exe, pinned_sha256, profile, grant, false)
    }
    pub fn recover_login(
        &self,
        exe: &Path,
        pinned_sha256: &str,
        profile: &enrollment::EnrollmentProfile,
        grant: auth::NativeGrant,
    ) -> Result<Value> {
        self.authorize(exe, pinned_sha256, profile, grant, true)
    }
    fn authorize(
        &self,
        exe: &Path,
        pinned_sha256: &str,
        profile: &enrollment::EnrollmentProfile,
        grant: auth::NativeGrant,
        recovery: bool,
    ) -> Result<Value> {
        let mut guard = self.inner.lock().map_err(|_| "MANAGED_LOCKED")?;
        if guard.is_some() {
            return Err("MANAGED_ALREADY_OPEN");
        }
        if !grant.alive() {
            return Err("MANAGED_AUTH_EXPIRED");
        }
        Self::verify_profile(exe, pinned_sha256, profile)?;
        let mut native = Native::spawn_mode(
            exe,
            pinned_sha256,
            if recovery {
                "--recover-login"
            } else {
                "--enroll"
            },
            None,
        )?;
        grant.write_to(&mut native.stdin, profile)?;
        let status = native.request(Command::Status {})?;
        if status.get("kind").and_then(Value::as_str) != Some("status") {
            return Err("MANAGED_PROTOCOL_FAILED");
        }
        *guard = Some(native);
        Ok(status)
    }
    /// Profile-bound resume never accepts a renderer-provided slot.
    pub fn resume_profile(
        &self,
        exe: &Path,
        pinned_sha256: &str,
        profile: &enrollment::EnrollmentProfile,
    ) -> Result<Value> {
        let mut guard = self.inner.lock().map_err(|_| "MANAGED_LOCKED")?;
        if guard.is_some() {
            return Err("MANAGED_ALREADY_OPEN");
        }
        Self::verify_profile(exe, pinned_sha256, profile)?;
        let mut native = Native::spawn_mode(exe, pinned_sha256, "--resume-profile", None)?;
        let status = native.request(Command::Status {})?;
        if status.get("kind").and_then(Value::as_str) != Some("status") {
            return Err("MANAGED_PROTOCOL_FAILED");
        }
        *guard = Some(native);
        Ok(status)
    }
    pub fn request(&self, cmd: Command) -> Result<Value> {
        if !cmd.valid() {
            return Err("MANAGED_INVALID_REQUEST");
        }
        let mut guard = self.inner.lock().map_err(|_| "MANAGED_LOCKED")?;
        let native = guard.as_mut().ok_or("MANAGED_NOT_OPEN")?;
        let unlink = matches!(cmd, Command::Unlink {});
        let closes = cmd.closes();
        let result = native.request(cmd);
        // Only a validated Unlink reply permits post-close cleanup. A refusal keeps the workspace open.
        if unlink && result.is_ok() {
            if let Some(native) = guard.take() {
                native.finish_unlink();
            }
        } else if closes
            || matches!(
                result,
                Err("MANAGED_PIPE_FAILED"
                    | "MANAGED_PROTOCOL_FAILED"
                    | "MANAGED_LOCKED"
                    | "MANAGED_RESET")
            )
        {
            guard.take();
        }
        result
    }
    pub fn close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            // Never block app shutdown on an unresponsive child pipe. OS state
            // survives the normal process exit; child Drop kills/waits only.
            guard.take();
        }
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.close();
    }
}
