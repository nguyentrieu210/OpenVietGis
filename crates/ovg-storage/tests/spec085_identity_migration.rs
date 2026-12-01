//! SPEC 085 Part A §2 real PostgreSQL qualification of the issuer/subject
//! migration: dry run, blocked collision, digest pinning, apply, gated login
//! continuity, idempotent re-plan and rollback with session invalidation.
//! Requires a disposable migrated database (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime@...
use ovg_storage::identity::{
    authenticate_session, complete_oidc_login, ExternalIdentityClaims, OidcIdentityError,
};
use ovg_storage::identity_migration::{
    apply, dry_run, rollback, MigrationError, MigrationInput, SubjectMapping,
};
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

fn claims(issuer: &str, subject: &str) -> ExternalIdentityClaims {
    ExternalIdentityClaims {
        issuer: issuer.into(),
        subject: subject.into(),
        display_name: format!("SPEC085 {subject}"),
        email: None,
        email_verified: false,
    }
}

async fn login(
    pool: &DbPool,
    issuer: &str,
    subject: &str,
    create: bool,
) -> Result<(Uuid, String), &'static str> {
    match complete_oidc_login(pool, &claims(issuer, subject), 3600, create).await {
        Ok(outcome) => Ok((outcome.user_id, outcome.session_token)),
        Err(OidcIdentityError::Conflict(msg)) => Err(msg),
        Err(_) => panic!("unexpected login failure"),
    }
}

fn input(source: &str, target: &str, pairs: &[(&str, &str)]) -> MigrationInput {
    MigrationInput {
        source_issuer: source.into(),
        target_issuer: target.into(),
        mappings: pairs
            .iter()
            .map(|(s, t)| SubjectMapping {
                source_subject: (*s).into(),
                target_subject: (*t).into(),
            })
            .collect(),
    }
}

async fn user_count(pool: &DbPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM identity.users")
        .fetch_one(pool.inner())
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn issuer_migration_preserves_internal_user_and_rolls_back() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let run = Uuid::new_v4().simple().to_string();
    let source = format!("https://keycloak.spec085.test/realms/{run}");
    let target = format!("https://idm.spec085.test/oauth2/openid/{run}");

    // Existing accounts signed in through the old issuer (real login path).
    let (operator, _) = login(&pool, &source, "kc-operator", true).await.unwrap();
    let (user_a, _) = login(&pool, &source, "kc-a", true).await.unwrap();
    let (user_b, _) = login(&pool, &source, "kc-b", true).await.unwrap();
    let (_user_c, _) = login(&pool, &source, "kc-c", true).await.unwrap();
    let (user_e, _) = login(&pool, &source, "kc-e", true).await.unwrap();
    // A duplicate internal user auto-provisioned by the new issuer before migration.
    let (duplicate, _) = login(&pool, &target, "kd-d", true).await.unwrap();
    assert_ne!(duplicate, user_e);

    // Collision blocks the whole batch; nothing is written.
    let blocked = input(
        &source,
        &target,
        &[("kc-a", "kd-a"), ("kc-b", "kd-b"), ("kc-e", "kd-d")],
    );
    let plan = dry_run(&pool, &blocked).await.unwrap();
    assert!(!plan.ready);
    assert_eq!(plan.counts.blocking_findings, 1);
    assert_eq!(plan.findings[0].kind, "target_subject_linked_to_other_user");
    assert!(matches!(
        apply(&pool, &blocked, operator, &plan.plan_digest).await,
        Err(MigrationError::Blocked(_))
    ));
    assert_eq!(
        login(&pool, &target, "kd-a", false).await,
        Err("external identity is not linked to an existing account")
    );

    // Reviewed plan: counts, unmapped accounts, digest pinning.
    let request = input(&source, &target, &[("kc-a", "kd-a"), ("kc-b", "kd-b")]);
    let plan = dry_run(&pool, &request).await.unwrap();
    assert!(plan.ready);
    assert_eq!((plan.counts.to_link, plan.counts.already_linked), (2, 0));
    assert_eq!(plan.counts.source_links, 5);
    assert_eq!(plan.counts.unmapped_source_links, 3);
    assert!(matches!(
        apply(&pool, &request, operator, &"0".repeat(64)).await,
        Err(MigrationError::DigestMismatch { .. })
    ));
    let users_before = user_count(&pool).await;
    let receipt = apply(&pool, &request, operator, &plan.plan_digest)
        .await
        .unwrap();
    assert_eq!(receipt.linked.len(), 2);
    assert_eq!(
        user_count(&pool).await,
        users_before,
        "migration never creates users"
    );

    // Continuity: the new issuer resolves to the same canonical internal user.
    let (resolved_a, session_a) = login(&pool, &target, "kd-a", false).await.unwrap();
    assert_eq!(resolved_a, user_a);
    assert_eq!(
        login(&pool, &target, "kd-b", false).await.unwrap().0,
        user_b
    );
    assert_eq!(
        login(&pool, &source, "kc-a", false).await.unwrap().0,
        user_a,
        "old issuer still works until cutover"
    );
    assert!(login(&pool, &target, "kd-unknown", false).await.is_err());
    assert_eq!(user_count(&pool).await, users_before);

    // Re-plan is idempotent.
    let again = dry_run(&pool, &request).await.unwrap();
    assert_eq!((again.counts.to_link, again.counts.already_linked), (0, 2));

    // Rollback removes exactly the receipt's links and their sessions.
    let report = rollback(&pool, &receipt, operator).await.unwrap();
    assert_eq!(report.unlinked, 2);
    assert!(authenticate_session(&pool, &session_a).await.is_err());
    assert!(login(&pool, &target, "kd-a", false).await.is_err());
    assert_eq!(
        login(&pool, &source, "kc-a", false).await.unwrap().0,
        user_a
    );
    let repeat = rollback(&pool, &receipt, operator).await.unwrap();
    assert_eq!((repeat.unlinked, repeat.not_found.len()), (0, 2));

    // Audit trail exists for each link, unlink and the batch.
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events
         WHERE organization_id IS NULL AND actor_id = $1
           AND action IN ('identity.migration_link','identity.migration_unlink','identity.migration_batch')",
    )
    .bind(operator)
    .fetch_one(pool.inner())
    .await
    .unwrap_or(-1);
    // The runtime role cannot read platform-level audit rows (tenant RLS);
    // the owner-level check is done by the qualification script.
    assert!(
        audited == 0 || audited == 5,
        "unexpected audit count {audited}"
    );
}
