//! Port of tools/tests/test_ci_focus.py against the `ovg-ops ci-focus` binary, driven the
//! way CI drives it: a throw-away git repository, `HEAD`/`BEFORE` revisions and a
//! `GITHUB_OUTPUT` file. UNVERIFIED: written without being compiled or run.
//!
//! Already covered in-crate (tools/ovg-ops/src/ci_focus.rs tests), not repeated here:
//! test_reverse_workspace_dependencies -> `reverse_dependencies_are_included`
//! (including the `affected_rust_packages(["missing"]) == []` case).

mod support;

use std::collections::BTreeSet;
use std::path::Path;
use support::{git, ops_in, scratch, write};

const ALL: [&str; 5] = ["rust", "web", "python", "mcp", "parity"];

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// New git repo with one base commit (plus `base_files`), then a second commit that adds
/// `changed`. Returns (repo, base sha, head sha).
fn repo_with_change(
    name: &str,
    base_files: &[(&str, &str)],
    changed: &[&str],
) -> (std::path::PathBuf, String, String) {
    let dir = scratch(name);
    git(&dir, &["init", "-q"]);
    write(&dir.join(".keep"), "base\n");
    for (path, content) in base_files {
        write(&dir.join(path), content);
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    let before = git(&dir, &["rev-parse", "HEAD"]);
    for path in changed {
        write(&dir.join(path), "changed\n");
    }
    git(&dir, &["add", "-A"]);
    git(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "head"],
    );
    let head = git(&dir, &["rev-parse", "HEAD"]);
    (dir, before, head)
}

/// Scopes `ovg-ops ci-focus` selects for a change touching exactly `changed`.
fn focus(changed: &[&str]) -> BTreeSet<String> {
    let (dir, before, head) = repo_with_change("focus", &[], changed);
    let output_file = dir.join("github-output.txt");
    let result = ops_in(
        Some(&dir),
        &[
            ("HEAD", head.as_str()),
            ("BEFORE", before.as_str()),
            ("GITHUB_OUTPUT", output_file.to_str().unwrap()),
        ],
        &["ci-focus"],
    );
    assert!(
        result.status.success(),
        "{}",
        support::err(&result)
    );
    let text = std::fs::read_to_string(&output_file).expect("GITHUB_OUTPUT written");
    let lines: Vec<&str> = text.lines().collect();
    // One line per scope, in the fixed order the workflows read.
    let expected_keys: Vec<String> = ALL.iter().map(|s| format!("{s}=")).collect();
    assert_eq!(lines.len(), ALL.len(), "{text}");
    for (line, key) in lines.iter().zip(&expected_keys) {
        assert!(line.starts_with(key), "{text}");
    }
    let selected = lines
        .iter()
        .filter_map(|line| line.strip_suffix("=true"))
        .map(str::to_owned)
        .collect();
    let _ = std::fs::remove_dir_all(dir);
    selected
}

#[test]
fn single_module() {
    assert_eq!(focus(&["crates/ovg-core/src/lib.rs"]), set(&["rust"]));
    assert_eq!(focus(&["apps/web-next/src/main.tsx"]), set(&["web"]));
    assert_eq!(focus(&["apps/mcp-rust/src/main.rs"]), set(&["mcp"]));
}

#[test]
fn parity_and_web_contract_scopes() {
    assert_eq!(
        focus(&["fixtures/qgis-parity/compare_processing.py"]),
        set(&["parity"])
    );
    assert_eq!(focus(&["tests/e17/contract.mjs"]), set(&["web"]));
    assert_eq!(focus(&["fixtures/qgis-parity/generate.py"]), set(&ALL));
}

#[test]
fn cross_cutting() {
    assert_eq!(focus(&["Cargo.lock"]), set(&ALL));
    assert_eq!(focus(&["apps/mobile/pubspec.yaml"]), set(&ALL));
    // `classify([])`: an empty diff fails broad.
    assert_eq!(focus(&[]), set(&ALL));
}

#[test]
fn mixed_and_docs() {
    assert_eq!(
        focus(&["apps/api/x.py", "apps/web-next/x.ts", "docs/x.md"]),
        set(&["python", "web"])
    );
    assert_eq!(focus(&["docs/x.md"]), set(&[]));
}

#[test]
fn unwritable_output_and_extra_arguments_fail() {
    let dir = scratch("focus-usage");
    let missing_parent = dir.join("no-such-dir").join("out.txt");
    let unwritable = ops_in(
        Some(&dir),
        &[("GITHUB_OUTPUT", missing_parent.to_str().unwrap())],
        &["ci-focus"],
    );
    assert_eq!(unwritable.status.code(), Some(1));
    let extra = ops_in(Some(&dir), &[], &["ci-focus", "--nope"]);
    assert_eq!(extra.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

// test_direct_rust_packages_and_shared_fallback: `rust_packages` is private to the binary,
// so it is observed through `ci-focus --rust-check` with a recording stand-in for `cargo`
// placed first on PATH. Unix only (shell-script stand-in).
#[cfg(unix)]
mod rust_check {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const METADATA: &str = r#"{"workspace_members":["example 0.1.0"],"packages":[{"id":"example 0.1.0","name":"example","dependencies":[]}]}"#;

    /// Cargo invocations (one line each) that `--rust-check` makes for the given change.
    fn cargo_calls(changed: &[&str]) -> Vec<String> {
        let (dir, before, head) = repo_with_change(
            "rustcheck",
            &[(
                "crates/example/Cargo.toml",
                "[package]\nname = \"example\"\n",
            )],
            changed,
        );
        let bin = dir.join("fake-bin");
        let log = dir.join("cargo.log");
        let meta = dir.join("metadata.json");
        write(&meta, METADATA);
        let script = bin.join("cargo");
        write(
            &script,
            "#!/bin/sh\necho \"$@\" >> \"$CARGO_LOG\"\nif [ \"$1\" = metadata ]; then cat \"$CARGO_META\"; fi\n",
        );
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let result = ops_in(
            Some(&dir),
            &[
                ("HEAD", head.as_str()),
                ("BEFORE", before.as_str()),
                ("PATH", path.as_str()),
                ("CARGO_LOG", log.to_str().unwrap()),
                ("CARGO_META", meta.to_str().unwrap()),
            ],
            &["ci-focus", "--rust-check"],
        );
        assert!(result.status.success(), "{}", support::err(&result));
        let calls = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        let _ = std::fs::remove_dir_all(Path::new(&dir));
        calls
    }

    #[test]
    fn direct_package_is_tested_alone() {
        assert_eq!(
            cargo_calls(&["crates/example/src/lib.rs"]),
            vec![
                "metadata --locked --format-version 1 --no-deps",
                "test --locked -p example"
            ]
        );
    }

    #[test]
    fn shared_file_falls_back_to_workspace_check() {
        assert_eq!(
            cargo_calls(&["crates/example/src/lib.rs", "Cargo.lock"]),
            vec!["check --locked --workspace"]
        );
    }

    #[test]
    fn path_without_a_crate_manifest_falls_back_to_workspace_check() {
        assert_eq!(
            cargo_calls(&["crates/deleted/src/lib.rs"]),
            vec!["check --locked --workspace"]
        );
    }
}
