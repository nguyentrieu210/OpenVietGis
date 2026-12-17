//! Self-seeding SPEC 085 editing fixture on a disposable migrated PostGIS database
//! (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL). Owner A creates the tenant, project
//! and an E03-shaped Point layer, then invites a second, distinct human B as project
//! editor through the real invitation path; a third user with no membership is denied.
//! Also included by apps/api-rust HTTP tests; each test crate uses a subset.
#![allow(dead_code)]
use ovg_storage::catalog::{ManualFieldInput, ProjectRead};
use ovg_storage::editing::{EditError, EditScope, Guard};
use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
use ovg_storage::tenancy::{InvitationInput, InvitationProof, InvitationResult, TenantTx};
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::json;
use uuid::Uuid;

pub struct Seeded {
    pub pool: DbPool,
    pub org: Uuid,
    pub project: Uuid,
    pub source: Uuid,
    /// The layer over `source`.
    pub layer: Uuid,
    /// (user, browser session) of the owner and of the invited editor.
    pub a: (Uuid, Uuid),
    pub b: (Uuid, Uuid),
    /// Browser session tokens of A and B (cookie values for HTTP tests).
    pub tokens: [String; 2],
    pub schema: String,
}

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

/// Human web login through the canonical OIDC path; returns (user, session, token).
pub async fn login(pool: &DbPool, issuer: &str, subject: &str) -> (Uuid, Uuid, String) {
    let claims = ExternalIdentityClaims {
        issuer: issuer.into(),
        subject: subject.into(),
        display_name: format!("SPEC085 {subject}"),
        email: None,
        email_verified: false,
    };
    let Ok(login) = complete_oidc_login(pool, &claims, 3600, true).await else {
        panic!("login failed");
    };
    (login.user_id, login.session_id, login.session_token)
}

pub async fn seed() -> Seeded {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let issuer = format!("https://idm.spec085-rebase.test/{tag}");
    let (actor_a, session_a, token_a) = login(&pool, &issuer, "editor-a").await;
    let (actor_b, session_b, token_b) = login(&pool, &issuer, "editor-b").await;
    let (outsider, outsider_session, _) = login(&pool, &issuer, "outsider").await;

    let mut tx = TenantTx::begin(&pool, actor_a, session_a, "SPEC085 A")
        .await
        .unwrap();
    let (org, _) = tx
        .create_organization("SPEC085 rebase", &format!("r085-{tag}"))
        .await
        .unwrap();
    let project = tx
        .create_project(org.id, None, "Rebase", &format!("rebase-{tag}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let a = (actor_a, session_a);
    invite(&pool, org.id, project.id, a, (actor_b, session_b), "member").await;
    let (source, layer) = manual_layer(
        &pool,
        org.id,
        project.id,
        a,
        "Rebase points",
        "Point",
        &[
            ("code", "text"),
            ("ward", "text"),
            ("metric_val", "integer"),
            ("active", "boolean"),
        ],
    )
    .await;

    // Matched in place so the borrowed pool is released before it moves into the result.
    match EditScope::begin(
        &pool,
        org.id,
        project.id,
        outsider,
        outsider_session,
        Guard::ScopedAllowed,
    )
    .await
    {
        Err(EditError::Detail(404, _)) => {}
        Err(other) => panic!("unexpected foreign-tenant response: {other:?}"),
        Ok(scope) => {
            scope.rollback().await.unwrap();
            panic!("non-member unexpectedly acquired edit scope");
        }
    }
    let mut scope = EditScope::begin(
        &pool,
        org.id,
        project.id,
        actor_a,
        session_a,
        Guard::ScopedAllowed,
    )
    .await
    .unwrap();
    let probe = [format!("r085-{tag}-probe")];
    let schema = scope.feature_versions(source, &probe).await.unwrap()["schema_revision"]
        .as_str()
        .unwrap()
        .to_owned();
    scope.rollback().await.unwrap();
    assert_ne!(actor_a, actor_b);
    Seeded {
        pool,
        org: org.id,
        project: project.id,
        source,
        layer,
        a: (actor_a, session_a),
        b: (actor_b, session_b),
        tokens: [token_a, token_b],
        schema,
    }
}

/// Invites `who` into `org` with `organization_role` and a project editor grant on `project`,
/// through the real invitation path: issued by `owner`, accepted with `who`'s own session.
pub async fn invite(
    pool: &DbPool,
    org: Uuid,
    project: Uuid,
    owner: (Uuid, Uuid),
    who: (Uuid, Uuid),
    organization_role: &str,
) {
    let invitation = InvitationInput::parse(
        json!({
            "target": {"kind": "user", "user_id": who.0},
            "organization_role": organization_role,
            "resource_grant": {"scope_kind": "project", "workspace_id": null, "project_id": project, "role": "editor"},
            "expires_at": (ovg_core::Timestamp::now() + ovg_core::timestamp::Duration::hours(1)).to_rfc3339(),
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let mut tx = TenantTx::begin(pool, owner.0, owner.1, "SPEC085 owner")
        .await
        .unwrap();
    let issued = tx.issue_invitation(org, invitation).await.unwrap();
    tx.commit().await.unwrap();
    let proof = InvitationProof::parse(
        json!({"organization_id": org, "invitation_id": issued["id"], "secret": issued["secret"]})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let mut tx = TenantTx::begin(pool, who.0, who.1, "SPEC085 invitee")
        .await
        .unwrap();
    assert!(matches!(
        tx.accept_invitation(&proof, who.1).await.unwrap(),
        InvitationResult::Accepted(_)
    ));
    tx.commit().await.unwrap();
}

/// A ready EPSG:4326 manual layer created by `owner` with nullable `(name, type)` fields;
/// returns (source, layer).
pub async fn manual_layer(
    pool: &DbPool,
    org: Uuid,
    project: Uuid,
    owner: (Uuid, Uuid),
    name: &str,
    geometry: &str,
    fields: &[(&str, &str)],
) -> (Uuid, Uuid) {
    let fields: Vec<ManualFieldInput> = fields
        .iter()
        .map(|(id, field_type)| ManualFieldInput {
            field_id: (*id).into(),
            name: (*id).into(),
            field_type: (*field_type).into(),
            nullable: true,
        })
        .collect();
    let mut read = ProjectRead::begin_edit(pool, org, project, owner.0, owner.1)
        .await
        .unwrap();
    let created = read
        .create_manual_layer(Uuid::new_v4(), name, geometry, &fields, "SPEC085")
        .await
        .unwrap();
    read.commit().await.unwrap();
    let id = |key: &str| created[key].as_str().unwrap().parse().unwrap();
    (id("source_id"), id("layer_id"))
}

/// A fresh human with a web session under its own test issuer: (user, session).
pub async fn person(pool: &DbPool, subject: &str) -> (Uuid, Uuid) {
    let issuer = format!(
        "https://idm.spec085-person.test/{}",
        Uuid::new_v4().simple()
    );
    let (user, session, _) = login(pool, &issuer, subject).await;
    (user, session)
}
