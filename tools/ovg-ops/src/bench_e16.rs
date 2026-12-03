//! `bench-e16-mcp`: isolated baseline/candidate benchmark of the MCP bridge relay (signed-token
//! check, request JSON parse, relay pair/submit/poll/ack/result); no live service, no
//! credentials. Replaces `tools/benchmark/rust-platform/e16_mcp.py`.
//!
//! The measuring worker is the native `ovg-mcp-bench` binary of `apps/mcp-rust` (lane 04):
//!   ovg-mcp-bench --worker SRC --count N   prints one JSON line
//! SRC is ignored by the binary: it always measures its own build (scenarios `signed_token`,
//! `request_json`, `relay_lifecycle` at concurrency 1 and 4). This driver runs it three times
//! per label and prints `{"baseline":[..],"candidate":[..]}`. The candidate is
//! `apps/mcp-rust/target/release/ovg-mcp-bench` when built, else
//! `cargo run --locked --release --manifest-path apps/mcp-rust/Cargo.toml --bin ovg-mcp-bench --`.
//! A real comparison needs a baseline-built binary: `OVG_MCP_BENCH_BASELINE_BIN` (absolute
//! path). Without it both labels measure the current binary and the output gets a `note` key.
//! The release build is heavy: run this on the VPS or in Actions, not on a workstation.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use crate::testdb::env_executable;
use ovg_pyjson::{self as pyjson, J};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "usage: ovg-ops bench-e16-mcp --baseline SRC --candidate SRC [--count N]";
const FALLBACK_NOTE: &str = "OVG_MCP_BENCH_BASELINE_BIN is not set: both labels measure the current ovg-mcp-bench build, so this is not a baseline comparison";

#[derive(Clone, Debug, PartialEq)]
struct Runner {
    program: PathBuf,
    prefix: Vec<String>,
}

fn candidate_runner(root: &Path) -> Runner {
    let binary = root
        .join("apps/mcp-rust/target/release")
        .join(format!("ovg-mcp-bench{}", std::env::consts::EXE_SUFFIX));
    if binary.is_file() {
        return Runner {
            program: binary,
            prefix: Vec::new(),
        };
    }
    Runner {
        program: PathBuf::from("cargo"),
        prefix: [
            "run",
            "--locked",
            "--release",
            "-q",
            "--manifest-path",
            "apps/mcp-rust/Cargo.toml",
            "--bin",
            "ovg-mcp-bench",
            "--",
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

/// The baseline binary, or the candidate again with `true` when none is configured.
fn baseline_runner(
    environment: &BTreeMap<String, String>,
    candidate: &Runner,
) -> Result<(Runner, bool), String> {
    Ok(
        match env_executable(environment, "OVG_MCP_BENCH_BASELINE_BIN")? {
            Some(program) => (
                Runner {
                    program,
                    prefix: Vec::new(),
                },
                false,
            ),
            None => (candidate.clone(), true),
        },
    )
}

fn run_worker(runner: &Runner, root: &Path, source: &str, count: u32) -> Result<J, String> {
    let count_text = count.to_string();
    let output = Command::new(&runner.program)
        .args(&runner.prefix)
        .args(["--worker", source, "--count", count_text.as_str()])
        .current_dir(root)
        .output()
        .map_err(|error| format!("{}: {error}", runner.program.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} returned non-zero exit status {}: {}",
            runner.program.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    pyjson::parse(&String::from_utf8_lossy(&output.stdout))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["baseline", "candidate", "count"], &[]) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) | Err(_) => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    let count = match parsed.opt("count").map(|text| text.trim().parse::<u32>()) {
        None => 100,
        Some(Ok(count)) if count > 0 => count,
        Some(_) => {
            eprintln!("{USAGE}\nargument --count: invalid positive int value");
            return 2;
        }
    };
    let (Some(baseline), Some(candidate)) = (parsed.opt("baseline"), parsed.opt("candidate"))
    else {
        eprintln!("--baseline and --candidate are required");
        return 1;
    };
    let environment: BTreeMap<String, String> = std::env::vars().collect();
    let outcome = (|| -> Result<J, String> {
        let root = repo_root(None)?;
        let current = candidate_runner(&root);
        let (base, fell_back) = baseline_runner(&environment, &current)?;
        let mut result: Vec<(String, J)> = Vec::new();
        for (label, runner, source) in [
            ("baseline", &base, baseline),
            ("candidate", &current, candidate),
        ] {
            let mut runs = Vec::new();
            for _ in 0..3 {
                runs.push(
                    run_worker(runner, &root, source, count)
                        .map_err(|message| format!("{label}: {message}"))?,
                );
            }
            result.push((label.to_owned(), J::Arr(runs)));
        }
        if fell_back {
            result.push(("note".to_owned(), J::s(FALLBACK_NOTE)));
        }
        Ok(J::Obj(result))
    })();
    match outcome {
        Ok(result) => {
            println!("{}", pyjson::dumps(&result));
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(items: &[(&str, &str)]) -> BTreeMap<String, String> {
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn rejects_bad_arguments() {
        let v = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(run(&v(&["--count", "0"])), 2);
        assert_eq!(run(&v(&["--bogus"])), 2);
        assert_eq!(run(&v(&[])), 1);
    }

    #[test]
    fn candidate_falls_back_to_cargo_when_no_release_binary_exists() {
        let runner = candidate_runner(Path::new("this/path/does/not/exist"));
        assert_eq!(runner.program, PathBuf::from("cargo"));
        assert!(runner.prefix.ends_with(&[
            "--bin".to_owned(),
            "ovg-mcp-bench".to_owned(),
            "--".to_owned()
        ]));
        assert!(runner.prefix.contains(&"--release".to_owned()));
    }

    #[test]
    fn baseline_defaults_to_the_current_binary_and_says_so() {
        let current = candidate_runner(Path::new("this/path/does/not/exist"));
        let (runner, fell_back) = baseline_runner(&env(&[]), &current).unwrap();
        assert!(fell_back);
        assert_eq!(runner, current);
        assert!(FALLBACK_NOTE.contains("not a baseline comparison"));
    }

    #[test]
    fn baseline_binary_must_be_an_absolute_path() {
        let current = candidate_runner(Path::new("x"));
        let error = baseline_runner(&env(&[("OVG_MCP_BENCH_BASELINE_BIN", "bench")]), &current)
            .unwrap_err();
        assert!(error.starts_with("Refusing relative executable path"));
        #[cfg(unix)]
        {
            let (runner, fell_back) = baseline_runner(
                &env(&[("OVG_MCP_BENCH_BASELINE_BIN", "/opt/base/ovg-mcp-bench")]),
                &current,
            )
            .unwrap();
            assert!(!fell_back);
            assert_eq!(runner.program, PathBuf::from("/opt/base/ovg-mcp-bench"));
            assert!(runner.prefix.is_empty());
        }
    }
}
