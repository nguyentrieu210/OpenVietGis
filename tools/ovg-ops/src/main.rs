//! `ovg-ops`: native replacements for the OpenVietGIS Python build, release, gate, dev and
//! ops scripts (SPEC 085 Rust migration, E18). Every subcommand keeps the Python script's
//! stdout, exit code and artifact bytes unless its module header documents a difference.
//! Callers (package.json, workflows, docs) invoke `cargo run --locked -q -p ovg-ops -- <command>`;
//! see docs/integration/spec085-rust-migration-tools.md.
//!
//! UNVERIFIED: this crate has not been compiled or run.

mod agent_kit;
mod args;
mod backup_restore;
mod bench_e16;
mod bench_mobile;
mod bench_runner;
mod cad_relay;
mod ci_focus;
mod consolidation;
mod contracts;
mod control_kit;
mod fsutil;
mod http_mini;
mod local_gate;
mod navigation;
mod postgis_tests;
mod qa_fixtures;
mod r015_drill;
mod r015_oracle;
mod recovery;
mod release;
mod release_gate;
mod repo_gates;
mod reset_dev;
mod retention;
mod secrets;
mod seed_identity;
mod self_host;
mod smoke_chat;
mod spec066;
mod survey_relay;
mod testdb;
mod timing;
mod v8i;

use std::process::ExitCode;

type Handler = fn(&[String]) -> i32;

/// (subcommand, Python script or workflow step it replaces, handler).
const COMMANDS: &[(&str, &str, Handler)] = &[
    (
        "release-qualify",
        "infra/release/qualification.py",
        release::qualify,
    ),
    (
        "release-assemble",
        "release-images.yml manifest/qualification heredoc",
        release::assemble,
    ),
    (
        "image-manifest",
        "infra/release/image_manifest.py",
        release::image_manifest,
    ),
    (
        "deploy-observation",
        "infra/release/deployment_receipt.py",
        release::deployment_observation,
    ),
    ("check-docs", "tools/check_docs.py", repo_gates::check_docs),
    (
        "check-scope",
        "tools/check_scope.py",
        repo_gates::check_scope,
    ),
    (
        "check-architecture",
        "tools/check_architecture.py",
        repo_gates::check_architecture,
    ),
    (
        "check-core-isolation",
        "Rust Platform CI architecture isolation gate",
        repo_gates::check_core_isolation,
    ),
    (
        "check-contracts",
        "tools/check_contracts.py",
        contracts::run,
    ),
    (
        "check-self-host-fixture",
        "tools/check_self_host_fixture.py",
        self_host::run,
    ),
    (
        "check-secret-surfaces",
        "tools/check_secret_surfaces.py",
        secrets::run,
    ),
    (
        "check-tenant-timing",
        "tools/check_tenant_timing.py",
        timing::run,
    ),
    (
        "check-release-gate",
        "tools/check_release_gate.py",
        release_gate::run,
    ),
    ("ci-focus", "tools/ci_focus.py", ci_focus::run),
    (
        "survey-assignment-relay",
        "deliver scoped House Numbering assignment events to Framework",
        survey_relay::run,
    ),
    (
        "navigation-smoke",
        "infra/navigation/smoke.py",
        navigation::run,
    ),
    (
        "run-with-test-database",
        "tools/run_with_test_database.py + test_database.py",
        testdb::run,
    ),
    (
        "spec085-postgis-tests",
        "ignored SPEC 085 PostGIS suites on a migrated test database (new)",
        postgis_tests::run,
    ),
    ("reset-dev", "tools/reset_dev.py", reset_dev::run),
    (
        "seed-identity-e2e",
        "tools/seed_identity_e2e.py",
        seed_identity::run,
    ),
    (
        "smoke-org-chat-sse",
        "tools/smoke_org_chat_sse.py",
        smoke_chat::run,
    ),
    (
        "retention-dry-run",
        "tools/retention_dry_run.py",
        retention::run,
    ),
    (
        "generate-community-qa-fixtures",
        "tools/generate_community_qa_fixtures.py",
        qa_fixtures::run,
    ),
    (
        "backup-restore",
        "tools/backup_restore.py",
        backup_restore::run,
    ),
    (
        "recovery-authority",
        "tools/recovery_authority.py",
        recovery::run,
    ),
    (
        "v8i-bridge",
        "microstation-v8i-bridge/bridge.py validate|diff",
        v8i::run,
    ),
    (
        "local-candidate-gate",
        "tools/local_candidate_gate.py",
        local_gate::run,
    ),
    (
        "release-consolidation",
        "tools/release_consolidation.py",
        consolidation::run,
    ),
    (
        "control-kit-audit",
        "tools/control_kit_audit.py",
        control_kit::run,
    ),
    ("agent-kit", "tools/agent_kit.py", agent_kit::run),
    (
        "agent-kit-v8i",
        "tools/agent_kit_v8i.py",
        agent_kit::run_v8i,
    ),
    (
        "r015-extension-oracle",
        "tools/r015_extension_oracle.py",
        r015_oracle::run,
    ),
    (
        "r015-synthetic-drill",
        "tools/r015_synthetic_drill.py",
        r015_drill::run,
    ),
    (
        "bench-runner",
        "tools/benchmark/rust-platform/benchmark_runner.py",
        bench_runner::run,
    ),
    (
        "bench-e16-mcp",
        "apps/mcp-rust ovg-mcp-bench driver (was e16_mcp.py)",
        bench_e16::run,
    ),
    (
        "bench-mobile-collect-android",
        "tools/benchmark/mobile/collect_android.py",
        bench_mobile::collect_android,
    ),
    (
        "bench-mobile-screen-formats",
        "tools/benchmark/mobile/columnar/screen_formats.py",
        bench_mobile::screen_formats,
    ),
    (
        "spec066-postgis-viewport",
        "tools/benchmark/spec066/postgis-viewport.py",
        spec066::postgis_viewport,
    ),
    (
        "spec066-qualification-gate",
        "tools/benchmark/spec066/qualification_gate.py",
        spec066::qualification_gate,
    ),
    (
        "cad-relay-serve-test",
        "infra/cad-relay/serve-test.py",
        cad_relay::serve_test,
    ),
    (
        "cad-relay-stage-test",
        "infra/cad-relay/stage-test.py",
        cad_relay::stage_test,
    ),
];

fn usage() -> String {
    let mut text =
        String::from("usage: ovg-ops <command> [args]\n\ncommands (Python script replaced):\n");
    for (name, replaces, _) in COMMANDS {
        text.push_str(&format!("  {name:<32} {replaces}\n"));
    }
    text
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = argv.split_first() else {
        eprint!("{}", usage());
        return ExitCode::from(2);
    };
    match COMMANDS.iter().find(|(name, _, _)| name == command) {
        Some((_, _, handler)) => ExitCode::from(u8::try_from(handler(rest)).unwrap_or(1)),
        None => {
            eprint!("unknown command: {command}\n{}", usage());
            ExitCode::from(2)
        }
    }
}
