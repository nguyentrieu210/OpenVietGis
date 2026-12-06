//! `spec085-postgis-tests`: run the `#[ignore]`d SPEC 085 PostGIS suites against a migrated,
//! disposable test database, which no CI job did before.
//!
//!   ovg-ops spec085-postgis-tests [--only a,b] [--scratch-url URL] [--allow-missing-fixtures] [--dry-run]
//!
//! The database comes from `run-with-test-database`'s machinery (`build_test_environment`:
//! `openvietgis_test` only, no query parameters, no libpq overrides) and is migrated through
//! `migrate_up` (core, then module chains). Each suite is then one
//! `cargo test --locked -p <package> --test <target> -- --ignored --test-threads=1` child
//! whose `OVG085_TEST_*` / `OVG_HN_TEST_*` variables are set for that child only:
//!   * `ISOLATED=1` and the `*_URL` values are derived from the validated test database; a
//!     value of the same name in the caller's environment is dropped, never forwarded;
//!   * fixture ids (tenants, editors, sessions, cookies, source) need seeded rows and are
//!     forwarded from the caller's environment by exact name; missing ones are listed (names
//!     only, never values) and fail the run unless `--allow-missing-fixtures` skips those suites;
//!   * `spec085_migration_runner` and the round-trip half of `spec085_project_publish`
//!     downgrade an empty database, so they need `--scratch-url` (`ovg085_scratch_<name>` on
//!     the dev test port) plus the usual `OVG_ALLOW_DESTRUCTIVE_RESET=<db>@<port>` confirmation
//!     and, under CI, `OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI=1`.
//!
//! `spec085_rls_inventory` (lane 02) is the `rls_inventory` suite: it needs only the scratch URL.
//!
//! `--scratch-url` must be a FRESH, EMPTY database for each invocation (migration_runner and the
//! project_publish round trip start from empty; rls_inventory may leave it at head). The command
//! runs the suites that need an empty database first, the ones that leave it migrated last, and
//! refuses to start when the database already has `alembic_version` (checked with `psql`,
//! `OVG_PSQL_BIN` as in `seed-identity-e2e`).
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use crate::seed_identity::psql_execute;
use crate::testdb::{
    assert_no_libpq_overrides, assert_scratch_destructive_allowed, build_test_environment,
    migrate_up, parse_url, DbUrl,
};
use std::collections::BTreeMap;
use std::process::Command;

const USAGE: &str = "usage: ovg-ops spec085-postgis-tests [--only a,b] [--scratch-url URL] [--allow-missing-fixtures] [--dry-run]\n  --scratch-url must be a fresh, empty ovg085_scratch_<name> database for each invocation";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// Runtime-role URL of the validated test database.
    Runtime,
    /// Owner URL of the validated test database.
    Owner,
    /// The `--scratch-url` database.
    Scratch,
}

pub struct Suite {
    pub name: &'static str,
    pub package: &'static str,
    pub test: &'static str,
    /// `OVG085_TEST_` or `OVG_HN_TEST_`.
    pub prefix: &'static str,
    derived: &'static [(&'static str, Source)],
    /// Fixture variables (without the prefix) the caller must provide.
    pub fixtures: &'static [&'static str],
}

const STORAGE: &str = "ovg-storage";
const API: &str = "openvietgis-api-rust";
const P085: &str = "OVG085_TEST_";

pub const SUITES: &[Suite] = &[
    Suite {
        name: "regions",
        package: STORAGE,
        test: "spec085_regions",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[
            "ORG",
            "PROJECT",
            "ADMIN",
            "ADMIN_SESSION",
            "MEMBER",
            "LAYER",
            "OTHER_ORG",
            "OTHER_PROJECT",
            "OTHER_ADMIN",
            "OTHER_ADMIN_SESSION",
        ],
    },
    Suite {
        name: "project_publish",
        package: STORAGE,
        test: "spec085_project_publish",
        prefix: P085,
        derived: &[
            ("RUNTIME_URL", Source::Runtime),
            ("MIGRATION_URL", Source::Scratch),
            // owner connection to the SAME migrated test database as RUNTIME_URL
            ("OWNER_URL", Source::Owner),
        ],
        fixtures: &[
            "ORG",
            "PUBLISHER",
            "PUBLISHER_SESSION",
            "OTHER",
            "OTHER_SESSION",
            "SOURCE_PROJECT",
        ],
    },
    Suite {
        name: "edit_acl_leases",
        package: STORAGE,
        test: "spec085_edit_acl_leases",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[
            "ORG",
            "PROJECT",
            "SOURCE",
            "LAYER",
            "ADMIN",
            "ADMIN_SESSION",
            "OTHER",
            "OTHER_SESSION",
            "SCOPED",
            "SCOPED_SESSION",
        ],
    },
    Suite {
        name: "features_branches",
        package: STORAGE,
        test: "spec085_features_branches",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[
            "ORG",
            "PROJECT",
            "SOURCE",
            "SCHEMA",
            "ACTOR_A",
            "ACTOR_B",
            "SESSION_A",
            "SESSION_B",
        ],
    },
    Suite {
        name: "attribute_rebase",
        package: STORAGE,
        test: "spec085_attribute_rebase",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[
            "ORG",
            "PROJECT",
            "SOURCE",
            "SCHEMA",
            "ACTOR_A",
            "ACTOR_B",
            "SESSION_A",
            "SESSION_B",
            "OUTSIDER",
            "OUTSIDER_SESSION",
        ],
    },
    Suite {
        name: "migration_runner",
        package: STORAGE,
        test: "spec085_migration_runner",
        prefix: P085,
        derived: &[("MIGRATION_URL", Source::Scratch)],
        fixtures: &[],
    },
    Suite {
        name: "rls_inventory",
        package: STORAGE,
        test: "spec085_rls_inventory",
        prefix: P085,
        derived: &[("MIGRATION_URL", Source::Scratch)],
        fixtures: &[],
    },
    Suite {
        name: "identity_migration",
        package: STORAGE,
        test: "spec085_identity_migration",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[],
    },
    Suite {
        name: "logout_all",
        package: STORAGE,
        test: "spec085_logout_all",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[],
    },
    Suite {
        name: "spec090_ogc_publications",
        package: STORAGE,
        test: "spec090_ogc_publications",
        prefix: P085,
        derived: &[("RUNTIME_URL", Source::Runtime)],
        fixtures: &[
            "ORG",
            "PROJECT",
            "ADMIN",
            "ADMIN_SESSION",
            "LAYER",
            "OTHER_ORG",
            "OTHER_PROJECT",
            "OTHER_ADMIN",
            "OTHER_ADMIN_SESSION",
            "SERVICE_TOKEN",
            "REVOKED_TOKEN",
        ],
    },
    Suite {
        name: "house_numbering_integration",
        package: API,
        test: "house_numbering_integration",
        prefix: "OVG_HN_TEST_",
        derived: &[
            ("RUNTIME_URL", Source::Runtime),
            ("ADMIN_URL", Source::Owner),
        ],
        fixtures: &[
            "ORG",
            "PROJECT",
            "OWNER_COOKIE",
            "MEMBER_COOKIE",
            "OUTSIDER_COOKIE",
        ],
    },
];

/// Suites that leave the scratch database migrated; they run after those needing it empty.
const LEAVES_SCRATCH_MIGRATED: &[&str] = &["rls_inventory"];

/// Arguments after `cargo`.
pub fn cargo_args(suite: &Suite) -> Vec<String> {
    [
        "test",
        "--locked",
        "-p",
        suite.package,
        "--test",
        suite.test,
        "--",
        "--ignored",
        "--test-threads=1",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// sqlx wants `postgresql://`; the validated environment keeps the SQLAlchemy spelling.
fn sqlx_url(url: &str) -> String {
    url.replacen("postgresql+psycopg://", "postgresql://", 1)
}

pub struct Plan {
    pub suite: &'static Suite,
    pub args: Vec<String>,
    /// Set for this child only.
    pub env: BTreeMap<String, String>,
    /// Missing fixture variables by full name (never values) or `--scratch-url`.
    pub missing: Vec<String>,
}

pub fn plan(
    suite: &'static Suite,
    validated: &BTreeMap<String, String>,
    caller: &BTreeMap<String, String>,
    scratch: Option<&str>,
) -> Plan {
    let mut env = BTreeMap::new();
    let mut missing = Vec::new();
    for (key, value) in validated {
        if key.starts_with("OPENVIETGIS_") {
            env.insert(key.clone(), value.clone());
        }
    }
    env.insert(format!("{}ISOLATED", suite.prefix), "1".to_owned());
    for (name, source) in suite.derived {
        let value = match source {
            Source::Runtime => validated.get("OPENVIETGIS_RUNTIME_DATABASE_URL").cloned(),
            Source::Owner => validated.get("OPENVIETGIS_MIGRATION_DATABASE_URL").cloned(),
            Source::Scratch => scratch.map(str::to_owned),
        };
        match value {
            Some(url) => {
                env.insert(format!("{}{name}", suite.prefix), sqlx_url(&url));
            }
            None => {
                let label = match source {
                    Source::Scratch => "--scratch-url (an ovg085_scratch_<name> database)",
                    Source::Runtime => "runtime URL of the validated test database",
                    Source::Owner => "owner URL of the validated test database",
                }
                .to_owned();
                if !missing.contains(&label) {
                    missing.push(label);
                }
            }
        }
    }
    for name in suite.fixtures {
        let key = format!("{}{name}", suite.prefix);
        match caller.get(&key).filter(|value| !value.is_empty()) {
            Some(value) => {
                env.insert(key, value.clone());
            }
            None => missing.push(key),
        }
    }
    Plan {
        suite,
        args: cargo_args(suite),
        env,
        missing,
    }
}

const SCRATCH_NOT_EMPTY: &str = "ovg085-scratch-not-empty";
const SCRATCH_EMPTY_SQL: &str = "DO $$ BEGIN IF to_regclass('alembic_version') IS NOT NULL THEN RAISE EXCEPTION 'ovg085-scratch-not-empty'; END IF; END $$";

/// Maps the `psql` failure of the emptiness check to a clear refusal.
fn scratch_check_error(stderr: &str) -> String {
    if stderr.contains(SCRATCH_NOT_EMPTY) {
        "Refusing to run: the scratch database already has alembic_version; use a fresh empty ovg085_scratch_<name> database per invocation".to_owned()
    } else {
        format!("cannot check that the scratch database is empty: {stderr}")
    }
}

fn assert_scratch_empty(url: &DbUrl) -> Result<(), String> {
    psql_execute(url, SCRATCH_EMPTY_SQL).map_err(|stderr| scratch_check_error(&stderr))
}

/// Inherited variables the child must not see: libpq settings, any fixture variable of the
/// caller (re-set from the validated values instead) and the destructive confirmations.
pub fn removals(caller: &BTreeMap<String, String>) -> Vec<String> {
    caller
        .keys()
        .filter(|key| {
            let upper = key.to_ascii_uppercase();
            upper.starts_with("PG")
                || key.starts_with("OVG085_TEST_")
                || key.starts_with("OVG_HN_TEST_")
                || key.as_str() == "OVG_ALLOW_DESTRUCTIVE_RESET"
                || key.as_str() == "OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI"
        })
        .cloned()
        .collect()
}

fn select(only: Option<&str>) -> Result<Vec<&'static Suite>, String> {
    let Some(only) = only else {
        return Ok(SUITES.iter().collect());
    };
    let mut chosen = Vec::new();
    for name in only
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        let suite = SUITES
            .iter()
            .find(|suite| suite.name == name)
            .ok_or_else(|| {
                format!(
                    "unknown suite {name}; known: {}",
                    SUITES
                        .iter()
                        .map(|suite| suite.name)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        if !chosen.iter().any(|known: &&Suite| known.name == name) {
            chosen.push(suite);
        }
    }
    if chosen.is_empty() {
        return Err("--only needs at least one suite name".to_owned());
    }
    Ok(chosen)
}

fn run_inner(rest: &[String]) -> Result<i32, String> {
    let parsed = args::parse(
        rest,
        &["only", "scratch-url"],
        &["allow-missing-fixtures", "dry-run"],
    )
    .map_err(|error| format!("{USAGE}\nerror: {error}"))?;
    if !parsed.positional.is_empty() {
        return Err(USAGE.to_owned());
    }
    let suites = select(parsed.opt("only"))?;
    let caller: BTreeMap<String, String> = std::env::vars().collect();
    let get = |key: &str| caller.get(key).cloned();
    let validated = build_test_environment(&caller)?;
    let scratch = parsed.opt("scratch-url");
    let mut scratch_url = None;
    if let Some(url) = scratch.filter(|_| {
        suites.iter().any(|suite| {
            suite
                .derived
                .iter()
                .any(|(_, source)| *source == Source::Scratch)
        })
    }) {
        let parsed_url = parse_url(url)?;
        assert_no_libpq_overrides("scratch tests", &parsed_url, &get)?;
        assert_scratch_destructive_allowed(&parsed_url, &get)?;
        scratch_url = Some(parsed_url);
    }
    let mut suites = suites;
    // stable: empty-database suites first, those that leave it migrated last
    suites.sort_by_key(|suite| LEAVES_SCRATCH_MIGRATED.contains(&suite.name));
    let plans: Vec<Plan> = suites
        .into_iter()
        .map(|suite| plan(suite, &validated, &caller, scratch))
        .collect();
    let allow_missing = parsed.opt("allow-missing-fixtures").is_some();
    let (ready, blocked): (Vec<&Plan>, Vec<&Plan>) =
        plans.iter().partition(|plan| plan.missing.is_empty());
    for plan in &blocked {
        println!("{}: missing {}", plan.suite.name, plan.missing.join(", "));
    }
    if !blocked.is_empty() && !allow_missing {
        return Err(
            "missing fixture variables (set them, or pass --allow-missing-fixtures to skip those suites)"
                .to_owned(),
        );
    }
    if ready.is_empty() {
        return Err("no suite is runnable".to_owned());
    }
    if parsed.opt("dry-run").is_some() {
        for plan in &ready {
            println!(
                "{}: cargo {}\n  child env: {}",
                plan.suite.name,
                plan.args.join(" "),
                plan.env.keys().cloned().collect::<Vec<_>>().join(" ")
            );
        }
        return Ok(0);
    }
    if let Some(url) = scratch_url.as_ref().filter(|_| {
        ready.iter().any(|plan| {
            plan.suite
                .derived
                .iter()
                .any(|(_, source)| *source == Source::Scratch)
        })
    }) {
        assert_scratch_empty(url)?;
    }
    let root = repo_root(None)?;
    migrate_up(&validated, &root)?;
    let drop_keys = removals(&caller);
    let mut failed = Vec::new();
    for plan in ready {
        println!("== {}", plan.suite.name);
        let mut command = Command::new("cargo");
        command.args(&plan.args).current_dir(&root);
        for key in &drop_keys {
            command.env_remove(key);
        }
        let status = command
            .envs(&plan.env)
            .status()
            .map_err(|error| format!("cannot start cargo: {error}"))?;
        if !status.success() {
            failed.push(plan.suite.name);
        }
    }
    if failed.is_empty() {
        Ok(0)
    } else {
        eprintln!("failed suites: {}", failed.join(", "));
        Ok(1)
    }
}

pub fn run(rest: &[String]) -> i32 {
    match run_inner(rest) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("RuntimeError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(items: &[(&str, &str)]) -> BTreeMap<String, String> {
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn suite(name: &str) -> &'static Suite {
        SUITES.iter().find(|suite| suite.name == name).unwrap()
    }

    fn validated() -> BTreeMap<String, String> {
        build_test_environment(&BTreeMap::new()).unwrap()
    }

    #[test]
    fn command_is_the_locked_ignored_single_threaded_test_target() {
        assert_eq!(
            cargo_args(suite("regions")).join(" "),
            "test --locked -p ovg-storage --test spec085_regions -- --ignored --test-threads=1"
        );
        assert_eq!(
            cargo_args(suite("house_numbering_integration")).join(" "),
            "test --locked -p openvietgis-api-rust --test house_numbering_integration -- --ignored --test-threads=1"
        );
    }

    #[test]
    fn suite_table_is_unique_and_names_real_test_targets() {
        let mut names: Vec<_> = SUITES.iter().map(|suite| suite.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SUITES.len());
        for suite in SUITES {
            assert!(suite.prefix == "OVG085_TEST_" || suite.prefix == "OVG_HN_TEST_");
            assert!(suite.test == suite.name || suite.test == format!("spec085_{}", suite.name));
            assert!(suite
                .fixtures
                .iter()
                .all(|name| name.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')));
        }
        // the test files exist (a renamed or deleted suite must be noticed here)
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for suite in SUITES {
            let base = if suite.package == "ovg-storage" {
                "crates/ovg-storage/tests"
            } else {
                "apps/api-rust/tests"
            };
            let file = root.join(base).join(format!("{}.rs", suite.test));
            let dir = root.join(base).join(suite.test);
            assert!(file.is_file() || dir.is_dir(), "{}", suite.test);
        }
    }

    #[test]
    fn isolated_and_urls_are_derived_from_the_validated_database_not_the_caller() {
        let caller = map(&[
            (
                "OVG085_TEST_RUNTIME_URL",
                "postgresql://u:p@live.example.com/customer",
            ),
            ("OVG085_TEST_ISOLATED", "0"),
        ]);
        let plan = plan(suite("logout_all"), &validated(), &caller, None);
        assert!(plan.missing.is_empty());
        assert_eq!(plan.env["OVG085_TEST_ISOLATED"], "1");
        assert_eq!(
            plan.env["OVG085_TEST_RUNTIME_URL"],
            "postgresql://openvietgis_runtime:openvietgis-runtime-dev@localhost:54330/openvietgis_test"
        );
        assert_eq!(plan.env["OPENVIETGIS_ENVIRONMENT"], "test");
        let removed = removals(&caller);
        assert!(removed.contains(&"OVG085_TEST_RUNTIME_URL".to_owned()));
    }

    #[test]
    fn missing_fixtures_are_listed_by_name_and_forwarded_by_exact_name() {
        let caller = map(&[
            ("OVG_HN_TEST_ORG", "11111111-1111-1111-1111-111111111111"),
            ("OVG_HN_TEST_OWNER_COOKIE", "ovg_session=secret-cookie"),
            ("OVG085_TEST_ORG", "not-for-this-suite"),
        ]);
        let plan = plan(
            suite("house_numbering_integration"),
            &validated(),
            &caller,
            None,
        );
        assert_eq!(
            plan.missing,
            [
                "OVG_HN_TEST_PROJECT",
                "OVG_HN_TEST_MEMBER_COOKIE",
                "OVG_HN_TEST_OUTSIDER_COOKIE"
            ]
        );
        assert!(plan
            .missing
            .iter()
            .all(|entry| !entry.contains("secret-cookie")));
        assert_eq!(
            plan.env["OVG_HN_TEST_OWNER_COOKIE"],
            "ovg_session=secret-cookie"
        );
        assert!(!plan.env.contains_key("OVG085_TEST_ORG"));
        assert_eq!(
            plan.env["OVG_HN_TEST_ADMIN_URL"],
            "postgresql://openvietgis:openvietgis@localhost:54330/openvietgis_test"
        );
    }

    #[test]
    fn scratch_suites_need_a_scratch_url_and_get_it_for_both_variables() {
        let none = plan(
            suite("migration_runner"),
            &validated(),
            &BTreeMap::new(),
            None,
        );
        assert_eq!(
            none.missing,
            ["--scratch-url (an ovg085_scratch_<name> database)"]
        );
        let url = "postgresql://owner:pw@127.0.0.1:54330/ovg085_scratch_runner";
        let caller = map(&[
            ("OVG085_TEST_ORG", "o"),
            ("OVG085_TEST_SOURCE_PROJECT", "source"),
            ("OVG085_TEST_PUBLISHER", "p"),
            ("OVG085_TEST_PUBLISHER_SESSION", "ps"),
            ("OVG085_TEST_OTHER", "x"),
            ("OVG085_TEST_OTHER_SESSION", "xs"),
        ]);
        let with = plan(suite("project_publish"), &validated(), &caller, Some(url));
        assert!(with.missing.is_empty(), "{:?}", with.missing);
        assert_eq!(with.env["OVG085_TEST_MIGRATION_URL"], url);
        // OWNER_URL is the owner connection to the migrated test database, not the scratch one
        assert_eq!(
            with.env["OVG085_TEST_OWNER_URL"],
            "postgresql://openvietgis:openvietgis@localhost:54330/openvietgis_test"
        );
        assert!(with.env["OVG085_TEST_RUNTIME_URL"].ends_with("/openvietgis_test"));
    }

    #[test]
    fn missing_validated_urls_are_not_reported_as_a_missing_scratch_url() {
        let mut broken = validated();
        broken.remove("OPENVIETGIS_RUNTIME_DATABASE_URL");
        broken.remove("OPENVIETGIS_MIGRATION_DATABASE_URL");
        let plan = plan(
            suite("project_publish"),
            &broken,
            &BTreeMap::new(),
            Some("postgresql://o:p@localhost:54330/ovg085_scratch_x"),
        );
        assert!(plan
            .missing
            .contains(&"runtime URL of the validated test database".to_owned()));
        assert!(plan
            .missing
            .contains(&"owner URL of the validated test database".to_owned()));
        assert!(!plan
            .missing
            .iter()
            .any(|entry| entry.starts_with("--scratch-url")));
    }

    #[test]
    fn empty_scratch_suites_run_before_those_leaving_it_migrated() {
        let mut suites: Vec<&Suite> = SUITES.iter().collect();
        suites.sort_by_key(|suite| LEAVES_SCRATCH_MIGRATED.contains(&suite.name));
        let at = |name: &str| suites.iter().position(|suite| suite.name == name).unwrap();
        assert!(at("migration_runner") < at("rls_inventory"));
        assert!(at("project_publish") < at("rls_inventory"));
        assert_eq!(at("rls_inventory"), suites.len() - 1);
    }

    #[test]
    fn non_empty_scratch_database_is_refused_with_a_clear_error() {
        assert!(SCRATCH_EMPTY_SQL.contains(SCRATCH_NOT_EMPTY));
        let refused = scratch_check_error("ERROR:  ovg085-scratch-not-empty\n");
        assert!(refused.starts_with("Refusing to run") && refused.contains("fresh empty"));
        assert!(scratch_check_error("connection refused").starts_with("cannot check"));
    }

    #[test]
    fn child_never_inherits_libpq_settings_or_destructive_confirmations() {
        let caller = map(&[
            ("PGHOST", "live.example.com"),
            ("PGPASSWORD", "x"),
            ("OVG_ALLOW_DESTRUCTIVE_RESET", "openvietgis_test@54330"),
            ("OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI", "1"),
            ("PATH", "/usr/bin"),
        ]);
        let removed = removals(&caller);
        for key in [
            "PGHOST",
            "PGPASSWORD",
            "OVG_ALLOW_DESTRUCTIVE_RESET",
            "OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI",
        ] {
            assert!(removed.contains(&key.to_owned()), "{key}");
        }
        assert!(!removed.contains(&"PATH".to_owned()));
    }

    #[test]
    fn select_validates_suite_names() {
        assert_eq!(select(None).unwrap().len(), SUITES.len());
        assert_eq!(
            select(Some("regions, logout_all,regions")).unwrap().len(),
            2
        );
        assert!(matches!(select(Some("nope")), Err(reason) if reason.contains("known: regions")));
        assert!(select(Some(" , ")).is_err());
    }

    #[test]
    fn scratch_database_is_validated_with_the_destructive_rules() {
        let get = |confirm: Option<&'static str>, ci: Option<&'static str>| {
            move |key: &str| match key {
                "OVG_ALLOW_DESTRUCTIVE_RESET" => confirm.map(str::to_owned),
                "CI" => ci.map(str::to_owned),
                _ => None,
            }
        };
        let ok = parse_url("postgresql://o:p@localhost:54330/ovg085_scratch_runner").unwrap();
        assert!(assert_scratch_destructive_allowed(&ok, &get(None, None)).is_err());
        assert!(assert_scratch_destructive_allowed(
            &ok,
            &get(Some("ovg085_scratch_runner@54329"), None)
        )
        .is_err());
        assert_scratch_destructive_allowed(&ok, &get(Some("ovg085_scratch_runner@54330"), None))
            .unwrap();
        assert!(assert_scratch_destructive_allowed(
            &ok,
            &get(Some("ovg085_scratch_runner@54330"), Some("true"))
        )
        .is_err());
        for bad in [
            "postgresql://o:p@localhost:5433/ovg085_scratch_runner",
            "postgresql://o:p@localhost:54330/openvietgis_test",
            "postgresql://o:p@localhost:54330/ovg085_scratch_",
            "postgresql://o:p@localhost:54330/ovg085_scratch_Runner",
            "postgresql://o:p@live.example.com:54330/ovg085_scratch_runner",
            "postgresql://o:p@localhost:54330/ovg085_scratch_runner?host=live.example.com",
            "mysql://o:p@localhost:54330/ovg085_scratch_runner",
        ] {
            let url = parse_url(bad).unwrap();
            let confirm = get(Some("ovg085_scratch_runner@54330"), None);
            assert!(
                assert_scratch_destructive_allowed(&url, &confirm).is_err(),
                "{bad}"
            );
        }
    }
}
