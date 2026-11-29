use std::{fs, path::Path, process::Command};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::EncodePrivateKey, Signature, SigningKey, VerifyingKey};
use serde_json::json;
use uuid::Uuid;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("plugin-key-rotation-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn write_key(path: &Path, seed: [u8; 32]) {
    let pem = SigningKey::from_bytes(&seed)
        .to_pkcs8_pem(pkcs8::LineEnding::LF)
        .unwrap();
    fs::write(path, pem.as_bytes()).unwrap();
}

#[test]
fn cli_emits_both_api_verifiable_proofs_and_never_overwrites_output() {
    let tmp = TempDir::new();
    let old_path = tmp.0.join("old.pem");
    let new_path = tmp.0.join("new.pem");
    let output = tmp.0.join("rotation.json");
    write_key(&old_path, [81; 32]);
    write_key(&new_path, [82; 32]);
    let user = "00112233-4455-6677-8899-aabbccddeeff";

    let run = || {
        Command::new(env!("CARGO_BIN_EXE_plugin-key-rotation"))
            .args([
                user,
                "dev_aaaaaaaaaaaaaaaaaaaaaaaa",
                "7",
                old_path.to_str().unwrap(),
                new_path.to_str().unwrap(),
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    };
    let first = run();
    assert!(first.status.success());
    assert!(first.stderr.is_empty());
    let request: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(request.as_object().unwrap().len(), 6);
    assert_eq!(request["publisher_id"], "dev_aaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(request["expected_revision"], 7);

    let old_public = STANDARD
        .decode(request["old_public_key"].as_str().unwrap())
        .unwrap();
    let new_public = STANDARD
        .decode(request["new_public_key"].as_str().unwrap())
        .unwrap();
    let old = VerifyingKey::from_bytes(old_public.as_slice().try_into().unwrap()).unwrap();
    let new = VerifyingKey::from_bytes(new_public.as_slice().try_into().unwrap()).unwrap();
    let payload = json!({
        "purpose":"openvietgis.publisher.rotate.v1",
        "user_id":user,
        "publisher_id":"dev_aaaaaaaaaaaaaaaaaaaaaaaa",
        "expected_revision":7,
        "old_public_key":request["old_public_key"],
        "new_public_key":request["new_public_key"],
    });
    let canonical = serde_json::to_vec(&payload).unwrap();
    for (key, name) in [(old, "old_proof"), (new, "new_proof")] {
        let signature = STANDARD.decode(request[name].as_str().unwrap()).unwrap();
        key.verify_strict(&canonical, &Signature::from_slice(&signature).unwrap())
            .unwrap();
    }

    let second = run();
    assert_eq!(second.status.code(), Some(2));
    assert!(!second.stderr.windows(5).any(|w| w == b"BEGIN"));
}

#[test]
fn cli_rejects_invalid_revision_without_creating_an_output() {
    let tmp = TempDir::new();
    let old_path = tmp.0.join("old.pem");
    let new_path = tmp.0.join("new.pem");
    let output = tmp.0.join("rotation.json");
    write_key(&old_path, [83; 32]);
    write_key(&new_path, [84; 32]);
    let result = Command::new(env!("CARGO_BIN_EXE_plugin-key-rotation"))
        .args([
            "00112233-4455-6677-8899-aabbccddeeff",
            "dev_aaaaaaaaaaaaaaaaaaaaaaaa",
            "9007199254740991",
            old_path.to_str().unwrap(),
            new_path.to_str().unwrap(),
            output.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(!output.exists());
}
