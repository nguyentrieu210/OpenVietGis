//! Native `tools/benchmark/rust-platform/e16_mcp.py` (`bench-e16-mcp`): isolated
//! baseline/candidate benchmark of the live MCP bridge relay (signed-token check, request
//! JSON parse, relay create/submit/poll/ack/result cycle); no live service, no credentials.
//!
//! The Python script measured two Python source trees by importing `bridge_http`,
//! `live_bridge` and `test_remote` inside a `--worker` subprocess. The driver is native
//! here, and each side is now a *worker command* that, given `--count N`, prints the same
//! JSON object the Python worker printed (`cold_import_and_first_operations_ms`,
//! `peak_rss_kib`, `measurements[]`). Point `--baseline` at a worker built from the archived
//! Python source (git ref `backup/085-before-python-retirement-20261202`) and `--candidate`
//! at the Rust MCP bridge worker (`apps/mcp-rust`, `Relay` in `src/relay.rs`). No native
//! measuring worker ships in this lane; see the lane report.
//!
//! shortcut: each command is split on whitespace (no quoting); upgrade if a path with
//! spaces is needed.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use ovg_pyjson::{self as pyjson, J};
use std::process::Command;

const USAGE: &str =
    "usage: ovg-ops bench-e16-mcp --baseline WORKER_CMD --candidate WORKER_CMD [--count N]";

fn run_worker(command: &str, count: u32) -> Result<J, String> {
    let mut parts = command.split_whitespace();
    let program = parts.next().ok_or("empty worker command")?;
    let count_text = count.to_string();
    let output = Command::new(program)
        .args(parts)
        .args(["--count", count_text.as_str()])
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Command '{command}' returned non-zero exit status {}: {}",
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
    let mut result: Vec<(String, J)> = Vec::new();
    for (label, command) in [("baseline", baseline), ("candidate", candidate)] {
        let mut runs = Vec::new();
        for _ in 0..3 {
            match run_worker(command, count) {
                Ok(row) => runs.push(row),
                Err(message) => {
                    eprintln!("{label}: {message}");
                    return 1;
                }
            }
        }
        result.push((label.to_owned(), J::Arr(runs)));
    }
    println!("{}", pyjson::dumps(&J::Obj(result)));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_workers_and_bad_counts() {
        let v = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(run(&v(&["--count", "0"])), 2);
        assert_eq!(run(&v(&["--bogus"])), 2);
        assert_eq!(run(&v(&[])), 1);
    }
}
