//! Signed fixture coverage for the private native bootstrap boundary.
//! The deterministic signing keys below exist only in this test module.
use super::*;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;

const ORIGIN: &str = "https://desktop.example.invalid";
const KEY_ID: &str = "desktop-test-v1";
const SERVER_MS: i64 = 1_700_000_000_000;
const CHALLENGE: &str = "0123456789abcdef0123456789abcdef";

struct Fixture {
    signer: SigningKey,
    trust: ServerTrust,
    scope: Scope,
    layers: BTreeSet<Uuid>,
    anchor: Clock,
    claims: Claims,
    snapshot: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let signer = SigningKey::from_bytes(&[41; 32]);
        let trust = ServerTrust::new(ORIGIN, KEY_ID, signer.verifying_key().to_bytes()).unwrap();
        let identity = Identity {
            origin: ORIGIN.into(),
            session: Uuid::from_u128(1),
            device: Uuid::from_u128(2),
            subject: Uuid::from_u128(3),
        };
        let organization = Uuid::from_u128(4);
        let project = Uuid::from_u128(5);
        let scope = Scope {
            origin: ORIGIN.into(),
            issuer: ORIGIN.into(),
            subject: identity.subject,
            device: identity.device,
            organization,
            project,
            session: managed_id(&identity, organization, project),
        };
        let layer = Uuid::from_u128(6);
        let snapshot = serde_json::to_vec(&json!([{
            "layer_id": layer,
            "source_id": Uuid::from_u128(7),
            "content_revision": "a".repeat(64),
            "schema_revision": "b".repeat(64),
            "cursor": 9,
            "permission_epoch": 2,
            "cacheable": true,
            "features": [{
                "feature_id": "fixture_feature",
                "geometry": {"type": "Point", "coordinates": [105.0, 21.0]},
                "properties": {"name": "Signed fixture"},
                "content_revision": "a".repeat(64)
            }],
            "has_more": false,
            "next_offset": null
        }]))
        .unwrap();
        let claims = Claims {
            version: 1,
            scope: scope.clone(),
            key_id: KEY_ID.into(),
            package_digest: format!("{:x}", Sha256::digest(&snapshot)),
            permission_epoch: 2,
            issued_ms: SERVER_MS,
            expires_ms: SERVER_MS + 60_000,
            can_edit: true,
            can_create: false,
            can_delete: false,
            can_export: false,
        };
        Self {
            signer,
            trust,
            scope,
            layers: BTreeSet::from([layer]),
            anchor: Clock {
                boot_id: "fixture-same-process-anchor".into(),
                monotonic_ms: 5_000,
                wall_ms: SERVER_MS,
            },
            claims,
            snapshot,
        }
    }

    fn envelope(&self) -> Value {
        let payload = serde_json::to_vec(&self.claims).unwrap();
        let proof = challenge_proof(&payload, CHALLENGE);
        json!({
            "profile": "desktop_managed_v1",
            "scope": self.scope,
            "session": {
                "id": self.scope.session,
                "organization_id": self.scope.organization,
                "project_id": self.scope.project,
                "actor_id": self.scope.subject,
                "actor_type": "human",
                "mode": "managed",
                "state": "active",
                "revoked_at": null,
                "permission_epoch": self.claims.permission_epoch,
                "capabilities": {"can_read": true, "can_edit": self.claims.can_edit, "can_delete": false}
            },
            "lease": STANDARD.encode(&payload),
            "signature": STANDARD.encode(self.signer.sign(&payload).to_bytes()),
            "challenge_signature": STANDARD.encode(self.signer.sign(proof.as_bytes()).to_bytes()),
            "package": STANDARD.encode(&self.snapshot),
            "server_ms": self.claims.issued_ms
        })
    }

    fn verify(&self, envelope: &Value) -> R<VerifiedPackage> {
        VerifiedPackage::verify(
            envelope_bytes(envelope),
            self.scope.clone(),
            &self.layers,
            true,
            CHALLENGE,
            &self.trust,
            self.anchor.clone(),
        )
    }

    fn at(&self, elapsed_ms: u64) -> Clock {
        Clock {
            boot_id: self.anchor.boot_id.clone(),
            monotonic_ms: self.anchor.monotonic_ms + elapsed_ms,
            wall_ms: self.anchor.wall_ms + i64::try_from(elapsed_ms).unwrap(),
        }
    }
}

fn challenge_proof(payload: &[u8], challenge: &str) -> String {
    format!(
        "ovg-desktop-offline-v1:{challenge}:{:x}",
        Sha256::digest(payload)
    )
}

fn envelope_bytes(envelope: &Value) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(serde_json::to_vec(envelope).unwrap())
}

#[test]
fn valid_signed_fixture_preserves_exact_snapshot_scope_and_anchor() {
    let fixture = Fixture::new();
    let envelope = fixture.envelope();
    // Fixed v1 wire bytes for the synthetic test key, lease and challenge.
    assert_eq!(
        STANDARD.encode(fixture.signer.verifying_key().to_bytes()),
        "+kg0FH9uaQw2k+/2EzYEZAPNiuKhTzGzxAc1hWkjlWU=",
    );
    assert_eq!(
        envelope["signature"],
        "v8/MGZvdCozbNUOH+/qn2Fh9T0Y6YTes9JOyESeY/CzNdXYHeWbUCqxDL0GL9fkcthrYwBpJyI2Uf/4XNyF2Cw==",
    );
    assert_eq!(
        envelope["challenge_signature"],
        "HmZxgs/2ZrZNh8DXsDXpQ2TI8mxzWxVBgawfV4eS6QiBawzO6Joc74zMScnqyVphMyue1Wb6FqvSdiJ5VtB+Aw==",
    );
    let verified = fixture.verify(&envelope).unwrap();
    assert_eq!(verified.scope(), &fixture.scope);
    assert_eq!(verified.snapshot().unwrap(), fixture.snapshot.as_slice());
    assert_eq!(verified.anchor.boot_id, fixture.anchor.boot_id);
    assert_eq!(verified.anchor.monotonic_ms, fixture.anchor.monotonic_ms);
    verified
        .lease()
        .unwrap()
        .check(
            &fixture.at(1),
            &fixture.scope,
            fixture.claims.permission_epoch,
            true,
        )
        .unwrap();
}

#[test]
fn altered_lease_payload_requires_both_challenge_proof_and_payload_signature() {
    let fixture = Fixture::new();
    let mut envelope = fixture.envelope();
    let mut claims = fixture.claims.clone();
    claims.expires_ms += 1;
    let altered = serde_json::to_vec(&claims).unwrap();
    envelope["lease"] = json!(STANDARD.encode(&altered));

    // The original challenge proof must reject different lease bytes.
    assert!(matches!(fixture.verify(&envelope), Err(Error::Locked)));

    // Even a correctly signed challenge proof cannot replace the lease signature.
    let proof = challenge_proof(&altered, CHALLENGE);
    envelope["challenge_signature"] =
        json!(STANDARD.encode(fixture.signer.sign(proof.as_bytes()).to_bytes()));
    assert!(matches!(fixture.verify(&envelope), Err(Error::Locked)));
}

#[test]
fn altered_snapshot_cannot_reuse_a_valid_signed_package_digest() {
    let fixture = Fixture::new();
    let mut envelope = fixture.envelope();
    let mut snapshot: Value = serde_json::from_slice(&fixture.snapshot).unwrap();
    snapshot[0]["features"][0]["properties"]["name"] = json!("Different feature");
    envelope["package"] = json!(STANDARD.encode(serde_json::to_vec(&snapshot).unwrap()));
    assert!(matches!(fixture.verify(&envelope), Err(Error::Locked)));
}

#[test]
fn a_prior_challenge_response_cannot_be_reanchored_as_a_new_bootstrap() {
    let fixture = Fixture::new();
    let result = VerifiedPackage::verify(
        envelope_bytes(&fixture.envelope()),
        fixture.scope.clone(),
        &fixture.layers,
        true,
        "fedcba9876543210fedcba9876543210",
        &fixture.trust,
        fixture.at(59_000),
    );
    assert!(matches!(result, Err(Error::Locked)));
}

#[test]
fn independently_pinned_key_and_key_id_are_required() {
    let fixture = Fixture::new();
    let other = SigningKey::from_bytes(&[42; 32]);
    let wrong_key = ServerTrust::new(ORIGIN, KEY_ID, other.verifying_key().to_bytes()).unwrap();
    let wrong_id = ServerTrust::new(
        ORIGIN,
        "other-key",
        fixture.signer.verifying_key().to_bytes(),
    )
    .unwrap();
    for trust in [&wrong_key, &wrong_id] {
        let result = VerifiedPackage::verify(
            envelope_bytes(&fixture.envelope()),
            fixture.scope.clone(),
            &fixture.layers,
            true,
            CHALLENGE,
            trust,
            fixture.anchor.clone(),
        );
        assert!(matches!(result, Err(Error::Locked)));
    }
}

#[test]
fn unsigned_scope_and_session_fields_cannot_retarget_a_signed_lease() {
    let fixture = Fixture::new();
    for field in ["subject", "device", "organization", "project", "session"] {
        let mut expected = fixture.scope.clone();
        let changed = Uuid::from_u128(99);
        match field {
            "subject" => expected.subject = changed,
            "device" => expected.device = changed,
            "organization" => expected.organization = changed,
            "project" => expected.project = changed,
            "session" => expected.session = changed,
            _ => unreachable!(),
        }
        let mut envelope = fixture.envelope();
        envelope["scope"] = serde_json::to_value(&expected).unwrap();
        envelope["session"]["id"] = json!(expected.session);
        envelope["session"]["actor_id"] = json!(expected.subject);
        envelope["session"]["organization_id"] = json!(expected.organization);
        envelope["session"]["project_id"] = json!(expected.project);
        let result = VerifiedPackage::verify(
            envelope_bytes(&envelope),
            expected,
            &fixture.layers,
            true,
            CHALLENGE,
            &fixture.trust,
            fixture.anchor.clone(),
        );
        assert!(matches!(result, Err(Error::Locked)), "{field}");
    }
}

#[test]
fn the_signed_snapshot_must_match_exactly_the_requested_layers() {
    let fixture = Fixture::new();
    let other = Uuid::from_u128(99);
    let mut extra = fixture.layers.clone();
    extra.insert(other);
    for requested in [BTreeSet::new(), BTreeSet::from([other]), extra] {
        let result = VerifiedPackage::verify(
            envelope_bytes(&fixture.envelope()),
            fixture.scope.clone(),
            &requested,
            true,
            CHALLENGE,
            &fixture.trust,
            fixture.anchor.clone(),
        );
        assert!(matches!(result, Err(Error::Invalid)));
    }
}

#[test]
fn a_signed_read_only_lease_cannot_authorize_an_editable_package() {
    let mut fixture = Fixture::new();
    fixture.claims.can_edit = false;
    let envelope = fixture.envelope();
    assert!(matches!(fixture.verify(&envelope), Err(Error::Locked)));
    assert!(VerifiedPackage::verify(
        envelope_bytes(&envelope),
        fixture.scope.clone(),
        &fixture.layers,
        false,
        CHALLENGE,
        &fixture.trust,
        fixture.anchor.clone(),
    )
    .is_ok());
}

#[test]
fn unsigned_server_time_must_equal_the_signed_issuance_time() {
    let fixture = Fixture::new();
    let mut envelope = fixture.envelope();
    envelope["server_ms"] = json!(SERVER_MS + 1);
    assert!(matches!(fixture.verify(&envelope), Err(Error::Locked)));
}

#[test]
fn even_a_valid_signer_cannot_extend_the_desktop_lease_past_five_minutes() {
    let mut fixture = Fixture::new();
    fixture.claims.expires_ms = SERVER_MS + 300_000;
    assert!(fixture.verify(&fixture.envelope()).is_ok());
    fixture.claims.expires_ms = SERVER_MS + 300_001;
    assert!(matches!(
        fixture.verify(&fixture.envelope()),
        Err(Error::Locked)
    ));
}

#[test]
fn recreating_a_lease_keeps_the_original_anchor_and_expiration() {
    let fixture = Fixture::new();
    let verified = fixture.verify(&fixture.envelope()).unwrap();
    {
        let first = verified.lease().unwrap();
        first
            .check(
                &fixture.at(59_999),
                &fixture.scope,
                fixture.claims.permission_epoch,
                true,
            )
            .unwrap();
    }

    // This is the same lease reconstruction used by same-process store reopen.
    // No sleep, database, process restart or replacement clock is involved.
    let reopened = verified.lease().unwrap();
    reopened
        .check(
            &fixture.at(59_999),
            &fixture.scope,
            fixture.claims.permission_epoch,
            true,
        )
        .unwrap();
    assert!(matches!(
        reopened.check(
            &fixture.at(60_000),
            &fixture.scope,
            fixture.claims.permission_epoch,
            true
        ),
        Err(ovg_managed_mobile::Error::Locked)
    ));
    assert!(matches!(
        verified.lease().unwrap().check(
            &fixture.at(120_000),
            &fixture.scope,
            fixture.claims.permission_epoch,
            true,
        ),
        Err(ovg_managed_mobile::Error::Locked)
    ));

    let mut another_clock = fixture.at(1);
    another_clock.boot_id = "different-process-clock".into();
    assert!(matches!(
        verified.lease().unwrap().check(
            &another_clock,
            &fixture.scope,
            fixture.claims.permission_epoch,
            true,
        ),
        Err(ovg_managed_mobile::Error::Locked)
    ));
}

#[test]
fn managed_identity_matches_the_shared_server_known_vector() {
    let identity = Identity {
        origin: ORIGIN.into(),
        session: Uuid::from_u128(1),
        device: Uuid::from_u128(2),
        subject: Uuid::from_u128(3),
    };
    assert_eq!(
        managed_id(&identity, Uuid::from_u128(4), Uuid::from_u128(5)),
        Uuid::parse_str("f39e876d-8d6a-8d00-8941-51c0e8150b92").unwrap(),
    );
}
