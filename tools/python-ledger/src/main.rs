use ovg_python_ledger::{build_report, parse_rules, render};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const MAX_SCANNED_BYTES: u64 = 2_000_000;

fn run() -> Result<bool, String> {
    let mut root = PathBuf::from(".");
    let mut ledger: Option<PathBuf> = None;
    let mut check = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = args.next().ok_or("--root needs a directory")?.into(),
            "--ledger" => ledger = Some(args.next().ok_or("--ledger needs a file")?.into()),
            "--check" => check = true,
            _ => return Err(format!("unknown argument {arg}; usage: [--root DIR] [--ledger FILE] [--check]")),
        }
    }
    let ledger = ledger.unwrap_or_else(|| root.join("tools/python-ledger/ledger.tsv"));
    let rules = parse_rules(
        &std::fs::read_to_string(&ledger).map_err(|e| format!("{}: {e}", ledger.display()))?,
    )?;
    let listing = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "-z"])
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    if !listing.status.success() {
        return Err("git ls-files failed".into());
    }
    let paths: Vec<String> = String::from_utf8_lossy(&listing.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let read = |path: &str| {
        let full = root.join(path);
        let small = std::fs::metadata(&full).map(|m| m.is_file() && m.len() <= MAX_SCANNED_BYTES);
        if small.unwrap_or(false) {
            std::fs::read_to_string(full).ok()
        } else {
            None
        }
    };
    let report = build_report(&rules, &paths, &read);
    print!("{}", render(&report));
    Ok(report.ok() || !check)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("python-ledger: {message}");
            ExitCode::from(2)
        }
    }
}
