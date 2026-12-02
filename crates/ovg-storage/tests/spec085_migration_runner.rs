//! SPEC 085 lane 02 native migration runner qualification. UNVERIFIED: written, never run.
//!
//! `lock_matches_sql_and_python` needs only the repository files. The database test needs a
//! DISPOSABLE empty database that already has the `openvietgis_runtime` role and PostGIS
//! available (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_MIGRATION_URL=postgres://owner@host/scratch
//! cargo test -p ovg-storage --test spec085_migration_runner -- --ignored
use std::path::PathBuf;

use ovg_storage::migrations::{run, Direction, Lock, RevisionSet, Target};
use sqlx::{Connection, PgConnection};

fn sql_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql")
}

#[test]
fn lock_matches_sql_and_python() {
    let dir = sql_dir();
    let set = RevisionSet::load_dir(&dir).expect("load revisions");
    let lock = Lock::read(&dir.join("revisions.lock.json")).expect("read lock");
    lock.verify(&set).expect("SQL files match the lock");
    lock.verify_python(&dir.join("../versions"))
        .expect("Alembic sources match the lock");
    assert_eq!(set.heads(), vec!["0067_data_branches"]);
    for id in ["0066_region_management", "0067_data_branches"] {
        assert!(set.get(id).is_some(), "{id} must be present");
    }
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

    let dry = run(&mut conn, &set, table, Direction::Up, &Target::Head, false)
        .await
        .expect("dry run");
    assert!(!dry.applied && dry.plan.steps.len() == set.ids_in_order().len());
    let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(table)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert!(!exists, "a dry run must not create the version table");

    let up = run(&mut conn, &set, table, Direction::Up, &Target::Head, true)
        .await
        .expect("upgrade");
    assert_eq!(up.plan.after.iter().map(String::as_str).collect::<Vec<_>>(), set.heads());

    let again = run(&mut conn, &set, table, Direction::Up, &Target::Head, true)
        .await
        .expect("idempotent re-run");
    assert!(again.plan.steps.is_empty());

    let down = run(&mut conn, &set, table, Direction::Down, &Target::Base, true)
        .await
        .expect("downgrade");
    assert!(down.plan.after.is_empty());
}
