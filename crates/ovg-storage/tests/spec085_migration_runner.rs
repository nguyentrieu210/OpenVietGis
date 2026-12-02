//! SPEC 085 lane 02 native migration runner qualification. UNVERIFIED: written, never run.
//!
//! The tests without `#[ignore]` need only the repository files. The database test needs a
//! DISPOSABLE empty database that already has the `openvietgis_runtime` role and PostGIS
//! available (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_MIGRATION_URL=postgres://owner@host/scratch
//! cargo test -p ovg-storage --test spec085_migration_runner -- --ignored
use std::path::PathBuf;

use ovg_storage::migrations::modules::{discover, run_module, version_table};
use ovg_storage::migrations::{
    is_local_dev_target, load_verified, run, Direction, Lock, Policy, RevisionSet, Target,
    DEV_DATABASE_PORTS,
};
use sqlx::{Connection, PgConnection};

fn sql_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql")
}

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

#[test]
fn lock_matches_sql_and_python() {
    let dir = sql_dir();
    let set = RevisionSet::load_dir(&dir).expect("load revisions");
    let lock = Lock::read(&dir.join("revisions.lock.json")).expect("read lock");
    lock.verify(&set).expect("SQL files match the lock");
    lock.verify_python(&dir.join("../versions"))
        .expect("Alembic sources match the lock");
    // One head, at or after 0068 (a later revision, e.g. project publish/clone/lineage,
    // may be appended; its SQL pair and lock entry come from `alembic_to_sql.mjs`).
    let heads = set.heads();
    assert_eq!(heads.len(), 1, "exactly one head: {heads:?}");
    for id in [
        "0066_region_management",
        "0067_data_branches",
        "0068_branch_review_lifecycle",
    ] {
        assert!(set.get(id).is_some(), "{id} must be present");
    }
    assert!(set.descends_from(heads[0], "0068_branch_review_lifecycle"));
    // The release candidate migrates natively by default; Alembic is the explicit bridge.
    assert_eq!(lock.default_engine, "native");
}

/// The real Alembic graph, including the 0029-0038 branches and the 0063 merge.
#[test]
fn fresh_database_order_is_topological_and_follows_the_alembic_walk() {
    let (set, _) = load_verified(&sql_dir()).expect("verified history");
    let order = set.ids_in_order();
    assert_eq!(
        order
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        order.len()
    );
    let at = |id: &str| {
        order
            .iter()
            .position(|x| x == id)
            .unwrap_or_else(|| panic!("{id} missing"))
    };
    // Parents always come first (merge points included).
    for id in order {
        let revision = set.get(id).expect("revision");
        for parent in &revision.down {
            assert!(at(parent) < at(id), "{parent} must precede {id}");
        }
    }
    assert_eq!(
        order.first().map(String::as_str),
        Some("0001_foundation_sample")
    );
    assert_eq!(order.last().map(String::as_str), Some(set.heads()[0]));
    // The 0063 merge follows both of its parents.
    assert!(at("0062_etl_job_delegations") < at("0063_merge_0052_0062"));
    assert!(at("0052_relation_write_scope") < at("0063_merge_0052_0062"));
    // Alembic finishes one branch before starting the next (pinned from its
    // _topological_sort over this graph, not from the order of the files): the
    // chat/collaboration branch is applied contiguously before the CAD branch, and the
    // 0052 relation-scope branch after the plugin chain it forked alongside.
    assert!(at("0029_team_chat_tasks") < at("0030_collaboration_realtime"));
    assert!(at("0030_collaboration_realtime") < at("0031_spatial_presence_events"));
    assert!(at("0031_spatial_presence_events") < at("0029_cad_documents"));
    assert!(at("0062_etl_job_delegations") < at("0052_relation_write_scope"));
    // The planner uses the same order for a fresh database and records each head change.
    let plan = set
        .plan_upgrade(&Default::default(), &Target::Head)
        .expect("plan");
    let planned: Vec<&str> = plan.steps.iter().map(|s| s.revision.as_str()).collect();
    assert_eq!(
        planned,
        order.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(
        plan.after.iter().map(String::as_str).collect::<Vec<_>>(),
        set.heads()
    );
}

#[test]
fn modules_have_a_verified_history_on_their_own_version_table() {
    let found = discover(&modules_dir()).expect("discover modules");
    let keys: Vec<&str> = found.iter().map(|m| m.key.as_str()).collect();
    assert!(keys.contains(&"house_numbering"), "{keys:?}");
    for module in &found {
        assert_eq!(module.version_table, version_table(&module.key));
        let (set, lock) = load_verified(&module.dir).expect("module history matches its lock");
        assert_eq!(lock.default_engine, "native");
        lock.verify_python(&module.dir.join("../versions"))
            .expect("module Alembic sources match the lock");
        assert_eq!(set.heads().len(), 1, "{} has one head", module.key);
    }
}

/// The runner's allow-list must stay the same table as the Node and ops tooling and the dev
/// compose file (the guard's only definition of "the local dev database").
#[test]
fn dev_database_table_matches_compose_and_the_other_tooling() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).expect(rel);
    let mjs = read("tools/native-dev-runtime.mjs");
    let ops = read("tools/ovg-ops/src/testdb.rs");
    let compose = read("infra/dev/compose.yaml");
    for (name, port) in DEV_DATABASE_PORTS {
        assert!(mjs.contains(&format!("[\"{name}\", \"{port}\"]")), "{name} in native-dev-runtime.mjs");
        assert!(ops.contains(&format!("(\"{name}\", {port})")), "{name} in testdb.rs");
        assert!(compose.contains(&format!("{port}:5432")), "port {port} in compose.yaml");
        assert!(
            is_local_dev_target(&format!("postgresql://o:pw@localhost:{port}/{name}")),
            "{name}:{port} is local dev"
        );
    }
    // The compose databases the table names are the ones the compose file creates.
    assert!(compose.contains("POSTGRES_DB: openvietgis\n") || compose.contains("POSTGRES_DB: openvietgis\r\n"));
    assert!(compose.contains("POSTGRES_DB: openvietgis_test"));
    assert_eq!(DEV_DATABASE_PORTS.len(), 3);
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and OVG085_TEST_MIGRATION_URL (disposable database)"]
async fn upgrade_head_then_downgrade_base_in_one_transaction_each() {
    assert_eq!(std::env::var("OVG085_TEST_ISOLATED").as_deref(), Ok("1"));
    let url = std::env::var("OVG085_TEST_MIGRATION_URL").expect("disposable database URL");
    let set = RevisionSet::load_dir(&sql_dir()).expect("load revisions");
    // Scratch version table: never the real alembic_version.
    let table = "ovg085_runner_test_version";
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    // A disposable database. The scratch URL need not be the dev compose database, so it
    // confirms itself with `--allow-destructive <name>`; the environment string never would.
    let name = ovg_storage::migrations::database_name(&url).expect("database name");
    let policy = Policy::new(Some("test".into()), &url, Some(name)).expect("policy");

    let dry = run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        false,
        &policy,
    )
    .await
    .expect("dry run");
    assert!(!dry.applied && dry.plan.steps.len() == set.ids_in_order().len());
    let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(table)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert!(!exists, "a dry run must not create the version table");

    let up = run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        true,
        &policy,
    )
    .await
    .expect("upgrade");
    assert_eq!(
        up.plan.after.iter().map(String::as_str).collect::<Vec<_>>(),
        set.heads()
    );

    let again = run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        true,
        &policy,
    )
    .await
    .expect("idempotent re-run");
    assert!(again.plan.steps.is_empty());

    // Alembic created its version table in public. Seed that table and install the
    // matching older module revision before running the canonical module migrator.
    const LEGACY_MODULE_HEAD: &str = "hn_0010_address_verification";
    const SHADOW_MODULE_HEAD: &str = "hn_0001_house_numbering";
    let module = discover(&modules_dir())
        .expect("discover modules")
        .into_iter()
        .find(|m| m.key == "house_numbering")
        .expect("house_numbering module");
    let (module_set, _) = load_verified(&module.dir).expect("module history");
    sqlx::raw_sql(
        "SET search_path TO public;
         CREATE TABLE public.alembic_version_house_numbering (
             version_num VARCHAR(32) NOT NULL PRIMARY KEY
         );",
    )
    .execute(&mut conn)
    .await
    .expect("create the legacy module version table");
    run(
        &mut conn,
        &module_set,
        &module.version_table,
        Direction::Up,
        &Target::Revision(LEGACY_MODULE_HEAD.into()),
        true,
        &policy,
    )
    .await
    .expect("install the older module revision");
    sqlx::raw_sql(
        "CREATE SCHEMA ovg085_module_shadow;
         CREATE TABLE ovg085_module_shadow.alembic_version_house_numbering (
             version_num VARCHAR(32) NOT NULL PRIMARY KEY
         );",
    )
    .execute(&mut conn)
    .await
    .expect("create the shadow version table");
    sqlx::query("INSERT INTO ovg085_module_shadow.alembic_version_house_numbering VALUES ($1)")
        .bind(SHADOW_MODULE_HEAD)
        .execute(&mut conn)
        .await
        .expect("seed the shadow version table");
    sqlx::query("SET search_path TO ovg085_module_shadow, public")
        .execute(&mut conn)
        .await
        .expect("put the shadow schema first on the search path");
    let plan = run_module(
        &mut conn,
        &module,
        Direction::Up,
        &Target::Head,
        false,
        &policy,
    )
    .await
    .expect("plan from the public module table");
    assert!(!plan.applied);
    assert_eq!(
        plan.plan.before,
        std::collections::BTreeSet::from([LEGACY_MODULE_HEAD.to_owned()])
    );
    assert_eq!(plan.plan.steps.len(), 1);
    assert_eq!(plan.plan.steps[0].revision, "hn_0011_survey_signoffs");
    let hn_up = run_module(
        &mut conn,
        &module,
        Direction::Up,
        &Target::Head,
        true,
        &policy,
    )
    .await
    .expect("module upgrade");
    assert_eq!(
        hn_up
            .plan
            .after
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        module_set.heads()
    );
    let public_revision: String =
        sqlx::query_scalar("SELECT version_num FROM public.alembic_version_house_numbering")
            .fetch_one(&mut conn)
            .await
            .expect("read the public module version table");
    assert_eq!(public_revision, "hn_0011_survey_signoffs");
    let hn_down = run_module(
        &mut conn,
        &module,
        Direction::Down,
        &Target::Base,
        true,
        &policy,
    )
    .await
    .expect("module downgrade");
    assert!(hn_down.plan.after.is_empty());
    let public_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM public.alembic_version_house_numbering")
            .fetch_one(&mut conn)
            .await
            .expect("read the downgraded public module version table");
    assert_eq!(public_rows, 0);
    let shadow_revision: String = sqlx::query_scalar(
        "SELECT version_num FROM ovg085_module_shadow.alembic_version_house_numbering",
    )
    .fetch_one(&mut conn)
    .await
    .expect("read the untouched shadow version table");
    assert_eq!(shadow_revision, SHADOW_MODULE_HEAD);
    sqlx::raw_sql(
        "SET search_path TO DEFAULT;
         DROP TABLE ovg085_module_shadow.alembic_version_house_numbering;
         DROP SCHEMA ovg085_module_shadow;
         DROP TABLE public.alembic_version_house_numbering;",
    )
    .execute(&mut conn)
    .await
    .expect("remove the module ledger fixture");

    // Without the confirmation a downgrade (any, base included) is refused before any script
    // runs, and the database is left untouched. Declaring OPENVIETGIS_ENVIRONMENT=test does
    // not help unless the URL is the dev compose database (localhost on its published port).
    let production = Policy::new(Some("production".into()), &url, None).expect("policy");
    for target in [Target::Base, Target::Revision("0067_data_branches".into())] {
        let refused = run(
            &mut conn,
            &set,
            table,
            Direction::Down,
            &target,
            true,
            &production,
        )
        .await;
        assert!(refused.is_err(), "downgrade to {target:?} must be refused");
    }
    let still = run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        false,
        &production,
    )
    .await
    .expect("status after refusals");
    assert!(still.plan.steps.is_empty());
    // With the database name confirmed, the same downgrade is allowed.
    let name = ovg_storage::migrations::database_name(&url).expect("database name");
    let confirmed = Policy::new(Some("production".into()), &url, Some(name)).expect("policy");
    run(
        &mut conn,
        &set,
        table,
        Direction::Down,
        &Target::Revision("0067_data_branches".into()),
        true,
        &confirmed,
    )
    .await
    .expect("confirmed downgrade to a revision");
    run(
        &mut conn,
        &set,
        table,
        Direction::Up,
        &Target::Head,
        true,
        &policy,
    )
    .await
    .expect("restore head");

    let down = run(
        &mut conn,
        &set,
        table,
        Direction::Down,
        &Target::Base,
        true,
        &policy,
    )
    .await
    .expect("downgrade");
    assert!(down.plan.after.is_empty());
}
