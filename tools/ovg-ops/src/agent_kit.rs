//! Native `tools/agent_kit.py` and `tools/agent_kit_v8i.py`: safe, dependency-light
//! Spec Kit worktree dispatcher. Prepares isolated worktrees and task contracts for five
//! agents; optional local execution uses an already-authenticated CLI and never touches
//! production. No implicit deploy, push, merge, credential transfer or destructive cleanup.
//!
//! The two scripts differ only in track table, default base/root/repo and the order of
//! the codex `--ask-for-approval never` flags, so one engine serves both subcommands
//! (`agent-kit`, `agent-kit-v8i`).
//!
//! shortcut: `--help` prints a short usage text, not argparse's generated help, and
//! argparse option-prefix abbreviations (`--exec`) are not accepted.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::control_kit::resolve;
use ovg_pyjson::{dumps_with, INDENT2_UTF8, J};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MANIFEST_NAME: &str = "agentkit-manifest.json";

pub struct Cfg {
    tracks: &'static [(&'static str, &'static str, &'static str)],
    base: &'static str,
    root: &'static str,
    repo: &'static str,
    /// v8i places `--ask-for-approval never` before `exec`; the base kit after `--sandbox`.
    approval_first: bool,
}

pub const CONTROL: Cfg = Cfg {
    tracks: &[
        ("git", "01-git-governance.md", "Git and branch inventory"),
        (
            "frontend",
            "02-frontend-parity.md",
            "Frontend parity and canonical routing",
        ),
        (
            "backend",
            "03-api-plugin-migrations.md",
            "API, data, migration and plugin boundaries",
        ),
        (
            "release",
            "04-release-rollback.md",
            "Release provenance and rollback",
        ),
        (
            "qa",
            "05-qa-acceptance.md",
            "Test coverage and CI quality gates",
        ),
    ],
    base: "maintenance/control-kit-20261123",
    root: "/opt/openvietgis-agent-worktrees",
    repo: "/opt/openvietgis-control-kit-20261123",
    approval_first: false,
};

pub const V8I: Cfg = Cfg {
    tracks: &[
        (
            "windows",
            "01-windows-com.md",
            "V8i COM adapter and Windows capability matrix",
        ),
        (
            "backend",
            "02-backend-security.md",
            "Device pairing, preview-only API, security and RLS",
        ),
        (
            "frontend",
            "03-frontend.md",
            "Third-party connector UI and status",
        ),
        ("qa", "04-qa.md", "Snapshot, CRS and cross-tenant QA"),
        (
            "release",
            "05-release.md",
            "Provenance, rollback, release acceptance",
        ),
    ],
    base: "feature/025-microstation-v8i-bridge",
    root: "/opt/openvietgis-v8i-agent-worktrees",
    repo: "/opt/openvietgis-v8i-bridge",
    approval_first: true,
};

/// `Blocked` is the script's `AgentKitError` (exit 2); `Crash` is an uncaught Python
/// exception (exit 1).
#[derive(Debug)]
pub enum Fail {
    Blocked(String),
    Crash(String),
}

type R<T> = Result<T, Fail>;

fn blocked<T>(message: impl Into<String>) -> R<T> {
    Err(Fail::Blocked(message.into()))
}

fn crash<E: std::fmt::Display>(error: E) -> Fail {
    Fail::Crash(error.to_string())
}

fn git(repo: &Path, args: &[&str]) -> R<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(crash)?;
    if !output.status.success() {
        return blocked(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

// ---------------------------------------------------------------- JSON helpers

fn set(entries: &mut Vec<(String, J)>, key: &str, value: J) {
    match entries.iter().position(|entry| entry.0 == key) {
        Some(at) => entries[at].1 = value,
        None => entries.push((key.to_owned(), value)),
    }
}

fn entries_mut(value: &mut J) -> R<&mut Vec<(String, J)>> {
    match value {
        J::Obj(entries) => Ok(entries),
        _ => Err(Fail::Crash(
            "TypeError: manifest entry is not an object".to_owned(),
        )),
    }
}

fn tracks_mut(manifest: &mut J) -> R<&mut Vec<(String, J)>> {
    let entries = entries_mut(manifest)?;
    let slot = entries
        .iter_mut()
        .find(|entry| entry.0 == "tracks")
        .ok_or_else(|| Fail::Crash("KeyError: 'tracks'".to_owned()))?;
    entries_mut(&mut slot.1)
}

fn read_manifest(file: &Path) -> R<J> {
    let text = fs::read_to_string(file).map_err(crash)?;
    ovg_pyjson::parse(&text).map_err(|e| Fail::Crash(format!("{}: {e}", file.display())))
}

fn write_manifest(file: &Path, manifest: &J) -> R<()> {
    fs::write(file, dumps_with(manifest, INDENT2_UTF8) + "\n").map_err(crash)
}

/// `datetime.now(UTC).isoformat()`.
fn utc_now_iso() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (secs, micros) = (now.as_secs() as i64, now.subsec_micros());
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let fraction = if micros == 0 {
        String::new()
    } else {
        format!(".{micros:06}")
    };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{fraction}+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---------------------------------------------------------------- commands

pub fn prepare(cfg: &Cfg, repo: &Path, root: &Path, base: &str, suffix: &str) -> R<J> {
    let repo = resolve(repo);
    let root = resolve(root);
    if root == repo || root.starts_with(&repo) || repo.starts_with(&root) {
        return blocked("Worktree root and source repo must be separate.");
    }
    if !repo.join("docs/agents").is_dir() {
        return blocked("Missing docs/agents task contracts in selected repo.");
    }
    if !git(&repo, &["status", "--porcelain"])?.is_empty() {
        return blocked("Refusing to prepare from a dirty source worktree.");
    }
    let base_sha = git(
        &repo,
        &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
    )?;
    fs::create_dir_all(&root).map_err(crash)?;
    let manifest_file = root.join(MANIFEST_NAME);
    let mut manifest = if manifest_file.exists() {
        let manifest = read_manifest(&manifest_file)?;
        if manifest.get("base_sha").and_then(J::as_str) != Some(base_sha.as_str())
            || manifest.get("base").and_then(J::as_str) != Some(base)
        {
            return blocked("Existing manifest targets a different base; no rewrite.");
        }
        manifest
    } else {
        J::obj(vec![
            ("schema", J::i(1)),
            ("base", J::s(base)),
            ("base_sha", J::s(&base_sha)),
            ("source_repo", J::s(&repo.display().to_string())),
            ("created_utc", J::s(&utc_now_iso())),
            ("tracks", J::Obj(Vec::new())),
        ])
    };

    for (name, prompt, title) in cfg.tracks {
        let branch = format!("agentkit/{name}-{suffix}");
        let path = root.join(name);
        let path_text = path.display().to_string();
        if let Some((_, expected)) = tracks_mut(&mut manifest)?.iter().find(|e| e.0 == *name) {
            let same = expected.get("path").and_then(J::as_str) == Some(path_text.as_str())
                && expected.get("branch").and_then(J::as_str) == Some(branch.as_str());
            if !same {
                return blocked(format!("Existing manifest conflict for {name}"));
            }
        }
        if path.exists() {
            if !path.join(".git").exists() {
                return blocked(format!(
                    "Refusing to use existing non-worktree path: {path_text}"
                ));
            }
            let active = git(&path, &["branch", "--show-current"])?;
            if active != branch {
                return blocked(format!(
                    "Wrong branch in {path_text}: {active}, expected {branch}"
                ));
            }
        } else {
            if !git(&repo, &["branch", "--list", &branch])?.is_empty() {
                return blocked(format!(
                    "Branch {branch} already exists; refusing to guess ownership."
                ));
            }
            git(&repo, &["worktree", "add", "-b", &branch, &path_text, base])?;
        }
        let task_file = path.join("docs/agents").join(prompt);
        if !task_file.is_file() {
            return blocked(format!("Missing task contract: {}", task_file.display()));
        }
        let entry = J::obj(vec![
            ("title", J::s(title)),
            ("branch", J::s(&branch)),
            ("path", J::s(&path_text)),
            ("task", J::s(&format!("docs/agents/{prompt}"))),
            ("base_sha", J::s(&base_sha)),
        ]);
        set(tracks_mut(&mut manifest)?, name, entry);
        // Save completed entries incrementally; safe to re-run after interrupted prep.
        write_manifest(&manifest_file, &manifest)?;
    }
    Ok(manifest)
}

pub fn describe(root: &Path) -> R<J> {
    let manifest_file = resolve(root).join(MANIFEST_NAME);
    if !manifest_file.is_file() {
        return blocked(format!(
            "No agentkit manifest at {}",
            manifest_file.display()
        ));
    }
    let mut manifest = read_manifest(&manifest_file)?;
    let base_sha = manifest
        .get("base_sha")
        .and_then(J::as_str)
        .ok_or_else(|| Fail::Crash("KeyError: 'base_sha'".to_owned()))?
        .to_owned();
    for (_, track) in tracks_mut(&mut manifest)?.iter_mut() {
        let path = PathBuf::from(
            track
                .get("path")
                .and_then(J::as_str)
                .ok_or_else(|| Fail::Crash("KeyError: 'path'".to_owned()))?,
        );
        let entries = entries_mut(track)?;
        if !path.is_dir() {
            set(entries, "status", J::s("MISSING"));
            continue;
        }
        match probe(&path, &base_sha, entries) {
            Ok(()) => {}
            Err(Fail::Blocked(_)) => set(entries, "status", J::s("ERROR")),
            Err(other) => return Err(other),
        }
    }
    Ok(manifest)
}

/// Fills head/dirty_paths/commits_ahead/status; a partial failure leaves earlier keys.
fn probe(path: &Path, base_sha: &str, entries: &mut Vec<(String, J)>) -> R<()> {
    set(
        entries,
        "head",
        J::s(&git(path, &["rev-parse", "--short=12", "HEAD"])?),
    );
    let dirty = git(path, &["status", "--porcelain"])?.lines().count() as i64;
    set(entries, "dirty_paths", J::i(dirty));
    let ahead = git(path, &["rev-list", "--count", &format!("{base_sha}..HEAD")])?
        .parse::<i64>()
        .map_err(|_| Fail::Blocked("invalid literal for int()".to_owned()))?;
    set(entries, "commits_ahead", J::i(ahead));
    set(
        entries,
        "status",
        J::s(if dirty != 0 || ahead != 0 {
            "HAS_CHANGES"
        } else {
            "READY"
        }),
    );
    Ok(())
}

fn which(program: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_owned())
            .split(';')
            .map(str::to_owned)
            .chain([String::new()])
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&paths).any(|dir| {
        extensions
            .iter()
            .any(|ext| dir.join(format!("{program}{ext}")).is_file())
    })
}

pub fn run_agent(
    cfg: &Cfg,
    root: &Path,
    track: &str,
    engine: &str,
    execute: bool,
    timeout: u64,
) -> R<i32> {
    let manifest = describe(root)?;
    let item = manifest
        .get("tracks")
        .and_then(|tracks| tracks.get(track))
        .ok_or_else(|| Fail::Blocked(format!("Unknown track {track}")))?;
    let path = PathBuf::from(item.get("path").and_then(J::as_str).unwrap_or_default());
    let task_rel = item.get("task").and_then(J::as_str).unwrap_or_default();
    let task = fs::read_to_string(path.join(task_rel)).map_err(crash)?;
    let context = "\n\nCRITICAL execution rules: operate only in this assigned worktree. \
Do not push, deploy, merge, reset, clean, delete branches, alter real \
databases, install dependencies or run heavy builds. \
No secrets; document findings with paths and verification status. \
Follow the task contract above and existing CLAUDE.md / Constitution. \
For code changes keep diffs small, focused, tested where lightweight.\n";
    let path_text = path.display().to_string();
    let command: Vec<String> = if engine == "codex" {
        let mut argv = vec!["codex", "--no-daemon"];
        if cfg.approval_first {
            argv.extend(["--ask-for-approval", "never"]);
        }
        argv.extend([
            "exec",
            "-C",
            path_text.as_str(),
            "--sandbox",
            "workspace-write",
        ]);
        if !cfg.approval_first {
            argv.extend(["--ask-for-approval", "never"]);
        }
        argv.extend(["--ephemeral", "-"]);
        argv.into_iter().map(str::to_owned).collect()
    } else {
        [
            "claude",
            "-p",
            "--permission-mode",
            "acceptEdits",
            "--max-turns",
            "20",
            "--output-format",
            "text",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
    };
    if !execute {
        let dry = J::obj(vec![
            ("track", J::s(track)),
            ("engine", J::s(engine)),
            ("cwd", J::s(&path_text)),
            ("command", J::Arr(command.iter().map(|c| J::s(c)).collect())),
            ("execution", J::s("DRY_RUN")),
            ("task", J::s(task_rel)),
        ]);
        println!("{}", dumps_with(&dry, INDENT2_UTF8));
        return Ok(0);
    }
    if !which(&command[0]) {
        return blocked(format!(
            "{} not found; install and authenticate CLI locally. Do not copy credentials from another host.",
            command[0]
        ));
    }
    let resolved_root = resolve(root);
    let lock = resolved_root.join(".agentkit-single-run.lock");
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut stream = match options.open(&lock) {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return blocked("Another agent run is recorded; review lock owner.");
        }
        Err(error) => return Err(crash(error)),
    };
    let result = (|| -> R<i32> {
        writeln!(
            stream,
            "track={track}, engine={engine}, pid={}",
            std::process::id()
        )
        .map_err(crash)?;
        let logs = resolved_root.join("logs");
        if let Err(error) = fs::create_dir(&logs) {
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(crash(error));
            }
        }
        let output = logs.join(format!("{track}-{engine}.log"));
        // The authenticated CLI is local to the executor. No tokens in arguments or logs.
        let log = fs::File::create(&output).map_err(crash)?;
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .current_dir(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(log.try_clone().map_err(crash)?))
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(crash)?;
        let input = format!("{task}{context}");
        let mut stdin = child.stdin.take().expect("piped stdin");
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(crash)? {
                break status;
            }
            if started.elapsed() >= Duration::from_secs(timeout) {
                let _ = child.kill();
                let _ = child.wait();
                return blocked(format!(
                    "Agent timed out after {timeout}s; inspect {}",
                    output.display()
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = writer.join();
        let code = status.code().unwrap_or(-1);
        println!(
            "track={track}, engine={engine}, exit={code}, log={}",
            output.display()
        );
        Ok(code)
    })();
    // The lock is created exclusively by this process and removed only here.
    drop(stream);
    let _ = fs::remove_file(&lock);
    result
}

// ---------------------------------------------------------------- CLI

const USAGE: &str = "usage: ovg-ops agent-kit{-v8i} {prepare|status|run} [options]
  prepare [--repo P] [--root P] [--base B] [--suffix S]   create five isolated worktrees
  status  [--root P]                                      read worktree state; no writes
  run     [--root P] --track T [--engine codex|claude] [--execute] [--timeout N]";

fn main_with(cfg: &Cfg, rest: &[String]) -> i32 {
    let Some((cmd, tail)) = rest.split_first() else {
        eprintln!("{USAGE}\nerror: the following arguments are required: cmd");
        return 2;
    };
    if matches!(cmd.as_str(), "-h" | "--help") {
        println!("{USAGE}");
        return 0;
    }
    let usage_error = |message: String| {
        eprintln!("{USAGE}\nerror: {message}");
        2
    };
    let parsed = match cmd.as_str() {
        "prepare" => args::parse(tail, &["repo", "root", "base", "suffix"], &[]),
        "status" => args::parse(tail, &["root"], &[]),
        "run" => args::parse(tail, &["root", "track", "engine", "timeout"], &["execute"]),
        other => return usage_error(format!("argument cmd: invalid choice: '{other}'")),
    };
    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return usage_error(error),
    };
    let root = PathBuf::from(parsed.opt("root").unwrap_or(cfg.root));
    let outcome: R<i32> = match cmd.as_str() {
        "prepare" => {
            let repo = PathBuf::from(parsed.opt("repo").unwrap_or(cfg.repo));
            prepare(
                cfg,
                &repo,
                &root,
                parsed.opt("base").unwrap_or(cfg.base),
                parsed.opt("suffix").unwrap_or("20261123"),
            )
            .map(|manifest| {
                if let Some(J::Obj(tracks)) = manifest.get("tracks") {
                    for (key, item) in tracks {
                        println!(
                            "PREPARED {key}: {} [{}]",
                            item.get("path").and_then(J::as_str).unwrap_or_default(),
                            item.get("branch").and_then(J::as_str).unwrap_or_default()
                        );
                    }
                }
                0
            })
        }
        "status" => describe(&root).map(|manifest| {
            println!("{}", dumps_with(&manifest, INDENT2_UTF8));
            0
        }),
        _ => {
            let mut names: Vec<&str> = cfg.tracks.iter().map(|t| t.0).collect();
            names.sort_unstable();
            let track = match parsed.req("track") {
                Ok(track) if names.contains(&track) => track,
                Ok(track) => {
                    return usage_error(format!(
                        "argument --track: invalid choice: '{track}' (choose from {})",
                        names.join(", ")
                    ))
                }
                Err(error) => return usage_error(error),
            };
            let engine = parsed.opt("engine").unwrap_or("codex");
            if !matches!(engine, "codex" | "claude") {
                return usage_error(format!("argument --engine: invalid choice: '{engine}'"));
            }
            let timeout = match parsed.opt("timeout") {
                None => 1200,
                Some(text) => match text.trim().parse::<u64>() {
                    Ok(value) => value,
                    Err(_) => {
                        return usage_error("argument --timeout: invalid int value".to_owned())
                    }
                },
            };
            run_agent(
                cfg,
                &root,
                track,
                engine,
                parsed.opt("execute").is_some(),
                timeout,
            )
        }
    };
    match outcome {
        Ok(code) => code,
        Err(Fail::Blocked(message)) => {
            eprintln!("BLOCKED: {message}");
            2
        }
        Err(Fail::Crash(message)) => {
            eprintln!("{message}");
            1
        }
    }
}

pub fn run(rest: &[String]) -> i32 {
    main_with(&CONTROL, rest)
}

pub fn run_v8i(rest: &[String]) -> i32 {
    main_with(&V8I, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Fixture {
        repo: PathBuf,
        root: PathBuf,
    }

    fn sh(cwd: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(cwd)
            .args(args)
            .output()
            .expect("git");
        assert!(status.status.success(), "git {args:?} failed");
    }

    fn fixture() -> Fixture {
        static N: AtomicU32 = AtomicU32::new(0);
        let parent = std::env::temp_dir().join(format!(
            "ovg-agent-kit-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let repo = parent.join("repo");
        fs::create_dir_all(repo.join("docs/agents")).unwrap();
        sh(&repo, &["init", "-b", "main"]);
        sh(&repo, &["config", "user.email", "unit-test@example.test"]);
        sh(&repo, &["config", "user.name", "AgentKit Tests"]);
        for (_, filename, _) in CONTROL.tracks {
            fs::write(repo.join("docs/agents").join(filename), "# Test task\n").unwrap();
        }
        sh(&repo, &["add", "."]);
        sh(&repo, &["commit", "-m", "fixture"]);
        sh(&repo, &["branch", CONTROL.base]);
        Fixture {
            root: parent.join("worktrees"),
            repo,
        }
    }

    fn blocked_text(result: R<J>) -> String {
        match result {
            Err(Fail::Blocked(message)) => message,
            other => panic!("expected Blocked, got {other:?}"),
        }
    }

    #[test]
    fn create_five_isolated_worktrees_and_idempotence() {
        let f = fixture();
        let result = prepare(&CONTROL, &f.repo, &f.root, CONTROL.base, "20261123").unwrap();
        let keys: Vec<&String> = match result.get("tracks") {
            Some(J::Obj(tracks)) => tracks.iter().map(|t| &t.0).collect(),
            _ => panic!("no tracks"),
        };
        assert_eq!(keys.len(), CONTROL.tracks.len());
        let again = prepare(&CONTROL, &f.repo, &f.root, CONTROL.base, "20261123").unwrap();
        assert_eq!(again.get("base_sha"), result.get("base_sha"));
        let snap = describe(&f.root).unwrap();
        let Some(J::Obj(tracks)) = snap.get("tracks") else {
            panic!("no tracks")
        };
        for (_, track) in tracks {
            assert_eq!(track.get("status").and_then(J::as_str), Some("READY"));
            assert_eq!(track.get("commits_ahead").and_then(J::as_i64), Some(0));
            let task = PathBuf::from(track.get("path").and_then(J::as_str).unwrap())
                .join(track.get("task").and_then(J::as_str).unwrap());
            assert!(task.is_file());
        }
        assert_eq!(
            run_agent(&CONTROL, &f.root, "frontend", "codex", false, 10).unwrap(),
            0
        );
    }

    #[test]
    fn dirty_source_is_rejected() {
        let f = fixture();
        fs::write(f.repo.join("untracked.txt"), "do not touch").unwrap();
        let message = blocked_text(prepare(
            &CONTROL,
            &f.repo,
            &f.root,
            CONTROL.base,
            "20261123",
        ));
        assert!(message.contains("dirty source"));
    }

    #[test]
    fn nested_worktree_root_is_rejected() {
        let f = fixture();
        let message = blocked_text(prepare(
            &CONTROL,
            &f.repo,
            &f.repo.join("sub"),
            CONTROL.base,
            "20261123",
        ));
        assert!(message.contains("separate"));
    }

    #[test]
    fn existing_unrelated_path_is_not_overwritten() {
        let f = fixture();
        fs::create_dir_all(f.root.join("git")).unwrap();
        fs::write(f.root.join("git/personal.txt"), "keep").unwrap();
        let message = blocked_text(prepare(
            &CONTROL,
            &f.repo,
            &f.root,
            CONTROL.base,
            "20261123",
        ));
        assert!(message.contains("non-worktree"));
        assert_eq!(
            fs::read_to_string(f.root.join("git/personal.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn v8i_codex_flag_order_differs() {
        const { assert!(V8I.approval_first && !CONTROL.approval_first) };
        assert_eq!(V8I.tracks[0].0, "windows");
    }

    #[test]
    fn iso_timestamp_shape() {
        let now = utc_now_iso();
        assert!(now.ends_with("+00:00") && now.len() >= 25 && &now[4..5] == "-");
    }
}
