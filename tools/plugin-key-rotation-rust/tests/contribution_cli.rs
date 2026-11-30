use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::SigningKey;
use pkcs8::{EncodePrivateKey, LineEnding};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Workspace(PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, args: &[&str], ok: bool) {
    let output = Command::new(env!("CARGO_BIN_EXE_marketplace-sign"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        ok,
        "{}: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr)
    );
}

fn save(path: PathBuf, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}
fn load(path: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn v2_cli_reproduces_reviewed_catalog_and_rejects_altered_inputs() {
    let temp =
        Workspace(std::env::temp_dir().join(format!("ovg-sign-v2-{}", uuid::Uuid::new_v4())));
    let d = &temp.0;
    fs::create_dir(d).unwrap();
    for (name, seed) in [("publisher.pem", 41), ("operator.pem", 42)] {
        let key = SigningKey::from_bytes(&[seed; 32]);
        fs::write(
            d.join(name),
            key.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes(),
        )
        .unwrap();
    }
    let golden: Value = serde_json::from_str(include_str!(
        "../../../fixtures/spec075/python-signed-catalog.json"
    ))
    .unwrap();
    fs::write(
        d.join("publisher.txt"),
        golden["v1"]["payload"]["publishers"][0]["public_key"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let publisher = [
        "publisher",
        "envelope",
        "manifest",
        "document",
        ".",
        "publisher.pem",
        "bundle",
    ];
    let mut assemble = vec!["assemble", "operator.pem", "2", "all.json"];
    let files = ["r0", "r1", "r2", "r3"];
    for (i, item) in golden["v2"]["releases"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let env = &item["envelope"];
        save(d.join("envelope"), env);
        save(
            d.join("manifest"),
            &golden["v1"]["payload"]["releases"][i]["manifest"],
        );
        fs::write(
            d.join("document"),
            STANDARD
                .decode(item["contribution"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        run(d, &publisher, true);
        run(
            d,
            &[
                "review",
                "bundle",
                "publisher.txt",
                "operator.pem",
                "2",
                files[i],
            ],
            true,
        );
        assert_eq!(load(d.join(files[i]))["releases"][0], *item);
        fs::remove_file(d.join("bundle")).unwrap();
        assemble.push(files[i]);
    }
    run(d, &assemble, true);
    assert_eq!(load(d.join("all.json")), golden["v2"]);
    run(
        d,
        &["assemble", "operator.pem", "2", "bad", "r0", "r0"],
        false,
    );
    run(d, &["assemble", "operator.pem", "3", "bad", "r0"], false);

    let mut env = load(d.join("envelope"));
    env["assets"] = json!([{"id":"icon.png","media_type":"image/png","size":3,"sha256":format!("{:x}",Sha256::digest(b"123"))}]);
    save(d.join("envelope"), &env);
    fs::write(d.join("icon.png"), b"124").unwrap();
    run(d, &publisher, false);
    fs::write(d.join("icon.png"), b"123").unwrap();
    run(d, &publisher, true);
    run(
        d,
        &[
            "review",
            "bundle",
            "publisher.txt",
            "publisher.pem",
            "2",
            "bad",
        ],
        false,
    );
    run(
        d,
        &[
            "review",
            "bundle",
            "publisher.txt",
            "operator.pem",
            "2",
            "valid",
        ],
        true,
    );
    let mut altered = load(d.join("valid"));
    altered["releases"][0]["assets"]["icon.png"] = json!(STANDARD.encode(b"124"));
    save(d.join("tampered"), &altered);
    run(
        d,
        &["assemble", "operator.pem", "2", "bad", "tampered"],
        false,
    );
    let mut bundle = load(d.join("bundle"));
    bundle["contribution"] = json!("");
    save(d.join("altered"), &bundle);
    run(
        d,
        &[
            "review",
            "altered",
            "publisher.txt",
            "operator.pem",
            "2",
            "bad",
        ],
        false,
    );
    fs::remove_file(d.join("bundle")).unwrap();
    env["permissions"] = json!(["ext.partner_fixture_processing.unapproved"]);
    save(d.join("envelope"), &env);
    run(d, &publisher, false);
    assert!(!d.join("bundle").exists());
    let duplicate = fs::read_to_string(d.join("r0")).unwrap().replacen(
        "\"epoch\": 2",
        "\"epoch\": 1, \"epoch\": 2",
        1,
    );
    fs::write(d.join("duplicate"), duplicate).unwrap();
    run(
        d,
        &["assemble", "operator.pem", "2", "bad", "duplicate"],
        false,
    );
    assert!(!d.join("bad").exists());
}
