use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

#[test]
fn matches_resolved_identities_and_preserves_receipt_on_invalid_input() {
    let dir = tempfile::tempdir().unwrap();
    let package =
        json!({"id":"tool#1","name":"tool","version":"1","source":"registry:a","license":"MIT"});
    let meta =
        json!({"packages":[package],"resolve":{"nodes":[{"id":"tool#1","dependencies":[]}]}});
    let digest = "a".repeat(64);
    let lock = format!(
        "[[package]]\nname='tool'\nversion='1'\nsource='registry:a'\nchecksum='{digest}'\n"
    );
    let dart = json!({"packages":[
        {"name":"app","version":"2","dependencies":["widget","external"]},
        {"name":"widget","version":"1"}
    ]});
    let files = [
        ("cargo.json", meta.to_string()),
        ("Cargo.lock", lock.clone()),
        ("dart.json", dart.to_string()),
        ("pubspec.lock", "locks".into()),
    ];
    for (name, body) in files {
        fs::write(dir.path().join(name), body).unwrap();
    }
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ovg-android-evidence"))
            .current_dir(dir.path())
            .args([
                "dependency-inventory",
                "--cargo",
                "cargo.json",
                "--cargo-lock",
                "Cargo.lock",
                "--dart",
                "dart.json",
                "--pub-lock",
                "pubspec.lock",
                "--commit",
                &"b".repeat(40),
                "--out",
                "receipt.json",
            ])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = dir.path().join("receipt.json");
    let original = fs::read(&path).unwrap();
    let report: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(report["components"][0]["hashes"][0]["content"], digest);
    assert_eq!(
        report["components"][0]["licenses"][0]["license"]["name"],
        "MIT"
    );
    assert_eq!(
        report["dependencies"][1],
        json!({"ref":"pub:app@2","dependsOn":["pub:widget@1"]})
    );
    assert_eq!(
        report["metadata"]["properties"][1]["value"],
        format!("{:x}", Sha256::digest(lock))
    );
    let mut duplicate = meta;
    duplicate["packages"].as_array_mut().unwrap().push(package);
    fs::write(dir.path().join("cargo.json"), duplicate.to_string()).unwrap();
    assert_eq!(run().status.code(), Some(2));
    assert_eq!(fs::read(path).unwrap(), original);
}
