//! SPEC 085 interpreter ledger. Classifies every tracked `.py` file and every site that
//! invokes or embeds an interpreter against `ledger.tsv`, so remaining Python is counted by
//! runtime role rather than by file count. Static discovery is not runtime certification, and a
//! ledger rule is never authority to delete code.

use std::collections::{BTreeMap, BTreeSet};

/// Why a path may still exist. There is deliberately no "oracle" class: a reference implementation is pinned to
/// the archived ref (backup/085-before-python-retirement-20261202), not kept as live source. A path that is only
/// waiting for its Rust replacement is `unresolved-dependency` and names that replacement in `next`.
pub const CLASSES: &[&str] = &["host-mandated", "external-engine", "unresolved-dependency"];

/// What the path does today, independent of why it is retained.
pub const ROLES: &[&str] = &[
    "production-runtime",
    "embedded-worker",
    "migration",
    "parity-harness",
    "test",
    "fixture",
    "ci-tool",
    "release-tool",
    "ops-tool",
    "dev-tool",
    "host-adapter",
    "partner-sdk",
    "ci-workflow",
    "packaging",
];

/// Role a Rust-embedded `.py` file must carry so shipped interpreter text is never filed as a test or tool.
const EMBEDDED_ROLE: &str = "embedded-worker";

const SCRIPT_NEEDLES: &[&str] = &[
    "python3",
    "python.exe",
    "python -",
    "uvicorn",
    "pytest",
    "uv run",
    "uv sync",
    "alembic -c",
    "bin/alembic",
    "pip install",
    "ruff check",
    "mypy ",
    ".venv/",
    "PYTHONPATH",
    "PYTHONHOME",
    "_PYTHON",
    "/python\"",
];
// Rust prose and test names say "python" constantly; only real interpreter handles count.
const RUST_NEEDLES: &[&str] = &["python3", "python.exe", "_PYTHON", "PYTHONPATH", "PYTHONHOME"];
const SCRIPT_EXTENSIONS: &[&str] = &[
    "yml", "yaml", "sh", "ps1", "mjs", "js", "cjs", "ts", "tsx", "dart", "kt", "swift",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub class: String,
    pub pattern: String,
    pub lane: String,
    pub role: String,
    /// The implementation or decision still required before the path can be removed.
    pub next: String,
}

impl Rule {
    fn matches(&self, path: &str) -> bool {
        if let Some(prefix) = self.pattern.strip_suffix('*') {
            path.starts_with(prefix)
        } else if self.pattern.ends_with('/') {
            path.starts_with(&self.pattern)
        } else {
            path == self.pattern
        }
    }
}

pub fn parse_rules(text: &str) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 5 || cols.iter().any(|c| c.trim().is_empty()) {
            return Err(format!("ledger line {}: expected 5 non-empty tab-separated columns", index + 1));
        }
        if !CLASSES.contains(&cols[0]) {
            return Err(format!("ledger line {}: unknown class {:?}", index + 1, cols[0]));
        }
        if !ROLES.contains(&cols[3]) {
            return Err(format!("ledger line {}: unknown role {:?}", index + 1, cols[3]));
        }
        rules.push(Rule {
            class: cols[0].to_owned(),
            pattern: cols[1].to_owned(),
            lane: cols[2].to_owned(),
            role: cols[3].to_owned(),
            next: cols[4].to_owned(),
        });
    }
    Ok(rules)
}

/// First matching rule wins; the index lets callers track which rules are still live.
pub fn classify<'a>(rules: &'a [Rule], path: &str) -> Option<(usize, &'a Rule)> {
    rules.iter().enumerate().find(|(_, rule)| rule.matches(path))
}

fn skipped(path: &str) -> bool {
    // The scanner's own tests and needle lists spell interpreter names; they are data, not call sites.
    path.starts_with("tools/python-ledger/")
        || path.starts_with("target/")
        || path.contains("/target/")
        || path.contains("node_modules/")
        || path.contains("/generated/")
}

fn needles_for(path: &str) -> Option<&'static [&'static str]> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    if ext == "rs" {
        Some(RUST_NEEDLES)
    } else if name.starts_with("Dockerfile")
        || name.ends_with(".Dockerfile")
        || name == "package.json"
        || SCRIPT_EXTENSIONS.contains(&ext)
    {
        Some(SCRIPT_NEEDLES)
    } else {
        None
    }
}

/// 1-based line numbers that mention an interpreter handle. Rust line comments are ignored.
pub fn invocation_hits(path: &str, content: &str) -> Vec<usize> {
    let Some(needles) = needles_for(path) else {
        return Vec::new();
    };
    let rust = path.ends_with(".rs");
    content
        .lines()
        .enumerate()
        .filter(|(_, line)| !(rust && line.trim_start().starts_with("//")))
        .filter(|(_, line)| needles.iter().any(|needle| line.contains(needle)))
        .map(|(index, _)| index + 1)
        .collect()
}

fn normalize(dir: &str, relative: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Repo-relative `.py` paths that a Rust source embeds with `include_str!`/`include_bytes!`.
pub fn embedded_python(rust_path: &str, content: &str) -> Vec<String> {
    let dir = rust_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let mut out = Vec::new();
    for marker in ["include_str!(", "include_bytes!("] {
        let mut rest = content;
        while let Some(at) = rest.find(marker) {
            rest = &rest[at + marker.len()..];
            if let Some(body) = rest.trim_start().strip_prefix('"') {
                if let Some(end) = body.find('"') {
                    if body[..end].ends_with(".py") {
                        out.push(normalize(dir, &body[..end]));
                    }
                }
            }
        }
    }
    out
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub py_by_class: BTreeMap<String, usize>,
    pub py_by_role: BTreeMap<String, usize>,
    pub unclassified_py: Vec<String>,
    pub sites_by_class: BTreeMap<String, usize>,
    pub sites_by_role: BTreeMap<String, usize>,
    pub unclassified_sites: Vec<String>,
    pub unscanned_sites: Vec<String>,
    /// (Rust source, embedded Python file)
    pub embedded: Vec<(String, String)>,
    pub embedded_misclassified: Vec<String>,
    /// Rules that matched nothing: a retirement hygiene signal, not an error.
    pub stale_rules: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.unclassified_py.is_empty()
            && self.unclassified_sites.is_empty()
            && self.unscanned_sites.is_empty()
            && self.embedded_misclassified.is_empty()
    }
}

pub fn build_report(
    rules: &[Rule],
    paths: &[String],
    read: &dyn Fn(&str) -> Option<String>,
) -> Report {
    let mut report = Report::default();
    let mut used = vec![false; rules.len()];
    let mut embedded_files = BTreeSet::new();
    for path in paths {
        if path.ends_with(".py") {
            match classify(rules, path) {
                Some((index, rule)) => {
                    used[index] = true;
                    *report.py_by_class.entry(rule.class.clone()).or_default() += 1;
                    *report.py_by_role.entry(rule.role.clone()).or_default() += 1;
                }
                None => report.unclassified_py.push(path.clone()),
            }
            continue;
        }
        if skipped(path) || needles_for(path).is_none() {
            continue;
        }
        let Some(content) = read(path) else {
            report.unscanned_sites.push(path.clone());
            continue;
        };
        let embedded = if path.ends_with(".rs") {
            embedded_python(path, &content)
        } else {
            Vec::new()
        };
        if invocation_hits(path, &content).is_empty() && embedded.is_empty() {
            continue;
        }
        for target in embedded {
            embedded_files.insert(target.clone());
            report.embedded.push((path.clone(), target));
        }
        match classify(rules, path) {
            Some((index, rule)) => {
                used[index] = true;
                *report.sites_by_class.entry(rule.class.clone()).or_default() += 1;
                *report.sites_by_role.entry(rule.role.clone()).or_default() += 1;
            }
            None => report.unclassified_sites.push(path.clone()),
        }
    }
    for target in &embedded_files {
        match classify(rules, target) {
            Some((index, rule)) if rule.role == EMBEDDED_ROLE => used[index] = true,
            Some((_, rule)) => report
                .embedded_misclassified
                .push(format!("{target} is embedded but has role {}", rule.role)),
            None => report.embedded_misclassified.push(format!("{target} is embedded but unclassified")),
        }
    }
    report.stale_rules = rules
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(rule, _)| format!("{} {}", rule.class, rule.pattern))
        .collect();
    report
}

pub fn render(report: &Report) -> String {
    let mut out = String::new();
    let total: usize = report.py_by_class.values().sum::<usize>() + report.unclassified_py.len();
    out.push_str(&format!("tracked .py files: {total}\n"));
    out.push_str("by class:\n");
    for (class, count) in &report.py_by_class {
        out.push_str(&format!("  {class}: {count}\n"));
    }
    out.push_str("by role:\n");
    for (role, count) in &report.py_by_role {
        out.push_str(&format!("  {role}: {count}\n"));
    }
    out.push_str("interpreter invocation or embedding sites (files), by class:\n");
    for (class, count) in &report.sites_by_class {
        out.push_str(&format!("  {class}: {count}\n"));
    }
    out.push_str("interpreter invocation or embedding sites (files), by role:\n");
    for (role, count) in &report.sites_by_role {
        out.push_str(&format!("  {role}: {count}\n"));
    }
    out.push_str("embedded Python (Rust source -> file):\n");
    for (source, target) in &report.embedded {
        out.push_str(&format!("  {source} -> {target}\n"));
    }
    for (title, items) in [
        ("UNCLASSIFIED .py", &report.unclassified_py),
        ("UNCLASSIFIED invocation sites", &report.unclassified_sites),
        ("UNSCANNED invocation candidates", &report.unscanned_sites),
        ("EMBEDDED MISCLASSIFIED", &report.embedded_misclassified),
        ("stale ledger rules (retirement hygiene)", &report.stale_rules),
    ] {
        if !items.is_empty() {
            out.push_str(&format!("{title}:\n"));
            for item in items {
                out.push_str(&format!("  {item}\n"));
            }
        }
    }
    out.push_str(if report.ok() { "ledger: complete\n" } else { "ledger: INCOMPLETE\n" });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEDGER: &str = "# comment\n\
        unresolved-dependency\tapps/api/embedded.py\t03\tembedded-worker\tnative codec\n\
        unresolved-dependency\tapps/api/tests/\t01\ttest\tport suite\n\
        unresolved-dependency\tapps/mcp/test_*\t04\ttest\tport suite\n\
        unresolved-dependency\tapps/api/\t01\tproduction-runtime\tserve from Rust\n\
        unresolved-dependency\t.github/workflows/\t06\tci-workflow\tcall Rust tools\n\
        host-mandated\tunused.py\t06\thost-adapter\tnone\n";

    #[test]
    fn ledger_parsing_rejects_bad_rows() {
        assert_eq!(parse_rules(LEDGER).unwrap().len(), 6);
        assert!(parse_rules("host-mandated\tonly\ttwo\n").is_err());
        assert!(parse_rules("oracle\tp\tl\ttest\te\n").is_err(), "oracle is not a class");
        assert!(parse_rules("host-mandated\tp\tl\tbogus\te\n").is_err());
        assert!(parse_rules("host-mandated\t\tl\ttest\te\n").is_err());
    }

    #[test]
    fn the_shipped_ledger_parses_without_duplicate_patterns() {
        let rules = parse_rules(include_str!("../ledger.tsv")).unwrap();
        let mut seen = BTreeSet::new();
        for rule in &rules {
            assert!(seen.insert(rule.pattern.clone()), "duplicate pattern {}", rule.pattern);
        }
        assert!(rules.len() > 40);
    }

    #[test]
    fn first_match_wins_for_exact_directory_and_prefix_patterns() {
        let rules = parse_rules(LEDGER).unwrap();
        let class = |p: &str| classify(&rules, p).map(|(_, r)| r.class.clone());
        let role = |p: &str| classify(&rules, p).map(|(_, r)| r.role.clone());
        assert_eq!(class("apps/api/embedded.py").as_deref(), Some("unresolved-dependency"));
        assert_eq!(role("apps/api/embedded.py").as_deref(), Some("embedded-worker"));
        assert_eq!(role("apps/api/tests/a.py").as_deref(), Some("test"));
        assert_eq!(role("apps/api/other.py").as_deref(), Some("production-runtime"));
        assert_eq!(role("apps/mcp/test_x.py").as_deref(), Some("test"));
        assert_eq!(class("apps/mcp/server.py"), None);
        assert_eq!(class("apps/apix/a.py"), None);
    }

    #[test]
    fn embedded_python_resolves_relative_to_the_rust_source() {
        let source = "x(include_str!(\"../../api/pkg/a.py\"), include_bytes!( \"b.py\" ), include_str!(\"c.json\"))";
        assert_eq!(
            embedded_python("apps/api-rust/src/cad_worker.rs", source),
            ["apps/api/pkg/a.py", "apps/api-rust/src/b.py"]
        );
    }

    #[test]
    fn rust_comments_and_test_names_are_not_invocations() {
        let rust = "// keepalive like uvicorn python3\nfn matches_python() {}\nCommand::new(\"/usr/bin/python3\");\n";
        assert_eq!(invocation_hits("a/b.rs", rust), vec![3]);
        assert_eq!(invocation_hits("a/ci.yml", "run: uv run pytest\nrun: cargo test\n"), vec![1]);
        assert!(invocation_hits("docs/a.md", "python3").is_empty());
        assert_eq!(invocation_hits("infra/Dockerfile.api", "RUN apt-get install python3-gdal"), vec![1]);
    }

    #[test]
    fn report_flags_unclassified_files_sites_and_misfiled_embedded_python() {
        let rules = parse_rules(LEDGER).unwrap();
        let paths: Vec<String> = [
            "apps/api/embedded.py",
            "apps/api/tests/t.py",
            "apps/mcp/server.py",
            "apps/api/pkg/leaked.py",
            "apps/worker.rs",
            ".github/workflows/ci.yml",
            "scripts/run.sh",
            "docs/note.md",
        ]
        .map(str::to_owned)
        .to_vec();
        let read = |path: &str| match path {
            "apps/worker.rs" => Some("include_str!(\"api/pkg/leaked.py\");".to_owned()),
            ".github/workflows/ci.yml" => Some("run: pytest".to_owned()),
            "scripts/run.sh" => Some("python3 x.py".to_owned()),
            _ => None,
        };
        let report = build_report(&rules, &paths, &read);
        assert_eq!(report.unclassified_py, ["apps/mcp/server.py"]);
        assert_eq!(report.unclassified_sites, ["apps/worker.rs", "scripts/run.sh"]);
        assert_eq!(report.sites_by_role["ci-workflow"], 1);
        assert_eq!(report.embedded, [("apps/worker.rs".to_owned(), "apps/api/pkg/leaked.py".to_owned())]);
        assert_eq!(
            report.embedded_misclassified,
            ["apps/api/pkg/leaked.py is embedded but has role production-runtime"]
        );
        assert_eq!(
            report.stale_rules,
            ["unresolved-dependency apps/mcp/test_*", "host-mandated unused.py"]
        );
        assert!(!report.ok());
        assert!(render(&report).contains("ledger: INCOMPLETE"));
    }

    #[test]
    fn unreadable_invocation_candidate_cannot_pass_the_check() {
        let rules = parse_rules(LEDGER).unwrap();
        let paths = vec![".github/workflows/ci.yml".to_owned()];
        let report = build_report(&rules, &paths, &|_| None);
        assert!(!report.ok());
        assert!(render(&report)
            .contains("UNSCANNED invocation candidates:\n  .github/workflows/ci.yml"));
    }

    #[test]
    fn a_fully_classified_tree_is_complete() {
        let rules = parse_rules(LEDGER).unwrap();
        let paths = vec!["apps/api/embedded.py".to_owned(), "apps/w.rs".to_owned()];
        let read = |_: &str| Some("include_str!(\"api/embedded.py\")".to_owned());
        let mut with_site = parse_rules("unresolved-dependency\tapps/w.rs\t03\tembedded-worker\tnative\n").unwrap();
        with_site.extend(rules);
        let report = build_report(&with_site, &paths, &read);
        assert!(report.ok(), "{}", render(&report));
    }
}
