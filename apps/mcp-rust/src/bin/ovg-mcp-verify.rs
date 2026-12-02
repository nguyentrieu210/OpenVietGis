//! Operator release probes, native replacement for `apps/mcp/verify_live_contract.py` and
//! `apps/mcp/deploy/verify-keycloak-token.py` (archived ref backup/085-before-python-retirement-20261202).
//! Never prints tokens, cookies or response bodies.
//!   ovg-mcp-verify live-contract [--base https://openvietgis.cloud] [--rauthy-issuer URL | --kanidm-origin URL] [--expect-mcp]
//!       credential-free: OIDC discovery + PKCE S256, GIS readiness, fail-closed identity routes,
//!       anonymous MCP denial and protected-resource metadata. --rauthy-issuer takes the exact issuer
//!       (trailing slash included); without a provider option it checks the Keycloak rollback profile.
//!   ovg-mcp-verify token      (ephemeral access token on stdin; alias keycloak-token)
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

/// `(issuer, authorization_endpoint, token_endpoint, jwks_uri)` of every authorization server the service must trust.
fn authorization_servers(base: &str, rauthy: Option<&str>, kanidm: Option<&str>) -> Res<Vec<[String; 4]>> {
    check!(rauthy.is_none() || kanidm.is_none(), "choose one provider option");
    if let Some(issuer) = rauthy {
        check!(issuer.starts_with("https://") && issuer.ends_with("/auth/v1/"), "Rauthy issuer must be the exact HTTPS .../auth/v1/ string");
        return Ok(vec![[issuer.to_string(), format!("{issuer}oidc/authorize"), format!("{issuer}oidc/token"), format!("{issuer}oidc/certs")]]);
    }
    let Some(origin) = kanidm else {
        // Keycloak rollback profile.
        let issuer = format!("{base}/realms/openvietgis");
        let oidc = format!("{issuer}/protocol/openid-connect");
        return Ok(vec![[issuer.clone(), format!("{oidc}/auth"), format!("{oidc}/token"), format!("{oidc}/certs")]]);
    };
    // Kanidm has one issuer per OAuth client; same allow-list variable as the service.
    let origin = https_origin(origin)?;
    let clients = std::env::var("OVG_MCP_OAUTH_CLIENTS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "openvietgis-mcp-chatgpt,openvietgis-mcp-claude".into());
    let servers: Vec<_> = clients
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| {
            let issuer = format!("{origin}/oauth2/openid/{c}");
            [issuer.clone(), format!("{origin}/ui/oauth2"), format!("{origin}/oauth2/token"), format!("{issuer}/public_key.jwk")]
        })
        .collect();
    check!(!servers.is_empty(), "no MCP OAuth client configured");
    Ok(servers)
}

async fn live_contract(base: &str, expect_mcp: bool, rauthy: Option<&str>, kanidm: Option<&str>) -> Res<()> {
    let base = base.trim_end_matches('/');
    https_origin(base)?;
    let http = client(None)?;
    let servers = authorization_servers(base, rauthy, kanidm)?;
    let resource = format!("{base}/mcp");
    for [issuer, authorization, token, jwks] in &servers {
        // Only the discovery URL is normalised; the issuer comparison stays exact.
        let (status, d) = request(&http, &format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/')), None).await?;
        check!(status == 200 && d["issuer"] == issuer.as_str(), "OIDC discovery issuer mismatch");
        for (key, expected) in [("authorization_endpoint", authorization), ("token_endpoint", token), ("jwks_uri", jwks)] {
            check!(d[key] == expected.as_str(), "{key} mismatch");
        }
        check!(d["code_challenge_methods_supported"].as_array().is_some_and(|a| a.iter().any(|m| m == "S256")), "PKCE S256 missing");
        if kanidm.is_some() {
            check!(d["id_token_signing_alg_values_supported"].as_array().is_some_and(|a| a.iter().any(|m| m == "ES256")), "Kanidm client does not sign with ES256");
        }
    }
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
        for [issuer, ..] in &servers {
            check!(meta["authorization_servers"].as_array().is_some_and(|a| a.iter().any(|s| s == issuer.as_str())), "issuer not advertised");
        }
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
            let pick: Map<String, Value> = ["iss", "aud", "azp", "client_id", "scope", "typ"].iter().map(|k| (k.to_string(), claims[*k].clone())).collect();
            println!("Rejected claim summary: {}", Value::Object(pick));
            println!("Lifetime: {} subject present: {}", claims["exp"].as_i64().unwrap_or(0) - claims["iat"].as_i64().unwrap_or(0), claims["sub"].is_string());
        }
        if token.split('.').count() != 3 {
            println!("Token is not a signed JWT: Kanidm issues opaque access tokens when openid is granted or RFC 9068 tokens are off");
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
            let mut kanidm = None;
            let mut rauthy = None;
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--base" => base = it.next().ok_or("--base needs a value")?.clone(),
                    "--rauthy-issuer" => rauthy = Some(it.next().ok_or("--rauthy-issuer needs a value")?.clone()),
                    "--kanidm-origin" => kanidm = Some(it.next().ok_or("--kanidm-origin needs a value")?.clone()),
                    "--expect-mcp" => expect = true,
                    _ => return Err(format!("unknown option {a}").into()),
                }
            }
            live_contract(&base, expect, rauthy.as_deref(), kanidm.as_deref()).await
        }
        // `keycloak-token` stays for the rollback smoke script.
        Some("token" | "keycloak-token") if args.len() == 1 => provider_token().await,
        _ => Err("usage: ovg-mcp-verify live-contract [--base URL] [--rauthy-issuer URL | --kanidm-origin URL] [--expect-mcp] | token".into()),
    }
}
