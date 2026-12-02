//! Native `tools/release_consolidation.py`: read-only repository topology and local
//! candidate artifact integrity checks. Neither an artifact manifest nor a successful
//! check constitutes release approval. Also hosts the small helpers the sibling ports
//! (`local_gate`, `backup_restore`) share: SHA-256 hashing, `git`, CPython-default JSON.
//!
//! UNVERIFIED: not compiled or run.
//!
//! shortcut: `git` failures print a CPython-like `Command ... returned non-zero exit
//! status N.` message, not a traceback; exit code is 1 as for an uncaught exception.

use crate::args;
use crate::fsutil::rel_posix;
use ovg_pyjson::{dumps, dumps_with, same, COMPACT_SORTED, J};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const LOCKS: [&str; 3] = ["pnpm-lock.yaml", "apps/api/uv.lock", "apps/mcp-rust/Cargo.lock"];
pub const PLUGIN: &str = "downloads/openvietgis_connector-1.0.0.zip";

/// Injectable `git -C <repo> <args>` (CPython tests monkeypatched `rc.git`).
pub type GitFn<'a> = &'a dyn Fn(&Path, &[&str]) -> Result<String, String>;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Python `repr(list[str])` for error messages.
pub fn py_list_repr(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|s| format!("'{s}'")).collect();
    format!("[{}]", quoted.join(", "))
}

pub fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let mut argv = vec![
        "git".to_owned(),
        "-C".to_owned(),
        repo.display().to_string(),
    ];
    argv.extend(args.iter().map(|s| (*s).to_owned()));
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Command '{}' returned non-zero exit status {}.",
            py_list_repr(&argv),
            out.status.code().unwrap_or(-1)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// SHA-256 hex digest and byte count of a stream.
pub fn sha256_stream(reader: &mut impl Read) -> io::Result<(String, u64)> {
    let mut sha = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut size = 0u64;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            return Ok((hex(&sha.finalize()), size));
        }
        sha.update(&buffer[..n]);
        size += n as u64;
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut handle = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    sha256_stream(&mut handle)
        .map(|(digest, _)| digest)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Every entry below `root` (files, directories, symlinks), component-wise sorted like
/// CPython `sorted(root.rglob("*"))`. Symlinked directories are listed, never entered.
/// An unreadable directory is an error (CPython's rglob skipped it silently).
pub fn rglob_all(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let reader =
            fs::read_dir(&directory).map_err(|e| format!("{}: {e}", directory.display()))?;
        for entry in reader {
            let entry = entry.map_err(|e| format!("{}: {e}", directory.display()))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
            if kind.is_dir() {
                stack.push(entry.path());
            }
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// `json.dumps(value)` with CPython's default `(", ", ": ")` separators, no indent,
/// `ensure_ascii=True`, optionally `sort_keys=True`. ovg-pyjson only ships the indent
/// and compact presets, so the container layer lives here and scalars delegate.
pub fn dumps_default(value: &J, sort_keys: bool) -> String {
    match value {
        J::Arr(items) => {
            let parts: Vec<String> = items.iter().map(|v| dumps_default(v, sort_keys)).collect();
            format!("[{}]", parts.join(", "))
        }
        J::Obj(entries) => {
            let mut ordered: Vec<&(String, J)> = entries.iter().collect();
            if sort_keys {
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
            }
            let parts: Vec<String> = ordered
                .into_iter()
                .map(|(k, v)| {
                    format!(
                        "{}: {}",
                        dumps_with(&J::s(k), COMPACT_SORTED),
                        dumps_default(v, sort_keys)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        scalar => dumps_with(scalar, COMPACT_SORTED),
    }
}

/// Sorted `relative-path -> sha256` of every regular file below the built web root.
pub fn artifact_hashes(root: &Path) -> Result<Vec<(String, String)>, String> {
    if !root.is_dir() || is_symlink(root) {
        return Err("Expected a real artifact directory".to_owned());
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for path in rglob_all(root)? {
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("Unexpected artifact symlink: {}", path.display()));
        }
        if meta.is_file() {
            files.push((rel_posix(root, &path), hash_file(&path)?));
        }
    }
    let lookup = |name: &str| {
        files
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    let sum_name = format!("{PLUGIN}.sha256");
    let (Some(_), Some(plugin_hash), Some(_)) =
        (lookup("index.html"), lookup(PLUGIN), lookup(&sum_name))
    else {
        return Err("Missing frontend entrypoint or connector artifact".to_owned());
    };
    let text = fs::read(root.join(&sum_name))
        .map_err(|e| e.to_string())
        .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))?;
    let base = Path::new(PLUGIN)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if text.split_whitespace().collect::<Vec<_>>() != [plugin_hash.as_str(), base.as_str()] {
        return Err("Connector checksum mismatch".to_owned());
    }
    Ok(files)
}

pub fn files_json(files: &[(String, String)]) -> J {
    J::Obj(files.iter().map(|(k, v)| (k.clone(), J::s(v))).collect())
}

fn lock_hashes(repo: &Path) -> Result<Vec<(String, String)>, String> {
    LOCKS
        .iter()
        .map(|name| Ok(((*name).to_owned(), hash_file(&repo.join(name))?)))
        .collect()
}

fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn snapshot_with(g: GitFn, repo: &Path, candidate: &str) -> Result<J, String> {
    let candidate = g(
        repo,
        &["rev-parse", "--verify", &format!("{candidate}^{{commit}}")],
    )?;
    let mut refs = Vec::new();
    let listing = g(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    for line in listing.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [name, sha] = parts[..] else {
            return Err(format!("unexpected for-each-ref line: {line}"));
        };
        if name.ends_with("/HEAD") {
            continue;
        }
        let counts = g(
            repo,
            &[
                "rev-list",
                "--left-right",
                "--count",
                &format!("{candidate}...{sha}"),
            ],
        )?;
        let numbers: Vec<i64> = counts
            .split_whitespace()
            .map(|n| {
                n.parse()
                    .map_err(|_| format!("invalid rev-list count: {counts}"))
            })
            .collect::<Result<_, _>>()?;
        let [behind, ahead] = numbers[..] else {
            return Err(format!("invalid rev-list count: {counts}"));
        };
        refs.push(J::obj(vec![
            ("ref", J::s(name)),
            ("sha", J::s(sha)),
            ("behind_candidate", J::i(behind)),
            ("ahead_candidate", J::i(ahead)),
            (
                "disposition",
                J::s(if ahead != 0 {
                    "RETAIN_REVIEW"
                } else {
                    "ANCESTRY_INCLUDED"
                }),
            ),
        ]));
    }
    let mut worktrees = Vec::new();
    for block in g(repo, &["worktree", "list", "--porcelain"])?.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let first = lines.first().ok_or("empty worktree block")?;
        let path = first.strip_prefix("worktree ").unwrap_or(first);
        let pick = |prefix: &str| {
            lines
                .iter()
                .find_map(|l| l.strip_prefix(prefix))
                .map_or(J::Null, J::s)
        };
        let changed = if Path::new(path).is_dir() {
            J::i(
                g(Path::new(path), &["status", "--porcelain"])?
                    .lines()
                    .count() as i64,
            )
        } else {
            J::Null
        };
        worktrees.push(J::obj(vec![
            ("path", J::s(path)),
            ("head", pick("HEAD ")),
            ("branch", pick("branch ")),
            ("changed_paths", changed),
        ]));
    }
    Ok(J::obj(vec![
        ("candidate", J::s(&candidate)),
        ("refs", J::Arr(refs)),
        ("worktrees", J::Arr(worktrees)),
        ("cleanup_authorized", J::Bool(false)),
    ]))
}

pub fn candidate_manifest_with(
    g: GitFn,
    repo: &Path,
    dist: &Path,
    migration_head: &str,
) -> Result<J, String> {
    if !g(repo, &["status", "--porcelain"])?.is_empty() {
        return Err("Candidate tracked/untracked tree must be clean".to_owned());
    }
    let source = g(repo, &["rev-parse", "HEAD"])?;
    if !is_sha(&source) || migration_head.is_empty() {
        return Err("Invalid candidate or missing migration head".to_owned());
    }
    Ok(J::obj(vec![
        ("source_sha", J::s(&source)),
        ("frontend", J::s("apps/web-next")),
        ("backend", J::s("apps/api")),
        ("mcp", J::s("apps/mcp-rust")),
        ("migration_graph_head", J::s(migration_head)),
        ("lockfiles", files_json(&lock_hashes(repo)?)),
        ("web_files", files_json(&artifact_hashes(dist)?)),
        ("status", J::s("LOCAL_ARTIFACT_INVENTORY_ONLY")),
        ("production_approved", J::Bool(false)),
    ]))
}

pub fn verify_manifest_with(
    g: GitFn,
    repo: &Path,
    dist: &Path,
    manifest: &J,
) -> Result<Vec<String>, String> {
    let mut errors = Vec::new();
    if manifest.get("status").and_then(J::as_str) != Some("LOCAL_ARTIFACT_INVENTORY_ONLY")
        || manifest.get("production_approved") != Some(&J::Bool(false))
    {
        errors.push("Invalid non-production status".to_owned());
    }
    if manifest.get("source_sha").and_then(J::as_str)
        != Some(g(repo, &["rev-parse", "HEAD"])?.as_str())
    {
        errors.push("Source SHA mismatch".to_owned());
    }
    if !g(repo, &["status", "--porcelain"])?.is_empty() {
        errors.push("Candidate tree is dirty".to_owned());
    }
    let locks = files_json(&lock_hashes(repo)?);
    if !manifest.get("lockfiles").is_some_and(|v| same(v, &locks)) {
        errors.push("Dependency lock mismatch".to_owned());
    }
    match artifact_hashes(dist) {
        Ok(files) => {
            if !manifest
                .get("web_files")
                .is_some_and(|v| same(v, &files_json(&files)))
            {
                errors.push("Artifact set or hash mismatch".to_owned());
            }
        }
        Err(message) => errors.push(message),
    }
    Ok(errors)
}

fn fail(error: &str) -> i32 {
    eprintln!("error: {error}");
    1
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(
        rest,
        &["repo", "candidate", "dist", "record", "migration-head"],
        &[],
    ) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("usage: ovg-ops release-consolidation --repo REPO {{refs|manifest|verify}} ...\nerror: {error}");
            return 2;
        }
    };
    let action = parsed.positional.first().map(String::as_str);
    let needs: &[&str] = match action {
        Some("refs") => &["repo", "candidate"],
        Some("manifest") => &["repo", "dist", "record", "migration-head"],
        Some("verify") => &["repo", "dist", "record"],
        _ => {
            eprintln!("usage: ovg-ops release-consolidation --repo REPO {{refs|manifest|verify}} ...\nerror: the following arguments are required: action");
            return 2;
        }
    };
    for name in needs {
        if let Err(error) = parsed.req(name) {
            eprintln!("error: {error}");
            return 2;
        }
    }
    let path = |name: &str| PathBuf::from(parsed.opt(name).unwrap_or_default());
    let repo = path("repo");
    match action {
        Some("refs") => {
            match snapshot_with(&git, &repo, parsed.opt("candidate").unwrap_or_default()) {
                Ok(value) => {
                    println!("{}", dumps(&value));
                    0
                }
                Err(error) => fail(&error),
            }
        }
        Some("manifest") => {
            let result = match candidate_manifest_with(
                &git,
                &repo,
                &path("dist"),
                parsed.opt("migration-head").unwrap_or_default(),
            ) {
                Ok(value) => value,
                Err(error) => return fail(&error),
            };
            // Refuse to replace existing evidence.
            let written = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path("record"))
                .and_then(|mut handle| {
                    handle.write_all(format!("{}\n", dumps(&result)).as_bytes())
                });
            match written {
                Ok(()) => 0,
                Err(error) => fail(&format!("{}: {error}", path("record").display())),
            }
        }
        _ => {
            let manifest = fs::read(path("record"))
                .map_err(|e| e.to_string())
                .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
                .and_then(|text| ovg_pyjson::parse(&text));
            let manifest = match manifest {
                Ok(value) => value,
                Err(error) => return fail(&error),
            };
            match verify_manifest_with(&git, &repo, &path("dist"), &manifest) {
                Ok(errors) => {
                    let report = J::obj(vec![
                        (
                            "integrity_errors",
                            J::Arr(errors.iter().map(|e| J::s(e)).collect()),
                        ),
                        ("production_approved", J::Bool(false)),
                    ]);
                    println!("{}", dumps_default(&report, false));
                    i32::from(!errors.is_empty())
                }
                Err(error) => fail(&error),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Fresh empty directory below the OS temp dir (no tempfile crate in the lock graph of this tool).
    pub fn scratch(name: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ovg-ops-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::scratch;
    use super::*;

    fn fixture(root: &Path) {
        fs::create_dir(root.join("downloads")).unwrap();
        fs::write(root.join("index.html"), "test").unwrap();
        fs::write(root.join(PLUGIN), b"zip fixture").unwrap();
        let digest = sha256_hex(b"zip fixture");
        fs::write(
            root.join(format!("{PLUGIN}.sha256")),
            format!("{digest}  openvietgis_connector-1.0.0.zip\n"),
        )
        .unwrap();
    }

    #[test]
    fn artifact_set() {
        let dir = scratch("cons-set");
        fixture(&dir);
        assert_eq!(artifact_hashes(&dir).unwrap().len(), 3);
        fs::write(dir.join("extra.js"), "extra").unwrap();
        assert_eq!(artifact_hashes(&dir).unwrap().len(), 4);
    }

    #[test]
    fn connector_mismatch() {
        let dir = scratch("cons-mismatch");
        fixture(&dir);
        fs::write(dir.join(PLUGIN), b"changed").unwrap();
        assert!(artifact_hashes(&dir).unwrap_err().contains("checksum"));
    }

    #[test]
    fn missing_connector() {
        let dir = scratch("cons-missing");
        fs::write(dir.join("index.html"), "test").unwrap();
        assert!(artifact_hashes(&dir).unwrap_err().contains("Missing"));
    }

    #[cfg(unix)]
    #[test]
    fn symlink() {
        let dir = scratch("cons-symlink");
        fixture(&dir);
        std::os::unix::fs::symlink(dir.join("index.html"), dir.join("alias")).unwrap();
        assert!(artifact_hashes(&dir).unwrap_err().contains("symlink"));
    }

    #[test]
    fn manifest_drift() {
        let base = scratch("cons-drift");
        let repo = base.join("repo");
        for name in LOCKS {
            let path = repo.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "locked").unwrap();
        }
        let dist = base.join("dist");
        fs::create_dir(&dist).unwrap();
        fixture(&dist);
        let fake = |_: &Path, args: &[&str]| -> Result<String, String> {
            Ok(if args[0] == "status" {
                String::new()
            } else {
                "a".repeat(40)
            })
        };
        let manifest = candidate_manifest_with(&fake, &repo, &dist, "0042").unwrap();
        assert!(verify_manifest_with(&fake, &repo, &dist, &manifest)
            .unwrap()
            .is_empty());
        fs::write(dist.join("index.html"), "tampered").unwrap();
        let errors = verify_manifest_with(&fake, &repo, &dist, &manifest).unwrap();
        assert!(errors.contains(&"Artifact set or hash mismatch".to_owned()));
        fs::write(repo.join(LOCKS[0]), "changed").unwrap();
        let errors = verify_manifest_with(&fake, &repo, &dist, &manifest).unwrap();
        assert!(errors.contains(&"Dependency lock mismatch".to_owned()));
    }

    #[test]
    fn default_separators_match_cpython() {
        let value = ovg_pyjson::parse("{\"b\": [1, \"\u{e9}\"], \"a\": {}}").unwrap();
        assert_eq!(
            dumps_default(&value, true),
            "{\"a\": {}, \"b\": [1, \"\\u00e9\"]}"
        );
        assert_eq!(
            dumps_default(&value, false),
            "{\"b\": [1, \"\\u00e9\"], \"a\": {}}"
        );
    }
}
