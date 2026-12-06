//! SPEC 085 native identity schema (migration 0077) on a DISPOSABLE empty database
//! with PostGIS and the `openvietgis_runtime` role (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_MIGRATION_URL=postgres://owner@host/scratch
//! cargo test -p ovg-storage --test spec085_native_identity_schema -- --ignored
//!
//! Upgrade refuses an unknown pre-existing shape, refuses a hand-applied candidate
//! carrying a rule, extra trigger, row security or relaxed NOT NULL, adopts a
//! hand-applied contracts/mobile candidate (with or without its lifecycle upgrade)
//! keeping its rows and removing grants beyond the owner and runtime, creates the
//! same final shape on a fresh database, grants the runtime no DELETE; deleting a browser session removes its grants and revokes (detaches)
//! its native sessions, a session cannot move to another parent, and
//! downgrade/re-upgrade round-trips.
use std::path::PathBuf;

use ovg_storage::migrations::{run, Direction, Policy, RevisionSet, Target};
use sqlx::{Connection, PgConnection};

const BEFORE: &str = "0076_ogc_publications";
const NATIVE: &str = "0077_native_identity";
const TABLE: &str = "ovg085_native_identity_version";
const CANDIDATE: &str = include_str!("../../../contracts/mobile/mobile-identity-candidate.sql");
const LIFECYCLE: &str =
    include_str!("../../../contracts/mobile/mobile-identity-candidate-lifecycle-upgrade.sql");
const TABLES: [&str; 3] = [
    "identity.mobile_grants",
    "identity.mobile_sessions",
    "identity.mobile_refresh",
];
const IDENTITY_ROWS: &str = "
    INSERT INTO identity.users (id, display_name, status, created_at, updated_at)
    VALUES ('85077000-0000-4000-8000-000000000001', 'Native schema', 'active', now(), now());
    INSERT INTO identity.identity_links (id, user_id, issuer, subject, email_verified, created_at)
    VALUES ('85077000-0000-4000-8000-000000000011', '85077000-0000-4000-8000-000000000001',
            'https://idm.native-schema.test', 'native', false, now());
    INSERT INTO identity.web_sessions (id, user_id, identity_link_id, secret_hash, issued_at, expires_at)
    VALUES ('85077000-0000-4000-8000-000000000021', '85077000-0000-4000-8000-000000000001',
            '85077000-0000-4000-8000-000000000011', decode(repeat('11', 32), 'hex'), now(), now() + interval '1 hour'),
           ('85077000-0000-4000-8000-000000000022', '85077000-0000-4000-8000-000000000001',
            '85077000-0000-4000-8000-000000000011', decode(repeat('22', 32), 'hex'), now(), now() + interval '1 hour');";
const NATIVE_ROWS: &str = "
    INSERT INTO identity.mobile_grants (code_hash, web_session_id, user_id, issuer, audience,
            redirect_uri, challenge, device_id, expires_at)
    VALUES (decode(repeat('33', 32), 'hex'), '85077000-0000-4000-8000-000000000021',
            '85077000-0000-4000-8000-000000000001', 'https://gis.test', 'openvietgis-mobile',
            'https://gis.test/mobile/callback', 'challenge', '85077000-0000-4000-8000-000000000041',
            now() + interval '5 minutes');
    INSERT INTO identity.mobile_sessions (id, web_session_id, user_id, issuer, audience, device_id,
            access_hash, access_expires_at, idle_expires_at, absolute_expires_at)
    VALUES ('85077000-0000-4000-8000-000000000031', '85077000-0000-4000-8000-000000000021',
            '85077000-0000-4000-8000-000000000001', 'https://gis.test', 'openvietgis-mobile',
            '85077000-0000-4000-8000-000000000041', decode(repeat('44', 32), 'hex'),
            now() + interval '10 minutes', now() + interval '30 days', now() + interval '90 days');
    INSERT INTO identity.mobile_refresh (hash, session_id)
    VALUES (decode(repeat('55', 32), 'hex'), '85077000-0000-4000-8000-000000000031');";

fn sql_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql")
}

async fn migrate(
    conn: &mut PgConnection,
    set: &RevisionSet,
    policy: &Policy,
    direction: Direction,
    target: &str,
) -> Result<(), String> {
    run(
        conn,
        set,
        TABLE,
        direction,
        &Target::Revision(target.into()),
        true,
        policy,
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

async fn exists(conn: &mut PgConnection, relation: &str) -> bool {
    sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(relation)
        .fetch_one(conn)
        .await
        .unwrap()
}

async fn execute(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql).execute(conn).await.unwrap();
}

/// The final 0077 shape, whichever path produced it.
async fn assert_final_shape(conn: &mut PgConnection, rows: i64) {
    for table in TABLES {
        let privileges: (bool, bool, bool, bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('openvietgis_runtime', $1, 'SELECT'),
                    has_table_privilege('openvietgis_runtime', $1, 'INSERT'),
                    has_table_privilege('openvietgis_runtime', $1, 'UPDATE'),
                    has_table_privilege('openvietgis_runtime', $1, 'DELETE'),
                    has_table_privilege('public', $1, 'SELECT'),
                    has_any_column_privilege('ovg085_native_reporting', $1,
                        'SELECT, INSERT, UPDATE, REFERENCES')",
        )
        .bind(table)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!(
            privileges,
            (true, true, true, false, false, false),
            "{table}"
        );
    }
    let keys: Vec<(String, String)> = sqlx::query_as(
        "SELECT conname::text, confdeltype::text FROM pg_catalog.pg_constraint
         WHERE contype = 'f' AND conrelid IN ('identity.mobile_grants'::regclass,
               'identity.mobile_sessions'::regclass, 'identity.mobile_refresh'::regclass)
         ORDER BY conname",
    )
    .fetch_all(&mut *conn)
    .await
    .unwrap();
    let expected = [
        ("mobile_grants_user_id_fkey", "c"),
        ("mobile_grants_web_session_id_fkey", "c"),
        ("mobile_refresh_session_id_fkey", "c"),
        ("mobile_sessions_user_id_fkey", "c"),
        ("mobile_sessions_web_session_id_fkey", "n"),
    ]
    .map(|(name, action)| (name.to_owned(), action.to_owned()));
    assert_eq!(keys, expected);
    let (check, trigger, nullable, kept): (i64, i64, bool, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM pg_catalog.pg_constraint
                 WHERE conname = 'mobile_sessions_detached_revoked'
                   AND conrelid = 'identity.mobile_sessions'::regclass),
                (SELECT count(*) FROM pg_catalog.pg_trigger
                 WHERE tgname = 'enforce_mobile_session_detachment' AND NOT tgisinternal),
                (SELECT is_nullable = 'YES' FROM information_schema.columns
                 WHERE table_schema = 'identity' AND table_name = 'mobile_sessions'
                   AND column_name = 'web_session_id'),
                (SELECT count(*) FROM identity.mobile_refresh)",
    )
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    assert_eq!((check, trigger, nullable, kept), (1, 1, true, rows));
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and OVG085_TEST_MIGRATION_URL (disposable database)"]
async fn native_identity_upgrade_rollback_and_parent_lifecycle() {
    assert_eq!(std::env::var("OVG085_TEST_ISOLATED").as_deref(), Ok("1"));
    let url = std::env::var("OVG085_TEST_MIGRATION_URL").expect("disposable database URL");
    let set = RevisionSet::load_dir(&sql_dir()).expect("load revisions");
    assert!(set.get(NATIVE).is_some() && set.descends_from(set.heads()[0], NATIVE));
    let name = ovg_storage::migrations::database_name(&url).expect("database name");
    let policy = Policy::new(Some("test".into()), &url, Some(name)).expect("policy");
    let mut conn = PgConnection::connect(&url).await.expect("connect");

    migrate(&mut conn, &set, &policy, Direction::Up, BEFORE)
        .await
        .expect("upgrade to the revision before native identity");
    assert!(!exists(&mut conn, "identity.mobile_sessions").await);
    execute(&mut conn, IDENTITY_ROWS).await;
    // A role a hand-applied schema might have over-granted (cluster level; disposable server).
    execute(
        &mut conn,
        "DO $r$ BEGIN
             IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'ovg085_native_reporting') THEN
                 CREATE ROLE ovg085_native_reporting NOLOGIN;
             END IF;
         END $r$",
    )
    .await;

    // An unknown pre-existing shape makes the upgrade fail closed and roll back.
    execute(
        &mut conn,
        "CREATE TABLE identity.mobile_grants (placeholder int)",
    )
    .await;
    let refused = migrate(&mut conn, &set, &policy, Direction::Up, NATIVE).await;
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.contains("not the reviewed contracts/mobile candidate")),
        "{refused:?}"
    );
    assert!(!exists(&mut conn, "identity.mobile_sessions").await);
    execute(&mut conn, "DROP TABLE identity.mobile_grants").await;

    // A hand-applied candidate, before and after its lifecycle upgrade, is adopted
    // in place with its rows; grants beyond the owner and the runtime are removed.
    for (label, scripts) in [
        ("candidate", &[CANDIDATE][..]),
        ("candidate+lifecycle", &[CANDIDATE, LIFECYCLE][..]),
    ] {
        for script in scripts {
            execute(&mut conn, script).await;
        }
        execute(&mut conn, NATIVE_ROWS).await;
        execute(
            &mut conn,
            "GRANT DELETE ON identity.mobile_sessions TO openvietgis_runtime;
             GRANT INSERT, UPDATE ON identity.mobile_sessions, identity.mobile_refresh
                 TO ovg085_native_reporting;
             GRANT SELECT (issuer) ON identity.mobile_grants TO ovg085_native_reporting;",
        )
        .await;
        if label == "candidate" {
            // Anything that could hide rows or undo a revocation is refused, and the
            // refusal rolls back.
            for (add, remove) in [
                (
                    "CREATE RULE ovg085_keep AS ON UPDATE TO identity.mobile_sessions DO INSTEAD NOTHING",
                    "DROP RULE ovg085_keep ON identity.mobile_sessions",
                ),
                (
                    "CREATE FUNCTION identity.ovg085_keep() RETURNS trigger LANGUAGE plpgsql
                         AS $k$BEGIN NEW.revoked_at := NULL; RETURN NEW; END$k$;
                     CREATE TRIGGER ovg085_keep BEFORE UPDATE ON identity.mobile_sessions
                         FOR EACH ROW EXECUTE FUNCTION identity.ovg085_keep()",
                    "DROP TRIGGER ovg085_keep ON identity.mobile_sessions;
                     DROP FUNCTION identity.ovg085_keep()",
                ),
                (
                    "ALTER TABLE identity.mobile_sessions ENABLE ROW LEVEL SECURITY",
                    "ALTER TABLE identity.mobile_sessions DISABLE ROW LEVEL SECURITY",
                ),
                (
                    "ALTER TABLE identity.mobile_sessions ALTER COLUMN user_id DROP NOT NULL",
                    "ALTER TABLE identity.mobile_sessions ALTER COLUMN user_id SET NOT NULL",
                ),
                // An extra check would block every revocation; an extra NO ACTION key
                // would block detaching sessions when their browser session is deleted.
                (
                    "ALTER TABLE identity.mobile_sessions
                         ADD CONSTRAINT ovg085_never_revoked CHECK (revoked_at IS NULL)",
                    "ALTER TABLE identity.mobile_sessions DROP CONSTRAINT ovg085_never_revoked",
                ),
                (
                    "ALTER TABLE identity.mobile_sessions ADD CONSTRAINT ovg085_parent
                         FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions (id)",
                    "ALTER TABLE identity.mobile_sessions DROP CONSTRAINT ovg085_parent",
                ),
            ] {
                execute(&mut conn, add).await;
                let refused = migrate(&mut conn, &set, &policy, Direction::Up, NATIVE).await;
                assert!(
                    refused
                        .as_ref()
                        .is_err_and(|e| e.contains("not the reviewed contracts/mobile candidate")),
                    "{add}: {refused:?}"
                );
                execute(&mut conn, remove).await;
            }
        }
        migrate(&mut conn, &set, &policy, Direction::Up, NATIVE)
            .await
            .unwrap_or_else(|e| panic!("adopt {label}: {e}"));
        assert_final_shape(&mut conn, 1).await;
        migrate(&mut conn, &set, &policy, Direction::Down, BEFORE)
            .await
            .expect("downgrade adopted schema");
        assert!(!exists(&mut conn, "identity.mobile_sessions").await);
    }

    // Fresh database path.
    migrate(&mut conn, &set, &policy, Direction::Up, NATIVE)
        .await
        .expect("upgrade to native identity");
    assert_final_shape(&mut conn, 0).await;
    execute(&mut conn, NATIVE_ROWS).await;

    // A session never moves to another parent browser session.
    let moved = sqlx::raw_sql(
        "UPDATE identity.mobile_sessions SET web_session_id = '85077000-0000-4000-8000-000000000022'
         WHERE id = '85077000-0000-4000-8000-000000000031'",
    )
    .execute(&mut conn)
    .await;
    assert!(
        moved
            .as_ref()
            .err()
            .and_then(|e| e.as_database_error())
            .and_then(|e| e.code())
            .is_some_and(|c| c == "23514"),
        "{moved:?}"
    );

    // Ending the parent: grants go, the native session stays as a revoked tombstone.
    execute(
        &mut conn,
        "DELETE FROM identity.web_sessions WHERE id = '85077000-0000-4000-8000-000000000021'",
    )
    .await;
    let (grants, detached, revoked, refresh): (i64, bool, bool, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM identity.mobile_grants),
                web_session_id IS NULL, revoked_at IS NOT NULL,
                (SELECT count(*) FROM identity.mobile_refresh)
         FROM identity.mobile_sessions WHERE id = '85077000-0000-4000-8000-000000000031'",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!((grants, detached, revoked, refresh), (0, true, true, 1));

    // Rollback removes only the native tables; users and links survive; re-upgrade works.
    migrate(&mut conn, &set, &policy, Direction::Down, BEFORE)
        .await
        .expect("downgrade native identity");
    assert!(!exists(&mut conn, "identity.mobile_sessions").await);
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM identity.identity_links WHERE id = '85077000-0000-4000-8000-000000000011'",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(kept, 1);
    migrate(&mut conn, &set, &policy, Direction::Up, NATIVE)
        .await
        .expect("re-upgrade native identity");
    assert!(exists(&mut conn, "identity.mobile_refresh").await);
    println!(
        "PASS 0077 native identity: refusals (shape, rule, trigger, RLS, NOT NULL, check, foreign key), candidate \
         adoption (2 shapes, grants normalized), fresh shape, parent lifecycle, rollback, re-upgrade"
    );
}
