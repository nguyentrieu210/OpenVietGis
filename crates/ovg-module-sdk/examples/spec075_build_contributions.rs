use std::{error::Error, fs, path::Path};

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Candidates {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    slug: String,
    title: String,
    instructions: String,
    command: String,
    capability: String,
    sample: Value,
    #[serde(default)]
    additional_actions: Vec<Action>,
}

#[derive(Deserialize)]
struct Action {
    id: String,
    label: String,
    command: String,
    capability: String,
    sample: Value,
}

fn action(id: &str, key: &str, command: &str, capability: &str) -> Value {
    json!({
        "id": id, "command_id": command, "permission": format!("ext.{key}.{capability}"),
        "consent": "read", "timeout_ms": 30000, "input": {"request": {"kind": "text", "required": true}}
    })
}

fn write(path: &Path, value: &Value) -> Result<(), Box<dyn Error>> {
    fs::write(path, format!("{}\n", serde_json::to_string_pretty(value)?))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [publisher, output] = args.as_slice() else {
        return Err("usage: spec075_build_contributions <publisher> <output>".into());
    };
    let publisher = publisher.to_str().ok_or("invalid publisher identifier")?;
    let id = publisher.as_bytes();
    if !(2..=32).contains(&id.len())
        || !id[0].is_ascii_lowercase()
        || !id
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    {
        return Err("invalid publisher identifier".into());
    }
    let candidates: Candidates = serde_json::from_str(include_str!(
        "../../../packages/plugin-sdk/examples/wave1/candidates.json"
    ))?;
    let output = Path::new(output);
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(output)?;
    for package in candidates.packages {
        let key = format!("partner_{publisher}_{}", package.slug);
        let mut widgets = vec![
            json!({"kind":"text","id":"title","text":package.title}),
            json!({"kind":"text","id":"instructions","text":package.instructions}),
            json!({"kind":"input","id":"request","field":"request","label":"Yêu cầu JSON / JSON request"}),
            json!({"kind":"button","id":"preview","label":"Xem trước / Preview","action":"preview"}),
        ];
        let mut actions = vec![action(
            "preview",
            &key,
            &package.command,
            &package.capability,
        )];
        let folder = output.join(&package.id);
        fs::create_dir(&folder)?;
        write(&folder.join("request.example.json"), &package.sample)?;
        for extra in package.additional_actions {
            widgets
                .push(json!({"kind":"button","id":extra.id,"label":extra.label,"action":extra.id}));
            actions.push(action(&extra.id, &key, &extra.command, &extra.capability));
            write(
                &folder.join(format!("{}.example.json", extra.id)),
                &extra.sample,
            )?;
        }
        write(
            &folder.join("contribution.json"),
            &json!({
                "slot": "workspace", "widgets": widgets, "actions": actions
            }),
        )?;
    }
    Ok(())
}
