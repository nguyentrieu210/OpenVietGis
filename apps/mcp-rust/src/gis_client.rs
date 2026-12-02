//! Scope-pinned, read-only GIS HTTP adapter and its stdio tool surface. Native
//! port of `apps/mcp/gis_client.py` + `apps/mcp/server.py` (local read-only MCP).
//! It cannot choose another organization/project and has no mutation tool; the
//! GIS API authorizes every call. UNVERIFIED: not compiled or run in this pass.
use reqwest::Url;
use serde_json::{json, Map, Value};
use std::{fmt, time::Duration};
use uuid::Uuid;

const MAX_BYTES: usize = 2_000_000;

#[derive(Debug, PartialEq, Eq)]
pub struct ClientError(pub String);
impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for ClientError {}
fn fail<T>(msg: &str) -> Result<T, ClientError> { Err(ClientError(msg.into())) }

#[derive(Clone)]
pub struct Settings { api_base: String, organization_id: Uuid, project_id: Uuid, token: String }
impl fmt::Debug for Settings {
    // The credential must never reach logs or error output.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings").field("api_base", &self.api_base).field("organization_id", &self.organization_id).field("project_id", &self.project_id).finish_non_exhaustive()
    }
}
impl Settings {
    pub fn new(api_base: &str, organization_id: Uuid, project_id: Uuid, token: String) -> Result<Self, ClientError> {
        let url = Url::parse(api_base).or_else(|_| fail("Configure the HTTPS GIS /api/v1 endpoint"))?;
        if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some()
            || url.query().is_some() || url.fragment().is_some() || url.path().trim_end_matches('/') != "/api/v1" {
            return fail("Configure the HTTPS GIS /api/v1 endpoint");
        }
        if token.is_empty() || token.chars().any(char::is_whitespace) {
            return fail("An explicit scoped GIS service credential is required");
        }
        Ok(Self { api_base: api_base.trim_end_matches('/').into(), organization_id, project_id, token })
    }
    /// Same variables as the Python server: OVG_API_BASE (optional), OVG_ORG_ID, OVG_PROJECT_ID, OVG_SERVICE_TOKEN.
    pub fn from_env() -> Result<Self, ClientError> {
        let var = |k: &str| std::env::var(k).or_else(|_| fail(&format!("{k} is required")));
        let id = |k: &str| Uuid::parse_str(&var(k)?).or_else(|_| fail(&format!("{k} must be a UUID")));
        let base = std::env::var("OVG_API_BASE").unwrap_or_else(|_| "https://openvietgis.cloud/api/v1".into());
        Self::new(&base, id("OVG_ORG_ID")?, id("OVG_PROJECT_ID")?, var("OVG_SERVICE_TOKEN")?)
    }
}

fn pin(v: &str) -> bool { v.len() == 64 && v.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }
fn feature_id(v: &str) -> bool { (1..=128).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') }
fn canonical(v: &str) -> Result<String, ClientError> { Uuid::parse_str(v).map(|u| u.to_string()).or_else(|_| fail("Invalid identifier")) }
fn limit(n: u64) -> Result<(), ClientError> { if (1..=100).contains(&n) { Ok(()) } else { fail("limit must be 1-100") } }

#[derive(Clone)]
pub struct GisClient { settings: Settings, http: reqwest::Client }
impl GisClient {
    pub fn new(settings: Settings) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(15)).build()?;
        Ok(Self { settings, http })
    }
    async fn get(&self, suffix: &str, params: &[(&str, String)]) -> Result<Value, ClientError> {
        let s = &self.settings;
        let url = format!("{}/organizations/{}/projects/{}{suffix}", s.api_base, s.organization_id, s.project_id);
        let mut response = self.http.get(url).bearer_auth(&s.token).header("Accept", "application/json").query(params).send().await
            .or_else(|_| fail("GIS request or response failed"))?;
        if response.status().as_u16() != 200 {
            return fail(&format!("GIS request denied or failed (HTTP {})", response.status().as_u16()));
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.or_else(|_| fail("GIS request or response failed"))? {
            if chunk.len() > MAX_BYTES.saturating_sub(data.len()) { return fail("GIS result too large; lower the requested limit"); }
            data.extend_from_slice(&chunk);
        }
        match serde_json::from_slice::<Value>(&data) {
            Ok(v) if v.is_object() => Ok(v),
            Ok(_) => fail("Unexpected GIS response"),
            Err(_) => fail("GIS request or response failed"),
        }
    }
    pub async fn project(&self) -> Result<Value, ClientError> { self.get("", &[]).await }
    pub async fn map_state(&self) -> Result<Value, ClientError> { self.get("/map", &[]).await }
    pub async fn layers(&self, n: u64, after_id: Option<&str>) -> Result<Value, ClientError> {
        limit(n)?;
        let mut q = vec![("limit", n.to_string())];
        if let Some(a) = after_id { q.push(("after_id", canonical(a)?)); }
        self.get("/layers", &q).await
    }
    pub async fn layer(&self, layer_id: &str) -> Result<Value, ClientError> { self.get(&format!("/layers/{}", canonical(layer_id)?), &[]).await }
    pub async fn features(&self, layer_id: &str, content_revision: &str, schema_revision: &str, n: u64, after_feature_id: Option<&str>, include_geometry: bool) -> Result<Value, ClientError> {
        limit(n)?;
        if !pin(content_revision) || !pin(schema_revision) { return fail("Both revision pins must be 64-character hexadecimal strings"); }
        let layer = canonical(layer_id)?;
        // Geometry is always requested in WGS84; the CRS is explicit, never implied.
        let mut q = vec![("content_revision", content_revision.to_string()), ("schema_revision", schema_revision.to_string()), ("limit", n.to_string()), ("include_geometry", include_geometry.to_string()), ("response_crs", "4326".into())];
        if let Some(a) = after_feature_id {
            if !feature_id(a) { return fail("Invalid feature cursor"); }
            q.push(("after_feature_id", a.to_string()));
        }
        self.get(&format!("/layers/{layer}/features"), &q).await
    }
}

fn ro_tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
           "annotations":{"readOnlyHint":true,"destructiveHint":false,"openWorldHint":true}})
}
/// Tool list of the legacy `server.py`.
pub fn tools() -> Vec<Value> {
    vec![
        ro_tool("gis_get_project", "Read metadata for the configured OpenVietGIS project.", json!({}), &[]),
        ro_tool("gis_get_saved_map", "Read the project's saved map configuration; not the live browser viewport.", json!({}), &[]),
        ro_tool("gis_list_layers", "List readable layers in the configured project, with pagination.",
            json!({"limit":{"type":"integer","default":50},"after_id":{"anyOf":[{"type":"string"},{"type":"null"}],"default":null}}), &[]),
        ro_tool("gis_get_layer", "Get layer metadata, source revision and capabilities for a readable layer.", json!({"layer_id":{"type":"string"}}), &["layer_id"]),
        ro_tool("gis_list_features", "Read a pinned page of features. Get current revision pins with gis_get_layer first.\nGeometry is opt-in and requested in WGS84 (EPSG:4326).",
            json!({"layer_id":{"type":"string"},"content_revision":{"type":"string"},"schema_revision":{"type":"string"},"limit":{"type":"integer","default":20},
                   "after_feature_id":{"anyOf":[{"type":"string"},{"type":"null"}],"default":null},"include_geometry":{"type":"boolean","default":false}}),
            &["layer_id", "content_revision", "schema_revision"]),
    ]
}

/// Strict argument extraction: unknown members, wrong types and missing required members fail closed.
struct Args<'a>(&'a Map<String, Value>);
impl<'a> Args<'a> {
    fn new(v: &'a Value, allowed: &[&str]) -> Result<Self, String> {
        let m = v.as_object().ok_or("Arguments must be an object")?;
        if m.keys().any(|k| !allowed.contains(&k.as_str())) { return Err("Unexpected argument".into()); }
        Ok(Self(m))
    }
    fn text(&self, k: &str) -> Result<&'a str, String> { self.0.get(k).and_then(Value::as_str).ok_or_else(|| format!("{k} is required")) }
    fn opt_text(&self, k: &str) -> Result<Option<&'a str>, String> {
        match self.0.get(k) { None | Some(Value::Null) => Ok(None), Some(Value::String(s)) => Ok(Some(s)), _ => Err(format!("{k} must be a string")) }
    }
    fn uint(&self, k: &str, default: u64) -> Result<u64, String> {
        match self.0.get(k) { None => Ok(default), Some(v) => v.as_u64().ok_or_else(|| format!("{k} must be a non-negative integer")) }
    }
    fn flag(&self, k: &str) -> Result<bool, String> {
        match self.0.get(k) { None => Ok(false), Some(Value::Bool(b)) => Ok(*b), _ => Err(format!("{k} must be a boolean")) }
    }
}
/// Dispatch one stdio tool call. `Err` is returned to the MCP host as a tool error (isError).
pub async fn call(client: &GisClient, name: &str, args: &Value) -> Result<Value, String> {
    let out = match name {
        "gis_get_project" => { Args::new(args, &[])?; client.project().await }
        "gis_get_saved_map" => { Args::new(args, &[])?; client.map_state().await }
        "gis_list_layers" => { let a = Args::new(args, &["limit", "after_id"])?; client.layers(a.uint("limit", 50)?, a.opt_text("after_id")?).await }
        "gis_get_layer" => { let a = Args::new(args, &["layer_id"])?; client.layer(a.text("layer_id")?).await }
        "gis_list_features" => {
            let a = Args::new(args, &["layer_id", "content_revision", "schema_revision", "limit", "after_feature_id", "include_geometry"])?;
            client.features(a.text("layer_id")?, a.text("content_revision")?, a.text("schema_revision")?, a.uint("limit", 20)?, a.opt_text("after_feature_id")?, a.flag("include_geometry")?).await
        }
        _ => return Err("Unknown tool".into()),
    };
    out.map_err(|e| e.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ORG: &str = "00000000-0000-4000-8000-000000000001";
    const PROJECT: &str = "00000000-0000-4000-8000-000000000002";
    fn settings(base: &str) -> Result<Settings, ClientError> { Settings::new(base, ORG.parse().unwrap(), PROJECT.parse().unwrap(), "test-credential".into()) }

    #[test]
    fn settings_are_https_scoped_and_hide_the_credential() {
        assert!(settings("https://gis.example/api/v1").is_ok());
        assert!(settings("https://gis.example/api/v1/").is_ok());
        for bad in ["http://gis.example/api/v1", "https://u:p@gis.example/api/v1", "https://gis.example/api/v2", "https://gis.example/api/v1?x=1", "https://gis.example/api/v1#f", "not a url"] {
            assert!(settings(bad).is_err(), "{bad}");
        }
        assert!(Settings::new("https://gis.example/api/v1", Uuid::nil(), Uuid::nil(), "has space".into()).is_err());
        assert!(!format!("{:?}", settings("https://gis.example/api/v1").unwrap()).contains("test-credential"));
    }
    #[tokio::test]
    async fn invalid_arguments_fail_before_any_network_call() {
        // An unroutable https base: any attempted request would fail with a network error, not the validation text below.
        let c = GisClient::new(settings("https://127.0.0.1:1/api/v1").unwrap()).unwrap();
        assert_eq!(c.layers(101, None).await.unwrap_err().0, "limit must be 1-100");
        assert_eq!(c.layers(0, None).await.unwrap_err().0, "limit must be 1-100");
        assert_eq!(c.layer("../other").await.unwrap_err().0, "Invalid identifier");
        let layer = Uuid::nil().to_string();
        assert!(c.features(&layer, "bad", &"b".repeat(64), 20, None, false).await.unwrap_err().0.contains("64-character"));
        assert_eq!(c.features(&layer, &"a".repeat(64), &"b".repeat(64), 20, Some("../other"), false).await.unwrap_err().0, "Invalid feature cursor");
        assert!(call(&c, "gis_list_layers", &json!({"limit": 5, "extra": 1})).await.is_err());
        assert!(call(&c, "gis_get_layer", &json!({})).await.is_err());
        assert!(call(&c, "gis_changeset", &json!({})).await.is_err());
    }
    // Ported from the retired Python test_mcp (oracle: backup/085-before-python-retirement-20261202).
    // Loopback HTTP fixtures build Settings directly; production Settings::new still demands HTTPS.
    async fn serve(router: axum::Router) -> GisClient {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
        GisClient::new(Settings { api_base: base, organization_id: ORG.parse().unwrap(), project_id: PROJECT.parse().unwrap(), token: "test-credential".into() }).unwrap()
    }
    const SCOPE: &str = "/api/v1/organizations/{org}/projects/{project}";
    #[tokio::test]
    async fn requests_are_scoped_to_the_configured_project_with_the_bearer_credential() {
        use axum::{extract::{Path, Query}, http::HeaderMap, routing::get, Json};
        let router = axum::Router::new().route(&format!("{SCOPE}/layers"), get(|Path((org, project)): Path<(String, String)>, h: HeaderMap, Query(q): Query<std::collections::HashMap<String, String>>| async move {
            Json(json!({"org": org, "project": project, "auth": h["authorization"].to_str().unwrap(), "limit": q["limit"]}))
        }));
        let out = serve(router).await.layers(5, None).await.unwrap();
        assert_eq!(out, json!({"org": ORG, "project": PROJECT, "auth": "Bearer test-credential", "limit": "5"}));
    }
    #[tokio::test]
    async fn feature_pages_send_pins_and_explicit_wgs84() {
        use axum::{extract::Query, routing::get, Json};
        let router = axum::Router::new().route(&format!("{SCOPE}/layers/{{layer}}/features"), get(|Query(q): Query<std::collections::HashMap<String, String>>| async move { Json(json!(q)) }));
        let out = serve(router).await.features(&Uuid::nil().to_string(), &"a".repeat(64), &"b".repeat(64), 20, None, false).await.unwrap();
        assert_eq!((out["content_revision"].as_str(), out["schema_revision"].as_str()), (Some("a".repeat(64).as_str()), Some("b".repeat(64).as_str())));
        assert_eq!((out["response_crs"].as_str(), out["include_geometry"].as_str()), (Some("4326"), Some("false")));
    }
    #[tokio::test]
    async fn failures_are_closed_never_followed_and_never_echo_the_credential() {
        use axum::{http::{header, StatusCode}, routing::get, Json};
        use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};
        for status in [302u16, 401, 403, 404, 409, 500] {
            let calls = Arc::new(AtomicUsize::new(0));
            let seen = calls.clone();
            let router = axum::Router::new().route(SCOPE, get(move || { seen.fetch_add(1, Ordering::SeqCst); async move {
                (StatusCode::from_u16(status).unwrap(), [(header::LOCATION, "https://evil.example/")], Json(json!({"secret": "test-credential"})))
            }}));
            let err = serve(router).await.project().await.unwrap_err().0;
            assert!(err.contains(&format!("HTTP {status}")) && !err.contains("test-credential"), "{err}");
            assert_eq!(calls.load(Ordering::SeqCst), 1, "redirect must not be followed or retried");
        }
    }
    #[tokio::test]
    async fn oversized_responses_are_rejected() {
        use axum::routing::get;
        let router = axum::Router::new().route(SCOPE, get(|| async { vec![b'x'; MAX_BYTES + 1] }));
        assert!(serve(router).await.project().await.unwrap_err().0.contains("too large"));
    }
    #[test]
    fn tool_surface_is_read_only_and_matches_the_legacy_names() {
        let names: Vec<_> = tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["gis_get_project", "gis_get_saved_map", "gis_list_layers", "gis_get_layer", "gis_list_features"]);
        assert!(tools().iter().all(|t| t["annotations"]["readOnlyHint"] == true && t["inputSchema"]["additionalProperties"] == false));
    }
}
