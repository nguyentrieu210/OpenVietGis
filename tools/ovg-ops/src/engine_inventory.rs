//! Native `tools/engine_inventory.py`: read-only source inventory for R031 (literal
//! web-next command aliases, literal Python route decorators, engine source signals,
//! direct JS manifests). Static discovery is not runtime certification.
//!
//! The Python scanned `.py` decorator text with a regex; this port keeps that regex so
//! the output is identical for as long as Python sources exist in the tree.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use ovg_pyjson::{dumps_with, INDENT2_UTF8, J};
use regex::Regex;
use std::fs;
use std::path::Path;
use std::process::Command;

fn rx(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

fn git_text(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| "UnicodeDecodeError: git output".to_owned())
}

/// `content.count("\n", 0, offset) + 1`.
fn line_at(content: &str, offset: usize) -> i64 {
    content.as_bytes()[..offset]
        .iter()
        .filter(|b| **b == b'\n')
        .count() as i64
        + 1
}

/// Byte offset `chars` characters after `from` (Python slices by code point).
fn advance_chars(content: &str, from: usize, chars: usize) -> usize {
    content[from..]
        .char_indices()
        .nth(chars)
        .map_or(content.len(), |(i, _)| from + i)
}

fn inventory(root: &Path) -> Result<J, String> {
    let alias = rx(r#"\balias\s*:\s*["']([^"']+)["']"#);
    let group = rx(r#"\bgroup\s*:\s*["']([^"']+)["']"#);
    let route = rx(r#"@(?:router|app)\.(get|post|put|patch|delete)\(\s*["']([^"']+)["']"#);
    let signals_rx: [(&str, Regex); 5] = [
        ("cesium", rx(r"cesium3d|\bCesium\b")),
        ("gdal_ogr", rx(r"\b(?:gdal|ogr|osr)\.\w+")),
        ("maplibre", rx(r"maplibre-gl|\bmaplibregl\b")),
        ("opencad", rx(r"openCadEditor|ovg-cad-relay")),
        ("postgis", rx(r"\bST_[A-Z][A-Za-z0-9_]+\s*\(")),
    ];

    let mut tracked: Vec<String> = git_text(root, &["ls-files", "-z"])?
        .split('\0')
        .filter(|rel| !rel.is_empty())
        .map(str::to_owned)
        .collect();
    tracked.sort();

    let mut commands: Vec<(String, Option<String>, String, i64)> = Vec::new();
    let mut routes: Vec<J> = Vec::new();
    let mut signals: Vec<J> = Vec::new();
    let mut manifests: Vec<(String, J)> = Vec::new();

    for rel in &tracked {
        let path = root.join(rel);
        if !fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let read = || -> Result<String, String> {
            let text = fs::read_to_string(&path).map_err(|e| format!("{rel}: {e}"))?;
            Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
        };
        if rel.ends_with("package.json") {
            let data = ovg_pyjson::parse(&read()?).map_err(|e| format!("{rel}: {e}"))?;
            let deps = data
                .as_object()
                .map(|_| {
                    data.get("dependencies")
                        .cloned()
                        .unwrap_or(J::Obj(Vec::new()))
                })
                .ok_or_else(|| format!("{rel}: package.json is not an object"))?;
            manifests.push((rel.clone(), deps));
        }
        if !["apps/", "packages/", "modules/", "integrations/"]
            .iter()
            .any(|prefix| rel.starts_with(prefix))
        {
            continue;
        }
        if ![".ts", ".tsx", ".py"].iter().any(|ext| rel.ends_with(ext)) {
            continue;
        }
        if rel
            .split('/')
            .any(|part| matches!(part, "tests" | "generated" | "node_modules"))
        {
            continue;
        }
        let content = read()?;
        if rel.starts_with("apps/web-next/src/") {
            for m in alias.captures_iter(&content) {
                let whole = m.get(0).expect("group 0");
                let next = alias.find_at(&content, whole.end());
                let segment_end = next
                    .map(|n| n.start())
                    .unwrap_or_else(|| advance_chars(&content, whole.end(), 300));
                let segment = &content[whole.end()..segment_end];
                let found = group.captures(segment).map(|g| g[1].to_owned());
                commands.push((
                    m[1].to_owned(),
                    found,
                    rel.clone(),
                    line_at(&content, whole.start()),
                ));
            }
        }
        if rel.ends_with(".py") {
            for m in route.captures_iter(&content) {
                routes.push(J::obj(vec![
                    ("method", J::s(&m[1].to_uppercase())),
                    ("route", J::s(&m[2])),
                    ("path", J::s(rel)),
                    (
                        "line",
                        J::i(line_at(&content, m.get(0).expect("group 0").start())),
                    ),
                ]));
            }
        }
        let found: Vec<J> = signals_rx
            .iter()
            .filter(|(_, pattern)| pattern.is_match(&content))
            .map(|(key, _)| J::s(key))
            .collect();
        if !found.is_empty() {
            signals.push(J::obj(vec![
                ("path", J::s(rel)),
                ("engine_signals", J::Arr(found)),
            ]));
        }
    }

    let mut counts: Vec<(&str, i64)> = Vec::new();
    for row in &commands {
        let name: &str = row.0.as_str();
        match counts.iter().position(|entry| entry.0 == name) {
            Some(at) => counts[at].1 += 1,
            None => counts.push((name, 1)),
        }
    }
    let mut duplicates: Vec<&str> = counts
        .iter()
        .filter(|(_, n)| *n > 1)
        .map(|(k, _)| *k)
        .collect();
    duplicates.sort_unstable();

    let source_sha = git_text(root, &["rev-parse", "HEAD"])?.trim().to_owned();
    let command_rows: Vec<J> = commands
        .iter()
        .map(|(alias, group, path, line)| {
            J::obj(vec![
                ("alias", J::s(alias)),
                ("group", group.as_deref().map_or(J::Null, J::s)),
                ("path", J::s(path)),
                ("line", J::i(*line)),
            ])
        })
        .collect();
    Ok(J::obj(vec![
        ("source_sha", J::s(&source_sha)),
        (
            "scope",
            J::s("literal web-next aliases, literal Python route decorators, engine source signals and direct JS manifests"),
        ),
        (
            "limitations",
            J::Arr(vec![
                J::s("Dynamic registrations and runtime availability require separate reconciliation."),
                J::s("Signals are not proof of license, correct behavior or deployment."),
            ]),
        ),
        (
            "counts",
            J::obj(vec![
                ("literal_commands", J::i(commands.len() as i64)),
                ("unique_aliases", J::i(counts.len() as i64)),
                ("literal_routes", J::i(routes.len() as i64)),
                ("engine_signal_files", J::i(signals.len() as i64)),
            ]),
        ),
        ("duplicate_aliases", J::Arr(duplicates.into_iter().map(J::s).collect())),
        ("commands", J::Arr(command_rows)),
        ("routes", J::Arr(routes)),
        ("engine_signals", J::Arr(signals)),
        ("manifests", J::Obj(manifests)),
    ]))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["root", "output"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let result = repo_root(parsed.opt("root")).and_then(|root| inventory(&root));
    let text = match result {
        Ok(value) => dumps_with(&value, INDENT2_UTF8) + "\n",
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    match parsed.opt("output") {
        Some(output) => match fs::write(output, text) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{output}: {error}");
                1
            }
        },
        None => {
            print!("{text}");
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_numbers_and_character_slices() {
        assert_eq!(line_at("a\nb\nc", 4), 3);
        // Two-byte characters count as one toward the 300-character window.
        assert_eq!(advance_chars("\u{e9}\u{e9}x", 0, 2), 4);
        assert_eq!(advance_chars("ab", 0, 300), 2);
    }

    #[test]
    fn alias_group_pairing_uses_next_alias_boundary() {
        let content = "alias: \"a\", group: \"g1\"\nalias: \"b\"\n";
        let alias = rx(r#"\balias\s*:\s*["']([^"']+)["']"#);
        let group = rx(r#"\bgroup\s*:\s*["']([^"']+)["']"#);
        let first = alias.captures(content).expect("alias");
        let end = first.get(0).expect("whole").end();
        let next = alias.find_at(content, end).expect("next alias");
        let segment = &content[end..next.start()];
        assert_eq!(&group.captures(segment).expect("group")[1], "g1");
    }
}
