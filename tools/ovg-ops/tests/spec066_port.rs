//! Ports of tools/tests/test_spec066_build_pipeline.py, test_spec066_cleanup_state.py and
//! test_spec066_dashboard.py: structural facts about workflows, the pnpm workspace, the
//! production Dockerfile and the observability dashboard. UNVERIFIED: written without
//! being compiled or run; YAML is read with the subset parser in tests/support/mod.rs
//! (every scalar is a string, like PyYAML `BaseLoader`).
//!
//! Not ported (the Python-runtime-only part of an otherwise ported test):
//! `uv run --locked pytest -q` in e16-mcp-retained.yml, and the
//! `apps/api/tests/unit/integration_hub/test_r029_managed_sync.py` path in
//! qgis-connector.yml (both belong to Python that other lanes are retiring; the
//! surrounding trigger/step assertions are ported).

mod support;

use ovg_pyjson::J;
use std::collections::BTreeSet;
use support::{
    exists, git, json, npm_script_names, read, rel, root, workspace_dirs, yaml, yaml_top, Y,
};

const WORKFLOWS: &str = ".github/workflows";
const CONCURRENCY_CANCEL: &str = "${{ github.event_name == 'pull_request' }}";
const CONCURRENCY_GROUP: &str = "${{ github.workflow }}-${{ github.event_name }}-${{ github.event.pull_request.number || github.run_id }}";

fn workflow(name: &str) -> String {
    format!("{WORKFLOWS}/{name}")
}

fn step_runs(steps: &Y) -> Vec<&str> {
    steps
        .seq()
        .iter()
        .map(|step| step.get("run").map_or("", Y::s))
        .collect()
}

// ------------------------------------------------ test_spec066_build_pipeline.py

#[test]
fn frontend_dependency_layer_covers_all_workspace_manifests() {
    let docker = read("infra/prod/Dockerfile.web");
    let (before, after) = docker
        .split_once("RUN pnpm validate:runtime && pnpm install --frozen-lockfile")
        .expect("dependency-install layer in Dockerfile.web");
    let workspace = yaml("pnpm-workspace.yaml");
    let mut manifests = BTreeSet::new();
    for pattern in workspace["packages"].strs() {
        for dir in workspace_dirs(pattern) {
            let manifest = dir.join("package.json");
            if manifest.is_file() {
                manifests.insert(rel(&manifest));
            }
        }
    }
    assert!(!manifests.is_empty());
    let install_hooks = ["preinstall", "install", "postinstall", "prepare"];
    for path in &manifests {
        assert!(before.contains(&format!("COPY {path} ./{path}")), "{path}");
        // An unexpected install hook may require application source.
        for script in npm_script_names(path) {
            assert!(
                !install_hooks.contains(&script.as_str()),
                "{path}: {script}"
            );
        }
    }
    assert!(after.contains("COPY apps/frontend ./apps/frontend"));
    assert!(after.contains("COPY packages ./packages"));
    assert!(after.contains("COPY modules ./modules"));
    assert!(after.contains("pnpm --filter @openvietgis/frontend build"));
}

#[test]
fn pr_cancellation_cannot_cancel_main_or_manual_runs() {
    for name in [
        "ci.yml",
        "e17-web-parity.yml",
        "rust-platform.yml",
        "rust-mcp.yml",
        "e16-mcp-retained.yml",
        "qgis-connector.yml",
    ] {
        let policy = yaml_top(&workflow(name), "concurrency");
        assert_eq!(
            policy["cancel-in-progress"].s(),
            CONCURRENCY_CANCEL,
            "{name}"
        );
        let group = policy["group"].s();
        assert!(group.contains("github.workflow"), "{name}");
        assert!(group.contains("github.event_name"), "{name}");
        assert!(
            group.contains("github.event.pull_request.number || github.run_id"),
            "{name}"
        );
    }
}

#[test]
fn mcp_contract_changes_trigger_both_parity_implementations() {
    let path = workflow("e16-mcp-retained.yml");
    let triggers = yaml_top(&path, "on");
    assert!(triggers["push"]["branches"].strs().contains(&"main"));
    for event in ["push", "pull_request"] {
        assert!(
            triggers[event]["paths"]
                .strs()
                .contains(&"apps/mcp-rust/contracts/**"),
            "{event}"
        );
    }
    let jobs = yaml_top(&path, "jobs");
    let runs = step_runs(&jobs["adapter-contracts"]["steps"]).join("\n");
    assert!(runs.contains("--bin ovg-mcp-parity"));
    assert!(runs.contains("git rev-parse HEAD"));
}

#[test]
fn qgis_sync_contracts_are_part_of_package_ci() {
    let path = workflow("qgis-connector.yml");
    let triggers = yaml_top(&path, "on");
    let jobs = yaml_top(&path, "jobs");
    let runs = jobs["qgis-package"]["steps"]
        .seq()
        .iter()
        .find(|step| {
            step.get("name").map(Y::s) == Some("Test manual bilateral sync and deterministic ZIP")
        })
        .and_then(|step| step.get("run"))
        .map(Y::s)
        .expect("manual bilateral sync step");
    for name in [
        "test_managed_snapshot_contract",
        "test_managed_delta_contract",
        "test_managed_sync_cancellation",
    ] {
        let test = format!("tools/tests/{name}.py");
        assert!(
            triggers["pull_request"]["paths"]
                .strs()
                .contains(&test.as_str()),
            "{test}"
        );
        assert!(runs.contains(&test), "{test}");
    }
    assert!(jobs.has("native-qgis-smoke"));
}

#[test]
fn ci_builds_native_binary_once_and_verifies_both_consumers() {
    let jobs = yaml_top(&workflow("ci.yml"), "jobs");
    let native_steps = jobs["native-api"]["steps"].seq();
    let builds = native_steps
        .iter()
        .filter(|step| {
            step.get("run")
                .is_some_and(|run| run.s().contains("cargo build --locked"))
        })
        .count();
    assert_eq!(builds, 1);
    let uses = |steps: &[Y], action: &str| {
        steps
            .iter()
            .any(|step| step.get("uses").map(Y::s) == Some(action))
    };
    assert!(uses(native_steps, "actions/upload-artifact@v4"));
    for consumer in ["backend", "validate"] {
        assert_eq!(jobs[consumer]["needs"].s(), "native-api", "{consumer}");
        assert_eq!(
            jobs[consumer]["runs-on"].s(),
            jobs["native-api"]["runs-on"].s(),
            "{consumer}"
        );
        let steps = jobs[consumer]["steps"].seq();
        assert!(!step_runs(&jobs[consumer]["steps"])
            .iter()
            .any(|run| run.contains("cargo build --locked")));
        assert!(uses(steps, "actions/download-artifact@v4"), "{consumer}");
        assert!(step_runs(&jobs[consumer]["steps"])
            .iter()
            .any(|run| run.contains("sha256sum --check")));
    }
}

fn workflow_files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join(WORKFLOWS))
        .expect("workflow directory")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".yml") || name.ends_with(".yaml"))
        .collect();
    names.sort();
    names
}

#[test]
fn every_workflow_has_one_pr_only_concurrency_policy() {
    let names = workflow_files();
    assert!(!names.is_empty());
    for name in names {
        let path = workflow(&name);
        // A reusable workflow shares its caller's group; the same policy there deadlocks.
        if yaml_top(&path, "on").has("workflow_call") {
            continue;
        }
        let text = read(&path);
        // A duplicate key would be accepted silently by a YAML reader, so count the key.
        assert_eq!(
            text.lines().filter(|line| *line == "concurrency:").count(),
            1,
            "{name}"
        );
        let policy = yaml_top(&path, "concurrency");
        assert_eq!(policy["group"].s(), CONCURRENCY_GROUP, "{name}");
        assert_eq!(
            policy["cancel-in-progress"].s(),
            CONCURRENCY_CANCEL,
            "{name}"
        );
    }
}

#[test]
fn full_ci_is_not_path_filtered_for_prs_or_main() {
    let triggers = yaml_top(&workflow("ci.yml"), "on");
    let pull_request = &triggers["pull_request"];
    assert_eq!(
        pull_request["types"].strs(),
        vec![
            "opened",
            "synchronize",
            "reopened",
            "ready_for_review",
            "converted_to_draft"
        ]
    );
    assert!(!pull_request.has("paths"));
    assert!(triggers["push"]["branches"].strs().contains(&"main"));
}

#[test]
fn desktop_installers_are_explicit_release_jobs() {
    for name in ["spec074-cad-sidecar.yml", "spec076-desktop-package.yml"] {
        let triggers = yaml_top(&workflow(name), "on");
        assert!(triggers.has("workflow_call"), "{name}");
        assert!(triggers.has("workflow_dispatch"), "{name}");
        assert!(!triggers.has("pull_request"), "{name}");
        assert!(!triggers.has("push"), "{name}");
    }
    let release = yaml_top(&workflow("release-desktop.yml"), "on");
    assert!(release.has("workflow_dispatch"));
    assert!(!release.has("pull_request"));
    let platform = yaml_top(&workflow("ci-platform.yml"), "jobs");
    assert!(platform.has("platform-gate"));
    for name in [
        "spec074-wave0.yml",
        "spec074-wave1.yml",
        "spec074-wave4-managed.yml",
        "spec077-ui.yml",
    ] {
        let triggers = yaml_top(&workflow(name), "on");
        assert!(triggers.has("workflow_call"), "{name}");
        assert!(!triggers.has("pull_request"), "{name}");
    }
}

#[test]
fn native_postgis_qualification_runs_for_rust_source_changes() {
    for name in ["e11-outbox.yml"] {
        let triggers = yaml_top(&workflow(name), "on");
        for event in ["push", "pull_request"] {
            let paths = triggers[event]["paths"].strs();
            for required in [
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                "apps/api-rust/**",
                "crates/**",
            ] {
                assert!(paths.contains(&required), "{name} {event} {required}");
            }
        }
        assert!(
            triggers["push"]["branches"].strs().contains(&"main"),
            "{name}"
        );
    }
}

// ------------------------------------------------ test_spec066_cleanup_state.py

#[test]
fn single_frontend_workspace_and_release_consumers() {
    let workspace = yaml("pnpm-workspace.yaml");
    let packages = workspace["packages"].strs();
    assert!(!packages.contains(&"apps/web"));
    assert!(packages.contains(&"apps/frontend"));
    assert!(!exists("apps/web"));
    let lock = read("pnpm-lock.yaml");
    assert!(!lock.contains("\n  apps/web:\n"));
    assert!(lock.contains("\n  apps/frontend:\n"));
    let docker = read("infra/prod/Dockerfile.web");
    assert!(!docker.contains("apps/web/package.json"));
    assert!(docker.contains("apps/frontend/package.json"));
}

#[test]
fn no_committed_generated_or_vendor_outputs() {
    let exact = [
        "node_modules",
        "dist",
        "build",
        "coverage",
        "__pycache__",
        ".pytest_cache",
        ".vite",
        "target",
    ];
    let tracked = git(&root(), &["ls-files"]);
    let bad: Vec<&str> = tracked
        .lines()
        .filter(|path| {
            path.split('/').any(|part| exact.contains(&part))
                || path.ends_with(".pyc")
                || path.ends_with(".map")
        })
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn ignore_contract_covers_generated_outputs() {
    let gitignore = read(".gitignore");
    let dockerignore = read(".dockerignore");
    for token in [
        "node_modules/",
        "dist/",
        "build/",
        "coverage/",
        "__pycache__/",
    ] {
        assert!(gitignore.contains(token), ".gitignore {token}");
        assert!(dockerignore.contains(token), ".dockerignore {token}");
    }
    assert!(gitignore.contains("/target/"));
    assert!(gitignore.contains("/apps/frontend/public/cesium/"));
}

/// The Python test also required the phrase "single canonical public/live frontend" and the
/// spelling "retired by Spec 066"; docs/architecture.md was rewritten for SPECs 084/085 and
/// now says "`apps/web/` was retired by SPEC 066", so the check follows the current text.
#[test]
fn current_architecture_does_not_present_legacy_frontend_as_active() {
    let architecture = read("docs/architecture.md");
    assert!(architecture.contains("retired by SPEC 066"));
    assert!(!architecture.contains("legacy/compatibility shell"));
}

// -------------------------------------------------- test_spec066_dashboard.py

fn titles_and_exprs(dashboard: &J) -> (Vec<String>, Vec<String>) {
    let panels = dashboard
        .get("panels")
        .and_then(J::as_array)
        .expect("panels");
    let titles = panels
        .iter()
        .filter_map(|panel| panel.get("title").and_then(J::as_str).map(str::to_owned))
        .collect();
    let exprs = panels
        .iter()
        .flat_map(|panel| {
            panel
                .get("targets")
                .and_then(J::as_array)
                .map(|targets| targets.as_slice())
                .unwrap_or(&[])
        })
        .filter_map(|target| target.get("expr").and_then(J::as_str))
        .filter(|expr| !expr.is_empty())
        .map(str::to_owned)
        .collect();
    (titles, exprs)
}

#[test]
fn dashboard_panels_use_only_aggregate_metrics_and_document_receipts() {
    let dashboard = json("infra/observability/spec066.dashboard.json");
    assert_eq!(
        dashboard.get("uid").and_then(J::as_str),
        Some("openvietgis-spec066-ops")
    );
    let (titles, queries) = titles_and_exprs(&dashboard);
    for title in [
        "HTTP request latency (p95 / p99)",
        "HTTP server error ratio",
        "HTTP request rate",
        "Private tile cache",
        "API process memory",
        "Private tile cache observations",
        "Build and deployment receipts",
    ] {
        assert!(titles.iter().any(|t| t == title), "{title}");
    }

    let rules = yaml("infra/observability/spec066.rules.yml");
    let record_names: BTreeSet<&str> = rules["groups"][0]["rules"]
        .seq()
        .iter()
        .filter_map(|rule| rule.get("record").map(Y::s))
        .collect();
    let expected: BTreeSet<&str> = [
        "ovg:http_latency:p95_5m",
        "ovg:http_latency:p99_5m",
        "ovg:http_errors:ratio_5m",
        "ovg:http_requests:rate_5m",
        "ovg:tile_cache:hit_ratio_5m",
        "ovg:tile_cache:capacity_ratio",
        "ovg:api:resident_memory_bytes",
        "ovg:api:max_instance_resident_memory_bytes",
    ]
    .into_iter()
    .collect();
    // Every recording rule displayed by the dashboard is declared in the shipped rules file.
    // Raw cache counters are exported directly by TileCache.
    let queried: BTreeSet<&str> = queries.iter().map(String::as_str).collect();
    assert!(expected.is_subset(&queried));
    let displayed_records: BTreeSet<&str> = queried.intersection(&record_names).copied().collect();
    assert_eq!(displayed_records, expected);

    let serialized = ovg_pyjson::dumps(&dashboard).to_lowercase();
    for forbidden in [
        "organization_id",
        "project_id",
        "actor_id",
        "feature_id",
        "token=",
        "route=",
    ] {
        assert!(!serialized.contains(forbidden), "{forbidden}");
    }
    let content = dashboard
        .get("panels")
        .and_then(J::as_array)
        .and_then(|panels| {
            panels.iter().find(|p| {
                p.get("title").and_then(J::as_str) == Some("Build and deployment receipts")
            })
        })
        .and_then(|panel| panel.get("options"))
        .and_then(|options| options.get("content"))
        .and_then(J::as_str)
        .expect("receipt panel content");
    assert!(content.contains("release-qualification.json"));
    assert!(content.contains("deployment-observation.json"));
    assert!(content.contains("not deployment approval"));
}
