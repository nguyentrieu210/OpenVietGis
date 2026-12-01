//! Offline operator commands for the reviewed, signed v1 marketplace.
use std::{ffi::OsString, fs, io::Write, path::Path};

use ovg_module_sdk::marketplace_v1::{
    validate_catalog, verify_ed25519, CATALOG_BYTES, MARKETPLACE_SCHEMA,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{public_key, read_bounded, read_private_key, sign, strict_value::Strict};

pub(super) const USAGE: &str = "marketplace-sign merge-reviewed [--base catalog.json --operator-public public.txt] --output reviewed.json entry.json [...]\nmarketplace-sign publish-reviewed reviewed.json operator.pem catalog.json --reviewed";
// The deployed v1 FastAPI reader accepts up to 500 releases per public catalog.
const PUBLISH_LIMIT: usize = 500;

fn load(path: &Path) -> Result<Value, String> {
    serde_json::from_slice::<Strict>(&read_bounded(path, CATALOG_BYTES)?)
        .map(|v| v.0)
        .map_err(|e| format!("invalid catalog JSON: {e}"))
}

fn validate(value: &Value) -> Result<(), String> {
    if value["releases"]
        .as_array()
        .is_some_and(|rows| rows.len() > PUBLISH_LIMIT)
    {
        return Err("v1 catalog exceeds 500 releases".into());
    }
    validate_catalog(value)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// Publish only the complete document, even when rebuilding an existing path.
fn save(path: &Path, value: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() + 1 > CATALOG_BYTES as usize {
        bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    }
    bytes.push(b'\n');
    if bytes.len() > CATALOG_BYTES as usize {
        return Err("catalog exceeds the API file size limit".into());
    }
    let tmp = path.with_file_name(format!(".ovg-{}.tmp", Uuid::new_v4()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    result.and_then(|()| fs::rename(&tmp, path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn verified_base(path: &Path, public: &Path) -> Result<Value, String> {
    let mut envelope = load(path)?;
    if envelope
        .as_object()
        .is_none_or(|fields| fields.len() != 2 || !fields.contains_key("payload"))
    {
        return Err("invalid base catalog envelope".into());
    }
    let key =
        String::from_utf8(read_bounded(public, 256)?).map_err(|_| "invalid operator public key")?;
    let signature = envelope["signature"]
        .as_str()
        .ok_or("missing operator signature")?;
    verify_ed25519(key.trim(), &envelope["payload"], signature)
        .map_err(|_| "invalid base operator signature")?;
    validate(&envelope["payload"])?;
    Ok(envelope["payload"].take())
}

fn merge_rows(rows: &mut Vec<Value>, incoming: Vec<Value>, is_release: bool) -> Result<(), String> {
    for row in incoming {
        let existing = rows.iter().find(|old| {
            if is_release {
                old["manifest"]["extension_key"] == row["manifest"]["extension_key"]
                    && old["manifest"]["version"] == row["manifest"]["version"]
            } else {
                old["id"] == row["id"]
            }
        });
        if let Some(old) = existing {
            if old != &row {
                return Err(if is_release {
                    "immutable release conflict"
                } else {
                    "publisher key/name conflict"
                }
                .into());
            }
        } else {
            if rows.len() >= if is_release { PUBLISH_LIMIT } else { 100 } {
                return Err("v1 catalog membership limit exceeded".into());
            }
            rows.push(row);
        }
    }
    Ok(())
}

fn merge(args: &[OsString]) -> Result<(), String> {
    let (mut base, mut public, mut output) = (None, None, None);
    let mut entries = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let field = match arg.to_str() {
            Some("--base") => &mut base,
            Some("--operator-public") => &mut public,
            Some("--output") => &mut output,
            Some("--") => {
                entries.extend(args.map(Path::new));
                break;
            }
            Some(s) if s.starts_with('-') => return Err(USAGE.into()),
            _ => {
                entries.push(Path::new(arg));
                continue;
            }
        };
        if field
            .replace(Path::new(args.next().ok_or(USAGE)?))
            .is_some()
        {
            return Err(USAGE.into());
        }
    }
    let output = output.ok_or(USAGE)?;
    if entries.is_empty() {
        return Err(USAGE.into());
    }
    let mut payload = match (base, public) {
        (Some(base), Some(public)) => verified_base(base, public)?,
        (None, None) => json!({"schema":MARKETPLACE_SCHEMA, "publishers":[], "releases":[]}),
        _ => return Err("--base and --operator-public must be supplied together".into()),
    };
    for path in entries {
        let mut entry = load(path)?;
        validate(&entry)?;
        for field in ["publishers", "releases"] {
            let incoming = std::mem::take(
                entry[field]
                    .as_array_mut()
                    .ok_or("expected catalog array")?,
            );
            merge_rows(
                payload[field]
                    .as_array_mut()
                    .ok_or("expected catalog array")?,
                incoming,
                field == "releases",
            )?;
        }
    }
    validate(&payload)?;
    save(output, &payload)
}

pub(super) fn run(mode: &str, args: &[OsString]) -> Result<(), String> {
    if mode == "merge-reviewed" {
        return merge(args);
    }
    let paths: Vec<_> = args
        .iter()
        .filter(|a| *a != "--reviewed")
        .map(Path::new)
        .collect();
    let [input, private, output] = paths.as_slice() else {
        return Err(USAGE.into());
    };
    if args.len() != 4 {
        return Err(USAGE.into());
    }
    let payload = load(input)?;
    validate(&payload)?;
    let key = read_private_key(private)?;
    let operator = public_key(&key);
    if payload["publishers"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|p| p["public_key"] == operator))
    {
        return Err("operator key must be distinct from publisher keys".into());
    }
    let signature = sign(&key, &payload)?;
    save(output, &json!({"payload": payload, "signature": signature}))
}
