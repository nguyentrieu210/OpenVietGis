//! Real PostGIS qualification of the opt-in attribute rebase profile.
//! Requires a disposable migrated E03 edit_4326 fixture (not a live project)
//! with the standard code/ward/metric_val/active schema and two editors.
use ovg_storage::catalog::{ManualFieldInput, ProjectRead};
use ovg_storage::editing::{CommitRequest, EditError, EditScope, Guard};
use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
use ovg_storage::tenancy::{InvitationInput, InvitationProof, InvitationResult, TenantTx};
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::{json, Value};
use uuid::Uuid;

struct Fixture {
    pool: DbPool,
    org: Uuid,
    project: Uuid,
    source: Uuid,
    actor_a: Uuid,
    session_a: Uuid,
    actor_b: Uuid,
    session_b: Uuid,
    schema: String,
}

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

fn id(name: &str) -> Uuid {
    env(name).parse().unwrap()
}

fn revision(value: &Value) -> String {
    value["resulting_content_revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn code(error: &EditError) -> &str {
    match error {
        EditError::Platform { code, .. } => code,
        _ => panic!("unexpected error class: {error:?}"),
    }
}

impl Fixture {
    async fn scope(&self, b: bool) -> Result<EditScope<'_>, EditError> {
        let (actor, session) = if b {
            (self.actor_b, self.session_b)
        } else {
            (self.actor_a, self.session_a)
        };
        EditScope::begin(
            &self.pool,
            self.org,
            self.project,
            actor,
            session,
            Guard::ScopedAllowed,
        )
        .await
    }

    async fn commit(
        &self,
        b: bool,
        rebase: bool,
        base: &str,
        op: &str,
        operations: Value,
    ) -> Result<Value, EditError> {
        let request: CommitRequest = serde_json::from_value(json!({
            "operation_id":op, "base_content_revision":base,
            "base_schema_revision":self.schema, "summary":"SPEC085 isolated integration",
            "operations":operations
        }))
        .unwrap();
        let mut edit = self.scope(b).await?;
        let result = if rebase {
            edit.commit_changeset_rebase_attributes_v1(self.source, request)
                .await
        } else {
            edit.commit_changeset(self.source, request).await
        };
        match result {
            Ok(value) => {
                edit.commit().await?;
                Ok(value)
            }
            Err(err) => {
                edit.rollback().await?;
                Err(err)
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires explicitly authorized disposable migrated PostGIS fixture with two human editors"]
async fn atomic_attribute_rebase_two_editors_and_receipt() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let fixture = Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
            .await
            .unwrap(),
        org: id("ORG"),
        project: id("PROJECT"),
        source: id("SOURCE"),
        actor_a: id("ACTOR_A"),
        session_a: id("SESSION_A"),
        actor_b: id("ACTOR_B"),
        session_b: id("SESSION_B"),
        schema: env("SCHEMA"),
    };
    assert_ne!(fixture.actor_a, fixture.actor_b);
    run_rebase_cases(&fixture).await;
}

/// Exercise two drafts by the same editor and prove a separate foreign-tenant
/// actor cannot acquire edit scope.
#[tokio::test]
#[ignore = "requires disposable migrated standard benchmark PostGIS fixture"]
async fn atomic_attribute_rebase_two_drafts_and_tenant_denial() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let fixture = Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
            .await
            .unwrap(),
        org: id("ORG"),
        project: id("PROJECT"),
        source: id("SOURCE"),
        actor_a: id("ACTOR_A"),
        session_a: id("SESSION_A"),
        actor_b: id("ACTOR_A"),
        session_b: id("SESSION_A"),
        schema: env("SCHEMA"),
    };
    let outsider = id("OUTSIDER");
    assert_ne!(fixture.actor_a, outsider);
    assert_ne!(id("ACTOR_B"), outsider);
    let denied = EditScope::begin(
        &fixture.pool,
        fixture.org,
        fixture.project,
        outsider,
        id("OUTSIDER_SESSION"),
        Guard::ScopedAllowed,
    )
    .await;
    match denied {
        Err(EditError::Detail(404, _)) => {}
        Err(other) => panic!("unexpected foreign-tenant response: {other:?}"),
        Ok(scope) => {
            scope.rollback().await.unwrap();
            panic!("foreign tenant unexpectedly acquired edit scope");
        }
    }
    println!("PASS distinct foreign tenant denied");
    run_rebase_cases(&fixture).await;
}

/// Human web login through the canonical OIDC path; returns (user, session).
async fn login(pool: &DbPool, issuer: &str, subject: &str) -> (Uuid, Uuid) {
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
    (login.user_id, login.session_id)
}

/// Self-seeding variant: owner A creates the tenant, project and E03-shaped Point layer, then
/// invites a second, distinct human B as project editor through the real invitation path; a
/// third user with no membership must be denied. Needs only the disposable runtime URL.
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS database (OVG085_TEST_ISOLATED=1, OVG085_TEST_RUNTIME_URL)"]
async fn atomic_attribute_rebase_seeded_two_editors_and_tenant_denial() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let issuer = format!("https://idm.spec085-rebase.test/{tag}");
    let (actor_a, session_a) = login(&pool, &issuer, "editor-a").await;
    let (actor_b, session_b) = login(&pool, &issuer, "editor-b").await;
    let (outsider, outsider_session) = login(&pool, &issuer, "outsider").await;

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
    let invitation = InvitationInput::parse(
        json!({
            "target": {"kind": "user", "user_id": actor_b},
            "organization_role": "member",
            "resource_grant": {"scope_kind": "project", "workspace_id": null, "project_id": project.id, "role": "editor"},
            "expires_at": (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339(),
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let issued = tx.issue_invitation(org.id, invitation).await.unwrap();
    tx.commit().await.unwrap();
    let proof = InvitationProof::parse(
        json!({"organization_id": org.id, "invitation_id": issued["id"], "secret": issued["secret"]})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let mut tx = TenantTx::begin(&pool, actor_b, session_b, "SPEC085 B")
        .await
        .unwrap();
    assert!(matches!(
        tx.accept_invitation(&proof, session_b).await.unwrap(),
        InvitationResult::Accepted(_)
    ));
    tx.commit().await.unwrap();

    let mut read = ProjectRead::begin_edit(&pool, org.id, project.id, actor_a, session_a)
        .await
        .unwrap();
    let field = |id: &str, field_type: &str| ManualFieldInput {
        field_id: id.into(),
        name: id.into(),
        field_type: field_type.into(),
        nullable: true,
    };
    let created = read
        .create_manual_layer(
            Uuid::new_v4(),
            "Rebase points",
            "Point",
            &[
                field("code", "text"),
                field("ward", "text"),
                field("metric_val", "integer"),
                field("active", "boolean"),
            ],
            "SPEC085",
        )
        .await
        .unwrap();
    read.commit().await.unwrap();
    let source: Uuid = created["source_id"].as_str().unwrap().parse().unwrap();

    // Matched in place so the borrowed pool is released before it moves into the fixture.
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
    let fixture = Fixture {
        pool,
        org: org.id,
        project: project.id,
        source,
        actor_a,
        session_a,
        actor_b,
        session_b,
        schema,
    };
    run_rebase_cases(&fixture).await;
}

async fn run_rebase_cases(fixture: &Fixture) {
    let prefix = format!("r085-{}", Uuid::new_v4().simple());
    let f1 = format!("{prefix}-a");
    let f2 = format!("{prefix}-b");
    let op = |suffix: &str| format!("{prefix}-{suffix}");
    let attrs = |code: &str, ward: &str, metric: i64| json!({"code":code,"ward":ward,"metric_val":metric,"active":true});
    let update = |fid: &str, properties: Value| json!({"op_type":"update","feature_id":fid,"properties":properties});
    let create = |fid: &str| {
        json!({
            "op_type":"create","feature_id":fid,"properties":attrs("base","W1",1),
            "geometry":{"type":"Point","coordinates":[105.84,21.02]}
        })
    };
    let mut scope = fixture.scope(false).await.unwrap();
    let versions = scope
        .feature_versions(fixture.source, std::slice::from_ref(&f1))
        .await
        .unwrap();
    scope.rollback().await.unwrap();
    assert_eq!(versions["schema_revision"], fixture.schema);
    let current = versions["content_revision"].as_str().unwrap();
    let seeded = fixture
        .commit(
            false,
            false,
            current,
            &op("seed"),
            json!([create(&f1), create(&f2)]),
        )
        .await
        .unwrap();
    let base = revision(&seeded);
    let a = fixture
        .commit(
            false,
            false,
            &base,
            &op("a"),
            json!([update(&f1, attrs("A", "W1", 1))]),
        )
        .await
        .unwrap();
    let after_a = revision(&a);

    // B starts at the original snapshot. Strict clients still see 409.
    let b_payload = json!([update(&f1, attrs("base", "W2", 1))]);
    let strict = fixture
        .commit(true, false, &base, &op("strict"), b_payload.clone())
        .await
        .unwrap_err();
    assert_eq!(code(&strict), "STALE_CONTENT_REVISION");
    let b = fixture
        .commit(true, true, &base, &op("b"), b_payload.clone())
        .await
        .unwrap();
    assert_eq!(b["base_content_revision"], after_a);
    assert_eq!(b["operations"][0]["after_properties"]["code"], "A");
    assert_eq!(b["operations"][0]["after_properties"]["ward"], "W2");
    let after_b = revision(&b);
    assert_eq!(
        fixture
            .commit(true, true, &base, &op("b"), b_payload.clone())
            .await
            .unwrap(),
        b
    );
    let changed_payload = fixture
        .commit(
            true,
            true,
            &base,
            &op("b"),
            json!([update(&f1, attrs("base", "W3", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&changed_payload), "OPERATION_ID_CONFLICT");

    // Unrelated Feature edits rebase over the same source-level revision.
    let distinct = fixture
        .commit(
            true,
            true,
            &base,
            &op("distinct"),
            json!([update(&f2, attrs("B", "W1", 1))]),
        )
        .await
        .unwrap();
    assert_eq!(distinct["base_content_revision"], after_b);
    let after_distinct = revision(&distinct);

    // Conflict in one member of a batch must not apply another member.
    let conflict = fixture
        .commit(
            true,
            true,
            &base,
            &op("conflict"),
            json!([
                update(&f2, attrs("base", "W1", 9)),
                update(&f1, attrs("C", "W1", 1))
            ]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&conflict), "FEATURE_REBASE_CONFLICT");
    let unknown = fixture
        .commit(
            true,
            true,
            &"0".repeat(64),
            &op("unknown"),
            json!([update(&f2, attrs("B", "W3", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&unknown), "REBASE_HISTORY_UNAVAILABLE");
    let last = fixture
        .commit(
            false,
            false,
            &after_distinct,
            &op("after"),
            json!([update(&f2, attrs("B", "W4", 1))]),
        )
        .await
        .unwrap();
    assert_eq!(
        last["operations"][0]["before_properties"]["metric_val"],
        seeded["operations"][1]["after_properties"]["metric_val"]
    );
    assert_eq!(last["operations"][0]["before_properties"]["code"], "B");
    println!("PASS strict stale rejection, independent field/feature merge, receipt replay, changed payload, history gap and atomic failed batch");

    // Two separate transactions start from exactly the same current revision.
    // The lock/commit order is deliberately nondeterministic; both attribute
    // edits must survive whichever transaction acquires the project lock first.
    let shared = revision(&last);
    let left_id = op("parallel-a");
    let right_id = op("parallel-b");
    let (left, right) = tokio::join!(
        fixture.commit(
            false,
            true,
            &shared,
            &left_id,
            json!([update(&f1, attrs("A2", "W2", 1))])
        ),
        fixture.commit(
            true,
            true,
            &shared,
            &right_id,
            json!([update(&f1, attrs("A", "W5", 1))])
        ),
    );
    let left = left.unwrap();
    let right = right.unwrap();
    let last_parallel = if left["base_content_revision"] == shared {
        assert_eq!(right["base_content_revision"], revision(&left));
        right
    } else {
        assert_eq!(right["base_content_revision"], shared);
        assert_eq!(left["base_content_revision"], revision(&right));
        left
    };
    assert_eq!(
        last_parallel["operations"][0]["after_properties"]["code"],
        "A2"
    );
    assert_eq!(
        last_parallel["operations"][0]["after_properties"]["ward"],
        "W5"
    );
    let before_geometry = revision(&last_parallel);
    println!("PASS concurrent transactions preserve both independent field changes");

    let moved = fixture
        .commit(
            false,
            false,
            &before_geometry,
            &op("move"),
            json!([{"op_type":"update","feature_id":f1,
            "geometry":{"type":"Point","coordinates":[105.85,21.03]}}]),
        )
        .await
        .unwrap();
    let conflict = fixture
        .commit(
            true,
            true,
            &before_geometry,
            &op("geometry-conflict"),
            json!([update(&f1, attrs("A2", "W6", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&conflict), "FEATURE_REBASE_CONFLICT");
    let before_delete = revision(&moved);
    let deleted = fixture
        .commit(
            false,
            false,
            &before_delete,
            &op("delete"),
            json!([{"op_type":"delete","feature_id":f2}]),
        )
        .await
        .unwrap();
    let conflict = fixture
        .commit(
            true,
            true,
            &before_delete,
            &op("delete-conflict"),
            json!([update(&f2, attrs("B", "W6", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&conflict), "FEATURE_REBASE_CONFLICT");
    let current = revision(&deleted);
    let fresh = fixture
        .commit(
            false,
            false,
            &current,
            &op("confirm"),
            json!([update(&f1, attrs("A2", "W5", 2))]),
        )
        .await
        .unwrap();
    assert_eq!(fresh["operations"][0]["before_properties"]["code"], "A2");
    assert_eq!(fresh["operations"][0]["before_properties"]["ward"], "W5");
    println!(
        "PASS intervening geometry/delete changes fail closed; committed fields remain intact"
    );
}
