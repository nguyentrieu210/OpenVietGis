//! Native `tools/local_candidate_gate.py`: run pinned, reproducible local quality checks
//! and write `<output>/{<step>.log, artifact.log, report.json}`; never certifies
//! production. Exit code 1 when any failure is recorded, 0 otherwise.
//!
//! The repository gates (`architecture`, `scope`, `docs`, `contracts`) run through this
//! binary. The architecture receipt includes the repository scan and the Rust fixture suite.
//!
//! shortcut: a failed log write in the artifact step is reported as the step failure it
//! already is; POSIX signals are reported as `-signal` like CPython's `returncode`.

use crate::args;
use crate::backup_restore::resolve;
use crate::consolidation::{
    artifact_hashes, dumps_default, files_json, git, hash_file, LOCKS, PLUGIN,
};
use crate::fsutil::repo_root;
use ovg_pyjson::{dumps, J};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub const REQUIRED: [&str; 10] = [
    "architecture",
    "scope",
    "docs",
    "contracts",
    "sdk",
    "spatial",
    "mcp",
    "web_build",
    "browser",
    "artifact",
];

const STEP_TIMEOUT: Duration = Duration::from_secs(240);

type Step = (&'static str, Vec<Vec<String>>);

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

fn commands(root: &Path, exe: &Path) -> Vec<Step> {
    let me = exe.display().to_string();
    let root_arg = root.display().to_string();
    let gate = |name: &str| {
        vec![
            me.clone(),
            name.to_owned(),
            "--root".to_owned(),
            root_arg.clone(),
        ]
    };
    let pnpm = |filter: &str, script: &str| strings(&["pnpm", "--filter", filter, script]);
    let step = |name, argv| (name, vec![argv]);
    vec![
        (
            "architecture",
            vec![
                gate("check-architecture"),
                strings(&[
                    "cargo",
                    "test",
                    "--locked",
                    "-p",
                    "ovg-ops",
                    "--test",
                    "architecture_port",
                ]),
            ],
        ),
        step("scope", gate("check-scope")),
        step("docs", gate("check-docs")),
        step("contracts", gate("check-contracts")),
        step("sdk", pnpm("@openvietgis/client-sdk", "test")),
        step("spatial", pnpm("@openvietgis/spatial-workspace", "test")),
        step(
            "mcp",
            strings(&[
                "cargo",
                "test",
                "--locked",
                "--manifest-path",
                "apps/mcp-rust/Cargo.toml",
            ]),
        ),
        step("web_build", pnpm("@openvietgis/frontend", "build")),
        step("browser", strings(&["pnpm", "validate:canonical-smoke"])),
    ]
}

pub fn local_failures(report: &J, evidence: &Path, candidate: &str) -> Vec<String> {
    let mut failures = Vec::new();
    if report.get("source_sha").and_then(J::as_str) != Some(candidate)
        || report.get("clean_after") != Some(&J::Bool(true))
    {
        failures.push("Source pin or clean-tree check failed.".to_owned());
    }
    if report.get("production_approved") != Some(&J::Bool(false)) {
        failures.push("Local evidence cannot approve production.".to_owned());
    }
    let steps = report.get("steps").filter(|s| s.as_object().is_some());
    let exact_set = steps.is_some_and(|s| {
        let keys = s.keys().unwrap_or_default();
        keys.len() == REQUIRED.len() && REQUIRED.iter().all(|name| keys.contains(name))
    });
    let (true, Some(steps)) = (exact_set, steps) else {
        failures.push("Required local check records missing or unexpected.".to_owned());
        return failures;
    };
    for name in REQUIRED {
        let log = evidence.join(format!("{name}.log"));
        let row = steps.get(name).filter(|r| r.as_object().is_some());
        let healthy = row.is_some_and(|row| {
            row.get("exit_code").and_then(J::as_i64) == Some(0)
                && log.is_file()
                && !fs::symlink_metadata(&log).is_ok_and(|m| m.file_type().is_symlink())
                && row.get("sha256").and_then(J::as_str) == hash_file(&log).ok().as_deref()
        });
        if !healthy {
            failures.push(format!("{name}: failed or evidence missing/changed."));
        }
    }
    failures
}

#[cfg(unix)]
fn exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| -signal))
        .unwrap_or(-1)
}

#[cfg(not(unix))]
fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}

/// Exit code of one command: 124 on timeout, 127 when it cannot be started.
fn run_command(argv: &[String], cwd: &Path, log: &File, deadline: Instant) -> i32 {
    if Instant::now() >= deadline {
        return 124;
    }
    let (Ok(stdout_log), Ok(stderr_log)) = (log.try_clone(), log.try_clone()) else {
        return 127;
    };
    let spawned = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(stdout_log)
        .stderr(stderr_log)
        .spawn();
    let Ok(mut child) = spawned else {
        return 127;
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return exit_code(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return 124;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return 127,
        }
    }
}

fn run_step(commands: &[Vec<String>], cwd: &Path, log: &File) -> i32 {
    let deadline = Instant::now() + STEP_TIMEOUT;
    let mut result = 0;
    for argv in commands {
        let code = run_command(argv, cwd, log, deadline);
        if result == 0 {
            result = code;
        }
        if code == 124 {
            break;
        }
    }
    result
}

fn artifact_step(root: &Path, log: &Path) -> i32 {
    let checked = (|| -> Result<String, String> {
        let files = artifact_hashes(&root.join("apps/frontend/dist"))?;
        for suffix in ["", ".sha256"] {
            let relative = format!("{PLUGIN}{suffix}");
            let built = files.iter().find(|(k, _)| *k == relative).map(|(_, v)| v);
            let tracked = hash_file(&root.join("apps/frontend/public").join(&relative))?;
            if built != Some(&tracked) {
                return Err("Built connector differs from tracked source artifact".to_owned());
            }
        }
        Ok(format!("{}\n", dumps(&files_json(&files))))
    })();
    let (text, code) = match checked {
        Ok(text) => (text, 0),
        Err(message) => (format!("{message}\n"), 1),
    };
    if fs::write(log, text).is_err() {
        return 1;
    }
    code
}

fn lockfile_hashes(root: &Path) -> Result<J, String> {
    let mut entries = Vec::new();
    for name in LOCKS {
        entries.push((name.to_owned(), J::s(&hash_file(&root.join(name))?)));
    }
    Ok(J::Obj(entries))
}

/// Run every step and return the report that was also written to `report.json`.
pub fn run_gate(root: &Path, output: &Path) -> Result<J, String> {
    if !git(root, &["status", "--porcelain"])?.is_empty() {
        return Err("Candidate checkout must be clean.".to_owned());
    }
    let source = git(root, &["rev-parse", "HEAD"])?;
    let output = resolve(output)?;
    if output.starts_with(resolve(root)?) {
        return Err("Keep evidence outside candidate checkout.".to_owned());
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::create_dir(&output).map_err(|e| format!("{}: {e}", output.display()))?;
    let lockfiles = lockfile_hashes(root)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut steps: Vec<(String, J)> = Vec::new();
    for (name, commands) in commands(root, &exe) {
        let path = output.join(format!("{name}.log"));
        let started = Instant::now();
        let log = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let code = run_step(&commands, root, &log);
        steps.push((
            name.to_owned(),
            J::obj(vec![
                ("exit_code", J::i(i64::from(code))),
                (
                    "seconds",
                    J::Float(format!("{:.3}", started.elapsed().as_secs_f64())),
                ),
                ("sha256", J::s(&hash_file(&path)?)),
            ]),
        ));
        println!("{name} {code}");
        let _ = std::io::stdout().flush();
    }
    let artifact_log = output.join("artifact.log");
    let code = artifact_step(root, &artifact_log);
    steps.push((
        "artifact".to_owned(),
        J::obj(vec![
            ("exit_code", J::i(i64::from(code))),
            ("sha256", J::s(&hash_file(&artifact_log)?)),
        ]),
    ));
    let clean_after = git(root, &["rev-parse", "HEAD"])? == source
        && git(root, &["status", "--porcelain"])?.is_empty()
        && ovg_pyjson::same(&lockfiles, &lockfile_hashes(root)?);
    let mut result = J::obj(vec![
        ("source_sha", J::s(&source)),
        ("lockfiles", lockfiles),
        ("steps", J::Obj(steps)),
        ("profile", J::s("local_candidate_not_independent")),
        ("production_approved", J::Bool(false)),
        ("clean_after", J::Bool(clean_after)),
    ]);
    let failures = local_failures(&result, &output, &source);
    if let J::Obj(entries) = &mut result {
        entries.push((
            "failures".to_owned(),
            J::Arr(failures.iter().map(|f| J::s(f)).collect()),
        ));
    }
    let report = output.join("report.json");
    fs::write(&report, format!("{}\n", dumps(&result)))
        .map_err(|e| format!("{}: {e}", report.display()))?;
    Ok(result)
}

pub fn run(rest: &[String]) -> i32 {
    let usage = "usage: ovg-ops local-candidate-gate --output DIR [--root REPO]";
    let parsed = match args::parse(rest, &["output", "root"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{usage}\nerror: {error}");
            return 2;
        }
    };
    let output = match parsed.req("output") {
        Ok(output) => PathBuf::from(output),
        Err(error) => {
            eprintln!("{usage}\nerror: {error}");
            return 2;
        }
    };
    let root = match repo_root(parsed.opt("root")).and_then(|r| resolve(&r)) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    match run_gate(&root, &output) {
        Ok(report) => {
            let failures = report.get("failures").cloned().unwrap_or(J::Arr(vec![]));
            let summary = J::obj(vec![
                (
                    "source_sha",
                    report.get("source_sha").cloned().unwrap_or(J::Null),
                ),
                ("failures", failures.clone()),
                ("production_approved", J::Bool(false)),
            ]);
            println!("{}", dumps_default(&summary, false));
            i32::from(failures.truthy())
        }
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consolidation::testutil::scratch;

    fn report(production_approved: bool, steps: Vec<(String, J)>) -> J {
        J::obj(vec![
            ("source_sha", J::s(&"a".repeat(40))),
            ("clean_after", J::Bool(true)),
            ("production_approved", J::Bool(production_approved)),
            ("steps", J::Obj(steps)),
        ])
    }

    #[test]
    fn local_gate_rejects_missing_changed_and_wrong_candidate() {
        let dir = scratch("gate");
        let (good, other) = ("a".repeat(40), "b".repeat(40));
        assert!(!local_failures(&report(false, vec![]), &dir, &good).is_empty());
        let mut steps = Vec::new();
        for step in REQUIRED {
            let path = dir.join(format!("{step}.log"));
            fs::write(&path, "fixture").unwrap();
            steps.push((
                step.to_owned(),
                J::obj(vec![
                    ("exit_code", J::i(0)),
                    ("sha256", J::s(&hash_file(&path).unwrap())),
                ]),
            ));
        }
        assert!(local_failures(&report(false, steps.clone()), &dir, &good).is_empty());
        assert!(!local_failures(&report(false, steps.clone()), &dir, &other).is_empty());
        fs::write(dir.join("browser.log"), "changed").unwrap();
        assert!(!local_failures(&report(false, steps.clone()), &dir, &good).is_empty());
        assert!(local_failures(&report(true, steps), &dir, &good)
            .contains(&"Local evidence cannot approve production.".to_owned()));
    }

    #[test]
    fn step_table_matches_required_names_in_order() {
        let table = commands(Path::new("/r"), Path::new("/bin/ovg-ops"));
        let names: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
        // `artifact` is the last required record and is produced outside the table.
        assert_eq!(names, REQUIRED[..REQUIRED.len() - 1]);
    }

    #[test]
    fn architecture_step_runs_static_check_and_native_fixture_suite() {
        let table = commands(Path::new("/r"), Path::new("/bin/ovg-ops"));
        let (_, commands) = table
            .iter()
            .find(|(name, _)| *name == "architecture")
            .unwrap();
        assert_eq!(
            commands,
            &[
                strings(&["/bin/ovg-ops", "check-architecture", "--root", "/r"]),
                strings(&[
                    "cargo",
                    "test",
                    "--locked",
                    "-p",
                    "ovg-ops",
                    "--test",
                    "architecture_port"
                ]),
            ]
        );
    }

    #[test]
    fn step_keeps_failure_and_logs_later_success() {
        let dir = scratch("gate-sequence");
        let path = dir.join("architecture.log");
        let log = File::create(&path).unwrap();
        let commands = [
            strings(&["git", "--unknown-local-gate-test-option"]),
            strings(&["git", "--version"]),
        ];
        assert_ne!(run_step(&commands, &dir, &log), 0);
        let contents = fs::read_to_string(path).unwrap();
        assert!(
            contents.contains("unknown-local-gate-test-option"),
            "{contents}"
        );
        assert!(contents.contains("git version"), "{contents}");
    }
}
