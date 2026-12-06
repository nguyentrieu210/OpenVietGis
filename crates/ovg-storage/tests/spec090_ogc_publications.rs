//! SPEC 090 OGC publication switch against real PostGIS, RLS and service credentials.
//!
//! Always ignored: needs a disposable database migrated through 0076 and OVG085_TEST_ISOLATED=1.
//! Variables (all OVG085_TEST_*):
//! - RUNTIME_URL: runtime-role connection to the migrated database.
//! - ORG, PROJECT, ADMIN, ADMIN_SESSION: a human with project.manage; LAYER: an active layer there.
//! - OTHER_ORG, OTHER_PROJECT, OTHER_ADMIN, OTHER_ADMIN_SESSION: the same for a second tenant.
//! - SERVICE_TOKEN: an active credential of ORG whose principal holds a project viewer grant on
//!   PROJECT (ceiling `project.read`); REVOKED_TOKEN: a revoked credential of ORG.
//!
//! The publish tests end by unpublishing LAYER, so the fixture is left as it started. The
//! OGC-only test issues its own credential for SERVICE_TOKEN's principal and revokes it.
use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
use ovg_storage::editing::{authenticate_ogc_service, authenticate_service, EditError};
use ovg_storage::ogc::{published_layer_ids, set_published};
use ovg_storage::{DbPool, DbPoolConfig};
use sha2::{Digest, Sha256};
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

async fn pool() -> DbPool {
    DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap()
}

/// `prefix` is "" for the first tenant, "OTHER_" for the second.
async fn manager<'a>(pool: &'a DbPool, prefix: &str) -> ProjectRead<'a> {
    ProjectRead::begin(
        pool,
        id(&format!("{prefix}ORG")),
        id(&format!("{prefix}PROJECT")),
        id(&format!("{prefix}ADMIN")),
        id(&format!("{prefix}ADMIN_SESSION")),
        ProjectReadPolicy::UnrestrictedManage,
    )
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the SPEC 090 fixture variables"]
async fn publishing_is_project_scoped_and_only_managers_change_it() {
    let pool = pool().await;
    let layer = id("LAYER");

    let mut read = manager(&pool, "").await;
    set_published(&mut read, layer, true, "spec090")
        .await
        .unwrap();
    set_published(&mut read, layer, true, "spec090")
        .await
        .unwrap();
    assert!(published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    read.commit().await.unwrap();

    // The other tenant neither sees the publication nor reaches the layer through RLS.
    let mut other = manager(&pool, "OTHER_").await;
    assert!(!published_layer_ids(&mut other)
        .await
        .unwrap()
        .contains(&layer));
    let refused = set_published(&mut other, layer, true, "spec090").await;
    assert_eq!(refused.err().map(|e| e.status_code()), Some(404));
    drop(other);

    // A project.read credential reads the publication list but never changes it.
    let service = authenticate_service(&pool, id("ORG"), &env("SERVICE_TOKEN"))
        .await
        .expect("active service credential");
    let mut read = ProjectRead::begin_service(
        &pool,
        id("ORG"),
        id("PROJECT"),
        &service,
        ProjectReadPolicy::Unrestricted,
    )
    .await
    .unwrap();
    assert!(published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    let refused = set_published(&mut read, layer, false, "spec090").await;
    assert_eq!(refused.err().map(|e| e.status_code()), Some(403));
    drop(read);

    let mut read = manager(&pool, "").await;
    set_published(&mut read, layer, false, "spec090")
        .await
        .unwrap();
    assert!(!published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    read.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the SPEC 090 fixture variables"]
async fn revoked_foreign_and_cross_tenant_actors_never_open_the_project() {
    let pool = pool().await;
    assert!(
        authenticate_service(&pool, id("ORG"), &env("REVOKED_TOKEN"))
            .await
            .is_err()
    );
    assert!(
        authenticate_service(&pool, id("OTHER_ORG"), &env("SERVICE_TOKEN"))
            .await
            .is_err()
    );
    let service = authenticate_service(&pool, id("ORG"), &env("SERVICE_TOKEN"))
        .await
        .expect("active service credential");
    let foreign = ProjectRead::begin_service(
        &pool,
        id("OTHER_ORG"),
        id("OTHER_PROJECT"),
        &service,
        ProjectReadPolicy::Unrestricted,
    )
    .await;
    assert_eq!(foreign.err().map(|e| e.status_code()), Some(401));
    let human = ProjectRead::begin(
        &pool,
        id("ORG"),
        id("PROJECT"),
        id("OTHER_ADMIN"),
        id("OTHER_ADMIN_SESSION"),
        ProjectReadPolicy::Unrestricted,
    )
    .await;
    assert!(
        human.is_err(),
        "another tenant's admin must not read this project"
    );
}

/// Run one statement in ORG's tenant scope (the runtime role's RLS on credentials).
async fn in_org(
    pool: &DbPool,
    statement: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
) {
    let mut tx = pool.inner().begin().await.unwrap();
    sqlx::query("SELECT set_config('openvietgis.organization_id', $1, true)")
        .bind(id("ORG").to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    statement.execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

async fn publish(pool: &DbPool, published: bool) {
    let mut read = manager(pool, "").await;
    set_published(&mut read, id("LAYER"), published, "spec090")
        .await
        .unwrap();
    read.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and the SPEC 090 fixture variables"]
async fn ogc_only_credentials_read_published_layers_and_never_reach_the_rest_api() {
    let pool = pool().await;
    let (org, project, layer) = (id("ORG"), id("PROJECT"), id("LAYER"));
    let principal = authenticate_service(&pool, org, &env("SERVICE_TOKEN"))
        .await
        .expect("active service credential")
        .principal_id();
    // What the OGC page issues: the same principal and grant, an empty permission ceiling.
    let credential = Uuid::new_v4();
    let token = format!("ovgsvc{}_spec090-test", credential.simple());
    in_org(
        &pool,
        sqlx::query(
            "INSERT INTO org.service_credentials
                 (id, organization_id, service_principal_id, name, prefix, secret_hash,
                  permission_ceiling, created_at)
             VALUES ($1, $2, $3, 'spec090 OGC-only', $4, $5, '{}', now())",
        )
        .bind(credential)
        .bind(org)
        .bind(principal)
        .bind(token[..20].to_owned())
        .bind(Sha256::digest(token.as_bytes()).to_vec()),
    )
    .await;
    publish(&pool, false).await;

    // The bearer gate of every REST route (`read_as`, so `page_features` too) refuses it before
    // any layer is opened: the unpublished LAYER is never read with it.
    assert!(matches!(
        authenticate_service(&pool, org, &token).await,
        Err(EditError::Detail(401, _))
    ));

    // The OGC entry reads through the project grant and serves published layers only.
    let ogc = authenticate_ogc_service(&pool, org, &token)
        .await
        .expect("the OGC entry accepts an OGC-only credential");
    let mut read =
        ProjectRead::begin_service(&pool, org, project, &ogc, ProjectReadPolicy::Unrestricted)
            .await
            .unwrap();
    assert!(!published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    drop(read);
    publish(&pool, true).await;
    let mut read =
        ProjectRead::begin_service(&pool, org, project, &ogc, ProjectReadPolicy::Unrestricted)
            .await
            .unwrap();
    assert!(published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    drop(read);
    // Never an edit, even through the OGC entry.
    let edit = ProjectRead::begin_service(
        &pool,
        org,
        project,
        &ogc,
        ProjectReadPolicy::UnrestrictedEdit,
    )
    .await;
    assert_eq!(edit.err().map(|e| e.status_code()), Some(403));
    // An ordinary project.read credential keeps working on the OGC entry.
    assert!(authenticate_ogc_service(&pool, org, &env("SERVICE_TOKEN"))
        .await
        .is_ok());

    publish(&pool, false).await;
    in_org(
        &pool,
        sqlx::query(
            "UPDATE org.service_credentials SET revoked_at = now()
             WHERE organization_id = $1 AND id = $2",
        )
        .bind(org)
        .bind(credential),
    )
    .await;
}
