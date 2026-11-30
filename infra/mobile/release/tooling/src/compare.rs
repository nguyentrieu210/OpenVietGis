use crate::{
    inventory::{valid_path, FLUTTER, PACKAGE},
    valid_hex, Result,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
};
#[derive(Deserialize, PartialEq)]
struct Identity {
    candidate_sha: String,
    profile: String,
    package: String,
    version_code: String,
    version_name: String,
}
#[derive(Deserialize)]
struct Report {
    schema: u8,
    #[serde(flatten)]
    identity: Identity,
    payload: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    path: String,
    sha256: String,
    bytes: u64,
}

type Files = BTreeMap<String, (String, u64)>;
fn validate(r: Report) -> Result<(Identity, Files)> {
    let id = r.identity;
    if r.schema != 1
        || !valid_hex(&id.candidate_sha, 40)
        || id.package != PACKAGE
        || !matches!(id.profile.as_str(), "debug-candidate" | "release-candidate")
        || id.version_code.trim().is_empty()
        || id.version_name.trim().is_empty()
    {
        return Err("invalid APK report identity".into());
    }
    let mut files = BTreeMap::new();
    for e in r.payload {
        if !valid_path(&e.path)
            || e.path.starts_with("META-INF/")
            || !valid_hex(&e.sha256, 64)
            || files.insert(e.path, (e.sha256, e.bytes)).is_some()
        {
            return Err("invalid or duplicate payload entry".into());
        }
    }
    if ["AndroidManifest.xml", FLUTTER]
        .iter()
        .any(|&name| files.get(name).is_none_or(|v| v.1 == 0))
    {
        return Err("incomplete APK payload".into());
    }
    Ok((id, files))
}
fn diff(a: Report, b: Report) -> Result<Vec<String>> {
    let (first, x) = validate(a)?;
    let (second, y) = validate(b)?;
    if first != second {
        return Err("candidate identity mismatch".into());
    }
    Ok(x.keys()
        .chain(y.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|k| x.get(*k) != y.get(*k))
        .cloned()
        .collect())
}
pub fn run(a: &Path, b: &Path) -> Result<bool> {
    let parse = |p| -> Result<Report> { Ok(serde_json::from_reader(File::open(p)?)?) };
    let different = diff(parse(a)?, parse(b)?)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"equal":different.is_empty(),"different":different,"release_authorized":false})
        )?
    );
    Ok(different.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn report() -> Value {
        json!({"schema":1,"candidate_sha":"a".repeat(40),"profile":"debug-candidate","package":PACKAGE,"version_code":"1","version_name":"0.1","payload":[{"path":"AndroidManifest.xml","sha256":"a".repeat(64),"bytes":1},{"path":FLUTTER,"sha256":"b".repeat(64),"bytes":2}]})
    }
    fn compare(v: Value) -> Result<Vec<String>> {
        diff(
            serde_json::from_value(report())?,
            serde_json::from_value(v)?,
        )
    }
    #[test]
    fn equality_and_differences() {
        let mut v = report();
        v["payload"].as_array_mut().unwrap().reverse();
        assert!(compare(v).unwrap().is_empty());
        let mut v = report();
        v["payload"][0]["bytes"] = json!(3);
        assert_eq!(compare(v).unwrap(), ["AndroidManifest.xml"]);
    }
    #[test]
    fn rejects_unusable_reports() {
        let mut v = report();
        v["version_code"] = json!("2");
        assert!(compare(v).is_err());
        let mut v = report();
        v["payload"] = json!([]);
        assert!(compare(v).is_err());
        for (field, value) in [
            ("path", json!(FLUTTER)),
            ("path", json!("../x")),
            ("bytes", json!(0)),
            ("bytes", json!(true)),
            ("sha256", json!("x")),
        ] {
            let mut v = report();
            v["payload"][0][field] = value;
            assert!(compare(v).is_err());
        }
    }
}
