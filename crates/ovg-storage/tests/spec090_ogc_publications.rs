//! SPEC 090 OGC publication switch against real PostGIS, RLS and service credentials.
//!
//! Self-seeding (two fresh tenants per test, each with an admin, a project and, in the first, a
//! manual layer and a service principal with a project viewer grant, one `project.read`
//! credential and one revoked credential), but it writes, so it needs a disposable migrated
//! database (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime@...
//! cargo test -p ovg-storage --test spec090_ogc_publications -- --ignored
use std::collections::BTreeSet;

use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
use ovg_storage::editing::{authenticate_ogc_service, authenticate_service, EditError};
use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
use ovg_storage::ogc::{published_layer_ids, set_published};
use ovg_storage::tenancy::{GrantInput, TenantTx};
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::Value;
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

fn uuid(value: &Value) -> Uuid {
    value.as_str().unwrap().parse().unwrap()
}

struct Tenant {
    org: Uuid,
    project: Uuid,
    admin: Uuid,
    session: Uuid,
}

struct Fixture {
    pool: DbPool,
    one: Tenant,
    other: Tenant,
    layer: Uuid,
    service_token: String,
    revoked_token: String,
}

async fn tenant(pool: &DbPool, tag: &str, who: &str) -> Tenant {
    let claims = ExternalIdentityClaims {
        issuer: format!("https://idm.spec090.test/{tag}"),
        subject: who.into(),
        display_name: format!("SPEC090 quản trị {who}"),
        email: None,
        email_verified: false,
    };
    let Ok(login) = complete_oidc_login(pool, &claims, 3600, true).await else {
        panic!("login failed");
    };
    let mut tx = TenantTx::begin(pool, login.user_id, login.session_id, "SPEC090")
        .await
        .unwrap();
    let (org, _) = tx
        .create_organization("SPEC090 OGC", &format!("spec090-{who}-{tag}"))
        .await
        .unwrap();
    let project = tx
        .create_project(org.id, None, "Dịch vụ OGC", &format!("ogc-{who}-{tag}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    Tenant {
        org: org.id,
        project: project.id,
        admin: login.user_id,
        session: login.session_id,
    }
}

async fn fixture() -> Fixture {
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let one = tenant(&pool, &tag, "a").await;
    let other = tenant(&pool, &tag, "b").await;
    let mut read = ProjectRead::begin_edit(&pool, one.org, one.project, one.admin, one.session)
        .await
        .unwrap();
    let created = read
        .create_manual_layer(Uuid::new_v4(), "Ranh giới", "Polygon", &[], "SPEC090")
        .await
        .unwrap();
    read.commit().await.unwrap();
    let mut tx = TenantTx::begin(&pool, one.admin, one.session, "SPEC090")
        .await
        .unwrap();
    let principal = uuid(&tx.create_principal(one.org, "QGIS", None).await.unwrap()["id"]);
    tx.create_grant(
        one.org,
        GrantInput {
            subject_kind: "service_principal",
            subject_id: principal,
            scope_kind: "project",
            workspace_id: None,
            project_id: Some(one.project),
            role: "viewer",
        },
    )
    .await
    .unwrap();
    let ceiling = Some(BTreeSet::from(["project.read".to_owned()]));
    let active = tx
        .issue_credential(one.org, principal, "active", ceiling.clone(), None)
        .await
        .unwrap();
    let revoked = tx
        .issue_credential(one.org, principal, "revoked", ceiling, None)
        .await
        .unwrap();
    tx.revoke_credential(one.org, principal, uuid(&revoked["id"]))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    Fixture {
        pool,
        layer: uuid(&created["layer_id"]),
        service_token: active["secret"].as_str().unwrap().to_owned(),
        revoked_token: revoked["secret"].as_str().unwrap().to_owned(),
        one,
        other,
    }
}

async fn manager<'a>(pool: &'a DbPool, tenant: &Tenant) -> ProjectRead<'a> {
    ProjectRead::begin(
        pool,
        tenant.org,
        tenant.project,
        tenant.admin,
        tenant.session,
        ProjectReadPolicy::UnrestrictedManage,
    )
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn publishing_is_project_scoped_and_only_managers_change_it() {
    let f = fixture().await;
    let (pool, layer) = (&f.pool, f.layer);

    let mut read = manager(pool, &f.one).await;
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
    let mut other = manager(pool, &f.other).await;
    assert!(!published_layer_ids(&mut other)
        .await
        .unwrap()
        .contains(&layer));
    let refused = set_published(&mut other, layer, true, "spec090").await;
    assert_eq!(refused.err().map(|e| e.status_code()), Some(404));
    drop(other);

    // A project.read credential reads the publication list but never changes it.
    let service = authenticate_service(pool, f.one.org, &f.service_token)
        .await
        .expect("active service credential");
    let mut read = ProjectRead::begin_service(
        pool,
        f.one.org,
        f.one.project,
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

    let mut read = manager(pool, &f.one).await;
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
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn revoked_foreign_and_cross_tenant_actors_never_open_the_project() {
    let f = fixture().await;
    let pool = &f.pool;
    assert!(authenticate_service(pool, f.one.org, &f.revoked_token)
        .await
        .is_err());
    assert!(authenticate_service(pool, f.other.org, &f.service_token)
        .await
        .is_err());
    let service = authenticate_service(pool, f.one.org, &f.service_token)
        .await
        .expect("active service credential");
    let foreign = ProjectRead::begin_service(
        pool,
        f.other.org,
        f.other.project,
        &service,
        ProjectReadPolicy::Unrestricted,
    )
    .await;
    assert_eq!(foreign.err().map(|e| e.status_code()), Some(401));
    let human = ProjectRead::begin(
        pool,
        f.one.org,
        f.one.project,
        f.other.admin,
        f.other.session,
        ProjectReadPolicy::Unrestricted,
    )
    .await;
    assert!(
        human.is_err(),
        "another tenant's admin must not read this project"
    );
}

/// Run one statement in the organization's tenant scope (the runtime role's RLS on credentials).
async fn in_org(
    pool: &DbPool,
    org: Uuid,
    statement: sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments>,
) {
    let mut tx = pool.inner().begin().await.unwrap();
    sqlx::query("SELECT set_config('openvietgis.organization_id', $1, true)")
        .bind(org.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    statement.execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

async fn publish(f: &Fixture, published: bool) {
    let mut read = manager(&f.pool, &f.one).await;
    set_published(&mut read, f.layer, published, "spec090")
        .await
        .unwrap();
    read.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "needs OVG085_TEST_ISOLATED=1 and a disposable migrated database"]
async fn ogc_only_credentials_read_published_layers_and_never_reach_the_rest_api() {
    let f = fixture().await;
    let (pool, org, project, layer) = (&f.pool, f.one.org, f.one.project, f.layer);
    let principal = authenticate_service(pool, org, &f.service_token)
        .await
        .expect("active service credential")
        .principal_id();
    // What the OGC page issues: the same principal and grant, an empty permission ceiling.
    let credential = Uuid::new_v4();
    let token = format!("ovgsvc{}_spec090-test", credential.simple());
    in_org(
        pool,
        org,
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
    publish(&f, false).await;

    // The bearer gate of every REST route (`read_as`, so `page_features` too) refuses it before
    // any layer is opened: the unpublished layer is never read with it.
    assert!(matches!(
        authenticate_service(pool, org, &token).await,
        Err(EditError::Detail(401, _))
    ));

    // The OGC entry reads through the project grant and serves published layers only.
    let ogc = authenticate_ogc_service(pool, org, &token)
        .await
        .expect("the OGC entry accepts an OGC-only credential");
    let mut read =
        ProjectRead::begin_service(pool, org, project, &ogc, ProjectReadPolicy::Unrestricted)
            .await
            .unwrap();
    assert!(!published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    drop(read);
    publish(&f, true).await;
    let mut read =
        ProjectRead::begin_service(pool, org, project, &ogc, ProjectReadPolicy::Unrestricted)
            .await
            .unwrap();
    assert!(published_layer_ids(&mut read)
        .await
        .unwrap()
        .contains(&layer));
    drop(read);
    // Never an edit, even through the OGC entry.
    let edit = ProjectRead::begin_service(
        pool,
        org,
        project,
        &ogc,
        ProjectReadPolicy::UnrestrictedEdit,
    )
    .await;
    assert_eq!(edit.err().map(|e| e.status_code()), Some(403));
    // An ordinary project.read credential keeps working on the OGC entry.
    assert!(authenticate_ogc_service(pool, org, &f.service_token)
        .await
        .is_ok());
}
