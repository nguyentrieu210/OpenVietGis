//! Native `tools/control_kit_audit.py`: read-only release/control-plane audit of the
//! pinned git source, the published release manifest and the frontend bits. It does not
//! certify migrations, OAuth, real GIS workflows or tests.
//!
//! Also hosts the dependency-free `Sha256` and lexical `resolve` helpers reused by
//! `agent_kit`, `r015_oracle` and `r015_drill`.
//!
//! shortcut: the public-URL probe shells out to `curl` (HTTP and TLS are not available
//! to this std-only crate); error text for transport failures therefore differs from
//! CPython's `urllib` wording. Upgrade to `reqwest` (already in Cargo.lock) when this
//! crate may depend on it.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use ovg_pyjson::{dumps_with, INDENT2_UTF8, J};
use regex::Regex;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------- sha256

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming SHA-256 (FIPS 180-4).
pub struct Sha256 {
    state: [u32; 8],
    block: Vec<u8>,
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: Vec::with_capacity(64),
            length: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length += data.len() as u64;
        while !data.is_empty() {
            let take = (64 - self.block.len()).min(data.len());
            self.block.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.block.len() == 64 {
                let block = std::mem::take(&mut self.block);
                self.compress(&block);
            }
        }
    }

    fn compress(&mut self, chunk: &[u8]) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, add) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(add);
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length * 8;
        let mut tail = vec![0x80u8];
        while (self.block.len() + tail.len()) % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_be_bytes());
        let length = self.length;
        self.update(&tail);
        self.length = length;
        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

pub fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex_lower(&hasher.finish())
}

/// 1 MiB chunks, like the Python `sha256(path)`.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut stream = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; 1024 * 1024];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(hex_lower(&hasher.finish()));
        }
        hasher.update(&chunk[..read]);
    }
}

// ---------------------------------------------------------------- path helpers

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path,
    }
}

/// `Path.resolve()` (non-strict): absolute, `..` applied after symlinks are followed.
pub fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut current = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                current.pop();
            }
            Component::Normal(name) => {
                current.push(name);
                if fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink()) {
                    if let Ok(real) = fs::canonicalize(&current) {
                        current = strip_verbatim(real);
                    }
                }
            }
            other => current.push(other.as_os_str()),
        }
    }
    current
}

/// `root / relative` where an absolute `relative` replaces `root`.
fn join_py(root: &Path, relative: &str) -> PathBuf {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        rel.to_path_buf()
    } else {
        root.join(rel)
    }
}

// ---------------------------------------------------------------- checks

pub fn check_assets(web_dir: &Path, web_files: &[(String, J)]) -> Vec<String> {
    let mut errors = Vec::new();
    let root = resolve(web_dir);
    for (relative, expected) in web_files {
        let path = resolve(&join_py(&root, relative));
        if !path.starts_with(&root) {
            errors.push(format!("Asset escapes web root: {relative}"));
        } else if !path.is_file() {
            errors.push(format!("Missing asset: {relative}"));
        } else if sha256_file(&path).ok().as_deref() != expected.as_str() {
            errors.push(format!("Asset checksum mismatch: {relative}"));
        }
    }
    errors
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Ignore only the known Cloudflare-injected analytics script; every other byte,
/// including the shipped bundle references, is compared. Manual scan because the
/// original pattern used a look-ahead.
pub fn strip_cloudflare_beacon(html: &[u8]) -> Vec<u8> {
    const NEEDLE: &[u8] = b"https://static.cloudflareinsights.com/beacon.min.js/";
    let mut out = Vec::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        match beacon_end(html, i, NEEDLE) {
            Some(end) => i = end,
            None => {
                out.push(html[i]);
                i += 1;
            }
        }
    }
    out
}

fn beacon_end(html: &[u8], at: usize, needle: &[u8]) -> Option<usize> {
    let mut k = at;
    if html[k..].starts_with(b"\r\n") {
        k += 2;
    } else if html[k..].starts_with(b"\n") {
        k += 1;
    }
    if !html[k..].starts_with(b"<script") {
        return None;
    }
    let attrs = k + 7;
    if html.get(attrs).is_some_and(|b| is_word(*b)) {
        return None;
    }
    let close = attrs + html[attrs..].iter().position(|b| *b == b'>')?;
    // `\bsrc=["']<needle>` somewhere in the tag attributes.
    let has_beacon = (attrs..close).any(|p| {
        let tail = &html[p..close];
        tail.starts_with(b"src=")
            && !is_word(html[p - 1])
            && tail.get(4).is_some_and(|q| *q == b'"' || *q == b'\'')
            && tail[5..].starts_with(needle)
    });
    if !has_beacon {
        return None;
    }
    let mut end = close + 1;
    while html
        .get(end)
        .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
    {
        end += 1;
    }
    if !html[end..].starts_with(b"</script>") {
        return None;
    }
    end += "</script>".len();
    if html[end..].starts_with(b"\r\n") {
        end += 2;
    } else if html[end..].starts_with(b"\n") {
        end += 1;
    }
    Some(end)
}

pub fn check_index_assets(web_dir: &Path) -> Vec<String> {
    let index = web_dir.join("index.html");
    if !index.is_file() {
        return vec!["Missing index.html".to_owned()];
    }
    let Ok(content) = fs::read_to_string(&index) else {
        return vec!["Unreadable index.html".to_owned()];
    };
    let pattern = Regex::new(r#"(?:src|href)=["'](/rewrite/(?:assets|brand)/[^"']+)["']"#)
        .expect("static pattern");
    let root = resolve(web_dir);
    let mut errors = Vec::new();
    for found in pattern.captures_iter(&content) {
        let path = &found[1];
        let target = resolve(&web_dir.join(path.strip_prefix("/rewrite/").unwrap_or(path)));
        if !target.starts_with(&root) || !target.is_file() {
            errors.push(format!("HTML references unavailable file: {path}"));
        }
    }
    errors
}

// ---------------------------------------------------------------- audit

struct Check {
    check: String,
    outcome: &'static str,
    detail: String,
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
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
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn head12(text: &str) -> String {
    text.chars().take(12).collect()
}

/// `str(value)` of a decoded JSON value, as the Python f-strings rendered it.
fn py_str(value: Option<&J>) -> String {
    match value {
        None | Some(J::Null) => "None".to_owned(),
        Some(J::Bool(true)) => "True".to_owned(),
        Some(J::Bool(false)) => "False".to_owned(),
        Some(J::Int(n)) | Some(J::Float(n)) => n.clone(),
        Some(J::Str(s)) => s.clone(),
        Some(other) => ovg_pyjson::dumps_with(other, ovg_pyjson::COMPACT_SORTED),
    }
}

fn py_repr_str(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn reason(code: u16) -> &'static str {
    match code {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

fn http_get(url: &str, tag: &str) -> Result<(u16, Vec<u8>), String> {
    let body = std::env::temp_dir().join(format!("ovg-control-kit-{}-{tag}", std::process::id()));
    let output = Command::new("curl")
        .args(["-sS", "-L", "--max-redirs", "10", "--max-time", "8"])
        .args(["-A", "OpenVietGIS-ControlKit/1.0", "-o"])
        .arg(&body)
        .args(["-w", "%{http_code}", url])
        .output()
        .map_err(|error| format!("<urlopen error {error}>"))?;
    let data = fs::read(&body).unwrap_or_default();
    let _ = fs::remove_file(&body);
    if !output.status.success() {
        return Err(format!(
            "<urlopen error {}>",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let code: u16 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    if code >= 400 {
        return Err(format!("HTTP Error {code}: {}", reason(code)));
    }
    Ok((code, data))
}

fn command_text(program: &str, args: &[&str]) -> Result<(bool, String), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).trim().to_owned(),
    ))
}

fn early(head: &str, rows: Vec<Check>, nonmerged: &[String]) -> (J, Vec<Check>) {
    let report = J::obj(vec![
        ("source_sha", J::s(head)),
        ("checks", checks_json(&rows)),
        (
            "nonmerged_remote_branches",
            J::Arr(nonmerged.iter().map(|b| J::s(b)).collect()),
        ),
    ]);
    (report, rows)
}

fn checks_json(rows: &[Check]) -> J {
    J::Arr(
        rows.iter()
            .map(|r| {
                J::obj(vec![
                    ("check", J::s(&r.check)),
                    ("outcome", J::s(r.outcome)),
                    ("detail", J::s(&r.detail)),
                ])
            })
            .collect(),
    )
}

fn audit(
    repo: &Path,
    release_root: &Path,
    public_root: &Path,
    service: Option<&str>,
    public_url: Option<&str>,
) -> Result<(J, Vec<Check>), String> {
    let mut rows: Vec<Check> = Vec::new();
    let mut record = |code: &str, outcome: &'static str, detail: String| {
        rows.push(Check {
            check: code.to_owned(),
            outcome,
            detail,
        });
    };

    let head = git(repo, &["rev-parse", "refs/heads/main"])?;
    let remote = git(repo, &["rev-parse", "refs/remotes/origin/main"])?;
    record(
        "github_main_vs_local_main",
        if head == remote { "PASS" } else { "FAIL" },
        format!(
            "local main={}, origin/main cached={} (not a fresh fetch)",
            head12(&head),
            head12(&remote)
        ),
    );
    let dirty = git(repo, &["status", "--porcelain"])?;
    record(
        "working_tree",
        if dirty.is_empty() { "PASS" } else { "WARN" },
        if dirty.is_empty() {
            "clean".to_owned()
        } else {
            format!("{} changed paths", dirty.lines().count())
        },
    );
    let nonmerged: Vec<String> = git(repo, &["branch", "-r", "--no-merged", "main"])?
        .lines()
        .map(str::trim)
        .filter(|x| !x.is_empty() && !x.contains("->"))
        .map(str::to_owned)
        .collect();
    record(
        "remote_branches_unmerged",
        if nonmerged.is_empty() { "PASS" } else { "WARN" },
        format!(
            "{} cached remote branches not merged into main; review, do not delete",
            nonmerged.len()
        ),
    );
    let canonical_web = repo.join("apps/web-next").is_dir();
    let legacy_web = repo.join("apps/web").exists();
    record(
        "canonical_frontend",
        if canonical_web && !legacy_web {
            "PASS"
        } else {
            "FAIL"
        },
        if canonical_web && !legacy_web {
            "apps/web-next only".to_owned()
        } else {
            let py = |b: bool| if b { "True" } else { "False" };
            format!(
                "canonical={}, retired_apps_web_present={}",
                py(canonical_web),
                py(legacy_web)
            )
        },
    );

    let link = public_root.join("rewrite");
    if !fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink()) {
        record(
            "public_release_link",
            "FAIL",
            format!("Missing release symlink: {}", link.display()),
        );
        return Ok(early(&head, rows, &nonmerged));
    }
    let web_dir = resolve(&link);
    let release_id = web_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    record(
        "public_release_link",
        "PASS",
        format!("{} -> {}", link.display(), web_dir.display()),
    );
    let release_dir = release_root.join(&release_id);
    let manifest_path = release_dir.join("RELEASE_MANIFEST.json");
    if !manifest_path.is_file() {
        record(
            "release_manifest",
            "FAIL",
            format!("Missing {}", manifest_path.display()),
        );
        return Ok(early(&head, rows, &nonmerged));
    }
    let manifest = ovg_pyjson::parse(
        &fs::read_to_string(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?,
    )
    .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    if manifest.as_object().is_none() {
        return Err("AttributeError: manifest is not an object".to_owned());
    }
    let manifest_sha = manifest.get("git_commit");
    let marker = release_dir.join("RELEASE_COMMIT");
    let marker_sha = if marker.exists() {
        fs::read_to_string(&marker)
            .map_err(|e| format!("{}: {e}", marker.display()))?
            .trim()
            .to_owned()
    } else {
        String::new()
    };
    let sha_text = manifest_sha.map_or(String::new(), |v| py_str(Some(v)));
    let sha_is_text = matches!(manifest_sha, None | Some(J::Str(_)));
    let consistent = sha_is_text
        && sha_text == marker_sha
        && marker_sha == head
        && manifest.get("release_id").and_then(J::as_str) == Some(release_id.as_str());
    record(
        "release_source_pin",
        if consistent { "PASS" } else { "FAIL" },
        format!(
            "manifest={}, marker={}, main={}, release={}",
            head12(&py_str(Some(manifest_sha.unwrap_or(&J::s(""))))),
            head12(&marker_sha),
            head12(&head),
            release_id
        ),
    );
    let frontend = manifest.get("frontend");
    record(
        "release_frontend",
        if frontend.and_then(J::as_str) == Some("apps/web-next") {
            "PASS"
        } else {
            "WARN"
        },
        format!("declared frontend: {}", py_str(frontend)),
    );
    match manifest
        .get("web_files")
        .cloned()
        .unwrap_or(J::Obj(Vec::new()))
    {
        J::Obj(files) => {
            let errors = check_assets(&web_dir, &files);
            record(
                "release_web_hashes",
                if errors.is_empty() { "PASS" } else { "FAIL" },
                format!(
                    "{} checked; {}",
                    files.len(),
                    if errors.is_empty() {
                        "all hashes match".to_owned()
                    } else {
                        errors
                            .iter()
                            .take(10)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("; ")
                    }
                ),
            );
        }
        _ => record(
            "release_web_hashes",
            "FAIL",
            "web_files entry invalid".to_owned(),
        ),
    }
    let index_errors = check_index_assets(&web_dir);
    record(
        "release_html_assets",
        if index_errors.is_empty() {
            "PASS"
        } else {
            "FAIL"
        },
        if index_errors.is_empty() {
            "HTML entrypoint references resolve".to_owned()
        } else {
            index_errors
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        },
    );

    let backend = manifest.get("backend").cloned().unwrap_or_else(|| J::s(""));
    if backend.as_str() == Some("apps/api") {
        let source_api = repo.join("apps/api/openvietgis_api/main.py");
        let release_api = release_dir.join("apps/api/openvietgis_api/main.py");
        let both_match = source_api.is_file()
            && release_api.is_file()
            && sha256_file(&source_api).ok() == sha256_file(&release_api).ok();
        record(
            "release_api_source",
            if both_match { "PASS" } else { "FAIL" },
            if both_match {
                "main.py matches source main".to_owned()
            } else {
                "main.py differs from source main".to_owned()
            },
        );
    } else {
        let shown = match &backend {
            J::Str(s) => py_repr_str(s),
            other => py_str(Some(other)),
        };
        record(
            "release_api_source",
            "WARN",
            format!("Unexpected backend path {shown}"),
        );
    }

    if let Some(service) = service.filter(|s| !s.is_empty()) {
        let (shown_ok, cwd) = command_text(
            "systemctl",
            &["show", service, "-p", "WorkingDirectory", "--value"],
        )?;
        let (_, active) = command_text("systemctl", &["is-active", service])?;
        let expected = resolve(&release_dir).display().to_string();
        let correct = shown_ok && cwd == expected && active == "active";
        record(
            "runtime_service_pinned",
            if correct { "PASS" } else { "FAIL" },
            format!("{service}: cwd={cwd}, expected={expected}, active={active}"),
        );
    } else {
        record(
            "runtime_service_pinned",
            "NOT_VERIFIED",
            "Pass --service to check API deployment".to_owned(),
        );
    }

    if let Some(url) = public_url.filter(|s| !s.is_empty()) {
        let base = url.trim_end_matches('/');
        for (index, route) in ["/", "/app"].into_iter().enumerate() {
            let name = format!("public_web{route}");
            match http_get(&format!("{base}{route}"), &index.to_string()) {
                Ok((status, data)) => {
                    let index_html = web_dir.join("index.html");
                    match fs::read(&index_html) {
                        Ok(expected_html) => {
                            let same = strip_cloudflare_beacon(&data) == expected_html;
                            record(
                                &name,
                                if same { "PASS" } else { "FAIL" },
                                format!(
                                    "HTTP {status}; release index after optional Cloudflare beacon={}",
                                    if same { "yes" } else { "no" }
                                ),
                            );
                        }
                        Err(_) => record(
                            &name,
                            "FAIL",
                            format!(
                                "[Errno 2] No such file or directory: {}",
                                py_repr_str(&index_html.display().to_string())
                            ),
                        ),
                    }
                }
                Err(error) => record(&name, "FAIL", error),
            }
        }
    } else {
        record(
            "public_web",
            "NOT_VERIFIED",
            "Pass --public-url to compare public HTML".to_owned(),
        );
    }

    record(
        "database_migration_runtime",
        "NOT_VERIFIED",
        "Database schema migration/version is not checked by this read-only audit".to_owned(),
    );
    record(
        "functional_acceptance",
        "NOT_VERIFIED",
        "Functional browser, permissions and GIS workflow tests must run separately".to_owned(),
    );
    let report = J::obj(vec![
        ("source_sha", J::s(&head)),
        ("release_id", J::s(&release_id)),
        (
            "nonmerged_remote_branches",
            J::Arr(nonmerged.iter().map(|b| J::s(b)).collect()),
        ),
        ("checks", checks_json(&rows)),
    ]);
    Ok((report, rows))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(
        rest,
        &[
            "repo",
            "release-root",
            "public-root",
            "service",
            "public-url",
        ],
        &["json"],
    ) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let repo = PathBuf::from(parsed.opt("repo").unwrap_or("/opt/openvietgis"));
    let release_root = PathBuf::from(
        parsed
            .opt("release-root")
            .unwrap_or("/opt/openvietgis-releases"),
    );
    let public_root = PathBuf::from(
        parsed
            .opt("public-root")
            .unwrap_or("/var/www/openvietgis-hn019"),
    );
    let (report, rows) = match audit(
        &repo,
        &release_root,
        &public_root,
        parsed.opt("service"),
        parsed.opt("public-url"),
    ) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    if parsed.opt("json").is_some() {
        println!("{}", dumps_with(&report, INDENT2_UTF8));
    } else {
        for row in &rows {
            println!("[{:<12}] {}: {}", row.outcome, row.check, row.detail);
        }
        println!("NOTE: PASS is structural alignment only, not production acceptance.");
    }
    i32::from(rows.iter().any(|row| row.outcome == "FAIL"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn scratch() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ovg-control-kit-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    fn files(items: &[(&str, &str)]) -> Vec<(String, J)> {
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), J::s(v)))
            .collect()
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let long = vec![b'a'; 1000];
        let mut streamed = Sha256::new();
        streamed.update(&long[..1]);
        streamed.update(&long[1..]);
        assert_eq!(hex_lower(&streamed.finish()), sha256_bytes(&long));
    }

    #[test]
    fn release_asset_hashes() {
        let root = scratch();
        fs::create_dir_all(root.join("assets")).unwrap();
        let payload = b"test compiled JS";
        fs::write(root.join("assets/main.js"), payload).unwrap();
        let expected = sha256_bytes(payload);
        assert!(check_assets(&root, &files(&[("assets/main.js", &expected)])).is_empty());
        let bad = check_assets(&root, &files(&[("assets/main.js", "bad")]));
        assert!(bad[0].to_lowercase().contains("checksum mismatch"));
    }

    #[test]
    fn missing_or_escaping_assets() {
        let root = scratch();
        assert!(check_assets(&root, &files(&[("missing.js", "hash")]))[0].contains("Missing asset"));
        assert!(
            check_assets(&root, &files(&[("../secret", "hash")]))[0].contains("escapes web root")
        );
    }

    #[test]
    fn cloudflare_beacon_only_normalization() {
        let html = b"<body>GIS<script src=\"https://static.cloudflareinsights.com/beacon.min.js/123\" data-cf-beacon=\"x\"></script></body>";
        assert_eq!(strip_cloudflare_beacon(html), b"<body>GIS</body>");
        assert_ne!(
            strip_cloudflare_beacon(b"<body>changed</body>"),
            b"<body>GIS</body>"
        );
        let other = b"<body><script src=\"/app.js\"></script></body>";
        assert_eq!(strip_cloudflare_beacon(other), other.to_vec());
        let with_newlines = b"a\r\n<script async src='https://static.cloudflareinsights.com/beacon.min.js/x'>\n</script>\nb";
        assert_eq!(strip_cloudflare_beacon(with_newlines), b"ab");
    }

    #[test]
    fn index_asset_references() {
        let root = scratch();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("assets/main.js"), "ok").unwrap();
        fs::write(
            root.join("index.html"),
            "<script src=\"/rewrite/assets/main.js\"></script>",
        )
        .unwrap();
        assert!(check_index_assets(&root).is_empty());
        fs::remove_file(root.join("assets/main.js")).unwrap();
        assert!(check_index_assets(&root)[0].contains("unavailable file"));
    }
}
