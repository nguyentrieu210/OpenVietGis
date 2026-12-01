//! Offline SPEC 075 publisher bundles, independent reviews and catalog assembly.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::Path,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{SigningKey, VerifyingKey};
use ovg_module_sdk::{
    host_profile::read_only_policies, release_v2::ContributionEnvelope, trust::fingerprint,
};
use serde_json::{json, Value};

use super::{
    canonical, read_bounded, read_private_key, sign, strict_value::Strict, trust_policy, write_json,
};

const DOCUMENT_LIMIT: u64 = 256 * 1024;
const CATALOG_LIMIT: u64 = 16 * 1024 * 1024;
pub(super) const USAGE: &str = "marketplace-sign publisher <envelope.json> <manifest.json> <contribution.json> <assets-dir> <publisher.pem> <bundle.json>\nmarketplace-sign review <bundle.json> <publisher-public.txt> <operator.pem> <epoch> <catalog.json>\nmarketplace-sign assemble <operator.pem> <epoch> <catalog.json> [reviewed-catalog.json ...]";

fn load(path: &OsString, limit: u64) -> Result<Value, String> {
    let bytes = read_bounded(Path::new(path), limit)?;
    serde_json::from_slice::<Strict>(&bytes)
        .map(|v| v.0)
        .map_err(|e| format!("invalid JSON: {e}"))
}

fn envelope(value: &Value) -> Result<ContributionEnvelope, String> {
    ContributionEnvelope::parse(&canonical(value)?)
        .map_err(|_| "invalid contribution envelope".into())
}

fn epoch(value: &OsString) -> Result<u64, String> {
    value
        .to_str()
        .and_then(|s| s.parse().ok())
        .filter(|v| (1..=9_007_199_254_740_991).contains(v))
        .ok_or_else(|| "invalid catalog epoch".into())
}

fn binary(value: &Value) -> Result<Vec<u8>, String> {
    STANDARD
        .decode(value.as_str().ok_or("expected base64 string")?)
        .map_err(|_| "invalid base64".into())
}

fn check_bytes(bytes: &[u8], size: usize, digest: &str) -> Result<(), String> {
    if bytes.len() != size || fingerprint(bytes) != digest {
        return Err("asset size or digest mismatch".into());
    }
    Ok(())
}

fn publisher(args: &[OsString]) -> Result<(), String> {
    let [descriptor, manifest, contribution, assets_dir, private, output] = args else {
        return Err(USAGE.into());
    };
    let env = envelope(&load(descriptor, DOCUMENT_LIMIT)?)?;
    let manifest = load(manifest, super::MAX_MANIFEST)?;
    let key = read_private_key(Path::new(private))?;
    if env.key_id != fingerprint(key.verifying_key().as_bytes())
        || manifest["extension_key"] != env.extension_key
        || manifest["version"] != env.version
        || !env
            .extension_key
            .starts_with(&format!("partner_{}_", env.publisher_id))
        || env.manifest_digest != fingerprint(&canonical(&manifest)?)
    {
        return Err("publisher key or manifest identity mismatch".into());
    }
    let mut allowed: BTreeSet<String> = serde_json::from_value(manifest["permissions"].clone())
        .map_err(|_| "invalid manifest permissions")?;
    let mut caps: BTreeSet<String> = serde_json::from_value(
        manifest
            .get("capabilities")
            .cloned()
            .unwrap_or_else(|| json!([])),
    )
    .map_err(|_| "invalid manifest capabilities")?;
    caps.retain(|s| matches!(s.as_str(), "host_context" | "host_notice" | "map_view"));
    allowed.extend(
        read_only_policies(&env.extension_key, &caps)
            .into_values()
            .map(|p| p.permission),
    );
    if env.permissions.iter().any(|p| !allowed.contains(p)) {
        return Err("permission escalation".into());
    }
    let data = read_bounded(Path::new(contribution), DOCUMENT_LIMIT)?;
    if env.contribution_digest != fingerprint(&data) {
        return Err("contribution digest mismatch".into());
    }
    let root = Path::new(assets_dir)
        .canonicalize()
        .map_err(|_| "invalid assets directory")?;
    if !root.is_dir() {
        return Err("invalid assets directory".into());
    }
    let mut assets = BTreeMap::new();
    for asset in &env.assets {
        let path = root
            .join(&asset.id)
            .canonicalize()
            .map_err(|_| "missing asset")?;
        if path.parent() != Some(root.as_path()) {
            return Err("asset escapes directory".into());
        }
        let raw = read_bounded(&path, asset.size as u64)?;
        check_bytes(&raw, asset.size, &asset.sha256)?;
        assets.insert(&asset.id, STANDARD.encode(raw));
    }
    let env = json!(env);
    write_json(
        Path::new(output),
        &json!({"publisher_signature":sign(&key,&env)?,"envelope":env,
        "assets":assets,"contribution":STANDARD.encode(data)}),
    )
}

fn check_contents(bundle: &Value, env: &ContributionEnvelope) -> Result<(), String> {
    let contribution = binary(&bundle["contribution"])?;
    if contribution.len() as u64 > DOCUMENT_LIMIT
        || fingerprint(&contribution) != env.contribution_digest
    {
        return Err("invalid contribution".into());
    }
    let assets = bundle["assets"].as_object().ok_or("missing assets")?;
    if assets.len() != env.assets.len() {
        return Err("asset list mismatch".into());
    }
    for a in &env.assets {
        let bytes = binary(assets.get(&a.id).ok_or("missing asset")?)?;
        check_bytes(&bytes, a.size, &a.sha256)?;
    }
    Ok(())
}

fn catalog(key: &SigningKey, epoch: u64, releases: Vec<Value>) -> Result<Value, String> {
    let mut members = Vec::with_capacity(releases.len());
    for release in &releases {
        members.push(json!({"envelope_digest":fingerprint(&canonical(&release["envelope"])?),
            "publisher_signature":release["publisher_signature"],"operator_signature":release["operator_signature"]}));
    }
    let membership =
        json!({"schema":"openvietgis.marketplace.membership.v2","epoch":epoch,"members":members});
    Ok(
        json!({"schema":"openvietgis.marketplace.v2","epoch":epoch,"releases":releases,"catalog_signature":sign(key,&membership)?}),
    )
}

fn review(args: &[OsString]) -> Result<(), String> {
    let [input, public, private, epoch_arg, output] = args else {
        return Err(USAGE.into());
    };
    let epoch = epoch(epoch_arg)?;
    let mut bundle = load(input, CATALOG_LIMIT)?;
    let keys = bundle.as_object().ok_or("invalid bundle")?;
    if keys.len() != 4
        || ["envelope", "publisher_signature", "contribution", "assets"]
            .iter()
            .any(|k| !keys.contains_key(*k))
    {
        return Err("unexpected bundle fields".into());
    }
    let env = envelope(&bundle["envelope"])?;
    let bytes = read_bounded(Path::new(public), 256)?;
    let raw = STANDARD
        .decode(
            std::str::from_utf8(&bytes)
                .map_err(|_| "invalid public key")?
                .trim(),
        )
        .map_err(|_| "invalid public key")?;
    let publisher = VerifyingKey::from_bytes(&raw.try_into().map_err(|_| "invalid public key")?)
        .map_err(|_| "invalid public key")?;
    let key = read_private_key(Path::new(private))?;
    if publisher == key.verifying_key() || env.key_id != fingerprint(publisher.as_bytes()) {
        return Err("invalid publisher or operator key".into());
    }
    trust_policy::verify(
        &publisher,
        &bundle["envelope"],
        &bundle["publisher_signature"],
    )?;
    check_contents(&bundle, &env)?;
    let review = json!({"schema":"openvietgis.review.v2","envelope_digest":fingerprint(&canonical(&bundle["envelope"])?),"epoch":epoch});
    bundle["operator_signature"] = json!(sign(&key, &review)?);
    write_json(Path::new(output), &catalog(&key, epoch, vec![bundle])?)
}

fn assemble(args: &[OsString]) -> Result<(), String> {
    let [private, epoch_arg, output, inputs @ ..] = args else {
        return Err(USAGE.into());
    };
    let epoch = epoch(epoch_arg)?;
    let key = read_private_key(Path::new(private))?;
    let mut seen = BTreeSet::new();
    let mut releases = Vec::new();
    let mut total = 0usize;
    for input in inputs {
        let mut batch = load(input, CATALOG_LIMIT)?;
        if trust_policy::membership(&batch, &key.verifying_key())?.0 != epoch {
            return Err("catalog epoch mismatch".into());
        }
        for release in batch["releases"]
            .as_array_mut()
            .ok_or("invalid catalog releases")?
            .drain(..)
        {
            if releases.len() >= 1000 {
                return Err("release limit exceeded".into());
            }
            let env = envelope(&release["envelope"])?;
            check_contents(&release, &env)?;
            if !seen.insert((env.extension_key, env.version)) {
                return Err("duplicate release".into());
            }
            total += canonical(&release)?.len();
            if total > CATALOG_LIMIT as usize {
                return Err("catalog size limit exceeded".into());
            }
            releases.push(release);
        }
    }
    let result = catalog(&key, epoch, releases)?;
    if serde_json::to_vec_pretty(&result)
        .map_err(|_| "invalid catalog")?
        .len()
        + 1
        > CATALOG_LIMIT as usize
    {
        return Err("catalog size limit exceeded".into());
    }
    write_json(Path::new(output), &result)
}

pub(super) fn run(mode: &str, args: &[OsString]) -> Result<(), String> {
    match mode {
        "publisher" => publisher(args),
        "review" => review(args),
        "assemble" => assemble(args),
        _ => Err(USAGE.into()),
    }
}
