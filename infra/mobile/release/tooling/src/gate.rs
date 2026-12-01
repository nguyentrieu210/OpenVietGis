use crate::{valid_hex, Result};
use clap::Args;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

#[derive(Args)]
pub struct Inputs {
    #[arg(long)]
    root: PathBuf,
    #[arg(long)]
    sha: String,
    #[arg(long)]
    records: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
}

struct Matrix {
    leaves: BTreeSet<String>,
    checked: BTreeSet<String>,
}
fn parent_id(s: &str) -> bool {
    s.len() == 4 && s.starts_with('T') && s[1..].bytes().all(|b| b.is_ascii_digit())
}
fn matrix(text: &str) -> Result<Matrix> {
    let mut parents = BTreeSet::new();
    let mut leaves = BTreeSet::new();
    let mut checked = BTreeSet::new();
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("### ") {
            let id = header.split(char::is_whitespace).next().unwrap_or("");
            if parent_id(id) && !parents.insert(id) {
                return Err("duplicate matrix ID".into());
            }
        }
        let done = line.starts_with("- [x] ") || line.starts_with("- [X] ");
        if !done && !line.starts_with("- [ ] ") {
            continue;
        }
        let id = line[6..].split(char::is_whitespace).next().unwrap_or("");
        let Some((parent, child)) = id.split_once('.') else {
            continue;
        };
        if !parent_id(parent) || child.is_empty() || !child.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if !leaves.insert(id.to_owned()) {
            return Err("duplicate matrix ID".into());
        }
        if done {
            checked.insert(id.to_owned());
        }
    }
    let groups: BTreeSet<_> = leaves.iter().map(|id| &id[..4]).collect();
    if parents.len() != 78 || leaves.len() != 238 || parents != groups {
        return Err("matrix mismatch".into());
    }
    Ok(Matrix { leaves, checked })
}

fn evidence_error(root: &Path, r: &Value, sha: &str) -> Option<&'static str> {
    let required = [
        "fr",
        "sc",
        "gate",
        "command",
        "expected",
        "actual",
        "reviewer",
        "limitations",
        "toolchain",
        "artifact",
        "artifact_sha256",
    ];
    if r["candidate_sha"] != sha
        || r["status"] != "PASS"
        || required
            .iter()
            .any(|k| r[k].as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return Some("missing or non-PASS exact-candidate evidence");
    }
    let checksum = r["artifact_sha256"].as_str()?;
    if !valid_hex(checksum, 64) {
        return Some("invalid artifact checksum");
    }
    let path = root.join(r["artifact"].as_str()?).canonicalize().ok();
    let Some(path) = path.filter(|p| p.starts_with(root) && p.is_file()) else {
        return Some("missing artifact");
    };
    let mut digest = Sha256::new();
    if File::open(path)
        .and_then(|mut f| io::copy(&mut f, &mut digest))
        .is_err()
    {
        return Some("unreadable artifact");
    }
    (format!("{:x}", digest.finalize()) != checksum).then_some("artifact checksum mismatch")
}
fn reconcile(root: &Path, sha: &str, records: Vec<Value>) -> Result<Value> {
    let root = root.canonicalize()?;
    let m = matrix(&fs::read_to_string(root.join("execution-matrix.md"))?)?;
    let mut seen = BTreeSet::new();
    let mut valid = BTreeSet::new();
    let mut reviewers = BTreeSet::new();
    let mut invalid = Vec::new();
    let mut android_bad = false;
    let mut ios_bad = false;
    for r in &records {
        let leaf = r["leaf"].as_str();
        let known = leaf.filter(|id| m.leaves.contains(*id));
        let reason = match known {
            _ if !r.is_object() => Some("invalid record"),
            Some(id) if seen.insert(id) => evidence_error(&root, r, sha),
            _ => Some("unknown or duplicate"),
        };
        if let Some(reason) = reason {
            invalid.push(json!({"leaf":r["leaf"], "reason":reason}));
            android_bad |= known.is_none_or(|id| !id.starts_with("T077."));
            ios_bad |= known.is_none_or(|id| id.starts_with("T077."));
        } else if let Some(id) = known {
            valid.insert(id);
            reviewers.insert(r["reviewer"].as_str().unwrap());
        }
    }
    let (ios, android): (Vec<_>, Vec<_>) = m
        .leaves
        .iter()
        .filter(|id| !m.checked.contains(*id) || !valid.contains(id.as_str()))
        .partition(|id| id.starts_with("T077."));
    Ok(json!({
        "candidate_sha":sha, "parents":78, "leaves":m.leaves.len(),"checked":m.checked.len(),
        "exact_evidence":valid.len(),"reviewers":reviewers,"invalid":invalid,
        "android_missing":android,"ios_missing":ios,
        "android_evidence_complete":android.is_empty() && !android_bad,
        "ios_evidence_complete":ios.is_empty() && !ios_bad,"release_authorized":false,
        "note":"Human independent review, signing, physical device and release approval still required. Optional rejections require documented review, not fake PASS."
    }))
}
pub fn run(a: Inputs) -> Result<u8> {
    if !valid_hex(&a.sha, 40) {
        return Err("invalid candidate SHA".into());
    }
    let records = match a.records {
        Some(path) => serde_json::from_reader(File::open(path)?)?,
        None => Vec::new(),
    };
    let report = reconcile(&a.root, &a.sha, records)?;
    fs::write(a.out, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "Android missing: {}, iOS missing: {}",
        report["android_missing"].as_array().unwrap().len(),
        report["ios_missing"].as_array().unwrap().len()
    );
    Ok(if report["android_evidence_complete"] == true {
        0
    } else {
        2
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MATRIX: &str =
        include_str!("../../../../../specs/073-native-mobile-platform/execution-matrix.md");
    #[test]
    fn duplicate_matrix_or_invalid_records() {
        assert!(matrix(&format!("{MATRIX}\n- [ ] T001.1 duplicate")).is_err());
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("execution-matrix.md"), MATRIX).unwrap();
        let wrong = json!({"leaf":"T001.1","candidate_sha":"wrong","status":"PASS"});
        let r = reconcile(
            tmp.path(),
            "sha",
            vec![wrong.clone(), wrong, Value::Null, json!({"leaf":[]})],
        )
        .unwrap();
        assert_eq!(r["android_missing"].as_array().unwrap().len(), 235);
        assert_eq!(r["ios_missing"].as_array().unwrap().len(), 3);
        assert_eq!(r["invalid"].as_array().unwrap().len(), 4);
        assert_eq!(r["invalid"][1]["reason"], "unknown or duplicate");
        assert_eq!(r["release_authorized"], false);
    }
    #[test]
    fn android_evidence_independent_from_ios() {
        let tmp = tempfile::tempdir().unwrap();
        let text = MATRIX.replace("- [ ] T", "- [x] T");
        fs::write(tmp.path().join("execution-matrix.md"), &text).unwrap();
        fs::write(tmp.path().join("artifact"), b"example").unwrap();
        let mut record = json!({"candidate_sha":"sha","status":"PASS","artifact":"artifact",
            "artifact_sha256":format!("{:x}",Sha256::digest(b"example"))});
        for field in [
            "fr",
            "sc",
            "gate",
            "command",
            "expected",
            "actual",
            "reviewer",
            "limitations",
            "toolchain",
        ] {
            record[field] = json!("fixture");
        }
        let mut records = Vec::new();
        for leaf in matrix(&text).unwrap().leaves {
            if leaf.starts_with("T077.") {
                continue;
            }
            record["leaf"] = json!(leaf);
            records.push(record.clone());
        }
        records.push(json!({"leaf":"T077.1","status":"FAIL"}));
        let r = reconcile(tmp.path(), "sha", records.clone()).unwrap();
        assert_eq!(r["android_evidence_complete"], true);
        assert_eq!(r["ios_evidence_complete"], false);
        assert_eq!(r["release_authorized"], false);
        fs::write(tmp.path().join("artifact"), b"changed").unwrap();
        let r = reconcile(tmp.path(), "sha", records).unwrap();
        assert_eq!(r["android_evidence_complete"], false);
        assert_eq!(r["invalid"][0]["reason"], "artifact checksum mismatch");
    }
}
