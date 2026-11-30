mod candidate;
mod compare;
mod elf;
mod gate;
mod inventory;
mod sbom;
use clap::{Parser, Subcommand};
use std::{fs::File, path::PathBuf, process::ExitCode};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn valid_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Check AArch64 load segments against the 16 KiB alignment contract.
    VerifyElf {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Verify an APK using the Android SDK tools, then inventory its payload.
    InspectCandidate(candidate::Candidate),
    /// Inventory the Cargo and Pub graphs resolved for a candidate.
    DependencyInventory(sbom::Inputs),
    /// Reconcile exact-candidate evidence against the SPEC 073 acceptance matrix.
    CheckGate(gate::Inputs),
    /// Compare independent build receipts. Exit 0 equal, 1 different, 2 invalid.
    ComparePayload { first: PathBuf, second: PathBuf },
}
fn run() -> Result<u8> {
    match Cli::parse().command {
        Action::VerifyElf { files } => {
            let mut reports = Vec::new();
            for p in files {
                let name = p.file_name().ok_or("missing filename")?;
                let loads = elf::inspect(File::open(&p)?)?;
                reports.push(serde_json::json!({"file": name.to_string_lossy(), "loads": loads}));
            }
            println!("{}", serde_json::to_string_pretty(&reports)?);
        }
        Action::InspectCandidate(a) => candidate::run(a)?,
        Action::DependencyInventory(inputs) => sbom::run(inputs)?,
        Action::CheckGate(inputs) => return gate::run(inputs),
        Action::ComparePayload { first, second } => {
            return Ok(if compare::run(&first, &second)? { 0 } else { 1 })
        }
    }
    Ok(0)
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
