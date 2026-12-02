//! Native `tools/check_secret_surfaces.py`: scan only explicitly selected synthetic
//! test text artifacts for credential leaks. Matching values are never emitted, file
//! names are never echoed, and binary or oversize files are rejected, not "clean".
//!
//! Python lookbehind/lookahead assertions are re-implemented as explicit boundary
//! checks around the `regex` crate (which has no look-around); the retry-at-next
//! character loop mirrors how CPython resumes after a failed assertion.
//! UNVERIFIED until compared with the Python scanner on shared fixtures.
//!
//! shortcut: `html.unescape` is limited to numeric references, the legacy
//! `&amp &lt &gt &quot` forms and the named ASCII-punctuation entities; replace with
//! a full HTML5 entity table if an artifact format ever relies on another name.

use crate::fsutil::repo_root;
use regex::Regex;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const APPROVED_ROOTS: [&str; 3] = [
    "test-results",
    "playwright-report",
    "dist/security-evidence",
];
const TEXT_SUFFIXES: [&str; 8] = [
    ".txt", ".log", ".json", ".jsonl", ".ndjson", ".xml", ".html", ".har",
];
const MAX_ARTIFACT_BYTES: u64 = 32 * 1024 * 1024;

const SECRET_KEYS: &str = "access_token|refresh_token|id_token|client_secret|code_verifier|\
bootstrap_secret|invitation_secret|invite_secret|service_secret|session_secret|\
csrf_secret|csrf_token|x-openvietgis-csrf|token|secret";
const COOKIE_KEYS: &str =
    "ovg_session|ovg_oidc_state|AUTH_SESSION_ID|KC_RESTART|KEYCLOAK_IDENTITY|\
KEYCLOAK_SESSION|KEYCLOAK_REMEMBER_ME";
const VALUE: &str = "[A-Za-z0-9._~+/%=-]{8,}";
const REDACTED: [&str; 7] = [
    "redacted",
    "masked",
    "removed",
    "filtered",
    "sanitized",
    "omitted",
    "null",
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub line: usize,
    pub category: &'static str,
}

fn token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

/// How a pattern is anchored; `(?<![A-Za-z0-9_-])` and `(?![A-Za-z0-9_-])` in the Python source.
#[derive(Clone, Copy)]
struct Bounds {
    before: bool,
    after: bool,
}

const NONE: Bounds = Bounds {
    before: false,
    after: false,
};
const BOTH: Bounds = Bounds {
    before: true,
    after: true,
};
const BEFORE: Bounds = Bounds {
    before: true,
    after: false,
};

struct Pattern {
    category: &'static str,
    regex: Regex,
    bounds: Bounds,
    /// A value group that may hold an already-redacted marker.
    has_value: bool,
}

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static secret-surface regex")
}

fn key_value(keys: &str) -> String {
    format!(r#"(?i)["']?(?:{keys})["']?\s*[:=]\s*["']?(?P<value>{VALUE})"#)
}

fn header_array(keys: &str) -> String {
    format!(
        r#"(?i)["']name["']\s*:\s*["'](?:{keys})["']\s*,\s*["']value["']\s*:\s*["'](?P<value>{VALUE})"#
    )
}

fn patterns() -> Vec<Pattern> {
    let plain = |category, pattern: &str, bounds| Pattern {
        category,
        regex: compile(pattern),
        bounds,
        has_value: false,
    };
    let valued = |category, pattern: String, bounds| Pattern {
        category,
        regex: compile(&pattern),
        bounds,
        has_value: true,
    };
    vec![
        plain(
            "application-session",
            r"ovgs_[0-9a-fA-F]{32}\.s_[A-Za-z0-9_-]{43}",
            BOTH,
        ),
        plain("raw-session-secret", r"s_[A-Za-z0-9_-]{43}", BOTH),
        plain("invitation-secret", r"inv_[A-Za-z0-9_-]{43}", BOTH),
        plain(
            "service-credential",
            r"ovgsvc[0-9a-fA-F]{32}_[A-Za-z0-9_-]{43}",
            BOTH,
        ),
        // The trailing greedy run already ends at a non-token character, so no look-ahead is needed.
        plain(
            "provider-jwt",
            r"\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            NONE,
        ),
        plain(
            "bearer-credential",
            r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{16,}",
            NONE,
        ),
        plain(
            "oidc-query-credential",
            r"(?i)[?&](?:code|state|nonce|session_state|code_verifier|access_token|id_token|refresh_token)=[A-Za-z0-9._~+/%=-]{8,}",
            NONE,
        ),
        valued("secret-field", key_value(SECRET_KEYS), BEFORE),
        valued("secret-cookie", key_value(COOKIE_KEYS), BEFORE),
        valued(
            "secret-header-array",
            header_array(&format!("{SECRET_KEYS}|{COOKIE_KEYS}")),
            NONE,
        ),
        valued(
            "authorization-credential",
            format!(
                r#"(?i)["']?authorization["']?\s*:\s*["']?(?:Bearer|Basic)\s+(?P<value>{VALUE})"#
            ),
            NONE,
        ),
        valued(
            "authorization-header-array",
            format!(
                r#"(?i)["']name["']\s*:\s*["']authorization["']\s*,\s*["']value["']\s*:\s*["'](?:Bearer|Basic)\s+(?P<value>{VALUE})"#
            ),
            NONE,
        ),
    ]
}

/// Visit every match of `pattern` that satisfies its boundary assertions.
fn for_each_match(text: &str, pattern: &Pattern, mut visit: impl FnMut(usize, &str)) {
    let mut at = 0;
    while at <= text.len() {
        let Some(found) = pattern.regex.captures_at(text, at) else {
            break;
        };
        let whole = found.get(0).expect("group 0 always present");
        let (start, end) = (whole.start(), whole.end());
        let before_ok =
            !pattern.bounds.before || !text[..start].chars().next_back().is_some_and(token_char);
        let after_ok = !pattern.bounds.after || !text[end..].chars().next().is_some_and(token_char);
        if before_ok && after_ok {
            let value = found.name("value").map(|m| m.as_str()).unwrap_or("");
            visit(start, value);
            at = if end > start { end } else { end + 1 };
        } else {
            // Resume one character after the failed start, as CPython does.
            let step = text[start..].chars().next().map_or(1, char::len_utf8);
            at = start + step;
        }
    }
}

fn windows_1252_charref(code: u32) -> Option<char> {
    const TABLE: [u32; 32] = [
        0x20ac, 0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8d, 0x017d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013,
        0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x9d, 0x017e, 0x0178,
    ];
    char::from_u32(TABLE[(code - 0x80) as usize])
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "quot" | "QUOT" => "\"",
        "amp" | "AMP" => "&",
        "apos" => "'",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "nbsp" => "\u{a0}",
        "excl" => "!",
        "num" => "#",
        "dollar" => "$",
        "percnt" => "%",
        "lpar" => "(",
        "rpar" => ")",
        "ast" | "midast" => "*",
        "plus" => "+",
        "comma" => ",",
        "period" => ".",
        "sol" => "/",
        "colon" => ":",
        "semi" => ";",
        "equals" => "=",
        "quest" => "?",
        "commat" => "@",
        "lsqb" | "lbrack" => "[",
        "bsol" => "\\",
        "rsqb" | "rbrack" => "]",
        "Hat" => "^",
        "lowbar" | "UnderBar" => "_",
        "grave" | "DiacriticalGrave" => "`",
        "lcub" | "lbrace" => "{",
        "verbar" | "vert" | "VerticalLine" => "|",
        "rcub" | "rbrace" => "}",
        "Tab" => "\t",
        "NewLine" => "\n",
        _ => return None,
    })
}

/// Legacy references that CPython also resolves without a trailing `;`.
fn legacy_entity(name: &str) -> bool {
    matches!(
        name,
        "amp" | "AMP" | "lt" | "LT" | "gt" | "GT" | "quot" | "QUOT" | "nbsp"
    )
}

fn numeric_reference(token: &str) -> String {
    let digits = token[1..].trim_end_matches(';');
    let parsed = match digits.strip_prefix(|c: char| c == 'x' || c == 'X') {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => digits.parse::<u64>(),
    };
    let Ok(code) = parsed else {
        return "\u{fffd}".to_owned();
    };
    let code = u32::try_from(code).unwrap_or(u32::MAX);
    if code == 0 {
        return "\u{fffd}".to_owned();
    }
    if code == 0x0d {
        return "\r".to_owned();
    }
    if (0x80..=0x9f).contains(&code) {
        return windows_1252_charref(code)
            .map(String::from)
            .unwrap_or_default();
    }
    if (0xd800..=0xdfff).contains(&code) || code > 0x10ffff {
        return "\u{fffd}".to_owned();
    }
    let invalid = (1..=8).contains(&code)
        || (0x0e..=0x1f).contains(&code)
        || code == 0x0b
        || code == 0x7f
        || (0xfdd0..=0xfdef).contains(&code)
        || (code & 0xfffe) == 0xfffe;
    if invalid {
        return String::new();
    }
    char::from_u32(code).map(String::from).unwrap_or_default()
}

fn named_reference(token: &str) -> String {
    if let Some(name) = token.strip_suffix(';') {
        if let Some(value) = named_entity(name) {
            return value.to_owned();
        }
    } else if legacy_entity(token) {
        return named_entity(token).unwrap_or_default().to_owned();
    }
    // Longest legacy prefix, e.g. `&ampfoo` -> `&foo`.
    let characters: Vec<(usize, char)> = token.char_indices().collect();
    for cut in (2..characters.len()).rev() {
        let end = characters[cut].0;
        if legacy_entity(&token[..end]) {
            return format!(
                "{}{}",
                named_entity(&token[..end]).unwrap_or_default(),
                &token[end..]
            );
        }
    }
    format!("&{token}")
}

/// Decode character references like `html.unescape`, within the documented limits.
pub fn html_unescape(text: &str) -> String {
    let reference = Regex::new(r"&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\x0C <&#;]{1,32};?)")
        .expect("static regex");
    reference
        .replace_all(text, |captures: &regex::Captures| {
            let token = &captures[1];
            if token.starts_with('#') {
                numeric_reference(token)
            } else {
                named_reference(token)
            }
        })
        .into_owned()
}

/// Scan text, optionally for exact in-memory canaries (at least 12 characters).
pub fn scan_text(content: &str, canaries: &[&str]) -> Result<Vec<Finding>, String> {
    if canaries.iter().any(|canary| canary.chars().count() < 12) {
        return Err("in-memory synthetic canaries must have at least 12 characters".to_owned());
    }
    let compiled = patterns();
    let unescaped = html_unescape(content)
        .replace("\\\"", "\"")
        .replace("\\/", "/");
    let mut findings: BTreeSet<Finding> = BTreeSet::new();
    for representation in [content, unescaped.as_str()] {
        let newlines: Vec<usize> = representation.match_indices('\n').map(|(i, _)| i).collect();
        let line_of = |index: usize| newlines.partition_point(|&p| p < index) + 1;
        for pattern in &compiled {
            for_each_match(representation, pattern, |start, value| {
                let redacted =
                    pattern.has_value && REDACTED.contains(&value.to_lowercase().as_str());
                if !redacted {
                    findings.insert(Finding {
                        line: line_of(start),
                        category: pattern.category,
                    });
                }
            });
        }
        for canary in canaries {
            let mut from = 0;
            while let Some(offset) = representation[from..].find(canary) {
                let start = from + offset;
                findings.insert(Finding {
                    line: line_of(start),
                    category: "synthetic-canary",
                });
                from = start + canary.len();
            }
        }
    }
    Ok(findings.into_iter().collect())
}

/// Fixed-message failure; no path or file data belongs in it.
#[derive(Debug)]
pub struct ArtifactError;

/// A visible, repo-relative, symlink-free regular text file below an approved test-output root.
pub fn approved_artifact(root: &Path, requested: &str) -> Result<PathBuf, ArtifactError> {
    let mut parts: Vec<String> = Vec::new();
    for component in Path::new(requested).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(name) => {
                let name = name.to_string_lossy().into_owned();
                if name.starts_with('.') || name.contains(':') {
                    return Err(ArtifactError);
                }
                parts.push(name);
            }
            _ => return Err(ArtifactError),
        }
    }
    if parts.is_empty() {
        return Err(ArtifactError);
    }
    let relative: PathBuf = parts.iter().collect();
    if !APPROVED_ROOTS.iter().any(|base| relative.starts_with(base)) {
        return Err(ArtifactError);
    }
    let suffix = relative
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if !TEXT_SUFFIXES.contains(&suffix.as_str()) {
        return Err(ArtifactError);
    }
    let canonical_root = fs::canonicalize(root).map_err(|_| ArtifactError)?;
    let mut path = canonical_root.clone();
    for part in &parts {
        path.push(part);
        // Refuse every symlink/junction component, even one that resolves inside the repo.
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(ArtifactError);
        }
    }
    let resolved = fs::canonicalize(&path).map_err(|_| ArtifactError)?;
    let meta = fs::metadata(&resolved).map_err(|_| ArtifactError)?;
    if !resolved.starts_with(&canonical_root) || !meta.is_file() || meta.len() > MAX_ARTIFACT_BYTES
    {
        return Err(ArtifactError);
    }
    Ok(resolved)
}

pub fn scan_artifact(root: &Path, requested: &str) -> Result<Vec<Finding>, ArtifactError> {
    let path = approved_artifact(root, requested)?;
    let mut raw = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(MAX_ARTIFACT_BYTES + 1).read_to_end(&mut raw))
        .map_err(|_| ArtifactError)?;
    if raw.len() as u64 > MAX_ARTIFACT_BYTES || raw.contains(&0) {
        return Err(ArtifactError);
    }
    let body = raw
        .strip_prefix(&[0xef_u8, 0xbb, 0xbf][..])
        .unwrap_or(raw.as_slice());
    let text = std::str::from_utf8(body).map_err(|_| ArtifactError)?;
    scan_text(text, &[]).map_err(|_| ArtifactError)
}

pub fn run(argv: &[String]) -> i32 {
    const USAGE: &str = "secret-surface scan requires approved repo-relative artifact paths";
    // Never echo argument values in a usage error.
    let (root_arg, artifacts): (Option<&str>, Vec<&String>) = {
        let mut root = None;
        let mut items = Vec::new();
        let mut iter = argv.iter();
        while let Some(item) = iter.next() {
            if item == "--root" {
                match iter.next() {
                    Some(value) => root = Some(value.as_str()),
                    None => {
                        eprintln!("{USAGE}");
                        return 2;
                    }
                }
            } else if item.starts_with('-') {
                eprintln!("{USAGE}");
                return 2;
            } else {
                items.push(item);
            }
        }
        (root, items)
    };
    if artifacts.is_empty() {
        eprintln!("{USAGE}");
        return 2;
    }
    let Ok(root) = repo_root(root_arg) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut failed = false;
    for (index, requested) in artifacts.iter().enumerate() {
        let number = index + 1;
        match scan_artifact(&root, requested) {
            Err(ArtifactError) => {
                failed = true;
                println!("SECRET SCAN ERROR: artifact #{number} rejected or unreadable");
            }
            Ok(findings) => {
                for finding in findings {
                    failed = true;
                    println!(
                        "SECRET SURFACE VIOLATION: artifact #{number}, line {}, category {}",
                        finding.line, finding.category
                    );
                }
            }
        }
    }
    if failed {
        return 1;
    }
    println!(
        "Secret surface scan: {} explicitly selected text artifact(s) clean",
        artifacts.len()
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn categories(text: &str) -> Vec<&'static str> {
        scan_text(text, &[])
            .unwrap()
            .into_iter()
            .map(|f| f.category)
            .collect()
    }

    #[test]
    fn detects_session_and_invitation_secrets_with_boundaries() {
        let secret = format!("s_{}", "A".repeat(43));
        assert!(categories(&format!("x {secret} y")).contains(&"raw-session-secret"));
        // A longer token run is not an exact 43-character secret.
        assert!(!categories(&format!("x {secret}B y")).contains(&"raw-session-secret"));
        assert!(!categories(&format!("x_{secret}")).contains(&"raw-session-secret"));
        let invite = format!("inv_{}", "b".repeat(43));
        assert!(categories(&invite).contains(&"invitation-secret"));
    }

    #[test]
    fn redacted_values_pass_and_real_values_fail() {
        assert!(categories("\"access_token\": \"REDACTED\"").is_empty());
        assert_eq!(
            categories("access_token=abcdefgh12345"),
            vec!["secret-field"]
        );
        assert!(categories("code_challenge=abcdefghijkl").is_empty());
        assert!(categories("Authorization: Bearer abcdefghijklmnop")
            .contains(&"authorization-credential"));
    }

    #[test]
    fn html_escaped_and_nested_json_are_scanned_and_lines_counted() {
        let findings = scan_text("ok\n&quot;token&quot;: &quot;abcdefgh123&quot;\n", &[]).unwrap();
        assert_eq!(
            findings,
            vec![Finding {
                line: 2,
                category: "secret-field"
            }]
        );
        assert!(
            scan_text("secretcanary-value", &["secretcanary-value"]).unwrap()[0].category
                == "synthetic-canary"
        );
        assert!(scan_text("x", &["short"]).is_err());
    }

    #[test]
    fn unescape_handles_numeric_and_named_references() {
        assert_eq!(
            html_unescape("a&#61;b&#x3D;c&amp;d&ampe&unknown;"),
            "a=b=c&d&e&unknown;"
        );
        assert_eq!(html_unescape("&#0;&#x80;"), "\u{fffd}\u{20ac}");
    }

    #[test]
    fn artifact_paths_are_confined() {
        let root = std::env::temp_dir();
        for bad in [
            "../x.txt",
            "/etc/passwd.txt",
            ".hidden/test-results/x.txt",
            "elsewhere/x.txt",
            "test-results/x.bin",
        ] {
            assert!(approved_artifact(&root, bad).is_err(), "{bad}");
        }
    }
}
