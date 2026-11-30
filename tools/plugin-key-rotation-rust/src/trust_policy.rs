use std::{ffi::OsString, path::Path};

use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use ovg_module_sdk::{
    entitlement::CommercialPolicy,
    trust::{fingerprint, verify_policy, TrustPolicy},
};
use serde_json::{json, Value};

use super::{canonical, read_bounded, read_private_key, write_json};

const POLICY_LIMIT: u64 = 1024 * 1024;
const CATALOG_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_EPOCH: u64 = 9_007_199_254_740_991;
const REVOCATIONS: [&str; 3] = [
    "revoked_release_digests",
    "revoked_publisher_keys",
    "revoked_operator_keys",
];

fn load(path: &Path, bound: u64) -> Result<Value, String> {
    serde_json::from_slice(&read_bounded(path, bound)?).map_err(|_| "invalid JSON".into())
}

fn decode<const N: usize>(encoded: &str) -> Result<[u8; N], String> {
    let raw: [u8; N] = STANDARD
        .decode(encoded)
        .ok()
        .and_then(|raw| raw.try_into().ok())
        .ok_or("invalid canonical base64")?;
    if STANDARD.encode(raw) != encoded {
        return Err("invalid canonical base64".into());
    }
    Ok(raw)
}

pub(super) fn verify(key: &VerifyingKey, payload: &Value, signature: &Value) -> Result<(), String> {
    let signature = Signature::from_bytes(&decode(signature.as_str().ok_or("missing signature")?)?);
    key.verify_strict(&canonical(payload)?, &signature)
        .map_err(|_| "invalid signature".into())
}

pub(super) fn membership(
    catalog: &Value,
    operator: &VerifyingKey,
) -> Result<(u64, String), String> {
    let epoch = catalog["epoch"]
        .as_u64()
        .filter(|value| (1..=MAX_EPOCH).contains(value))
        .ok_or("invalid catalog epoch")?;
    let releases = catalog["releases"].as_array().ok_or("missing releases")?;
    if catalog["schema"] != "openvietgis.marketplace.v2" || releases.len() > 1000 {
        return Err("invalid catalog".into());
    }
    let mut members = Vec::with_capacity(releases.len());
    for release in releases {
        let envelope = release["envelope"].as_object().ok_or("missing envelope")?;
        let digest = fingerprint(&canonical(&json!(envelope))?);
        let review =
            json!({"schema": "openvietgis.review.v2", "envelope_digest": digest, "epoch": epoch});
        verify(operator, &review, &release["operator_signature"])?;
        let publisher = release["publisher_signature"]
            .as_str()
            .ok_or("missing publisher signature")?;
        decode::<64>(publisher)?;
        members.push(json!({
            "envelope_digest": digest, "publisher_signature": publisher,
            "operator_signature": release["operator_signature"]
        }));
    }
    let payload = json!({"schema": "openvietgis.marketplace.membership.v2", "epoch": epoch, "members": members});
    verify(operator, &payload, &catalog["catalog_signature"])?;
    Ok((epoch, fingerprint(&canonical(&payload)?)))
}

fn revocations(value: &Value, field: &str) -> Result<Vec<String>, String> {
    let mut list: Vec<String> =
        serde_json::from_value(value[field].clone()).map_err(|_| format!("invalid {field}"))?;
    list.sort_unstable();
    Ok(list)
}

fn commercial(path: &Path) -> Result<CommercialPolicy, String> {
    let mut policy: CommercialPolicy = serde_json::from_value(load(path, POLICY_LIMIT)?)
        .map_err(|_| "invalid commercial policy")?;
    policy.licensed_release_digests.sort_unstable();
    policy.revocation_floors.sort_unstable_by(|a, b| {
        (a.organization_id, &a.release_digest).cmp(&(b.organization_id, &b.release_digest))
    });
    Ok(policy)
}

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let [root, operator, catalog, revoked, sequence, issued, expires, output, rest @ ..] = args
    else {
        return Err(super::usage().into());
    };
    let mut previous = None;
    let mut commercial_path = None;
    if rest.len() % 2 != 0 {
        return Err(super::usage().into());
    }
    for option in rest.chunks_exact(2) {
        let path = Path::new(&option[1]);
        match option[0].to_str() {
            Some("--previous") if previous.is_none() => previous = Some(path),
            Some("--commercial") if commercial_path.is_none() => commercial_path = Some(path),
            _ => return Err(super::usage().into()),
        }
    }
    let root = read_private_key(Path::new(root))?;
    let operator_raw = read_bounded(Path::new(operator), 256)?;
    let operator = VerifyingKey::from_bytes(&decode(
        std::str::from_utf8(&operator_raw)
            .map_err(|_| "invalid operator key")?
            .trim(),
    )?)
    .map_err(|_| "invalid operator key")?;
    let (epoch, digest) = membership(&load(Path::new(catalog), CATALOG_LIMIT)?, &operator)?;
    let revoked = load(Path::new(revoked), POLICY_LIMIT)?;
    if revoked
        .as_object()
        .is_none_or(|fields| fields.len() != REVOCATIONS.len())
    {
        return Err("invalid revocation fields".into());
    }
    let issued = issued.to_str().ok_or("invalid issued timestamp")?;
    let now = DateTime::parse_from_rfc3339(issued)
        .map_err(|_| "invalid issued timestamp")?
        .with_timezone(&Utc);
    let policy = TrustPolicy {
        schema: "openvietgis.trust.policy.v1".into(),
        sequence: sequence
            .to_str()
            .and_then(|s| s.parse().ok())
            .ok_or("invalid sequence")?,
        catalog_epoch: epoch,
        catalog_membership_digest: digest.clone(),
        operator_key_id: fingerprint(operator.as_bytes()),
        issued_at: issued.into(),
        expires_at: expires.to_str().ok_or("invalid expiry timestamp")?.into(),
        revoked_release_digests: revocations(&revoked, REVOCATIONS[0])?,
        revoked_publisher_keys: revocations(&revoked, REVOCATIONS[1])?,
        revoked_operator_keys: revocations(&revoked, REVOCATIONS[2])?,
        commercial: commercial_path.map(commercial).transpose()?,
    };
    let payload = serde_json::to_value(&policy).map_err(|_| "cannot serialize policy")?;
    let signature = root.sign(&canonical(&payload)?);
    let root_public = root.verifying_key();
    let verified = verify_policy(
        policy,
        &signature,
        &root_public,
        &operator,
        epoch,
        &digest,
        now,
    )
    .map_err(|_| "invalid trust policy")?;
    if let Some(path) = previous {
        let envelope = load(path, POLICY_LIMIT)?;
        verify(&root_public, &envelope["policy"], &envelope["signature"])?;
        let old: TrustPolicy = serde_json::from_value(envelope["policy"].clone())
            .map_err(|_| "invalid predecessor policy")?;
        if verified.policy().sequence <= old.sequence {
            return Err("policy sequence must advance".into());
        }
        verified
            .ensure_successor(
                &old,
                &fingerprint(&canonical(&envelope["policy"])?),
                &fingerprint(root_public.as_bytes()),
            )
            .map_err(|_| "invalid policy successor")?;
    } else if verified.policy().sequence != 1 {
        return Err("supply previous signed policy when advancing sequence".into());
    }
    write_json(
        Path::new(output),
        &json!({
            "policy": payload, "signature": STANDARD.encode(signature.to_bytes())
        }),
    )
}
