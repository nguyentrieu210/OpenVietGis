//! Ports of tools/tests/test_validate_manifest.py, test_canonical_frontend_gate.py and the
//! structural half of test_contracts.py. These assert repository facts (package.json
//! scripts, ci.yml, compose files) against the post-retirement form in which the gates
//! run through `ovg-ops <subcommand>` instead of `tools/check_*.py`.
//! UNVERIFIED: written without being compiled or run; the YAML reader is the subset
//! parser in tests/support/mod.rs.
//!
//! Not ported (Python-runtime-only assertions that disappear with the Python gates; the
//! step order and policy assertions they sat next to are ported): `uv sync --project
//! apps/api --frozen`, `ruff check`, `mypy`, `pytest apps/api/tests/...`,
//! `tools.run_with_test_database` and `get_engine().connect()` command contents.

mod support;

use support::{exists, npm_script, npm_script_names, ops_in, read, root, urlsplit, yaml, yaml_top, Y};

const SUBCOMMAND_SCRIPTS: [(&str, &str); 4] = [
    ("validate:contracts", "check-contracts"),
    ("validate:scope", "check-scope"),
    ("validate:arch", "check-architecture"),
    ("validate:docs", "check-docs"),
];

const RETIRED_SCRIPT_PATHS: [&str; 6] = [
    "tools/check_contracts.py",
    "tools/check_scope.py",
    "tools/check_architecture.py",
    "tools/check_docs.py",
    "tools/check_secret_surfaces.py",
    "tools/check_tenant_timing.py",
];

fn same_map(a: &Y, b: &Y) -> bool {
    a.entries().len() == b.entries().len()
        && a.entries()
            .iter()
            .all(|(key, value)| b.get(key).is_some_and(|other| other == value))
}

/// Some command line that runs `ovg-ops` with `subcommand`.
fn invokes_ovg_ops(commands: &str, subcommand: &str) -> bool {
    commands
        .lines()
        .any(|line| line.contains("ovg-ops") && line.contains(subcommand))
}

// ------------------------------------------------------ test_validate_manifest.py

#[test]
fn root_validation_manifest_contains_all_mandatory_categories() {
    let scripts = npm_script_names("package.json");
    let validate = npm_script("package.json", "validate");
    for category in [
        "validate:runtime",
        "validate:ts",
        "validate:contracts",
        "validate:scope",
        "validate:arch",
        "validate:docs",
        "validate:integration",
        "validate:e2e",
        "validate:e2e:bootstrap",
    ] {
        assert!(scripts.iter().any(|name| name == category), "{category}");
        assert!(validate.contains(category), "{category} not in validate");
    }
    // `validate:py` is retired with the Python gates; while it still exists it must stay mandatory.
    if scripts.iter().any(|name| name == "validate:py") {
        assert!(validate.contains("validate:py"));
    }
    // Python: "tools/check_tenant_timing.py" in scripts["validate"]; now through ovg-ops.
    assert!(invokes_ovg_ops(&validate.replace(" && ", "\n"), "check-tenant-timing"));
    assert!(invokes_ovg_ops(&validate.replace(" && ", "\n"), "check-secret-surfaces"));
}

#[test]
fn gate_scripts_run_through_ovg_ops_not_python_paths() {
    for (script, subcommand) in SUBCOMMAND_SCRIPTS {
        let text = npm_script("package.json", script);
        assert!(
            invokes_ovg_ops(&text.replace(" && ", "\n"), subcommand),
            "{script}: {text}"
        );
    }
    for name in npm_script_names("package.json") {
        let text = npm_script("package.json", &name);
        for retired in RETIRED_SCRIPT_PATHS {
            assert!(!text.contains(retired), "{name} still runs {retired}");
        }
    }
}

#[test]
fn ci_uses_the_dedicated_database_and_reference_identity_fixture() {
    let jobs = yaml_top(".github/workflows/ci.yml", "jobs");
    let job = &jobs["validate"];
    let env = &job["env"];
    let owner = urlsplit(env["OPENVIETGIS_MIGRATION_DATABASE_URL"].s());
    let runtime = urlsplit(env["OPENVIETGIS_RUNTIME_DATABASE_URL"].s());

    assert_eq!(env["OPENVIETGIS_ENVIRONMENT"].s(), "test");
    assert_eq!(
        env["OPENVIETGIS_TEST_DATABASE_URL"].s(),
        env["OPENVIETGIS_MIGRATION_DATABASE_URL"].s()
    );
    assert_eq!(
        env["OPENVIETGIS_DATABASE_URL"].s(),
        env["OPENVIETGIS_TEST_DATABASE_URL"].s()
    );
    assert_eq!(owner.hostname, "127.0.0.1");
    assert_eq!(runtime.hostname, "127.0.0.1");
    assert_eq!((owner.port, runtime.port), (Some(54330), Some(54330)));
    assert_eq!(owner.path, "/openvietgis_test");
    assert_eq!(runtime.path, "/openvietgis_test");
    assert_eq!(owner.username, "openvietgis");
    assert_eq!(runtime.username, "openvietgis_runtime");

    let compose = yaml("infra/dev/compose.yaml");
    let database = &compose["services"]["postgres-test"];
    assert_eq!(database["environment"]["POSTGRES_DB"].s(), "openvietgis_test");
    assert_eq!(database["ports"].strs(), vec!["127.0.0.1:54330:5432"]);
    assert!(database["volumes"]
        .strs()
        .iter()
        .any(|volume| volume.contains("001-runtime-role.sql")));

    let identity = &yaml("infra/dev/compose.identity.yaml")["services"]["keycloak"];
    assert_eq!(identity["ports"].strs(), vec!["127.0.0.1:18080:8080"]);
    assert_eq!(identity["environment"]["KC_HEALTH_ENABLED"].s(), "true");
    assert!(identity["command"].strs().contains(&"--import-realm"));
    assert!(identity["volumes"]
        .strs()
        .iter()
        .any(|volume| volume.contains("realm-openvietgis.json")));

    let commands = job.run_commands();
    let position = |predicate: &dyn Fn(&str) -> bool, what: &str| {
        commands
            .iter()
            .position(|command| predicate(command))
            .unwrap_or_else(|| panic!("no validate step: {what}"))
    };
    let start = position(&|c| c.contains("up --detach --wait"), "compose up");
    assert!(commands[start].trim_end().ends_with("postgres-test keycloak"));
    assert!(commands[start]
        .contains("-f infra/dev/compose.yaml -f infra/dev/compose.identity.yaml"));
    let realm = position(
        &|c| c.contains("/.well-known/openid-configuration"),
        "realm discovery",
    );
    // The migration step is found by its (runtime-neutral) name, not by Python module text.
    let migration_run = job["steps"]
        .seq()
        .iter()
        .find(|step| step.get("name").is_some_and(|n| n.s().contains("migrations")))
        .and_then(|step| step.get("run"))
        .map(|run| run.s().to_owned())
        .expect("a validate step applying migrations");
    let migration = position(&|c| c == migration_run, "migrations");
    let frontend_validation = position(&|c| c.trim() == "pnpm validate", "pnpm validate");
    assert!(start < realm && realm < migration);
    assert!(migration < frontend_validation);
    assert!(commands.iter().any(|c| c.trim() == "pnpm install --frozen-lockfile"));
    let timing = position(
        &|c| invokes_ovg_ops(c, "check-tenant-timing"),
        "ovg-ops check-tenant-timing",
    );
    assert!(frontend_validation < timing);
    let scan = position(
        &|c| invokes_ovg_ops(c, "check-secret-surfaces"),
        "ovg-ops check-secret-surfaces",
    );
    assert!(frontend_validation < scan);
}

#[test]
fn backend_ci_is_independent_of_javascript_dependency_install() {
    let jobs = yaml_top(".github/workflows/ci.yml", "jobs");
    let (backend, frontend, native) = (&jobs["backend"], &jobs["validate"], &jobs["native-api"]);
    // Both consumers depend only on the shared native build, never each other.
    assert_eq!(backend["needs"].s(), "native-api");
    assert_eq!(frontend["needs"].s(), "native-api");
    assert!(!native.has("needs"));
    let native_commands: String = native["steps"]
        .seq()
        .iter()
        .map(|step| step.get("run").map_or("", Y::s))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!native_commands.contains("pnpm"));
    assert!(!native_commands.contains("npm "));
    for step in native["steps"].seq().iter().chain(backend["steps"].seq()) {
        let uses = step.get("uses").map_or("", Y::s);
        assert!(!uses.contains("setup-node") && !uses.contains("pnpm/"), "{uses}");
    }
    assert!(native_commands.contains("cargo build --locked"));
    assert!(same_map(&backend["env"], &frontend["env"]));

    let all_commands = backend.run_commands().join("\n");
    assert!(!all_commands.contains("pnpm"));
    for subcommand in ["check-contracts", "check-scope", "check-architecture", "check-docs"] {
        assert!(
            invokes_ovg_ops(&all_commands, subcommand),
            "backend job does not run ovg-ops {subcommand}"
        );
    }
    assert!(all_commands.contains("up --detach --wait"));
    assert!(backend["steps"].seq().iter().any(|step| {
        step.get("env")
            .and_then(|env| env.get("OPENVIETGIS_LIVE_OIDC"))
            .is_some_and(|value| value.s() == "1")
    }));

    let workflow = read(".github/workflows/ci.yml");
    for retired in RETIRED_SCRIPT_PATHS {
        assert!(!workflow.contains(retired), "ci.yml still runs {retired}");
    }
}

// ------------------------------------------- test_canonical_frontend_gate.py

#[test]
fn ci_validation_builds_canonical_production_frontend() {
    let script = npm_script("package.json", "validate:ts");
    assert!(script.contains("pnpm --filter @openvietgis/web-next build"));
    let docker = read("infra/prod/Dockerfile.web");
    assert!(docker.contains("pnpm --filter @openvietgis/web-next build"));
    assert!(docker.contains("/app/apps/web-next/dist"));
}

#[test]
fn canonical_frontend_has_build_script() {
    let package = support::json("apps/web-next/package.json");
    assert_eq!(
        package.get("name").and_then(ovg_pyjson::J::as_str),
        Some("@openvietgis/web-next")
    );
    assert!(npm_script("apps/web-next/package.json", "build").contains("vite build"));
}

#[test]
fn ci_runs_built_workspace_and_mcp_regression() {
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("pnpm validate:canonical-smoke"));
    // The MCP regression step moved with the MCP runtime; either location satisfies the gate.
    assert!(
        ci.contains("working-directory: apps/mcp") || ci.contains("apps/mcp-rust"),
        "ci.yml has no MCP regression step"
    );
    assert!(npm_script("package.json", "validate:canonical-smoke")
        .contains("run-canonical-smoke.mjs"));
    let smoke = read("apps/web-next/run-canonical-smoke.mjs");
    assert!(smoke.contains("host:\"127.0.0.1\""));
    assert!(smoke.contains("spatial-mode-smoke.mjs"));
    assert!(smoke.contains("core-toolkit-smoke.mjs"));
}

// ------------------------------------------------- test_contracts.py (structure)

const CONTRACTS: [&str; 6] = [
    "auth-session",
    "tenant-core",
    "service-admin",
    "spatial-catalog",
    "map-workspace",
    "import-export",
];

#[test]
fn contract_files_exist_for_all_integrated_contracts() {
    for name in CONTRACTS {
        assert!(exists(&format!("contracts/openapi/{name}-api.yaml")), "{name}");
        assert!(
            exists(&format!("packages/client-sdk/src/generated/{name}.ts")),
            "{name}"
        );
    }
}

/// Needs the `check-contracts` subcommand (the validator is implemented separately from
/// these tests); until it is registered in main.rs this fails with exit code 2.
#[test]
fn contract_validation_covers_all_integrated_contracts() {
    let result = ops_in(Some(&root()), &[], &["check-contracts"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}{}",
        support::out(&result),
        support::err(&result)
    );
}

#[test]
fn sdk_generator_covers_all_integrated_contracts() {
    let script = npm_script("packages/client-sdk/package.json", "generate:contracts");
    let commands: Vec<&str> = script.split(" && ").collect();
    for name in CONTRACTS {
        let expected = format!(
            "openapi-typescript ../../contracts/openapi/{name}-api.yaml -o src/generated/{name}.ts"
        );
        assert!(commands.contains(&expected.as_str()), "{name}");
    }
}
