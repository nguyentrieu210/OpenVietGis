//! Native OIDC discovery, code exchange and signed ID-token verification.
//! The existing auth-session API and provider allowlist remain the authority;
//! untrusted token headers never select a key URL or an issuer.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use jsonwebtoken::jwk::{
    AlgorithmParameters, Jwk, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse,
};
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use ovg_core::Timestamp;
use reqwest::{Client, RequestBuilder};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_METADATA_BYTES: usize = 32 * 1024;
const MAX_TOKEN_BYTES: usize = 64 * 1024;
const MAX_JWKS_BYTES: usize = 128 * 1024;
const MAX_JWT_CHARS: usize = 16 * 1024;
const MAX_DEVELOPMENT_CA_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct OidcMetadata {
    pub(crate) authorization_endpoint: String,
    pub(crate) token_endpoint: String,
    pub(crate) jwks_uri: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct VerifiedOidcClaims {
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) display_name: String,
    /// A real name claim, absent when `display_name` fell back to a login or ID.
    #[serde(default)]
    pub(crate) full_name: Option<String>,
    pub(crate) email: Option<String>,
    pub(crate) email_verified: bool,
}

#[derive(Debug)]
pub(crate) enum OidcWorkerError {
    InvalidResponse(String),
    Internal(String),
}

type Result<T> = std::result::Result<T, OidcWorkerError>;

fn invalid(reason: &'static str) -> OidcWorkerError {
    OidcWorkerError::InvalidResponse(reason.to_owned())
}

async fn client(issuer: &Url, endpoint: &Url, development_ca: Option<&Path>) -> Result<Client> {
    let mut builder = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(Duration::from_secs(5))
        // A discovery document may name other HTTPS hosts (Google does),
        // but neither discovery nor token/JWKS requests may follow redirects.
        .redirect(reqwest::redirect::Policy::none());
    if let Some(path) = development_ca.filter(|_| uses_development_ca(issuer, endpoint)) {
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|_| invalid("cannot read development OIDC CA"))?;
        let mut pem = Vec::new();
        file.take(MAX_DEVELOPMENT_CA_BYTES + 1)
            .read_to_end(&mut pem)
            .await
            .map_err(|_| invalid("cannot read development OIDC CA"))?;
        if pem.len() as u64 > MAX_DEVELOPMENT_CA_BYTES {
            return Err(invalid("development OIDC CA too large"));
        }
        let certificates = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|_| invalid("invalid development OIDC CA"))?;
        if certificates.is_empty() {
            return Err(invalid("empty development OIDC CA"));
        }
        builder = builder.tls_built_in_root_certs(false).no_proxy();
        for certificate in certificates {
            builder = builder.add_root_certificate(certificate);
        }
    }
    builder
        .build()
        .map_err(|_| OidcWorkerError::Internal("cannot create OIDC HTTP client".to_owned()))
}

fn uses_development_ca(issuer: &Url, endpoint: &Url) -> bool {
    issuer.scheme() == "https" && is_loopback(issuer) && issuer.origin() == endpoint.origin()
}

fn is_loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn checked_endpoint(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| invalid("invalid OIDC URL"))?;
    if url.username() != "" || url.password().is_some() || url.fragment().is_some() {
        return Err(invalid("OIDC endpoint contains unsupported URL components"));
    }
    if !url.has_host() {
        return Err(invalid("OIDC endpoint has no host"));
    }
    if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(&url)) {
        return Err(invalid("OIDC endpoint must use HTTPS"));
    }
    Ok(url)
}

async fn fetch_json<T: DeserializeOwned>(request: RequestBuilder, max_bytes: usize) -> Result<T> {
    let mut response = request
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| invalid("OIDC provider request failed"))?;
    if !response.status().is_success() {
        return Err(invalid("OIDC provider returned an error"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| invalid("invalid OIDC provider response"))?
    {
        if chunk.len() > max_bytes.saturating_sub(bytes.len()) {
            return Err(invalid("OIDC provider response too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid("invalid OIDC provider JSON"))
}

pub(crate) async fn discover(issuer: &str, development_ca: Option<&Path>) -> Result<OidcMetadata> {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        // OIDC issuer identifiers are exact strings (including a trailing slash).
        // Normalize only the discovery URL, not the signed identity namespace.
        let issuer_url = checked_endpoint(issuer)?;
        if issuer_url.query().is_some() {
            return Err(invalid("OIDC issuer must not contain a query"));
        }
        let discovery_base = issuer.trim_end_matches('/');
        let document_url = checked_endpoint(&format!(
            "{discovery_base}/.well-known/openid-configuration"
        ))?;
        let client = client(&issuer_url, &document_url, development_ca).await?;
        let provider: Value = fetch_json(client.get(document_url), MAX_METADATA_BYTES).await?;
        if provider.get("issuer").and_then(Value::as_str) != Some(issuer) {
            return Err(invalid("OIDC discovery issuer mismatch"));
        }
        let field = |name: &str| -> Result<String> {
            let value = provider
                .get(name)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| invalid("missing OIDC discovery endpoint"))?;
            checked_endpoint(value)?;
            Ok(value.to_owned())
        };
        Ok(OidcMetadata {
            authorization_endpoint: field("authorization_endpoint")?,
            token_endpoint: field("token_endpoint")?,
            jwks_uri: field("jwks_uri")?,
        })
    })
    .await
    .map_err(|_| invalid("OIDC discovery timed out"))?
}

fn allowed_algorithm(alg: Algorithm) -> bool {
    matches!(
        alg,
        Algorithm::HS256
            | Algorithm::HS384
            | Algorithm::HS512
            | Algorithm::RS256
            | Algorithm::RS384
            | Algorithm::RS512
            | Algorithm::ES256
            | Algorithm::ES384
            | Algorithm::EdDSA
    )
}

fn jwk_matches(jwk: &Jwk, algorithm: Algorithm, kid: Option<&str>) -> bool {
    if jwk
        .common
        .public_key_use
        .as_ref()
        .is_some_and(|use_| *use_ != PublicKeyUse::Signature)
        || jwk
            .common
            .key_operations
            .as_ref()
            .is_some_and(|operations| !operations.contains(&KeyOperations::Verify))
        || kid.is_some_and(|kid| jwk.common.key_id.as_deref() != Some(kid))
    {
        return false;
    }

    matches!(
        (algorithm, &jwk.algorithm, jwk.common.key_algorithm),
        (
            Algorithm::RS256,
            AlgorithmParameters::RSA(_),
            None | Some(KeyAlgorithm::RS256)
        ) | (
            Algorithm::RS384,
            AlgorithmParameters::RSA(_),
            None | Some(KeyAlgorithm::RS384)
        ) | (
            Algorithm::RS512,
            AlgorithmParameters::RSA(_),
            None | Some(KeyAlgorithm::RS512)
        ) | (
            Algorithm::ES256,
            AlgorithmParameters::EllipticCurve(_),
            None | Some(KeyAlgorithm::ES256)
        ) | (
            Algorithm::ES384,
            AlgorithmParameters::EllipticCurve(_),
            None | Some(KeyAlgorithm::ES384)
        ) | (
            // Rauthy signs new clients' ID tokens with Ed25519 by default.
            Algorithm::EdDSA,
            AlgorithmParameters::OctetKeyPair(_),
            None | Some(KeyAlgorithm::EdDSA)
        )
    )
}

fn verified_claims(
    token: &str,
    key: &DecodingKey,
    algorithm: Algorithm,
    issuer: &str,
    client_id: &str,
    nonce: &str,
) -> Result<VerifiedOidcClaims> {
    let mut validation = Validation::new(algorithm);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    validation.leeway = 60;
    validation.validate_nbf = true;
    let claims = decode::<Value>(token, key, &validation)
        .map_err(|_| invalid("OIDC ID token signature or claims invalid"))?
        .claims;
    let subject = claims
        .get("sub")
        .and_then(Value::as_str)
        .filter(|subject| !subject.is_empty())
        .ok_or_else(|| invalid("missing OIDC subject"))?;
    if claims.get("iss").and_then(Value::as_str) != Some(issuer)
        || claims.get("nonce").and_then(Value::as_str) != Some(nonce)
    {
        return Err(invalid("OIDC issuer or nonce mismatch"));
    }

    // The audience MUST contain our client. Multiple audiences require azp
    // to identify the authorized party, preventing cross-client token reuse.
    let audiences = match claims.get("aud") {
        Some(Value::String(value)) if value == client_id => 1,
        Some(Value::Array(values))
            if values.iter().all(Value::is_string)
                && values.iter().any(|value| value.as_str() == Some(client_id)) =>
        {
            values.len()
        }
        _ => return Err(invalid("invalid OIDC audience")),
    };
    let authorized_party = claims.get("azp").and_then(Value::as_str);
    if (audiences > 1 && authorized_party != Some(client_id))
        || authorized_party.is_some_and(|party| party != client_id)
    {
        return Err(invalid("invalid OIDC authorized party"));
    }
    if claims.get("iat").is_some_and(|value| {
        value
            .as_i64()
            .is_none_or(|issued| issued > Timestamp::now().timestamp() + 60)
    }) {
        return Err(invalid("invalid OIDC issued-at time"));
    }

    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let text = |key: &str| {
        claims
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    };
    // Rauthy sends given_name/family_name instead of `name`.
    let full_name = text("name").map(str::to_owned).or_else(|| {
        let parts: Vec<&str> = ["given_name", "family_name"]
            .into_iter()
            .filter_map(text)
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    });
    let display_name = full_name.clone().unwrap_or_else(|| {
        text("preferred_username")
            .or_else(|| text("email"))
            .unwrap_or(subject)
            .to_owned()
    });
    Ok(VerifiedOidcClaims {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        display_name,
        full_name,
        email,
        email_verified: claims.get("email_verified") == Some(&Value::Bool(true)),
    })
}

fn verify_id_token(
    token: &str,
    secret: Option<&str>,
    jwks: Option<&JwkSet>,
    issuer: &str,
    client_id: &str,
    nonce: &str,
) -> Result<VerifiedOidcClaims> {
    if token.is_empty() || token.len() > MAX_JWT_CHARS {
        return Err(invalid("invalid OIDC ID token size"));
    }
    let header = decode_header(token).map_err(|_| invalid("invalid OIDC JWT header"))?;
    if !allowed_algorithm(header.alg)
        || header.jku.is_some()
        || header.jwk.is_some()
        || header.x5u.is_some()
        || header
            .kid
            .as_deref()
            .is_some_and(|kid| kid.is_empty() || kid.len() > 256)
    {
        return Err(invalid("unsupported OIDC ID token header"));
    }
    if matches!(
        header.alg,
        Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512
    ) {
        let secret = secret
            .filter(|secret| !secret.is_empty())
            .ok_or_else(|| invalid("missing OIDC HMAC secret"))?;
        return verified_claims(
            token,
            &DecodingKey::from_secret(secret.as_bytes()),
            header.alg,
            issuer,
            client_id,
            nonce,
        );
    }

    let jwks = jwks.ok_or_else(|| invalid("missing OIDC verification keys"))?;
    if jwks.keys.is_empty() || jwks.keys.len() > 32 {
        return Err(invalid("invalid OIDC JWKS size"));
    }
    let mut key_ids = HashSet::new();
    for key in &jwks.keys {
        if let Some(kid) = key.common.key_id.as_deref() {
            if kid.is_empty() || kid.len() > 256 || !key_ids.insert(kid) {
                return Err(invalid("duplicate or invalid OIDC key IDs"));
            }
        }
    }
    for jwk in &jwks.keys {
        if !jwk_matches(jwk, header.alg, header.kid.as_deref()) {
            continue;
        }
        if let Ok(key) = DecodingKey::from_jwk(jwk) {
            if let Ok(claims) = verified_claims(token, &key, header.alg, issuer, client_id, nonce) {
                return Ok(claims);
            }
        }
    }
    Err(invalid("OIDC ID token signature or claims invalid"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn exchange_and_verify(
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
    client_id: &str,
    client_secret: Option<&str>,
    token_endpoint: &str,
    jwks_uri: &str,
    expected_issuer: &str,
    expected_nonce: &str,
    development_ca: Option<&Path>,
) -> Result<VerifiedOidcClaims> {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let issuer_url = checked_endpoint(expected_issuer)?;
        let token_endpoint = checked_endpoint(token_endpoint)?;
        let jwks_uri = checked_endpoint(jwks_uri)?;
        let token_client = client(&issuer_url, &token_endpoint, development_ca).await?;
        let secret = client_secret.filter(|value| !value.is_empty());
        let mut parameters = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", code_verifier),
        ];
        if secret.is_none() {
            parameters.push(("client_id", client_id));
        }
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(parameters)
            .finish();
        let mut request = token_client
            .post(token_endpoint.as_str())
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body);
        if let Some(secret) = secret {
            let encoded = format!(
                "{}:{}",
                url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>()
            );
            let credential = base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                encoded.as_bytes(),
            );
            request = request.header(
                reqwest::header::AUTHORIZATION,
                format!("Basic {credential}"),
            );
        }
        let tokens: Value = fetch_json(request, MAX_TOKEN_BYTES).await?;
        let token = tokens
            .get("id_token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| invalid("missing OIDC ID token"))?;
        let header = decode_header(token).map_err(|_| invalid("invalid OIDC JWT header"))?;
        let jwks = if matches!(
            header.alg,
            Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512
        ) {
            None
        } else {
            let jwks_client = if development_ca.is_some()
                && uses_development_ca(&issuer_url, &token_endpoint)
                    != uses_development_ca(&issuer_url, &jwks_uri)
            {
                client(&issuer_url, &jwks_uri, development_ca).await?
            } else {
                token_client
            };
            Some(fetch_json::<JwkSet>(jwks_client.get(jwks_uri), MAX_JWKS_BYTES).await?)
        };
        verify_id_token(
            token,
            secret,
            jwks.as_ref(),
            expected_issuer,
            client_id,
            expected_nonce,
        )
    })
    .await
    .map_err(|_| invalid("OIDC exchange timed out"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde_json::json;

    #[test]
    fn development_ca_is_restricted_to_the_issuers_https_loopback_origin() {
        let issuer = Url::parse("https://localhost:18443/auth/v1/").unwrap();
        let token = Url::parse("https://localhost:18443/auth/v1/oidc/token").unwrap();
        assert!(uses_development_ca(&issuer, &token));
        for endpoint in [
            "http://localhost:18443/auth/v1/oidc/token",
            "https://localhost:19443/auth/v1/oidc/token",
            "https://127.0.0.1:18443/auth/v1/oidc/token",
            "https://provider.example/auth/v1/oidc/token",
        ] {
            assert!(!uses_development_ca(
                &issuer,
                &Url::parse(endpoint).unwrap()
            ));
        }

        let external = Url::parse("https://provider.example/auth/v1/").unwrap();
        assert!(!uses_development_ca(&external, &external));
    }

    #[tokio::test]
    #[ignore = "requires a disposable Rauthy HTTPS issuer and its private CA"]
    async fn real_loopback_rauthy_uses_only_the_configured_ca() {
        let issuer = std::env::var("OVG_TEST_RAUTHY_ISSUER").unwrap();
        let ca = std::env::var_os("OVG_TEST_RAUTHY_CA_FILE").unwrap();
        let url = checked_endpoint(&issuer).unwrap();
        assert!(uses_development_ca(&url, &url));
        assert!(discover(&issuer, None).await.is_err());
        let metadata = discover(&issuer, Some(Path::new(&ca))).await.unwrap();
        assert_eq!(
            url.origin(),
            Url::parse(&metadata.authorization_endpoint)
                .unwrap()
                .origin()
        );
        assert_eq!(
            url.origin(),
            Url::parse(&metadata.token_endpoint).unwrap().origin()
        );
        assert_eq!(
            url.origin(),
            Url::parse(&metadata.jwks_uri).unwrap().origin()
        );
    }

    fn token(aud: Value, nonce: &str, issuer: &str, exp_delta: i64) -> String {
        let now = Timestamp::now().timestamp();
        encode(
            &Header::new(Algorithm::HS256),
            &json!({
                "iss": issuer,
                "sub": "subject-123",
                "aud": aud,
                "nonce": nonce,
                "name": "Test User",
                "email": "test@example.invalid",
                "email_verified": true,
                "iat": now,
                "nbf": now - 1,
                "exp": now + exp_delta
            }),
            &EncodingKey::from_secret(b"test-secret"),
        )
        .unwrap()
    }

    #[test]
    fn native_hmac_id_token_positive_and_negative_claims() {
        let valid = token(
            json!("client-id"),
            "nonce-123",
            "https://issuer.example",
            300,
        );
        let result = verify_id_token(
            &valid,
            Some("test-secret"),
            None,
            "https://issuer.example",
            "client-id",
            "nonce-123",
        )
        .unwrap();
        assert_eq!(result.subject, "subject-123");
        assert_eq!(result.display_name, "Test User");
        assert!(result.email_verified);

        for (jwt, secret, issuer, audience, nonce) in [
            (
                valid.as_str(),
                Some("wrong-secret"),
                "https://issuer.example",
                "client-id",
                "nonce-123",
            ),
            (
                valid.as_str(),
                Some("test-secret"),
                "https://wrong.example",
                "client-id",
                "nonce-123",
            ),
            (
                valid.as_str(),
                Some("test-secret"),
                "https://issuer.example",
                "other-client",
                "nonce-123",
            ),
            (
                valid.as_str(),
                Some("test-secret"),
                "https://issuer.example",
                "client-id",
                "wrong-nonce",
            ),
        ] {
            assert!(verify_id_token(jwt, secret, None, issuer, audience, nonce).is_err());
        }
        let expired = token(
            json!("client-id"),
            "nonce-123",
            "https://issuer.example",
            -300,
        );
        assert!(verify_id_token(
            &expired,
            Some("test-secret"),
            None,
            "https://issuer.example",
            "client-id",
            "nonce-123"
        )
        .is_err());

        let another = token(
            json!(["client-id", "another-client"]),
            "nonce-123",
            "https://issuer.example",
            300,
        );
        assert!(verify_id_token(
            &another,
            Some("test-secret"),
            None,
            "https://issuer.example",
            "client-id",
            "nonce-123"
        )
        .is_err());
    }

    #[tokio::test]
    async fn discovery_preserves_trailing_slash_in_issuer_identity() {
        use axum::{routing::get, Json, Router};

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let metadata = serde_json::json!({
            "issuer": format!("{origin}/tenant/"),
            "authorization_endpoint": format!("{origin}/authorize"),
            "token_endpoint": format!("{origin}/token"),
            "jwks_uri": format!("{origin}/jwks"),
        });
        let router = Router::new().route(
            "/tenant/.well-known/openid-configuration",
            get(move || {
                let metadata = metadata.clone();
                async move { Json(metadata) }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let accepted = discover(&format!("{origin}/tenant/"), None).await.unwrap();
        assert_eq!(accepted.jwks_uri, format!("{origin}/jwks"));
        assert!(matches!(
            discover(&format!("{origin}/tenant"), None).await,
            Err(OidcWorkerError::InvalidResponse(reason)) if reason == "OIDC discovery issuer mismatch"
        ));
        server.abort();
    }

    #[test]
    fn rejects_unsafe_discovery_urls_and_untrusted_jwt_headers() {
        for raw in [
            "http://example.com",
            "file:///etc/passwd",
            "https://user:pass@example.com",
            "https://example.com/#fragment",
            "javascript:alert(1)",
        ] {
            assert!(checked_endpoint(raw).is_err(), "{raw}");
        }
        assert!(checked_endpoint("https://accounts.google.com").is_ok());
        assert!(checked_endpoint("http://localhost:443").is_ok());
        assert!(verify_id_token("none", None, None, "issuer", "client", "nonce").is_err());
    }
}
