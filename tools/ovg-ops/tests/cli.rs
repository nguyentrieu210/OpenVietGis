//! Black-box checks of the `ovg-ops` binary: stdout, exit codes and artifact bytes that
//! the Python scripts it replaces produced. UNVERIFIED: written without being run.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn ops(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ovg-ops"))
        .args(args)
        .output()
        .expect("run ovg-ops")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ovg-ops-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, text).expect("write");
}

#[test]
fn qualify_writes_python_shaped_json_and_rejects_bad_input() {
    let dir = scratch("qualify");
    let out = dir.join("q.json");
    let started = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 5)
    .to_string();
    let result = ops(&[
        "release-qualify",
        "--role",
        "api",
        "--source-sha",
        SHA,
        "--digest",
        &digest(1),
        "--started",
        &started,
        "--run-id",
        "123456789",
        "--attempt",
        "1",
        "--output",
        out.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.starts_with(
        "{\n  \"schema\": 1,\n  \"phase\": \"build_publish\",\n  \"role\": \"api\",\n"
    ));
    assert!(text.ends_with("  \"release_approval\": false\n}\n"));

    let bad = ops(&[
        "release-qualify",
        "--role",
        "nope",
        "--source-sha",
        SHA,
        "--digest",
        &digest(1),
        "--started",
        &started,
        "--run-id",
        "1",
        "--attempt",
        "1",
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(bad.status.code(), Some(1));
    let _ = fs::remove_dir_all(dir);
}

fn receipt(repository: &str, role: &str, n: u8) -> String {
    format!(
        "{{\n  \"ref\": \"ghcr.io/{repository}-{role}@{}\",\n  \"source_sha\": \"{SHA}\"\n}}",
        digest(n)
    )
}

#[test]
fn assemble_emits_manifest_and_combined_qualification() {
    let dir = scratch("assemble");
    let receipts = dir.join("receipts");
    for (role, n) in [("api", 1u8), ("web", 2), ("migrate", 3), ("postgres", 4)] {
        let folder = receipts.join(format!("receipt-{role}"));
        write(
            &folder.join("receipt.json"),
            &receipt("owner/repo", role, n),
        );
        let record = format!(
            "{{\n  \"schema\": 1,\n  \"phase\": \"build_publish\",\n  \"role\": \"{role}\",\n  \"source_sha\": \"{SHA}\",\n  \"image_digest\": \"{}\",\n  \"started_unix\": 100,\n  \"completed_unix\": 160,\n  \"duration_seconds\": 60,\n  \"run_id\": \"42\",\n  \"attempt\": 1,\n  \"method\": \"Wall time around the single BuildKit build-and-publish action; includes attestations.\",\n  \"release_approval\": false\n}}",
            digest(n)
        );
        write(&folder.join("qualification.json"), &record);
    }
    let manifest = dir.join("release-images.json");
    let qualification = dir.join("release-qualification.json");
    let result = ops(&[
        "release-assemble",
        "--receipts-dir",
        receipts.to_str().unwrap(),
        "--source-sha",
        SHA,
        "--repository",
        "Owner/Repo",
        "--run-id",
        "42",
        "--attempt",
        "1",
        "--manifest-out",
        manifest.to_str().unwrap(),
        "--qualification-out",
        qualification.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest_text = fs::read_to_string(&manifest).unwrap();
    assert!(manifest_text.starts_with(&format!(
        "{{\n  \"schema\": 1,\n  \"source_sha\": \"{SHA}\",\n  \"repository\": \"owner/repo\",\n  \"platform\": \"linux/amd64\",\n  \"images\": {{\n    \"api\": {{\n      \"ref\": \"ghcr.io/owner/repo-api@{}\"",
        digest(1)
    )));
    assert!(manifest_text.ends_with("}\n"));
    assert!(fs::read_to_string(&qualification)
        .unwrap()
        .contains("\"release_approval\": false\n}\n"));

    // The assembled manifest drives the compose override and refs.
    let compose = ops(&[
        "image-manifest",
        manifest.to_str().unwrap(),
        "--repository",
        "owner/repo",
        "--candidate",
        SHA,
    ]);
    assert!(compose.status.success());
    let compose_text = String::from_utf8_lossy(&compose.stdout).into_owned();
    assert!(compose_text.starts_with("# Generated digest-only candidate; not release approval.\nservices:\n  api:\n    build: !reset null\n"));
    let wrong = ops(&[
        "image-manifest",
        manifest.to_str().unwrap(),
        "--repository",
        "other/repo",
        "--candidate",
        SHA,
    ]);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&wrong.stderr).starts_with("Invalid image receipt:"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn docs_gate_reports_each_missing_item_and_fails() {
    let dir = scratch("docs");
    let result = ops(&["check-docs", "--root", dir.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    assert!(stdout
        .contains("DOCUMENTATION ISSUE: Missing required documentation: docs/architecture.md"));
    assert!(stdout.contains("DOCUMENTATION ISSUE: Missing README.md"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scope_gate_flags_forbidden_marker_and_accepts_clean_tree() {
    let dir = scratch("scope");
    write(&dir.join("apps/api/ok.ts"), "export const a = 1;\n");
    let clean = ops(&["check-scope", "--root", dir.to_str().unwrap()]);
    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&clean.stdout),
        "Accepted runtime scope and MapEngine boundary: OK\n"
    );
    write(
        &dir.join("apps/api/bad.ts"),
        "import m from 'maplibre-gl';\n",
    );
    let bad = ops(&["check-scope", "--root", dir.to_str().unwrap()]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stdout).contains(
        "SCOPE VIOLATION: apps/api/bad.ts imports renderer APIs outside an accepted renderer owner"
    ));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn architecture_gate_flags_domain_framework_import() {
    let dir = scratch("arch");
    write(
        &dir.join("apps/api/openvietgis_api/domains/ops/x.py"),
        "import fastapi\n",
    );
    let result = ops(&["check-architecture", "--root", dir.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stdout)
        .contains("ARCHITECTURE VIOLATION: apps/api/openvietgis_api/domains/ops/x.py:1 domain imports framework fastapi"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn secret_scan_rejects_unapproved_paths_without_echoing_them() {
    let dir = scratch("secrets");
    write(&dir.join("elsewhere/leak.txt"), "token=abcdefgh1234\n");
    let rejected = ops(&[
        "check-secret-surfaces",
        "--root",
        dir.to_str().unwrap(),
        "elsewhere/leak.txt",
    ]);
    assert_eq!(rejected.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&rejected.stdout).into_owned();
    assert_eq!(
        stdout,
        "SECRET SCAN ERROR: artifact #1 rejected or unreadable\n"
    );

    write(
        &dir.join("test-results/leak.txt"),
        "line one\ntoken=abcdefgh1234\n",
    );
    let leaked = ops(&[
        "check-secret-surfaces",
        "--root",
        dir.to_str().unwrap(),
        "test-results/leak.txt",
    ]);
    assert_eq!(leaked.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&leaked.stdout),
        "SECRET SURFACE VIOLATION: artifact #1, line 2, category secret-field\n"
    );
    write(&dir.join("test-results/clean.txt"), "nothing here\n");
    let clean = ops(&[
        "check-secret-surfaces",
        "--root",
        dir.to_str().unwrap(),
        "test-results/clean.txt",
    ]);
    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&clean.stdout),
        "Secret surface scan: 1 explicitly selected text artifact(s) clean\n"
    );
    let usage = ops(&["check-secret-surfaces"]);
    assert_eq!(usage.status.code(), Some(2));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn release_gate_blocks_uncertified_candidate() {
    let result = ops(&["check-release-gate", "--candidate", SHA]);
    assert_eq!(result.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    assert!(stdout.starts_with(&format!("Release preflight \u{2014} candidate {SHA}\n")));
    assert!(
        stdout.contains("RELEASE BLOCKED: No accepted deployment profile; readiness is withheld.")
    );
}

#[test]
fn unknown_command_is_a_usage_error() {
    assert_eq!(ops(&["nope"]).status.code(), Some(2));
    assert_eq!(ops(&[]).status.code(), Some(2));
}
