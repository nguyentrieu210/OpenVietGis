//! Windows-only acceptance of DPAPI + OS authority + actual SQLCipher restart.
//! Every identity, token, signing key and feature in this module is synthetic.
use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use ovg_managed_mobile::sync::Commit;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::process::{Command as ProcessCommand, Output, Stdio};

const ORIGIN: &str = "https://windows-vault.example.invalid";
const KEY_ID: &str = "windows-vault-test-v1";
const SERVER_MS: i64 = 1_700_000_000_000;
const CHALLENGE: &str = "0123456789abcdef0123456789abcdef";
const FEATURE_NAME: &str = "Mốc khảo sát chỉ nằm trong kho mã hóa";
const DRAFT_NAME: &str = "Bản nháp nguyên vẹn sau khi tiến trình tắt";
const CHILD_NAME: &str = "Bản nháp ghi trong tiến trình con";
const CHILD_TEST: &str = "session::vault::tests::windows_vault_restart_child";

fn signer() -> SigningKey {
    SigningKey::from_bytes(&[73; 32])
}
fn trust() -> ServerTrust {
    ServerTrust::new(ORIGIN, KEY_ID, signer().verifying_key().to_bytes()).unwrap()
}
fn access() -> String {
    format!("ovg_ma_{}", URL_SAFE_NO_PAD.encode([81; 32]))
}
fn refresh() -> String {
    format!("ovg_mr_{}", URL_SAFE_NO_PAD.encode([82; 32]))
}
fn native_id() -> Uuid {
    Uuid::from_u128(1)
}
fn layer() -> Uuid {
    Uuid::from_u128(6)
}
fn source() -> Uuid {
    Uuid::from_u128(7)
}
fn operation() -> Uuid {
    Uuid::from_u128(11)
}
fn child_operation() -> Uuid {
    Uuid::from_u128(12)
}
fn full_operation(scope: &Scope, operation: Uuid) -> String {
    format!("desktop-{}-{operation}", scope.session)
}
fn synthetic_session() -> NativeSession {
    synthetic_session_as(Uuid::from_u128(3), Uuid::from_u128(2), native_id())
}
fn synthetic_session_as(subject: Uuid, device: Uuid, native: Uuid) -> NativeSession {
    NativeSession::from_reply(
        Zeroizing::new(
            serde_json::to_vec(&json!({
                "access_token":access(), "refresh_token":refresh(), "token_type":"Bearer",
                "expires_in":600, "iss":ORIGIN, "aud":CLIENT_ID,
                "sub":subject, "device_id":device, "session_id":native
            }))
            .unwrap(),
        ),
        ORIGIN,
        device,
        None,
        agent(),
        Instant::now(),
        crate::clock::wall().unwrap(),
    )
    .unwrap()
}
struct Fixture {
    root: PathBuf,
    slot: Uuid,
    scope: Scope,
    registered: bool,
}
impl Fixture {
    fn new(root: PathBuf) -> Self {
        let session = synthetic_session();
        Self {
            root,
            slot: Uuid::new_v4(),
            scope: session.scope(Uuid::from_u128(4), Uuid::new_v4()).unwrap(),
            registered: false,
        }
    }
    fn registered() -> Self {
        let mut fixture = Self::new(PathBuf::new());
        fixture.registered = true;
        fixture.root = platform::managed_root()
            .unwrap()
            .join(fixture.slot.to_string());
        assert!(!fixture.root.exists());
        fixture
    }
    fn vault(&self) -> Vault {
        if self.registered {
            Vault::registered(self.slot, self.scope.clone(), &[layer()], trust()).unwrap()
        } else {
            Vault::new(
                self.root.clone(),
                self.slot,
                self.scope.clone(),
                &[layer()],
                trust(),
            )
            .unwrap()
        }
    }
    fn authority(&self) -> (NativeSession, VerifiedPackage) {
        self.authority_for(synthetic_session())
    }
    fn authority_for(&self, session: NativeSession) -> (NativeSession, VerifiedPackage) {
        assert_eq!(
            session
                .scope(self.scope.organization, self.scope.project)
                .unwrap(),
            self.scope
        );
        let snapshot = serde_json::to_vec(&json!([{
            "layer_id":layer(), "source_id":source(), "content_revision":"a".repeat(64),
            "schema_revision":"b".repeat(64), "cursor":7, "permission_epoch":2,
            "cacheable":true, "has_more":false, "next_offset":null,
            "features":[{
                "feature_id":"f1", "geometry":{"type":"Point","coordinates":[106.65,10.75]},
                "properties":{"name":FEATURE_NAME,"rank":14}, "content_revision":"a".repeat(64)
            }]
        }]))
        .unwrap();
        let claims = Claims {
            version: 1,
            scope: self.scope.clone(),
            key_id: KEY_ID.into(),
            package_digest: format!("{:x}", Sha256::digest(&snapshot)),
            permission_epoch: 2,
            issued_ms: SERVER_MS,
            expires_ms: SERVER_MS + 240_000,
            can_edit: true,
            can_create: false,
            can_delete: false,
            can_export: false,
        };
        let payload = serde_json::to_vec(&claims).unwrap();
        let proof = format!(
            "ovg-desktop-offline-v1:{CHALLENGE}:{:x}",
            Sha256::digest(&payload)
        );
        let envelope = json!({
            "profile":"desktop_managed_v1", "scope":self.scope,
            "session":{
                "id":self.scope.session, "organization_id":self.scope.organization,
                "project_id":self.scope.project, "actor_id":self.scope.subject,
                "actor_type":"human", "mode":"managed", "state":"active", "revoked_at":null,
                "permission_epoch":2, "capabilities":{"can_read":true,"can_edit":true,"can_delete":false}
            },
            "lease":STANDARD.encode(&payload),
            "signature":STANDARD.encode(signer().sign(&payload).to_bytes()),
            "challenge_signature":STANDARD.encode(signer().sign(proof.as_bytes()).to_bytes()),
            "package":STANDARD.encode(snapshot), "server_ms":SERVER_MS
        });
        let mut package = VerifiedPackage::verify(
            Zeroizing::new(serde_json::to_vec(&envelope).unwrap()),
            self.scope.clone(),
            &BTreeSet::from([layer()]),
            true,
            CHALLENGE,
            &trust(),
            OsClock::new().unwrap().now().unwrap(),
        )
        .unwrap();
        package.authority = session.authority.clone();
        (session, package)
    }
    fn install(&self) -> Workspace {
        let (session, package) = self.authority();
        self.vault().install(session, package).unwrap()
    }
    fn commit(&self, operation: Uuid, name: &str) -> Commit {
        Commit {
            session_id: self.scope.session,
            source_id: source(),
            base_content_revision: "a".repeat(64),
            base_schema_revision: Some("b".repeat(64)),
            operation_id: full_operation(&self.scope, operation),
            allow_deletes: false,
            operations: vec![json!({
                "op_type":"update","feature_id":"f1",
                "geometry":{"type":"Point","coordinates":[106.7,10.8]},
                "properties":{"name":name,"raw":"-","rank":15}
            })],
        }
    }
    fn assert_data(&self, workspace: &mut Workspace, child: bool) {
        let feature = workspace
            .coordinator()
            .feature(layer(), "f1")
            .unwrap()
            .unwrap();
        assert_eq!(
            feature.geometry,
            json!({"type":"Point","coordinates":[106.65,10.75]})
        );
        assert_eq!(feature.properties, json!({"name":FEATURE_NAME,"rank":14}));
        let expected = self.commit(operation(), DRAFT_NAME);
        let actual = workspace
            .coordinator()
            .inspect_intent(&expected.operation_id)
            .unwrap();
        assert_eq!(actual["state"], "queued");
        assert_eq!(actual["intent"], serde_json::to_value(expected).unwrap());
        if child {
            let expected = self.commit(child_operation(), CHILD_NAME);
            let actual = workspace
                .coordinator()
                .inspect_intent(&expected.operation_id)
                .unwrap();
            assert_eq!(actual["state"], "queued");
            assert_eq!(actual["intent"], serde_json::to_value(expected).unwrap());
        }
    }
    fn assert_ciphertext(&self) {
        for entry in fs::read_dir(&self.root).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            let bytes = fs::read(&path).unwrap();
            assert!(
                !bytes.starts_with(b"SQLite format 3"),
                "managed data must use SQLCipher"
            );
            for needle in [FEATURE_NAME, DRAFT_NAME, CHILD_NAME, &access(), &refresh()] {
                assert!(
                    !bytes
                        .windows(needle.len())
                        .any(|part| part == needle.as_bytes()),
                    "protected plaintext found in managed artifact"
                );
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChildConfig {
    root: PathBuf,
    slot: Uuid,
    scope: Scope,
    anchor_tick: u64,
    mode: String,
}
fn run_child(config_path: &Path, config: &ChildConfig) -> Output {
    fs::write(config_path, serde_json::to_vec(config).unwrap()).unwrap();
    ProcessCommand::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD_TEST, "--ignored", "--nocapture"])
        .env("OVG_VAULT_RESTART_TEST", config_path)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}
fn assert_child(output: &Output, marker: &str) {
    assert!(
        output.status.success(),
        "native child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(marker),
        "native child did not reach expected checkpoint"
    );
}

#[test]
fn windows_vault_real_process_exit_restores_encrypted_intent_and_revocation() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(directory.path().join("managed"));
    let mut workspace = fixture.install();
    workspace
        .coordinator()
        .enqueue(&fixture.commit(operation(), DRAFT_NAME))
        .unwrap();
    let original = read_file(&fixture.root.join(STATE)).unwrap();
    let (_, original_record) = decode(fixture.slot, &original).unwrap();
    let anchor_tick = original_record.package.anchor.tick;
    let original_budget = original_record.credentials.remaining_ms;
    drop(original_record);
    let config_path = directory.path().join("child-public-config.json");
    let mut config = ChildConfig {
        root: fixture.root.clone(),
        slot: fixture.slot,
        scope: fixture.scope.clone(),
        anchor_tick,
        mode: "must_be_locked".into(),
    };
    // A second process cannot open while the first native owner holds the slot.
    assert_child(&run_child(&config_path, &config), "VAULT_CHILD_LOCKED");
    drop(workspace);
    fixture.assert_ciphertext();
    config.mode = "write_then_exit_without_drop".into();
    assert_child(
        &run_child(&config_path, &config),
        "VAULT_CHILD_DURABLE_EXIT",
    );
    // The child deliberately used process::exit. SQLCipher WAL and the OS mutex
    // are recovered by a different process, not by reopening the same Store.
    config.mode = "verify_then_close".into();
    assert_child(&run_child(&config_path, &config), "VAULT_CHILD_RESTORED");
    let mut reopened = fixture.vault().resume().unwrap();
    fixture.assert_data(&mut reopened, true);
    assert!(reopened.session.lifetime.as_millis() <= u128::from(original_budget));
    let current = read_file(&fixture.root.join(STATE)).unwrap();
    assert_eq!(
        &*current, &*original,
        "resume must never re-anchor or rewrite old authority"
    );
    drop(reopened);
    fixture.assert_ciphertext();
    config.mode = "verify_then_lock".into();
    assert_child(&run_child(&config_path, &config), "VAULT_CHILD_REVOKED");
    fs::write(fixture.root.join(STATE), &*original).unwrap();
    config.mode = "must_be_locked".into();
    assert_child(&run_child(&config_path, &config), "VAULT_CHILD_LOCKED");
    assert!(fixture.vault().resume().is_err());
}

#[test]
#[ignore = "launched in a separate Windows process by the parent vault test"]
fn windows_vault_restart_child() {
    let config_path = std::env::var_os("OVG_VAULT_RESTART_TEST").expect("private test path");
    let config: ChildConfig = serde_json::from_slice(&fs::read(config_path).unwrap()).unwrap();
    let fixture = Fixture {
        root: config.root,
        slot: config.slot,
        scope: config.scope,
        registered: false,
    };
    if config.mode == "must_be_locked" {
        assert!(fixture.vault().resume().is_err());
        println!("VAULT_CHILD_LOCKED");
        return;
    }
    let mut workspace = fixture.vault().resume().unwrap();
    let (_, record) = decode(fixture.slot, &read_file(&fixture.root.join(STATE)).unwrap()).unwrap();
    assert_eq!(record.package.anchor.tick, config.anchor_tick);
    drop(record);
    match config.mode.as_str() {
        "write_then_exit_without_drop" => {
            fixture.assert_data(&mut workspace, false);
            workspace
                .coordinator()
                .enqueue(&fixture.commit(child_operation(), CHILD_NAME))
                .unwrap();
            println!("VAULT_CHILD_DURABLE_EXIT");
            std::io::stdout().flush().unwrap();
            std::process::exit(0);
        }
        "verify_then_close" => {
            fixture.assert_data(&mut workspace, true);
            drop(workspace);
            println!("VAULT_CHILD_RESTORED");
        }
        "verify_then_lock" => {
            fixture.assert_data(&mut workspace, true);
            workspace.lock().unwrap();
            println!("VAULT_CHILD_REVOKED");
        }
        _ => panic!("unknown private test mode"),
    }
}

fn rewrite_authenticated(fixture: &Fixture, mutate: impl FnOnce(&mut Record)) {
    let bytes = read_file(&fixture.root.join(STATE)).unwrap();
    let (token, mut record) = decode(fixture.slot, &bytes).unwrap();
    let generation = OsGeneration::open(fixture.slot, token).unwrap();
    let expected: [u8; 32] = Sha256::digest(&*bytes).into();
    assert_eq!(generation.checkpoint().unwrap(), Some(expected));
    mutate(&mut record);
    let next = encode(&record).unwrap();
    fs::write(fixture.root.join(STATE), &*next).unwrap();
    generation
        .replace_checkpoint(Some(expected), Sha256::digest(&*next).into())
        .unwrap();
}

#[test]
fn windows_vault_restore_rechecks_original_time_signature_identity_and_trust() {
    for case in 0..7 {
        let directory = tempfile::tempdir().unwrap();
        let fixture = Fixture::new(directory.path().join("managed"));
        drop(fixture.install());
        rewrite_authenticated(&fixture, |record| match case {
            0 => record.credentials.anchor.boot = "other-logon".into(),
            1 => record.credentials.remaining_ms = 0,
            2 => record.package.anchor.boot = "other-boot".into(),
            3 => {
                let payload = STANDARD.decode(&record.package.payload).unwrap();
                let mut claims: Claims = serde_json::from_slice(&payload).unwrap();
                claims.expires_ms = claims.issued_ms + 1;
                let payload = serde_json::to_vec(&claims).unwrap();
                record.package.payload = STANDARD.encode(&payload);
                record.package.signature = STANDARD.encode(signer().sign(&payload).to_bytes());
                let now = OsClock::new().unwrap().now().unwrap();
                record.package.anchor.tick = now.monotonic_ms.checked_sub(2).unwrap();
            }
            4 => record.package.snapshot = STANDARD.encode(b"tampered signed snapshot"),
            5 => record.credentials.subject = Uuid::new_v4(),
            6 => {
                record.public_key =
                    STANDARD.encode(SigningKey::from_bytes(&[74; 32]).verifying_key().to_bytes())
            }
            _ => unreachable!(),
        });
        assert!(
            fixture.vault().resume().is_err(),
            "invalid recovered authority case {case}"
        );
        // Failed restore invalidates the OS authority; it is not repaired from disk.
        assert!(fixture.vault().resume().is_err());
    }
}

#[test]
fn windows_vault_rejects_old_generation_backup_and_tampered_current_file() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(directory.path().join("managed"));
    let mut workspace = fixture.install();
    workspace
        .coordinator()
        .enqueue(&fixture.commit(operation(), DRAFT_NAME))
        .unwrap();
    let old = read_file(&fixture.root.join(STATE)).unwrap();
    drop(workspace);
    // Synthetic fresh verified native authority deliberately has the same scope;
    // this exercises key escrow + generation rotation without a network shortcut
    // in production code.
    let mut renewed = fixture.install();
    fixture.assert_data(&mut renewed, false);
    let current = read_file(&fixture.root.join(STATE)).unwrap();
    assert_ne!(header(&old).unwrap(), header(&current).unwrap());
    drop(renewed);
    fs::write(fixture.root.join(STATE), &*old).unwrap();
    assert!(fixture.vault().resume().is_err());
    // Rejecting an old token does not authorize it to revoke the newer token.
    fs::write(fixture.root.join(STATE), &*current).unwrap();
    let mut resumed = fixture.vault().resume().unwrap();
    fixture.assert_data(&mut resumed, false);
    drop(resumed);
    let mut damaged = current.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0x40;
    fs::write(fixture.root.join(STATE), &*damaged).unwrap();
    assert!(fixture.vault().resume().is_err());
    fs::write(fixture.root.join(STATE), &*current).unwrap();
    assert!(
        fixture.vault().resume().is_err(),
        "known corruption must remain revoked"
    );
}

#[test]
fn windows_observed_native_denial_persists_across_siblings_and_restart() {
    for via_transport in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let fixture = Fixture::new(directory.path().join("managed"));
        let mut workspace = fixture.install();
        let original = read_file(&fixture.root.join(STATE)).unwrap();
        if via_transport {
            // This is the same invalidation hook reached by a real transport
            // 401/403 or reset; the real HTTP status path has separate API tests.
            workspace.coordinator().lock();
        } else {
            workspace.session.close();
        }
        assert!(!workspace.generation.active());
        assert!(workspace.session.remaining().is_err());
        assert!(workspace.coordinator().feature(layer(), "f1").is_err());
        drop(workspace);
        fs::write(fixture.root.join(STATE), &*original).unwrap();
        assert!(fixture.vault().resume().is_err());
    }
}

fn ipc_frame(id: u64, command: Value) -> Vec<u8> {
    let bytes = serde_json::to_vec(&json!({"version":1,"id":id,"command":command})).unwrap();
    assert!(bytes.len() <= ipc::MAX_REQUEST);
    let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
    frame.extend(bytes);
    frame
}
fn sidecar(executable: &Path, slot: Uuid, commands: Vec<Value>) -> Output {
    let mut child = ProcessCommand::new(executable)
        .args(["--resume", &slot.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut input = child.stdin.take().unwrap();
        for (index, command) in commands.into_iter().enumerate() {
            input
                .write_all(&ipc_frame(index as u64 + 1, command))
                .unwrap();
        }
    }
    child.wait_with_output().unwrap()
}
fn replies(output: &Output, count: usize) -> Vec<Value> {
    assert!(
        output.status.success(),
        "native sidecar failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut remaining = output.stdout.as_slice();
    let mut values = Vec::new();
    while !remaining.is_empty() {
        assert!(remaining.len() >= 4);
        let size = u32::from_be_bytes(remaining[..4].try_into().unwrap()) as usize;
        assert!(size > 0 && size <= ipc::MAX_RESPONSE && remaining.len() >= 4 + size);
        let value: Value = serde_json::from_slice(&remaining[4..4 + size]).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["id"], (values.len() + 1) as u64);
        assert_eq!(value["outcome"]["status"], "ok");
        values.push(value["outcome"]["data"].clone());
        remaining = &remaining[4 + size..];
    }
    assert_eq!(values.len(), count);
    let text = String::from_utf8_lossy(&output.stdout);
    for needle in [
        access(),
        refresh(),
        "database_key".into(),
        "access_token".into(),
        "refresh_token".into(),
    ] {
        assert!(!text.contains(&needle), "authority leaked to data pipe");
    }
    values
}
struct RegisteredCleanup(PathBuf);
impl Drop for RegisteredCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "requires the actual Windows managed-host EXE in OVG_DESKTOP_SIDECAR_TEST_EXE"]
fn windows_registered_sidecar_reopens_offline_over_real_inherited_pipes() {
    let executable = PathBuf::from(
        std::env::var_os("OVG_DESKTOP_SIDECAR_TEST_EXE")
            .expect("exact candidate native sidecar path"),
    );
    assert!(executable.is_absolute() && executable.is_file());
    let fixture = Fixture::registered();
    let _cleanup = RegisteredCleanup(fixture.root.clone());
    drop(fixture.install());
    let original = read_file(&fixture.root.join(STATE)).unwrap();
    let queued = json!({
        "kind":"queue","intent":{
            "operation":operation(),"layer":layer(),
            "base_content_revision":"a".repeat(64),"base_schema_revision":"b".repeat(64),
            "edits":[{"op_type":"update","feature_id":"f1",
                "geometry":{"type":"Point","coordinates":[106.7,10.8]},
                "properties":{"name":DRAFT_NAME,"raw":"-","rank":15}}]
        }
    });
    let first = replies(
        &sidecar(
            &executable,
            fixture.slot,
            vec![
                json!({"kind":"status"}),
                json!({"kind":"feature","layer":layer(),"feature":"f1"}),
                queued,
                json!({"kind":"close"}),
            ],
        ),
        4,
    );
    assert_eq!(first[0]["layers"], json!([layer()]));
    assert_eq!(
        first[1]["feature"]["geometry"]["coordinates"],
        json!([106.65, 10.75])
    );
    assert_eq!(first[2]["operation"], operation().to_string());
    fixture.assert_ciphertext();
    let second = replies(
        &sidecar(
            &executable,
            fixture.slot,
            vec![
                json!({"kind":"inspect","operation":operation()}),
                json!({"kind":"feature","layer":layer(),"feature":"f1"}),
                json!({"kind":"close"}),
            ],
        ),
        3,
    );
    assert_eq!(second[0]["intent"]["state"], "queued");
    assert_eq!(second[0]["intent"]["edits"][0]["properties"]["raw"], "-");
    assert_eq!(
        second[0]["intent"]["edits"][0]["properties"]["name"],
        DRAFT_NAME
    );
    assert_eq!(
        second[0]["intent"]["edits"][0]["geometry"]["coordinates"],
        json!([106.7, 10.8])
    );
    assert_eq!(
        second[1]["feature"]["geometry"]["coordinates"],
        json!([106.65, 10.75])
    );
    replies(
        &sidecar(&executable, fixture.slot, vec![json!({"kind":"lock"})]),
        1,
    );
    fs::write(fixture.root.join(STATE), &*original).unwrap();
    let denied = sidecar(&executable, fixture.slot, vec![]);
    assert!(!denied.status.success());
    assert!(denied.stdout.is_empty());
    println!("WINDOWS_MANAGED_SIDECAR_RESTART_OK");
}

// Full Tauri-side byte protocol against the actual Windows native EXE. Tests
// run only with a reviewed build path; signer/credentials remain synthetic.
#[test]
#[ignore = "requires actual Windows native EXE in OVG_DESKTOP_SIDECAR_TEST_EXE"]
fn windows_actual_parent_bridge_reopens_real_native_exe() {
    use ovg_desktop_managed_bridge::{enrolled_slot, Bridge, Command as BridgeCommand};
    let exe = PathBuf::from(
        std::env::var_os("OVG_DESKTOP_SIDECAR_TEST_EXE").expect("reviewed binary path"),
    );
    assert!(exe.is_absolute() && exe.is_file());
    let sha = format!("{:x}", Sha256::digest(&fs::read(&exe).unwrap()));
    let fixture = Fixture::registered();
    let _cleanup = RegisteredCleanup(fixture.root.clone());
    let original = read_file(&fixture.root.join(STATE)).err();
    assert!(original.is_some());
    drop(fixture.install());
    let registry_root = platform::managed_root().unwrap();
    assert_eq!(enrolled_slot(&registry_root).unwrap(), fixture.slot);
    let checkpoint = read_file(&fixture.root.join(STATE)).unwrap();

    let bridge = Bridge::default();
    let first = bridge.resume(&exe, &sha, fixture.slot).unwrap();
    assert_eq!(first["kind"], "status");
    let intent: BridgeCommand = serde_json::from_value(json!({
      "kind":"queue",
      "intent":{
        "operation":operation(),"layer":layer(),
        "base_content_revision":"a".repeat(64),"base_schema_revision":"b".repeat(64),
        "edits":[{
          "op_type":"update","feature_id":"f1",
          "geometry":{"type":"Point","coordinates":[106.7,10.8]},
          "properties":{"name":DRAFT_NAME,"raw":"-","rank":15}
        }]
      }
    }))
    .unwrap();
    assert_eq!(bridge.request(intent).unwrap()["kind"], "queued");
    bridge.close(); // Forced native process termination; no credential replay.

    let reopened = Bridge::default();
    assert_eq!(
        reopened.resume(&exe, &sha, fixture.slot).unwrap()["kind"],
        "status"
    );
    let inspected = reopened
        .request(BridgeCommand::Inspect {
            operation: operation(),
        })
        .unwrap();
    assert_eq!(inspected["intent"]["state"], "queued");
    assert_eq!(inspected["intent"]["edits"][0]["properties"]["raw"], "-");
    assert_eq!(
        inspected["intent"]["edits"][0]["geometry"]["coordinates"],
        json!([106.7, 10.8])
    );
    assert_eq!(
        reopened.request(BridgeCommand::Lock {}).unwrap()["kind"],
        "closed"
    );
    fs::write(fixture.root.join(STATE), &*checkpoint).unwrap();
    let denied = Bridge::default().resume(&exe, &sha, fixture.slot);
    assert!(
        denied.is_err(),
        "old encrypted authority may not reopen through parent"
    );
}

#[test]
fn windows_first_enrollment_never_overwrites_existing_or_incomplete_vault() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("managed");
    drop(check_first_root(&root).unwrap());
    let existing = root.join(Uuid::new_v4().to_string());
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("workspace.db"), b"existing-encrypted-fixture").unwrap();
    assert_eq!(reserve_first_slot(&root).err(), Some(Error::Conflict));
    assert_eq!(
        fs::read(existing.join("workspace.db")).unwrap(),
        b"existing-encrypted-fixture"
    );
    // A separate empty test root can be reserved once; a second enrollment
    // never overwrites even an incomplete reservation.
    let fresh = dir.path().join("new-managed");
    drop(reserve_first_slot(&fresh).unwrap());
    let slot = fresh.join(ovg_desktop_managed_bridge::enrollment::FIRST_SLOT.to_string());
    assert!(slot.is_dir());
    assert_eq!(reserve_first_slot(&fresh).err(), Some(Error::Conflict));
}

// Actual packaged Tauri/WebView2 acceptance. The binary is built with an
// isolated QA namespace and the test-only .invalid signer. Never use a normal
// profile, real account, or pre-existing store for this ignored test.
#[test]
#[ignore = "requires an isolated packaged Windows Studio QA EXE and WebView2 runner"]
fn windows_packaged_qa_workbench_uses_pinned_native_child() {
    use ovg_desktop_managed_bridge::enrollment::EnrollmentProfile;
    let profile = EnrollmentProfile::configured().expect("compile-time QA profile");
    let namespace = profile
        .qa_namespace()
        .expect("never seed the normal managed root");
    assert_eq!(profile.origin, ORIGIN);
    assert_eq!(profile.key_id, KEY_ID);
    assert_eq!(profile.public_key, signer().verifying_key().to_bytes());
    assert_eq!(profile.organization, Uuid::from_u128(4));
    assert_eq!(profile.project, Uuid::from_u128(5));
    assert_eq!(profile.layers, vec![layer()]);
    assert!(profile.request_edit);
    let root = platform::managed_root().unwrap();
    assert!(root.ends_with(profile.relative_root()));
    let _root_guard = reserve_first_slot_at(&root, profile.slot()).unwrap();
    let fixture = Fixture {
        root: root.join(profile.slot().to_string()),
        slot: profile.slot(),
        scope: synthetic_session()
            .scope(profile.organization, profile.project)
            .unwrap(),
        registered: true,
    };
    let _cleanup = RegisteredCleanup(fixture.root.clone());
    let (session, package) = fixture.authority();
    drop(fixture.vault().install(session, package).unwrap());
    fixture.assert_ciphertext();
    let runner = std::env::var_os("OVG_MANAGED_QA_RUNNER").expect("absolute runner script path");
    let runner = PathBuf::from(runner);
    assert!(runner.is_absolute() && runner.is_file());
    let studio =
        PathBuf::from(std::env::var_os("OVG_MANAGED_QA_EXE").expect("packaged Studio executable"));
    assert!(studio.is_absolute() && studio.is_file());
    let native = studio
        .parent()
        .unwrap()
        .join("managed")
        .join("OpenVietGIS-ManagedHost.exe");
    let sha = format!("{:x}", Sha256::digest(fs::read(&native).unwrap()));
    use ovg_desktop_managed_bridge::Bridge;
    assert_eq!(
        Bridge::verify_profile(&native, &sha, &profile).unwrap(),
        profile.identity()
    );
    let mut wrong = profile.clone();
    wrong.public_key[0] ^= 1;
    assert!(
        Bridge::verify_profile(&native, &sha, &wrong).is_err(),
        "correct binary hash alone is not sufficient"
    );
    assert!(Bridge::verify_profile(&native, &"0".repeat(64), &profile).is_err());
    let node = std::env::var_os("OVG_MANAGED_QA_NODE").unwrap_or_else(|| "node".into());
    let result = ProcessCommand::new(node)
        .arg(runner)
        .env("OVG_MANAGED_QA_NAMESPACE", namespace)
        .env("OVG_MANAGED_QA_EXE", &studio)
        .status()
        .expect("WebView2 acceptance runner");
    assert!(result.success(), "packaged Studio UI acceptance failed");
    let mut reopened = resume_registered_profile(&profile).unwrap();
    let queued = reopened.coordinator().outbox_status(None, 50).unwrap();
    assert_eq!(queued.len(), 1, "one UI action queued exactly one edit");
    let id = queued[0]["operation_id"]
        .as_str()
        .or_else(|| queued[0]["operation"].as_str())
        .expect("outbox operation identifier");
    let draft = reopened.coordinator().inspect_intent(id).unwrap();
    assert_eq!(draft["state"], "queued");
    assert_eq!(
        draft["intent"]["operations"][0]["properties"]["name"],
        "Packaged Studio QA edit"
    );
    assert_eq!(draft["intent"]["operations"][0]["properties"]["raw"], "-");
    let saved = reopened.coordinator().workbench_state().unwrap().unwrap();
    let view: ovg_desktop_managed_bridge::workbench::WorkspaceState =
        serde_json::from_slice(&saved.body).unwrap();
    assert!(!saved.has_form && view.form.is_none());
    assert_eq!(view.selected_feature.as_deref(), Some("f1"));
    assert_ne!(view.viewport.zoom, 5.0, "actual camera movement was saved");
    fixture.assert_ciphertext();
    reopened.lock().unwrap();
    println!("WINDOWS_MANAGED_PACKAGED_WORKBENCH_OK");
}

// Real loopback HTTPS and signed responses, not a bypass of the Windows native
// handler. Certificate roots exist only in this test Agent; installed builds
// cannot configure a resolver or replace the trust store.
#[test]
#[ignore = "requires an explicit disposable loopback TLS certificate fixture and Node"]
fn windows_native_renewal_rotates_once_and_preserves_scoped_workbench() {
    use ovg_desktop_managed_bridge::workbench::{RawForm, Viewport, WorkspaceState};
    use std::{
        io::{BufRead, BufReader},
        net::SocketAddr,
        process::{Child, ChildStdin, ChildStdout},
    };
    use ureq::{
        config::Config,
        http::Uri,
        tls::{Certificate, RootCerts, TlsConfig},
        unversioned::{
            resolver::{ResolvedSocketAddrs, Resolver},
            transport::{DefaultConnector, NextTimeout},
        },
    };
    #[derive(Debug)]
    struct Loopback(u16);
    impl Resolver for Loopback {
        fn resolve(
            &self,
            uri: &Uri,
            _: &Config,
            _: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, ureq::Error> {
            if uri.scheme_str() != Some("https")
                || uri.host() != Some("windows-vault.example.invalid")
                || uri.port_u16().is_some_and(|p| p != 443)
            {
                return Err(ureq::Error::HostNotFound);
            }
            let mut values = self.empty();
            values.push(SocketAddr::from(([127, 0, 0, 1], self.0)));
            Ok(values)
        }
    }
    struct Server {
        process: Child,
        input: ChildStdin,
        output: BufReader<ChildStdout>,
        port: u16,
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
    impl Server {
        fn start(f: &Fixture, mode: &str, root: &Path) -> Self {
            let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../tests/desktop-server/renewal-fixture.mjs");
            let node = std::env::var_os("OVG_MANAGED_QA_NODE").unwrap_or_else(|| "node".into());
            let mut process = ProcessCommand::new(node)
                .arg(script)
                .env("OVG_RENEWAL_TLS_FIXTURE", root)
                .env_remove("NODE_DEBUG")
                .env_remove("NODE_OPTIONS")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut input = process.stdin.take().unwrap();
            serde_json::to_writer(
                &mut input,
                &json!({"scope":f.scope,"layer":layer(),"source":source(),"mode":mode}),
            )
            .unwrap();
            input.write_all(b"\n").unwrap();
            input.flush().unwrap();
            let mut output = BufReader::new(process.stdout.take().unwrap());
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let ready: Value = serde_json::from_str(&line).expect("isolated TLS fixture starts");
            let port = u16::try_from(ready["port"].as_u64().unwrap()).unwrap();
            Self {
                process,
                input,
                output,
                port,
            }
        }
        fn agent(&self, root: &Path) -> Agent {
            let ca = Certificate::from_pem(&fs::read(root.join("ca.pem")).unwrap()).unwrap();
            let config = Agent::config_builder()
                .https_only(true)
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(5)))
                .timeout_connect(Some(Duration::from_secs(3)))
                .max_response_header_size(32 * 1024)
                .max_idle_connections(0)
                .max_idle_connections_per_host(0)
                .tls_config(
                    TlsConfig::builder()
                        .root_certs(RootCerts::new_with_certs(&[ca]))
                        .build(),
                )
                .build();
            Agent::with_parts(config, DefaultConnector::default(), Loopback(self.port))
        }
        fn finish(&mut self) -> Value {
            self.input.write_all(b"stop\n").unwrap();
            self.input.flush().unwrap();
            let mut line = String::new();
            self.output.read_line(&mut line).unwrap();
            assert!(self.process.wait().unwrap().success());
            serde_json::from_str(&line).unwrap()
        }
    }
    let tls = PathBuf::from(
        std::env::var_os("OVG_RENEWAL_TLS_FIXTURE").expect("private test TLS fixture"),
    );
    assert!(
        tls.is_absolute()
            && tls.join("ca.pem").is_file()
            && tls.join("leaf.pem").is_file()
            && tls.join("leaf.key").is_file()
    );
    for mode in [
        "success",
        "offline",
        "denied",
        "wrong_subject",
        "lost_response",
        "unchanged_token",
        "bad_signature",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let f = Fixture::new(dir.path().join("managed"));
        let mut server = Server::start(&f, mode, &tls);
        let (mut session, package) = f.authority();
        session.agent = server.agent(&tls);
        let mut workspace = f.vault().install(session, package).unwrap();
        workspace
            .coordinator()
            .enqueue(&f.commit(operation(), DRAFT_NAME))
            .unwrap();
        let raw = WorkspaceState {
            version: 1,
            layer: layer(),
            source: source(),
            selected_feature: Some("f1".into()),
            base_content_revision: "a".repeat(64),
            base_schema_revision: "b".repeat(64),
            viewport: Viewport {
                longitude: 106.7,
                latitude: 10.8,
                zoom: 12.5,
                bearing: 21.0,
                pitch: 15.0,
            },
            form: Some(RawForm {
                operation: Uuid::from_u128(19),
                attributes: "{\"name\":\"still-typing".into(),
                longitude: "-".into(),
                latitude: "10.".into(),
            }),
        };
        let bytes = serde_json::to_vec(&raw).unwrap();
        assert_eq!(
            workspace
                .coordinator()
                .save_workbench_state(0, &bytes, true)
                .unwrap(),
            1
        );
        let old = read_file(&f.root.join(STATE)).unwrap();
        let mut handler = workspace.into_handler().unwrap();
        assert!(matches!(
            handler.dispatch(ipc::Command::Renew { expected: 0 }),
            Err(Error::Conflict)
        ));
        let result = handler.dispatch(ipc::Command::Renew { expected: 1 });
        match mode {
            "success" => {
                assert!(
                    matches!(result,Ok(ipc::Data::Status{can_edit:true,lease_remaining_ms,..}) if lease_remaining_ms>250000)
                );
                assert!(
                    matches!(handler.dispatch(ipc::Command::WorkbenchGet{}),Ok(ipc::Data::Workbench{revision:1,state:Some(value),stale:true}) if value==raw)
                );
                assert!(matches!(
                    handler.dispatch(ipc::Command::State {
                        operation: operation()
                    }),
                    Ok(ipc::Data::State {
                        state: ipc::OperationState::Conflict,
                        ..
                    })
                ));
                assert_ne!(
                    header(&old).unwrap(),
                    header(&read_file(&f.root.join(STATE)).unwrap()).unwrap()
                );
                drop(handler);
                let mut resumed = f.vault().resume().unwrap();
                assert_eq!(
                    resumed
                        .coordinator()
                        .workbench_state()
                        .unwrap()
                        .unwrap()
                        .body,
                    bytes
                );
                assert_eq!(
                    resumed
                        .coordinator()
                        .operation_state(&full_operation(&f.scope, operation()))
                        .unwrap(),
                    "conflict"
                );
            }
            "offline" => {
                assert!(matches!(result, Err(Error::Offline)));
                assert!(
                    matches!(handler.dispatch(ipc::Command::WorkbenchGet{}),Ok(ipc::Data::Workbench{revision:1,state:Some(value),stale:false}) if value==raw)
                );
                drop(handler);
                assert!(f.vault().resume().is_ok());
                assert_eq!(&*read_file(&f.root.join(STATE)).unwrap(), &*old);
            }
            _ => {
                assert!(matches!(result, Err(Error::Locked)), "{mode}");
                assert!(handler.dispatch(ipc::Command::WorkbenchGet {}).is_err());
                assert!(handler
                    .dispatch(ipc::Command::Renew { expected: 1 })
                    .is_err());
                drop(handler);
                assert!(f.vault().resume().is_err());
                assert!(f.root.join(DATABASE).is_file());
                assert_eq!(&*read_file(&f.root.join(STATE)).unwrap(), &*old);
                // Recovery only with a separately verified synthetic authority
                // in this test, never via old refresh bytes or a renderer input.
                let mut recovered = f.install();
                assert_eq!(
                    recovered
                        .coordinator()
                        .workbench_state()
                        .unwrap()
                        .unwrap()
                        .body,
                    bytes
                );
                f.assert_data(&mut recovered, false);
            }
        }
        f.assert_ciphertext();
        let counts = server.finish();
        assert_eq!(counts["unexpected"], 0, "{mode}");
        assert_eq!(counts["preflight"], 1, "{mode}");
        assert_eq!(
            counts["refresh"],
            if matches!(mode, "offline" | "denied") {
                0
            } else {
                1
            },
            "{mode}"
        );
        assert_eq!(
            counts["bootstrap"],
            if matches!(mode, "success" | "bad_signature") {
                1
            } else {
                0
            },
            "{mode}"
        );
        println!("NATIVE_RENEWAL_CASE_PASS {mode}");
    }
}

#[test]
fn windows_fresh_account_login_recovers_only_same_owner_and_keeps_old_outbox_immutable() {
    use ovg_desktop_managed_bridge::workbench::{RawForm, Viewport, WorkspaceState};
    for interrupted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let old = Fixture::new(dir.path().join("managed"));
        let mut workspace = old.install();
        let queued = old.commit(operation(), DRAFT_NAME);
        let uncertain = old.commit(child_operation(), CHILD_NAME);
        workspace.coordinator().enqueue(&queued).unwrap();
        workspace.coordinator().enqueue(&uncertain).unwrap();
        {
            let owner = workspace.coordinator();
            let clock = owner.checked_clock().unwrap();
            owner
                .store
                .begin_send(&clock, &uncertain.operation_id)
                .unwrap();
        }
        let raw = WorkspaceState {
            version: 1,
            layer: layer(),
            source: source(),
            selected_feature: Some("f1".into()),
            base_content_revision: "a".repeat(64),
            base_schema_revision: "b".repeat(64),
            viewport: Viewport {
                longitude: 106.71,
                latitude: 10.81,
                zoom: 12.5,
                bearing: 19.0,
                pitch: 12.0,
            },
            form: Some(RawForm {
                operation: Uuid::new_v4(),
                attributes: "{\"name\":\"old-login-raw".into(),
                longitude: "-".into(),
                latitude: "10.".into(),
            }),
        };
        let raw_bytes = serde_json::to_vec(&raw).unwrap();
        assert_eq!(
            workspace
                .coordinator()
                .save_workbench_state(0, &raw_bytes, true)
                .unwrap(),
            1
        );
        // An explicit old-generation lock must not delete the encrypted
        // database. This also models a terminal expired/failed renewal.
        workspace.lock().unwrap();
        let old_record = read_file(&old.root.join(STATE)).unwrap();
        let old_db = fs::read(old.root.join(DATABASE)).unwrap();
        let wrong_session = synthetic_session_as(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let wrong = Fixture {
            root: old.root.clone(),
            slot: old.slot,
            scope: wrong_session
                .scope(old.scope.organization, old.scope.project)
                .unwrap(),
            registered: false,
        };
        let (wrong_session, wrong_package) = wrong.authority_for(wrong_session);
        assert!(wrong
            .vault()
            .recover_login(wrong_session, wrong_package)
            .is_err());
        assert_eq!(&*read_file(&old.root.join(STATE)).unwrap(), &*old_record);
        assert_eq!(fs::read(old.root.join(DATABASE)).unwrap(), old_db);
        let fresh_session = synthetic_session_as(old.scope.subject, Uuid::new_v4(), Uuid::new_v4());
        let next = Fixture {
            root: old.root.clone(),
            slot: old.slot,
            scope: fresh_session
                .scope(old.scope.organization, old.scope.project)
                .unwrap(),
            registered: false,
        };
        let vault = next.vault();
        let (mut session, mut package) = next.authority_for(fresh_session);
        let mut workspace = if interrupted {
            // Publish exactly the sealed record that a successful fresh
            // login would publish, then stop before the DB transaction.
            // Resume must finish only this signed migration, never reopen
            // the expired old scope or generate a second outbox entry.
            let (_, mut previous) = decode(old.slot, &old_record).unwrap();
            let key = decode_key(&mut previous.database_key).unwrap();
            let generation = OsGeneration::create(next.slot).unwrap();
            let guard = Authority::durable(Rc::new(GenerationGuard(generation.clone())));
            session.authority.invalidate_checked().unwrap();
            package.authority.invalidate_checked().unwrap();
            session.authority = guard.clone();
            package.authority = guard;
            let clock = OsClock::new().unwrap();
            let mut record =
                Record::capture(&vault, &mut session, &package, &key, &generation, &clock).unwrap();
            record.migration_from = Some(old.scope.clone());
            publish(&next.root, &encode(&record).unwrap(), &generation).unwrap();
            drop(record);
            drop(session);
            drop(package);
            drop(generation);
            vault.resume().unwrap()
        } else {
            vault.recover_login(session, package).unwrap()
        };
        assert_eq!(
            workspace
                .coordinator()
                .workbench_state()
                .unwrap()
                .unwrap()
                .body,
            raw_bytes
        );
        assert!(workspace
            .coordinator()
            .outbox_status(None, 100)
            .unwrap()
            .is_empty());
        let list = workspace.coordinator().recovery_page(None, 100).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["operation_id"], queued.operation_id);
        assert_eq!(list[1]["state"], "unknown");
        assert_eq!(
            workspace
                .coordinator()
                .recovery_inspect(&uncertain.operation_id)
                .unwrap()["intent"],
            serde_json::to_value(&uncertain).unwrap()
        );
        let new = next.commit(Uuid::new_v4(), "new active edit");
        workspace.coordinator().enqueue(&new).unwrap();
        {
            let owner = workspace.coordinator();
            let clock = owner.checked_clock().unwrap();
            assert!(matches!(
                owner.store.begin_send(&clock, &new.operation_id),
                Err(ovg_managed_mobile::Error::Unknown)
            ));
        }
        drop(workspace);
        let mut reopened = vault.resume().unwrap();
        assert_eq!(
            reopened
                .coordinator()
                .recovery_page(None, 100)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            reopened
                .coordinator()
                .outbox_status(None, 100)
                .unwrap()
                .len(),
            1
        );
        let mut handler = reopened.into_handler().unwrap();
        assert!(
            matches!(handler.dispatch(ipc::Command::RecoveryList{after:None,limit:10}),Ok(ipc::Data::RecoveryList{items}) if items.len()==2)
        );
        assert!(matches!(
            handler.dispatch(ipc::Command::RecoveryInspect {
                operation: uncertain.operation_id.clone()
            }),
            Ok(ipc::Data::RecoveryIntent {
                state: ipc::OperationState::Unknown,
                ..
            })
        ));
        assert!(
            matches!(handler.dispatch(ipc::Command::WorkbenchGet{}),Ok(ipc::Data::Workbench{revision:1,state:Some(value),stale:false}) if value==raw)
        );
        assert!(handler.dispatch(ipc::Command::Lock {}).is_ok());
        old.assert_ciphertext();
        println!("WINDOWS_RECOVERY_PASS interrupted={interrupted}");
    }
}

#[test]
fn windows_fresh_login_reuses_the_sealed_device_after_lock() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(dir.path().join("managed"));
    let workspace = fixture.install();
    let (organization, project) = (fixture.scope.organization, fixture.scope.project);
    let device = sealed_device(&fixture.root, fixture.slot, ORIGIN, organization, project).unwrap();
    assert_eq!(device, fixture.scope.device);
    // A lock (expiry, failed renewal) forces a fresh login; the allowlisted device must survive it.
    workspace.lock().unwrap();
    assert_eq!(
        sealed_device(&fixture.root, fixture.slot, ORIGIN, organization, project).unwrap(),
        device
    );
    let other = Uuid::new_v4();
    assert!(sealed_device(&fixture.root, fixture.slot, ORIGIN, organization, other).is_err());
    assert!(sealed_device(&fixture.root, other, ORIGIN, organization, project).is_err());
}
