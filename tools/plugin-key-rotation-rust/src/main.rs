use std::{env, fs::OpenOptions, io::Write, path::Path};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::DecodePrivateKey, Signer, SigningKey};
use serde_json::{json, Value};
use uuid::Uuid;

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const MAX_KEY_FILE: u64 = 16 * 1024;
const PURPOSE: &str = "openvietgis.publisher.rotate.v1";

fn usage() -> &'static str {
    "usage: plugin-key-rotation <user_id> <publisher_id> <expected_revision> <old_private.pem> <new_private.pem> <output.json>"
}

fn read_key(path: &Path) -> Result<SigningKey, String> {
    let metadata = std::fs::metadata(path).map_err(|_| "cannot read private key file")?;
    if !metadata.is_file() || metadata.len() > MAX_KEY_FILE {
        return Err("private key file is not a bounded regular file".into());
    }
    let pem = std::fs::read_to_string(path).map_err(|_| "private key is not UTF-8 PKCS#8 PEM")?;
    SigningKey::from_pkcs8_pem(&pem)
        .map_err(|_| "private key must be an unencrypted Ed25519 PKCS#8 PEM".into())
}

fn rotation_request(
    user_id: Uuid,
    publisher_id: &str,
    expected_revision: u64,
    old: &SigningKey,
    new: &SigningKey,
) -> Result<Value, String> {
    if publisher_id.is_empty()
        || publisher_id.len() > 32
        || !(1..MAX_SAFE_INTEGER).contains(&expected_revision)
    {
        return Err("publisher ID and revision are outside the supported bounds".into());
    }

    let old_public_key = STANDARD.encode(old.verifying_key().as_bytes());
    let new_public_key = STANDARD.encode(new.verifying_key().as_bytes());
    if old_public_key == new_public_key {
        return Err("new key must differ from old key".into());
    }

    let payload = json!({
        "purpose": PURPOSE,
        "user_id": user_id.to_string(),
        "publisher_id": publisher_id,
        "expected_revision": expected_revision,
        "old_public_key": old_public_key,
        "new_public_key": new_public_key,
    });
    let canonical = serde_json::to_vec(&payload).map_err(|_| "cannot encode signing payload")?;
    let mut request = payload;
    let object = request.as_object_mut().ok_or("invalid signing payload")?;
    object.remove("purpose");
    object.remove("user_id");
    object.insert(
        "old_proof".into(),
        STANDARD.encode(old.sign(&canonical).to_bytes()).into(),
    );
    object.insert(
        "new_proof".into(),
        STANDARD.encode(new.sign(&canonical).to_bytes()).into(),
    );
    Ok(request)
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 6 {
        return Err(usage().into());
    }
    let user_id = args[0]
        .to_str()
        .ok_or("user ID is not UTF-8")?
        .parse::<Uuid>()
        .map_err(|_| "invalid user UUID")?;
    let publisher_id = args[1].to_str().ok_or("publisher ID is not UTF-8")?;
    let revision = args[2]
        .to_str()
        .ok_or("revision is not UTF-8")?
        .parse::<u64>()
        .map_err(|_| "invalid key revision")?;
    let old = read_key(Path::new(&args[3]))?;
    let new = read_key(Path::new(&args[4]))?;
    let request = rotation_request(user_id, publisher_id, revision, &old, &new)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&args[5]))
        .map_err(|_| "output already exists or cannot be created")?;
    serde_json::to_writer_pretty(&mut file, &request)
        .map_err(|_| "cannot write rotation request")?;
    file.write_all(b"\n")
        .map_err(|_| "cannot finish rotation request")?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::pkcs8::EncodePrivateKey;
    #[test]
    fn emits_api_compatible_dual_proofs_over_the_same_canonical_payload() {
        let user = Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap();
        let old = SigningKey::from_bytes(&[91; 32]);
        let new = SigningKey::from_bytes(&[92; 32]);
        let request =
            rotation_request(user, "dev_aaaaaaaaaaaaaaaaaaaaaaaa", 7, &old, &new).unwrap();
        let old_public = request["old_public_key"].as_str().unwrap();
        let new_public = request["new_public_key"].as_str().unwrap();
        let payload = json!({
            "purpose": PURPOSE,
            "user_id": user.to_string(),
            "publisher_id": "dev_aaaaaaaaaaaaaaaaaaaaaaaa",
            "expected_revision": 7,
            "old_public_key": old_public,
            "new_public_key": new_public,
        });
        let bytes = serde_json::to_vec(&payload).unwrap();
        assert_eq!(
            bytes,
            format!(
                "{{\"expected_revision\":7,\"new_public_key\":\"{new_public}\",\"old_public_key\":\"{old_public}\",\"publisher_id\":\"dev_aaaaaaaaaaaaaaaaaaaaaaaa\",\"purpose\":\"{PURPOSE}\",\"user_id\":\"{user}\"}}"
            ).as_bytes()
        );
        for (public, proof) in [
            (old.verifying_key(), request["old_proof"].as_str().unwrap()),
            (new.verifying_key(), request["new_proof"].as_str().unwrap()),
        ] {
            let sig = STANDARD.decode(proof).unwrap();
            let sig = ed25519_dalek::Signature::from_slice(&sig).unwrap();
            public.verify_strict(&bytes, &sig).unwrap();
        }
        assert_eq!(request.as_object().unwrap().len(), 6);
        let decoded_old = STANDARD.decode(old_public).unwrap();
        assert_eq!(decoded_old.as_slice(), old.verifying_key().as_bytes());
    }

    #[test]
    fn rejects_same_key_and_invalid_revision() {
        let key = SigningKey::from_bytes(&[93; 32]);
        let user = Uuid::new_v4();
        assert!(rotation_request(user, "pub", 1, &key, &key).is_err());
        assert!(
            rotation_request(user, "pub", 0, &key, &SigningKey::from_bytes(&[94; 32])).is_err()
        );
        assert!(rotation_request(
            user,
            "pub",
            MAX_SAFE_INTEGER,
            &key,
            &SigningKey::from_bytes(&[94; 32])
        )
        .is_err());
    }

    #[test]
    fn reads_unencrypted_pkcs8_ed25519_pem_without_exposing_key_material() {
        let key = SigningKey::from_bytes(&[95; 32]);
        let pem = key.to_pkcs8_pem(pkcs8::LineEnding::LF).unwrap();
        let path = std::env::temp_dir().join(format!("ovg-key-rotation-{}.pem", Uuid::new_v4()));
        std::fs::write(&path, pem.as_bytes()).unwrap();
        let loaded = read_key(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(loaded.verifying_key(), key.verifying_key());
    }
}
