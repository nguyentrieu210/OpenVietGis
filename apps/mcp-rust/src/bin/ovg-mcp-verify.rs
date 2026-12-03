//! Operator release probes. Never prints tokens, cookies or response bodies.
//!   ovg-mcp-verify live-contract --rauthy-issuer URL [--base https://openvietgis.cloud] [--expect-mcp]
//!       credential-free: OIDC discovery + PKCE S256, GIS readiness, fail-closed identity routes,
//!       anonymous MCP denial and protected-resource metadata. --rauthy-issuer takes the exact issuer
//!       (trailing slash included).
//!   ovg-mcp-verify token      (ephemeral access token on stdin)
//!       presents the token to the local native MCP resource (openvietgis.cloud resolved to
//!       127.0.0.1:443); acceptance proves signature, issuer, audience, client, scope and
//!       lifetime in the SAME verifier that serves production, then checks the tools/list surface.
//!       OVG_EXPECT_FULL_TOOLS=1 expects every native tool (service run with OVG_MCP_FULL_TOOLS=1), otherwise only the three live tools.
//! UNVERIFIED: not compiled or run.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use openvietgis_mcp_rust::tools::Registry;
use serde_json::{json, Map, Value};
use std::{collections::BTreeSet, io::Read, net::SocketAddr, time::Duration};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
macro_rules! check {
    ($c:expr, $($m:tt)+) => {
        if !$c {
            return Err(format!($($m)+).into());
        }
    };
}

async fn request(client: &reqwest::Client, url: &str, payload: Option<&Value>) -> Res<(u16, Value)> {
    let req = match payload {
        Some(p) => client.post(url).header("content-type", "application/json").header("mcp-method", "tools/list").body(p.to_string()),
        None => client.get(url),
    };
    let mut response = req.send().await?;
    let status = response.status().as_u16();
    if status != 200 {
        return Ok((status, json!({}))); // never surface error bodies or headers
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > 262_144 {
            return Err("response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((status, serde_json::from_slice(&bytes)?))
}

fn client(resolve: Option<(&str, SocketAddr)>) -> Res<reqwest::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::ACCEPT, "application/json, text/event-stream".parse()?);
    let mut b = reqwest::Client::builder().timeout(Duration::from_secs(12)).user_agent("OpenVietGIS-Release-Check/1.0").default_headers(headers);
    if let Some((host, addr)) = resolve {
        b = b.resolve(host, addr);
    }
    Ok(b.build()?)
}

fn https_origin(value: &str) -> Res<String> {
    let url = reqwest::Url::parse(value).map_err(|_| "Expected a fixed HTTPS origin")?;
    check!(
        url.scheme() == "https" && url.host_str().is_some() && url.path() == "/" && url.query().is_none() && url.fragment().is_none() && url.username().is_empty() && url.password().is_none(),
        "Expected a fixed HTTPS origin"
    );
    Ok(url.as_str().trim_end_matches('/').to_string())
}

async fn live_contract(base: &str, expect_mcp: bool, issuer: &str) -> Res<()> {
    let base = base.trim_end_matches('/');
    https_origin(base)?;
    check!(issuer.starts_with("https://") && issuer.ends_with("/auth/v1/"), "Rauthy issuer must be the exact HTTPS .../auth/v1/ string");
    let http = client(None)?;
    let resource = format!("{base}/mcp");
    // Only the discovery URL is normalised; the issuer comparison stays exact.
    let (status, d) = request(&http, &format!("{issuer}.well-known/openid-configuration"), None).await?;
    check!(status == 200 && d["issuer"] == issuer, "OIDC discovery issuer mismatch");
    for (key, path) in [("authorization_endpoint", "oidc/authorize"), ("token_endpoint", "oidc/token"), ("jwks_uri", "oidc/certs")] {
        check!(d[key] == format!("{issuer}{path}"), "{key} mismatch");
    }
    check!(d["code_challenge_methods_supported"].as_array().is_some_and(|a| a.iter().any(|m| m == "S256")), "PKCE S256 missing");
    println!("PASS canonical OIDC issuer and PKCE S256");

    let (status, health) = request(&http, &format!("{base}/api/v1/health/ready"), None).await?;
    check!(status == 200 && health["status"] == "ready", "GIS is not ready");
    check!(request(&http, &format!("{base}/api/v1/me/identity-links"), None).await?.0 == 401, "identity links must fail closed");
    let empty = "00000000-0000-0000-0000-000000000000";
    check!(request(&http, &format!("{base}/api/v1/organizations/{empty}/projects/{empty}/access/mine"), None).await?.0 == 401, "project access must fail closed");
    println!("PASS GIS ready and identity / project scope fail closed");

    let (status, _) = request(&http, &resource, Some(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))).await?;
    if expect_mcp {
        check!(status == 401, "Expected MCP authentication challenge, got {status}");
        let (status, meta) = request(&http, &format!("{base}/.well-known/oauth-protected-resource/mcp"), None).await?;
        check!(status == 200 && meta["resource"] == resource.as_str(), "protected resource metadata mismatch");
        check!(meta["authorization_servers"].as_array().is_some_and(|a| a.iter().any(|s| s == issuer)), "issuer not advertised");
        println!("PASS protected MCP resource metadata and anonymous request denied");
    } else {
        check!(status == 404, "MCP is already exposed or unexpectedly routed: {status}");
        println!("PASS remote MCP remains gated");
    }
    Ok(())
}

async fn provider_token() -> Res<()> {
    let mut raw = String::new();
    std::io::stdin().take(12_001).read_to_string(&mut raw)?;
    let token = raw.trim();
    check!(!token.is_empty() && token.len() <= 12_000, "token required on stdin");
    if let Ok(client) = std::env::var("OVG_TEST_MCP_CLIENT") {
        check!(["openvietgis-mcp-claude", "openvietgis-mcp-chatgpt"].contains(&client.as_str()), "unknown OVG_TEST_MCP_CLIENT");
    }
    let payload = json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}});
    let http = client(Some(("openvietgis.cloud", "127.0.0.1:443".parse()?)))?;
    let response = http
        .post("https://openvietgis.cloud/mcp")
        .bearer_auth(token)
        .header("content-type", "application/json")
        .header("mcp-method", "tools/list")
        .header("mcp-protocol-version", "2026-07-28")
        .body(payload.to_string())
        .send()
        .await?;
    let status = response.status().as_u16();
    if status != 200 {
        // Non-sensitive diagnosis only: unverified claim summary of the rejected token.
        let claims = token.split('.').nth(1).and_then(|p| URL_SAFE_NO_PAD.decode(p).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if let Some(claims) = claims {
            let pick: Map<String, Value> = ["iss", "aud", "azp", "scope", "typ"].iter().map(|k| (k.to_string(), claims[*k].clone())).collect();
            println!("Rejected claim summary: {}", Value::Object(pick));
            println!("Lifetime: {} subject present: {}", claims["exp"].as_i64().unwrap_or(0) - claims["iat"].as_i64().unwrap_or(0), claims["sub"].is_string());
        }
        if token.split('.').count() != 3 {
            println!("Token is not a signed JWT");
        }
        return Err(format!("Actual provider token rejected (HTTP {status})").into());
    }
    println!("PASS actual provider access token: scope and signed resource audience accepted");
    let body: Value = response.json().await?;
    let names: BTreeSet<String> = body["result"]["tools"].as_array().ok_or("tools/list result missing")?.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect();
    let mut expected: BTreeSet<String> = ["gis_live_view", "gis_live_selection", "gis_live_navigate"].into_iter().map(String::from).collect();
    if std::env::var("OVG_EXPECT_FULL_TOOLS").as_deref() == Ok("1") {
        expected = Registry::new().list().iter().filter_map(|t| t["name"].as_str().map(String::from)).collect();
    }
    check!(names == expected, "unexpected tool surface: {names:?}");
    println!("PASS production HTTPS MCP tools/list: {}", names.into_iter().collect::<Vec<_>>().join(", "));
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("live-contract") => {
            let mut base = "https://openvietgis.cloud".to_string();
            let mut expect = false;
            let mut rauthy = None;
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--base" => base = it.next().ok_or("--base needs a value")?.clone(),
                    "--rauthy-issuer" => rauthy = Some(it.next().ok_or("--rauthy-issuer needs a value")?.clone()),
                    "--expect-mcp" => expect = true,
                    _ => return Err(format!("unknown option {a}").into()),
                }
            }
            live_contract(&base, expect, &rauthy.ok_or("--rauthy-issuer is required")?).await
        }
        Some("token") if args.len() == 1 => provider_token().await,
        _ => Err("usage: ovg-mcp-verify live-contract --rauthy-issuer URL [--base URL] [--expect-mcp] | token".into()),
    }
}
