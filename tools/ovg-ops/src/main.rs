//! `ovg-ops`: native replacements for the OpenVietGIS Python build, release and gate
//! scripts (SPEC 085 Rust migration, E18). Every subcommand keeps the Python script's
//! stdout, exit code and artifact bytes. Callers (workflows, package.json) still invoke
//! the Python scripts until this binary is built, compared and qualified; see
//! docs/integration/spec085-rust-migration-tools.md.
//!
//! UNVERIFIED: this crate has not been compiled or run.

mod args;
mod ci_focus;
mod fsutil;
mod navigation;
mod release;
mod release_gate;
mod repo_gates;
mod secrets;
mod timing;

use std::process::ExitCode;

const USAGE: &str = "usage: ovg-ops <command> [args]

commands (Python script replaced):
  release-qualify        infra/release/qualification.py
  release-assemble       release-images.yml manifest/qualification heredoc
  image-manifest         infra/release/image_manifest.py
  deploy-observation     infra/release/deployment_receipt.py
  check-docs             tools/check_docs.py
  check-scope            tools/check_scope.py
  check-architecture     tools/check_architecture.py
  check-secret-surfaces  tools/check_secret_surfaces.py
  check-tenant-timing    tools/check_tenant_timing.py
  navigation-smoke       infra/navigation/smoke.py
  check-release-gate     tools/check_release_gate.py
  ci-focus               tools/ci_focus.py";

fn dispatch(command: &str, rest: &[String]) -> Option<i32> {
    Some(match command {
        "release-qualify" => release::qualify(rest),
        "release-assemble" => release::assemble(rest),
        "image-manifest" => release::image_manifest(rest),
        "deploy-observation" => release::deployment_observation(rest),
        "check-docs" => repo_gates::check_docs(rest),
        "check-scope" => repo_gates::check_scope(rest),
        "check-architecture" => repo_gates::check_architecture(rest),
        "check-secret-surfaces" => secrets::run(rest),
        "check-tenant-timing" => timing::run(rest),
        "check-release-gate" => release_gate::run(rest),
        "ci-focus" => ci_focus::run(rest),
        "navigation-smoke" => navigation::run(rest),
        _ => return None,
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = argv.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match dispatch(command, rest) {
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => {
            eprintln!("unknown command: {command}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
