//! Native `tools/ci_focus.py`: conservative changed-path classification for non-release
//! development checks, and the targeted `cargo` selection behind `--rust-check`.
//! Workflow triggers and policies are untouched; this only reproduces the selection.
//! UNVERIFIED until built and compared with the Python classifier.

use ovg_pyjson::{self as pyjson, J};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub const SCOPES: [&str; 5] = ["rust", "web", "python", "mcp", "parity"];
const ROOT_DOCS: [&str; 5] = [
    "README.md",
    "ROADMAP.md",
    "CLAUDE.md",
    "AGENTS.md",
    "LICENSE",
];
const PARITY_FILES: [&str; 2] = [
    "fixtures/qgis-parity/compare_processing.py",
    "fixtures/qgis-parity/test_compare_processing.py",
];

pub fn classify(paths: &[String]) -> BTreeSet<&'static str> {
    if paths.is_empty() {
        return SCOPES.iter().copied().collect();
    }
    let mut scopes = BTreeSet::new();
    for path in paths {
        let path = path.as_str();
        if path.starts_with("docs/") || path.starts_with("specs/") || ROOT_DOCS.contains(&path) {
            continue;
        }
        if PARITY_FILES.contains(&path) {
            scopes.insert("parity");
        } else if path.starts_with("tests/e17/") {
            scopes.insert("web");
        } else if path.starts_with("apps/mcp-rust/") || path.starts_with("apps/mcp/") {
            // apps/mcp/ now holds only deploy docs/smoke scripts for the Rust MCP server.
            scopes.insert("mcp");
        } else if path.starts_with("crates/") || path.starts_with("apps/api-rust/") {
            scopes.insert("rust");
        } else if path.starts_with("apps/web-next/") || path.starts_with("packages/") {
            scopes.insert("web");
        } else if path.starts_with("apps/api/") {
            scopes.insert("python");
        } else {
            // Shared manifests, module changes, infrastructure, CI and new application
            // families are unknown/cross-cutting: fail broad.
            scopes.extend(SCOPES);
        }
    }
    scopes
}

fn changed_paths() -> Vec<String> {
    let head = std::env::var("HEAD").unwrap_or_default();
    let before = std::env::var("BEFORE")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("BASE").ok().filter(|value| !value.is_empty()))
        .unwrap_or_default();
    if head.is_empty() || before.is_empty() {
        return Vec::new();
    }
    let output = Command::new("git")
        .args([
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            before.as_str(),
            head.as_str(),
        ])
        .output();
    match output {
        Ok(output) if output.status.success() && !output.stdout.is_empty() => {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.trim_end_matches('\0')
                .split('\0')
                .map(str::to_owned)
                .collect()
        }
        _ => Vec::new(),
    }
}

/// `[package] name` of a Cargo manifest, read without a TOML dependency.
fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for raw in manifest.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "name" {
            continue;
        }
        let value = value.trim();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let inner = &value[1..];
        let end = inner.find(quote)?;
        let name = &inner[..end];
        return (!name.is_empty()).then(|| name.to_owned());
    }
    None
}

/// Direct workspace packages for the changed paths; empty means a conservative workspace check.
pub fn rust_packages(paths: &[String], root: &Path) -> Vec<String> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut names = BTreeSet::new();
    for path in paths {
        let path = path.as_str();
        let skipped = [
            "docs/",
            "specs/",
            "apps/web-next/",
            "apps/mcp-rust/",
            "tests/e17/",
        ]
        .iter()
        .any(|prefix| path.starts_with(prefix))
            || PARITY_FILES.contains(&path)
            || ROOT_DOCS.contains(&path);
        if skipped {
            continue;
        }
        if !(path.starts_with("crates/") || path.starts_with("apps/api-rust/")) {
            return Vec::new();
        }
        let mut directory = Path::new(path).parent();
        let mut found = false;
        while let Some(current) = directory {
            if current.as_os_str().is_empty() {
                return Vec::new();
            }
            let manifest = root.join(current).join("Cargo.toml");
            if manifest.is_file() {
                match fs::read_to_string(&manifest)
                    .ok()
                    .as_deref()
                    .and_then(package_name)
                {
                    Some(name) => {
                        names.insert(name);
                        found = true;
                        break;
                    }
                    None => return Vec::new(),
                }
            }
            directory = current.parent();
        }
        if !found {
            return Vec::new();
        }
    }
    names.into_iter().collect()
}

/// Reverse transitive workspace dependencies, including build/dev dependencies.
pub fn affected_rust_packages(packages: &[String], metadata: &J) -> Vec<String> {
    let members: Vec<&J> = match (metadata.get("workspace_members"), metadata.get("packages")) {
        (Some(J::Arr(ids)), Some(J::Arr(all))) => all
            .iter()
            .filter(|package| {
                package
                    .get("id")
                    .and_then(J::as_str)
                    .is_some_and(|id| ids.iter().any(|member| member.as_str() == Some(id)))
            })
            .collect(),
        _ => return Vec::new(),
    };
    let names: BTreeSet<&str> = members
        .iter()
        .filter_map(|p| p.get("name").and_then(J::as_str))
        .collect();
    if packages.is_empty() || !packages.iter().all(|name| names.contains(name.as_str())) {
        return Vec::new();
    }
    let mut affected: BTreeSet<String> = packages.iter().cloned().collect();
    loop {
        let before = affected.len();
        for package in &members {
            let Some(name) = package.get("name").and_then(J::as_str) else {
                continue;
            };
            let depends = package
                .get("dependencies")
                .and_then(J::as_array)
                .is_some_and(|deps| {
                    deps.iter().any(|dep| {
                        dep.get("path").is_some_and(J::truthy)
                            && dep
                                .get("name")
                                .and_then(J::as_str)
                                .is_some_and(|d| affected.contains(d))
                    })
                });
            if depends {
                affected.insert(name.to_owned());
            }
        }
        if affected.len() == before {
            return affected.into_iter().collect();
        }
    }
}

fn run_cargo(arguments: &[String]) -> Result<(), String> {
    let status = Command::new("cargo")
        .args(arguments)
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed", arguments.join(" ")))
    }
}

fn rust_check() -> Result<(), String> {
    let paths = changed_paths();
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut packages = rust_packages(&paths, &root);
    if !packages.is_empty() {
        let output = Command::new("cargo")
            .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
            .output()
            .map_err(|error| format!("cargo metadata: {error}"))?;
        if !output.status.success() {
            return Err("cargo metadata failed".to_owned());
        }
        let metadata = pyjson::parse(&String::from_utf8_lossy(&output.stdout))?;
        packages = affected_rust_packages(&packages, &metadata);
    }
    if packages.is_empty() {
        return run_cargo(&[
            "check".to_owned(),
            "--locked".to_owned(),
            "--workspace".to_owned(),
        ]);
    }
    // Reverse dependencies included; real parity remains a full gate.
    let mut command = vec!["test".to_owned(), "--locked".to_owned()];
    for package in packages {
        command.push("-p".to_owned());
        command.push(package);
    }
    run_cargo(&command)
}

pub fn run(argv: &[String]) -> i32 {
    if argv.len() == 1 && argv[0] == "--rust-check" {
        return match rust_check() {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        };
    }
    if !argv.is_empty() {
        eprintln!("Usage: ovg-ops ci-focus [--rust-check]");
        return 1;
    }
    let scopes = classify(&changed_paths());
    let Ok(target) = std::env::var("GITHUB_OUTPUT") else {
        eprintln!("GITHUB_OUTPUT is not set");
        return 1;
    };
    let write = || -> std::io::Result<()> {
        let mut stream = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&target)?;
        for scope in SCOPES {
            writeln!(stream, "{scope}={}", scopes.contains(scope))?;
        }
        Ok(())
    };
    match write() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cannot write GITHUB_OUTPUT: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn empty_and_unknown_paths_fail_broad() {
        assert_eq!(classify(&[]).len(), 5);
        assert_eq!(classify(&paths(&["infra/x.yml"])).len(), 5);
        assert_eq!(classify(&paths(&["docs/a.md", "README.md"])).len(), 0);
    }

    #[test]
    fn known_trees_select_only_their_scope() {
        let scopes = classify(&paths(&[
            "crates/ovg-core/src/lib.rs",
            "apps/web-next/src/a.tsx",
            "apps/mcp-rust/src/m.rs",
        ]));
        assert_eq!(
            scopes.into_iter().collect::<Vec<_>>(),
            vec!["mcp", "rust", "web"]
        );
        assert!(classify(&paths(&["tests/e17/a.spec.ts"])).contains("web"));
        assert!(
            classify(&paths(&["fixtures/qgis-parity/compare_processing.py"])).contains("parity")
        );
    }

    #[test]
    fn manifest_name_is_read_from_package_table_only() {
        let manifest = "[workspace]\nname = \"no\"\n[package]\nversion = \"1\"\nname = \"ovg-core\" # c\n[dependencies]\nname = \"x\"\n";
        assert_eq!(package_name(manifest).as_deref(), Some("ovg-core"));
        assert_eq!(package_name("[dependencies]\nname = \"x\"\n"), None);
    }

    #[test]
    fn reverse_dependencies_are_included() {
        let metadata = pyjson::parse(
            r#"{"workspace_members":["a 0","b 0"],"packages":[
                {"id":"a 0","name":"a","dependencies":[]},
                {"id":"b 0","name":"b","dependencies":[{"name":"a","path":"/x/a"}]},
                {"id":"c 0","name":"c","dependencies":[{"name":"a","path":"/x/a"}]}]}"#,
        )
        .unwrap();
        assert_eq!(
            affected_rust_packages(&paths(&["a"]), &metadata),
            vec!["a", "b"]
        );
        assert!(affected_rust_packages(&paths(&["zzz"]), &metadata).is_empty());
    }
}
