//! SPEC 085 §04A staged-project qualification.
//!
//! Always ignored: needs disposable PostgreSQL, never live data (OVG085_TEST_ISOLATED=1).
//! - Round trip (OVG085_TEST_MIGRATION_URL: empty scratch database with the
//!   `openvietgis_runtime` role and PostGIS, owner/superuser connection).
//! - Visibility (OVG085_TEST_RUNTIME_URL: migrated database, runtime role; OVG085_TEST_OWNER_URL:
//!   owner connection to the same database). Each test seeds its own organization through
//!   common::seed: the publisher is an invited organization admin and the other privileged member
//!   is the owner. One test per path family; each stages its own uniquely named project.
mod common;

use ovg_storage::editing::{EditScope, Guard, Permission};
use ovg_storage::gis_access::{create_rule, RuleInput};
use ovg_storage::migrations::{database_name, run, Direction, Policy, RevisionSet, Target};
use ovg_storage::tenancy::{
    GrantInput, PublishInput, TenantTx, AUTHORIZATION_MANAGE_GRANTS, PROJECT_MANAGE,
};
use ovg_storage::DbPool;
use sqlx::{Connection, PgConnection};
use std::path::PathBuf;
use uuid::Uuid;

fn env(name: &str) -> String {
    assert_eq!(
        std::env::var("OVG085_TEST_ISOLATED").as_deref(),
        Ok("1"),
        "never run against production data"
    );
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

// ---- migration round trip -------------------------------------------------------------

fn sql_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/api/migrations/sql")
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and OVG085_TEST_MIGRATION_URL (disposable database)"]
async fn migration_0069_round_trip_retires_staged_rows_and_restores_constraints() {
    let url = env("MIGRATION_URL");
    let set = RevisionSet::load_dir(&sql_dir()).expect("load revisions");
    let table = "ovg085_publish_test_version";
    let mut conn = PgConnection::connect(&url).await.expect("connect");
    let head = Target::Revision("0069_project_publish_lineage".into());
    // The scratch URL need not be the dev compose database, so the downgrade is confirmed
    // with the database name (the `--allow-destructive` equivalent), as in spec085_migration_runner.
    let confirm = database_name(&url).expect("database name");
    let policy = Policy::new(Some("test".into()), &url, Some(confirm)).expect("policy");
    run(&mut conn, &set, table, Direction::Up, &head, true, &policy)
        .await
        .expect("upgrade to 0069");

    // Seed: one organization; a settled and two staged projects sharing a slug. The partial
    // unique index must allow exactly this; the full constraint must not exist yet.
    let (org, active, staged_a, staged_b) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    sqlx::query(
        "INSERT INTO org.organizations (id, name, slug, status, created_by_actor_type,
                                        created_at, updated_at)
         VALUES ($1, 'rt', 'rt-' || $1::text, 'active', 'system', now(), now())",
    )
    .bind(org)
    .execute(&mut conn)
    .await
    .unwrap();
    for (project, status) in [
        (active, "active"),
        (staged_a, "staged"),
        (staged_b, "staged"),
    ] {
        sqlx::query(
            "INSERT INTO workspace.projects (id, organization_id, name, slug, status,
                                             created_by_actor_type, created_at, updated_at)
             VALUES ($1, $2, 'p', 'shared', $3, 'system', now(), now())",
        )
        .bind(project)
        .bind(org)
        .bind(status)
        .execute(&mut conn)
        .await
        .expect("staged rows must not hold the slug");
    }
    let duplicate_settled = sqlx::query(
        "INSERT INTO workspace.projects (id, organization_id, name, slug, status,
                                         created_by_actor_type, created_at, updated_at)
         VALUES ($1, $2, 'p', 'shared', 'active', 'system', now(), now())",
    )
    .bind(Uuid::new_v4())
    .bind(org)
    .execute(&mut conn)
    .await;
    assert!(
        duplicate_settled.is_err(),
        "two settled projects must still not share a slug"
    );

    let base = Target::Revision("0068_branch_review_lifecycle".into());
    run(
        &mut conn,
        &set,
        table,
        Direction::Down,
        &base,
        true,
        &policy,
    )
    .await
    .expect("downgrade to 0068");

    // Staged rows are retired with a unique slug, never deleted; the settled one is untouched.
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id, status, slug FROM workspace.projects WHERE organization_id = $1 ORDER BY id",
    )
    .bind(org)
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    for (project, status, slug) in rows {
        if project == active {
            assert_eq!((status.as_str(), slug.as_str()), ("active", "shared"));
        } else {
            assert_eq!(status, "deleted");
            assert!(slug.starts_with("shared-staged-") && slug.ends_with(&project.to_string()));
        }
    }
    let leftovers: i64 = sqlx::query_scalar(
        "SELECT (to_regclass('workspace.project_publications') IS NOT NULL)::int
              + (to_regclass('workspace.project_lineage') IS NOT NULL)::int
              + (SELECT count(*) FROM pg_policies WHERE policyname = 'projects_staged_hidden')
              + (SELECT count(*) FROM pg_proc WHERE proname = 'staged_project_visible')
              + (to_regclass('workspace.uq_projects_organization_slug_settled') IS NOT NULL)::int",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(
        leftovers, 0,
        "the downgrade must drop everything 0069 added"
    );
    let full_constraint: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'uq_projects_organization_slug')",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert!(full_constraint, "the full slug constraint must be restored");

    // And it applies again on the retired data.
    run(&mut conn, &set, table, Direction::Up, &head, true, &policy)
        .await
        .expect("re-upgrade");

    // Return the application schema to base for the next scratch suite.
    run(
        &mut conn,
        &set,
        table,
        Direction::Down,
        &Target::Base,
        true,
        &policy,
    )
    .await
    .expect("return scratch database to base");
    let workspace_removed: bool = sqlx::query_scalar("SELECT to_regnamespace('workspace') IS NULL")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert!(
        workspace_removed,
        "scratch workspace schema must be removed"
    );
}

// ---- staged visibility ----------------------------------------------------------------

struct Fixture {
    pool: DbPool,
    org: Uuid,
    /// (actor, session) of the publisher and of a different, equally privileged member.
    publisher: (Uuid, Uuid),
    other: (Uuid, Uuid),
    /// An active project with one Point layer that the publisher can read and share.
    source_project: Uuid,
}

async fn fixture() -> Fixture {
    let s = common::seed().await;
    let admin = common::person(&s.pool, "publisher").await;
    common::invite(&s.pool, s.org, s.project, s.a, admin, "admin").await;
    let f = Fixture {
        org: s.org,
        publisher: admin,
        other: s.a,
        source_project: s.project,
        pool: s.pool,
    };
    assert_ne!(
        f.publisher.0, f.other.0,
        "two distinct privileged members are required"
    );
    f
}

impl Fixture {
    async fn tx(&self, who: (Uuid, Uuid)) -> TenantTx {
        TenantTx::begin(&self.pool, who.0, who.1, "test")
            .await
            .unwrap()
    }

    /// Stage a project as the publisher; returns (project_id, publication_id, slug).
    async fn stage(&self) -> (Uuid, Uuid, String) {
        let slug = format!("staged-{}", Uuid::new_v4().simple());
        let input: PublishInput = serde_json::from_value(serde_json::json!({
            "operation_id": Uuid::new_v4(), "name": "Staged", "slug": slug,
            "origin_ref": "local-1",
            "manifest": {"layers": [{"local_layer_id": "l1", "name": "L1",
                "feature_count": 0, "stored_crs": 4326, "ids_sha256": "0".repeat(64)}]},
        }))
        .unwrap();
        let mut tx = self.tx(self.publisher).await;
        let (publication, _) = tx.stage_publication(self.org, &input).await.unwrap();
        tx.commit().await.unwrap();
        let project = publication["project_id"].as_str().unwrap().parse().unwrap();
        let publication = publication["id"].as_str().unwrap().parse().unwrap();
        (project, publication, slug)
    }

    async fn abort(&self, publication: Uuid) {
        let mut tx = self.tx(self.publisher).await;
        tx.abort_publication(self.org, publication).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Two clones of the source project (each with its mapped layer) and a reader who can read
    /// both copies but neither origin: full GIS scope on the first copy, one GIS rule on the
    /// second. Returns (reader, copy, scoped copy).
    async fn lineage(&self) -> ((Uuid, Uuid), Uuid, Uuid) {
        let mut copies = Vec::new();
        for n in 0..2 {
            let input: ovg_storage::tenancy::CloneInput =
                serde_json::from_value(serde_json::json!({
                    "operation_id": Uuid::new_v4(), "name": format!("Copy {n}"),
                    "slug": format!("copy-{}", Uuid::new_v4().simple()), "relation": "clone",
                }))
                .unwrap();
            let mut tx = self.tx(self.publisher).await;
            let (copy, _) = tx
                .clone_project(self.org, self.source_project, &input)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            copies.push(
                copy["project"]["id"]
                    .as_str()
                    .unwrap()
                    .parse::<Uuid>()
                    .unwrap(),
            );
        }
        let (copy, scoped_copy) = (copies[0], copies[1]);
        let reader = common::person(&self.pool, "lineage-reader").await;
        common::invite(&self.pool, self.org, copy, self.other, reader, "member").await;
        let mut owner = PgConnection::connect(&env("OWNER_URL")).await.unwrap();
        let membership: Uuid = sqlx::query_scalar(
            "SELECT id FROM org.organization_memberships WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(self.org)
        .bind(reader.0)
        .fetch_one(&mut owner)
        .await
        .unwrap();
        let layer: Uuid = sqlx::query_scalar(
            "SELECT id FROM spatial.layers WHERE organization_id = $1 AND project_id = $2 LIMIT 1",
        )
        .bind(self.org)
        .bind(scoped_copy)
        .fetch_one(&mut owner)
        .await
        .expect("the clone carries the source layer");
        let mut tx = self.tx(self.other).await;
        tx.create_grant(
            self.org,
            GrantInput {
                subject_kind: "membership",
                subject_id: membership,
                scope_kind: "project",
                workspace_id: None,
                project_id: Some(scoped_copy),
                role: "viewer",
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        // The same gate the HTTP access-admin scope applies before a rule is written.
        let mut tx = self.tx(self.other).await;
        tx.member(self.org, true, false).await.unwrap();
        tx.require(self.org, None, None, AUTHORIZATION_MANAGE_GRANTS)
            .await
            .unwrap();
        tx.require(self.org, None, Some(scoped_copy), PROJECT_MANAGE)
            .await
            .unwrap();
        tx.bind_admin_project(self.org, scoped_copy, true)
            .await
            .unwrap();
        let rule = RuleInput {
            user_id: Some(reader.0),
            group_id: None,
            layer_id: layer,
            actions: vec!["read".to_owned()],
            feature_ids: None,
            attribute_filter: None,
            // Any condition makes the reader GIS-scoped on this copy; the clone has no features.
            region: Some(serde_json::json!({"type": "Polygon",
                "coordinates": [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]]]})),
        };
        create_rule(&mut tx, self.org, scoped_copy, self.other.0, "owner", &rule)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        (reader, copy, scoped_copy)
    }
}

/// Family: the shared by-ID lookup behind get, update, effective-permissions, the grants
/// subject check and invitations. A non-publisher must see exactly what a nonexistent
/// project returns, and the lists must not include the staged project for anyone.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn staged_project_is_absent_from_lookup_list_grants_and_invitations() {
    let f = fixture().await;
    let (project, publication, _) = f.stage().await;
    for who in [f.publisher, f.other] {
        let mut tx = f.tx(who).await;
        assert!(
            tx.project(f.org, project).await.unwrap().is_none(),
            "lookup"
        );
        assert!(tx.project(f.org, Uuid::new_v4()).await.unwrap().is_none());
        let listed = tx.list_projects(f.org, None).await.unwrap();
        assert!(listed.iter().all(|p| p.id != project), "list");
        // Granting on a project scope resolves the project through the shared lookup.
        let grant = tx
            .create_grant(
                f.org,
                GrantInput {
                    subject_kind: "membership",
                    subject_id: Uuid::new_v4(),
                    scope_kind: "project",
                    workspace_id: None,
                    project_id: Some(project),
                    role: "viewer",
                },
            )
            .await;
        assert!(grant.is_err(), "grants must not resolve a staged project");
    }
    f.abort(publication).await;
}

/// Family: every other reader of the table (permissions join, project guards, team,
/// transfers, tilesets...) is covered by the row-level policy; permissions for a staged
/// project are empty for a non-publisher exactly like for a nonexistent project.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn row_policy_hides_staged_rows_from_non_publishers_only() {
    let f = fixture().await;
    let (project, publication, _) = f.stage().await;
    let mut other = f.tx(f.other).await;
    other.member(f.org, true, false).await.unwrap();
    let hidden = other.permissions(f.org, None, Some(project)).await.unwrap();
    let missing = other
        .permissions(f.org, None, Some(Uuid::new_v4()))
        .await
        .unwrap();
    assert!(
        hidden.is_empty() && missing.is_empty(),
        "same answer as a nonexistent project"
    );
    other.commit().await.unwrap();
    let mut publisher = f.tx(f.publisher).await;
    publisher.member(f.org, true, false).await.unwrap();
    assert!(!publisher
        .permissions(f.org, None, Some(project))
        .await
        .unwrap()
        .is_empty());
    publisher.commit().await.unwrap();
    f.abort(publication).await;
}

/// Family: catalog and editing scopes. Only the publisher may open a staged project;
/// after abort nobody can.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn catalog_and_editing_open_staged_project_only_for_the_publisher() {
    let f = fixture().await;
    let (project, publication, _) = f.stage().await;
    let opened = |who: (Uuid, Uuid)| {
        let pool = &f.pool;
        let org = f.org;
        async move {
            match EditScope::begin(pool, org, project, who.0, who.1, Guard::ScopedAllowed).await {
                Err(_) => false,
                Ok(mut scope) => scope.authorize(Permission::Read).await.is_ok(),
            }
        }
    };
    assert!(
        !opened(f.other).await,
        "a non-publisher must get the not-found refusal"
    );
    assert!(
        opened(f.publisher).await,
        "the publisher stages through the normal pipeline"
    );
    f.abort(publication).await;
    assert!(
        !opened(f.publisher).await,
        "an aborted publication reopens nothing"
    );
}

/// Family: slug lifecycle. A staged (even abandoned) publication does not hold the slug;
/// abort leaves it free for a retry.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn staged_publication_does_not_hold_the_slug() {
    let f = fixture().await;
    let (_, publication, slug) = f.stage().await;
    // Another member stages the same slug while the first is still open: allowed.
    let input: PublishInput = serde_json::from_value(serde_json::json!({
        "operation_id": Uuid::new_v4(), "name": "Second", "slug": slug, "origin_ref": "local-2",
        "manifest": {"layers": [{"local_layer_id": "l1", "name": "L1",
            "feature_count": 0, "stored_crs": 4326, "ids_sha256": "0".repeat(64)}]},
    }))
    .unwrap();
    let mut tx = f.tx(f.other).await;
    let (second, _) = tx
        .stage_publication(f.org, &input)
        .await
        .expect("slug is not held");
    tx.commit().await.unwrap();
    f.abort(publication).await;
    let mut tx = f.tx(f.other).await;
    tx.abort_publication(f.org, second["id"].as_str().unwrap().parse().unwrap())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

// ---- replay authority, admission and bounded waits --------------------------------------
// Extra variable: OVG085_TEST_OWNER_URL (owner/superuser URL of the SAME disposable database,
// used only to change the publisher's membership between calls).

fn publish_input(slug: &str, operation: Uuid) -> PublishInput {
    serde_json::from_value(serde_json::json!({
        "operation_id": operation, "name": "Replay", "slug": slug, "origin_ref": "local-r",
        "manifest": {"layers": [{"local_layer_id": "l1", "name": "L1",
            "feature_count": 0, "stored_crs": 4326, "ids_sha256": "0".repeat(64)}]},
    }))
    .unwrap()
}

async fn set_membership(owner: &mut PgConnection, org: Uuid, user: Uuid, status: &str, role: &str) {
    sqlx::query(
        "UPDATE org.organization_memberships SET status = $3, role = $4
         WHERE organization_id = $1 AND user_id = $2",
    )
    .bind(org)
    .bind(user)
    .bind(status)
    .bind(role)
    .execute(owner)
    .await
    .unwrap();
}

/// Stage, commit and abort replays must be refused once the publisher lost access, exactly
/// like a first call, instead of returning the recorded receipt.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1, a disposable migrated database and OVG085_TEST_OWNER_URL"]
async fn replays_recheck_membership_and_role() {
    let f = fixture().await;
    let mut owner = PgConnection::connect(&env("OWNER_URL")).await.unwrap();
    let (org, user) = (f.org, f.publisher.0);
    let (role, status): (String, String) = sqlx::query_as(
        "SELECT role, status FROM org.organization_memberships
         WHERE organization_id = $1 AND user_id = $2",
    )
    .bind(org)
    .bind(user)
    .fetch_one(&mut owner)
    .await
    .unwrap();
    let slug = format!("replay-{}", Uuid::new_v4().simple());
    let input = publish_input(&slug, Uuid::new_v4());
    let mut tx = f.tx(f.publisher).await;
    let (publication, created) = tx.stage_publication(org, &input).await.unwrap();
    assert!(created);
    tx.commit().await.unwrap();
    let publication: Uuid = publication["id"].as_str().unwrap().parse().unwrap();

    // 1. Membership revoked: every replay is refused; nothing recorded is returned.
    // 2. Demoted to a role without project.manage: refused as well.
    for (to_status, to_role) in [("revoked", role.as_str()), ("active", "member")] {
        set_membership(&mut owner, org, user, to_status, to_role).await;
        let mut tx = f.tx(f.publisher).await;
        assert!(
            tx.stage_publication(org, &input).await.is_err(),
            "stage replay"
        );
        drop(tx);
        let mut tx = f.tx(f.publisher).await;
        assert!(
            tx.commit_publication(org, publication, vec![])
                .await
                .is_err(),
            "commit replay"
        );
        drop(tx);
        let mut tx = f.tx(f.publisher).await;
        assert!(
            tx.abort_publication(org, publication).await.is_err(),
            "abort replay"
        );
        drop(tx);
    }
    set_membership(&mut owner, org, user, &status, &role).await;

    // Restored: the replay is served again and is a replay, not a second publication.
    let mut tx = f.tx(f.publisher).await;
    let (_, created) = tx.stage_publication(org, &input).await.unwrap();
    assert!(!created);
    tx.commit().await.unwrap();
    f.abort(publication).await;
    // An aborted publication's replay needs the same authority.
    set_membership(&mut owner, org, user, "revoked", &role).await;
    let mut tx = f.tx(f.publisher).await;
    assert!(tx.abort_publication(org, publication).await.is_err());
    drop(tx);
    set_membership(&mut owner, org, user, &status, &role).await;
}

/// Admission is enforced inside the transaction: the (MAX_OPEN_PUBLICATIONS + 1)th open
/// publication of one actor is refused with its stable code.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn open_publication_limit_is_enforced_under_the_lock() {
    let f = fixture().await;
    let mut open = Vec::new();
    let mut refused = None;
    for _ in 0..8 {
        let input = publish_input(&format!("cap-{}", Uuid::new_v4().simple()), Uuid::new_v4());
        let mut tx = f.tx(f.publisher).await;
        match tx.stage_publication(f.org, &input).await {
            Ok((publication, _)) => {
                tx.commit().await.unwrap();
                open.push(publication["id"].as_str().unwrap().parse::<Uuid>().unwrap());
            }
            Err(error) => {
                refused = Some(error);
                break;
            }
        }
    }
    assert!(
        matches!(
            refused,
            Some(ovg_core::AppError::Conflict {
                code: "TOO_MANY_OPEN_PUBLICATIONS",
                ..
            })
        ),
        "the cap must be reached with its stable code"
    );
    for publication in open {
        f.abort(publication).await;
    }
}

/// Contention is bounded and retryable: a second request for the same operation, while
/// the first transaction is still open, fails after `lock_timeout` with a 503-class code,
/// never a 500, and never blocks the rest of the organization.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database (waits about 5 s)"]
async fn contention_fails_fast_with_a_retryable_code() {
    let f = fixture().await;
    let input = publish_input(&format!("busy-{}", Uuid::new_v4().simple()), Uuid::new_v4());
    let mut first = f.tx(f.publisher).await;
    let (publication, _) = first.stage_publication(f.org, &input).await.unwrap();
    let mut second = f.tx(f.publisher).await;
    let error = second.stage_publication(f.org, &input).await.unwrap_err();
    assert!(
        matches!(
            error,
            ovg_core::AppError::ServiceUnavailable {
                code: "LIFECYCLE_BUSY",
                ..
            }
        ),
        "got {error:?}"
    );
    drop(second);
    first.commit().await.unwrap();
    f.abort(publication["id"].as_str().unwrap().parse().unwrap())
        .await;
}

/// A suspension or erasure is any update of the organization row. A commit holds the row
/// shared to the end of its transaction, so a concurrent change waits behind it, and a commit
/// that meets a change still in flight fails fast with a retryable 503 instead of creating a
/// project in an organization that may be leaving service.
/// Needs OVG085_TEST_OWNER_URL (see above); waits about 5 s.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1, a disposable migrated database and OVG085_TEST_OWNER_URL"]
async fn commit_serializes_against_a_concurrent_organization_change() {
    let f = fixture().await;
    let (_, publication, _) = f.stage().await;
    let mut owner = PgConnection::connect(&env("OWNER_URL")).await.unwrap();
    let mut change = owner.begin().await.unwrap();
    sqlx::query("UPDATE org.organizations SET updated_at = now() WHERE id = $1")
        .bind(f.org)
        .execute(&mut *change)
        .await
        .unwrap();
    let mut tx = f.tx(f.publisher).await;
    let error = tx
        .commit_publication(f.org, publication, vec![])
        .await
        .unwrap_err();
    assert!(
        matches!(error, ovg_core::AppError::ServiceUnavailable { .. }),
        "got {error:?}"
    );
    drop(tx);
    change.rollback().await.unwrap();
    f.abort(publication).await;
}

/// A linked fork is recorded as relation 'fork'; replaying its operation ID answers from the
/// original, and reusing the ID with the other relation is refused rather than answered.
/// The source is the seeded project (no GIS restriction on the publisher). Uses one clone slot
/// of the organization's per-minute budget.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn fork_replay_and_relation_reuse() {
    let f = fixture().await;
    let source = f.source_project;
    let operation = Uuid::new_v4();
    let slug = format!("fork-{}", Uuid::new_v4().simple());
    let input = |relation: &str| -> ovg_storage::tenancy::CloneInput {
        serde_json::from_value(serde_json::json!({
            "operation_id": operation, "name": "Fork", "slug": slug, "relation": relation,
        }))
        .unwrap()
    };
    let mut tx = f.tx(f.publisher).await;
    let (first, created) = tx
        .clone_project(f.org, source, &input("fork"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(created);
    assert_eq!(first["lineage"]["relation"], "fork");
    assert_eq!(
        first["lineage"]["origin_project_id"],
        serde_json::json!(source)
    );

    // Same operation, same relation: the original answer, nothing new created.
    let mut tx = f.tx(f.publisher).await;
    let (again, created) = tx
        .clone_project(f.org, source, &input("fork"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(!created);
    assert_eq!(again["project"]["id"], first["project"]["id"]);

    // Same operation, other relation: refused, and nothing is created.
    let mut tx = f.tx(f.publisher).await;
    let error = tx
        .clone_project(f.org, source, &input("clone"))
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            ovg_core::AppError::Conflict {
                code: "OPERATION_ID_REUSED",
                ..
            }
        ),
        "got {error:?}"
    );
}

/// The reader has project.read on both copies and no read on either origin, full GIS scope
/// on the first copy and a GIS rule on the second (Fixture::lineage). Both copies contain a
/// mapped layer. Uses two clone slots of the organization's per-minute budget.
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1, a disposable migrated database and OVG085_TEST_OWNER_URL"]
async fn clone_lineage_obeys_origin_and_destination_scope() {
    let f = fixture().await;
    let (reader, copy, scoped_copy) = f.lineage().await;
    let mut tx = f.tx(reader).await;
    let visible = tx.project_lineage(f.org, copy).await.unwrap();
    assert_eq!(visible["origin_visible"], false);
    assert!(visible["origin_project_id"].is_null());
    assert!(visible["origin_ref"].is_null());
    assert!(visible["origin_revision"].is_null());
    assert_eq!(visible["layer_map"], serde_json::json!([]));
    assert_eq!(visible["completeness"], serde_json::json!({}));
    tx.commit().await.unwrap();

    let mut tx = f.tx(reader).await;
    let denied = tx.project_lineage(f.org, scoped_copy).await;
    assert!(matches!(denied, Err(ovg_core::AppError::Forbidden { .. })));
}

/// A publication staged before stored_crs existed has no CRS in its stored manifest; commit
/// answers 422 PUBLICATION_CRS_MISSING (abort and stage again) instead of an internal error.
/// Needs OVG085_TEST_OWNER_URL (see above).
#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1, a disposable migrated database and OVG085_TEST_OWNER_URL"]
async fn publication_staged_before_crs_existed_is_refused_clearly() {
    let f = fixture().await;
    let (_, publication, _) = f.stage().await;
    let mut owner = PgConnection::connect(&env("OWNER_URL")).await.unwrap();
    sqlx::query(
        "UPDATE workspace.project_publications
            SET manifest = jsonb_set(manifest, '{layers}',
                (SELECT jsonb_agg(layer - 'stored_crs') FROM jsonb_array_elements(manifest->'layers') AS layer))
          WHERE organization_id = $1 AND id = $2",
    )
    .bind(f.org)
    .bind(publication)
    .execute(&mut owner)
    .await
    .unwrap();
    let mut tx = f.tx(f.publisher).await;
    let error = tx
        .commit_publication(f.org, publication, vec![])
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            ovg_core::AppError::Validation {
                code: "PUBLICATION_CRS_MISSING",
                ..
            }
        ),
        "got {error:?}"
    );
    drop(tx);
    f.abort(publication).await;
}
