//! Port of tools/tests/test_secret_surfaces.py. `scan_text`/`scan_artifact` are exercised
//! directly by compiling the binary's own `secrets.rs` into this test crate (the crate has
//! no library target); the CLI cases run the real `ovg-ops check-secret-surfaces` binary.
//! UNVERIFIED: written without being compiled or run.
//!
//! shortcut: path-included modules also re-run their in-crate unit tests here; switch to
//! a `lib` target for ovg-ops if more tests need internals.

#![allow(dead_code, unused_imports)]

#[path = "../src/fsutil.rs"]
mod fsutil;
#[path = "../src/secrets.rs"]
mod secrets;
mod support;

use secrets::{scan_artifact, scan_text, Finding};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use support::{err, ops, out, scratch, write};

// Deliberately synthetic values, never real credentials or fixture passwords.
const CANARY: &str = "test-canary-unique-not-valid-auth";

fn session() -> String {
    format!("ovgs_{}.s_{}-", "a".repeat(32), "A".repeat(42))
}

fn invitation() -> String {
    format!("inv_{}-", "B".repeat(42))
}

fn jwt() -> String {
    format!("eyJsynthetic.{}.{}-", "C".repeat(12), "D".repeat(11))
}

fn field(key: &str) -> String {
    format!("{{\"{key}\":\"{CANARY}\"}}")
}

fn categories(sample: &str) -> BTreeSet<&'static str> {
    scan_text(sample, &[])
        .expect("scan")
        .into_iter()
        .map(|finding| finding.category)
        .collect()
}

#[test]
fn detects_synthetic_credential_shapes() {
    let session = session();
    let invitation = invitation();
    let raw_session = session.split('.').nth(1).unwrap().to_owned();
    let cases: Vec<(String, &str)> = vec![
        (format!("session {session}"), "application-session"),
        (format!("raw {raw_session}"), "raw-session-secret"),
        (format!("invite {invitation}"), "invitation-secret"),
        (
            format!("E       assert '{invitation}' not in raw_metadata"),
            "invitation-secret",
        ),
        (
            format!("E       +  where {session} = cookie_value"),
            "application-session",
        ),
        (format!("provider {}", jwt()), "provider-jwt"),
        (
            format!("service ovgsvc{}_{}", "a".repeat(32), "Z".repeat(43)),
            "service-credential",
        ),
        (
            format!("Authorization: Bearer {CANARY}"),
            "authorization-credential",
        ),
        (
            "Authorization: Basic c3ludGhldGljOnRlc3Q=".to_owned(),
            "authorization-credential",
        ),
        (
            format!("{{\"name\":\"authorization\",\"value\":\"Bearer {CANARY}\"}}"),
            "authorization-header-array",
        ),
        (field("access_token"), "secret-field"),
        (field("refresh_token"), "secret-field"),
        (field("client_secret"), "secret-field"),
        (field("code_verifier"), "secret-field"),
        (field("csrf_token"), "secret-field"),
        (field("token"), "secret-field"),
        (
            format!("Set-Cookie: ovg_oidc_state={CANARY}; HttpOnly"),
            "secret-cookie",
        ),
        (format!("Cookie: AUTH_SESSION_ID={CANARY}"), "secret-cookie"),
        (
            format!("{{\"name\":\"x-openvietgis-csrf\",\"value\":\"{CANARY}\"}}"),
            "secret-header-array",
        ),
        (
            format!("GET /api/v1/auth/callback/keycloak?code={CANARY}"),
            "oidc-query-credential",
        ),
        (
            format!("Location: /callback?foo=1&amp;state={CANARY}"),
            "oidc-query-credential",
        ),
        (
            // json.dumps({"message": json.dumps({"refresh_token": CANARY})})
            format!("{{\"message\": \"{{\\\"refresh_token\\\": \\\"{CANARY}\\\"}}\"}}"),
            "secret-field",
        ),
    ];
    for (sample, expected) in cases {
        assert!(
            categories(&sample).contains(expected),
            "{expected} not found in {sample:?}"
        );
    }
}

#[test]
fn exact_canaries_are_found_without_key_names() {
    let findings = scan_text(&format!("first line\nmessage = {CANARY}"), &[CANARY]).unwrap();
    assert_eq!(
        findings,
        vec![Finding {
            line: 2,
            category: "synthetic-canary"
        }]
    );
    assert!(!format!("{findings:?}").contains(CANARY));
}

#[test]
fn does_not_flag_hashes_safe_prefixes_or_redacted_values() {
    let sample = format!(
        "{{\"token_hash\":\"{}\", \"token_prefix\":\"inv_12345678\", \
\"provider_subject\":\"synthetic-subject\", \"secret\":\"[REDACTED]\", \
\"id_token\":\"redacted\", \"password_redacted\": true}}\n\
location: /auth?code_challenge=synthetic-public-challenge\n\
set-cookie: ovg_session=; Path=/; HttpOnly\n\
{{\"name\":\"x-openvietgis-csrf\",\"value\":\"[REDACTED]\"}}\n",
        "a".repeat(64)
    );
    assert_eq!(scan_text(&sample, &[]).unwrap(), Vec::<Finding>::new());
}

fn artifact(root: &Path, relative: &str, content: impl AsRef<[u8]>) -> PathBuf {
    let path = root.join(relative);
    write(&path, content);
    path
}

fn cli(root: &Path, artifacts: &[&str]) -> std::process::Output {
    let mut args = vec!["check-secret-surfaces", "--root", root.to_str().unwrap()];
    args.extend_from_slice(artifacts);
    ops(&args)
}

#[test]
fn cli_scans_only_selected_artifacts_and_never_prints_value_or_path() {
    let dir = scratch("secrets-selected");
    let selected = format!("test-results/{CANARY}.log");
    artifact(
        &dir,
        &selected,
        format!("1\nAuthorization: Bearer {CANARY}\n"),
    );
    artifact(
        &dir,
        "test-results/not-selected.log",
        format!("secret={CANARY}"),
    );
    let result = cli(&dir, &[selected.as_str()]);
    assert_eq!(result.status.code(), Some(1));
    let (stdout, stderr) = (out(&result), err(&result));
    assert!(stdout.contains("artifact #1, line 2"), "{stdout}");
    assert!(stdout.contains("authorization-credential"), "{stdout}");
    assert!(!stdout.contains(&selected));
    assert!(!format!("{stdout}{stderr}").contains(CANARY));
}

#[test]
fn clean_explicit_artifact_does_not_scan_unrelated_data() {
    let dir = scratch("secrets-clean");
    artifact(&dir, "test-results/clean.log", "synthetic job succeeded\n");
    artifact(&dir, ".env", format!("secret={CANARY}"));
    artifact(
        &dir,
        "test-results/not-selected.log",
        format!("secret={CANARY}"),
    );
    let result = cli(&dir, &["test-results/clean.log"]);
    assert_eq!(result.status.code(), Some(0));
    assert!(out(&result).contains("1 explicitly selected text artifact(s) clean"));
}

#[test]
fn rejects_unapproved_or_missing_paths() {
    let dir = scratch("secrets-rejected");
    // Create the ones that can exist so the rejection is about the path rules, not absence.
    for existing in [
        ".env",
        "private.log",
        "test-results/.env.log",
        "dist/toolchains/fixture.log",
        "test-results/not-supported.zip",
    ] {
        artifact(&dir, existing, "x");
    }
    for relative in [
        ".env",
        "private.log",
        "test-results/.env.log",
        "test-results/../private.log",
        "dist/toolchains/fixture.log",
        "test-results/not-supported.zip",
        "test-results/missing.txt",
        "test-results/fixture.log:stream.log",
    ] {
        assert!(scan_artifact(&dir, relative).is_err(), "{relative}");
    }
}

#[test]
fn rejects_absolute_path_even_if_it_points_inside_approved_root() {
    let dir = scratch("secrets-absolute");
    let path = artifact(&dir, "test-results/clean.txt", "");
    assert!(scan_artifact(&dir, path.to_str().unwrap()).is_err());
}

fn try_symlink(source: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(source, link).is_ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (source, link);
        false
    }
}

#[test]
fn rejects_link_into_private_tree() {
    let dir = scratch("secrets-link");
    let source = artifact(&dir, "private.txt", format!("secret={CANARY}"));
    let link = dir.join("test-results").join("linked.txt");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    if !try_symlink(&source, &link) {
        eprintln!("host does not allow creation of test-only symlinks; skipped");
        return;
    }
    assert!(scan_artifact(&dir, "test-results/linked.txt").is_err());
}

#[test]
fn rejects_unreadable_text_encoding() {
    for raw in [&b"\xff\xff"[..], &b"a\x00b"[..]] {
        let dir = scratch("secrets-encoding");
        artifact(&dir, "playwright-report/result.txt", raw);
        let result = cli(&dir, &["playwright-report/result.txt"]);
        assert_eq!(result.status.code(), Some(1));
        assert!(out(&result).contains("rejected or unreadable"));
    }
}

/// Python monkeypatched `Path.open` to raise. Here the read error is real: a directory
/// named like an artifact (every platform) and, on unix, a file with no read permission.
#[test]
fn read_error_is_fail_closed_and_never_echoes_exception() {
    let dir = scratch("secrets-read-error");
    fs::create_dir_all(dir.join("dist/security-evidence/api.log")).unwrap();
    let result = cli(&dir, &["dist/security-evidence/api.log"]);
    assert_eq!(result.status.code(), Some(1));
    let combined = format!("{}{}", out(&result), err(&result));
    assert!(combined.contains("rejected or unreadable"));
    assert!(!combined.contains(CANARY));
}

#[cfg(unix)]
#[test]
fn permission_denied_file_is_fail_closed_and_never_echoes_exception() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("secrets-denied");
    let path = artifact(
        &dir,
        "dist/security-evidence/denied.log",
        format!("secret={CANARY}"),
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&path).is_ok() {
        // Running as a user that ignores permission bits; nothing to assert.
        return;
    }
    let result = cli(&dir, &["dist/security-evidence/denied.log"]);
    assert_eq!(result.status.code(), Some(1));
    let combined = format!("{}{}", out(&result), err(&result));
    assert!(combined.contains("rejected or unreadable"));
    assert!(!combined.contains(CANARY));
}

#[test]
fn cli_rejects_empty_or_invalid_args_without_echo() {
    let flag = format!("--{CANARY}");
    let result = ops(&["check-secret-surfaces", &flag]);
    assert_eq!(result.status.code(), Some(2));
    assert!(!format!("{}{}", out(&result), err(&result)).contains(CANARY));
    assert_eq!(ops(&["check-secret-surfaces"]).status.code(), Some(2));
}
