#![cfg(all(feature = "signed-guest-candidate", any(windows, target_os = "linux")))]

use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ovg_core::{ActorContext, ActorType, AppError, TenantScope};
use ovg_module_sdk::declarative::{ActiveGrant, CommandPolicy, Consent};
use ovg_module_sdk::release_v2::{
    canonical, catalog_membership_bytes, Bundle, CatalogMember, ContributionEnvelope, ReleaseTrust,
};
use ovg_module_sdk::trust::{fingerprint, verify_policy, TrustPolicy, VerifiedTrust};
use ovg_module_sdk::wasm_guest::{admit, AdmittedGuest, GuestAdmission};
use ovg_native_accelerator_candidates::sandbox::run_signed_guest;
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

const COMMAND: &str = "read_context";
const PERMISSION: &str = "ext.partner_pub_demo.host_context";
const EPOCH: u64 = 2;
const ECHO: &str = r#"(module
  (memory (export "input") 1)
  (func (export "run") (param i32) (result i32) local.get 0))"#;

struct Fixture {
    wasm: Vec<u8>,
    envelope: ContributionEnvelope,
    publisher: VerifyingKey,
    operator: VerifyingKey,
    publisher_signature: Signature,
    operator_signature: Signature,
    member: CatalogMember,
    scope: TenantScope,
    permissions: BTreeSet<String>,
}

impl Fixture {
    fn new(source: &str) -> Self {
        let wasm = wat::parse_str(source).unwrap();
        let publisher = SigningKey::from_bytes(&[41; 32]);
        let operator = SigningKey::from_bytes(&[42; 32]);
        let platform = std::env::consts::OS;
        let envelope = ContributionEnvelope {
            schema_version: 2,
            publisher_id: "pub".into(),
            extension_key: "partner_pub_demo".into(),
            version: "1.0.0".into(),
            manifest_digest: "a".repeat(64),
            host_api_range: "^1".into(),
            platforms: vec![platform.into()],
            permissions: vec![PERMISSION.into()],
            contribution_digest: fingerprint(&wasm),
            assets: vec![],
            dependencies: vec![],
            issued_at: "2026-12-01T00:00:00Z".into(),
            key_id: fingerprint(publisher.verifying_key().as_bytes()),
        };
        let envelope_bytes = canonical(&envelope).unwrap();
        let envelope_digest = fingerprint(&envelope_bytes);
        let publisher_signature = publisher.sign(&envelope_bytes);
        let review = serde_json::json!({
            "schema": "openvietgis.review.v2",
            "envelope_digest": envelope_digest,
            "epoch": EPOCH,
        });
        let operator_signature = operator.sign(&canonical(&review).unwrap());
        let member = CatalogMember {
            envelope_digest,
            publisher_signature: STANDARD.encode(publisher_signature.to_bytes()),
            operator_signature: STANDARD.encode(operator_signature.to_bytes()),
        };
        let scope = TenantScope {
            organization_id: Uuid::new_v4(),
            workspace_id: None,
            project_id: Some(Uuid::new_v4()),
            actor: ActorContext {
                actor_type: ActorType::Human,
                actor_id: Uuid::new_v4(),
                credential_id: None,
                email: None,
            },
            permissions: vec![],
        };
        Self {
            wasm,
            envelope,
            publisher: publisher.verifying_key(),
            operator: operator.verifying_key(),
            publisher_signature,
            operator_signature,
            member,
            scope,
            permissions: BTreeSet::from([PERMISSION.into()]),
        }
    }

    fn trust(&self, members: &[CatalogMember]) -> VerifiedTrust {
        let root = SigningKey::from_bytes(&[43; 32]);
        let membership = fingerprint(&catalog_membership_bytes(EPOCH, members).unwrap());
        let policy = TrustPolicy {
            schema: "openvietgis.trust.policy.v1".into(),
            sequence: 1,
            catalog_epoch: EPOCH,
            catalog_membership_digest: membership.clone(),
            operator_key_id: fingerprint(self.operator.as_bytes()),
            issued_at: "2026-12-01T00:00:00Z".into(),
            expires_at: "2026-12-07T00:00:00Z".into(),
            revoked_release_digests: vec![],
            revoked_publisher_keys: vec![],
            revoked_operator_keys: vec![],
            commercial: None,
        };
        let signature = root.sign(&canonical(&policy).unwrap());
        verify_policy(
            policy,
            &signature,
            &root.verifying_key(),
            &self.operator,
            EPOCH,
            &membership,
            now(),
        )
        .unwrap()
    }

    fn admit(
        &self,
        members: &[CatalogMember],
        trust: &VerifiedTrust,
        scope: &TenantScope,
        human_confirmed: bool,
    ) -> Result<AdmittedGuest, AppError> {
        let release = ReleaseTrust {
            publisher_id: &self.envelope.publisher_id,
            extension_key: &self.envelope.extension_key,
            version: &self.envelope.version,
            key_id: &self.envelope.key_id,
            publisher_key: &self.publisher,
            operator_key: &self.operator,
            manifest_digest: &self.envelope.manifest_digest,
            allowed_permissions: &self.permissions,
            minimum_epoch: EPOCH,
            revoked: false,
        };
        let bundle = Bundle {
            envelope: &self.envelope,
            publisher_signature: &self.publisher_signature,
            operator_signature: &self.operator_signature,
            epoch: EPOCH,
            contribution: &self.wasm,
            assets: &BTreeMap::new(),
        };
        let grant = ActiveGrant {
            organization_id: self.scope.organization_id,
            project_id: self.scope.project_id.unwrap(),
            actor_id: self.scope.actor.actor_id,
            release_digest: &self.member.envelope_digest,
            active: true,
            permissions: &self.permissions,
            release_permissions: &self.permissions,
        };
        let policies = BTreeMap::from([(
            COMMAND.into(),
            CommandPolicy {
                permission: PERMISSION.into(),
                consent: Consent::Read,
            },
        )]);
        admit(&GuestAdmission {
            bundle: &bundle,
            release: &release,
            trust,
            catalog_members: members,
            platform: std::env::consts::OS,
            api: &Version::new(1, 0, 0),
            scope,
            grant: &grant,
            policies: &policies,
            command: COMMAND,
            human_confirmed,
            now: now(),
        })
    }
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

#[test]
fn signed_guest_requires_catalog_membership_scope_and_consent() {
    let fixture = Fixture::new(ECHO);
    let members = std::slice::from_ref(&fixture.member);
    let trust = fixture.trust(members);
    let empty_catalog = fixture.trust(&[]);
    let mut other_project = fixture.scope.clone();
    other_project.project_id = Some(Uuid::new_v4());
    assert!(fixture
        .admit(&[], &empty_catalog, &fixture.scope, true)
        .is_err());
    assert!(fixture
        .admit(members, &empty_catalog, &fixture.scope, true)
        .is_err());
    assert!(fixture
        .admit(members, &trust, &other_project, true)
        .is_err());
    assert!(fixture
        .admit(members, &trust, &fixture.scope, false)
        .is_err());
    assert!(fixture.admit(members, &trust, &fixture.scope, true).is_ok());
}

#[test]
fn signed_module_runs_in_the_supervised_worker() {
    let worker = Path::new(env!("CARGO_BIN_EXE_ovg-wasm-worker"));
    let execute = |source: &str, input: &[u8]| {
        let fixture = Fixture::new(source);
        let members = std::slice::from_ref(&fixture.member);
        let trust = fixture.trust(members);
        let guest = fixture
            .admit(members, &trust, &fixture.scope, true)
            .unwrap();
        run_signed_guest(worker, guest, input)
    };
    assert_eq!(execute(ECHO, b"schema"), Ok(b"schema".to_vec()));
    let imported = r#"(module (import "host" "operation" (func)))"#;
    assert_eq!(execute(imported, b""), Err("SANDBOX_IMPORT_DENIED"));
    let oversized = r#"(module (memory (export "input") 1)
        (func (export "run") (param i32) (result i32) i32.const 65537))"#;
    assert_eq!(execute(oversized, b""), Err("SANDBOX_OUTPUT"));
    let memory = r#"(module (memory (export "input") 257)
        (func (export "run") (param i32) (result i32) local.get 0))"#;
    assert_eq!(execute(memory, b""), Err("SANDBOX_INSTANTIATION"));
}

#[test]
fn worker_deadline_also_covers_a_stalled_request_without_a_supervisor() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ovg-wasm-worker"));
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().unwrap();
    let _unfinished_request = child.stdin.take().unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(!status.success());
            assert!(started.elapsed() >= Duration::from_millis(850));
            return;
        }
        if started.elapsed() >= Duration::from_secs(4) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the worker remained live with a stalled request");
        }
        thread::sleep(Duration::from_millis(10));
    }
}
