//! Native replacement candidate for `apps/mcp/bridge_http.py`: loopback HTTP relay and partner
//! plugin host for the paired live-workspace mode. Never exposed without release review.
//! Config: OVG_HOST_ORIGIN (default https://openvietgis.cloud), OVG_RELAY_LISTEN (loopback only,
//! default 127.0.0.1:9186), OVG_BRIDGE_PLUGIN_DIR (directory holding index.html, plugin.js, style.css),
//! OVG_PARTNER_SDK_PATH (approved partner SDK file). UNVERIFIED: not compiled or run in this pass.
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use openvietgis_mcp_rust::{relay::{Fail, Relay}, strict};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::{Arc, Mutex}, time::Instant};

#[derive(Clone)]
struct App { relay: Arc<Mutex<Relay>>, clock: Instant, origin: Arc<String> }
impl App {
    fn now(&self) -> u64 { self.clock.elapsed().as_millis().try_into().unwrap_or(u64::MAX) }
    fn relay(&self) -> Result<std::sync::MutexGuard<'_, Relay>, Fail> { self.relay.lock().map_err(|_| (503, "Relay unavailable".to_string())) }
}
struct Failure(Fail);
impl From<Fail> for Failure { fn from(f: Fail) -> Self { Self(f) } }
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (StatusCode::from_u16(self.0.0).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(json!({"error":self.0.1}))).into_response()
    }
}
type Reply = Result<Json<Value>, Failure>;

fn body(h: &HeaderMap, bytes: &Bytes) -> Result<Value, Failure> {
    if h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).and_then(|v| v.split(';').next()) != Some("application/json") {
        return Err(Failure((415, "JSON required".into())));
    }
    strict::object(bytes).map_err(|(s, m)| Failure((s, m.into())))
}
fn token(h: &HeaderMap) -> Result<&str, Failure> {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).filter(|t| (20..=128).contains(&t.len()))
        .ok_or(Failure((404, "Session unavailable".into())))
}

async fn create(State(a): State<App>, h: HeaderMap, b: Bytes) -> Reply {
    // Only the sandboxed partner plugin (opaque origin) may open an empty, bounded session.
    if h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some("null") { return Err(Failure((403, "Open from the sandboxed plugin".into()))); }
    body(&h, &b)?;
    Ok(Json(a.relay()?.create(a.now())?))
}
async fn poll(State(a): State<App>, Path(sid): Path<String>, h: HeaderMap, b: Bytes) -> Reply { body(&h, &b)?; Ok(Json(a.relay()?.poll(&sid, token(&h)?, a.now())?)) }
async fn ping(State(a): State<App>, Path(sid): Path<String>, h: HeaderMap, b: Bytes) -> Reply { body(&h, &b)?; Ok(Json(a.relay()?.ping(&sid, token(&h)?, a.now())?)) }
// The partner plugin closes with a body-less POST (as the retired Python relay accepted): no body is parsed.
async fn close(State(a): State<App>, Path(sid): Path<String>, h: HeaderMap) -> Reply { Ok(Json(a.relay()?.close(&sid, token(&h)?, a.now())?)) }
async fn submit(State(a): State<App>, Path(sid): Path<String>, h: HeaderMap, b: Bytes) -> Reply {
    let v = body(&h, &b)?;
    let method = v["method"].as_str().ok_or(Failure((422, "Invalid method".into())))?;
    let out = a.relay()?.submit(&sid, token(&h)?, method, &v["params"], a.now())?;
    Ok(Json(out))
}
async fn ack(State(a): State<App>, Path((sid, cid)): Path<(String, String)>, h: HeaderMap, b: Bytes) -> Reply {
    let v = body(&h, &b)?;
    Ok(Json(a.relay()?.ack(&sid, token(&h)?, &cid, v["ok"].as_bool(), &v["result"], a.now())?))
}
async fn result(State(a): State<App>, Path((sid, cid)): Path<(String, String)>, h: HeaderMap) -> Reply { Ok(Json(a.relay()?.result(&sid, token(&h)?, &cid, a.now())?)) }
async fn config(State(a): State<App>) -> Json<Value> { Json(json!({"host_origin":*a.origin})) }

/// Static plugin assets from an operator-provided directory; nothing is embedded or guessed.
async fn asset(a: &App, env: &str, file: Option<&str>, mime: &'static str, html: bool) -> Response {
    let Some(base) = std::env::var_os(env) else { return (StatusCode::SERVICE_UNAVAILABLE, "Plugin assets not configured").into_response() };
    let path = match file { Some(f) => std::path::Path::new(&base).join(f), None => base.into() };
    let Ok(Ok(bytes)) = tokio::task::spawn_blocking(move || std::fs::read(path)).await else { return StatusCode::NOT_FOUND.into_response() };
    let mut r = ([(header::CONTENT_TYPE, mime)], bytes).into_response();
    if html {
        let csp = format!("default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors {}; base-uri 'none'; form-action 'none'", a.origin);
        if let Ok(v) = HeaderValue::from_str(&csp) { r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v); }
        r.headers_mut().insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    }
    r
}
async fn index(State(a): State<App>) -> Response { asset(&a, "OVG_BRIDGE_PLUGIN_DIR", Some("index.html"), "text/html; charset=utf-8", true).await }
async fn script(State(a): State<App>) -> Response { asset(&a, "OVG_BRIDGE_PLUGIN_DIR", Some("plugin.js"), "text/javascript", false).await }
async fn style(State(a): State<App>) -> Response { asset(&a, "OVG_BRIDGE_PLUGIN_DIR", Some("style.css"), "text/css", false).await }
async fn sdk(State(a): State<App>) -> Response { asset(&a, "OVG_PARTNER_SDK_PATH", None, "text/javascript", false).await }

/// No-store everywhere; CORS only for the sandboxed plugin's opaque origin ("null"), GET/POST.
async fn headers(req: Request, next: Next) -> Response {
    let null_origin = req.headers().get(header::ORIGIN).is_some_and(|o| o == "null");
    let preflight = req.method() == Method::OPTIONS;
    let mut r = if preflight && null_origin { StatusCode::OK.into_response() } else { next.run(req).await };
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if null_origin {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("null"));
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        if preflight {
            h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST"));
            h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("Authorization, Content-Type"));
        }
    }
    r
}

fn routes(app: App) -> Router {
    Router::new()
        .route("/v1/index.html", get(index)).route("/v1/plugin.js", get(script)).route("/v1/style.css", get(style))
        .route("/v1/sdk.js", get(sdk)).route("/v1/config", get(config))
        .route("/v1/sessions", post(create))
        .route("/v1/sessions/{sid}/poll", post(poll)).route("/v1/sessions/{sid}/ping", post(ping))
        .route("/v1/sessions/{sid}/commands", post(submit))
        .route("/v1/sessions/{sid}/commands/{cid}/ack", post(ack))
        .route("/v1/sessions/{sid}/commands/{cid}/result", get(result))
        .route("/v1/sessions/{sid}/close", post(close))
        .layer(axum::extract::DefaultBodyLimit::max(strict::MAX_BODY))
        .layer(middleware::from_fn(headers))
        .with_state(app)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let origin = std::env::var("OVG_HOST_ORIGIN").unwrap_or_else(|_| "https://openvietgis.cloud".into());
    let url = host_origin(&origin)?;
    let listen: SocketAddr = std::env::var("OVG_RELAY_LISTEN").unwrap_or_else(|_| "127.0.0.1:9186".into()).parse()?;
    // The relay is a loopback sidecar behind the reviewed reverse proxy, never a public listener.
    if !listen.ip().is_loopback() { return Err("OVG_RELAY_LISTEN must be a loopback address".into()); }
    let app = App { relay: Arc::default(), clock: Instant::now(), origin: Arc::new(url) };
    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!("native live relay candidate listening on {listen}");
    axum::serve(listener, routes(app)).await?;
    Ok(())
}
/// `scheme://host[:port]` exactly, http or https, no credentials/path/query (parity with `create_app`).
fn host_origin(origin: &str) -> Result<String, Box<dyn std::error::Error>> {
    let (scheme, rest) = origin.split_once("://").ok_or("Invalid GIS host origin")?;
    let ok = matches!(scheme, "http" | "https") && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    if ok { Ok(origin.to_string()) } else { Err("Invalid GIS host origin".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origin_must_be_a_bare_http_origin() {
        assert!(host_origin("https://openvietgis.cloud").is_ok());
        assert!(host_origin("http://127.0.0.1:4198").is_ok());
        for bad in ["ftp://x", "https://u@x", "https://x/path", "https://x?q=1", "https://", "x"] { assert!(host_origin(bad).is_err(), "{bad}"); }
    }
    // Ported from the retired Python test_http_browser_and_ai / test_invalid_bridge_json (oracle: backup/085-before-python-retirement-20261202).
    #[tokio::test]
    async fn http_pairing_round_trip_and_invalid_json() {
        let app = App { relay: Arc::default(), clock: Instant::now(), origin: Arc::new("https://openvietgis.cloud".into()) };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, routes(app)).await.unwrap() });
        let client = reqwest::Client::new();
        let post = |path: String, origin: Option<&'static str>, token: Option<String>, body: String| {
            let mut r = client.post(format!("{url}{path}")).header("content-type", "application/json").body(body);
            if let Some(o) = origin { r = r.header("origin", o); }
            if let Some(t) = token { r = r.bearer_auth(t); }
            async move { r.send().await.unwrap() }
        };
        assert_eq!(post("/v1/sessions".into(), None, None, "{}".into()).await.status(), 403);
        for bad in ["{\"x\":NaN}", "{\"x\":1e999}", "{\"x\":1,\"x\":2}"] {
            assert_eq!(post("/v1/sessions".into(), Some("null"), None, bad.into()).await.status(), 422, "{bad}");
        }
        let session: Value = post("/v1/sessions".into(), Some("null"), None, "{}".into()).await.json().await.unwrap();
        let base = format!("/v1/sessions/{}", session["session_id"].as_str().unwrap());
        let (ai, browser) = (session["ai_token"].as_str().unwrap().to_string(), session["browser_token"].as_str().unwrap().to_string());
        let nav = r#"{"method":"map_navigate","params":{"longitude":106.6,"latitude":10.6,"zoom":15}}"#;
        assert_eq!(post(format!("{base}/commands"), None, Some(browser.clone()), nav.into()).await.status(), 404, "browser token cannot submit");
        let cid = post(format!("{base}/commands"), None, Some(ai.clone()), nav.into()).await.json::<Value>().await.unwrap()["command_id"].as_str().unwrap().to_string();
        let polled: Value = post(format!("{base}/poll"), None, Some(browser.clone()), "{}".into()).await.json().await.unwrap();
        assert_eq!(polled["command"]["id"], cid.as_str());
        assert_eq!(post(format!("{base}/commands/{cid}/ack"), None, Some(browser.clone()), r#"{"ok":true,"result":null}"#.into()).await.status(), 200);
        let result: Value = client.get(format!("{url}{base}/commands/{cid}/result")).bearer_auth(&ai).send().await.unwrap().json().await.unwrap();
        assert_eq!(result, json!({"state":"done","result":null}));
        assert_eq!(post(format!("{base}/close"), None, Some(browser.clone()), "{}".into()).await.status(), 200);
        assert_eq!(post(format!("{base}/poll"), None, Some(browser), "{}".into()).await.status(), 404);
        server.abort();
    }
}
