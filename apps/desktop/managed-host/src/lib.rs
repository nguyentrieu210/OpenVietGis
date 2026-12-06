//! Independent Desktop managed-host candidate. Native human auth and the
//! Desktop-only server profile share this coordinator and SQLCipher store.
//! A separate Windows process can resume an enrolled OS-protected workspace.
//! Production trust enrollment and the packaged Workbench adapter remain gated.
pub mod auth;
mod authority;
pub mod clock;
pub mod enrollment;
pub mod ipc;
#[cfg(target_os = "windows")]
pub mod platform;
pub mod session;
pub mod transport;
use ovg_managed_mobile::{
    connection::{ConnectionController, ConnectionStatus, LinkState, SyncMode, TickResult},
    lease::{Clock, Lease},
    store::Store,
    sync::{Commit, Delta, Feature, HistoricalFence, Receipt},
    Error as StoreError, Scope,
};
use serde_json::Value;
use std::path::Path;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;
const LIMIT: usize = 16 * 1024 * 1024;
const COMMIT_LIMIT: usize = 64 * 1024;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Locked,
    Offline,
    Conflict,
    Unknown,
    Reset,
    More,
    Storage,
    /// Explicit Unlink refused: queued, uncertain, conflict, awaiting-delta, historical or draft work remains.
    UnlinkBlocked,
}
impl From<StoreError> for Error {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Locked | StoreError::Scope => Self::Locked,
            StoreError::Reset => Self::Reset,
            StoreError::Conflict => Self::Conflict,
            StoreError::Unknown => Self::Unknown,
            StoreError::Invalid | StoreError::Limit => Self::Invalid,
            _ => Self::Storage,
        }
    }
}
type R<T> = Result<T, Error>;
pub enum Route {
    Session,
    Delta(i64),
    Receipt(String),
    HistoricalReceipt,
    HistoricalPrepare,
    Commit,
}
fn valid_operation(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
        && !s.starts_with("field-sync-")
}
impl Route {
    pub fn url(&self, scope: &Scope) -> R<Url> {
        scope.validate()?;
        let mut u = Url::parse(&scope.origin).map_err(|_| Error::Invalid)?;
        {
            let mut p = u.path_segments_mut().map_err(|_| Error::Invalid)?;
            p.clear().extend([
                "api",
                "v1",
                "desktop",
                "organizations",
                &scope.organization.to_string(),
                "projects",
                &scope.project.to_string(),
                "managed",
            ]);
            match self {
                Self::Session => {
                    p.extend(["sessions", &scope.session.to_string()]);
                }
                Self::Delta(c) => {
                    if *c < 0 {
                        return Err(Error::Invalid);
                    }
                    p.push("delta");
                }
                Self::Receipt(id) => {
                    if !valid_operation(id) {
                        return Err(Error::Invalid);
                    }
                    p.extend(["commits", id]);
                }
                Self::HistoricalReceipt => {
                    p.push("historical-receipts");
                }
                Self::HistoricalPrepare => {
                    p.push("historical-prepare");
                }
                Self::Commit => {
                    p.push("commits");
                }
            }
        }
        if let Self::Delta(c) = self {
            u.query_pairs_mut()
                .append_pair("session_id", &scope.session.to_string())
                .append_pair("cursor", &c.to_string())
                .append_pair("limit", "200");
        }
        Ok(u)
    }
    pub fn method(&self) -> &'static str {
        if matches!(
            self,
            Self::Commit | Self::HistoricalReceipt | Self::HistoricalPrepare
        ) {
            "POST"
        } else {
            "GET"
        }
    }
}
pub struct Response {
    pub status: u16,
    pub final_url: Url,
    pub content_type: String,
    pub bytes: Vec<u8>,
}
/// Contract: HTTPS, no redirects, no credential exposure, 30s absolute deadline,
/// bounded streamed response before allocation, no retries. Host provides only
/// dedicated human credentials with current scope, never cookies/service tokens.
/// Not a public renderer interface. Native HTTPS candidate in transport.rs.
pub trait HumanTransport {
    fn scope(&self) -> &Scope;
    fn request(&mut self, route: &Route, body: Option<&[u8]>) -> R<Response>;
    fn close(&mut self);
    /// A normal owner drop closes its connection; an observed authority failure
    /// invalidates every native view derived from the same credential generation.
    fn invalidate(&mut self) {
        self.close();
    }
    fn active(&self) -> bool {
        true
    }
}
/// Clock comes from the trusted native host, never from renderer IPC.
pub trait HostClock {
    fn now(&self) -> R<Clock>;
}
pub struct Coordinator<T: HumanTransport, C: HostClock> {
    store: Store,
    transport: T,
    clock: C,
    scope: Scope,
    epoch: i64,
    locked: bool,
    connection: ConnectionController,
}
impl<T: HumanTransport, C: HostClock> Coordinator<T, C> {
    pub fn open(
        path: &Path,
        key: Zeroizing<[u8; 32]>,
        lease: Lease,
        mut transport: T,
        clock: C,
        scope: Scope,
    ) -> R<Self> {
        scope.validate()?;
        let epoch = lease.claims().permission_epoch;
        if epoch < 1
            || !transport.active()
            || transport.scope() != &scope
            || lease.claims().scope != scope
        {
            transport.invalidate();
            return Err(Error::Locked);
        }
        let c = match clock.now() {
            Ok(value) => value,
            Err(_) => {
                transport.invalidate();
                return Err(Error::Locked);
            }
        };
        let store = match Store::open(path, key, scope.clone(), lease, &c) {
            Ok(value) => value,
            Err(error) => {
                let error: Error = error.into();
                if matches!(error, Error::Locked | Error::Reset) {
                    transport.invalidate();
                }
                return Err(error);
            }
        };
        let connection = ConnectionController::new(
            (scope.session.as_u128() as u64) ^ ((scope.session.as_u128() >> 64) as u64),
        );
        Ok(Self {
            store,
            transport,
            clock,
            scope,
            epoch,
            locked: false,
            connection,
        })
    }
    pub fn install_signed_snapshot(&mut self, bytes: &[u8]) -> R<()> {
        let c = self.checked_clock()?;
        let r = self.store.install_snapshot(&c, bytes);
        self.store_result(r)
    }
    fn store_result<V>(&mut self, r: Result<V, StoreError>) -> R<V> {
        match r {
            Ok(v) => Ok(v),
            Err(e) => {
                let e: Error = e.into();
                if matches!(e, Error::Locked | Error::Reset) {
                    self.lock()
                }
                Err(e)
            }
        }
    }
    pub fn operation_state(&mut self, id: &str) -> R<String> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.state(&c, id);
        self.store_result(r)
    }
    pub fn lock(&mut self) {
        if self.locked {
            return;
        }
        self.locked = true;
        self.store.revoke();
        self.transport.invalidate();
    }
    fn checked_clock(&mut self) -> R<Clock> {
        if self.locked || !self.transport.active() || self.transport.scope() != &self.scope {
            self.lock();
            return Err(Error::Locked);
        }
        match self.clock.now() {
            Ok(c) => Ok(c),
            Err(_) => {
                self.lock();
                Err(Error::Locked)
            }
        }
    }
    fn request(&mut self, route: Route, body: Option<&[u8]>) -> R<Response> {
        let c = self.checked_clock()?;
        let guard = self.store.cursor(&c);
        self.store_result(guard)?;
        if self.connection.manual_offline() {
            return Err(Error::Offline);
        }
        if matches!(&route, Route::Session) {
            self.connection.checking(c.monotonic_ms);
        }
        if body.is_some_and(|b| b.len() > LIMIT) {
            return Err(Error::Invalid);
        }
        let expected = route.url(&self.scope)?;
        let r = match self.transport.request(&route, body) {
            Ok(r) => r,
            Err(Error::Locked | Error::Reset) => {
                self.lock();
                return Err(Error::Locked);
            }
            Err(e) => {
                self.connection.observe_failure(if e == Error::Offline {
                    LinkState::Offline
                } else {
                    LinkState::ProtocolError
                });
                return Err(e);
            }
        };
        let c = self.checked_clock()?;
        let guard = self.store.cursor(&c);
        self.store_result(guard)?;
        // A 403 on a commit is a business rule refusing that intent; the session check decides authority.
        if r.final_url != expected
            || matches!(r.status, 300..=399 | 401 | 410)
            || r.status == 403 && !matches!(route, Route::Commit)
        {
            self.lock();
            return Err(Error::Locked);
        }
        if r.bytes.len() > LIMIT {
            self.connection.observe_failure(LinkState::ProtocolError);
            return Err(Error::Invalid);
        }
        if (200..300).contains(&r.status)
            && r.content_type.split(';').next().map(str::trim) != Some("application/json")
        {
            self.connection.observe_failure(LinkState::ProtocolError);
            return Err(Error::Invalid);
        }
        if r.status == 408 || r.status == 429 || r.status >= 500 {
            self.connection
                .observe_failure(LinkState::ServerUnavailable);
        }
        Ok(r)
    }
    fn preflight(&mut self, edit: bool, delete: bool) -> R<()> {
        let r = self.request(Route::Session, None)?;
        if r.status != 200 {
            if r.status == 404 {
                self.lock();
                return Err(Error::Locked);
            }
            if !matches!(r.status, 408 | 429 | 500..=599) {
                self.connection.observe_failure(LinkState::ProtocolError);
            }
            return Err(Error::Offline);
        }
        let v: Value = serde_json::from_slice(&r.bytes).map_err(|_| {
            self.connection.observe_failure(LinkState::ProtocolError);
            Error::Invalid
        })?;
        let id = |k: &str, x: Uuid| v[k].as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(x);
        if !id("id", self.scope.session)
            || !id("organization_id", self.scope.organization)
            || !id("project_id", self.scope.project)
            || !id("actor_id", self.scope.subject)
            || v["actor_type"] != "human"
            || v["mode"] != "managed"
            || v["state"] != "active"
            || v["revoked_at"] != Value::Null
            || v["permission_epoch"].as_i64() != Some(self.epoch)
            || v["capabilities"]["can_read"] != true
            || edit && v["capabilities"]["can_edit"] != true
            || delete && v["capabilities"]["can_delete"] != true
        {
            self.lock();
            return Err(Error::Locked);
        }
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        self.store_result(remaining)?;
        self.connection.verified(c.monotonic_ms);
        Ok(())
    }

    // Session-local connection controls. None of them grants authority, resets
    // an offline lease, performs network I/O or exposes a credential.
    pub(crate) fn connection_status(&mut self) -> R<ConnectionStatus> {
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        let remaining = self.store_result(remaining)?;
        Ok(self.connection.status(c.monotonic_ms, remaining))
    }

    pub(crate) fn set_offline(&mut self, offline: bool) -> R<ConnectionStatus> {
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        self.store_result(remaining)?;
        self.connection.set_offline(offline, c.monotonic_ms);
        self.connection_status()
    }

    pub(crate) fn configure_sync(
        &mut self,
        enabled: bool,
        allow_upload: bool,
    ) -> R<ConnectionStatus> {
        if !enabled && allow_upload {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        self.store_result(remaining)?;
        if enabled && self.connection.manual_offline() {
            return Err(Error::Offline);
        }
        if allow_upload && !self.edit_allowed()? {
            return Err(Error::Invalid);
        }
        let mode = match (enabled, allow_upload) {
            (false, _) => SyncMode::Manual,
            (true, false) => SyncMode::ReadOnly,
            (true, true) => SyncMode::Upload,
        };
        self.connection.configure(mode, c.monotonic_ms);
        self.connection_status()
    }

    pub(crate) fn sync_due(&mut self) -> R<Option<bool>> {
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        self.store_result(remaining)?;
        Ok(self.connection.due(c.monotonic_ms))
    }

    pub(crate) fn finish_sync_tick(&mut self, result: TickResult) -> R<ConnectionStatus> {
        let c = self.checked_clock()?;
        let remaining = self.store.lease_remaining_ms(&c);
        self.store_result(remaining)?;
        self.connection.finish_tick(c.monotonic_ms, result);
        self.connection_status()
    }

    pub fn pull(&mut self) -> R<bool> {
        let c = self.checked_clock()?;
        let r = self.store.cursor(&c);
        let start = self.store_result(r)?;
        self.preflight(false, false)?;
        let r = self.request(Route::Delta(start), None)?;
        if r.status != 200 {
            if !matches!(r.status, 408 | 429 | 500..=599) {
                self.connection.observe_failure(LinkState::ProtocolError);
            }
            return Err(Error::Offline);
        }
        let d: Delta = serde_json::from_slice(&r.bytes).map_err(|_| {
            self.connection.observe_failure(LinkState::ProtocolError);
            Error::Invalid
        })?;
        if d.reset_required || d.permission_epoch != self.epoch {
            self.lock();
            return Err(Error::Reset);
        }
        let c = self.checked_clock()?;
        if let Err(e) = self.store.apply_delta(&c, start, &r.bytes) {
            let e: Error = e.into();
            if matches!(e, Error::Reset | Error::Locked) {
                self.lock()
            } else if e == Error::Invalid {
                self.connection.observe_failure(LinkState::ProtocolError);
            }
            return Err(e);
        }
        Ok(d.has_more)
    }
    pub fn feature(&mut self, layer: Uuid, id: &str) -> R<Option<Feature>> {
        let c = self.checked_clock()?;
        let r = self.store.feature(&c, layer, id);
        self.store_result(r)
    }
    pub fn feature_page(
        &mut self,
        layer: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> R<Vec<Feature>> {
        let c = self.checked_clock()?;
        let r = self.store.feature_page(&c, layer, after, limit);
        self.store_result(r)
    }
    pub fn layer_pins(&mut self, layer: Uuid) -> R<Value> {
        let c = self.checked_clock()?;
        let r = self.store.layer_pins(&c, layer);
        self.store_result(r)
    }
    pub fn edit_allowed(&mut self) -> R<bool> {
        let c = self.checked_clock()?;
        let r = self.store.edit_allowed(&c);
        self.store_result(r)
    }
    pub fn lease_remaining_ms(&mut self) -> R<u64> {
        let c = self.checked_clock()?;
        let result = self.store.lease_remaining_ms(&c);
        self.store_result(result)
    }
    /// The renewal owner must check the original authority and a durable
    /// Workbench revision BEFORE consuming the one-shot refresh token. This
    /// is only a GET; unavailable network must not invalidate an offline lease.
    pub fn prepare_renewal(&mut self, expected: u64) -> R<()> {
        let revision = self.workbench_state()?.map_or(0, |r| r.revision);
        if revision != expected {
            return Err(Error::Conflict);
        }
        let edit = self.edit_allowed()?;
        self.preflight(edit, false)?;
        if self.workbench_state()?.map_or(0, |r| r.revision) != expected {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub fn recovery_page(&mut self, after: Option<&str>, limit: usize) -> R<Vec<Value>> {
        let c = self.checked_clock()?;
        let result = self.store.recovery_page(&c, after, limit);
        self.store_result(result)
    }
    pub fn recovery_inspect(&mut self, id: &str) -> R<Value> {
        let c = self.checked_clock()?;
        let result = self.store.recovery_inspect(&c, id);
        self.store_result(result)
    }
    pub fn workbench_state(&mut self) -> R<Option<ovg_managed_mobile::store::WorkbenchRecord>> {
        let c = self.checked_clock()?;
        let r = self.store.workbench_state(&c);
        self.store_result(r)
    }
    pub fn save_workbench_state(&mut self, expected: u64, body: &[u8], has_form: bool) -> R<u64> {
        let c = self.checked_clock()?;
        let r = self
            .store
            .save_workbench_state(&c, expected, body, has_form);
        self.store_result(r)
    }
    pub fn enqueue_workbench(&mut self, commit: &Commit, expected: u64, next: &[u8]) -> R<u64> {
        if commit.allow_deletes
            || commit.operations.len() != 1
            || serde_json::to_vec(commit)
                .map_err(|_| Error::Invalid)?
                .len()
                > COMMIT_LIMIT
            || commit.operations.iter().any(|v| v["op_type"] != "update")
        {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.enqueue_workbench(&c, commit, expected, next);
        self.store_result(r)
    }
    pub fn inspect_intent(&mut self, id: &str) -> R<Value> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.inspect_intent(&c, id);
        self.store_result(r)
    }
    /// Local-only inspection for the bound workspace. All network actions
    /// must still go through pull/send/recover and the host's identity checks.
    pub(crate) fn sync_plan(
        &mut self,
        sources: &[Uuid],
        allow_upload: bool,
    ) -> R<ovg_managed_mobile::sync::SyncPlan> {
        let c = self.checked_clock()?;
        let r = self.store.sync_plan(&c, sources, allow_upload);
        self.store_result(r)
    }

    /// Explicit user Unlink. Refuses while any local work is unresolved; otherwise revokes this managed view and
    /// its OS authority via lock(). Deletes nothing, performs no network I/O and never touches a Standalone store.
    pub(crate) fn unlink(&mut self, sources: &[Uuid]) -> R<()> {
        self.unlink_ready(sources)?;
        self.lock();
        Ok(())
    }
    /// The refusal check alone, so a durable host can revoke its OS generation only after it passes.
    pub(crate) fn unlink_ready(&mut self, sources: &[Uuid]) -> R<()> {
        if self.sync_plan(sources, false)?.progress.unlink_blocked() {
            return Err(Error::UnlinkBlocked);
        }
        Ok(())
    }

    pub fn outbox_status(&mut self, after: Option<&str>, limit: usize) -> R<Vec<Value>> {
        if after.is_some_and(|id| !valid_operation(id)) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.outbox_status(&c, after, limit);
        self.store_result(r)
    }
    pub fn discard(&mut self, id: &str) -> R<()> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.discard(&c, id);
        self.store_result(r)
    }
    pub fn replace_conflict(&mut self, id: &str, replacement: &Commit) -> R<()> {
        if !valid_operation(id)
            || replacement.allow_deletes
            || replacement.operations.len() > 16
            || serde_json::to_vec(replacement)
                .map_err(|_| Error::Invalid)?
                .len()
                > COMMIT_LIMIT
            || replacement
                .operations
                .iter()
                .any(|v| v["op_type"] == "delete")
        {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.replace_conflict(&c, id, replacement);
        self.store_result(r)
    }
    pub fn enqueue(&mut self, commit: &Commit) -> R<()> {
        // Deletes remain disabled in this first profile, including offline queueing.
        if commit.allow_deletes
            || commit.operations.len() > 16
            || serde_json::to_vec(commit)
                .map_err(|_| Error::Invalid)?
                .len()
                > COMMIT_LIMIT
            || commit.operations.iter().any(|v| v["op_type"] == "delete")
        {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let r = self.store.enqueue(&c, commit);
        self.store_result(r)
    }
    pub fn send(&mut self, id: &str) -> R<()> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        if self.operation_state(id)? != "queued" {
            return Err(Error::Unknown);
        }
        // Recheck current server rights + pull current epoch before any new upload.
        self.preflight(true, false)?;
        if self.pull()? {
            return Err(Error::More);
        }
        if self.operation_state(id)? != "queued" {
            return Err(Error::Conflict);
        }
        let c = self.checked_clock()?;
        let r = self.store.begin_send(&c, id);
        let body = self.store_result(r)?;
        self.deliver(id, &body, true)
    }
    /// Explicit user retry of an uncertain intent: the exact stored bytes under the same operation ID, which the
    /// server replays instead of applying twice. Never automatic: a missing receipt alone does not authorize it.
    pub fn resend(&mut self, id: &str) -> R<()> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        if self.operation_state(id)? != "unknown" {
            return Err(Error::Conflict);
        }
        self.preflight(true, false)?;
        let c = self.checked_clock()?;
        let r = self.store.begin_resend(&c, id);
        let body = self.store_result(r)?;
        self.deliver(id, &body, false)
    }
    /// Post durable `sending` bytes once and record the outcome. `first` is false for a resend, whose earlier
    /// attempt may have landed.
    fn deliver(&mut self, id: &str, body: &[u8], first: bool) -> R<()> {
        let r = self.request(Route::Commit, Some(body));
        let c = self.checked_clock()?;
        match r {
            Ok(r) if r.status == 201 || r.status == 200 => {
                let receipt = serde_json::from_slice::<Receipt>(&r.bytes);
                match receipt {
                    Ok(receipt) if receipt.operation_id == id => {
                        if self.store.receipt(&c, &receipt).is_ok() {
                            return Ok(());
                        }
                    }
                    _ => {}
                }
                self.store.unknown(&c, id)?;
                Err(Error::Unknown)
            }
            // The server looks up a replay before checking the base, so a landed intent never comes back 409/422.
            Ok(r) if r.status == 409 || r.status == 422 => {
                self.store.conflict(&c, id)?;
                Err(Error::Conflict)
            }
            // Refused and rolled back. Only a session that still holds edit rights proves a rule (read-only source,
            // GIS scope) refused a first attempt. A lost session or edit right locks the view and leaves the intent
            // `sending`, which reopens as unknown; an unverifiable session or a resend (possibly refused before the
            // replay lookup) stays unknown.
            Ok(r) if r.status == 403 => {
                let verified = self.preflight(true, false);
                let c = self.checked_clock()?;
                if first && verified.is_ok() {
                    self.store.conflict(&c, id)?;
                    return Err(Error::Conflict);
                }
                self.store.unknown(&c, id)?;
                Err(Error::Unknown)
            }
            _ => {
                self.store.unknown(&c, id)?;
                Err(Error::Unknown)
            }
        }
    }
    pub fn reconcile_historical(&mut self, id: &str) -> R<()> {
        if !ovg_desktop_managed_bridge::historical_operation(id) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let body = self.store.historical_request(&c, id);
        let body = self.store_result(body)?;
        let archived: Commit = serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
        if archived.session_id == self.scope.session
            || archived.operation_id != id
            || archived.allow_deletes
            || archived.operations.len() > 16
            || body.len() > COMMIT_LIMIT
        {
            return Err(Error::Invalid);
        }
        self.preflight(false, false)?;
        // Never call the changeset mutation endpoint with historical bytes.
        // Missing, mismatched or unavailable evidence leaves archive intact.
        let response = self.request(Route::HistoricalReceipt, Some(&body))?;
        if response.status != 200 {
            return Err(Error::Unknown);
        }
        let receipt: Receipt =
            serde_json::from_slice(&response.bytes).map_err(|_| Error::Unknown)?;
        if receipt.operation_id != id {
            return Err(Error::Unknown);
        }
        let c = self.checked_clock()?;
        let result = self.store.historical_receipt(&c, &receipt);
        self.store_result(result)
    }
    /// User-authorized retirement of the previous managed session. A valid
    /// not_applied proof is not a new upload or a changeset acknowledgement.
    pub fn prepare_historical(&mut self, id: &str) -> R<()> {
        if !ovg_desktop_managed_bridge::historical_operation(id) {
            return Err(Error::Invalid);
        }
        let c = self.checked_clock()?;
        let result = self.store.historical_request(&c, id);
        let body = self.store_result(result)?;
        let archived: Commit = serde_json::from_slice(&body).map_err(|_| Error::Invalid)?;
        if archived.operation_id != id
            || archived.session_id == self.scope.session
            || archived.allow_deletes
            || archived.operations.len() > 16
            || body.len() > COMMIT_LIMIT
        {
            return Err(Error::Invalid);
        }
        self.preflight(true, false)?;
        let response = self.request(Route::HistoricalPrepare, Some(&body))?;
        if response.status != 200 {
            return Err(Error::Unknown);
        }
        let value: Value = serde_json::from_slice(&response.bytes).map_err(|_| Error::Unknown)?;
        let c = self.checked_clock()?;
        let result = match value["status"].as_str() {
            Some("accepted") => {
                let receipt: Receipt = serde_json::from_value(value).map_err(|_| Error::Unknown)?;
                if receipt.operation_id != id {
                    return Err(Error::Unknown);
                }
                self.store.historical_receipt(&c, &receipt)
            }
            Some("not_applied") => {
                let proof: HistoricalFence =
                    serde_json::from_value(value).map_err(|_| Error::Unknown)?;
                if proof.operation_id != id {
                    return Err(Error::Unknown);
                }
                self.store.historical_fence(&c, &proof)
            }
            _ => return Err(Error::Unknown),
        };
        self.store_result(result)
    }
    pub fn recovery_draft(&mut self) -> R<ovg_managed_mobile::store::RecoveryDraftRecord> {
        let c = self.checked_clock()?;
        let result = self.store.recovery_draft(&c);
        self.store_result(result)
    }
    pub fn save_recovery_draft(&mut self, expected: u64, id: &str, body: &[u8]) -> R<u64> {
        let c = self.checked_clock()?;
        let result = self.store.save_recovery_draft(&c, expected, id, body);
        self.store_result(result)
    }
    pub fn discard_recovery_draft(&mut self, expected: u64) -> R<u64> {
        let c = self.checked_clock()?;
        let result = self.store.discard_recovery_draft(&c, expected);
        self.store_result(result)
    }
    pub fn submit_recovery_draft(
        &mut self,
        id: &str,
        replacement: &Commit,
        expected: u64,
    ) -> R<u64> {
        self.check_historical_replacement(id, replacement)?;
        let c = self.checked_clock()?;
        let result = self
            .store
            .submit_recovery_draft(&c, id, replacement, expected);
        self.store_result(result)
    }
    fn check_historical_replacement(&mut self, id: &str, replacement: &Commit) -> R<()> {
        if !ovg_desktop_managed_bridge::historical_operation(id)
            || replacement.allow_deletes
            || replacement.operations.len() > 16
            || serde_json::to_vec(replacement)
                .map_err(|_| Error::Invalid)?
                .len()
                > COMMIT_LIMIT
            || replacement
                .operations
                .iter()
                .any(|op| op["op_type"] == "delete")
        {
            return Err(Error::Invalid);
        }
        // A user-reviewed revision must still match after pulling live data.
        self.preflight(true, false)?;
        if self.pull()? {
            return Err(Error::More);
        }
        Ok(())
    }
    pub fn replace_historical(&mut self, id: &str, replacement: &Commit) -> R<()> {
        self.check_historical_replacement(id, replacement)?;
        let c = self.checked_clock()?;
        let result = self.store.replace_historical(&c, id, replacement);
        self.store_result(result)
    }
    pub fn recover(&mut self, id: &str) -> R<()> {
        if !valid_operation(id) {
            return Err(Error::Invalid);
        }
        let state = self.operation_state(id)?;
        if state != "unknown" && state != "acknowledged" {
            return Err(Error::Conflict);
        }
        if self.pull()? {
            return Err(Error::More);
        }
        let r = self.request(Route::Receipt(id.into()), None)?;
        // A missing or ambiguous receipt is NOT permission to resend.
        if r.status != 200 {
            return Err(Error::Unknown);
        }
        let receipt: Receipt = serde_json::from_slice(&r.bytes).map_err(|_| Error::Unknown)?;
        if receipt.operation_id != id {
            return Err(Error::Unknown);
        }
        let c = self.checked_clock()?;
        let r = self.store.receipt(&c, &receipt);
        self.store_result(r)
    }
}
impl<T: HumanTransport, C: HostClock> Drop for Coordinator<T, C> {
    fn drop(&mut self) {
        if !self.locked {
            self.locked = true;
            self.store.revoke();
            self.transport.close();
        }
    }
}
