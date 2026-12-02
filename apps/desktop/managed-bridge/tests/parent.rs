use ovg_desktop_managed_bridge::{
    enrolled_slot, trusted_binary, Bridge, Command, Edit, Geometry, Intent,
};
use sha2::{Digest, Sha256};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
fn stub() -> (&'static str, String) {
    let exe = env!("CARGO_BIN_EXE_fixture_sidecar");
    let sha = format!("{:x}", Sha256::digest(fs::read(exe).unwrap()));
    (exe, sha)
}
#[test]
fn scoped_binary_and_os_slot_not_renderer_selected() {
    let dir = tempfile::tempdir().unwrap();
    assert!(enrolled_slot(dir.path()).is_err());
    let slot = Uuid::new_v4();
    let root = dir.path().join(slot.to_string());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("authority.bin"), b"synthetic").unwrap();
    assert_eq!(enrolled_slot(dir.path()).unwrap(), slot);
    fs::create_dir(dir.path().join(Uuid::new_v4().to_string())).unwrap();
    let (path, sha) = stub();
    trusted_binary(path.as_ref(), &sha).unwrap();
    assert!(trusted_binary(path.as_ref(), &"0".repeat(64)).is_err());
}
#[test]
fn real_process_bridge_closes_and_cannot_replay() {
    let (path, sha) = stub();
    let slot = Uuid::new_v4();
    let bridge = Bridge::default();
    assert!(!bridge.active());
    let status = bridge.resume(path.as_ref(), &sha, slot).unwrap();
    assert_eq!(status["kind"], "status");
    assert!(bridge.active());
    assert!(bridge.resume(path.as_ref(), &sha, slot).is_err());
    let v = bridge
        .request(Command::Inspect {
            operation: Uuid::new_v4(),
        })
        .unwrap();
    assert_eq!(v["intent"]["state"], "queued");
    assert!(bridge.request(Command::Lock {}).is_ok());
    assert!(!bridge.active());
    assert!(bridge.request(Command::Status {}).is_err());
}
#[test]
fn invalid_intent_refused_before_pipe_and_never_retried() {
    let bridge = Bridge::default();
    let bad = Command::Queue {
        intent: Intent {
            operation: Uuid::new_v4(),
            layer: Uuid::new_v4(),
            base_content_revision: "a".repeat(64),
            base_schema_revision: "b".repeat(64),
            edits: vec![Edit::Create {
                feature_id: "../escape".into(),
                geometry: Geometry::Point {
                    coordinates: vec![200., 10.],
                },
                properties: serde_json::Map::new(),
            }],
        },
    };
    assert!(!bad.valid());
    assert_eq!(bridge.request(bad).unwrap_err(), "MANAGED_INVALID_REQUEST");
}

#[test]
fn wrong_native_reply_id_never_opens_connection() {
    let (path, sha) = stub();
    let bridge = Bridge::default();
    assert_eq!(
        bridge
            .resume(path.as_ref(), &sha, fixture_mode(1))
            .unwrap_err(),
        "MANAGED_PROTOCOL_FAILED"
    );
    assert!(!bridge.active());
}

#[test]
fn native_deep_link_contract_rejects_forged_hosts_parameters_and_issuers() {
    use ovg_desktop_managed_bridge::canonical_desktop_callback;
    let issuer = "https://gis.example.invalid";
    let link=format!("openvietgis-desktop://auth/callback#code=ovg_mc_{}&state={}&iss=https%3A%2F%2Fgis.example.invalid",
      "a".repeat(43),"b".repeat(43));
    let normalized = canonical_desktop_callback(&link, issuer).unwrap();
    assert!(normalized.starts_with("https://gis.example.invalid/desktop/callback#"));
    for bad in [
        link.replace("//auth/", "//evil/"),
        link.replace("/callback", "/other"),
        link.replace("code=ovg_mc_", "code=ovg_ma_"),
        link.replace("state=", "state=bad"),
        link.replace("gis.example.invalid", "other.example.invalid"),
        format!("{}&code=ovg_mc_{}", link, "c".repeat(43)),
        format!("{}&next=https%3A%2F%2Fevil.invalid", link),
        link.replace("#", "?"),
    ] {
        assert!(canonical_desktop_callback(&bad, issuer).is_err(), "{bad}");
    }
}

fn fixture_mode(version: u8) -> Uuid {
    // The fixture distinguishes fault modes without changing global process environment.
    let mut bytes = Uuid::new_v4().into_bytes();
    bytes[6] = (bytes[6] & 0x0f) | (version << 4);
    Uuid::from_bytes(bytes)
}

#[test]
fn accepted_unlink_releases_pipes_and_allows_the_child_to_finish_cleanup() {
    let (path, sha) = stub();
    let slot = Uuid::new_v4();
    let marker = std::env::temp_dir().join(format!("ovg-bridge-unlink-{slot}"));
    let bridge = Bridge::default();
    bridge.resume(path.as_ref(), &sha, slot).unwrap();

    assert_eq!(
        bridge.request(Command::Unlink {}).unwrap()["kind"],
        "closed"
    );
    assert!(!bridge.active());
    drop(bridge);

    let deadline = Instant::now() + Duration::from_secs(5);
    while !fs::read(&marker).is_ok_and(|bytes| bytes == b"finished") && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read(&marker).unwrap(), b"finished");
    fs::remove_file(marker).unwrap();
}

#[test]
fn unexpected_unlink_success_payload_fails_closed_and_terminates_child() {
    let (path, sha) = stub();
    let slot = fixture_mode(2);
    let marker = std::env::temp_dir().join(format!("ovg-bridge-unlink-{slot}"));
    let bridge = Bridge::default();
    bridge.resume(path.as_ref(), &sha, slot).unwrap();

    assert_eq!(
        bridge.request(Command::Unlink {}),
        Err("MANAGED_PROTOCOL_FAILED")
    );
    assert!(!bridge.active());
    assert!(!marker.exists());
}
