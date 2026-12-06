//! Opt-in identity candidate. No existing Web/service/project auth is changed.
//! Compiling this feature is not production authorization.
use super::{database, require_csrf, HumanSession, IdentityError, PrivateJson};
use crate::AppState;
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use ovg_storage::mobile_identity as mobile;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const CLIENT_ID: &str = "openvietgis-mobile";
fn invalid() -> IdentityError {
    IdentityError::Http(StatusCode::UNAUTHORIZED, "invalid mobile credential")
}
fn unavailable() -> IdentityError {
    IdentityError::Http(
        StatusCode::SERVICE_UNAVAILABLE,
        "mobile identity unavailable",
    )
}
fn map_error(error: mobile::Error) -> IdentityError {
    match error {
        mobile::Error::Unavailable => unavailable(),
        _ => invalid(),
    }
}
fn no_store(body: Value) -> PrivateJson<Value> {
    ([(header::CACHE_CONTROL, "private, no-store")], Json(body))
}
fn config(state: &AppState) -> Result<(mobile::Client, String, String), IdentityError> {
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
    let redirect = format!("{issuer}/mobile/callback");
    // Only browser sessions from a currently configured sign-in issuer may hold native credentials.
    let client = mobile::Client::reviewed(&issuer, CLIENT_ID, &redirect)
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
        .route("/mobile/auth/grant", post(grant))
        .route("/mobile/auth/exchange", post(exchange))
        .route("/mobile/auth/refresh", post(refresh))
        .route("/mobile/auth/session", get(session))
        .route("/mobile/auth/revoke", post(revoke))
        .route(
            "/mobile/organizations/{org}/projects/{project}/layers",
            get(project_layers),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/ai-context",
            get(mobile_ai_context),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/plugins",
            get(project_plugins),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/tilesets",
            get(mobile_tilesets),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/tilesets/{id}",
            get(mobile_tileset_manifest),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/tilesets/{id}/tile",
            get(mobile_tile_preview),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/plugins/{manifest}/{host}",
            get(mobile_plugin_document).post(mobile_plugin_invoke),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/layers/{layer}/features",
            get(project_features),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/layers/{layer}/features/{feature}",
            get(project_feature_current),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/offline-package",
            post(offline_package),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/commits",
            post(mobile_commit),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/commits/{operation}",
            get(mobile_receipt),
        )
        .route(
            "/mobile/organizations/{org}/projects/{project}/signed-receipts/{operation}",
            get(mobile_signed_receipt),
        )
        .layer(DefaultBodyLimit::max(8192))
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
    // Explicit browser consent plus the existing verified human identity.
    if headers.contains_key(header::AUTHORIZATION)
        || !input.consent
        || input.client_id != CLIENT_ID
        || input.redirect_uri != redirect
        || input.code_challenge_method != "S256"
    {
        return Err(IdentityError::Http(
            StatusCode::FORBIDDEN,
            "mobile consent or client invalid",
        ));
    }
    let code = mobile::issue_grant(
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
    let tokens = mobile::exchange(pool, &client, &input.code, &redirect, &input.code_verifier)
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
    let tokens = mobile::rotate(pool, &client, &input.refresh_token)
        .await
        .map_err(map_error)?;
    token_response(pool, &client, issuer, tokens).await
}
async fn token_response(
    pool: &ovg_storage::DbPool,
    client: &mobile::Client,
    issuer: String,
    tokens: mobile::Tokens,
) -> Result<PrivateJson<Value>, IdentityError> {
    let actor = mobile::authenticate(pool, client, &tokens.access)
        .await
        .map_err(map_error)?;
    let remaining = actor.expires_in.whole_seconds().min(600);
    if remaining <= 0 {
        return Err(invalid());
    }
    Ok(no_store(
        json!({"access_token":tokens.access,"refresh_token":tokens.refresh,"token_type":"Bearer",
        "expires_in":remaining,"iss":issuer,"sub":actor.user_id,"session_id":actor.session_id,"device_id":actor.device_id}),
    ))
}
async fn session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, issuer, _) = config(&state)?;
    let actor = mobile::authenticate(database(&state)?, &client, raw)
        .await
        .map_err(map_error)?;
    Ok(no_store(
        json!({"iss":issuer,"sub":actor.user_id,"session_id":actor.session_id,"device_id":actor.device_id}),
    ))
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
        mobile::revoke_refresh(pool, &client, &input.refresh_token)
            .await
            .map_err(map_error)?;
        return Ok(no_store(json!({"revoked":true})));
    }
    let raw = access(&headers)?;
    let actor = mobile::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    mobile::revoke(pool, &actor).await.map_err(map_error)?;
    Ok(no_store(json!({"revoked":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerPage {
    after_id: Option<Uuid>,
    limit: Option<usize>,
}

async fn project_layers(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    Query(page): Query<LayerPage>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_read(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let value = read
        .list_layers(page.after_id, page.limit.unwrap_or(50))
        .await?;
    read.commit().await?;
    Ok(no_store(value))
}

async fn project_plugins(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_read(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    // Match the existing project activation read policy. Do not expose
    // organization-wide manifests, runtime documents or execution grants.
    if read.is_gis_scoped() {
        return Err(IdentityError::Http(
            StatusCode::FORBIDDEN,
            "unrestricted project read required",
        ));
    }
    let rows = ovg_storage::extensions::list_activations(&mut read).await?;
    if rows.len() > 1000 {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "plugin catalog limit",
        ));
    }
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let mut item = row.wire;
            item["manifest_version"] = json!(row.manifest_version);
            item["mobile_runtime_available"] = json!(false); // capability checked per runtime document
            item
        })
        .collect();
    read.commit().await?;
    Ok(no_store(
        json!({"items":items,"organization_id":org,"project_id":project,"profile":"mobile_read_only"}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MobileFeaturePage {
    content_revision: String,
    schema_revision: String,
    after_feature_id: Option<String>,
    limit: Option<usize>,
}

fn valid_mobile_feature_page(page: &MobileFeaturePage) -> bool {
    let pin = |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    pin(&page.content_revision)
        && pin(&page.schema_revision)
        && (1..=100).contains(&page.limit.unwrap_or(50))
        && page.after_feature_id.as_deref().is_none_or(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

async fn project_features(
    State(state): State<AppState>,
    Path((org, project, layer)): Path<(Uuid, Uuid, Uuid)>,
    Query(page): Query<MobileFeaturePage>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_read(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    if !valid_mobile_feature_page(&page) {
        return Err(IdentityError::InvalidPayload);
    }
    // Canonical pinned source + object ACL; use only a verified CRS transform.
    // These are online read pages, not an offline cache entitlement or delta.
    let request = ovg_storage::catalog::FeatureRequest {
        layer_id: layer,
        content_revision: &page.content_revision,
        schema_revision: &page.schema_revision,
        include_geometry: true,
        response_crs: Some(4326),
    };
    let value = read
        .feature_page(
            &request,
            page.after_feature_id.as_deref(),
            page.limit.unwrap_or(50),
        )
        .await?;
    if serde_json::to_vec(&value).map_err(|_| unavailable())?.len() > 8 * 1024 * 1024 {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "feature page too large; reduce page size",
        ));
    }
    read.commit().await?;
    Ok(no_store(value))
}

#[cfg(test)]
mod mobile_feature_tests {
    use super::*;
    #[test]
    fn bounds_and_pins_are_required() {
        let mut page = MobileFeaturePage {
            content_revision: "a".repeat(64),
            schema_revision: "b".repeat(64),
            after_feature_id: Some("feature-1".into()),
            limit: Some(50),
        };
        assert!(valid_mobile_feature_page(&page));
        page.limit = Some(101);
        assert!(!valid_mobile_feature_page(&page));
        page.limit = Some(1);
        page.after_feature_id = Some("../other".into());
        assert!(!valid_mobile_feature_page(&page));
        page.after_feature_id = None;
        page.content_revision = "A".repeat(64);
        assert!(!valid_mobile_feature_page(&page));
    }
}

/* Explicit per-user/project/device enrollment, no generic download grant.
 * Disabled unless an operator sets both allowlist and signing key. The native
 * host must pin the public key out of band; the response never grants trust. */
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfflinePackageRequest {
    layers: Vec<Uuid>,
    consent: bool,
    challenge: String,
    #[serde(default)]
    request_edit: bool,
}

fn offline_edit_enrolled(org: Uuid, project: Uuid, user: Uuid, device: Uuid) -> bool {
    if !online_edits_enabled() {
        return false;
    }
    let wanted = format!("{org}/{project}/{user}/{device}");
    std::env::var("OVG_MOBILE_OFFLINE_EDIT_ALLOWLIST")
        .ok()
        .filter(|s| s.len() <= 65536)
        .is_some_and(|s| s.split(',').any(|entry| entry.trim() == wanted))
}
fn offline_enrolled(org: Uuid, project: Uuid, user: Uuid, device: Uuid) -> bool {
    let wanted = format!("{org}/{project}/{user}/{device}");
    std::env::var("OVG_MOBILE_OFFLINE_READ_ALLOWLIST")
        .ok()
        .filter(|s| s.len() <= 65536)
        .is_some_and(|s| s.split(',').any(|entry| entry.trim() == wanted))
}

async fn offline_package(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<OfflinePackageRequest>,
) -> Result<PrivateJson<Value>, IdentityError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    let raw = access(&headers)?;
    let (client, issuer, _) = config(&state)?;
    let pool = database(&state)?;
    let actor = mobile::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    let denied = || IdentityError::Http(StatusCode::FORBIDDEN, "offline cache enrollment required");
    if !input.consent
        || input.challenge.len() != 32
        || !input
            .challenge
            .bytes()
            .all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
        || input.layers.is_empty()
        || input.layers.len() > 8
        || input.layers.iter().any(Uuid::is_nil)
        || input
            .layers
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != input.layers.len()
        || !offline_enrolled(org, project, actor.user_id, actor.device_id)
    {
        return Err(denied());
    }
    let key_id = std::env::var("OVG_MOBILE_OFFLINE_KEY_ID").map_err(|_| unavailable())?;
    if key_id.is_empty()
        || key_id.len() > 128
        || !key_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err(unavailable());
    }
    let key = std::env::var("OVG_MOBILE_OFFLINE_SIGNING_KEY_HEX").map_err(|_| unavailable())?;
    let seed: [u8; 32] = hex::decode(key)
        .map_err(|_| unavailable())?
        .try_into()
        .map_err(|_| unavailable())?;
    if seed.iter().all(|b| *b == 0) {
        return Err(unavailable());
    }
    let signer = SigningKey::from_bytes(&seed);
    if input.request_edit && !offline_edit_enrolled(org, project, actor.user_id, actor.device_id) {
        return Err(denied());
    }
    let mut read = if input.request_edit {
        ovg_storage::catalog::ProjectRead::begin_mobile_offline_edit(
            pool, org, project, &client, raw,
        )
        .await?
    } else {
        ovg_storage::catalog::ProjectRead::begin_mobile_read(pool, org, project, &client, raw)
            .await?
    };
    if read.is_gis_scoped() {
        return Err(denied());
    }
    let (cursor, epoch) = read.mobile_offline_epoch().await?;
    let mut pages = Vec::new();
    let mut total = 0usize;
    for layer in input.layers {
        let meta = read.get_layer(layer).await?;
        let source = &meta["source"];
        // Bootstrap v1 lacks an explicit CRS field. Only native WGS84 can
        // be installed without losing coordinate reference information.
        if source["stored_crs"]["code"] != 4326 || source["validation_state"] != "ready" {
            return Err(denied());
        }
        let content = source["content_revision"]
            .as_str()
            .ok_or_else(unavailable)?;
        let schema = source["schema_revision"].as_str().ok_or_else(unavailable)?;
        let source_id = meta["source_id"].as_str().ok_or_else(unavailable)?;
        let request = ovg_storage::catalog::FeatureRequest {
            layer_id: layer,
            content_revision: content,
            schema_revision: schema,
            include_geometry: true,
            response_crs: Some(4326),
        };
        let mut rows = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = read.feature_page(&request, after.as_deref(), 100).await?;
            let items = page["items"].as_array().ok_or_else(unavailable)?;
            total += items.len();
            if total > 5000 {
                return Err(IdentityError::Http(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "offline package feature limit",
                ));
            }
            for item in items {
                let mut geometry = item["geometry"].clone();
                if let Some(g) = geometry.as_object_mut() {
                    g.remove("coordinate_reference");
                }
                rows.push(json!({"feature_id":item["feature_id"],"geometry":geometry,"properties":item["attributes"],"content_revision":content}));
            }
            // Bound serialized payload before acquiring another page.
            if serde_json::to_vec(&rows).map_err(|_| unavailable())?.len() > 10 * 1024 * 1024 {
                return Err(IdentityError::Http(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "offline package byte limit",
                ));
            }
            match page["next_after_feature_id"].as_str() {
                None => break,
                Some(next) if after.as_deref() != Some(next) => after = Some(next.to_owned()),
                _ => return Err(unavailable()),
            }
        }
        pages.push(json!({"layer_id":layer,"source_id":source_id,"content_revision":content,"schema_revision":schema,"cursor":cursor,"permission_epoch":epoch,"cacheable":true,"features":rows,"has_more":false,"next_offset":null}));
        if serde_json::to_vec(&pages).map_err(|_| unavailable())?.len() > 10 * 1024 * 1024 {
            return Err(IdentityError::Http(
                StatusCode::PAYLOAD_TOO_LARGE,
                "offline package byte limit",
            ));
        }
    }
    if read.mobile_offline_epoch().await? != (cursor, epoch) {
        return Err(IdentityError::Http(
            StatusCode::CONFLICT,
            "offline package changed",
        ));
    }
    let package = serde_json::to_vec(&pages).map_err(|_| unavailable())?;
    // Read before the deadline query, so now + time left never passes it.
    let now = ovg_core::Timestamp::now().timestamp_millis();
    // Cap the lease at the credential and its human session, rechecked in this
    // transaction, like the desktop lease.
    let authority = read
        .mobile_authority_remaining(&client, raw, actor.session_id)
        .await?;
    let expires = super::lease_end_ms(now, authority).ok_or_else(invalid)?;
    // Short lease, no cross-session reuse. Edit authority (and the create claim that follows it) is granted only
    // when the caller asked for it and the device is edit-enrolled, checked above; delete and export are never granted.
    let claims = json!({"version":1,"scope":{"origin":issuer,"issuer":issuer,"subject":actor.user_id,"organization":org,"project":project,"device":actor.device_id,"session":actor.session_id},"key_id":key_id,"package_digest":hex::encode(Sha256::digest(&package)),"permission_epoch":epoch,"issued_ms":now,"expires_ms":expires,"can_edit":input.request_edit,"can_create":input.request_edit,"can_delete":false,"can_export":false});
    let payload = serde_json::to_vec(&claims).map_err(|_| unavailable())?;
    let signature = signer.sign(&payload).to_bytes();
    let proof = format!(
        "ovg-mobile-offline-v1:{}:{}",
        input.challenge,
        hex::encode(Sha256::digest(&payload))
    );
    let challenge_signature = signer.sign(proof.as_bytes()).to_bytes();
    read.commit().await?;
    Ok(no_store(
        json!({"lease":STANDARD.encode(payload),"signature":STANDARD.encode(signature),"challenge_signature":STANDARD.encode(challenge_signature),"package":STANDARD.encode(package),"server_ms":now,"profile":if input.request_edit{"mobile_offline_edit_candidate"}else{"mobile_offline_read_only"}}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MobileCommitBody {
    source_id: Uuid,
    operation_id: String,
    base_content_revision: String,
    base_schema_revision: String,
    consent: bool,
    operations: Vec<ovg_storage::editing::EditOperation>,
    #[serde(default)]
    signed_receipt: bool,
}
fn online_edits_enabled() -> bool {
    std::env::var("OVG_MOBILE_ONLINE_EDIT_ENABLED").as_deref() == Ok("1")
}
fn edit_error(e: ovg_storage::editing::EditError) -> IdentityError {
    use ovg_storage::editing::EditError;
    let code = match e {
        EditError::Detail(c, _) | EditError::Spatial(c, _, _) => c,
        EditError::Platform { status, .. } => status,
        EditError::InvalidRequest => 422,
        EditError::Internal(_) => 500,
    };
    IdentityError::Http(
        StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        "mobile edit rejected",
    )
}
fn mobile_operation(id: &str, session: Uuid) -> bool {
    id.strip_prefix(&format!("mobile-{session}-"))
        .is_some_and(|suffix| {
            Uuid::parse_str(suffix).is_ok_and(|u| !u.is_nil() && u.to_string() == suffix)
        })
}
async fn mobile_commit(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(body): Json<MobileCommitBody>,
) -> Result<PrivateJson<Value>, IdentityError> {
    use ovg_storage::editing::{CommitRequest, EditScope, Guard, OpType, Permission};
    let raw = access(&headers)?;
    let (client, issuer, _) = config(&state)?;
    let pool = database(&state)?;
    if !online_edits_enabled() {
        return Err(IdentityError::Http(
            StatusCode::SERVICE_UNAVAILABLE,
            "mobile editing disabled",
        ));
    }
    let actor = mobile::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    let pin = |v: &str| v.len() == 64 && v.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'));
    if !body.consent
        || body.source_id.is_nil()
        || !mobile_operation(&body.operation_id, actor.session_id)
        || !pin(&body.base_content_revision)
        || !pin(&body.base_schema_revision)
        || body.operations.is_empty()
        || body.operations.len() > 16
        || body
            .operations
            .iter()
            .any(|op| op.op_type == OpType::Delete)
    {
        return Err(IdentityError::InvalidPayload);
    }
    let mut edit = EditScope::begin_mobile(pool, org, project, &client, raw, Guard::ScopedAllowed)
        .await
        .map_err(edit_error)?;
    edit.authorize(Permission::Edit).await.map_err(edit_error)?;
    // Geometry writes restricted to native WGS84 (never reinterpret a transformed read).
    if body.operations.iter().any(|op| op.geometry.is_some()) {
        edit.require_mobile_wgs84(body.source_id)
            .await
            .map_err(edit_error)?;
    }
    // A signed receipt is a separate, opt-in candidate path. Refuse an
    // offline upload if the enrolled device has lost write permission.
    if body.signed_receipt && !offline_edit_enrolled(org, project, actor.user_id, actor.device_id) {
        return Err(IdentityError::Http(
            StatusCode::FORBIDDEN,
            "offline edit enrollment required",
        ));
    }
    let operation = body.operation_id.clone();
    edit.commit_changeset(
        body.source_id,
        CommitRequest {
            operation_id: body.operation_id,
            base_content_revision: body.base_content_revision,
            base_schema_revision: Some(body.base_schema_revision),
            acknowledge_native_crs: None,
            lease_token: None,
            summary: "Mobile online edit".into(),
            operations: body.operations,
        },
    )
    .await
    .map_err(edit_error)?;
    let receipt = edit.managed_receipt(&operation).await.map_err(edit_error)?;
    let receipt = if body.signed_receipt {
        signed_mobile_receipt(&issuer, org, project, &actor, receipt)?
    } else {
        receipt
    };
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(receipt))
}
async fn mobile_receipt(
    State(state): State<AppState>,
    Path((org, project, operation)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    use ovg_storage::editing::{EditScope, Guard};
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let pool = database(&state)?;
    // The receipt repository verifies actor and project, including after reauthentication.
    let parts = operation.split('-').collect::<Vec<_>>();
    if parts.len() != 11
        || parts.first() != Some(&"mobile")
        || !parts[1..6]
            .join("-")
            .parse::<Uuid>()
            .is_ok_and(|id| mobile_operation(&operation, id))
    {
        return Err(IdentityError::Http(
            StatusCode::NOT_FOUND,
            "receipt not found",
        ));
    }
    let mut edit =
        EditScope::begin_mobile(pool, org, project, &client, raw, Guard::ReadScopedAllowed)
            .await
            .map_err(edit_error)?;
    let value = edit.managed_receipt(&operation).await.map_err(edit_error)?;
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(value))
}

/// Read the current revision and a single object in the same scoped read
/// transaction. Used for explicit conflict review, never for a blind retry.
async fn project_feature_current(
    State(state): State<AppState>,
    Path((org, project, layer, feature)): Path<(Uuid, Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    if feature.is_empty()
        || feature.len() > 128
        || !feature
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(IdentityError::InvalidPayload);
    }
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_read(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let metadata = read.get_layer(layer).await?;
    let source = &metadata["source"];
    let content = source["content_revision"]
        .as_str()
        .ok_or_else(unavailable)?;
    let schema = source["schema_revision"].as_str().ok_or_else(unavailable)?;
    let request = ovg_storage::catalog::FeatureRequest {
        layer_id: layer,
        content_revision: content,
        schema_revision: schema,
        include_geometry: true,
        response_crs: Some(4326),
    };
    let detail = read.feature_detail(&request, &feature).await?;
    let value = json!({"layer":metadata,"detail":detail});
    if serde_json::to_vec(&value).map_err(|_| unavailable())?.len() > 4 * 1024 * 1024 {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "conflict review limit",
        ));
    }
    read.commit().await?;
    Ok(no_store(value))
}

fn signed_mobile_receipt(
    issuer: &str,
    org: Uuid,
    project: Uuid,
    actor: &mobile::MobileActor,
    receipt: Value,
) -> Result<Value, IdentityError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    let key_id = std::env::var("OVG_MOBILE_OFFLINE_KEY_ID").map_err(|_| unavailable())?;
    if key_id.is_empty() || key_id.len() > 128 {
        return Err(unavailable());
    }
    let key = std::env::var("OVG_MOBILE_OFFLINE_SIGNING_KEY_HEX").map_err(|_| unavailable())?;
    let seed: [u8; 32] = hex::decode(key)
        .map_err(|_| unavailable())?
        .try_into()
        .map_err(|_| unavailable())?;
    if seed.iter().all(|b| *b == 0) {
        return Err(unavailable());
    }
    let signer = SigningKey::from_bytes(&seed);
    let payload=serde_json::to_vec(&json!({"profile":"ovg-mobile-receipt-v1","key_id":key_id,"scope":{"origin":issuer,"issuer":issuer,"subject":actor.user_id,"organization":org,"project":project,"device":actor.device_id,"session":actor.session_id},"receipt":receipt})).map_err(|_|unavailable())?;
    let signature = signer.sign(&payload).to_bytes();
    Ok(json!({"payload":STANDARD.encode(payload),"signature":STANDARD.encode(signature)}))
}
async fn mobile_signed_receipt(
    State(state): State<AppState>,
    Path((org, project, operation)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    use ovg_storage::editing::{EditScope, Guard};
    let raw = access(&headers)?;
    let (client, issuer, _) = config(&state)?;
    let pool = database(&state)?;
    let actor = mobile::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    if !mobile_operation(&operation, actor.session_id) {
        return Err(IdentityError::Http(
            StatusCode::NOT_FOUND,
            "receipt not found",
        ));
    }
    let mut edit =
        EditScope::begin_mobile(pool, org, project, &client, raw, Guard::ReadScopedAllowed)
            .await
            .map_err(edit_error)?;
    let value = edit.managed_receipt(&operation).await.map_err(edit_error)?;
    let signed = signed_mobile_receipt(&issuer, org, project, &actor, value)?;
    edit.commit().await.map_err(edit_error)?;
    Ok(no_store(signed))
}

async fn mobile_plugin_document(
    State(state): State<AppState>,
    Path((org, project, manifest, host)): Path<(Uuid, Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let value = crate::extensions::runtime_v2::mobile_document(&state, read, manifest, &host)
        .await
        .map_err(plugin_error)?;
    Ok(no_store(value))
}
async fn mobile_plugin_invoke(
    State(state): State<AppState>,
    Path((org, project, manifest, host)): Path<(Uuid, Uuid, Uuid, String)>,
    headers: HeaderMap,
    Json(value): Json<Value>,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    Ok(no_store(
        crate::extensions::runtime_v2::mobile_invoke(&state, read, manifest, &host, value)
            .await
            .map_err(plugin_error)?,
    ))
}
fn plugin_error(e: crate::extensions::ExtensionError) -> IdentityError {
    use axum::response::IntoResponse;
    IdentityError::Http(e.into_response().status(), "mobile plugin request rejected")
}

async fn mobile_tilesets(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let value = ovg_storage::tilesets::list(&mut read).await?;
    let items = value["items"].as_array().ok_or_else(unavailable)?;
    if items.len() > 500 {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "tileset catalog limit",
        ));
    }
    let items:Vec<_>=items.iter().map(|r|json!({"id":r["id"],"name":r["name"],"tile_count":r["tile_count"],"byte_size":r["byte_size"]})).collect();
    read.commit().await?;
    Ok(no_store(
        json!({"items":items,"organization_id":org,"project_id":project}),
    ))
}
async fn mobile_tileset_manifest(
    State(state): State<AppState>,
    Path((org, project, id)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let manifest = ovg_storage::tilesets::manifest(&mut read, id)
        .await?
        .ok_or(IdentityError::Http(
            StatusCode::NOT_FOUND,
            "tileset not found",
        ))?;
    if serde_json::to_vec(&manifest)
        .map_err(|_| unavailable())?
        .len()
        > 512 * 1024
    {
        return Err(IdentityError::Http(
            StatusCode::PAYLOAD_TOO_LARGE,
            "manifest limit",
        ));
    }
    read.commit().await?;
    Ok(no_store(
        json!({"tileset_id":id,"organization_id":org,"project_id":project,"manifest":manifest}),
    ))
}

async fn mobile_ai_context(
    State(state): State<AppState>,
    Path((org, project)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<PrivateJson<Value>, IdentityError> {
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let pool = database(&state)?;
    let actor = mobile::authenticate(pool, &client, raw)
        .await
        .map_err(map_error)?;
    let read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        pool, org, project, &client, raw,
    )
    .await?;
    let allowed = std::env::var("OVG_MOBILE_AI_ALLOWED_USERS")
        .ok()
        .is_some_and(|v| v.split(',').any(|x| x.trim() == actor.user_id.to_string()));
    if !allowed {
        return Err(IdentityError::Http(
            StatusCode::FORBIDDEN,
            "mobile AI not enrolled",
        ));
    }
    read.commit().await?;
    Ok(no_store(
        json!({"user_id":actor.user_id,"session_id":actor.session_id,"organization_id":org,"project_id":project,"profile":"mobile_metadata_only"}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MobileTileQuery {
    uri: String,
}
async fn mobile_tile_preview(
    State(state): State<AppState>,
    Path((org, project, id)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
    Query(q): Query<MobileTileQuery>,
) -> Result<PrivateJson<Value>, IdentityError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if !crate::tilesets_codec::is_valid_tile_uri(&q.uri) || !q.uri.ends_with(".glb") {
        return Err(IdentityError::InvalidPayload);
    }
    let raw = access(&headers)?;
    let (client, _, _) = config(&state)?;
    let mut read = ovg_storage::catalog::ProjectRead::begin_mobile_unrestricted(
        database(&state)?,
        org,
        project,
        &client,
        raw,
    )
    .await?;
    let (hash, bytes) = ovg_storage::tilesets::get_tile_payload(&mut read, id, &q.uri)
        .await?
        .ok_or(IdentityError::Http(StatusCode::NOT_FOUND, "tile not found"))?;
    if bytes.len() > 10 * 1024 * 1024
        || crate::tilesets::sha256_hex(&bytes) != hash
        || crate::tilesets_codec::validate_glb_bytes(q.uri.rsplit('/').next().unwrap_or(""), &bytes)
            .is_err()
    {
        return Err(IdentityError::InvalidPayload);
    }
    read.commit().await?;
    Ok(no_store(
        json!({"tileset_id":id,"uri":q.uri,"sha256":hash,"glb":STANDARD.encode(bytes)}),
    ))
}
