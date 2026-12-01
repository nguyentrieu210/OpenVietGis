use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn invoke(root: &Path, row: &Value, args: &[&str]) -> (bool, String, String) {
    fs::write(
        root.join("tests/fixtures/legacy-qgis/evidence/manifest.json"),
        json!({"rows":[row]}).to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_qgis-parity"))
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn inventory_and_acceptance_have_distinct_exit_conditions() {
    let root = std::env::temp_dir().join(format!("ovg-qgis-parity-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let spec = root.join("tests/fixtures/legacy-qgis");
    fs::create_dir_all(spec.join("evidence")).unwrap();
    fs::write(spec.join("feature-matrix.md"), "| MAP-01 | map |\n").unwrap();
    fs::write(spec.join("tasks.md"), "- T001 [US1] [MAP-01]\n").unwrap();
    let mut row = json!({"id":"MAP-01","task":"T001","candidate_paths":["tests"],"status":"partial","blocker":"pending fixture"});
    let (ok, stdout, _) = invoke(&root, &row, &["check", "--inventory-only"]);
    assert!(ok);
    assert_eq!(stdout.trim(), "Inventory: 1 rows; 1 not accepted");
    let (ok, _, error) = invoke(&root, &row, &["check"]);
    assert!(!ok);
    assert_eq!(error.trim(), "BLOCKED: MAP-01");
    row["candidate_paths"] = json!([".."]);
    assert!(invoke(&root, &row, &["check", "--inventory-only"])
        .2
        .contains("out-of-scope"));
    row["candidate_paths"] = json!(["tests"]);
    row["blocker"] = Value::Null;
    assert!(invoke(&root, &row, &["check"])
        .2
        .contains("missing blocker"));
    row["status"] = json!("verified");
    assert!(invoke(&root, &row, &["check"])
        .2
        .contains("incomplete acceptance"));
    for k in [
        "candidate_commit",
        "qgis_version",
        "fixture_sha256",
        "expected",
        "actual",
        "reviewer",
    ] {
        row[k] = json!("fixture");
    }
    row["steps"] = json!(["open map"]);
    row["test_ids"] = json!(["map-test"]);
    row["paired_screenshots"] = json!(["qgis.png", "ovg.png"]);
    row["metrics"] = json!({"clicks":2});
    let (ok, stdout, _) = invoke(&root, &row, &["check"]);
    assert!(ok);
    assert_eq!(stdout.trim(), "Inventory: 1 rows; 0 not accepted");
    row["id"] = json!("MAP-02");
    assert!(invoke(&root, &row, &["check"])
        .2
        .contains("coverage mismatch"));
    fs::remove_dir_all(root).unwrap();
}
