use std::{fs, process::Command};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::DecodePrivateKey, Signature, Verifier, VerifyingKey};
use serde_json::{json, Value};

fn temp_dir() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("marketplace-sign-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path).unwrap();
    path
}

#[test]
fn catalog_commands_keep_the_last_verified_output_on_failure() {
    let dir = temp_dir();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_marketplace-sign"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    };
    let put = |name, value: &Value| {
        fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap()
    };
    let read = |name| fs::read(dir.join(name)).unwrap();
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../fixtures/spec075/python-signed-catalog.json"
    ))
    .unwrap();
    let envelope = &fixture["v1"];
    put("base.json", envelope);
    fs::write(
        dir.join("operator.txt"),
        fixture["operator_public_key"].as_str().unwrap(),
    )
    .unwrap();
    let original = &envelope["payload"];
    put("entry.json", original);
    let merge = [
        "merge-reviewed",
        "--base",
        "base.json",
        "--operator-public",
        "operator.txt",
        "--output",
        "out.json",
        "entry.json",
    ];
    assert!(run(&merge));
    let before = read("out.json");
    assert_eq!(serde_json::from_slice::<Value>(&before).unwrap(), *original);
    assert!(run(&merge)); // An unchanged entry can be safely retried in place.
    for variant in ["publisher conflict", "changed signature", "invalid URL"] {
        let mut entry = original.clone();
        match variant {
            "publisher conflict" => entry["publishers"][0]["name"] = json!("Another publisher"),
            "changed signature" => {
                entry["releases"][0]["manifest"]["description"] = json!("Different")
            }
            _ => {
                entry["releases"][0]["manifest"]["ui_contributions"][0]["url"] =
                    json!("https://localhost/")
            }
        }
        put("entry.json", &entry);
        assert!(!run(&merge), "{variant}");
        assert_eq!(read("out.json"), before);
    }
    put("entry.json", original);
    let mut altered = envelope.clone();
    altered["payload"]["releases"] = json!([]);
    put("base.json", &altered);
    assert!(!run(&merge));
    assert_eq!(read("out.json"), before);
    assert!(run(&["keygen", "new.pem", "new.txt"]));
    let publish = [
        "publish-reviewed",
        "entry.json",
        "new.pem",
        "signed.json",
        "--reviewed",
    ];
    assert!(!run(&publish[..4]));
    assert!(!dir.join("signed.json").exists());
    assert!(run(&publish));
    let signed: Value = serde_json::from_slice(&read("signed.json")).unwrap();
    verify(
        &ed25519_dalek::SigningKey::from_pkcs8_pem(
            &fs::read_to_string(dir.join("new.pem")).unwrap(),
        )
        .unwrap()
        .verifying_key(),
        original,
        signed["signature"].as_str().unwrap(),
    );
    fs::remove_dir_all(dir).unwrap();
}

fn verify(public: &VerifyingKey, payload: &Value, signature: &str) {
    let bytes = serde_json::to_vec(payload).unwrap();
    // serde_json uses sorted object keys here, matching the API's canonical payload.
    let signature = Signature::from_slice(&STANDARD.decode(signature).unwrap()).unwrap();
    public.verify(&bytes, &signature).unwrap();
}

#[test]
fn keygen_publisher_proof_and_release_signing_are_api_verifiable() {
    let dir = temp_dir();
    let private = dir.join("publisher-private.pem");
    let public_path = dir.join("publisher-public.txt");
    let registration_path = dir.join("registration.json");
    let manifest_path = dir.join("manifest.json");
    let release_path = dir.join("release.json");
    let binary = env!("CARGO_BIN_EXE_marketplace-sign");

    assert!(Command::new(binary)
        .args([
            "keygen",
            private.to_str().unwrap(),
            public_path.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let pem = fs::read_to_string(&private).unwrap();
    let (label, document) = pkcs8::SecretDocument::from_pem(&pem).unwrap();
    assert_eq!(label, "PRIVATE KEY");
    let info = pkcs8::PrivateKeyInfoRef::try_from(document.as_bytes()).unwrap();
    assert!(
        info.public_key.is_none(),
        "legacy consumers require PKCS#8 v1"
    );
    let private_key = ed25519_dalek::SigningKey::from_pkcs8_pem(&pem).unwrap();
    let public_key = private_key.verifying_key();
    assert_eq!(
        fs::read_to_string(&public_path).unwrap().trim(),
        STANDARD.encode(public_key.as_bytes())
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&private).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let user = "00112233-4455-6677-8899-aabbccddeeff";
    assert!(Command::new(binary)
        .args([
            "publisher-proof",
            user,
            "Example Publisher",
            public_path.to_str().unwrap(),
            private.to_str().unwrap(),
            registration_path.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let registration: Value =
        serde_json::from_slice(&fs::read(registration_path).unwrap()).unwrap();
    let registration_payload = json!({"purpose":"openvietgis.publisher.v1","user_id":user,"name":"Example Publisher","public_key":STANDARD.encode(public_key.as_bytes())});
    verify(
        &public_key,
        &registration_payload,
        registration["proof"].as_str().unwrap(),
    );

    fs::write(
        &manifest_path,
        br#"{"extension_key":"partner_dev_inspector","version":"1.0.0"}"#,
    )
    .unwrap();
    assert!(Command::new(binary)
        .args([
            "sign-release",
            "dev",
            manifest_path.to_str().unwrap(),
            private.to_str().unwrap(),
            release_path.to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    let release: Value = serde_json::from_slice(&fs::read(release_path).unwrap()).unwrap();
    let payload = json!({"publisher_id":"dev","manifest":release["manifest"]});
    verify(
        &public_key,
        &payload,
        release["signature"].as_str().unwrap(),
    );

    assert!(!Command::new(binary)
        .args([
            "keygen",
            private.to_str().unwrap(),
            dir.join("other-public.txt").to_str().unwrap()
        ])
        .status()
        .unwrap()
        .success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn license_cli_normalizes_and_signs_certificate_and_rejects_wrong_authority() {
    use sha2::{Digest, Sha256};

    let dir = temp_dir();
    let private = dir.join("authority.pem");
    let public = dir.join("public.txt");
    let input = dir.join("input.json");
    let output = dir.join("signed.json");
    let rejected = dir.join("rejected.json");
    let binary = env!("CARGO_BIN_EXE_marketplace-sign");
    assert!(Command::new(binary)
        .arg("keygen")
        .arg(&private)
        .arg(&public)
        .status()
        .unwrap()
        .success());
    let key =
        ed25519_dalek::SigningKey::from_pkcs8_pem(&fs::read_to_string(private.as_path()).unwrap())
            .unwrap();
    let verifying = key.verifying_key();
    let offset = "2026-11-29T07:00:00+07:00";
    let mut grant = json!({
        "schema": "openvietgis.license.grant.v1",
        "audience": "fixture",
        "authority_key_id": format!("{:x}", Sha256::digest(verifying.as_bytes())),
        "grant_id": "00112233-4455-6677-8899-AABBCCDDEEFF",
        "organization_id": "10000000-0000-0000-0000-000000000001",
        "extension_key": "partner_fixture_license",
        "release_digest": "a".repeat(64),
        "sequence": 1,
        "kind": "revoked",
        "issued_at": offset, "valid_from": offset, "valid_until": offset, "grace_until": offset
    });
    fs::write(&input, serde_json::to_vec(&grant).unwrap()).unwrap();
    assert!(Command::new(binary)
        .arg("sign-license")
        .arg(&private)
        .arg(&input)
        .arg(&output)
        .status()
        .unwrap()
        .success());
    let signed: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    grant["grant_id"] = json!("00112233-4455-6677-8899-aabbccddeeff");
    for field in ["issued_at", "valid_from", "valid_until", "grace_until"] {
        grant[field] = json!("2026-11-29T00:00:00Z");
    }
    assert_eq!(signed["certificate"], grant);
    verify(&verifying, &grant, signed["signature"].as_str().unwrap());

    grant["authority_key_id"] = json!("0".repeat(64));
    fs::write(&input, serde_json::to_vec(&grant).unwrap()).unwrap();
    assert!(!Command::new(binary)
        .arg("sign-license")
        .arg(&private)
        .arg(&input)
        .arg(&rejected)
        .status()
        .unwrap()
        .success());
    assert!(!rejected.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn trust_cli_checks_catalog_membership_and_requires_a_monotonic_predecessor() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../fixtures/spec075/python-signed-catalog.json"
    ))
    .unwrap();
    let dir = temp_dir();
    let root = dir.join("root.pem");
    let root_public = dir.join("root.txt");
    let operator = dir.join("operator.txt");
    let catalog = dir.join("catalog.json");
    let revocations = dir.join("revocations.json");
    let first = dir.join("first.json");
    let second = dir.join("second.json");
    let rejected = dir.join("rejected.json");
    let binary = env!("CARGO_BIN_EXE_marketplace-sign");
    assert!(Command::new(binary)
        .arg("keygen")
        .arg(&root)
        .arg(&root_public)
        .status()
        .unwrap()
        .success());
    fs::write(&operator, fixture["operator_public_key"].as_str().unwrap()).unwrap();
    fs::write(&catalog, serde_json::to_vec(&fixture["v2"]).unwrap()).unwrap();
    fs::write(
        &revocations,
        br#"{"revoked_release_digests":[],"revoked_publisher_keys":[],"revoked_operator_keys":[]}"#,
    )
    .unwrap();

    let command = |sequence: &str, output: &std::path::Path| {
        let mut cmd = Command::new(binary);
        cmd.arg("sign-trust")
            .arg(&root)
            .arg(&operator)
            .arg(&catalog)
            .arg(&revocations)
            .args([sequence, "2026-11-29T00:00:00Z", "2026-12-01T00:00:00Z"])
            .arg(output);
        cmd
    };
    assert!(command("1", &first).status().unwrap().success());
    assert!(command("2", &second)
        .arg("--previous")
        .arg(&first)
        .status()
        .unwrap()
        .success());
    let signed: Value = serde_json::from_slice(&fs::read(second.as_path()).unwrap()).unwrap();
    let key =
        ed25519_dalek::SigningKey::from_pkcs8_pem(&fs::read_to_string(&root).unwrap()).unwrap();
    assert_eq!(signed["policy"]["sequence"], 2);
    verify(
        &key.verifying_key(),
        &signed["policy"],
        signed["signature"].as_str().unwrap(),
    );

    assert!(!command("2", &rejected)
        .arg("--previous")
        .arg(&second)
        .status()
        .unwrap()
        .success());
    assert!(!rejected.exists());

    let mut altered = fixture["v2"].clone();
    altered["releases"].as_array_mut().unwrap().pop().unwrap();
    fs::write(&catalog, serde_json::to_vec(&altered).unwrap()).unwrap();
    assert!(!command("1", &rejected).status().unwrap().success());
    assert!(!rejected.exists());
    fs::remove_dir_all(dir).unwrap();
}
