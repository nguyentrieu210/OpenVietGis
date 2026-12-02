//! SPEC 085 §04A staged-project qualification. UNVERIFIED: written, never run.
//!
//! Always ignored: needs disposable PostgreSQL, never live data (OVG085_TEST_ISOLATED=1).
//! - Round trip (OVG085_TEST_MIGRATION_URL: empty scratch database with the
//!   `openvietgis_runtime` role and PostGIS, owner/superuser connection).
//! - Visibility (OVG085_TEST_RUNTIME_URL: migrated through 0069, runtime role; OVG085_TEST_ORG;
//!   OVG085_TEST_PUBLISHER[_SESSION] and OVG085_TEST_OTHER[_SESSION]: two DIFFERENT organization
//!   owners/admins with project.manage and grant management in that organization).
//!   One test per path family; each stages its own uniquely named project.
use ovg_storage::editing::{EditScope, Guard, Permission};
use ovg_storage::migrations::{run, Direction, RevisionSet, Target};
use ovg_storage::tenancy::{GrantInput, PublishInput, TenantTx};
use ovg_storage::{DbPool, DbPoolConfig};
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

fn id(name: &str) -> Uuid {
    env(name).parse().unwrap()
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
    run(&mut conn, &set, table, Direction::Up, &head, true).await.expect("upgrade to 0069");

    // Seed: one organization; a settled and two staged projects sharing a slug. The partial
    // unique index must allow exactly this; the full constraint must not exist yet.
    let (org, active, staged_a, staged_b) =
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO org.organizations (id, name, slug, status, created_by_actor_type,
                                        created_at, updated_at)
         VALUES ($1, 'rt', 'rt-' || $1::text, 'active', 'system', now(), now())",
    )
    .bind(org)
    .execute(&mut conn)
    .await
    .unwrap();
    for (project, status) in [(active, "active"), (staged_a, "staged"), (staged_b, "staged")] {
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
    assert!(duplicate_settled.is_err(), "two settled projects must still not share a slug");

    let base = Target::Revision("0068_branch_review_lifecycle".into());
    run(&mut conn, &set, table, Direction::Down, &base, true).await.expect("downgrade to 0068");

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
    assert_eq!(leftovers, 0, "the downgrade must drop everything 0069 added");
    let full_constraint: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'uq_projects_organization_slug')",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert!(full_constraint, "the full slug constraint must be restored");

    // And it applies again on the retired data.
    run(&mut conn, &set, table, Direction::Up, &head, true).await.expect("re-upgrade");
}

// ---- staged visibility ----------------------------------------------------------------

struct Fixture {
    pool: DbPool,
    org: Uuid,
    /// (actor, session) of the publisher and of a different, equally privileged member.
    publisher: (Uuid, Uuid),
    other: (Uuid, Uuid),
}

async fn fixture() -> Fixture {
    let f = Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default()).await.unwrap(),
        org: id("ORG"),
        publisher: (id("PUBLISHER"), id("PUBLISHER_SESSION")),
        other: (id("OTHER"), id("OTHER_SESSION")),
    };
    assert_ne!(f.publisher.0, f.other.0, "two distinct privileged members are required");
    f
}

impl Fixture {
    async fn tx(&self, who: (Uuid, Uuid)) -> TenantTx {
        TenantTx::begin(&self.pool, who.0, who.1, "test").await.unwrap()
    }

    /// Stage a project as the publisher; returns (project_id, publication_id, slug).
    async fn stage(&self) -> (Uuid, Uuid, String) {
        let slug = format!("staged-{}", Uuid::new_v4().simple());
        let input: PublishInput = serde_json::from_value(serde_json::json!({
            "operation_id": Uuid::new_v4(), "name": "Staged", "slug": slug,
            "origin_ref": "local-1",
            "manifest": {"layers": [{"local_layer_id": "l1", "name": "L1",
                "feature_count": 0, "ids_sha256": "0".repeat(64)}]},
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
        assert!(tx.project(f.org, project).await.unwrap().is_none(), "lookup");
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
    let missing = other.permissions(f.org, None, Some(Uuid::new_v4())).await.unwrap();
    assert!(hidden.is_empty() && missing.is_empty(), "same answer as a nonexistent project");
    other.commit().await.unwrap();
    let mut publisher = f.tx(f.publisher).await;
    publisher.member(f.org, true, false).await.unwrap();
    assert!(!publisher.permissions(f.org, None, Some(project)).await.unwrap().is_empty());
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
    assert!(!opened(f.other).await, "a non-publisher must get the not-found refusal");
    assert!(opened(f.publisher).await, "the publisher stages through the normal pipeline");
    f.abort(publication).await;
    assert!(!opened(f.publisher).await, "an aborted publication reopens nothing");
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
            "feature_count": 0, "ids_sha256": "0".repeat(64)}]},
    }))
    .unwrap();
    let mut tx = f.tx(f.other).await;
    let (second, _) = tx.stage_publication(f.org, &input).await.expect("slug is not held");
    tx.commit().await.unwrap();
    f.abort(publication).await;
    let mut tx = f.tx(f.other).await;
    tx.abort_publication(f.org, second["id"].as_str().unwrap().parse().unwrap())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}
