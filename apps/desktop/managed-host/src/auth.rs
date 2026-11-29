//! Native-host-only PKCE negotiation, not an authorization endpoint or token store.
//! A future reviewed host owns browser launch, discovery, nonce validation and
//! OS key storage. No credential or verifier crosses renderer IPC.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;
type R<T> = Result<T, &'static str>;
fn secret() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 48]);
    for i in 0..3 {
        bytes[i * 16..(i + 1) * 16].copy_from_slice(Uuid::new_v4().as_bytes())
    }
    Zeroizing::new(URL_SAFE_NO_PAD.encode(&*bytes))
}
fn checked_origin(s: &str) -> R<Url> {
    let u = Url::parse(s).map_err(|_| "INVALID_ORIGIN")?;
    if s.len() > 512
        || u.scheme() != "https"
        || u.host_str().is_none()
        || u.origin().ascii_serialization() != s
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("INVALID_ORIGIN");
    }
    Ok(u)
}
fn endpoint(origin: &Url, s: &str) -> R<Url> {
    let u = Url::parse(s).map_err(|_| "INVALID_ENDPOINT")?;
    if s.len() > 2048
        || u.origin() != origin.origin()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err("INVALID_ENDPOINT");
    }
    Ok(u)
}
pub struct Pending {
    origin: Url,
    issuer: String,
    redirect: Url,
    state: Zeroizing<String>,
    nonce: Zeroizing<String>,
    verifier: Zeroizing<String>,
    started: Instant,
}
pub struct Exchange {
    pub code: Zeroizing<String>,
    pub verifier: Zeroizing<String>,
    pub nonce: Zeroizing<String>,
    pub issuer: String,
    pub redirect: String,
}
impl Pending {
    /// Only use with an exact registered client and redirect obtained from
    /// independently authenticated discovery. Never accept discovery from a callback.
    pub fn begin(
        origin: &str,
        issuer: &str,
        authorization: &str,
        client: &str,
        registered_redirect: &str,
    ) -> R<(Self, Url)> {
        let origin = checked_origin(origin)?;
        if issuer.is_empty()
            || issuer.len() > 256
            || client.is_empty()
            || client.len() > 128
            || !client
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err("INVALID_CLIENT");
        }
        let mut auth = endpoint(&origin, authorization)?;
        let redirect = Url::parse(registered_redirect).map_err(|_| "INVALID_REDIRECT")?;
        // Exact HTTPS app/universal redirect only; loopback/custom schemes require a
        // separately reviewed registration profile, not an implicit exception.
        if redirect.scheme() != "https"
            || redirect.host_str().is_none()
            || redirect.query().is_some()
            || redirect.fragment().is_some()
            || !redirect.username().is_empty()
            || redirect.password().is_some()
            || registered_redirect.len() > 1024
        {
            return Err("INVALID_REDIRECT");
        }
        let p = Self {
            origin,
            issuer: issuer.into(),
            redirect,
            state: secret(),
            nonce: secret(),
            verifier: secret(),
            started: Instant::now(),
        };
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()));
        auth.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client)
            .append_pair("redirect_uri", p.redirect.as_str())
            .append_pair("state", &p.state)
            .append_pair("nonce", &p.nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok((p, auth))
    }
    pub fn consume(self, callback: &str) -> R<Exchange> {
        if self.started.elapsed() > Duration::from_secs(300) || callback.len() > 4096 {
            return Err("AUTH_EXPIRED");
        }
        let mut u = Url::parse(callback).map_err(|_| "INVALID_CALLBACK")?;
        if u.fragment().is_some() || !u.username().is_empty() || u.password().is_some() {
            return Err("INVALID_CALLBACK");
        }
        let mut code = None;
        let mut state = None;
        let mut issuer = None;
        for (k, v) in u.query_pairs() {
            let target = match k.as_ref() {
                "code" => &mut code,
                "state" => &mut state,
                "iss" => &mut issuer,
                _ => return Err("INVALID_CALLBACK"),
            };
            if target.replace(v.into_owned()).is_some() {
                return Err("INVALID_CALLBACK");
            }
        }
        u.set_query(None);
        if u != self.redirect
            || state.as_deref() != Some(self.state.as_str())
            || issuer.as_deref() != Some(self.issuer.as_str())
        {
            return Err("AUTH_SCOPE_MISMATCH");
        }
        let c = code
            .filter(|s| !s.is_empty() && s.len() <= 2048 && !s.chars().any(char::is_control))
            .ok_or("INVALID_CALLBACK")?;
        Ok(Exchange {
            code: Zeroizing::new(c),
            verifier: self.verifier,
            nonce: self.nonce,
            issuer: self.issuer,
            redirect: self.redirect.to_string(),
        })
    }
    pub fn origin(&self) -> &Url {
        &self.origin
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn begin() -> (Pending, Url) {
        Pending::begin(
            "https://gis.example.invalid",
            "issuer-a",
            "https://gis.example.invalid/authorize",
            "desktop",
            "https://gis.example.invalid/callback",
        )
        .unwrap()
    }
    fn callback(p: &Pending) -> String {
        let mut u = p.redirect.clone();
        u.query_pairs_mut()
            .append_pair("code", "fixture-code")
            .append_pair("state", &p.state)
            .append_pair("iss", "issuer-a");
        u.to_string()
    }
    #[test]
    fn exact_single_use_pkce() {
        let (p, u) = begin();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(
            q["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()))
        );
        assert!(!u.as_str().contains(p.verifier.as_str()));
        let cb = callback(&p);
        let ex = p.consume(&cb).unwrap();
        assert_eq!(ex.code.as_str(), "fixture-code");
        assert_eq!(ex.nonce.as_str(), q["nonce"]);
    }
    #[test]
    fn reject_redirect_issuer_state_and_duplicate() {
        for mode in 0..4 {
            let (p, _) = begin();
            let cb = callback(&p);
            let bad = match mode {
                0 => cb.replace("/callback", "/other"),
                1 => cb.replace("issuer-a", "issuer-b"),
                2 => cb.replace(p.state.as_str(), "wrong"),
                _ => format!("{cb}&code=duplicate"),
            };
            assert!(p.consume(&bad).is_err());
        }
    }
    #[test]
    fn reject_unsafe_origin_and_endpoint() {
        for o in [
            "http://gis.example.invalid",
            "https://gis.example.invalid/",
            "https://user@gis.example.invalid",
            "https://gis.example.invalid/path",
        ] {
            assert!(checked_origin(o).is_err())
        }
        assert!(Pending::begin(
            "https://gis.example.invalid",
            "issuer",
            "https://evil.invalid/authorize",
            "desktop",
            "https://gis.example.invalid/callback"
        )
        .is_err());
    }
    #[test]
    fn expiry_and_entropy() {
        let (mut p, _) = begin();
        let (q, _) = begin();
        assert_ne!(p.state.as_str(), q.state.as_str());
        assert_ne!(p.verifier.as_str(), q.verifier.as_str());
        p.started = Instant::now() - Duration::from_secs(301);
        let cb = callback(&p);
        assert!(p.consume(&cb).is_err());
    }
}
