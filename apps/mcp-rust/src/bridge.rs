//! Paired live-workspace relay client and its stdio tool surface. Native port of
//! `apps/mcp/bridge_client.py` + `apps/mcp/live_server.py` + `command_params` of
//! `apps/mcp/live_bridge.py`. No GIS account secret: only the pairing capability shown
//! by the GIS host. The relay itself is the native `ovg-mcp-relay` binary.
//! UNVERIFIED: not compiled or run in this pass.
use reqwest::Url;
use serde_json::{json, Value};
use std::{fmt, time::{Duration, Instant}};
use uuid::Uuid;

/// Same acknowledgement window as the Python client (43 s) and poll interval (0.6 s).
const WAIT: Duration = Duration::from_secs(43);
const POLL: Duration = Duration::from_millis(600);

#[derive(Debug, PartialEq, Eq)]
pub struct BridgeError(pub String);
impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for BridgeError {}
fn fail<T>(msg: &str) -> Result<T, BridgeError> { Err(BridgeError(msg.into())) }

fn token_chars(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Clone)]
pub struct BridgeSettings { base: String, session: String, token: String }
impl fmt::Debug for BridgeSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.debug_struct("BridgeSettings").field("base", &self.base).finish_non_exhaustive() }
}
impl BridgeSettings {
    pub fn new(base: &str, session: &str, token: &str, allow_loopback: bool) -> Result<Self, BridgeError> {
        let url = Url::parse(base).or_else(|_| fail("Expected trusted HTTPS live bridge URL"))?;
        let loopback = allow_loopback && url.scheme() == "http" && url.host_str() == Some("127.0.0.1");
        if !(url.scheme() == "https" || loopback) || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some()
            || url.query().is_some() || url.fragment().is_some() || url.path().trim_end_matches('/') != "/v1" {
            return fail("Expected trusted HTTPS live bridge URL");
        }
        if !token_chars(session, 20, 64) || !token_chars(token, 40, 64) { return fail("Invalid pairing information"); }
        Ok(Self { base: base.trim_end_matches('/').into(), session: session.into(), token: token.into() })
    }
    /// OVG_BRIDGE_BASE, OVG_BRIDGE_SESSION, OVG_BRIDGE_TOKEN, optional OVG_BRIDGE_DEV=1 (loopback HTTP fixture only).
    pub fn from_env() -> Result<Self, BridgeError> {
        let var = |k: &str| std::env::var(k).or_else(|_| fail(&format!("{k} is required")));
        Self::new(&var("OVG_BRIDGE_BASE")?, &var("OVG_BRIDGE_SESSION")?, &var("OVG_BRIDGE_TOKEN")?, std::env::var("OVG_BRIDGE_DEV").as_deref() == Ok("1"))
    }
}

fn number(v: &Value, low: f64, high: f64) -> Result<Value, BridgeError> {
    match v.as_f64() { Some(x) if v.is_number() && x.is_finite() && x >= low && x <= high => Ok(v.clone()), _ => fail("Invalid coordinate or zoom") }
}
/// Methods the paired relay accepts and their exact argument shape (parity with `live_bridge.command_params`).
pub fn command_params(method: &str, params: &Value) -> Result<Value, BridgeError> {
    let obj = match (method, params.as_object()) {
        ("map_view" | "map_selection" | "map_navigate" | "cad_state" | "cad_select_handle", Some(o)) => o,
        _ => return fail("Unsupported map command"),
    };
    match method {
        "map_navigate" => {
            if obj.len() != 3 || !["longitude", "latitude", "zoom"].iter().all(|k| obj.contains_key(*k)) { return fail("Invalid navigation arguments"); }
            Ok(json!({"longitude":number(&obj["longitude"],-180.,180.)?,"latitude":number(&obj["latitude"],-85.,85.)?,"zoom":number(&obj["zoom"],0.,22.)?}))
        }
        "cad_select_handle" => {
            if obj.len() != 3 || !["document_id", "version", "handle"].iter().all(|k| obj.contains_key(*k)) { return fail("Invalid CAD selection arguments"); }
            let doc = obj["document_id"].as_str().and_then(|s| Uuid::parse_str(s).ok()).map_or_else(|| fail("Invalid CAD document"), |u| Ok(u.to_string()))?;
            let version = obj["version"].as_i64().filter(|v| (1..=20).contains(v));
            let handle = obj["handle"].as_str().filter(|h| (1..=16).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()) && h.bytes().any(|b| b != b'0'));
            match (version, handle) {
                (Some(v), Some(h)) => Ok(json!({"document_id":doc,"version":v,"handle":h.to_ascii_uppercase()})),
                _ => fail("Invalid CAD selection arguments"),
            }
        }
        _ if obj.is_empty() => Ok(json!({})),
        _ => fail("Unexpected command arguments"),
    }
}

#[derive(Clone)]
pub struct BridgeClient { settings: BridgeSettings, http: reqwest::Client }
impl BridgeClient {
    pub fn new(settings: BridgeSettings) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build()?;
        Ok(Self { settings, http })
    }
    /// Submit one command and wait for the GIS user's decision. Dropping the future (host cancellation or
    /// stdin close) stops polling; the relay expires an unclaimed command on its own (40 s).
    pub async fn run(&self, method: &str, params: &Value) -> Result<Value, BridgeError> {
        let params = command_params(method, params)?;
        let s = &self.settings;
        let endpoint = format!("{}/sessions/{}/commands", s.base, s.session);
        let failed = |_| BridgeError("Live bridge request failed".into());
        let response = self.http.post(&endpoint).bearer_auth(&s.token).json(&json!({"method":method,"params":params})).send().await.map_err(failed)?;
        if response.status().as_u16() != 201 { return fail(&format!("Live bridge unavailable (HTTP {})", response.status().as_u16())); }
        let created: Value = response.json().await.map_err(failed)?;
        let cid = match created["command_id"].as_str() { Some(c) if token_chars(c, 20, 64) => c.to_string(), _ => return fail("Invalid live bridge response") };
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            let r = self.http.get(format!("{endpoint}/{cid}/result")).bearer_auth(&s.token).send().await.map_err(failed)?;
            if r.status().as_u16() != 200 { return fail(&format!("Live session unavailable (HTTP {})", r.status().as_u16())); }
            let data: Value = r.json().await.map_err(failed)?;
            match data["state"].as_str() {
                Some("done") => return Ok(json!({"acknowledged":true,"result":data["result"]})),
                Some("expired" | "denied") => return fail("GIS user declined the command or it expired"),
                Some("queued" | "claimed") => {}
                _ => return fail("Invalid live bridge status"),
            }
            tokio::time::sleep(POLL).await;
        }
        fail("No live GIS acknowledgement received")
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str], read_only: bool) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
           "annotations":{"readOnlyHint":read_only,"destructiveHint":false}})
}
/// Tool list of the legacy `live_server.py`.
pub fn tools() -> Vec<Value> {
    vec![
        tool("gis_live_view", "Read the current map viewport after explicit approval in GIS.", json!({}), &[], true),
        tool("gis_live_selection", "Read only the currently selected geometry, WGS84, after explicit GIS approval.", json!({}), &[], true),
        tool("gis_live_navigate", "Move only the live map camera. Requires GIS user approval and does not persist data.",
            json!({"longitude":{"type":"number"},"latitude":{"type":"number"},"zoom":{"type":"number"}}), &["longitude", "latitude", "zoom"], false),
    ]
}
pub async fn call(client: &BridgeClient, name: &str, args: &Value) -> Result<Value, String> {
    let method = match name { "gis_live_view" => "map_view", "gis_live_selection" => "map_selection", "gis_live_navigate" => "map_navigate", _ => return Err("Unknown tool".into()) };
    client.run(method, args).await.map_err(|e| e.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SESSION: &str = "abcdefghijklmnopqrstuvwxyz012345";
    const TOKEN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmn0123";

    #[test]
    fn settings_require_trusted_url_and_wellformed_pairing() {
        assert!(BridgeSettings::new("https://relay.example/v1", SESSION, TOKEN, false).is_ok());
        assert!(BridgeSettings::new("http://127.0.0.1:9186/v1", SESSION, TOKEN, false).is_err());
        assert!(BridgeSettings::new("http://127.0.0.1:9186/v1", SESSION, TOKEN, true).is_ok());
        assert!(BridgeSettings::new("http://relay.example/v1", SESSION, TOKEN, true).is_err());
        assert!(BridgeSettings::new("https://relay.example/v2", SESSION, TOKEN, false).is_err());
        assert!(BridgeSettings::new("https://u@relay.example/v1", SESSION, TOKEN, false).is_err());
        assert!(BridgeSettings::new("https://relay.example/v1", "short", TOKEN, false).is_err());
        assert!(BridgeSettings::new("https://relay.example/v1", SESSION, "short", false).is_err());
        assert!(!format!("{:?}", BridgeSettings::new("https://relay.example/v1", SESSION, TOKEN, false).unwrap()).contains(TOKEN));
    }
    #[test]
    fn command_params_match_the_python_relay_policy() {
        assert_eq!(command_params("map_view", &json!({})).unwrap(), json!({}));
        assert!(command_params("map_view", &json!({"x": 1})).is_err());
        assert!(command_params("gis_changeset", &json!({})).is_err());
        assert!(command_params("map_navigate", &json!({"longitude":181,"latitude":0,"zoom":2})).is_err());
        assert!(command_params("map_navigate", &json!({"longitude":1,"latitude":0})).is_err());
        assert!(command_params("map_navigate", &json!({"longitude":"1","latitude":0,"zoom":2})).is_err());
        assert!(command_params("map_navigate", &json!({"longitude":1,"latitude":86,"zoom":2})).is_err());
        assert!(command_params("map_navigate", &json!({"longitude":105.8,"latitude":21.0,"zoom":12})).is_ok());
        let doc = Uuid::new_v4().to_string();
        assert_eq!(command_params("cad_select_handle", &json!({"document_id":doc,"version":2,"handle":"aF"})).unwrap()["handle"], "AF");
        assert!(command_params("cad_select_handle", &json!({"document_id":doc,"version":0,"handle":"0"})).is_err());
        assert!(command_params("cad_select_handle", &json!({"document_id":doc,"version":2,"handle":"000"})).is_err());
        assert!(command_params("cad_select_handle", &json!({"document_id":doc,"version":21,"handle":"A"})).is_err());
        assert!(command_params("cad_select_handle", &json!({"document_id":"x","version":2,"handle":"A"})).is_err());
    }
    // Ported from the retired Python test_bridge_client_and_mcp (oracle: backup/085-before-python-retirement-20261202).
    #[tokio::test]
    async fn client_polls_the_relay_with_the_bearer_token_until_done() {
        use axum::{http::{HeaderMap, StatusCode}, routing::{get, post}, Json};
        use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};
        let (session, token) = ("s".repeat(24), "a".repeat(43));
        let bearer = format!("Bearer {token}");
        let (b1, b2, polls) = (bearer.clone(), bearer, Arc::new(AtomicUsize::new(0)));
        let router = axum::Router::new()
            .route("/v1/sessions/{sid}/commands", post(move |h: HeaderMap| {
                let ok = h["authorization"].to_str().is_ok_and(|v| v == b1);
                async move { if ok { (StatusCode::CREATED, Json(json!({"command_id": "c".repeat(24)}))) } else { (StatusCode::NOT_FOUND, Json(json!({}))) } }
            }))
            .route("/v1/sessions/{sid}/commands/{cid}/result", get(move |h: HeaderMap| {
                let ok = h["authorization"].to_str().is_ok_and(|v| v == b2);
                let n = polls.fetch_add(1, Ordering::SeqCst);
                async move {
                    match (ok, n) {
                        (false, _) => (StatusCode::NOT_FOUND, Json(json!({}))),
                        (true, 0) => (StatusCode::OK, Json(json!({"state": "queued"}))),
                        _ => (StatusCode::OK, Json(json!({"state": "done", "result": {"crs": "EPSG:4326"}}))),
                    }
                }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = BridgeClient::new(BridgeSettings::new(&base, &session, &token, true).unwrap()).unwrap();
        let out = call(&client, "gis_live_view", &json!({})).await.unwrap();
        assert_eq!(out, json!({"acknowledged": true, "result": {"crs": "EPSG:4326"}}));
        assert!(BridgeSettings::new("http://bridge.example/v1", &session, &token, false).is_err());
    }
    #[test]
    fn tool_surface_matches_the_legacy_live_server() {
        let names: Vec<_> = tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["gis_live_view", "gis_live_selection", "gis_live_navigate"]);
    }
}
