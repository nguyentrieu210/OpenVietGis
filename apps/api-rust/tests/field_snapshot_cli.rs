use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::process::Command;

#[test]
fn snapshot_reader_outputs_only_the_original_verified_bytes() {
    let path = std::env::temp_dir().join(format!("ovg-field-{}.gpkg", uuid::Uuid::new_v4()));
    let payload = br#"{"features":[]}"#;
    let digest = hex::encode(Sha256::digest(payload));
    let db = Connection::open(&path).unwrap();
    db.execute(
        "CREATE TABLE ovg_offline_snapshot(payload BLOB NOT NULL)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO ovg_offline_snapshot VALUES(?1)",
        [payload.as_slice()],
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(&path).unwrap();
    let read = |sha: &str| {
        Command::new(env!("CARGO_BIN_EXE_openvietgis-api-rust"))
            .arg("--read-field-snapshot")
            .arg(&path)
            .arg(sha)
            .output()
            .unwrap()
    };
    let ok = read(&digest);
    assert!(ok.status.success(), "{:?}", ok.stderr);
    assert_eq!(ok.stdout, payload);
    for sha in ["bad", &"0".repeat(64)] {
        let failed = read(sha);
        assert!(!failed.status.success());
        assert!(failed.stdout.is_empty());
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("ALTER TABLE ovg_offline_snapshot RENAME TO backup; CREATE VIEW ovg_offline_snapshot AS SELECT payload FROM backup;").unwrap();
    drop(db);
    let invalid = read(&digest);
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    std::fs::remove_file(path).unwrap();
}
