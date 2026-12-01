//! Native-only Desktop public-client negotiation. The browser retains its Web
//! session; only this host knows the PKCE verifier. The exact HTTPS callback is
//! still a candidate profile: an OS app-link handler is separately qualified.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

pub const CLIENT_ID: &str = "openvietgis-desktop";
type R<T> = Result<T, &'static str>;

fn secret() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    for i in 0..2 {
        bytes[i * 16..(i + 1) * 16].copy_from_slice(Uuid::new_v4().as_bytes());
    }
    Zeroizing::new(URL_SAFE_NO_PAD.encode(&*bytes))
}
pub(crate) fn checked_origin(s: &str) -> R<Url> {
    let u = Url::parse(s).map_err(|_| "INVALID_ORIGIN")?;
    if s.len() > 512
        || u.scheme() != "https"
        || u.host_str().is_none()
        || u.origin().ascii_serialization() != s
        || u.port_or_known_default() != Some(443)
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("INVALID_ORIGIN");
    }
    Ok(u)
}
pub(crate) fn opaque(raw: &str, prefix: &str) -> bool {
    raw.strip_prefix(prefix).is_some_and(|v| {
        v.len() == 43
            && URL_SAFE_NO_PAD
                .decode(v)
                .ok()
                .is_some_and(|b| b.len() == 32)
    })
}
pub struct Pending {
    origin: Url,
    device: Uuid,
    state: Zeroizing<String>,
    verifier: Zeroizing<String>,
    started: Instant,
}
/// Deliberately neither Debug nor Serialize. Only the native HTTP exchange
/// consumes this object; the verifier/code never crosses renderer IPC.
pub struct Exchange {
    pub(crate) code: Zeroizing<String>,
    pub(crate) verifier: Zeroizing<String>,
    pub(crate) origin: Url,
    pub(crate) device: Uuid,
}
impl Pending {
    /// The server origin and device are chosen by the trusted native host.
    /// Upstream OIDC nonce validation remains in the existing browser identity
    /// flow. This exchange returns opaque credentials, not an OIDC ID token.
    pub fn begin(origin: &str, device: Uuid) -> R<(Self, Url)> {
        let origin = checked_origin(origin)?;
        if device.is_nil() {
            return Err("INVALID_DEVICE");
        }
        let p = Self {
            origin,
            device,
            state: secret(),
            verifier: secret(),
            started: Instant::now(),
        };
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()));
        let mut auth = p
            .origin
            .join("/desktop/authorize")
            .map_err(|_| "INVALID_ORIGIN")?;
        auth.query_pairs_mut()
            .append_pair("client_id", CLIENT_ID)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &p.state)
            .append_pair("device_id", &p.device.to_string());
        Ok((p, auth))
    }

    pub fn consume(self, callback: &str) -> R<Exchange> {
        if self.started.elapsed() > Duration::from_secs(300) || callback.len() > 4096 {
            return Err("AUTH_EXPIRED");
        }
        let mut u = Url::parse(callback).map_err(|_| "INVALID_CALLBACK")?;
        if u.query().is_some() || !u.username().is_empty() || u.password().is_some() {
            return Err("INVALID_CALLBACK");
        }
        let mut code = None;
        let mut state = None;
        let mut issuer = None;
        for (k, v) in
            url::form_urlencoded::parse(u.fragment().ok_or("INVALID_CALLBACK")?.as_bytes())
        {
            let target = match k.as_ref() {
                "code" => &mut code,
                "state" => &mut state,
                "iss" => &mut issuer,
                _ => return Err("INVALID_CALLBACK"),
            };
            if target.replace(Zeroizing::new(v.into_owned())).is_some() {
                return Err("INVALID_CALLBACK");
            }
        }
        u.set_fragment(None);
        let expected = self
            .origin
            .join("/desktop/callback")
            .map_err(|_| "INVALID_ORIGIN")?;
        if u != expected
            || state.as_deref().map(String::as_str) != Some(self.state.as_str())
            || issuer.as_deref().map(String::as_str)
                != Some(self.origin.origin().ascii_serialization().as_str())
        {
            return Err("AUTH_SCOPE_MISMATCH");
        }
        let code = code
            .filter(|s| opaque(s, "ovg_mc_"))
            .ok_or("INVALID_CALLBACK")?;
        Ok(Exchange {
            code,
            verifier: self.verifier,
            origin: self.origin,
            device: self.device,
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
        Pending::begin("https://gis.example.invalid", Uuid::new_v4()).unwrap()
    }
    fn callback(p: &Pending) -> String {
        let pairs = url::form_urlencoded::Serializer::new(String::new())
            .append_pair(
                "code",
                &format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([8; 32])),
            )
            .append_pair("state", &p.state)
            .append_pair("iss", &p.origin.origin().ascii_serialization())
            .finish();
        format!("https://gis.example.invalid/desktop/callback#{pairs}")
    }
    #[test]
    fn exact_desktop_consent_profile_and_single_use_pkce() {
        let (p, u) = begin();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q.len(), 5);
        assert_eq!(q["client_id"], CLIENT_ID);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["state"].len(), 43);
        assert_eq!(q["device_id"], p.device.to_string());
        assert_eq!(
            q["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()))
        );
        assert!(!u.as_str().contains(p.verifier.as_str()));
        let cb = callback(&p);
        let device = p.device;
        let ex = p.consume(&cb).unwrap();
        assert!(opaque(&ex.code, "ovg_mc_"));
        assert_eq!(ex.device, device);
    }
    #[test]
    fn rejects_issuer_state_duplicates_query_and_unregistered_callback() {
        for mode in 0..8 {
            let (p, _) = begin();
            let cb = callback(&p);
            let bad = match mode {
                0 => cb.replace("/desktop/callback", "/mobile/callback"),
                1 => cb.replace(
                    "iss=https%3A%2F%2Fgis.example.invalid",
                    "iss=https%3A%2F%2Fother.invalid",
                ),
                2 => cb.replace(p.state.as_str(), "wrong"),
                3 => format!("{cb}&code=duplicate"),
                4 => cb.replacen('#', "?", 1),
                5 => cb.replace("/desktop/callback#", "/desktop/callback?x=1#"),
                6 => format!("{cb}&redirect_uri=https://other.invalid"),
                _ => cb.replace("ovg_mc_", "ovg_ma_"),
            };
            assert!(p.consume(&bad).is_err(), "mode {mode}");
        }
    }
    #[test]
    fn rejects_unsafe_origin_and_empty_device() {
        for o in [
            "http://gis.example.invalid",
            "https://gis.example.invalid/",
            "https://user@gis.example.invalid",
            "https://gis.example.invalid/path",
            "https://gis.example.invalid:444",
        ] {
            assert!(checked_origin(o).is_err());
        }
        assert!(Pending::begin("https://gis.example.invalid", Uuid::nil()).is_err());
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
