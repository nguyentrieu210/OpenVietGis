use std::{
    env,
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::DecodePrivateKey, Signer, SigningKey};
use pkcs8::{EncodePrivateKey, PrivateKeyInfo, SecretDocument};
use serde_json::{json, Value};
use uuid::Uuid;

const MAX_PRIVATE_KEY: u64 = 16 * 1024;
const MAX_MANIFEST: u64 = 128 * 1024;

fn usage() -> &'static str {
    "usage:\n  marketplace-sign keygen <private.pem> <public.txt>\n  marketplace-sign publisher-proof <user-uuid> <name> <public.txt> <private.pem> <output.json>\n  marketplace-sign sign-release <publisher-id> <manifest.json> <private.pem> <output.json>"
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path).map_err(|_| "cannot read input file")?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err("input file is not a bounded regular file".into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| "cannot read input file")?;
    if bytes.len() as u64 > limit {
        return Err("input size limit exceeded".into());
    }
    Ok(bytes)
}

fn read_private_key(path: &Path) -> Result<SigningKey, String> {
    let bytes = read_bounded(path, MAX_PRIVATE_KEY)?;
    let pem = std::str::from_utf8(&bytes).map_err(|_| "private key is not UTF-8 PKCS#8 PEM")?;
    SigningKey::from_pkcs8_pem(pem)
        .map_err(|_| "private key must be an unencrypted Ed25519 PKCS#8 PEM".into())
}

fn public_key(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().as_bytes())
}

fn canonical(value: &Value) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|_| "cannot encode signing payload".into())
}

fn sign(key: &SigningKey, payload: &Value) -> Result<String, String> {
    Ok(STANDARD.encode(key.sign(&canonical(payload)?).to_bytes()))
}

fn create_new(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options
        .open(path)
        .map_err(|_| "output already exists or cannot be created")?;
    file.write_all(bytes)
        .map_err(|_| "cannot write output file")?;
    Ok(())
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|_| "cannot encode JSON output")?;
    bytes.push(b'\n');
    create_new(path, &bytes, false)
}

fn keygen(private_path: &Path, public_path: &Path) -> Result<(), String> {
    let mut rng = rand_core::OsRng;
    let key = SigningKey::generate(&mut rng);
    let der = key
        .to_pkcs8_der()
        .map_err(|_| "cannot encode Ed25519 PKCS#8 key")?;
    // Omit the optional public key to emit PKCS#8 v1, which older consumers accept.
    let mut info = PrivateKeyInfo::try_from(der.as_bytes())
        .map_err(|_| "cannot parse encoded Ed25519 PKCS#8 key")?;
    info.public_key = None;
    let document = SecretDocument::try_from(info)
        .map_err(|_| "cannot encode compatible Ed25519 PKCS#8 key")?;
    let pem = document
        .to_pem("PRIVATE KEY", pkcs8::LineEnding::LF)
        .map_err(|_| "cannot encode Ed25519 PEM")?;
    create_new(private_path, pem.as_bytes(), true)?;
    let mut public = public_key(&key).into_bytes();
    public.push(b'\n');
    if let Err(error) = create_new(public_path, &public, false) {
        // Avoid leaving a private key behind when the second requested output cannot be made.
        let _ = std::fs::remove_file(private_path);
        return Err(error);
    }
    Ok(())
}

fn publisher_proof(
    user_id: &str,
    name: &str,
    public_path: &Path,
    private_path: &Path,
    output_path: &Path,
) -> Result<(), String> {
    let user_id = user_id
        .parse::<Uuid>()
        .map_err(|_| "invalid user UUID")?
        .to_string();
    let key = read_private_key(private_path)?;
    let registration = json!({
        "name": name.trim(),
        "public_key": String::from_utf8(read_bounded(public_path, 256)?.to_vec())
            .map_err(|_| "public key file is not UTF-8")?
            .trim(),
    });
    if registration["name"].as_str().is_none_or(str::is_empty)
        || registration["public_key"] != public_key(&key)
    {
        return Err("name and matching public key required".into());
    }
    let payload = json!({
        "purpose": "openvietgis.publisher.v1",
        "user_id": user_id,
        "name": registration["name"],
        "public_key": registration["public_key"],
    });
    let output = json!({
        "name": registration["name"],
        "public_key": registration["public_key"],
        "proof": sign(&key, &payload)?,
    });
    write_json(output_path, &output)
}

fn sign_release(
    publisher: &str,
    manifest_path: &Path,
    private_path: &Path,
    output_path: &Path,
) -> Result<(), String> {
    let manifest: Value = serde_json::from_slice(&read_bounded(manifest_path, MAX_MANIFEST)?)
        .map_err(|_| "invalid manifest JSON")?;
    let extension_key = manifest["extension_key"]
        .as_str()
        .ok_or("manifest extension_key is required")?;
    if !extension_key.starts_with(&format!("partner_{publisher}_")) {
        return Err("wrong publisher namespace".into());
    }
    let key = read_private_key(private_path)?;
    let payload = json!({"publisher_id":publisher,"manifest":manifest});
    let output = json!({
        "publisher_id":publisher,
        "manifest":payload["manifest"],
        "signature":sign(&key, &payload)?,
    });
    write_json(output_path, &output)
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let mode = args
        .first()
        .and_then(|value| value.to_str())
        .ok_or(usage())?;
    match (mode, args.len()) {
        ("keygen", 3) => keygen(Path::new(&args[1]), Path::new(&args[2])),
        ("publisher-proof", 6) => publisher_proof(
            args[1].to_str().ok_or("user UUID is not UTF-8")?,
            args[2].to_str().ok_or("publisher name is not UTF-8")?,
            Path::new(&args[3]),
            Path::new(&args[4]),
            Path::new(&args[5]),
        ),
        ("sign-release", 5) => sign_release(
            args[1].to_str().ok_or("publisher ID is not UTF-8")?,
            Path::new(&args[2]),
            Path::new(&args[3]),
            Path::new(&args[4]),
        ),
        _ => Err(usage().into()),
    }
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
    use ed25519_dalek::{Signature, VerifyingKey};

    #[test]
    fn canonical_bytes_match_v1_signing_contract() {
        let payload = json!({
            "purpose":"openvietgis.publisher.v1",
            "user_id":"00112233-4455-6677-8899-aabbccddeeff",
            "name":"GIS Publisher",
            "public_key":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        });
        assert_eq!(
            canonical(&payload).unwrap(),
            br#"{"name":"GIS Publisher","public_key":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","purpose":"openvietgis.publisher.v1","user_id":"00112233-4455-6677-8899-aabbccddeeff"}"#
        );
    }

    #[test]
    fn release_signature_uses_sorted_v1_envelope() {
        let key = SigningKey::from_bytes(&[71; 32]);
        let manifest = json!({"version":"1.0.0","extension_key":"partner_dev_inspector"});
        let payload = json!({"publisher_id":"dev","manifest":manifest});
        let signature = sign(&key, &payload).unwrap();
        let signature = Signature::from_slice(&STANDARD.decode(signature).unwrap()).unwrap();
        let bytes = canonical(&payload).unwrap();
        let public = VerifyingKey::from_bytes(key.verifying_key().as_bytes()).unwrap();
        public.verify_strict(&bytes, &signature).unwrap();
    }
}
