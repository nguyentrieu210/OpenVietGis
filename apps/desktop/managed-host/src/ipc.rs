//! Versioned, bounded data-plane protocol for a native-owned managed workspace.
//! The launcher supplies private inherited pipes and constructs the coordinator
//! before serving. This protocol cannot bootstrap authority or select a path,
//! origin, credential, signing key, SQL statement, clock or another session.
use crate::{Coordinator, Error, HostClock, HumanTransport, R};
use ovg_desktop_managed_bridge::workbench::{RecoveryDraft, WorkspaceState, MAX_REVISION};
use ovg_managed_mobile::{
    connection::{ConnectionStatus, LinkState, TickResult},
    sync::{Commit, Feature, SyncProgress, SyncWork},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
};
use uuid::Uuid;
use zeroize::Zeroizing;

pub const VERSION: u16 = 1;
pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_RESPONSE: usize = 5 * 1024 * 1024;
const MAX_ID: u64 = (1u64 << 53) - 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u16,
    pub id: u64,
    pub command: Command,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Status {},
    WorkbenchGet {},
    WorkbenchSave {
        expected: u64,
        state: WorkspaceState,
    },
    WorkbenchSubmit {
        expected: u64,
    },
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
    /// Close this view without revoking the native persisted authorization.
    Close {},
    /// Explicitly revoke this credential generation and close the view.
    Lock {},
    /// Explicit user unlink of this managed workspace. Refused with `unlink_blocked` while any queued, uncertain,
    /// conflict, awaiting-delta, historical or draft work remains; never deletes data or opens a Standalone store.
    Unlink {},
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub operation: Uuid,
    pub layer: Uuid,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub edits: Vec<Edit>,
}
#[derive(Serialize, Deserialize)]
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
/// Explicit WGS84 XY geometry DTO. Z/vertical CRS, GeometryCollection, custom
/// CRS, arbitrary geometry fields and deletes are outside this first profile.
#[derive(Serialize, Deserialize)]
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
fn position(p: &[f64]) -> bool {
    p.len() == 2
        && p.iter().all(|v| v.is_finite())
        && (-180.0..=180.0).contains(&p[0])
        && (-90.0..=90.0).contains(&p[1])
}
fn line(v: &[Vec<f64>]) -> bool {
    v.len() >= 2 && v.iter().all(|v| position(v))
}
fn rings(v: &[Vec<Vec<f64>>]) -> bool {
    !v.is_empty()
        && v.iter()
            .all(|r| r.len() >= 4 && line(r) && r.first() == r.last())
}
impl Geometry {
    fn valid(&self) -> bool {
        match self {
            Self::Point { coordinates: p } => position(p),
            Self::MultiPoint { coordinates: p } => !p.is_empty() && p.iter().all(|v| position(v)),
            Self::LineString { coordinates: p } => line(p),
            Self::MultiLineString { coordinates: p } => !p.is_empty() && p.iter().all(|v| line(v)),
            Self::Polygon { coordinates: p } => rings(p),
            Self::MultiPolygon { coordinates: p } => !p.is_empty() && p.iter().all(|v| rings(v)),
        }
    }
}
fn feature_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn revision(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Edit {
    fn feature_id(&self) -> &str {
        match self {
            Self::Create { feature_id, .. } | Self::Update { feature_id, .. } => feature_id,
        }
    }
    fn valid(&self) -> bool {
        if !feature_id(self.feature_id()) {
            return false;
        }
        match self {
            Self::Create { geometry, .. } => geometry.valid(),
            Self::Update {
                geometry,
                properties,
                ..
            } => {
                (geometry.is_some() || properties.is_some())
                    && geometry.as_ref().is_none_or(Geometry::valid)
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
            && self.edits.iter().all(Edit::valid)
            && self
                .edits
                .iter()
                .map(Edit::feature_id)
                .collect::<BTreeSet<_>>()
                .len()
                == self.edits.len()
    }
}
impl Command {
    fn valid(&self) -> bool {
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
            Self::WorkbenchSave { expected, state } => *expected < MAX_REVISION && state.valid(),
            Self::WorkbenchSubmit { expected } => (1..MAX_REVISION).contains(expected),
            Self::Renew { expected } => *expected < MAX_REVISION,
            Self::LayerPins { layer } => !layer.is_nil(),
            Self::Feature { layer, feature } => !layer.is_nil() && feature_id(feature),
            Self::Features {
                layer,
                after,
                limit,
            } => {
                !layer.is_nil()
                    && (1..=50).contains(limit)
                    && after.as_deref().is_none_or(feature_id)
            }
            Self::RecoveryList { after, limit } => {
                (1..=100).contains(limit)
                    && after
                        .as_deref()
                        .is_none_or(ovg_desktop_managed_bridge::historical_operation)
            }
            Self::RecoveryDraftGet {} => true,
            Self::RecoveryDraftBegin {
                operation,
                expected,
            } => {
                ovg_desktop_managed_bridge::historical_operation(operation)
                    && *expected < MAX_REVISION
            }
            Self::RecoveryDraftSave { expected, raw } => {
                (1..MAX_REVISION).contains(expected) && raw.len() <= 32 * 1024
            }
            Self::RecoveryDraftRecheck { expected }
            | Self::RecoveryDraftDiscard { expected }
            | Self::RecoveryDraftSubmit { expected } => (1..MAX_REVISION).contains(expected),
            Self::RecoveryReplace {
                operation,
                replacement,
            } => ovg_desktop_managed_bridge::historical_operation(operation) && replacement.valid(),
            Self::RecoveryInspect { operation }
            | Self::RecoveryReconcile { operation }
            | Self::RecoveryPrepare { operation }
            | Self::RecoveryReview { operation } => {
                ovg_desktop_managed_bridge::historical_operation(operation)
            }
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
impl Request {
    fn valid(&self) -> bool {
        self.version == VERSION && (1..=MAX_ID).contains(&self.id) && self.command.valid()
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    Locked,
    Offline,
    Conflict,
    Unknown,
    Reset,
    More,
    Storage,
    UnlinkBlocked,
}
impl From<Error> for ErrorCode {
    fn from(error: Error) -> Self {
        match error {
            Error::Invalid => Self::Invalid,
            Error::Locked => Self::Locked,
            Error::Offline => Self::Offline,
            Error::Conflict => Self::Conflict,
            Error::Unknown => Self::Unknown,
            Error::Reset => Self::Reset,
            Error::More => Self::More,
            Error::Storage => Self::Storage,
            Error::UnlinkBlocked => Self::UnlinkBlocked,
        }
    }
}
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Queued,
    Sending,
    Unknown,
    Acknowledged,
    Conflict,
    Discarded,
    Superseded,
    NotApplied,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutboxItem {
    pub operation: Uuid,
    pub source: Uuid,
    pub state: OperationState,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveredItem {
    operation_id: String,
    session: Uuid,
    source_id: Uuid,
    state: OperationState,
}
#[derive(Serialize)]
#[serde(deny_unknown_fields)]
pub struct InspectedIntent {
    pub operation: Uuid,
    pub source: Uuid,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub edits: Vec<Edit>,
    pub state: OperationState,
}
#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SyncPhase {
    MoreDelta,
    Checked,
    ReceiptReconciled,
    ReceiptAccepted,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Data {
    Workbench {
        revision: u64,
        state: Option<WorkspaceState>,
        stale: bool,
    },
    WorkbenchSaved {
        revision: u64,
    },
    WorkbenchQueued {
        revision: u64,
        operation: Uuid,
    },
    Status {
        can_edit: bool,
        layers: Vec<Uuid>,
        lease_remaining_ms: u64,
    },
    LayerPins {
        layer: Uuid,
        source: Uuid,
        content_revision: String,
        schema_revision: String,
    },
    Feature {
        feature: Option<Feature>,
    },
    Features {
        features: Vec<Feature>,
    },
    Outbox {
        items: Vec<OutboxItem>,
    },
    RecoveryList {
        items: Vec<RecoveredItem>,
    },
    RecoveryIntent {
        intent: Commit,
        state: OperationState,
    },
    RecoveryDraft {
        revision: u64,
        draft: Option<RecoveryDraft>,
        stale: bool,
        original: Option<Commit>,
        current: Vec<Option<Feature>>,
    },
    RecoveryDraftSaved {
        revision: u64,
    },
    RecoveryDraftQueued {
        revision: u64,
        operation: Uuid,
    },
    RecoveryReview {
        layer: Uuid,
        source: Uuid,
        base_content_revision: String,
        base_schema_revision: String,
        original: Commit,
        current: Vec<Option<Feature>>,
    },
    State {
        operation: Uuid,
        state: OperationState,
    },
    Intent {
        intent: InspectedIntent,
    },
    Queued {
        operation: Uuid,
    },
    Pulled {
        has_more: bool,
    },
    SyncStatus {
        progress: SyncProgress,
    },
    SyncStepped {
        phase: SyncPhase,
        progress: SyncProgress,
    },
    Connection {
        status: ConnectionStatus,
    },
    SyncTicked {
        status: ConnectionStatus,
        phase: Option<SyncPhase>,
        progress: Option<SyncProgress>,
    },
    Done {},
    Closed {},
}
impl Data {
    /// Outcomes of a write that already committed locally or on the server. They carry no protected
    /// feature content, so the post-dispatch authority recheck may lock the view but must not hide them.
    fn durable(&self) -> bool {
        matches!(
            self,
            Self::WorkbenchSaved { .. }
                | Self::WorkbenchQueued { .. }
                | Self::RecoveryDraftSaved { .. }
                | Self::RecoveryDraftQueued { .. }
                | Self::Queued { .. }
                | Self::Pulled { .. }
                | Self::SyncStepped { .. }
                | Self::SyncTicked { .. }
                | Self::Done {}
                | Self::Closed {}
        )
    }
}
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok { data: Data },
    Error { code: ErrorCode },
}
#[derive(Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: u16,
    pub id: u64,
    pub outcome: Outcome,
}
/// Fixed categories only. Never forward parser, filesystem, SQL or network
/// diagnostics into the pipe: those can include native paths or credentials.
#[derive(Debug, PartialEq, Eq)]
pub enum PipeError {
    Input,
    Protocol,
    Output,
    Limit,
}
pub trait Handler {
    fn dispatch(&mut self, command: Command) -> R<Data>;
    /// Mandatory second authority/time check, after serialization and before
    /// writing any protected bytes. EOF/close never retries an operation.
    fn before_response(&mut self) -> R<()>;
}

struct LimitedBuffer {
    bytes: Zeroizing<Vec<u8>>,
}
impl LimitedBuffer {
    fn new() -> Self {
        Self {
            bytes: Zeroizing::new(Vec::new()),
        }
    }
}
impl Write for LimitedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_RESPONSE.saturating_sub(self.bytes.len()) {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn encode(reply: &Reply) -> Result<Zeroizing<Vec<u8>>, PipeError> {
    let mut buffer = LimitedBuffer::new();
    serde_json::to_writer(&mut buffer, reply).map_err(|_| PipeError::Limit)?;
    Ok(buffer.bytes)
}
fn write_encoded<W: Write>(writer: &mut W, bytes: &[u8]) -> Result<(), PipeError> {
    if bytes.is_empty() || bytes.len() > MAX_RESPONSE {
        return Err(PipeError::Limit);
    }
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .map_err(|_| PipeError::Output)?;
    writer.write_all(bytes).map_err(|_| PipeError::Output)?;
    writer.flush().map_err(|_| PipeError::Output)
}
pub fn read_request<Rd: Read>(reader: &mut Rd) -> Result<Option<Request>, PipeError> {
    let mut header = [0u8; 4];
    loop {
        match reader.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(PipeError::Input),
        }
    }
    reader
        .read_exact(&mut header[1..])
        .map_err(|_| PipeError::Protocol)?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_REQUEST {
        return Err(PipeError::Limit);
    }
    let mut bytes = Zeroizing::new(vec![0u8; len]);
    reader
        .read_exact(&mut bytes)
        .map_err(|_| PipeError::Protocol)?;
    let request: Request = serde_json::from_slice(&bytes).map_err(|_| PipeError::Protocol)?;
    if !request.valid() {
        return Err(PipeError::Protocol);
    }
    Ok(Some(request))
}
/// Serve exactly one native-bound workspace over a launcher-owned pipe pair.
/// Sequence numbers strictly increase within a connection; malformed input ends
/// the connection without dispatch. No sockets, process launch or retries occur.
pub fn serve<Rd: Read, Wr: Write, H: Handler>(
    reader: &mut Rd,
    writer: &mut Wr,
    handler: &mut H,
) -> Result<(), PipeError> {
    let mut last_id = 0;
    while let Some(request) = read_request(reader)? {
        if request.id <= last_id {
            return Err(PipeError::Protocol);
        }
        last_id = request.id;
        let mut closes = request.command.closes();
        let unlink = matches!(request.command, Command::Unlink {});
        let outcome = match handler.dispatch(request.command) {
            Ok(data) => Outcome::Ok { data },
            Err(error) => Outcome::Error { code: error.into() },
        };
        // Unlink closes the connection only when it succeeded; a refusal leaves the workspace open for review.
        closes |= unlink && matches!(outcome, Outcome::Ok { .. });
        let mut reply = Reply {
            version: VERSION,
            id: request.id,
            outcome,
        };
        let mut bytes = encode(&reply)?;
        if let Outcome::Ok { data } = &reply.outcome {
            // The recheck still runs (and locks the view), but a committed write is reported as done:
            // turning it into `locked` would invite the user to redo work that is already durable.
            if let Err(error) = handler.before_response() {
                if !data.durable() {
                    reply.outcome = Outcome::Error { code: error.into() };
                    bytes = encode(&reply)?;
                }
            }
        }
        write_encoded(writer, &bytes)?;
        if closes {
            return Ok(());
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    source_id: Uuid,
    content_revision: String,
    schema_revision: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredOutbox {
    operation_id: String,
    source_id: Uuid,
    state: OperationState,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIntent {
    intent: Commit,
    state: OperationState,
}
/// The coordinator and selected layers are supplied by trusted native code,
/// after signature/scope verification. Renderer commands cannot widen them.
pub struct BoundWorkspace<T: HumanTransport, C: HostClock> {
    coordinator: Option<Coordinator<T, C>>,
    session: Uuid,
    layers: BTreeSet<Uuid>,
    sources: BTreeSet<Uuid>,
}
impl<T: HumanTransport, C: HostClock> BoundWorkspace<T, C> {
    pub fn new(mut coordinator: Coordinator<T, C>, layers: &[Uuid]) -> R<Self> {
        let selected = layers.iter().copied().collect::<BTreeSet<_>>();
        if !(1..=8).contains(&selected.len())
            || selected.len() != layers.len()
            || selected.iter().any(Uuid::is_nil)
        {
            return Err(Error::Invalid);
        }
        let mut sources = BTreeSet::new();
        for layer in &selected {
            let pins: Pins = serde_json::from_value(coordinator.layer_pins(*layer)?)
                .map_err(|_| Error::Invalid)?;
            if pins.source_id.is_nil()
                || !revision(&pins.content_revision)
                || !revision(&pins.schema_revision)
            {
                return Err(Error::Invalid);
            }
            sources.insert(pins.source_id);
        }
        Ok(Self {
            session: coordinator.scope.session,
            coordinator: Some(coordinator),
            layers: selected,
            sources,
        })
    }
    #[cfg(windows)]
    pub(crate) fn unlink_ready(&mut self) -> R<()> {
        let sources: Vec<Uuid> = self.sources.iter().copied().collect();
        self.owner()?.unlink_ready(&sources)
    }
    #[cfg(windows)]
    pub(crate) fn prepare_renewal(&mut self, expected: u64) -> R<()> {
        self.owner()?.prepare_renewal(expected)
    }
    #[cfg(windows)]
    pub(crate) fn into_coordinator(mut self) -> R<Coordinator<T, C>> {
        self.coordinator.take().ok_or(Error::Locked)
    }
    fn owner(&mut self) -> R<&mut Coordinator<T, C>> {
        self.coordinator.as_mut().ok_or(Error::Locked)
    }
    fn layer(&self, layer: Uuid) -> R<()> {
        if !self.layers.contains(&layer) {
            return Err(Error::Locked);
        }
        Ok(())
    }
    fn operation(&self, operation: Uuid) -> String {
        format!("desktop-{}-{operation}", self.session)
    }
    fn operation_uuid(&self, value: &str) -> R<Uuid> {
        let prefix = format!("desktop-{}-", self.session);
        let raw = value.strip_prefix(&prefix).ok_or(Error::Locked)?;
        let id = Uuid::parse_str(raw).map_err(|_| Error::Locked)?;
        if id.is_nil() || id.to_string() != raw {
            return Err(Error::Locked);
        }
        Ok(id)
    }
    fn stored_intent(&mut self, operation: Uuid) -> R<StoredIntent> {
        let id = self.operation(operation);
        let value = self.owner()?.inspect_intent(&id)?;
        let stored: StoredIntent = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
        let commit = &stored.intent;
        if commit.session_id != self.session
            || self.operation_uuid(&commit.operation_id)? != operation
            || !self.sources.contains(&commit.source_id)
            || commit.allow_deletes
            || commit.validate().is_err()
        {
            return Err(Error::Locked);
        }
        Ok(stored)
    }
    fn sync_step(&mut self, allow_upload: bool) -> R<Data> {
        let sources: Vec<Uuid> = self.sources.iter().copied().collect();
        let more = self.owner()?.pull()?;
        let phase = if more {
            SyncPhase::MoreDelta
        } else {
            let plan = self.owner()?.sync_plan(&sources, allow_upload)?;
            match plan.next {
                Some(SyncWork::Reconcile(id)) => {
                    let operation = self.operation_uuid(&id)?;
                    self.stored_intent(operation)?;
                    self.owner()?.recover(&id)?;
                    SyncPhase::ReceiptReconciled
                }
                Some(SyncWork::Send(id)) => {
                    let operation = self.operation_uuid(&id)?;
                    self.stored_intent(operation)?;
                    self.owner()?.send(&id)?;
                    SyncPhase::ReceiptAccepted
                }
                None => SyncPhase::Checked,
            }
        };
        // A successful receipt does not advance the local delta cursor.
        let progress = self.owner()?.sync_plan(&sources, false)?.progress;
        Ok(Data::SyncStepped { phase, progress })
    }

    fn sync_tick(&mut self) -> R<Data> {
        let Some(allow_upload) = self.owner()?.sync_due()? else {
            return Ok(Data::SyncTicked {
                status: self.owner()?.connection_status()?,
                phase: None,
                progress: None,
            });
        };
        match self.sync_step(allow_upload) {
            Ok(Data::SyncStepped { phase, progress }) => {
                let result = match phase {
                    SyncPhase::MoreDelta
                    | SyncPhase::ReceiptReconciled
                    | SyncPhase::ReceiptAccepted => TickResult::Progress,
                    SyncPhase::Checked if progress.uncertain > 0 || progress.awaiting_delta > 0 => {
                        TickResult::Retry
                    }
                    SyncPhase::Checked
                        if progress.conflicts > 0 || progress.historical_pending > 0 =>
                    {
                        TickResult::Review
                    }
                    SyncPhase::Checked => TickResult::Idle,
                };
                let status = self.owner()?.finish_sync_tick(result)?;
                Ok(Data::SyncTicked {
                    status,
                    phase: Some(phase),
                    progress: Some(progress),
                })
            }
            Ok(_) => {
                self.owner()?.finish_sync_tick(TickResult::LocalError)?;
                Err(Error::Invalid)
            }
            Err(error) => {
                // Authority failures already lock the coordinator; never turn
                // a revoked session or invalid lease into a retry schedule.
                if matches!(error, Error::Locked | Error::Reset) {
                    return Err(error);
                }
                let status = self.owner()?.connection_status()?;
                let result = match error {
                    Error::Offline if status.link == LinkState::ProtocolError => {
                        TickResult::LocalError
                    }
                    Error::Offline | Error::Unknown => TickResult::Retry,
                    Error::More => TickResult::Progress,
                    Error::Conflict => TickResult::Review,
                    _ => TickResult::LocalError,
                };
                self.owner()?.finish_sync_tick(result)?;
                Err(error)
            }
        }
    }

    fn read_workbench(&mut self) -> R<(u64, Option<WorkspaceState>, bool)> {
        let Some(record) = self.owner()?.workbench_state()? else {
            return Ok((0, None, false));
        };
        let state: WorkspaceState =
            serde_json::from_slice(&record.body).map_err(|_| Error::Invalid)?;
        if !state.valid() || state.form.is_some() != record.has_form {
            return Err(Error::Invalid);
        }
        self.layer(state.layer)?;
        let stale = self.workbench_stale(&state)?;
        Ok((record.revision, Some(state), stale))
    }
    fn workbench_stale(&mut self, state: &WorkspaceState) -> R<bool> {
        self.layer(state.layer)?;
        let pins: Pins = serde_json::from_value(self.owner()?.layer_pins(state.layer)?)
            .map_err(|_| Error::Invalid)?;
        if !self.sources.contains(&pins.source_id) {
            return Err(Error::Locked);
        }
        let missing = if let Some(feature) = &state.selected_feature {
            self.owner()?.feature(state.layer, feature)?.is_none()
        } else {
            false
        };
        Ok(missing
            || pins.source_id != state.source
            || pins.content_revision != state.base_content_revision
            || pins.schema_revision != state.base_schema_revision)
    }
    fn save_workbench(&mut self, expected: u64, state: WorkspaceState) -> R<Data> {
        let (revision, old, _) = self.read_workbench()?;
        if revision != expected {
            return Err(Error::Conflict);
        }
        // Retain an already saved stale form verbatim when only camera/input
        // changes. Never let a stale caller silently retarget its revision.
        let same_form = old.as_ref().is_some_and(|prior| {
            prior
                .form
                .as_ref()
                .zip(state.form.as_ref())
                .is_some_and(|(a, b)| a.operation == b.operation)
        });
        if same_form {
            let prior = old.as_ref().unwrap();
            if prior.layer != state.layer
                || prior.source != state.source
                || prior.selected_feature != state.selected_feature
                || prior.base_content_revision != state.base_content_revision
                || prior.base_schema_revision != state.base_schema_revision
            {
                return Err(Error::Conflict);
            }
        }
        if self.workbench_stale(&state)? && !same_form {
            return Err(Error::Conflict);
        }
        if state.form.is_some() {
            if !self.owner()?.edit_allowed()? {
                return Err(Error::Conflict);
            }
        }
        let body = serde_json::to_vec(&state).map_err(|_| Error::Invalid)?;
        let revision = self
            .owner()?
            .save_workbench_state(expected, &body, state.form.is_some())?;
        Ok(Data::WorkbenchSaved { revision })
    }
    fn submit_workbench(&mut self, expected: u64) -> R<Data> {
        let (revision, state, stale) = self.read_workbench()?;
        if revision != expected || stale {
            return Err(Error::Conflict);
        }
        let mut state = state.ok_or(Error::Conflict)?;
        let form = state.form.take().ok_or(Error::Conflict)?;
        let feature = state.selected_feature.clone().ok_or(Error::Invalid)?;
        let base = self
            .owner()?
            .feature(state.layer, &feature)?
            .ok_or(Error::Conflict)?;
        // Raw values are parsed only here, after explicit submit. Keep the
        // checkpoint untouched on any invalid input or revision conflict.
        let properties: Map<String, Value> =
            serde_json::from_str(&form.attributes).map_err(|_| Error::Invalid)?;
        let geometry = if base.geometry["type"] == "Point" {
            let x = form
                .longitude
                .trim()
                .parse::<f64>()
                .map_err(|_| Error::Invalid)?;
            let y = form
                .latitude
                .trim()
                .parse::<f64>()
                .map_err(|_| Error::Invalid)?;
            Some(Geometry::Point {
                coordinates: vec![x, y],
            })
        } else {
            if !form.longitude.is_empty() || !form.latitude.is_empty() {
                return Err(Error::Invalid);
            }
            None
        };
        let intent = Intent {
            operation: form.operation,
            layer: state.layer,
            base_content_revision: state.base_content_revision.clone(),
            base_schema_revision: state.base_schema_revision.clone(),
            edits: vec![Edit::Update {
                feature_id: feature,
                geometry,
                properties: Some(properties),
            }],
        };
        if !intent.valid() {
            return Err(Error::Invalid);
        }
        let commit = self.commit(intent)?;
        let body = serde_json::to_vec(&state).map_err(|_| Error::Invalid)?;
        let revision = self.owner()?.enqueue_workbench(&commit, expected, &body)?;
        Ok(Data::WorkbenchQueued {
            revision,
            operation: form.operation,
        })
    }
    fn review_historical_local(
        &mut self,
        operation: &str,
    ) -> R<(Uuid, Pins, Commit, Vec<Option<Feature>>)> {
        let value = self.owner()?.recovery_inspect(operation)?;
        let stored: StoredIntent = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
        if stored.state != OperationState::NotApplied
            || !self.sources.contains(&stored.intent.source_id)
            || stored.intent.session_id == self.session
            || stored.intent.operation_id != operation
            || stored.intent.allow_deletes
            || stored.intent.operations.len() > 16
        {
            return Err(Error::Conflict);
        }
        let mut found = None;
        let layers: Vec<Uuid> = self.layers.iter().copied().collect();
        for layer in layers {
            let pins: Pins = serde_json::from_value(self.owner()?.layer_pins(layer)?)
                .map_err(|_| Error::Invalid)?;
            if pins.source_id == stored.intent.source_id {
                found = Some((layer, pins));
                break;
            }
        }
        let (layer, pins) = found.ok_or(Error::Locked)?;
        let mut current = Vec::with_capacity(stored.intent.operations.len());
        for op in &stored.intent.operations {
            let edit: Edit = serde_json::from_value(op.clone()).map_err(|_| Error::Invalid)?;
            if !edit.valid() {
                return Err(Error::Invalid);
            }
            let id = op["feature_id"].as_str().ok_or(Error::Invalid)?;
            current.push(self.owner()?.feature(layer, id)?);
        }
        Ok((layer, pins, stored.intent, current))
    }
    fn read_recovery_draft(&mut self) -> R<(u64, Option<RecoveryDraft>)> {
        let record = self.owner()?.recovery_draft()?;
        let draft = record
            .draft
            .map(|(id, body)| -> R<RecoveryDraft> {
                let draft: RecoveryDraft =
                    serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
                if !draft.valid() || draft.old_id != id {
                    return Err(Error::Locked);
                }
                Ok(draft)
            })
            .transpose()?;
        Ok((record.revision, draft))
    }
    fn persist_recovery_draft(&mut self, expected: u64, draft: &RecoveryDraft) -> R<u64> {
        if !draft.valid() {
            return Err(Error::Invalid);
        }
        let (layer, pins, _, _) = self.review_historical_local(&draft.old_id)?;
        if layer != draft.layer || pins.source_id != draft.source {
            return Err(Error::Conflict);
        }
        let body = serde_json::to_vec(draft).map_err(|_| Error::Invalid)?;
        self.owner()?
            .save_recovery_draft(expected, &draft.old_id, &body)
    }
    fn recovery_draft_data(&mut self) -> R<Data> {
        let (revision, draft) = self.read_recovery_draft()?;
        let Some(draft) = draft else {
            return Ok(Data::RecoveryDraft {
                revision,
                draft: None,
                stale: false,
                original: None,
                current: vec![],
            });
        };
        let (layer, pins, original, current) = self.review_historical_local(&draft.old_id)?;
        if layer != draft.layer || pins.source_id != draft.source {
            return Err(Error::Locked);
        }
        let stale = pins.content_revision != draft.base_content_revision
            || pins.schema_revision != draft.base_schema_revision;
        Ok(Data::RecoveryDraft {
            revision,
            draft: Some(draft),
            stale,
            original: Some(original),
            current,
        })
    }
    fn commit(&mut self, intent: Intent) -> R<Commit> {
        self.layer(intent.layer)?;
        let pins: Pins = serde_json::from_value(self.owner()?.layer_pins(intent.layer)?)
            .map_err(|_| Error::Invalid)?;
        if !self.sources.contains(&pins.source_id) {
            return Err(Error::Locked);
        }
        // Keep the caller's explicit base revisions; never silently rebase an edit.
        let commit = Commit {
            session_id: self.session,
            source_id: pins.source_id,
            base_content_revision: intent.base_content_revision,
            base_schema_revision: Some(intent.base_schema_revision),
            operation_id: self.operation(intent.operation),
            allow_deletes: false,
            operations: intent
                .edits
                .into_iter()
                .map(|edit| serde_json::to_value(edit).map_err(|_| Error::Invalid))
                .collect::<R<_>>()?,
        };
        commit.validate()?;
        Ok(commit)
    }
}
impl<T: HumanTransport, C: HostClock> Handler for BoundWorkspace<T, C> {
    fn dispatch(&mut self, command: Command) -> R<Data> {
        // Also guard callers using the typed Rust API instead of JSON decoding.
        if !command.valid() {
            return Err(Error::Invalid);
        }
        match command {
            Command::WorkbenchGet {} => {
                let (revision, state, stale) = self.read_workbench()?;
                Ok(Data::Workbench {
                    revision,
                    state,
                    stale,
                })
            }
            Command::WorkbenchSave { expected, state } => self.save_workbench(expected, state),
            Command::WorkbenchSubmit { expected } => self.submit_workbench(expected),
            // The generic data-plane owner cannot rotate credentials.
            // Only the native WorkspaceHandler owns that control operation.
            Command::Renew { .. } => Err(Error::Invalid),
            Command::Status {} => Ok(Data::Status {
                can_edit: self.owner()?.edit_allowed()?,
                lease_remaining_ms: self.owner()?.lease_remaining_ms()?,
                layers: self.layers.iter().copied().collect(),
            }),
            Command::LayerPins { layer } => {
                self.layer(layer)?;
                let pins: Pins = serde_json::from_value(self.owner()?.layer_pins(layer)?)
                    .map_err(|_| Error::Invalid)?;
                Ok(Data::LayerPins {
                    layer,
                    source: pins.source_id,
                    content_revision: pins.content_revision,
                    schema_revision: pins.schema_revision,
                })
            }
            Command::Feature { layer, feature } => {
                self.layer(layer)?;
                Ok(Data::Feature {
                    feature: self.owner()?.feature(layer, &feature)?,
                })
            }
            Command::Features {
                layer,
                after,
                limit,
            } => {
                self.layer(layer)?;
                Ok(Data::Features {
                    features: self.owner()?.feature_page(layer, after.as_deref(), limit)?,
                })
            }
            Command::RecoveryList { after, limit } => {
                let rows = self.owner()?.recovery_page(after.as_deref(), limit)?;
                let mut items = Vec::with_capacity(rows.len());
                for row in rows {
                    let item: RecoveredItem =
                        serde_json::from_value(row).map_err(|_| Error::Invalid)?;
                    if !self.sources.contains(&item.source_id)
                        || item.session == self.session
                        || !ovg_desktop_managed_bridge::historical_operation(&item.operation_id)
                        || !item
                            .operation_id
                            .starts_with(&format!("desktop-{}-", item.session))
                    {
                        return Err(Error::Locked);
                    }
                    items.push(item)
                }
                Ok(Data::RecoveryList { items })
            }
            Command::RecoveryReconcile { operation } => {
                self.owner()?.reconcile_historical(&operation)?;
                Ok(Data::Done {})
            }
            Command::RecoveryPrepare { operation } => {
                self.owner()?.prepare_historical(&operation)?;
                Ok(Data::Done {})
            }
            Command::RecoveryReview { operation } => {
                if !self.owner()?.edit_allowed()? {
                    return Err(Error::Conflict);
                }
                if self.owner()?.pull()? {
                    return Err(Error::More);
                }
                let (layer, pins, original, current) = self.review_historical_local(&operation)?;
                Ok(Data::RecoveryReview {
                    layer,
                    source: pins.source_id,
                    base_content_revision: pins.content_revision,
                    base_schema_revision: pins.schema_revision,
                    original,
                    current,
                })
            }
            Command::RecoveryDraftGet {} => self.recovery_draft_data(),
            Command::RecoveryDraftBegin {
                operation,
                expected,
            } => {
                let (revision, draft) = self.read_recovery_draft()?;
                if revision != expected || draft.is_some() {
                    return Err(Error::Conflict);
                }
                if !self.owner()?.edit_allowed()? {
                    return Err(Error::Conflict);
                }
                if self.owner()?.pull()? {
                    return Err(Error::More);
                }
                let (layer, pins, original, _) = self.review_historical_local(&operation)?;
                let draft = RecoveryDraft {
                    version: 1,
                    old_id: operation,
                    operation: Uuid::new_v4(),
                    layer,
                    source: pins.source_id,
                    base_content_revision: pins.content_revision,
                    base_schema_revision: pins.schema_revision,
                    raw_edits: serde_json::to_string_pretty(&original.operations)
                        .map_err(|_| Error::Invalid)?,
                };
                self.persist_recovery_draft(expected, &draft)?;
                self.recovery_draft_data()
            }
            Command::RecoveryDraftSave { expected, raw } => {
                let (revision, draft) = self.read_recovery_draft()?;
                if revision != expected {
                    return Err(Error::Conflict);
                }
                let mut draft = draft.ok_or(Error::Conflict)?;
                draft.raw_edits = raw;
                let revision = self.persist_recovery_draft(expected, &draft)?;
                Ok(Data::RecoveryDraftSaved { revision })
            }
            Command::RecoveryDraftRecheck { expected } => {
                let (revision, draft) = self.read_recovery_draft()?;
                if revision != expected {
                    return Err(Error::Conflict);
                }
                let mut draft = draft.ok_or(Error::Conflict)?;
                if self.owner()?.pull()? {
                    return Err(Error::More);
                }
                let (layer, pins, _, _) = self.review_historical_local(&draft.old_id)?;
                if layer != draft.layer || pins.source_id != draft.source {
                    return Err(Error::Conflict);
                }
                // Only explicit recheck updates reviewed pins; the user must
                // compare again. Neither raw bytes nor operation ID change.
                draft.base_content_revision = pins.content_revision;
                draft.base_schema_revision = pins.schema_revision;
                self.persist_recovery_draft(expected, &draft)?;
                self.recovery_draft_data()
            }
            Command::RecoveryDraftDiscard { expected } => {
                let revision = self.owner()?.discard_recovery_draft(expected)?;
                Ok(Data::RecoveryDraftSaved { revision })
            }
            Command::RecoveryDraftSubmit { expected } => {
                let (revision, draft) = self.read_recovery_draft()?;
                if revision != expected {
                    return Err(Error::Conflict);
                }
                let draft = draft.ok_or(Error::Conflict)?;
                let (layer, pins, _, _) = self.review_historical_local(&draft.old_id)?;
                if layer != draft.layer
                    || pins.source_id != draft.source
                    || pins.content_revision != draft.base_content_revision
                    || pins.schema_revision != draft.base_schema_revision
                {
                    return Err(Error::Conflict);
                }
                let edits: Vec<Edit> =
                    serde_json::from_str(&draft.raw_edits).map_err(|_| Error::Invalid)?;
                let intent = Intent {
                    operation: draft.operation,
                    layer: draft.layer,
                    base_content_revision: draft.base_content_revision,
                    base_schema_revision: draft.base_schema_revision,
                    edits,
                };
                if !intent.valid() {
                    return Err(Error::Invalid);
                }
                let commit = self.commit(intent)?;
                // Recheck live permission/revision and convert exact saved
                // raw edits + archive link + tombstone in one transaction.
                let revision =
                    self.owner()?
                        .submit_recovery_draft(&draft.old_id, &commit, expected)?;
                Ok(Data::RecoveryDraftQueued {
                    revision,
                    operation: draft.operation,
                })
            }
            Command::RecoveryReplace {
                operation,
                replacement,
            } => {
                let id = replacement.operation;
                let commit = self.commit(replacement)?;
                self.owner()?.replace_historical(&operation, &commit)?;
                Ok(Data::Queued { operation: id })
            }
            Command::RecoveryInspect { operation } => {
                let value = self.owner()?.recovery_inspect(&operation)?;
                let stored: StoredIntent =
                    serde_json::from_value(value).map_err(|_| Error::Invalid)?;
                if stored.intent.session_id == self.session
                    || !self.sources.contains(&stored.intent.source_id)
                    || stored.intent.operation_id != operation
                    || !operation.starts_with(&format!("desktop-{}-", stored.intent.session_id))
                    || stored.intent.allow_deletes
                    || stored.intent.operations.len() > 16
                    || stored.intent.operations.iter().any(|edit| {
                        serde_json::from_value::<Edit>(edit.clone()).map_or(true, |e| !e.valid())
                    })
                {
                    return Err(Error::Locked);
                }
                Ok(Data::RecoveryIntent {
                    intent: stored.intent,
                    state: stored.state,
                })
            }
            Command::Outbox { after, limit } => {
                let after = after.map(|id| self.operation(id));
                let values = self.owner()?.outbox_status(after.as_deref(), limit)?;
                let mut items = Vec::with_capacity(values.len());
                for value in values {
                    let item: StoredOutbox =
                        serde_json::from_value(value).map_err(|_| Error::Invalid)?;
                    if !self.sources.contains(&item.source_id) {
                        return Err(Error::Locked);
                    }
                    items.push(OutboxItem {
                        operation: self.operation_uuid(&item.operation_id)?,
                        source: item.source_id,
                        state: item.state,
                    });
                }
                Ok(Data::Outbox { items })
            }
            Command::State { operation } => {
                let item = self.stored_intent(operation)?;
                Ok(Data::State {
                    operation,
                    state: item.state,
                })
            }
            Command::Inspect { operation } => {
                let item = self.stored_intent(operation)?;
                let edits = item
                    .intent
                    .operations
                    .into_iter()
                    .map(|value| serde_json::from_value(value).map_err(|_| Error::Invalid))
                    .collect::<R<Vec<Edit>>>()?;
                if edits.is_empty() || edits.len() > 16 || !edits.iter().all(Edit::valid) {
                    return Err(Error::Invalid);
                }
                Ok(Data::Intent {
                    intent: InspectedIntent {
                        operation,
                        source: item.intent.source_id,
                        base_content_revision: item.intent.base_content_revision,
                        base_schema_revision: item
                            .intent
                            .base_schema_revision
                            .ok_or(Error::Invalid)?,
                        edits,
                        state: item.state,
                    },
                })
            }
            Command::Queue { intent } => {
                let operation = intent.operation;
                let commit = self.commit(intent)?;
                self.owner()?.enqueue(&commit)?;
                Ok(Data::Queued { operation })
            }
            Command::ReplaceConflict {
                operation,
                replacement,
            } => {
                self.stored_intent(operation)?;
                let id = self.operation(operation);
                let new_operation = replacement.operation;
                let commit = self.commit(replacement)?;
                self.owner()?.replace_conflict(&id, &commit)?;
                Ok(Data::Queued {
                    operation: new_operation,
                })
            }
            Command::Discard { operation } => {
                self.stored_intent(operation)?;
                let id = self.operation(operation);
                self.owner()?.discard(&id)?;
                Ok(Data::Done {})
            }
            Command::Pull {} => Ok(Data::Pulled {
                has_more: self.owner()?.pull()?,
            }),
            Command::SyncStatus {} => {
                let sources: Vec<Uuid> = self.sources.iter().copied().collect();
                let progress = self.owner()?.sync_plan(&sources, false)?.progress;
                Ok(Data::SyncStatus { progress })
            }
            Command::SyncStep { allow_upload } => self.sync_step(allow_upload),
            Command::ConnectionStatus {} => Ok(Data::Connection {
                status: self.owner()?.connection_status()?,
            }),
            Command::SetOffline { offline } => Ok(Data::Connection {
                status: self.owner()?.set_offline(offline)?,
            }),
            Command::ConfigureSync {
                enabled,
                allow_upload,
            } => Ok(Data::Connection {
                status: self.owner()?.configure_sync(enabled, allow_upload)?,
            }),
            Command::SyncTick {} => self.sync_tick(),
            Command::Send { operation } => {
                self.stored_intent(operation)?;
                let id = self.operation(operation);
                self.owner()?.send(&id)?;
                Ok(Data::Done {})
            }
            Command::Recover { operation } => {
                self.stored_intent(operation)?;
                let id = self.operation(operation);
                self.owner()?.recover(&id)?;
                Ok(Data::Done {})
            }
            Command::Resend { operation } => {
                self.stored_intent(operation)?;
                let id = self.operation(operation);
                self.owner()?.resend(&id)?;
                Ok(Data::Done {})
            }
            Command::Close {} => {
                self.coordinator.take().ok_or(Error::Locked)?;
                Ok(Data::Closed {})
            }
            Command::Lock {} => {
                let mut coordinator = self.coordinator.take().ok_or(Error::Locked)?;
                coordinator.lock();
                Ok(Data::Closed {})
            }
            Command::Unlink {} => {
                let sources: Vec<Uuid> = self.sources.iter().copied().collect();
                self.owner()?.unlink(&sources)?;
                self.coordinator = None;
                Ok(Data::Closed {})
            }
        }
    }
    fn before_response(&mut self) -> R<()> {
        match &mut self.coordinator {
            Some(coordinator) => coordinator.edit_allowed().map(|_| ()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;
    fn frame(value: &[u8]) -> Vec<u8> {
        let mut bytes = (value.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(value);
        bytes
    }
    fn request(command: Value, id: u64) -> Vec<u8> {
        frame(&serde_json::to_vec(&json!({"version":1,"id":id,"command":command})).unwrap())
    }
    #[derive(Default)]
    struct Probe {
        dispatched: usize,
        revoked_after_read: bool,
        huge_reply: bool,
        queued: bool,
        rechecked: usize,
    }
    impl Handler for Probe {
        fn dispatch(&mut self, _: Command) -> R<Data> {
            self.dispatched += 1;
            if self.queued {
                return Ok(Data::Queued {
                    operation: Uuid::from_u128(7),
                });
            }
            Ok(Data::Feature {
                feature: Some(Feature {
                    feature_id: "f1".into(),
                    geometry: json!({"type":"Point","coordinates":[106.65,10.75]}),
                    properties: json!({"name":if self.huge_reply {
                        "x".repeat(MAX_RESPONSE)
                    } else {
                        "protected-survey-value".into()
                    }}),
                    content_revision: "a".repeat(64),
                }),
            })
        }
        fn before_response(&mut self) -> R<()> {
            self.rechecked += 1;
            if self.revoked_after_read {
                Err(Error::Locked)
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn framing_rejects_unknown_duplicate_authority_fields_and_versions() {
        for raw in [
            r#"{"version":1,"id":1,"command":{"kind":"status","access_token":"forbidden"}}"#,
            r#"{"version":1,"id":1,"command":{"kind":"status"},"path":"C:/private"}"#,
            r#"{"version":1,"id":1,"id":2,"command":{"kind":"status"}}"#,
            r#"{"version":1,"id":1,"command":{"kind":"status","kind":"pull"}}"#,
            r#"{"version":2,"id":1,"command":{"kind":"status"}}"#,
            r#"{"version":1,"id":0,"command":{"kind":"status"}}"#,
            r#"{"version":1,"id":9007199254740992,"command":{"kind":"status"}}"#,
            r#"{"version":1,"id":1,"command":{"kind":"bootstrap","origin":"https://evil.invalid"}}"#,
        ] {
            let mut handler = Probe::default();
            let mut output = Vec::new();
            assert!(serve(
                &mut Cursor::new(frame(raw.as_bytes())),
                &mut output,
                &mut handler
            )
            .is_err());
            assert_eq!(handler.dispatched, 0);
            assert!(output.is_empty());
        }
    }
    #[test]
    fn framing_limits_partial_eof_and_sequence_replay() {
        let input = request(json!({"kind":"status"}), 1);
        assert!(read_request(&mut Cursor::new(&[])).unwrap().is_none());
        for len in 1..input.len() {
            assert!(read_request(&mut Cursor::new(&input[..len])).is_err());
        }
        for size in [0, MAX_REQUEST + 1, u32::MAX as usize] {
            assert_eq!(
                read_request(&mut Cursor::new((size as u32).to_be_bytes())).err(),
                Some(PipeError::Limit)
            );
        }
        let mut duplicate = input.clone();
        duplicate.extend(&input);
        let mut handler = Probe::default();
        assert_eq!(
            serve(&mut Cursor::new(duplicate), &mut Vec::new(), &mut handler),
            Err(PipeError::Protocol)
        );
        assert_eq!(handler.dispatched, 1);
    }
    #[test]
    fn response_is_bounded_before_writing_and_rechecks_authority() {
        let input = request(json!({"kind":"status"}), 1);
        let mut output = Vec::new();
        let mut handler = Probe {
            huge_reply: true,
            ..Probe::default()
        };
        assert_eq!(
            serve(&mut Cursor::new(&input), &mut output, &mut handler),
            Err(PipeError::Limit)
        );
        assert!(output.is_empty());
        handler = Probe {
            revoked_after_read: true,
            ..Probe::default()
        };
        serve(&mut Cursor::new(&input), &mut output, &mut handler).unwrap();
        let size = u32::from_be_bytes(output[..4].try_into().unwrap()) as usize;
        assert_eq!(size, output.len() - 4);
        let value: Value = serde_json::from_slice(&output[4..]).unwrap();
        assert_eq!(value["outcome"], json!({"status":"error","code":"locked"}));
        assert!(!String::from_utf8(output)
            .unwrap()
            .contains("protected-survey-value"));
    }
    #[test]
    fn durable_write_is_reported_even_when_the_lease_lapses_before_the_reply() {
        let input = request(json!({"kind":"pull"}), 1);
        let mut output = Vec::new();
        let mut handler = Probe {
            queued: true,
            revoked_after_read: true,
            ..Probe::default()
        };
        serve(&mut Cursor::new(&input), &mut output, &mut handler).unwrap();
        assert_eq!(
            handler.rechecked, 1,
            "the recheck still runs and locks the view"
        );
        let value: Value = serde_json::from_slice(&output[4..]).unwrap();
        assert_eq!(
            value["outcome"],
            json!({"status":"ok","data":{"kind":"queued","operation":Uuid::from_u128(7)}})
        );
    }
    #[test]
    fn edit_profile_rejects_scope_injection_deletes_bad_coordinates_and_limits() {
        let id = Uuid::from_u128(1);
        let layer = Uuid::from_u128(2);
        let base = json!({
            "operation":id,"layer":layer,
            "base_content_revision":"a".repeat(64),"base_schema_revision":"b".repeat(64),
            "edits":[{"op_type":"update","feature_id":"f1","properties":{"name":"Mốc khảo sát"}}]
        });
        assert!(read_request(&mut Cursor::new(request(
            json!({"kind":"queue","intent":base}),
            1
        )))
        .is_ok());
        for field in ["source_id", "session_id", "origin", "key", "clock", "sql"] {
            let mut forged = base.clone();
            forged[field] = json!("not-from-native-host");
            assert!(read_request(&mut Cursor::new(request(
                json!({"kind":"queue","intent":forged}),
                1
            )))
            .is_err());
        }
        for edit in [
            json!({"op_type":"delete","feature_id":"f1"}),
            json!({"op_type":"update","feature_id":"../f1","properties":{}}),
            json!({"op_type":"update","feature_id":"f1"}),
            json!({"op_type":"update","feature_id":"f1","geometry":{"type":"Point","coordinates":[181,10]}}),
            json!({"op_type":"update","feature_id":"f1","geometry":{"type":"Point","coordinates":[106,10,5]}}),
            json!({"op_type":"update","feature_id":"f1","geometry":{"type":"Point","coordinates":[106,-91]}}),
            json!({"op_type":"update","feature_id":"f1","geometry":{"type":"Point","coordinates":[106,10],"crs":"EPSG:3857"}}),
            json!({"op_type":"update","feature_id":"f1","geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,1]]]}}),
        ] {
            let mut invalid = base.clone();
            invalid["edits"] = json!([edit]);
            assert!(read_request(&mut Cursor::new(request(
                json!({"kind":"queue","intent":invalid}),
                1
            )))
            .is_err());
        }
        let mut repeated = base.clone();
        repeated["edits"] = json!([base["edits"][0].clone(), base["edits"][0].clone()]);
        assert!(read_request(&mut Cursor::new(request(
            json!({"kind":"queue","intent":repeated}),
            1
        )))
        .is_err());
        let mut many = base;
        many["edits"] = Value::Array(
            (0..17)
                .map(|i| json!({"op_type":"update","feature_id":format!("f{i}"),"properties":{}}))
                .collect(),
        );
        assert!(read_request(&mut Cursor::new(request(
            json!({"kind":"queue","intent":many}),
            1
        )))
        .is_err());
    }
    #[derive(Default)]
    struct UnlinkProbe {
        blocked: bool,
        dispatched: usize,
    }
    impl Handler for UnlinkProbe {
        fn dispatch(&mut self, command: Command) -> R<Data> {
            self.dispatched += 1;
            match command {
                Command::Unlink {} if self.blocked => Err(Error::UnlinkBlocked),
                Command::Unlink {} => Ok(Data::Closed {}),
                _ => Ok(Data::Done {}),
            }
        }
        fn before_response(&mut self) -> R<()> {
            Ok(())
        }
    }
    #[test]
    fn unlink_is_a_bare_command_that_closes_only_on_success() {
        for forged in [
            json!({"kind":"unlink","force":true}),
            json!({"kind":"unlink","path":"C:/Standalone.gpkg"}),
        ] {
            assert!(read_request(&mut Cursor::new(request(forged, 1))).is_err());
        }
        let mut input = request(json!({"kind":"unlink"}), 1);
        input.extend(request(json!({"kind":"status"}), 2));
        // Refused: the connection stays open and the next frame is served; the code is typed.
        let mut handler = UnlinkProbe {
            blocked: true,
            ..Default::default()
        };
        let mut output = Vec::new();
        serve(&mut Cursor::new(input.clone()), &mut output, &mut handler).unwrap();
        assert_eq!(handler.dispatched, 2);
        let size = u32::from_be_bytes(output[..4].try_into().unwrap()) as usize;
        let value: Value = serde_json::from_slice(&output[4..4 + size]).unwrap();
        assert_eq!(
            value["outcome"],
            json!({"status":"error","code":"unlink_blocked"})
        );
        // Accepted: the connection ends and the following frame is never dispatched.
        let mut handler = UnlinkProbe::default();
        let mut output = Vec::new();
        serve(&mut Cursor::new(input), &mut output, &mut handler).unwrap();
        assert_eq!(handler.dispatched, 1);
        let value: Value = serde_json::from_slice(&output[4..]).unwrap();
        assert_eq!(value["outcome"]["status"], "ok");
    }
    struct FailingWriter {
        calls: usize,
    }
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn broken_pipe_and_close_never_retry_or_dispatch_another_frame() {
        let input = request(json!({"kind":"status"}), 1);
        let mut handler = Probe::default();
        let mut writer = FailingWriter { calls: 0 };
        assert_eq!(
            serve(&mut Cursor::new(input), &mut writer, &mut handler),
            Err(PipeError::Output)
        );
        assert_eq!(handler.dispatched, 1);
        assert_eq!(writer.calls, 1);
        let mut input = request(json!({"kind":"close"}), 1);
        input.extend(request(json!({"kind":"status"}), 2));
        handler = Probe::default();
        serve(&mut Cursor::new(input), &mut Vec::new(), &mut handler).unwrap();
        assert_eq!(handler.dispatched, 1);
    }
}
