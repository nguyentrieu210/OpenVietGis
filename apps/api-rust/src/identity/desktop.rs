//! Opt-in Desktop human credentials and managed-store protocol. The public
//! browser/service extractors and Mobile client audience remain unchanged.
//! This candidate is qualified separately from packaged Desktop IPC/key storage.
use super::{database, require_csrf, HumanSession, IdentityError, PrivateJson};
use crate::AppState;
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use ovg_core::timestamp::{Duration, Timestamp};
use ovg_storage::{
    editing::{CommitRequest, EditError, EditOperation, EditScope, Guard, OpType, Permission},
    mobile_identity as native,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const CLIENT_ID: &str = "openvietgis-desktop";
const BASE: &str = "/desktop/organizations/{org}/projects/{project}/managed";
const PACKAGE_LIMIT: usize = 10 * 1024 * 1024;

fn invalid() -> IdentityError {
    IdentityError::Http(StatusCode::UNAUTHORIZED, "invalid desktop credential")
}
fn unavailable() -> IdentityError {
    IdentityError::Http(
        StatusCode::SERVICE_UNAVAILABLE,
        "desktop identity unavailable",
    )
}
fn forbidden() -> IdentityError {
    IdentityError::Http(
        StatusCode::FORBIDDEN,
        "desktop enrollment or permission required",
    )
}
fn missing() -> IdentityError {
    IdentityError::Http(
        StatusCode::NOT_FOUND,
        "desktop session or receipt not found",
    )
}
fn map_error(error: native::Error) -> IdentityError {
    match error {
        native::Error::Unavailable => unavailable(),
        _ => invalid(),
    }
}
fn edit_error(error: EditError) -> IdentityError {
    let code = match error {
        EditError::Detail(code, _) | EditError::Spatial(code, _, _) => code,
        EditError::Platform { status, .. } => status,
        EditError::InvalidRequest => 422,
        EditError::Internal(_) => 500,
    };
    IdentityError::Http(
        StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        "desktop project request rejected",
    )
}
fn no_store(body: Value) -> PrivateJson<Value> {
    ([(header::CACHE_CONTROL, "private, no-store")], Json(body))
}

fn config(state: &AppState) -> Result<(native::Client, String, String), IdentityError> {
    let url = url::Url::parse(&state.config.api_public_base_url).map_err(|_| unavailable())?;
    if !state.config.session_cookie_secure
        || state
            .config
            .csrf_secret
            .as_deref()
            .is_none_or(str::is_empty)
        || url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
        || url.port_or_known_default() != Some(443)
    {
        return Err(unavailable());
    }
    let issuer = url.origin().ascii_serialization();
    let redirect = format!("{issuer}/desktop/callback");
    // Only browser sessions from a currently configured sign-in issuer may hold native credentials.
    let client = native::Client::reviewed(&issuer, CLIENT_ID, &redirect)
        .and_then(|client| {
            client.trusting(
                state
                    .config
                    .oidc_providers
                    .values()
                    .map(|p| p.issuer.clone()),
            )
        })
        .map_err(|_| unavailable())?;
    Ok((client, issuer, redirect))
}
fn require_native(headers: &HeaderMap, bearer: bool) -> Result<(), IdentityError> {
    if headers.contains_key(header::COOKIE)
        || headers.contains_key(header::ORIGIN)
        || (!bearer && headers.contains_key(header::AUTHORIZATION))
    {
        return Err(invalid());
    }
    Ok(())
}
fn access(headers: &HeaderMap) -> Result<&str, IdentityError> {
    require_native(headers, true)?;
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let value = values
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or_else(invalid)?;
    if values.next().is_some() {
        return Err(invalid());
    }
    value
        .strip_prefix("Bearer ")
        .filter(|v| v.starts_with("ovg_ma_"))
        .ok_or_else(invalid)
}

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/desktop/auth/grant", post(grant))
        .route("/desktop/auth/exchange", post(exchange))
        .route("/desktop/auth/refresh", post(refresh))
        .route("/desktop/auth/session", get(auth_session))
        .route("/desktop/auth/revoke", post(revoke))
        .route(&format!("{BASE}/bootstrap"), post(bootstrap))
        .route(
            &format!("{BASE}/sessions/{{session_id}}"),
            get(managed_session),
        )
        .route(&format!("{BASE}/delta"), get(delta))
        .route(&format!("{BASE}/commits"), post(commit))
        .route(&format!("{BASE}/commits/{{operation_id}}"), get(receipt))
        .route(
            &format!("{BASE}/historical-receipts"),
            post(historical_receipt),
        )
        .route(
            &format!("{BASE}/historical-prepare"),
            post(historical_prepare),
        )
        .layer(DefaultBodyLimit::max(64 * 1024))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: String,
    device_id: Uuid,
    consent: bool,
}
async fn grant(
    State(state): State<AppState>,
    human: HumanSession,
    headers: HeaderMap,
    Json(input): Json<Grant>,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (client, issuer, redirect) = config(&state)?;
    require_csrf(&state, &human, &headers)?;
    if headers.contains_key(header::AUTHORIZATION)
        || !input.consent
        || input.client_id != CLIENT_ID
        || input.redirect_uri != redirect
        || input.code_challenge_method != "S256"
    {
        return Err(forbidden());
    }
    let code = native::issue_grant(
        database(&state)?,
        &human.verified,
        &client,
        &redirect,
        &input.code_challenge,
        input.device_id,
    )
    .await
    .map_err(map_error)?;
    Ok(no_store(json!({"code":code,"iss":issuer,"expires_in":300})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    client_id: String,
    code: String,
    redirect_uri: String,
    code_verifier: String,
}
async fn exchange(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Exchange>,
) -> Result<PrivateJson<Value>, IdentityError> {
    require_native(&headers, false)?;
    let (client, issuer, redirect) = config(&state)?;
    if input.client_id != CLIENT_ID || input.redirect_uri != redirect {
        return Err(invalid());
    }
    let pool = database(&state)?;
    let tokens = native::exchange(pool, &client, &input.code, &redirect, &input.code_verifier)
        .await
        .map_err(map_error)?;
    token_response(pool, &client, issuer, tokens).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    client_id: String,
    refresh_token: String,
}
async fn refresh(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Refresh>,
) -> Result<PrivateJson<Value>, IdentityError> {
    require_native(&headers, false)?;
    let (client, issuer, _) = config(&state)?;
    if input.client_id != CLIENT_ID {
        return Err(invalid());
    }
    let pool = database(&state)?;
    let tokens = native::rotate(pool, &client, &input.refresh_token)
        .await
        .map_err(map_error)?;
    token_response(pool, &client, issuer, tokens).await
}
async fn token_response(
    pool: &ovg_storage::DbPool,
    client: &native::Client,
    issuer: String,
    tokens: native::Tokens,
) -> Result<PrivateJson<Value>, IdentityError> {
    let actor = native::authenticate(pool, client, &tokens.access)
        .await
        .map_err(map_error)?;
    let remaining = actor.expires_in.whole_seconds().min(600);
    if remaining <= 0 {
        return Err(invalid());
    }
    Ok(no_store(json!({
        "access_token":tokens.access, "refresh_token":tokens.refresh,
        "token_type":"Bearer", "expires_in":remaining, "iss":issuer, "aud":CLIENT_ID,
        "sub":actor.user_id, "session_id":actor.session_id, "device_id":actor.device_id
    })))
}
async fn auth_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, issuer, _) = config(&state)?;
    let actor = native::authenticate(database(&state)?, &client, raw)
        .await
        .map_err(map_error)?;
    Ok(no_store(json!({
        "iss":issuer,"aud":CLIENT_ID,"sub":actor.user_id,
        "session_id":actor.session_id,"device_id":actor.device_id
    })))
}
/// Bearer access token, or (no Authorization header) a `Refresh` body, so a
/// client can still end its server session after the access token expired.
async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (client, _, _) = config(&state)?;
    let pool = database(&state)?;
    if !headers.contains_key(header::AUTHORIZATION) {
        require_native(&headers, false)?;
        let input: Refresh = serde_json::from_slice(&body).map_err(|_| invalid())?;
        if input.client_id != CLIENT_ID {
            return Err(invalid());
        }
        native::revoke_refresh(pool, &client, &input.refresh_token)
            .await
            .map_err(map_error)?;
        return Ok(no_store(json!({"revoked":true})));
    }
    let raw = access(&headers)?;
    let actor = native::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    native::revoke(pool, &actor).await.map_err(map_error)?;
    Ok(no_store(json!({"revoked":true})))
}

/// Session identity is a function of verified native authority, not a caller's
/// body, device label, connector binding or mutable capabilities JSON.
fn managed_id(issuer: &str, identity: [Uuid; 5]) -> Uuid {
    let mut hash = Sha256::new();
    hash.update(b"ovg-desktop-managed-session-v1\0");
    hash.update(b"openvietgis-desktop\0");
    hash.update((issuer.len() as u32).to_be_bytes());
    hash.update(issuer.as_bytes());
    for id in identity {
        hash.update(id.as_bytes());
    }
    let mut bytes: [u8; 16] = hash.finalize()[..16]
        .try_into()
        .expect("SHA256 has 32 bytes");
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}
struct Context {
    client: native::Client,
    issuer: String,
    actor: native::MobileActor,
    session_id: Uuid,
    organization: Uuid,
    project: Uuid,
}
impl Context {
    fn scope(&self) -> Value {
        json!({
            "origin":self.issuer,"issuer":self.issuer,"subject":self.actor.user_id,
            "organization":self.organization,"project":self.project,
            "device":self.actor.device_id,"session":self.session_id
        })
    }
    fn matches(&self, session: Uuid) -> Result<(), IdentityError> {
        if session != self.session_id {
            return Err(missing());
        }
        Ok(())
    }
}
fn enrolled(kind: &str, org: Uuid, project: Uuid, user: Uuid, device: Uuid) -> bool {
    let wanted = format!("{org}/{project}/{user}/{device}");
    std::env::var(format!("OVG_DESKTOP_OFFLINE_{kind}_ALLOWLIST"))
        .ok()
        .filter(|s| s.len() <= 65536)
        .is_some_and(|s| s.split(',').any(|entry| entry.trim() == wanted))
}
/// Per-action lease claims `(can_create, can_delete, can_export)`. Never broader than the edit claim: create is what
/// an edit lease already allowed (the host now enforces it per action), delete needs an edit lease and the human
/// session's own `can_delete`. There is no export permission in the session capabilities, so it stays false (the
/// host denies absent claims).
pub(crate) fn lease_action_claims(request_edit: bool, capabilities: &Value) -> (bool, bool, bool) {
    (
        request_edit,
        request_edit && capabilities["can_delete"] == true,
        false,
    )
}
fn edit_enrolled(context: &Context) -> bool {
    std::env::var("OVG_DESKTOP_ONLINE_EDIT_ENABLED").as_deref() == Ok("1")
        && enrolled(
            "EDIT",
            context.organization,
            context.project,
            context.actor.user_id,
            context.actor.device_id,
        )
}
async fn project_scope<'a>(
    state: &'a AppState,
    org: Uuid,
    project: Uuid,
    headers: &HeaderMap,
    guard: Guard,
) -> Result<(EditScope<'a>, Context), IdentityError> {
    let raw = access(headers)?;
    let (client, issuer, _) = config(state)?;
    let pool = database(state)?;
    let actor = native::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    let session_id = managed_id(
        &issuer,
        [
            actor.session_id,
            actor.device_id,
            actor.user_id,
            org,
            project,
        ],
    );
    let mut edit = EditScope::begin_mobile(pool, org, project, &client, raw, guard)
        .await
        .map_err(edit_error)?;
    edit.authorize(Permission::Read).await.map_err(edit_error)?;
    if !enrolled("READ", org, project, actor.user_id, actor.device_id) {
        return Err(forbidden());
    }
    Ok((
        edit,
        Context {
            client,
            issuer,
            actor,
            session_id,
            organization: org,
            project,
        },
    ))
}
fn signer() -> Result<(String, SigningKey), IdentityError> {
    let key_id = std::env::var("OVG_DESKTOP_OFFLINE_KEY_ID").map_err(|_| unavailable())?;
    if key_id.is_empty()
        || key_id.len() > 128
        || !key_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err(unavailable());
    }
    let key = std::env::var("OVG_DESKTOP_OFFLINE_SIGNING_KEY_HEX").map_err(|_| unavailable())?;
    let seed: [u8; 32] = hex::decode(key)
        .map_err(|_| unavailable())?
        .try_into()
        .map_err(|_| unavailable())?;
    if seed.iter().all(|b| *b == 0) {
        return Err(unavailable());
    }
    Ok((key_id, SigningKey::from_bytes(&seed)))
}
fn label(input: Option<String>, default: &str, limit: usize) -> Result<String, IdentityError> {
    let text = input.unwrap_or_else(|| default.into());
    let text = text.trim();
    if text.is_empty() || text.chars().count() > limit || text.chars().any(char::is_control) {
        return Err(IdentityError::InvalidPayload);
    }
    Ok(text.into())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BootstrapRequest {
    layers: Vec<Uuid>,
    challenge: String,
    consent: bool,
    #[serde(default)]
    request_edit: bool,
    device_label: Option<String>,
    client_version: Option<String>,
}
fn valid_bootstrap(input: &BootstrapRequest) -> bool {
    input.consent
        && input.challenge.len() == 32
        && input
            .challenge
            .bytes()
            .all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
        && !input.layers.is_empty()
        && input.layers.len() <= 8
        && !input.layers.iter().any(Uuid::is_nil)
        && input
            .layers
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            == input.layers.len()
}
async fn bootstrap(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<BootstrapRequest>,
) -> Result<PrivateJson<Value>, IdentityError> {
    if !valid_bootstrap(&input) {
        return Err(IdentityError::InvalidPayload);
    }
    let (mut edit, context) =
        project_scope(&state, org, project, &headers, Guard::ScopedDenied).await?;
    if input.request_edit {
        if !edit_enrolled(&context) {
            return Err(forbidden());
        }
        edit.authorize(Permission::Edit).await.map_err(edit_error)?;
    }
    let (key_id, signer) = signer()?;
    let session = edit
        .ensure_desktop_managed_session(
            context.session_id,
            label(input.device_label, "OpenVietGIS Desktop", 120)?,
            label(input.client_version, "candidate-v1", 40)?,
        )
        .await
        .map_err(edit_error)?;
    if input.request_edit && session["capabilities"]["can_edit"] != true {
        return Err(forbidden());
    }
    let (cursor, epoch, _) = edit.event_counter().await.map_err(edit_error)?;
    let mut pages = Vec::new();
    let mut count = 0usize;
    for layer in input.layers {
        let page = edit
            .managed_bootstrap(layer, context.session_id, 5000, 0)
            .await
            .map_err(edit_error)?;
        if page["cacheable"] != true || page["crs_code"].as_i64() != Some(4326) {
            return Err(IdentityError::Http(
                StatusCode::FORBIDDEN,
                "desktop bootstrap requires unfiltered native WGS84",
            ));
        }
        count += page["features"].as_array().ok_or_else(unavailable)?.len();
        if page["has_more"] != false || count > 5000 {
            return Err(IdentityError::Http(
                StatusCode::PAYLOAD_TOO_LARGE,
                "desktop package feature limit",
            ));
        }
        if page["cursor"].as_i64() != Some(cursor)
            || page["permission_epoch"].as_i64() != Some(epoch)
        {
            return Err(IdentityError::Http(
                StatusCode::CONFLICT,
                "desktop snapshot changed",
            ));
        }
        pages.push(page);
        if serde_json::to_vec(&pages).map_err(|_| unavailable())?.len() > PACKAGE_LIMIT {
            return Err(IdentityError::Http(
                StatusCode::PAYLOAD_TOO_LARGE,
                "desktop package byte limit",
            ));
        }
    }
    let (current_cursor, current_epoch, _) = edit.event_counter().await.map_err(edit_error)?;
    if (current_cursor, current_epoch) != (cursor, epoch) {
        return Err(IdentityError::Http(
            StatusCode::CONFLICT,
            "desktop snapshot changed",
        ));
    }
    let package = serde_json::to_vec(&pages).map_err(|_| unavailable())?;
    // Capture credential + parent human expiry under this same transaction.
    let authority = edit
        .native_authority_remaining(&context.client, access(&headers)?, context.actor.session_id)
        .await
        .map_err(edit_error)?;
    let session_expiry = session["expires_at"]
        .as_str()
        .and_then(|s| Timestamp::parse_rfc3339(s).ok())
        .map(|t| t.timestamp_millis())
        .ok_or_else(unavailable)?;
    let now = Timestamp::now().timestamp_millis();
    // At most five minutes, so the cast cannot overflow.
    let lease = authority.min(Duration::minutes(5)).whole_milliseconds() as i64;
    let expires = (now + lease).min(session_expiry);
    if expires <= now {
        return Err(invalid());
    }
    let scope = context.scope();
    let (can_create, can_delete, can_export) =
        lease_action_claims(input.request_edit, &session["capabilities"]);
    let claims = json!({
        "version":1,"scope":scope,"key_id":key_id,
        "package_digest":hex::encode(Sha256::digest(&package)),
        "permission_epoch":epoch,"issued_ms":now,"expires_ms":expires,
        "can_edit":input.request_edit,
        "can_create":can_create,"can_delete":can_delete,"can_export":can_export
    });
    let payload = serde_json::to_vec(&claims).map_err(|_| unavailable())?;
    let signature = signer.sign(&payload).to_bytes();
    let proof = format!(
        "ovg-desktop-offline-v1:{}:{}",
        input.challenge,
        hex::encode(Sha256::digest(&payload))
    );
    let challenge_signature = signer.sign(proof.as_bytes()).to_bytes();
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(json!({
        "profile":"desktop_managed_v1","scope":scope,"session":session,
        "lease":STANDARD.encode(payload),"signature":STANDARD.encode(signature),
        "challenge_signature":STANDARD.encode(challenge_signature),
        "package":STANDARD.encode(package),"server_ms":now
    })))
}
async fn managed_session(
    State(state): State<AppState>,
    Path((org, project, session)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (mut edit, context) = project_scope(&state, org, project, &headers, Guard::Read).await?;
    context.matches(session)?;
    let mut value = edit
        .desktop_managed_session(session)
        .await
        .map_err(edit_error)?;
    value["capabilities"]["can_edit"] =
        json!(value["capabilities"]["can_edit"] == true && edit_enrolled(&context));
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeltaQuery {
    session_id: Uuid,
    #[serde(default)]
    cursor: i64,
    limit: Option<i64>,
}
async fn delta(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Query(query): Query<DeltaQuery>,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (mut edit, context) = project_scope(&state, org, project, &headers, Guard::Read).await?;
    context.matches(query.session_id)?;
    let limit = query.limit.unwrap_or(200);
    if query.cursor < 0 || !(1..=500).contains(&limit) {
        return Err(IdentityError::InvalidPayload);
    }
    edit.desktop_managed_session(context.session_id)
        .await
        .map_err(edit_error)?;
    let value = edit
        .managed_delta(context.session_id, query.cursor, limit)
        .await
        .map_err(edit_error)?;
    if serde_json::to_vec(&value).map_err(|_| unavailable())?.len() > PACKAGE_LIMIT {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "desktop delta byte limit",
        ));
    }
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}
fn operation_matches(operation: &str, session: Uuid) -> bool {
    operation
        .strip_prefix(&format!("desktop-{session}-"))
        .is_some_and(|suffix| {
            Uuid::parse_str(suffix).is_ok_and(|id| !id.is_nil() && id.to_string() == suffix)
        })
}
fn revision(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitBody {
    session_id: Uuid,
    source_id: Uuid,
    base_content_revision: String,
    base_schema_revision: Option<String>,
    operation_id: String,
    #[serde(default)]
    allow_deletes: bool,
    operations: Vec<EditOperation>,
}
async fn commit(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(body): Json<CommitBody>,
) -> Result<(StatusCode, PrivateJson<Value>), IdentityError> {
    let (mut edit, context) =
        project_scope(&state, org, project, &headers, Guard::ScopedDenied).await?;
    context.matches(body.session_id)?;
    if !edit_enrolled(&context) {
        return Err(forbidden());
    }
    if body.source_id.is_nil()
        || !operation_matches(&body.operation_id, context.session_id)
        || !revision(&body.base_content_revision)
        || body
            .base_schema_revision
            .as_deref()
            .is_none_or(|s| !revision(s))
        || body.allow_deletes
        || body.operations.is_empty()
        || body.operations.len() > 16
        || body
            .operations
            .iter()
            .any(|op| op.op_type == OpType::Delete)
    {
        return Err(IdentityError::InvalidPayload);
    }
    edit.authorize(Permission::Edit).await.map_err(edit_error)?;
    edit.desktop_managed_session(context.session_id)
        .await
        .map_err(edit_error)?;
    // This first Desktop profile stores native WGS84 snapshots only.
    edit.require_mobile_wgs84(body.source_id)
        .await
        .map_err(edit_error)?;
    let value = edit
        .managed_commit(
            context.session_id,
            body.source_id,
            false,
            CommitRequest {
                operation_id: body.operation_id,
                base_content_revision: body.base_content_revision,
                base_schema_revision: body.base_schema_revision,
                acknowledge_native_crs: None,
                lease_token: None,
                summary: "Desktop managed edit".into(),
                operations: body.operations,
            },
        )
        .await
        .map_err(edit_error)?;
    edit.commit().await.map_err(edit_error)?;
    Ok((StatusCode::CREATED, no_store(value)))
}
async fn receipt(
    State(state): State<AppState>,
    Path((org, project, operation)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (mut edit, context) = project_scope(&state, org, project, &headers, Guard::Read).await?;
    if !operation_matches(&operation, context.session_id) {
        return Err(missing());
    }
    edit.desktop_managed_session(context.session_id)
        .await
        .map_err(edit_error)?;
    let value = edit.managed_receipt(&operation).await.map_err(edit_error)?;
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}

/// POST carries the exact archived intent so the server can verify its
/// canonical audit digest. This endpoint performs no changeset mutation.
async fn historical_receipt(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(body): Json<CommitBody>,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (mut edit, context) = project_scope(&state, org, project, &headers, Guard::Read).await?;
    if body.session_id == context.session_id
        || body.session_id.get_version_num() != 8
        || body.source_id.is_nil()
        || !operation_matches(&body.operation_id, body.session_id)
        || !revision(&body.base_content_revision)
        || body
            .base_schema_revision
            .as_deref()
            .is_none_or(|s| !revision(s))
        || body.allow_deletes
        || body.operations.is_empty()
        || body.operations.len() > 16
        || body
            .operations
            .iter()
            .any(|op| op.op_type == OpType::Delete)
    {
        return Err(missing());
    }
    let value = edit
        .desktop_historical_receipt(
            context.session_id,
            body.session_id,
            body.source_id,
            CommitRequest {
                operation_id: body.operation_id,
                base_content_revision: body.base_content_revision,
                base_schema_revision: body.base_schema_revision,
                acknowledge_native_crs: None,
                lease_token: None,
                summary: "Desktop managed edit".into(),
                operations: body.operations,
            },
        )
        .await
        .map_err(edit_error)?;
    edit.native_authority_remaining(&context.client, access(&headers)?, context.actor.session_id)
        .await
        .map_err(edit_error)?;
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}

/// Explicit user consent retires only the previous managed project session.
/// Under the same write guard as commits, return an accepted receipt OR
/// a terminal absence proof; no historical mutation is executed.
async fn historical_prepare(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(body): Json<CommitBody>,
) -> Result<PrivateJson<Value>, IdentityError> {
    let (mut edit, context) =
        project_scope(&state, org, project, &headers, Guard::ScopedDenied).await?;
    if !edit_enrolled(&context)
        || body.session_id == context.session_id
        || body.session_id.get_version_num() != 8
        || body.source_id.is_nil()
        || !operation_matches(&body.operation_id, body.session_id)
        || !revision(&body.base_content_revision)
        || body
            .base_schema_revision
            .as_deref()
            .is_none_or(|s| !revision(s))
        || body.allow_deletes
        || body.operations.is_empty()
        || body.operations.len() > 16
        || body
            .operations
            .iter()
            .any(|op| op.op_type == OpType::Delete)
    {
        return Err(missing());
    }
    let value = edit
        .desktop_prepare_historical(
            context.session_id,
            body.session_id,
            body.source_id,
            CommitRequest {
                operation_id: body.operation_id,
                base_content_revision: body.base_content_revision,
                base_schema_revision: body.base_schema_revision,
                acknowledge_native_crs: None,
                lease_token: None,
                summary: "Desktop managed edit".into(),
                operations: body.operations,
            },
        )
        .await
        .map_err(edit_error)?;
    edit.native_authority_remaining(&context.client, access(&headers)?, context.actor.session_id)
        .await
        .map_err(edit_error)?;
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lease_action_claims_never_exceed_the_edit_claim() {
        let caps = json!({"can_read":true,"can_edit":true,"can_delete":true});
        assert_eq!(
            lease_action_claims(false, &caps),
            (false, false, false),
            "read lease carries no action"
        );
        assert_eq!(
            lease_action_claims(true, &caps),
            (true, true, false),
            "export is never granted"
        );
        assert_eq!(
            lease_action_claims(true, &json!({"can_edit":true})),
            (true, false, false),
            "delete needs its own permission"
        );
        assert_eq!(
            lease_action_claims(true, &json!({"can_delete":"true"})),
            (true, false, false),
            "only boolean true"
        );
    }
    #[test]
    fn managed_identity_is_deterministic_and_changes_with_each_authority_dimension() {
        let ids = [
            Uuid::from_u128(1),
            Uuid::from_u128(2),
            Uuid::from_u128(3),
            Uuid::from_u128(4),
            Uuid::from_u128(5),
        ];
        let first = managed_id("https://desktop.example.invalid", ids);
        assert_eq!(first.get_version_num(), 8);
        assert_eq!(first.to_string(), "f39e876d-8d6a-8d00-8941-51c0e8150b92");
        assert_eq!(first, managed_id("https://desktop.example.invalid", ids));
        assert_ne!(first, managed_id("https://other.example.invalid", ids));
        for index in 0..5 {
            let mut changed = ids;
            changed[index] = Uuid::from_u128(6);
            assert_ne!(
                first,
                managed_id("https://desktop.example.invalid", changed)
            );
        }
    }
    #[test]
    fn receipts_and_commits_are_bound_to_one_managed_session() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        let operation = format!("desktop-{a}-{}", Uuid::from_u128(3));
        assert!(operation_matches(&operation, a));
        assert!(!operation_matches(&operation, b));
        assert!(!operation_matches(
            &format!("desktop-{a}-{}", Uuid::nil()),
            a
        ));
        assert!(!operation_matches(&format!("{operation}/other"), a));
        assert!(!operation_matches(
            &format!("mobile-{a}-{}", Uuid::from_u128(3)),
            a
        ));
    }
    #[test]
    fn native_requests_reject_browser_and_duplicate_authority() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            "Bearer ovg_ma_fixture".parse().unwrap(),
        );
        assert!(access(&headers).is_ok());
        headers.append(
            header::AUTHORIZATION,
            "Bearer ovg_ma_other".parse().unwrap(),
        );
        assert!(access(&headers).is_err());
        headers.remove(header::AUTHORIZATION);
        headers.insert(
            header::ORIGIN,
            "https://desktop.example.invalid".parse().unwrap(),
        );
        assert!(require_native(&headers, false).is_err());
        headers.remove(header::ORIGIN);
        headers.insert(header::COOKIE, "fixture=1".parse().unwrap());
        assert!(require_native(&headers, false).is_err());
    }
}
