//! A native-only, one-shot Desktop PKCE callback gate. Browser callback URLs
//! are untrusted input even if Windows delivered them through a URL scheme.
//! This does not exchange tokens, enroll a server signer, or enable cloud.
use crate::{canonical_desktop_callback, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

const CLIENT_ID: &str = "openvietgis-desktop";
const TTL: Duration = Duration::from_secs(300);
fn original_deadline_alive(instant: Instant, wall: SystemTime) -> bool {
    // Windows monotonic clocks can behave differently around suspend.
    // Never extend an in-flight PKCE grant via suspend or wall-clock rollback.
    let Ok(wall_elapsed) = SystemTime::now().duration_since(wall) else {
        return false;
    };
    instant.elapsed().max(wall_elapsed) <= TTL
}

fn random_token() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    Zeroizing::new(URL_SAFE_NO_PAD.encode(&*bytes))
}
fn origin(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| "MANAGED_AUTH_ORIGIN")?;
    if raw.len() > 512
        || url.scheme() != "https"
        || url.host_str().is_none()
        || url.port_or_known_default() != Some(443)
        || url.origin().ascii_serialization() != raw
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("MANAGED_AUTH_ORIGIN");
    }
    Ok(url)
}
pub struct NativeGrant {
    /// These fields must never be passed through JS invoke or a serialized event.
    pub(crate) code: Zeroizing<String>,
    pub(crate) verifier: Zeroizing<String>,
    pub(crate) origin: String,
    pub(crate) device: Uuid,
    issued: Instant,
    issued_wall: SystemTime,
}
impl NativeGrant {
    pub fn alive(&self) -> bool {
        original_deadline_alive(self.issued, self.issued_wall)
    }
    /// Native transport only: consume the grant; never put credentials into an
    /// argument list, environment, renderer message, debug log or disk file.
    pub fn write_to(
        self,
        writer: &mut impl std::io::Write,
        profile: &crate::enrollment::EnrollmentProfile,
    ) -> Result<()> {
        if !self.alive() {
            return Err("MANAGED_AUTH_EXPIRED");
        }
        crate::enrollment::write_grant(
            writer,
            profile,
            &self.origin,
            self.device,
            self.issued_wall,
            &self.code,
            &self.verifier,
        )
    }
}
struct Pending {
    origin: String,
    device: Uuid,
    state: Zeroizing<String>,
    verifier: Zeroizing<String>,
    issued: Instant,
    issued_wall: SystemTime,
}
#[derive(Default)]
struct State {
    pending: Option<Pending>,
    received: Option<NativeGrant>,
}
#[derive(Default)]
pub struct AuthorizationGate {
    state: Mutex<State>,
}
impl AuthorizationGate {
    /// The issuer is a trusted build-time deployment origin, not a renderer
    /// argument. A new request invalidates the previous pending login.
    pub fn begin(&self, trusted_origin: &str, device: Uuid) -> Result<Url> {
        let mut state = self.state.lock().map_err(|_| "MANAGED_AUTH_LOCKED")?;
        state.pending.take();
        state.received.take();
        let mut url = origin(trusted_origin)?
            .join("/desktop/authorize")
            .map_err(|_| "MANAGED_AUTH_ORIGIN")?;
        if device.is_nil() {
            return Err("MANAGED_AUTH_DEVICE");
        }
        let pending = Pending {
            origin: trusted_origin.into(),
            device,
            state: random_token(),
            verifier: random_token(),
            issued: Instant::now(),
            issued_wall: SystemTime::now(),
        };
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(pending.verifier.as_bytes()));
        url.query_pairs_mut()
            .append_pair("client_id", CLIENT_ID)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &pending.state)
            .append_pair("device_id", &pending.device.to_string());
        state.pending = Some(pending);
        Ok(url)
    }
    /// OS-delivered URL is validated with exact pinned issuer, fixed callback
    /// path, PKCE state and one-use code. Any attempted callback consumes the
    /// outstanding pending request, requiring a fresh browser grant on error.
    pub fn accept_callback(&self, raw: &str) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| "MANAGED_AUTH_LOCKED")?;
        let pending = state.pending.take().ok_or("MANAGED_AUTH_NO_PENDING")?;
        if !original_deadline_alive(pending.issued, pending.issued_wall) {
            return Err("MANAGED_AUTH_EXPIRED");
        }
        let callback = canonical_desktop_callback(raw, &pending.origin)?;
        let url = Url::parse(&callback).map_err(|_| "MANAGED_INVALID_CALLBACK")?;
        let mut code = None;
        let mut challenge_state = None;
        let mut issuer = None;
        for (key, value) in url::form_urlencoded::parse(
            url.fragment().ok_or("MANAGED_INVALID_CALLBACK")?.as_bytes(),
        ) {
            match key.as_ref() {
                "code" => code = Some(Zeroizing::new(value.into_owned())),
                "state" => challenge_state = Some(value.into_owned()),
                "iss" => issuer = Some(value.into_owned()),
                _ => return Err("MANAGED_INVALID_CALLBACK"),
            };
        }
        if challenge_state.as_deref() != Some(pending.state.as_str())
            || issuer.as_deref() != Some(pending.origin.as_str())
        {
            return Err("MANAGED_AUTH_MISMATCH");
        }
        let code = code.ok_or("MANAGED_INVALID_CALLBACK")?;
        state.received = Some(NativeGrant {
            code,
            verifier: pending.verifier,
            origin: pending.origin,
            device: pending.device,
            issued: pending.issued,
            issued_wall: pending.issued_wall,
        });
        Ok(())
    }
    pub fn status(&self) -> &'static str {
        match self.state.lock() {
            Ok(state) if state.received.as_ref().is_some_and(NativeGrant::alive) => {
                "callback_validated"
            }
            Ok(state)
                if state
                    .pending
                    .as_ref()
                    .is_some_and(|p| original_deadline_alive(p.issued, p.issued_wall)) =>
            {
                "waiting_for_browser"
            }
            _ => "not_authorized",
        }
    }
    /// Only the native enrollment transport may take the code/verifier.
    /// There is deliberately no JS/HTTP/renderer serialization interface.
    pub fn take_native_grant(&self) -> Result<NativeGrant> {
        let mut state = self.state.lock().map_err(|_| "MANAGED_AUTH_LOCKED")?;
        let grant = state.received.take().ok_or("MANAGED_AUTH_NO_PENDING")?;
        if !grant.alive() {
            return Err("MANAGED_AUTH_EXPIRED");
        }
        Ok(grant)
    }
    pub fn cancel(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.pending.take();
            state.received.take();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn browser_callback(uri: &Url, code: &str) -> String {
        let state = uri
            .query_pairs()
            .find(|(k, _)| k == "state")
            .unwrap()
            .1
            .into_owned();
        let mut parsed = Url::parse("openvietgis-desktop://auth/callback").unwrap();
        parsed.set_fragment(Some(
            &url::form_urlencoded::Serializer::new(String::new())
                .append_pair("code", code)
                .append_pair("state", &state)
                .append_pair("iss", "https://gis.example.invalid")
                .finish(),
        ));
        parsed.to_string()
    }
    #[test]
    fn exact_pkce_one_use_browser_callback_and_no_replay() {
        let gate = AuthorizationGate::default();
        let device = Uuid::new_v4();
        let url = gate.begin("https://gis.example.invalid", device).unwrap();
        assert_eq!(url.path(), "/desktop/authorize");
        assert_eq!(url.query_pairs().count(), 5);
        let params = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(params["code_challenge"].len(), 43);
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(gate.status(), "waiting_for_browser");
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([81; 32]));
        let callback = browser_callback(&url, &code);
        gate.accept_callback(&callback).unwrap();
        assert_eq!(gate.status(), "callback_validated");
        assert_eq!(
            gate.accept_callback(&callback).unwrap_err(),
            "MANAGED_AUTH_NO_PENDING"
        );
        let grant = gate.take_native_grant().unwrap();
        assert_eq!(&*grant.code, &code);
        assert_eq!(grant.device, device);
        assert_eq!(grant.origin, "https://gis.example.invalid");
        assert_eq!(
            URL_SAFE_NO_PAD.encode(Sha256::digest(grant.verifier.as_bytes())),
            params["code_challenge"]
        );
        assert_eq!(gate.status(), "not_authorized");
        assert!(gate.take_native_grant().is_err());
    }
    #[test]
    fn malicious_callback_consumes_pending_without_leaking_issuer_or_code() {
        let gate = AuthorizationGate::default();
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([81; 32]));
        let url = gate
            .begin("https://gis.example.invalid", Uuid::new_v4())
            .unwrap();
        let good = browser_callback(&url, &code);
        assert!(gate
            .accept_callback(&good.replace("auth/callback", "evil/callback"))
            .is_err());
        assert!(gate.accept_callback(&good).is_err());
        let url = gate
            .begin("https://gis.example.invalid", Uuid::new_v4())
            .unwrap();
        let good = browser_callback(&url, &code);
        let wrong = good.replace("state=", "state=bad");
        assert!(gate.accept_callback(&wrong).is_err());
        assert!(gate.take_native_grant().is_err());
        gate.begin("https://gis.example.invalid", Uuid::new_v4())
            .unwrap();
        gate.cancel();
        assert_eq!(gate.status(), "not_authorized");
    }
    #[test]
    fn completed_callback_never_extends_the_original_pkce_expiry() {
        let gate = AuthorizationGate::default();
        let url = gate
            .begin("https://gis.example.invalid", Uuid::new_v4())
            .unwrap();
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([82; 32]));
        let callback = browser_callback(&url, &code);
        gate.accept_callback(&callback).unwrap();
        {
            let mut state = gate.state.lock().unwrap();
            let received = state.received.as_mut().unwrap();
            received.issued = Instant::now() - TTL - Duration::from_secs(1);
            received.issued_wall = SystemTime::now() - TTL - Duration::from_secs(1);
        }
        assert_eq!(gate.status(), "not_authorized");
        assert_eq!(gate.take_native_grant().err(), Some("MANAGED_AUTH_EXPIRED"));
    }
    #[test]
    fn origin_is_canonical_https_and_device_belongs_to_native() {
        let gate = AuthorizationGate::default();
        for bad in [
            "http://gis.example.invalid",
            "https://gis.example.invalid/",
            "https://gis.example.invalid:8443",
            "https://user@gis.example.invalid",
            "https://gis.example.invalid/desktop/authorize",
        ] {
            assert!(gate.begin(bad, Uuid::new_v4()).is_err());
        }
        assert!(gate
            .begin("https://gis.example.invalid", Uuid::nil())
            .is_err());
    }
}
