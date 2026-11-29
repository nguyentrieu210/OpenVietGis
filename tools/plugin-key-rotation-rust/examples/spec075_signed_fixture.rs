use std::{error::Error, fs, path::Path};

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn sign(key: &SigningKey, value: &Value) -> Result<String, serde_json::Error> {
    Ok(STANDARD.encode(key.sign(&serde_json::to_vec(value)?).to_bytes()))
}

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join("fixtures/spec075/python-signed-catalog.json");
    // Public, deterministic fixture keys. Never configure them on a deployment.
    let publisher = SigningKey::from_bytes(&[41; 32]);
    let operator = SigningKey::from_bytes(&[42; 32]);
    let publisher_public = publisher.verifying_key().to_bytes();
    let mut v1 = Vec::new();
    let mut v2 = Vec::new();
    let mut members = Vec::new();

    for (name, cap, runtime_cap) in [
        ("context", "host_context", "host_context"),
        ("notice", "host_notice", "host_notice"),
        ("layers", "map_view", "map_view"),
        ("processing", "map_view", "processing_plan"),
    ] {
        let key = format!("partner_fixture_{name}");
        let manifest = json!({
            "extension_key": key, "version": "1.0.0", "api_compatibility": "1.x",
            "display_name": format!("Fixture {name}"), "description": "Synthetic test only",
            "permissions": [], "commands": [], "capabilities": [cap], "entity_schemas": {},
            "ui_contributions": [{
                "id": "partner_panel", "slot": "project_panel", "label": format!("Fixture {name}"),
                "route_suffix": "/partner", "runtime": "sandboxed_iframe",
                "url": format!("https://example.com/{name}/"), "sdk_version": "1.0"
            }]
        });
        let mut legacy = json!({"publisher_id": "fixture", "manifest": manifest});
        legacy["signature"] = json!(sign(&publisher, &legacy)?);
        v1.push(legacy);

        let document =
            fs::read(root.join(format!("packages/plugin-sdk/examples/v2/host-{name}.json")))?;
        let mut envelope = json!({
            "schema_version": 2, "publisher_id": "fixture", "extension_key": key,
            "version": "1.0.0", "manifest_digest": sha(&serde_json::to_vec(&manifest)?),
            "host_api_range": "^1", "platforms": ["web"],
            "permissions": [format!("ext.{key}.{runtime_cap}")],
            "contribution_digest": sha(&document), "assets": [],
            "issued_at": "2026-11-29T00:00:00Z", "key_id": sha(&publisher_public)
        });
        if name == "layers" {
            envelope["dependencies"] =
                json!([{"key": "partner_fixture_context", "range": "^1.0.0"}]);
        }
        let envelope_digest = sha(&serde_json::to_vec(&envelope)?);
        let publisher_signature = sign(&publisher, &envelope)?;
        let operator_signature = sign(
            &operator,
            &json!({
                "schema": "openvietgis.review.v2", "envelope_digest": envelope_digest, "epoch": 2
            }),
        )?;
        members.push(json!({
            "envelope_digest": envelope_digest, "publisher_signature": publisher_signature,
            "operator_signature": operator_signature
        }));
        v2.push(json!({
            "envelope": envelope, "publisher_signature": publisher_signature,
            "operator_signature": operator_signature, "contribution": STANDARD.encode(document),
            "assets": {}
        }));
    }

    let legacy_catalog = json!({
        "schema": "openvietgis.marketplace.v1",
        "publishers": [{
            "id": "fixture", "name": "Fixture publisher", "public_key": STANDARD.encode(publisher_public)
        }],
        "releases": v1
    });
    let membership =
        json!({"schema": "openvietgis.marketplace.membership.v2", "epoch": 2, "members": members});
    let catalog = json!({
        "operator_public_key": STANDARD.encode(operator.verifying_key().as_bytes()),
        "v1": {"payload": legacy_catalog, "signature": sign(&operator, &legacy_catalog)?},
        "v2": {
            "schema": "openvietgis.marketplace.v2", "epoch": 2, "releases": v2,
            "catalog_signature": sign(&operator, &membership)?
        }
    });
    let generated = format!("{}\n", serde_json::to_string_pretty(&catalog)?);
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [mode] if mode == "--check" => {
            if fs::read_to_string(target)?.replace("\r\n", "\n") != generated {
                return Err("signed fixture differs from golden catalog".into());
            }
            println!("Signed v1 and v2 catalogs match the golden fixture.");
        }
        [mode] if mode == "--write" => fs::write(target, generated)?,
        _ => return Err("Specify --check or --write".into()),
    }
    Ok(())
}
