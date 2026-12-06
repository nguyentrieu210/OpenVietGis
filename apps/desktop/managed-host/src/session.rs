//! Trusted native Desktop session and signed bootstrap. No production trust
//! roots or browser launcher are enabled. Windows vault recovery is native-only.
#[cfg(target_os = "windows")]
pub mod vault;
use crate::{
    auth::{checked_origin, opaque, Exchange, CLIENT_ID},
    authority::Authority,
    transport::{agent, authorization, json_request, NativeHttps},
    Coordinator, Error, HostClock, LIMIT, R,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use ovg_managed_mobile::{
    lease::{Claims, Clock, Lease},
    sync::Bootstrap,
    Scope,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};
use ureq::Agent;
use url::Url;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const AUTH_LIMIT: usize = 16 * 1024;
const SNAPSHOT_LIMIT: usize = 10 * 1024 * 1024;

/// Maximum server-side revoke attempts after a local Unlink.
pub const REVOKE_ATTEMPTS: u8 = 5;
/// Server-side revoke of a session that was just unlinked locally. In memory only: the credential is never
/// persisted, logged or printed, so a lost process simply lets the session expire. It is held zeroizing and a
/// sensitive bearer header is rebuilt for each attempt (an HTTP header value cannot be wiped in place; it only lives
/// for that request, like every other request in this crate).
/// shortcut: no durable retry queue, because retrying needs the credential and persisting it would store a secret.
pub struct PendingRevoke {
    url: Url,
    token: Option<RevokeCredential>,
    agent: Agent,
    attempts: u8,
}
impl PendingRevoke {
    /// True when finished: confirmed, session already gone (401/403/404/410), a definitive refusal, or attempts used
    /// up. Offline, 408, 429 and 5xx are retried. The credential is dropped as soon as it is finished.
    pub fn attempt_with(
        &mut self,
        send: impl FnOnce(&Url, Option<&ureq::http::HeaderValue>, &[u8]) -> R<u16>,
    ) -> bool {
        let Some(token) = self.token.as_ref() else {
            return true;
        };
        self.attempts += 1;
        let done = match token.parts() {
            Ok((auth, body)) => !matches!(
                send(&self.url, auth.as_ref(), body),
                Err(_) | Ok(408 | 429 | 500..=599)
            ),
            Err(_) => true, // A malformed credential can never succeed.
        };
        if done || self.attempts >= REVOKE_ATTEMPTS {
            self.token = None; // Zeroizing drop wipes the bearer.
            return true;
        }
        false
    }
    pub fn pending(&self) -> bool {
        self.token.is_some()
    }
    /// Bounded loop with 1, 2, 4, 8 s waits between attempts (at most 15 s in total).
    pub fn run_with(
        &mut self,
        mut send: impl FnMut(&Url, Option<&ureq::http::HeaderValue>, &[u8]) -> R<u16>,
        mut wait: impl FnMut(Duration),
    ) {
        while !self.attempt_with(&mut send) {
            wait(Duration::from_secs(1u64 << (self.attempts - 1).min(3)));
        }
    }
    pub fn run(&mut self, wait: impl FnMut(Duration)) {
        let agent = self.agent.clone();
        self.run_with(
            |url, auth, body| {
                json_request(&agent, url.clone(), auth.cloned(), Some(body), AUTH_LIMIT)
                    .map(|r| r.status)
            },
            wait,
        );
    }
}

/// What ends the server session: the refresh token alone (body, no Authorization), or a live access token when no
/// refresh token is held. The revoke endpoint accepts both.
enum RevokeCredential {
    Bearer(Zeroizing<String>),
    Refresh(Zeroizing<Vec<u8>>),
}
impl RevokeCredential {
    fn parts(&self) -> R<(Option<ureq::http::HeaderValue>, &[u8])> {
        match self {
            Self::Bearer(token) => Ok((Some(authorization(token)?), b"{}")),
            Self::Refresh(body) => Ok((None, body)),
        }
    }
}

/// Identity obtained only from the authenticated, fixed Desktop exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub origin: String,
    pub subject: Uuid,
    pub device: Uuid,
    pub session: Uuid,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    token_type: String,
    expires_in: u64,
    iss: String,
    aud: String,
    sub: Uuid,
    session_id: Uuid,
    device_id: Uuid,
}
impl Drop for TokenReply {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}
pub struct NativeSession {
    identity: Identity,
    access: Option<Zeroizing<String>>,
    refresh: Option<Zeroizing<String>>,
    started: Instant,
    lifetime: Duration,
    initial_wall: i64,
    last_wall: i64,
    agent: Agent,
    authority: Authority,
}
#[derive(Serialize)]
struct ExchangeBody<'a> {
    client_id: &'a str,
    code: &'a str,
    redirect_uri: &'a str,
    code_verifier: &'a str,
}
#[derive(Serialize)]
struct RefreshBody<'a> {
    client_id: &'a str,
    refresh_token: &'a str,
}
impl NativeSession {
    pub fn exchange(exchange: Exchange) -> R<Self> {
        Self::exchange_using(exchange, crate::transport::deployment_agent()?)
    }
    fn exchange_using(exchange: Exchange, agent: Agent) -> R<Self> {
        let started = Instant::now();
        let wall = crate::clock::wall()?;
        let origin = exchange.origin.origin().ascii_serialization();
        let redirect = format!("{origin}/desktop/callback");
        let body = Zeroizing::new(
            serde_json::to_vec(&ExchangeBody {
                client_id: CLIENT_ID,
                code: &exchange.code,
                redirect_uri: &redirect,
                code_verifier: &exchange.verifier,
            })
            .map_err(|_| Error::Invalid)?,
        );
        let url = exchange
            .origin
            .join("/api/v1/desktop/auth/exchange")
            .map_err(|_| Error::Invalid)?;
        let response = json_request(&agent, url, None, Some(&body), AUTH_LIMIT)?;
        if response.status != 200 {
            return Err(if matches!(response.status, 300..=399 | 401 | 403 | 410) {
                Error::Locked
            } else {
                Error::Offline
            });
        }
        Self::from_reply(
            Zeroizing::new(response.bytes),
            &origin,
            exchange.device,
            None,
            agent,
            started,
            wall,
        )
    }
    fn from_reply(
        bytes: Zeroizing<Vec<u8>>,
        origin: &str,
        device: Uuid,
        previous: Option<&Identity>,
        agent: Agent,
        started: Instant,
        wall: i64,
    ) -> R<Self> {
        let mut reply: TokenReply = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        let identity = Identity {
            origin: origin.into(),
            subject: reply.sub,
            device: reply.device_id,
            session: reply.session_id,
        };
        if reply.iss != origin
            || reply.aud != CLIENT_ID
            || reply.token_type != "Bearer"
            || reply.device_id != device
            || reply.sub.is_nil()
            || reply.session_id.is_nil()
            || !(1..=600).contains(&reply.expires_in)
            || !opaque(&reply.access_token, "ovg_ma_")
            || !opaque(&reply.refresh_token, "ovg_mr_")
            || previous.is_some_and(|p| p != &identity)
        {
            return Err(Error::Locked);
        }
        let mut session = Self {
            identity,
            access: Some(Zeroizing::new(std::mem::take(&mut reply.access_token))),
            refresh: Some(Zeroizing::new(std::mem::take(&mut reply.refresh_token))),
            started,
            lifetime: Duration::from_secs(reply.expires_in),
            initial_wall: wall,
            last_wall: wall,
            agent,
            authority: Authority::default(),
        };
        session.remaining()?;
        Ok(session)
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    pub fn close(&mut self) {
        self.authority.invalidate();
        self.access.take();
        self.refresh.take();
    }
    fn checked_wall(&mut self) -> R<i64> {
        let current = match crate::clock::wall() {
            Ok(value) => value,
            Err(_) => {
                self.close();
                return Err(Error::Locked);
            }
        };
        if current < self.last_wall {
            self.close();
            return Err(Error::Locked);
        }
        self.last_wall = current;
        Ok(current)
    }
    fn remaining(&mut self) -> R<Duration> {
        if !self.authority.active() {
            self.access.take();
            return Err(Error::Locked);
        }
        let current = self.checked_wall()?;
        let wall_elapsed = u64::try_from(
            current
                .checked_sub(self.initial_wall)
                .ok_or(Error::Locked)?,
        )
        .map_err(|_| Error::Locked)?;
        let elapsed = self
            .started
            .elapsed()
            .max(Duration::from_millis(wall_elapsed));
        if self.access.is_none() || elapsed >= self.lifetime {
            self.authority.invalidate();
            self.access.take();
            return Err(Error::Locked);
        }
        Ok(self.lifetime - elapsed)
    }
    fn header(&mut self) -> R<ureq::http::HeaderValue> {
        self.remaining()?;
        authorization(self.access.as_ref().ok_or(Error::Locked)?)
    }
    /// Consume the old refresh before sending. An uncertain rotation clears
    /// this session and requires authentication; it never retries stale bytes.
    /// Existing transports/packages are invalidated; a successful rotation must
    /// acquire a fresh signed bootstrap before opening another managed view.
    pub fn refresh(&mut self) -> R<()> {
        let wall = self.checked_wall()?;
        let old = self.refresh.take().ok_or(Error::Locked)?;
        let previous_access = self.access.take();
        // Persist invalidation before the one-shot rotation can reach the server.
        self.authority.invalidate_checked()?;
        let started = Instant::now();
        let body = Zeroizing::new(
            serde_json::to_vec(&RefreshBody {
                client_id: CLIENT_ID,
                refresh_token: &old,
            })
            .map_err(|_| Error::Invalid)?,
        );
        let url = self.auth_url("refresh")?;
        let response = json_request(&self.agent, url, None, Some(&body), AUTH_LIMIT)?;
        if response.status != 200 {
            return Err(Error::Locked);
        }
        let next = Self::from_reply(
            Zeroizing::new(response.bytes),
            &self.identity.origin,
            self.identity.device,
            Some(&self.identity),
            self.agent.clone(),
            started,
            wall,
        )?;
        // Rotation must actually replace the consumed token pair. Reject
        // an unchanged or malformed server response without reviving it.
        if next
            .refresh
            .as_ref()
            .is_none_or(|token| token.as_str() == old.as_str())
            || previous_access.as_ref().is_some_and(|old_access| {
                next.access
                    .as_ref()
                    .is_some_and(|token| token.as_str() == old_access.as_str())
            })
        {
            return Err(Error::Locked);
        }
        *self = next;
        Ok(())
    }
    /// Captured before local invalidation. The refresh token ends the session even after the access token expired
    /// or a stolen copy of the refresh token rotated it away (the server answers 401 to that bearer, which would
    /// count as done); the bearer is used only when no refresh token is held.
    fn revoke_credential(&mut self) -> R<RevokeCredential> {
        if let Some(refresh) = self.refresh.as_ref() {
            return serde_json::to_vec(&RefreshBody {
                client_id: CLIENT_ID,
                refresh_token: refresh,
            })
            .map(|body| RevokeCredential::Refresh(Zeroizing::new(body)))
            .map_err(|_| Error::Invalid);
        }
        self.header()?;
        let access = self.access.as_ref().ok_or(Error::Locked)?;
        Ok(RevokeCredential::Bearer(Zeroizing::new(access.to_string())))
    }
    pub fn revoke(&mut self) -> R<()> {
        let credential = self.revoke_credential();
        let url = self.auth_url("revoke")?;
        let invalidated = self.authority.invalidate_checked();
        self.access.take();
        self.refresh.take();
        invalidated?;
        let credential = credential?;
        let (auth, body) = credential.parts()?;
        let response = json_request(&self.agent, url, auth, Some(body), AUTH_LIMIT)?;
        if response.status == 200 {
            Ok(())
        } else {
            Err(Error::Locked)
        }
    }
    /// Explicit Unlink: capture the server credential for one final revoke, then invalidate and drop every local
    /// token exactly like `revoke`, but without any network I/O here. The caller retries the returned value in memory.
    pub fn begin_revoke(&mut self) -> R<PendingRevoke> {
        let token = self.revoke_credential()?;
        let url = self.auth_url("revoke")?;
        let invalidated = self.authority.invalidate_checked();
        self.access.take();
        self.refresh.take();
        invalidated?;
        Ok(PendingRevoke {
            url,
            token: Some(token),
            agent: self.agent.clone(),
            attempts: 0,
        })
    }
    fn auth_url(&self, operation: &str) -> R<Url> {
        if !matches!(operation, "refresh" | "revoke") {
            return Err(Error::Invalid);
        }
        checked_origin(&self.identity.origin)
            .map_err(|_| Error::Invalid)?
            .join(&format!("/api/v1/desktop/auth/{operation}"))
            .map_err(|_| Error::Invalid)
    }
    pub fn scope(&self, organization: Uuid, project: Uuid) -> R<Scope> {
        if organization.is_nil() || project.is_nil() {
            return Err(Error::Invalid);
        }
        let scope = Scope {
            origin: self.identity.origin.clone(),
            issuer: self.identity.origin.clone(),
            subject: self.identity.subject,
            device: self.identity.device,
            organization,
            project,
            session: managed_id(&self.identity, organization, project),
        };
        scope.validate()?;
        Ok(scope)
    }
    pub fn transport(&mut self, scope: &Scope) -> R<NativeHttps> {
        if self.scope(scope.organization, scope.project)? != *scope {
            return Err(Error::Locked);
        }
        let lifetime = self.remaining()?;
        NativeHttps::with_agent(
            scope.clone(),
            self.access.as_ref().ok_or(Error::Locked)?.clone(),
            lifetime,
            self.agent.clone(),
            self.authority.clone(),
        )
    }
    /// The caller represents an explicit consent action in the native host.
    pub fn bootstrap<C: HostClock>(
        &mut self,
        organization: Uuid,
        project: Uuid,
        layers: &[Uuid],
        request_edit: bool,
        trust: &ServerTrust,
        clock: &C,
    ) -> R<VerifiedPackage> {
        let requested: BTreeSet<_> = layers.iter().copied().collect();
        if !(1..=8).contains(&layers.len())
            || requested.len() != layers.len()
            || requested.contains(&Uuid::nil())
            || trust.origin != self.identity.origin
        {
            return Err(Error::Invalid);
        }
        let scope = self.scope(organization, project)?;
        let challenge = Uuid::new_v4().simple().to_string();
        let body = serde_json::to_vec(&serde_json::json!({
            "layers":layers, "challenge":challenge, "consent":true, "request_edit":request_edit,
            "device_label":"OpenVietGIS Desktop", "client_version":"0.1.0",
        }))
        .map_err(|_| Error::Invalid)?;
        // Anchor before the request. Never re-anchor an old signed lease after
        // a storage reopen, otherwise its validity could be extended.
        let anchor = match clock.now() {
            Ok(value) => value,
            Err(_) => {
                self.close();
                return Err(Error::Locked);
            }
        };
        let auth = self.header()?;
        let url = checked_origin(&self.identity.origin)
            .map_err(|_| Error::Invalid)?
            .join(&format!(
                "/api/v1/desktop/organizations/{organization}/projects/{project}/managed/bootstrap"
            ))
            .map_err(|_| Error::Invalid)?;
        let response = json_request(&self.agent, url, Some(auth), Some(&body), LIMIT)?;
        if matches!(response.status, 300..=399 | 401 | 403 | 410) {
            self.close();
            return Err(Error::Locked);
        }
        if response.status != 200 && response.status != 201 {
            return Err(Error::Offline);
        }
        self.remaining()?;
        let mut verified = match VerifiedPackage::verify(
            Zeroizing::new(response.bytes),
            scope,
            &requested,
            request_edit,
            &challenge,
            trust,
            anchor,
        ) {
            Ok(value) => value,
            Err(error) => {
                if matches!(error, Error::Locked | Error::Reset) {
                    self.close();
                }
                return Err(error);
            }
        };
        verified.authority = self.authority.clone();
        let now = match clock.now() {
            Ok(value) => value,
            Err(_) => {
                self.close();
                return Err(Error::Locked);
            }
        };
        if verified
            .lease()?
            .check(
                &now,
                &verified.scope,
                verified.epoch,
                ovg_managed_mobile::lease::Action::from(request_edit),
            )
            .is_err()
        {
            self.close();
            return Err(Error::Locked);
        }
        Ok(verified)
    }
}
impl Drop for NativeSession {
    fn drop(&mut self) {
        if self.authority.is_durable() {
            // Closing a process clears RAM. Explicit close/revoke/refresh and
            // observed denial invalidate the OS record, including old backups.
            self.access.take();
            self.refresh.take();
        } else {
            self.close();
        }
    }
}

/// Versioned derivation mirrored by the server, independent of public labels.
fn managed_id(identity: &Identity, organization: Uuid, project: Uuid) -> Uuid {
    let mut hash = Sha256::new();
    hash.update(b"ovg-desktop-managed-session-v1\0");
    hash.update(b"openvietgis-desktop\0");
    hash.update((identity.origin.len() as u32).to_be_bytes());
    hash.update(identity.origin.as_bytes());
    for id in [
        identity.session,
        identity.device,
        identity.subject,
        organization,
        project,
    ] {
        hash.update(id.as_bytes());
    }
    let digest = hash.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}
pub fn operation_id(scope: &Scope) -> String {
    format!("desktop-{}-{}", scope.session, Uuid::new_v4())
}

/// Provisioned by an independently trusted native deployment, never accepted
/// from the bootstrap response, a WebView, plugin or arbitrary URL.
#[derive(Clone)]
pub struct ServerTrust {
    origin: String,
    key_id: String,
    key: VerifyingKey,
}
impl ServerTrust {
    pub fn new(origin: &str, key_id: &str, public_key: [u8; 32]) -> R<Self> {
        checked_origin(origin).map_err(|_| Error::Invalid)?;
        if key_id.is_empty() || key_id.len() > 128 || key_id.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        let key = VerifyingKey::from_bytes(&public_key).map_err(|_| Error::Invalid)?;
        if key.is_weak() {
            return Err(Error::Invalid);
        }
        Ok(Self {
            origin: origin.into(),
            key_id: key_id.into(),
            key,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    profile: String,
    scope: Scope,
    session: Value,
    lease: String,
    signature: String,
    challenge_signature: String,
    package: String,
    server_ms: i64,
}
pub struct VerifiedPackage {
    scope: Scope,
    epoch: i64,
    payload: Zeroizing<Vec<u8>>,
    signature: [u8; 64],
    key: VerifyingKey,
    key_id: String,
    anchor: Clock,
    server_ms: i64,
    snapshot: Zeroizing<Vec<u8>>,
    authority: Authority,
}
impl VerifiedPackage {
    fn verify(
        bytes: Zeroizing<Vec<u8>>,
        scope: Scope,
        layers: &BTreeSet<Uuid>,
        request_edit: bool,
        challenge: &str,
        trust: &ServerTrust,
        anchor: Clock,
    ) -> R<Self> {
        let envelope: Envelope = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        if envelope.profile != "desktop_managed_v1"
            || envelope.scope != scope
            || trust.origin != scope.origin
            || scope.issuer != scope.origin
            || envelope.lease.len() > 12 * 1024
            || envelope.package.len() > 14 * 1024 * 1024
        {
            return Err(Error::Locked);
        }
        let payload = Zeroizing::new(
            STANDARD
                .decode(&envelope.lease)
                .map_err(|_| Error::Invalid)?,
        );
        let signature: [u8; 64] = STANDARD
            .decode(&envelope.signature)
            .map_err(|_| Error::Invalid)?
            .try_into()
            .map_err(|_| Error::Invalid)?;
        let proof_signature: [u8; 64] = STANDARD
            .decode(&envelope.challenge_signature)
            .map_err(|_| Error::Invalid)?
            .try_into()
            .map_err(|_| Error::Invalid)?;
        let proof = format!(
            "ovg-desktop-offline-v1:{challenge}:{:x}",
            Sha256::digest(&*payload)
        );
        trust
            .key
            .verify_strict(proof.as_bytes(), &Signature::from_bytes(&proof_signature))
            .map_err(|_| Error::Locked)?;
        let lease = Lease::verify(
            &payload,
            &signature,
            &trust.key,
            &trust.key_id,
            &scope,
            envelope.server_ms,
            anchor.clone(),
        )?;
        let claims: &Claims = lease.claims();
        if claims.issued_ms != envelope.server_ms
            || claims
                .expires_ms
                .checked_sub(claims.issued_ms)
                .is_none_or(|n| n > 300_000)
            || claims.can_edit != request_edit
        {
            return Err(Error::Locked);
        }
        let wire = &envelope.session;
        let id = |name: &str, value: Uuid| {
            wire[name].as_str().and_then(|v| Uuid::parse_str(v).ok()) == Some(value)
        };
        if !id("id", scope.session)
            || !id("organization_id", scope.organization)
            || !id("project_id", scope.project)
            || !id("actor_id", scope.subject)
            || wire["actor_type"] != "human"
            || wire["mode"] != "managed"
            || wire["state"] != "active"
            || wire["revoked_at"] != Value::Null
            || wire["permission_epoch"].as_i64() != Some(claims.permission_epoch)
            || wire["capabilities"]["can_read"] != true
            || request_edit && wire["capabilities"]["can_edit"] != true
        {
            return Err(Error::Locked);
        }
        let snapshot = Zeroizing::new(
            STANDARD
                .decode(&envelope.package)
                .map_err(|_| Error::Invalid)?,
        );
        if snapshot.len() > SNAPSHOT_LIMIT
            || format!("{:x}", Sha256::digest(&*snapshot)) != claims.package_digest
        {
            return Err(Error::Locked);
        }
        let pages: Vec<Bootstrap> =
            serde_json::from_slice(&snapshot).map_err(|_| Error::Invalid)?;
        let actual: BTreeSet<_> = pages.iter().map(|p| p.layer_id).collect();
        if &actual != layers
            || pages.len() != actual.len()
            || pages.iter().map(|p| p.features.len()).sum::<usize>() > 5000
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            scope,
            epoch: claims.permission_epoch,
            payload,
            signature,
            key: trust.key,
            key_id: trust.key_id.clone(),
            anchor,
            server_ms: envelope.server_ms,
            snapshot,
            authority: Authority::default(),
        })
    }
    fn lease(&self) -> R<Lease> {
        if !self.authority.active() {
            return Err(Error::Locked);
        }
        Ok(Lease::verify(
            &self.payload,
            &self.signature,
            &self.key,
            &self.key_id,
            &self.scope,
            self.server_ms,
            self.anchor.clone(),
        )?)
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn snapshot(&self) -> R<&[u8]> {
        if !self.authority.active() {
            return Err(Error::Locked);
        }
        Ok(&self.snapshot)
    }
    /// Reopening requires the SAME trusted clock anchor and live native session.
    /// This is deliberately not an OS-restart/offline credential recovery API.
    pub fn open<C: HostClock>(
        &self,
        path: &Path,
        key: Zeroizing<[u8; 32]>,
        session: &mut NativeSession,
        clock: C,
    ) -> R<Coordinator<NativeHttps, C>> {
        if !self.authority.active() {
            return Err(Error::Locked);
        }
        let transport = session.transport(&self.scope)?;
        Coordinator::open(
            path,
            key,
            self.lease()?,
            transport,
            clock,
            self.scope.clone(),
        )
    }
}

#[cfg(test)]
#[path = "session_security_tests.rs"]
mod security_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "real_server.rs"]
mod real_server;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    fn reply() -> Value {
        serde_json::json!({
            "access_token":format!("ovg_ma_{}",URL_SAFE_NO_PAD.encode([1;32])),
            "refresh_token":format!("ovg_mr_{}",URL_SAFE_NO_PAD.encode([2;32])),
            "token_type":"Bearer","expires_in":600,"iss":"https://gis.example.invalid",
            "aud":CLIENT_ID,"sub":Uuid::new_v4(),"session_id":Uuid::new_v4(),"device_id":Uuid::new_v4(),
        })
    }
    #[test]
    fn unlink_revoke_is_bounded_retried_offline_and_drops_the_credential() {
        let value = reply();
        let device = serde_json::from_value(value["device_id"].clone()).unwrap();
        let mut session = NativeSession::from_reply(
            Zeroizing::new(serde_json::to_vec(&value).unwrap()),
            "https://gis.example.invalid",
            device,
            None,
            agent(),
            Instant::now(),
            crate::clock::wall().unwrap(),
        )
        .unwrap();
        let mut pending = session.begin_revoke().unwrap();
        // Local tokens are gone immediately, with no network I/O having happened.
        assert!(matches!(session.header(), Err(Error::Locked)));
        let seen = std::cell::RefCell::new(Vec::new());
        let waits = std::cell::RefCell::new(Vec::new());
        // Offline twice, then a 503, then the server confirms.
        let mut script =
            vec![Err(Error::Offline), Err(Error::Offline), Ok(503), Ok(200)].into_iter();
        pending.run_with(
            |url, auth, body| {
                assert!(auth.is_none(), "the refresh token alone revokes");
                let body: Value = serde_json::from_slice(body).unwrap();
                assert_eq!(body["refresh_token"], value["refresh_token"]);
                seen.borrow_mut().push(url.path().to_owned());
                script.next().unwrap()
            },
            |d| waits.borrow_mut().push(d.as_secs()),
        );
        assert_eq!(*seen.borrow(), vec!["/api/v1/desktop/auth/revoke"; 4]);
        assert_eq!(*waits.borrow(), vec![1, 2, 4]);
        // Finished: the credential is dropped and nothing more is sent.
        assert!(pending.attempt_with(|_, _, _| panic!("no further request")));
    }
    #[test]
    fn revoke_prefers_the_refresh_token_and_falls_back_to_a_live_bearer() {
        let value = reply();
        let device = serde_json::from_value(value["device_id"].clone()).unwrap();
        let make = || {
            NativeSession::from_reply(
                Zeroizing::new(serde_json::to_vec(&value).unwrap()),
                "https://gis.example.invalid",
                device,
                None,
                agent(),
                Instant::now(),
                crate::clock::wall().unwrap(),
            )
            .unwrap()
        };
        // Access token expired: the refresh token alone still ends the session.
        let mut expired = make();
        expired.lifetime = Duration::ZERO;
        let mut pending = expired.begin_revoke().unwrap();
        assert!(expired.refresh.is_none() && expired.access.is_none());
        let mut sent = 0;
        pending.run_with(
            |_, auth, body| {
                sent += 1;
                assert!(auth.is_none(), "an expired bearer is never sent");
                let body: Value = serde_json::from_slice(body).unwrap();
                assert_eq!(body["client_id"], CLIENT_ID);
                assert_eq!(body["refresh_token"], value["refresh_token"]);
                Ok(200)
            },
            |_| {},
        );
        assert_eq!(sent, 1);
        // No refresh token held: a live bearer, never printable; expired as well: nothing to send.
        let mut bearer = make();
        bearer.refresh = None;
        let mut pending = bearer.begin_revoke().unwrap();
        assert!(pending.attempt_with(|_, auth, body| {
            assert!(
                auth.unwrap().is_sensitive(),
                "bearer must never be printable"
            );
            assert_eq!(body, b"{}");
            Ok(200)
        }));
        let mut neither = make();
        neither.refresh = None;
        neither.lifetime = Duration::ZERO;
        assert!(matches!(neither.begin_revoke(), Err(Error::Locked)));
    }
    #[test]
    fn unlink_revoke_gives_up_after_the_attempt_bound_and_treats_gone_as_done() {
        let value = reply();
        let device = serde_json::from_value(value["device_id"].clone()).unwrap();
        let make = || {
            NativeSession::from_reply(
                Zeroizing::new(serde_json::to_vec(&value).unwrap()),
                "https://gis.example.invalid",
                device,
                None,
                agent(),
                Instant::now(),
                crate::clock::wall().unwrap(),
            )
            .unwrap()
            .begin_revoke()
            .unwrap()
        };
        let mut sent = 0;
        make().run_with(
            |_, _, _| {
                sent += 1;
                Err(Error::Offline)
            },
            |_| {},
        );
        assert_eq!(sent, REVOKE_ATTEMPTS);
        for gone in [401, 403, 404, 410] {
            let mut calls = 0;
            make().run_with(
                |_, _, _| {
                    calls += 1;
                    Ok(gone)
                },
                |_| {},
            );
            assert_eq!(calls, 1, "{gone}");
        }
    }
    #[test]
    fn credentials_bind_audience_device_subject_and_refresh_session() {
        let value = reply();
        let device = serde_json::from_value(value["device_id"].clone()).unwrap();
        let make = |v: &Value, previous: Option<&Identity>| {
            NativeSession::from_reply(
                Zeroizing::new(serde_json::to_vec(v).unwrap()),
                "https://gis.example.invalid",
                device,
                previous,
                agent(),
                Instant::now(),
                crate::clock::wall().unwrap(),
            )
        };
        let good = make(&value, None).unwrap();
        for (key, bad) in [
            ("aud", Value::String("openvietgis-mobile".into())),
            ("iss", Value::String("https://other.invalid".into())),
            ("device_id", serde_json::to_value(Uuid::new_v4()).unwrap()),
            ("expires_in", serde_json::json!(601)),
            ("access_token", value["refresh_token"].clone()),
        ] {
            let mut v = value.clone();
            v[key] = bad;
            assert!(make(&v, None).is_err(), "{key}");
        }
        let mut changed = value.clone();
        changed["session_id"] = serde_json::to_value(Uuid::new_v4()).unwrap();
        assert!(make(&changed, Some(good.identity())).is_err());
        assert!(make(&value, Some(good.identity())).is_ok());
    }

    #[test]
    fn durable_close_and_failed_invalidation_gate_refresh_before_network() {
        use crate::authority::DurableAuthority;
        use std::{cell::Cell, rc::Rc};
        struct Marker {
            active: Cell<bool>,
            fail: bool,
            calls: Cell<u32>,
        }
        impl DurableAuthority for Marker {
            fn active(&self) -> bool {
                self.active.get()
            }
            fn invalidate(&self) -> R<()> {
                self.calls.set(self.calls.get() + 1);
                self.active.set(false);
                if self.fail {
                    Err(Error::Storage)
                } else {
                    Ok(())
                }
            }
        }
        let make = || {
            let value = reply();
            let device = serde_json::from_value(value["device_id"].clone()).unwrap();
            NativeSession::from_reply(
                Zeroizing::new(serde_json::to_vec(&value).unwrap()),
                "https://gis.example.invalid",
                device,
                None,
                agent(),
                Instant::now(),
                crate::clock::wall().unwrap(),
            )
            .unwrap()
        };
        let marker = Rc::new(Marker {
            active: Cell::new(true),
            fail: false,
            calls: Cell::new(0),
        });
        let mut session = make();
        session.authority = Authority::durable(marker.clone());
        drop(session);
        assert!(marker.active());
        assert_eq!(
            marker.calls.get(),
            0,
            "ordinary process close preserves OS authority"
        );
        let mut session = make();
        session.authority = Authority::durable(marker.clone());
        session.close();
        assert!(!marker.active());
        assert!(session.access.is_none() && session.refresh.is_none());

        let marker = Rc::new(Marker {
            active: Cell::new(true),
            fail: true,
            calls: Cell::new(0),
        });
        let mut session = make();
        session.authority = Authority::durable(marker.clone());
        assert_eq!(session.refresh(), Err(Error::Storage));
        assert_eq!(marker.calls.get(), 1);
        assert!(session.access.is_none() && session.refresh.is_none());
        assert_eq!(session.refresh(), Err(Error::Locked));
        assert_eq!(marker.calls.get(), 1, "consumed refresh is never retried");
    }

    #[test]
    fn session_derivation_is_stable_and_separates_scope() {
        let mut id = Identity {
            origin: "https://gis.example.invalid".into(),
            subject: Uuid::new_v4(),
            device: Uuid::new_v4(),
            session: Uuid::new_v4(),
        };
        let org = Uuid::new_v4();
        let project = Uuid::new_v4();
        let expected = managed_id(&id, org, project);
        assert_eq!(expected, managed_id(&id, org, project));
        assert_eq!(expected.as_bytes()[6] >> 4, 8);
        assert_ne!(expected, managed_id(&id, org, Uuid::new_v4()));
        id.device = Uuid::new_v4();
        assert_ne!(expected, managed_id(&id, org, project));
    }
    #[test]
    fn token_lifetime_counts_response_time_and_wall_rollback() {
        let value = reply();
        let device = serde_json::from_value(value["device_id"].clone()).unwrap();
        let old = NativeSession::from_reply(
            Zeroizing::new(serde_json::to_vec(&value).unwrap()),
            "https://gis.example.invalid",
            device,
            None,
            agent(),
            Instant::now() - Duration::from_secs(601),
            crate::clock::wall().unwrap(),
        );
        assert!(matches!(old, Err(Error::Locked)));
        let mut session = NativeSession::from_reply(
            Zeroizing::new(serde_json::to_vec(&value).unwrap()),
            "https://gis.example.invalid",
            device,
            None,
            agent(),
            Instant::now(),
            crate::clock::wall().unwrap(),
        )
        .unwrap();
        session.last_wall = i64::MAX;
        assert_eq!(session.remaining(), Err(Error::Locked));
        assert!(session.access.is_none() && session.refresh.is_none());
    }
}
