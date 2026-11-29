use std::{error::Error, fs, path::Path};

use serde_json::{json, Map, Value};

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture = root.join("fixtures/spec075/runtime-wire-vectors.json");
    let docs = root.join("packages/plugin-sdk/examples/v2");
    let request = "30000000-0000-0000-0000-000000000001";
    let mut valid = Vec::new();

    for (index, (name, capability)) in [
        ("context", "host_context"),
        ("notice", "host_notice"),
        ("layers", "map_view"),
        ("processing", "processing_plan"),
    ]
    .into_iter()
    .enumerate()
    {
        let index = index + 1;
        let document: Value =
            serde_json::from_slice(&fs::read(docs.join(format!("host-{name}.json")))?)?;
        let key = format!("partner_fixture_{name}");
        let manifest = format!("10000000-0000-0000-0000-{index:012}");
        let digest = format!("{index:064x}");
        let lock_digest = "b".repeat(64);
        let action = document["actions"][0]["id"]
            .as_str()
            .ok_or("missing action ID")?;
        let input: Map<String, Value> = document["actions"][0]["input"]
            .as_object()
            .ok_or("missing action input")?
            .iter()
            .filter(|(_, schema)| schema["required"] == true)
            .map(|(name, _)| {
                let value = if name == "request" {
                    r#"{"algorithm_id":"buffer"}"#
                } else {
                    "fixture"
                };
                (name.clone(), json!(value))
            })
            .collect();

        let runtime = json!({
            "document": document, "manifest_id": manifest, "release_digest": digest,
            "activation_revision": 5, "profile": "web_read_only", "granted": true,
            "grant_revision": "12", "permissions": [format!("ext.{key}.{capability}")],
            "lock_digest": lock_digest, "catalog_epoch": 2,
            "dependency_lock": [{
                "key": key, "version": "1.0.0", "manifest_id": manifest, "release_digest": digest,
                "activation_id": format!("20000000-0000-0000-0000-{index:012}"),
                "activation_revision": 5
            }]
        });
        valid.push(json!({
            "name": name, "runtime": runtime, "manifest": manifest, "action": action,
            "input": input, "request_id": request,
            "expected": {
                "release_digest": digest, "activation_revision": 5, "grant_revision": "12",
                "lock_digest": lock_digest, "catalog_epoch": 2, "request_id": request,
                "action_id": action, "input": input
            }
        }));
    }

    let base = &valid[0]["runtime"];
    let permission = &base["permissions"][0];
    let dependency = &base["dependency_lock"][0];
    let invalid: Vec<_> = [
        ("unqualified_profile", "profile", json!("native")),
        ("zero_granted_revision", "grant_revision", json!("0")),
        (
            "overflow_revision",
            "grant_revision",
            json!("9223372036854775808"),
        ),
        ("noncanonical_revision", "grant_revision", json!("012")),
        (
            "duplicate_permission",
            "permissions",
            json!([permission, permission]),
        ),
        (
            "duplicate_dependency",
            "dependency_lock",
            json!([dependency, dependency]),
        ),
        (
            "wrong_root_release",
            "release_digest",
            json!("c".repeat(64)),
        ),
        (
            "unexpected_field",
            "credential",
            json!("not-a-real-credential"),
        ),
    ]
    .into_iter()
    .map(|(name, field, value)| {
        let mut runtime = base.clone();
        runtime[field] = value;
        json!({"name": name, "manifest": base["manifest_id"], "runtime": runtime})
    })
    .collect();
    let generated = json!({
        "schema": "openvietgis.fixture.runtime-wire.v1", "valid": valid, "invalid": invalid
    });
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [mode] if mode == "--check" => {
            let existing: Value = serde_json::from_slice(&fs::read(fixture)?)?;
            if existing != generated {
                return Err("runtime wire fixture differs from generated vectors".into());
            }
            println!("Runtime wire fixture matches: 4 valid and 8 invalid vectors.");
        }
        [mode] if mode == "--write" => {
            fs::write(
                fixture,
                format!("{}\n", serde_json::to_string_pretty(&generated)?),
            )?;
        }
        _ => return Err("Specify --check or --write".into()),
    }
    Ok(())
}
