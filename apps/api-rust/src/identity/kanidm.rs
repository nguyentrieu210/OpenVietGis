//! First-party Kanidm interaction. All provider transaction state and tokens stay
//! on the server. The final authorization code is redeemed by the existing
//! OIDC callback/session owner, not by a parallel identity store.
use super::{
    complete_login, constant_time_eq, oidc_tx_secret, session_cookie, sign_oidc_transaction,
    IdentityError, OidcTransaction,
};
use crate::AppState;
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use ovg_core::AppError;
use ovg_storage::identity;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore};
use url::Url;

const COOKIE: &str = "__Host-ovg_kanidm_flow";
const TTL: Duration = Duration::from_secs(300);
const MAX_FLOWS: usize = 128;
const MAX_STARTS_PER_MINUTE: usize = 60;
const MAX_STEPS: u8 = 10;
const MAX_REPLY: usize = 128 * 1024;
const SESSION_HEADER: &str = "x-kanidm-auth-session-id";

fn error(status: StatusCode, detail: &'static str) -> IdentityError {
    IdentityError::Http(status, detail)
}
fn denied() -> IdentityError {
    error(StatusCode::UNAUTHORIZED, "Authentication failed")
}
fn unavailable() -> IdentityError {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Internal sign-in unavailable",
    )
}
fn upstream_error() -> IdentityError {
    error(StatusCode::BAD_GATEWAY, "Identity service unavailable")
}
fn stale() -> IdentityError {
    error(
        StatusCode::CONFLICT,
        "Sign-in expired or already in progress",
    )
}

#[derive(Clone)]
pub(crate) struct FlowStore {
    client: reqwest::Client,
    inner: Arc<Mutex<Store>>,
    concurrent: Arc<Semaphore>,
}
#[derive(Default)]
struct Store {
    flows: HashMap<String, Entry>,
    starts: VecDeque<Instant>,
}
struct Entry {
    flow: Arc<Mutex<Flow>>,
}
struct Flow {
    expires: Instant,
    steps: u8,
    remember_me: Option<bool>,
    upstream: Option<String>,
    phase: Option<Phase>,
}
enum Phase {
    // Every email receives the same password challenge before any identity lookup.
    // This avoids disclosing registered email addresses through the public start route.
    EmailPassword(String),
    Choose(Vec<Method>),
    Challenge(Vec<Kind>),
    Consent {
        token: String,
        consent: String,
        tx: OidcTransaction,
    },
}
impl FlowStore {
    pub(crate) fn new() -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(12))
            .pool_max_idle_per_host(4)
            .build()
            .map_err(|_| AppError::internal("Kanidm HTTP transport initialization failed"))?;
        Ok(Self {
            client,
            inner: Arc::new(Mutex::new(Store::default())),
            concurrent: Arc::new(Semaphore::new(16)),
        })
    }
    async fn forget(&self, id: &str) {
        self.inner.lock().await.flows.remove(id);
    }
    async fn get(&self, id: &str) -> Result<Arc<Mutex<Flow>>, IdentityError> {
        let store = self.inner.lock().await;
        store
            .flows
            .get(id)
            .map(|e| e.flow.clone())
            .ok_or_else(stale)
    }
    async fn reserve_start(&self) -> Result<(), IdentityError> {
        let mut store = self.inner.lock().await;
        let now = Instant::now();
        store
            .starts
            .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if store.flows.len() >= MAX_FLOWS || store.starts.len() >= MAX_STARTS_PER_MINUTE {
            return Err(error(StatusCode::TOO_MANY_REQUESTS, "Try again later"));
        }
        store.starts.push_back(now);
        Ok(())
    }
    async fn insert(&self, id: String, flow: Flow) -> Result<(), IdentityError> {
        let mut store = self.inner.lock().await;
        if store.flows.len() >= MAX_FLOWS || store.flows.contains_key(&id) {
            return Err(error(StatusCode::TOO_MANY_REQUESTS, "Try again later"));
        }
        store.flows.insert(
            id,
            Entry {
                flow: Arc::new(Mutex::new(flow)),
            },
        );
        Ok(())
    }
}

// All network destinations are derived from the operator's configured issuer,
// never from browser input, a discovery redirect, or an upstream error string.
struct Provider {
    origin: String,
    issuer: String,
    client_id: String,
    redirect_uri: String,
    web_origin: String,
    webauthn: bool,
}
fn https_url(raw: &str) -> Option<Url> {
    let u = Url::parse(raw).ok()?;
    (u.scheme() == "https"
        && u.host_str().is_some()
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none())
    .then_some(u)
}
fn provider(state: &AppState) -> Result<Provider, IdentityError> {
    let c = &state.config;
    if !c.kanidm_headless_enabled
        || !c.session_cookie_secure
        || state.db_pool.is_none()
        || oidc_tx_secret(state).is_err()
    {
        return Err(unavailable());
    }
    let p = c.oidc_providers.get("kanidm").ok_or_else(unavailable)?;
    let issuer = https_url(&p.issuer).ok_or_else(unavailable)?;
    let web = https_url(&c.web_base_url).ok_or_else(unavailable)?;
    let api = https_url(&c.api_public_base_url).ok_or_else(unavailable)?;
    if web.path() != "/"
        || api.path() != "/"
        || web.origin() != api.origin()
        || p.client_id.is_empty()
        || p.client_id.len() > 128
        || !p
            .client_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || issuer.path() != format!("/oauth2/openid/{}", p.client_id)
        || p.client_secret.as_ref().is_none_or(String::is_empty)
    {
        return Err(unavailable());
    }
    Ok(Provider {
        origin: issuer.origin().ascii_serialization(),
        issuer: p.issuer.clone(),
        client_id: p.client_id.clone(),
        redirect_uri: format!(
            "{}/api/v1/auth/callback/kanidm",
            api.origin().ascii_serialization()
        ),
        web_origin: web.origin().ascii_serialization(),
        // WebAuthn must use the exact configured RP origin, including port.
        webauthn: issuer.origin() == web.origin(),
    })
}
pub(crate) fn available(state: &AppState) -> bool {
    provider(state).is_ok()
}
fn check_browser(p: &Provider, h: &HeaderMap) -> Result<(), IdentityError> {
    let get = |name: &str| h.get(name).and_then(|v| v.to_str().ok());
    if get("origin") != Some(p.web_origin.as_str())
        || get("x-openvietgis-auth") != Some("headless-v1")
        || get("sec-fetch-site").is_some_and(|v| v != "same-origin")
        || h.contains_key(header::AUTHORIZATION)
    {
        return Err(error(StatusCode::FORBIDDEN, "Invalid sign-in origin"));
    }
    Ok(())
}
fn flow_id(headers: &HeaderMap) -> Option<String> {
    let s = session_cookie(headers, COOKIE)?;
    (s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| s.to_owned())
}
fn flow_cookie(id: &str, age: u64) -> String {
    format!("{COOKIE}={id}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={age}")
}
fn response(data: Value, cookie: Option<&str>) -> Response {
    let mut r = Json(data).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(cookie) = cookie.and_then(|c| HeaderValue::from_str(c).ok()) {
        r.headers_mut().append(header::SET_COOKIE, cookie);
    }
    r
}
fn terminal_error(e: IdentityError) -> Response {
    let mut r = e.into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&flow_cookie("", 0)) {
        r.headers_mut().append(header::SET_COOKIE, v);
    }
    r
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    Password,
    #[serde(rename = "passwordmfa")]
    PasswordMfa,
    PasswordBackupCode,
    PasswordSecurityKey,
    Passkey,
}
impl Method {
    fn allowed(self, webauthn: bool) -> bool {
        webauthn || !matches!(self, Self::Passkey | Self::PasswordSecurityKey)
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Password,
    Totp,
    BackupCode,
    Passkey,
    SecurityKey,
}
impl Kind {
    fn webauthn(self) -> bool {
        matches!(self, Self::Passkey | Self::SecurityKey)
    }
}
#[derive(Deserialize)]
struct WireReply {
    state: WireState,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum WireState {
    Choose(Vec<Value>),
    Continue(Vec<Value>),
    Denied(#[serde(deserialize_with = "discard_reason")] ()),
    Success(String),
}
fn discard_reason<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    let _ = serde::de::IgnoredAny::deserialize(d)?;
    Ok(())
}
struct AuthResult {
    state: WireState,
    session: Option<String>,
}
struct UpstreamResponse {
    location: Option<String>,
    session: Option<String>,
    body: Vec<u8>,
}
async fn bounded_reply(
    request: reqwest::RequestBuilder,
) -> Result<UpstreamResponse, IdentityError> {
    let mut r = request.send().await.map_err(|_| upstream_error())?;
    if r.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "Try again later"));
    }
    if !r.status().is_success() && r.status() != StatusCode::FOUND {
        return Err(if r.status().is_client_error() {
            denied()
        } else {
            upstream_error()
        });
    }
    let location = r
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let session = r
        .headers()
        .get(SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 4096)
        .map(str::to_owned);
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| upstream_error())? {
        if chunk.len() > MAX_REPLY.saturating_sub(body.len()) {
            return Err(upstream_error());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(UpstreamResponse {
        location,
        session,
        body,
    })
}
async fn auth(
    client: &reqwest::Client,
    p: &Provider,
    session: Option<&str>,
    step: Value,
) -> Result<AuthResult, IdentityError> {
    let mut r = client
        .post(format!("{}/v1/auth", p.origin))
        .json(&json!({ "step": step }));
    if let Some(session) = session {
        r = r.header(SESSION_HEADER, session);
    }
    let reply = bounded_reply(r).await?;
    if reply.location.is_some() {
        return Err(upstream_error());
    }
    let decoded: WireReply = serde_json::from_slice(&reply.body).map_err(|_| upstream_error())?;
    Ok(AuthResult {
        state: decoded.state,
        session: reply.session,
    })
}
fn methods(values: Vec<Value>, webauthn: bool) -> Vec<Method> {
    let mut out = Vec::new();
    for v in values {
        if let Ok(m) = serde_json::from_value::<Method>(v) {
            if m.allowed(webauthn) && !out.contains(&m) {
                out.push(m);
            }
        }
    }
    out
}
fn challenges(
    values: Vec<Value>,
    webauthn: bool,
) -> Result<(Vec<Kind>, Vec<Value>), IdentityError> {
    let mut kinds = Vec::new();
    let mut public = Vec::new();
    for v in values {
        let (name, data) = if let Some(name) = v.as_str() {
            (name, None)
        } else if let Some(o) = v.as_object().filter(|o| o.len() == 1) {
            let (name, value) = o.iter().next().ok_or_else(upstream_error)?;
            (name.as_str(), Some(value))
        } else {
            continue;
        };
        let Ok(kind) = serde_json::from_value::<Kind>(json!(name)) else {
            continue;
        };
        if kinds.contains(&kind) {
            continue;
        }
        if kind.webauthn() {
            if !webauthn {
                continue;
            }
            let options = data
                .and_then(|x| x.get("publicKey"))
                .filter(|x| x.is_object())
                .ok_or_else(upstream_error)?;
            public.push(json!({"kind":kind,"public_key":options}));
        } else if data.is_none() {
            public.push(json!({"kind":kind}));
        } else {
            continue;
        }
        kinds.push(kind);
    }
    if kinds.is_empty() {
        return Err(denied());
    }
    Ok((kinds, public))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    username: String,
    #[serde(default)]
    remember_me: Option<bool>,
    #[serde(default)]
    email_login: bool,
}
#[derive(Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Select { method: Method },
    Credential { kind: Kind, value: Value },
    Consent { allow: bool },
}
fn credential(kind: Kind, value: Value) -> Result<Value, IdentityError> {
    match kind {
        Kind::Password => {
            let s = value
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 4096)
                .ok_or(IdentityError::InvalidPayload)?;
            Ok(json!({"password":s}))
        }
        Kind::Totp => {
            let s = value
                .as_str()
                .filter(|s| (6..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
                .ok_or(IdentityError::InvalidPayload)?;
            let n = s
                .parse::<u32>()
                .map_err(|_| IdentityError::InvalidPayload)?;
            Ok(json!({"totp":n}))
        }
        Kind::BackupCode => {
            let s = value
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
                .ok_or(IdentityError::InvalidPayload)?;
            Ok(json!({"backupcode":s}))
        }
        Kind::Passkey | Kind::SecurityKey => {
            if value.get("type").and_then(Value::as_str) != Some("public-key")
                || !value.get("response").is_some_and(Value::is_object)
                || value
                    .get("id")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                || value
                    .get("rawId")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
            {
                return Err(IdentityError::InvalidPayload);
            }
            let name = if kind == Kind::Passkey {
                "passkey"
            } else {
                "securitykey"
            };
            Ok(json!({(name):value}))
        }
    }
}
async fn logout_provider(client: &reqwest::Client, origin: &str, token: &str) {
    // The browser never receives this temporary provider session.
    let _ = client
        .get(format!("{origin}/v1/logout"))
        .bearer_auth(token)
        .send()
        .await;
}

async fn discard_flow(state: &AppState, p: &Provider, id: &str) -> Result<(), IdentityError> {
    if let Ok(entry) = state.kanidm_flows.get(id).await {
        let mut flow = entry.try_lock_owned().map_err(|_| stale())?;
        let phase = flow.phase.take();
        state.kanidm_flows.forget(id).await;
        if let Some(Phase::Consent { token, .. }) = phase {
            logout_provider(&state.kanidm_flows.client, &p.origin, &token).await;
        }
    }
    Ok(())
}
async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Start>,
) -> Result<Response, IdentityError> {
    let p = provider(&state)?;
    check_browser(&p, &headers)?;
    let username = body.username.trim();
    if username.is_empty() || username.len() > 256 || username.chars().any(char::is_control) {
        return Err(IdentityError::InvalidPayload);
    }
    let _permit = state
        .kanidm_flows
        .concurrent
        .clone()
        .try_acquire_owned()
        .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "Try again later"))?;
    if let Some(id) = flow_id(&headers) {
        discard_flow(&state, &p, &id).await?;
    }
    state.kanidm_flows.reserve_start().await?;
    let (phase, upstream, out) = if body.email_login {
        if !username.contains('@') { return Err(IdentityError::InvalidPayload); }
        (Phase::EmailPassword(username.to_owned()), None,
            json!({"phase":"challenge","challenges":[{"kind":"password"}]}))
    } else {
        let reply = auth(
            &state.kanidm_flows.client, &p, None,
            json!({"init2":{"username":username,"issue":"token","privileged":false}}),
        ).await?;
        let WireState::Choose(choices) = reply.state else { return Err(denied()); };
        let choices = methods(choices, p.webauthn);
        if choices.is_empty() { return Err(denied()); }
        let upstream = reply.session.ok_or_else(upstream_error)?;
        let out = json!({"phase":"choose","methods":choices});
        (Phase::Choose(choices), Some(upstream), out)
    };
    let id = identity::random_urlsafe_token(32)?;
    let deadline = Instant::now() + TTL;
    state
        .kanidm_flows
        .insert(
            id.clone(),
            Flow {
                expires: deadline,
                steps: 0,
                remember_me: body.remember_me,
                upstream,
                phase: Some(phase),
            },
        )
        .await?;
    // A consent-stage provider token must not remain active after the flow
    // expires. Each task is bounded by the same store limit and lifetime.
    let store = state.kanidm_flows.clone();
    let cleanup_id = id.clone();
    let origin = p.origin.clone();
    tokio::spawn(async move {
        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
        if let Ok(entry) = store.get(&cleanup_id).await {
            let mut flow = entry.lock().await;
            let phase = flow.phase.take();
            store.forget(&cleanup_id).await;
            drop(flow);
            if let Some(Phase::Consent { token, .. }) = phase {
                logout_provider(&store.client, &origin, &token).await;
            }
        }
    });
    Ok(response(out, Some(&flow_cookie(&id, TTL.as_secs()))))
}

async fn oidc_transaction(
    client: &reqwest::Client,
    p: &Provider,
    remember_me: Option<bool>,
) -> Result<OidcTransaction, IdentityError> {
    let reply =
        bounded_reply(client.get(format!("{}/.well-known/openid-configuration", p.issuer))).await?;
    let doc: Value = serde_json::from_slice(&reply.body).map_err(|_| upstream_error())?;
    let token_endpoint = format!("{}/oauth2/token", p.origin);
    let jwks_uri = format!("{}/public_key.jwk", p.issuer);
    if reply.location.is_some()
        || doc["issuer"].as_str() != Some(p.issuer.as_str())
        || doc["token_endpoint"].as_str() != Some(token_endpoint.as_str())
        || doc["jwks_uri"].as_str() != Some(jwks_uri.as_str())
    {
        return Err(upstream_error());
    }
    Ok(OidcTransaction {
        state: identity::random_urlsafe_token(32)?,
        provider: "kanidm".into(),
        mode: "login".into(),
        return_to: "/app".into(),
        action: None,
        user_id: None,
        session_id: None,
        remember_me,
        nonce: identity::random_urlsafe_token(32)?,
        code_verifier: identity::random_urlsafe_token(48)?,
        redirect_uri: p.redirect_uri.clone(),
        token_endpoint,
        jwks_uri,
        exp: Utc::now().timestamp() + TTL.as_secs() as i64,
    })
}
fn validate_callback(location: &str, tx: &OidcTransaction) -> Result<Uri, IdentityError> {
    let u = Url::parse(location).map_err(|_| denied())?;
    let expected = Url::parse(&tx.redirect_uri).map_err(|_| unavailable())?;
    if u.origin() != expected.origin()
        || u.path() != expected.path()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
    {
        return Err(denied());
    }
    let mut states = Vec::new();
    let mut codes = Vec::new();
    for (k, v) in u.query_pairs() {
        match k.as_ref() {
            "state" => states.push(v.into_owned()),
            "code" => codes.push(v.into_owned()),
            "error" => return Err(denied()),
            _ => {}
        }
    }
    if states.len() != 1
        || codes.len() != 1
        || codes[0].is_empty()
        || codes[0].len() > 16384
        || !constant_time_eq(states[0].as_bytes(), tx.state.as_bytes())
    {
        return Err(denied());
    }
    format!("{}?{}", u.path(), u.query().unwrap_or_default())
        .parse()
        .map_err(|_| denied())
}
async fn finalize(
    state: &AppState,
    tx: &OidcTransaction,
    location: &str,
) -> Result<Response, IdentityError> {
    let uri = validate_callback(location, tx)?;
    let signed = sign_oidc_transaction(tx, oidc_tx_secret(state)?)?;
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        HeaderValue::from_str(&format!("{}={signed}", super::OIDC_TX_COOKIE_NAME))
            .map_err(|_| unavailable())?,
    );
    // Use the exact existing OIDC code redemption, signature/issuer/nonce
    // checks, identity mapping and database-backed session issuance.
    let completed = complete_login(State(state.clone()), Path("kanidm".into()), uri, h).await?;
    let prefix = format!("{}=", state.config.session_cookie_name);
    if completed.status() != StatusCode::FOUND
        || !completed
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .any(|v| {
                v.to_str()
                    .is_ok_and(|s| s.starts_with(&prefix) && !s.starts_with(&format!("{prefix};")))
            })
    {
        return Err(denied());
    }
    let mut out = response(json!({"phase":"complete"}), Some(&flow_cookie("", 0)));
    for cookie in completed.headers().get_all(header::SET_COOKIE) {
        out.headers_mut().append(header::SET_COOKIE, cookie.clone());
    }
    Ok(out)
}

enum Next {
    Continue(Phase, Value),
    Done(Response),
}
async fn authorize(
    state: &AppState,
    p: &Provider,
    token: &str,
    deadline: Instant,
    remember_me: Option<bool>,
) -> Result<Next, IdentityError> {
    let client = &state.kanidm_flows.client;
    let tx = oidc_transaction(client, p, remember_me).await?;
    let code_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(tx.code_verifier.as_bytes()));
    let reply = bounded_reply(client.post(format!("{}/oauth2/authorise", p.origin)).bearer_auth(token)
        .json(&json!({"response_type":"code","client_id":p.client_id,"redirect_uri":tx.redirect_uri,
            "scope":"openid email profile","state":tx.state,"nonce":tx.nonce,
            "code_challenge":code_challenge,"code_challenge_method":"S256"}))).await?;
    if Instant::now() >= deadline {
        return Err(stale());
    }
    if let Some(location) = reply.location {
        let result = finalize(state, &tx, &location).await;
        return result.map(Next::Done);
    }
    let data: Value = serde_json::from_slice(&reply.body).map_err(|_| upstream_error())?;
    let c = data.get("ConsentRequested").ok_or_else(denied)?;
    let consent = c
        .get("consent_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 16384)
        .ok_or_else(upstream_error)?
        .to_owned();
    // Only the fixed scopes of this configured first-party OAuth client may be
    // presented. An unexpected scope is a configuration error, not approval.
    let scopes: Vec<String> =
        serde_json::from_value(c["scopes"].clone()).map_err(|_| upstream_error())?;
    if scopes.is_empty()
        || scopes
            .iter()
            .any(|s| !matches!(s.as_str(), "openid" | "email" | "profile"))
    {
        return Err(denied());
    }
    Ok(Next::Continue(
        Phase::Consent {
            token: token.to_owned(),
            consent,
            tx,
        },
        json!({"phase":"consent","scopes":scopes}),
    ))
}
async fn advance(
    state: &AppState,
    p: &Provider,
    flow: &mut Flow,
    step: Step,
) -> Result<Next, IdentityError> {
    let phase = flow.phase.take().ok_or_else(stale)?;
    let submitted_credential = matches!(&step, Step::Credential { .. });
    let client = &state.kanidm_flows.client;
    let auth_step = match (phase, step) {
        (Phase::EmailPassword(email), Step::Credential { kind: Kind::Password, value }) => {
            let answer = credential(Kind::Password, value)?;
            let db = state.db_pool.as_ref().ok_or_else(unavailable)?;
            let subject = identity::verified_provider_subject_for_email(db, &p.issuer, &email)
                .await?.ok_or_else(denied)?;
            let account = uuid::Uuid::parse_str(&subject).map_err(|_| denied())?.to_string();
            // The verified email is only a lookup hint. Kanidm still authenticates
            // the same stable provider subject and enforces its own credential policy.
            let started = auth(client, p, None,
                json!({"init2":{"username":account,"issue":"token","privileged":false}})).await?;
            let WireState::Choose(offered) = started.state else { return Err(denied()); };
            let choices = methods(offered, p.webauthn);
            let method = [Method::Password, Method::PasswordMfa, Method::PasswordBackupCode, Method::PasswordSecurityKey]
                .into_iter().find(|m| choices.contains(m)).ok_or_else(denied)?;
            let upstream = started.session.ok_or_else(upstream_error)?;
            let selected = auth(client, p, Some(&upstream), json!({"begin":method})).await?;
            let WireState::Continue(offered) = selected.state else { return Err(denied()); };
            let (kinds, _) = challenges(offered, p.webauthn)?;
            // Do not expose account-specific MFA choices before a password has
            // been verified. Non-password-first policies retain the legacy path.
            if !kinds.contains(&Kind::Password) { return Err(denied()); }
            flow.upstream = Some(selected.session.ok_or_else(upstream_error)?);
            json!({"cred":answer})
        }
        (Phase::Choose(choices), Step::Select { method })
            if choices.contains(&method) && method.allowed(p.webauthn) =>
        {
            json!({"begin":method})
        }
        (Phase::Challenge(kinds), Step::Credential { kind, value })
            if kinds.contains(&kind) && (!kind.webauthn() || p.webauthn) =>
        {
            json!({"cred":credential(kind,value)?})
        }
        (Phase::Consent { token, consent, tx }, Step::Consent { allow }) => {
            if !allow {
                let _ = bounded_reply(
                    client
                        .post(format!("{}/oauth2/authorise/reject", p.origin))
                        .bearer_auth(&token)
                        .form(&[("token", consent.as_str())]),
                )
                .await;
                logout_provider(client, &p.origin, &token).await;
                return Err(denied());
            }
            let result = async {
                let r = bounded_reply(
                    client
                        .post(format!("{}/oauth2/authorise/permit", p.origin))
                        .bearer_auth(&token)
                        .json(&consent),
                )
                .await?;
                let loc = r.location.ok_or_else(denied)?;
                if Instant::now() >= flow.expires {
                    return Err(stale());
                }
                finalize(state, &tx, &loc).await.map(Next::Done)
            }
            .await;
            logout_provider(client, &p.origin, &token).await;
            return result;
        }
        (Phase::Consent { token, .. }, _) => {
            logout_provider(client, &p.origin, &token).await;
            return Err(IdentityError::InvalidPayload);
        }
        _ => return Err(IdentityError::InvalidPayload),
    };
    let upstream = flow.upstream.as_deref().ok_or_else(stale)?;
    let reply = auth(client, p, Some(upstream), auth_step).await?;
    match reply.state {
        WireState::Continue(values) => {
            if Instant::now() >= flow.expires {
                return Err(stale());
            }
            flow.upstream = Some(reply.session.ok_or_else(upstream_error)?);
            let (kinds, public) = challenges(values, p.webauthn)?;
            Ok(Next::Continue(
                Phase::Challenge(kinds),
                json!({"phase":"challenge","challenges":public}),
            ))
        }
        WireState::Success(token) => {
            if token.is_empty() || token.len() > 16384 {
                return Err(upstream_error());
            }
            if !submitted_credential {
                logout_provider(client, &p.origin, &token).await;
                return Err(denied());
            }
            flow.upstream = None;
            let result = if Instant::now() >= flow.expires {
                Err(stale())
            } else {
                authorize(state, p, &token, flow.expires, flow.remember_me).await
            };
            if !matches!(&result, Ok(Next::Continue(Phase::Consent { .. }, _))) {
                logout_provider(client, &p.origin, &token).await;
            }
            result
        }
        WireState::Choose(_) | WireState::Denied(()) => Err(denied()),
    }
}
async fn step(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Step>,
) -> Result<Response, IdentityError> {
    let p = provider(&state)?;
    check_browser(&p, &headers)?;
    let _permit = state
        .kanidm_flows
        .concurrent
        .clone()
        .try_acquire_owned()
        .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "Try again later"))?;
    let id = flow_id(&headers).ok_or_else(stale)?;
    let entry = state.kanidm_flows.get(&id).await?;
    let mut flow = entry.try_lock_owned().map_err(|_| stale())?;
    if flow.expires <= Instant::now() || flow.steps >= MAX_STEPS {
        let phase = flow.phase.take();
        state.kanidm_flows.forget(&id).await;
        if let Some(Phase::Consent { token, .. }) = phase {
            logout_provider(&state.kanidm_flows.client, &p.origin, &token).await;
        }
        return Ok(terminal_error(stale()));
    }
    flow.steps += 1;
    match advance(&state, &p, &mut flow, body).await {
        Ok(Next::Continue(phase, data)) => {
            flow.phase = Some(phase);
            Ok(response(data, None))
        }
        Ok(Next::Done(r)) => {
            state.kanidm_flows.forget(&id).await;
            Ok(r)
        }
        Err(e) => {
            state.kanidm_flows.forget(&id).await;
            Ok(terminal_error(e))
        }
    }
}
async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, IdentityError> {
    let p = provider(&state)?;
    check_browser(&p, &headers)?;
    if let Some(id) = flow_id(&headers) {
        discard_flow(&state, &p, &id).await?;
    }
    Ok(response(
        json!({"phase":"cancelled"}),
        Some(&flow_cookie("", 0)),
    ))
}
pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/kanidm/start", post(start))
        .route("/auth/kanidm/step", post(step))
        .route("/auth/kanidm/cancel", post(cancel))
        .layer(DefaultBodyLimit::max(32 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_method_filter_preserves_mfa_and_requires_origin_for_webauthn() {
        let choices = vec![
            json!("anonymous"),
            json!("password"),
            json!("passwordmfa"),
            json!("passwordbackupcode"),
            json!("passkey"),
            json!("passwordsecuritykey"),
            json!("oauth2trust"),
        ];
        let filtered = methods(choices.clone(), false);
        assert_eq!(filtered.len(), 3);
        assert!(filtered.contains(&Method::PasswordMfa));
        assert_eq!(methods(choices, true).len(), 5);
    }
    #[test]
    fn challenges_are_only_public_provider_choices() {
        let values = vec![
            json!("totp"),
            json!({"passkey":{"publicKey":{"challenge":"fixture"}}}),
            json!("anonymous"),
        ];
        let (kinds, public) =
            challenges(values.clone(), false).unwrap_or_else(|_| panic!("challenge rejected"));
        assert!(kinds == vec![Kind::Totp]);
        assert_eq!(public, vec![json!({"kind":"totp"})]);
        let (_, public) = challenges(values, true).unwrap_or_else(|_| panic!("challenge rejected"));
        assert_eq!(public.len(), 2);
        assert!(challenges(vec![json!("anonymous")], true).is_err());
    }
    #[test]
    fn credentials_and_callback_are_bounded_and_bound_to_state() {
        assert!(credential(Kind::Totp, json!("123abc")).is_err());
        assert_eq!(
            credential(Kind::Totp, json!("012345")).ok(),
            Some(json!({"totp":12345}))
        );
        assert!(credential(Kind::Passkey, json!({"type":"public-key"})).is_err());
        let tx = OidcTransaction {
            state: "fixture-state".into(),
            provider: "kanidm".into(),
            mode: "login".into(),
            return_to: "/app".into(),
            action: None,
            user_id: None,
            session_id: None,
            remember_me: None,
            nonce: "fixture".into(),
            code_verifier: "fixture".into(),
            redirect_uri: "https://ovg.example.invalid/api/v1/auth/callback/kanidm".into(),
            token_endpoint: "https://id.example.invalid/oauth2/token".into(),
            jwks_uri: "https://id.example.invalid/jwks".into(),
            exp: i64::MAX,
        };
        assert!(validate_callback("https://ovg.example.invalid/api/v1/auth/callback/kanidm?state=fixture-state&code=fixture",&tx).is_ok());
        for bad in [
            "https://other.invalid/api/v1/auth/callback/kanidm?state=fixture-state&code=fixture",
            "https://ovg.example.invalid/api/v1/auth/callback/google?state=fixture-state&code=fixture",
            "https://ovg.example.invalid/api/v1/auth/callback/kanidm?state=wrong&code=fixture",
            "https://ovg.example.invalid/api/v1/auth/callback/kanidm?state=fixture-state&code=one&code=two",
        ] { assert!(validate_callback(bad,&tx).is_err()); }
    }
    #[test]
    fn origin_and_cookie_fail_closed() {
        let p = Provider {
            origin: "https://identity.invalid".into(),
            issuer: "https://identity.invalid/oauth2/openid/test".into(),
            client_id: "test".into(),
            redirect_uri: "https://ovg.example.invalid/api/v1/auth/callback/kanidm".into(),
            web_origin: "https://ovg.example.invalid".into(),
            webauthn: false,
        };
        let mut h = HeaderMap::new();
        assert!(check_browser(&p, &h).is_err());
        h.insert(
            "origin",
            HeaderValue::from_static("https://ovg.example.invalid"),
        );
        h.insert(
            "x-openvietgis-auth",
            HeaderValue::from_static("headless-v1"),
        );
        assert!(check_browser(&p, &h).is_ok());
        h.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert!(check_browser(&p, &h).is_err());
        assert!(flow_cookie("fixture", 300).contains("HttpOnly; Secure; SameSite=Strict"));
    }
}
