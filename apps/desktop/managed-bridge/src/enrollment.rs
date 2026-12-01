//! Native-only first-enrollment contract shared by the parent and SQLCipher
//! process. The browser and renderer cannot provision trust, select an issuer,
//! pass credentials or supply a filesystem path.
use crate::Result;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"OVGENR01";
const MAX_GRANT: usize = 4096;
const TTL_MS: u64 = 300_000;

/// Candidate first enrollment intentionally supports one pinned deployment and
/// one workspace per Windows user. Re-enrollment/migration of pending edits
/// is a separate operation and must never be implemented by overwriting a vault.
pub const FIRST_SLOT: Uuid = Uuid::from_u128(0x97c1e0fa_716a_4f44_9874_ba40ac74f501);
#[derive(Clone)]
pub struct EnrollmentProfile {
    pub origin: String,
    pub key_id: String,
    pub public_key: [u8; 32],
    pub organization: Uuid,
    pub project: Uuid,
    pub layers: Vec<Uuid>,
    pub request_edit: bool,
    qa_namespace: Option<String>,
    qa_loopback: Option<QaLoopback>,
}

/// Debug Windows QA only. All fields are PUBLIC build pins; no server
/// private key, credentials, runtime resolver or arbitrary proxy.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QaLoopback {
    pub port: u16,
    pub ca_pem_base64: String,
    pub leaf_spki_sha256: String,
    pub browser_exe: String,
    pub browser_sha256: String,
}
impl QaLoopback {
    fn valid(&self) -> bool {
        let decoded = STANDARD.decode(&self.ca_pem_base64);
        self.port >= 1024
            && self.ca_pem_base64.len() <= 16384
            && decoded.is_ok_and(|b| {
                b.len() <= 12288
                    && b.starts_with(b"-----BEGIN CERTIFICATE-----")
                    && b.windows(27)
                        .filter(|v| *v == b"-----BEGIN CERTIFICATE-----")
                        .count()
                        == 1
                    && !b.windows(11).any(|v| v == b"PRIVATE KEY")
                    && STANDARD.encode(&b) == self.ca_pem_base64
            })
            && STANDARD
                .decode(&self.leaf_spki_sha256)
                .is_ok_and(|b| b.len() == 32 && STANDARD.encode(&b) == self.leaf_spki_sha256)
            && self.browser_exe.len() <= 512
            && !self.browser_exe.contains(['"', '\0', '\r', '\n'])
            && self.browser_sha256.len() == 64
            && self
                .browser_sha256
                .bytes()
                .all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageIdentity {
    pub version: u8,
    pub profile_fingerprint: String,
    pub slot: Uuid,
    pub qa_namespace: Option<String>,
}
impl EnrollmentProfile {
    pub fn parse(
        origin: &str,
        key_id: &str,
        key: &str,
        org: &str,
        project: &str,
        layers: &str,
        edit: &str,
    ) -> Result<Self> {
        let parsed = url::Url::parse(origin).map_err(|_| "MANAGED_ENROLLMENT_PROFILE")?;
        if origin.len() > 512
            || parsed.scheme() != "https"
            || parsed.host_str().is_none()
            || parsed.origin().ascii_serialization() != origin
            || parsed.port_or_known_default() != Some(443)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || key_id.is_empty()
            || key_id.len() > 128
            || !key_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
            || key.len() != 64
            || !key.bytes().all(|b| b.is_ascii_hexdigit())
            || !matches!(edit, "0" | "1")
        {
            return Err("MANAGED_ENROLLMENT_PROFILE");
        }
        let mut public_key = [0; 32];
        for (i, byte) in public_key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&key[i * 2..i * 2 + 2], 16)
                .map_err(|_| "MANAGED_ENROLLMENT_PROFILE")?;
        }
        if public_key.iter().all(|b| *b == 0) {
            return Err("MANAGED_ENROLLMENT_PROFILE");
        }
        let uuid = |s: &str| -> Result<Uuid> {
            let id = Uuid::parse_str(s).map_err(|_| "MANAGED_ENROLLMENT_PROFILE")?;
            if id.is_nil() || id.to_string() != s {
                return Err("MANAGED_ENROLLMENT_PROFILE");
            }
            Ok(id)
        };
        if layers.len() > 8 * 37 {
            return Err("MANAGED_ENROLLMENT_PROFILE");
        }
        let list = layers.split(',').map(uuid).collect::<Result<Vec<_>>>()?;
        let unique = list.iter().copied().collect::<BTreeSet<_>>();
        if !(1..=8).contains(&list.len()) || list.len() != unique.len() {
            return Err("MANAGED_ENROLLMENT_PROFILE");
        }
        Ok(Self {
            origin: origin.into(),
            key_id: key_id.into(),
            public_key,
            organization: uuid(org)?,
            project: uuid(project)?,
            layers: unique.into_iter().collect(),
            request_edit: edit == "1",
            qa_namespace: None,
            qa_loopback: None,
        })
    }

    /// Refuse a legacy unpinned resume if even one deployment field is set
    /// but the profile is incomplete or malformed.
    pub fn configuration_present() -> bool {
        [
            option_env!("OVG_MANAGED_SERVER_ORIGIN"),
            option_env!("OVG_MANAGED_SERVER_KEY_ID"),
            option_env!("OVG_MANAGED_SERVER_PUBLIC_KEY_HEX"),
            option_env!("OVG_MANAGED_ORGANIZATION_ID"),
            option_env!("OVG_MANAGED_PROJECT_ID"),
            option_env!("OVG_MANAGED_LAYER_IDS"),
            option_env!("OVG_MANAGED_ALLOW_EDIT"),
            option_env!("OVG_MANAGED_QA_NAMESPACE"),
            option_env!("OVG_MANAGED_QA_LOOPBACK"),
        ]
        .iter()
        .any(Option::is_some)
    }

    /// Native build pins only. No runtime environment/renderer override.
    pub fn configured() -> Result<Self> {
        let profile = Self::parse(
            option_env!("OVG_MANAGED_SERVER_ORIGIN").ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_SERVER_KEY_ID").ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_SERVER_PUBLIC_KEY_HEX")
                .ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_ORGANIZATION_ID")
                .ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_PROJECT_ID").ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_LAYER_IDS").ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
            option_env!("OVG_MANAGED_ALLOW_EDIT").ok_or("MANAGED_ENROLLMENT_NOT_CONFIGURED")?,
        )?;
        let mut profile = match option_env!("OVG_MANAGED_QA_NAMESPACE") {
            Some(namespace) => profile.with_qa_namespace(namespace),
            None if url::Url::parse(&profile.origin)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .is_some_and(|host| host.ends_with(".invalid")) =>
            {
                Err("MANAGED_QA_NAMESPACE")
            }
            None => Ok(profile),
        }?;
        if let Some(raw) = option_env!("OVG_MANAGED_QA_LOOPBACK") {
            if !cfg!(all(windows, debug_assertions)) || raw.len() > 18000 {
                return Err("MANAGED_QA_LOOPBACK");
            }
            let qa: QaLoopback = serde_json::from_str(raw).map_err(|_| "MANAGED_QA_LOOPBACK")?;
            if profile.qa_namespace.is_none()
                || !qa.valid()
                || !std::path::Path::new(&qa.browser_exe).is_absolute()
            {
                return Err("MANAGED_QA_LOOPBACK");
            }
            profile.qa_loopback = Some(qa);
        }
        Ok(profile)
    }
    pub fn qa_loopback(&self) -> Option<&QaLoopback> {
        self.qa_loopback.as_ref()
    }

    /// QA may only use a reserved, non-public .invalid DNS suffix and a
    /// unique 128-bit namespace; it never shares a production root or slot.
    pub fn with_qa_namespace(mut self, namespace: &str) -> Result<Self> {
        if namespace.len() != 32
            || !namespace
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || namespace == "00000000000000000000000000000000"
            || !url::Url::parse(&self.origin)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .is_some_and(|h| h.ends_with(".invalid"))
        {
            return Err("MANAGED_QA_NAMESPACE");
        }
        self.qa_namespace = Some(namespace.into());
        Ok(self)
    }
    pub fn qa_namespace(&self) -> Option<&str> {
        self.qa_namespace.as_deref()
    }
    pub fn relative_root(&self) -> std::path::PathBuf {
        let base = std::path::PathBuf::from("OpenVietGIS");
        match &self.qa_namespace {
            Some(ns) => base.join("ManagedCandidateQA").join(ns).join("v1"),
            None => base.join("ManagedCandidate").join("v1"),
        }
    }
    pub fn slot(&self) -> Uuid {
        match &self.qa_namespace {
            None => FIRST_SLOT,
            Some(ns) => {
                let mut digest = Sha256::new();
                digest.update(b"ovg-managed-qa-slot-v1\0");
                digest.update(ns.as_bytes());
                digest.update(self.fingerprint().as_bytes());
                let mut bytes = [0u8; 16];
                bytes.copy_from_slice(&digest.finalize()[..16]);
                bytes[6] = (bytes[6] & 15) | 0x40;
                bytes[8] = (bytes[8] & 63) | 0x80;
                Uuid::from_bytes(bytes)
            }
        }
    }
    pub fn identity(&self) -> PackageIdentity {
        PackageIdentity {
            version: 1,
            profile_fingerprint: self.fingerprint(),
            slot: self.slot(),
            qa_namespace: self.qa_namespace.clone(),
        }
    }
    pub fn fingerprint(&self) -> String {
        let mut h = Sha256::new();
        h.update(b"ovg-desktop-enrollment-profile-v1\0");
        for text in [&self.origin, &self.key_id] {
            h.update((text.len() as u32).to_be_bytes());
            h.update(text.as_bytes())
        }
        h.update(self.public_key);
        h.update(self.organization.as_bytes());
        h.update(self.project.as_bytes());
        h.update([self.request_edit as u8, self.layers.len() as u8]);
        for layer in &self.layers {
            h.update(layer.as_bytes())
        }
        if let Some(ns) = &self.qa_namespace {
            h.update(b"qa-namespace\0");
            h.update(ns.as_bytes());
        }
        if let Some(qa) = &self.qa_loopback {
            h.update(b"qa-loopback-v1\0");
            let bytes = serde_json::to_vec(qa).expect("serializable public pins");
            h.update((bytes.len() as u32).to_be_bytes());
            h.update(bytes);
        }
        format!("{:x}", h.finalize())
    }
}

pub(crate) fn wall_ms(wall: SystemTime) -> Result<u64> {
    let millis = wall
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "MANAGED_AUTH_EXPIRED")?
        .as_millis();
    u64::try_from(millis).map_err(|_| "MANAGED_AUTH_EXPIRED")
}
fn valid_token(raw: &str, prefix: &str) -> bool {
    raw.strip_prefix(prefix).is_some_and(|value| {
        value.len() == 43
            && URL_SAFE_NO_PAD
                .decode(value)
                .ok()
                .is_some_and(|b| b.len() == 32 && URL_SAFE_NO_PAD.encode(b) == value)
    })
}
#[derive(Serialize)]
struct GrantOut<'a> {
    version: u8,
    profile: String,
    origin: &'a str,
    device: Uuid,
    issued_ms: u64,
    code: &'a str,
    verifier: &'a str,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipeGrant {
    version: u8,
    profile: String,
    origin: String,
    device: Uuid,
    issued_ms: u64,
    code: String,
    verifier: String,
}
impl Drop for PipeGrant {
    fn drop(&mut self) {
        self.code.zeroize();
        self.verifier.zeroize();
    }
}
impl PipeGrant {
    /// The caller is the native sidecar and already validated the frame against
    /// its own build pin. No JS-visible representation exists.
    pub fn into_secrets(mut self) -> (Zeroizing<String>, Zeroizing<String>, Uuid) {
        (
            Zeroizing::new(std::mem::take(&mut self.code)),
            Zeroizing::new(std::mem::take(&mut self.verifier)),
            self.device,
        )
    }
    pub fn validate(&self, profile: &EnrollmentProfile) -> Result<()> {
        if self.version != 1
            || self.profile != profile.fingerprint()
            || self.origin != profile.origin
            || self.device.is_nil()
            || !valid_token(&self.code, "ovg_mc_")
            || !valid_token(&self.verifier, "")
        {
            return Err("MANAGED_ENROLLMENT_GRANT");
        }
        let now = wall_ms(SystemTime::now())?;
        if now
            .checked_sub(self.issued_ms)
            .is_none_or(|age| age >= TTL_MS)
        {
            return Err("MANAGED_AUTH_EXPIRED");
        }
        Ok(())
    }
}
pub(crate) fn write_grant(
    writer: &mut impl Write,
    profile: &EnrollmentProfile,
    origin: &str,
    device: Uuid,
    issued: SystemTime,
    code: &str,
    verifier: &str,
) -> Result<()> {
    let issued_ms = wall_ms(issued)?;
    if origin != profile.origin
        || device.is_nil()
        || !valid_token(code, "ovg_mc_")
        || !valid_token(verifier, "")
    {
        return Err("MANAGED_ENROLLMENT_GRANT");
    }
    if wall_ms(SystemTime::now())?
        .checked_sub(issued_ms)
        .is_none_or(|age| age >= TTL_MS)
    {
        return Err("MANAGED_AUTH_EXPIRED");
    }
    let bytes = Zeroizing::new(
        serde_json::to_vec(&GrantOut {
            version: 1,
            profile: profile.fingerprint(),
            origin,
            device,
            issued_ms,
            code,
            verifier,
        })
        .map_err(|_| "MANAGED_ENROLLMENT_GRANT")?,
    );
    if bytes.is_empty() || bytes.len() > MAX_GRANT {
        return Err("MANAGED_ENROLLMENT_GRANT");
    }
    writer
        .write_all(MAGIC)
        .and_then(|_| writer.write_all(&(bytes.len() as u32).to_be_bytes()))
        .and_then(|_| writer.write_all(&bytes))
        .and_then(|_| writer.flush())
        .map_err(|_| "MANAGED_PIPE_FAILED")
}
pub fn read_grant(reader: &mut impl Read, profile: &EnrollmentProfile) -> Result<PipeGrant> {
    let mut header = [0u8; 12];
    reader
        .read_exact(&mut header)
        .map_err(|_| "MANAGED_PIPE_FAILED")?;
    if &header[..8] != MAGIC {
        return Err("MANAGED_ENROLLMENT_GRANT");
    }
    let n = u32::from_be_bytes(header[8..].try_into().unwrap()) as usize;
    if n == 0 || n > MAX_GRANT {
        return Err("MANAGED_ENROLLMENT_GRANT");
    }
    let mut bytes = Zeroizing::new(vec![0u8; n]);
    reader
        .read_exact(&mut bytes)
        .map_err(|_| "MANAGED_PIPE_FAILED")?;
    let grant: PipeGrant =
        serde_json::from_slice(&bytes).map_err(|_| "MANAGED_ENROLLMENT_GRANT")?;
    grant.validate(profile)?;
    Ok(grant)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile() -> EnrollmentProfile {
        EnrollmentProfile::parse(
            "https://gis.example.invalid",
            "candidate-key",
            &"ab".repeat(32),
            "00000000-0000-0000-0000-000000000001",
            "00000000-0000-0000-0000-000000000002",
            "00000000-0000-0000-0000-000000000003",
            "1",
        )
        .unwrap()
    }
    #[test]
    fn bounded_native_grant_matches_exact_build_profile() {
        let p = profile();
        let mut bytes = Vec::new();
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([2; 32]));
        let verifier = URL_SAFE_NO_PAD.encode([3; 32]);
        let device = Uuid::new_v4();
        write_grant(
            &mut bytes,
            &p,
            &p.origin,
            device,
            SystemTime::now(),
            &code,
            &verifier,
        )
        .unwrap();
        let mut other = p.clone();
        other.request_edit = false;
        assert!(read_grant(&mut bytes.as_slice(), &other).is_err());
        other = p.clone();
        other.public_key[0] ^= 1;
        assert!(read_grant(&mut bytes.as_slice(), &other).is_err());
        let grant = read_grant(&mut bytes.as_slice(), &p).unwrap();
        let (actual_code, actual_verifier, actual_device) = grant.into_secrets();
        assert_eq!(*actual_code, code);
        assert_eq!(*actual_verifier, verifier);
        assert_eq!(actual_device, device);
        for n in [0, MAX_GRANT + 1] {
            let mut header = MAGIC.to_vec();
            header.extend((n as u32).to_be_bytes());
            assert!(read_grant(&mut header.as_slice(), &p).is_err());
        }
        assert!(read_grant(&mut &bytes[..11], &p).is_err());
    }
    #[test]
    fn expiry_origin_device_and_secret_validation_fail_before_network() {
        let p = profile();
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([2; 32]));
        let verifier = URL_SAFE_NO_PAD.encode([3; 32]);
        let device = Uuid::new_v4();
        let mut output = Vec::new();
        for (origin, device, issued, code, verifier) in [
            (
                "https://other.invalid",
                device,
                SystemTime::now(),
                code.as_str(),
                verifier.as_str(),
            ),
            (
                p.origin.as_str(),
                Uuid::nil(),
                SystemTime::now(),
                code.as_str(),
                verifier.as_str(),
            ),
            (
                p.origin.as_str(),
                device,
                SystemTime::now() - std::time::Duration::from_secs(301),
                code.as_str(),
                verifier.as_str(),
            ),
            (
                p.origin.as_str(),
                device,
                SystemTime::now() + std::time::Duration::from_secs(30),
                code.as_str(),
                verifier.as_str(),
            ),
            (
                p.origin.as_str(),
                device,
                SystemTime::now(),
                "ovg_ma_bad",
                verifier.as_str(),
            ),
            (
                p.origin.as_str(),
                device,
                SystemTime::now(),
                code.as_str(),
                "bad",
            ),
        ] {
            assert!(write_grant(&mut output, &p, origin, device, issued, code, verifier).is_err());
            assert!(output.is_empty());
        }
    }
    #[test]
    fn profile_rejects_unsafe_origin_key_scope_and_duplicate_layers() {
        let p = profile();
        assert!(EnrollmentProfile::parse(
            "http://gis.example.invalid",
            &p.key_id,
            &"ab".repeat(32),
            &p.organization.to_string(),
            &p.project.to_string(),
            &p.layers[0].to_string(),
            "1"
        )
        .is_err());
        assert!(EnrollmentProfile::parse(
            &p.origin,
            &p.key_id,
            &"0".repeat(64),
            &p.organization.to_string(),
            &p.project.to_string(),
            &p.layers[0].to_string(),
            "1"
        )
        .is_err());
        assert!(EnrollmentProfile::parse(
            &p.origin,
            &p.key_id,
            &"ab".repeat(32),
            &p.organization.to_string(),
            &p.project.to_string(),
            &format!("{0},{0}", p.layers[0]),
            "1"
        )
        .is_err());
    }
}

#[cfg(test)]
mod qa_tests {
    use super::*;
    fn p(origin: &str) -> EnrollmentProfile {
        EnrollmentProfile::parse(
            origin,
            "fixture-key",
            &"ab".repeat(32),
            "00000000-0000-0000-0000-000000000004",
            "00000000-0000-0000-0000-000000000005",
            "00000000-0000-0000-0000-000000000006",
            "1",
        )
        .unwrap()
    }
    #[test]
    fn qa_namespace_isolated_from_every_normal_profile_and_other_qa_builds() {
        let normal = p("https://windows-vault.example.invalid");
        let qa = normal.clone().with_qa_namespace(&"a".repeat(32)).unwrap();
        let other = normal.clone().with_qa_namespace(&"b".repeat(32)).unwrap();
        assert_ne!(qa.slot(), normal.slot());
        assert_ne!(qa.slot(), other.slot());
        assert_ne!(qa.relative_root(), normal.relative_root());
        assert_ne!(qa.relative_root(), other.relative_root());
        assert_ne!(qa.fingerprint(), normal.fingerprint());
        assert_ne!(qa.identity(), other.identity());
        for invalid in [
            "../../other",
            "00000000000000000000000000000000",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "abc",
        ] {
            assert!(normal.clone().with_qa_namespace(invalid).is_err());
        }
        assert!(p("https://example.com")
            .with_qa_namespace(&"a".repeat(32))
            .is_err());
    }
}
