//! SPEC 085 Part A §2 real PostgreSQL qualification of the issuer/subject
//! migration: dry run, blocked collision, digest pinning, apply, gated login
//! continuity, idempotent re-plan and rollback with session invalidation.
//! Requires a disposable migrated database (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime@...
//! Run with --test-threads=1: one test asserts the global user count.
use ovg_storage::identity::{
    authenticate_session, complete_oidc_link, complete_oidc_login, ExternalIdentityClaims,
    OidcIdentityError, VerifiedSession,
};
use ovg_storage::identity_migration::{
    apply, dry_run, retire_source_sessions, rollback, MigrationError, MigrationInput,
    SubjectMapping,
};
use ovg_storage::mobile_identity as native;
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

const REDIRECT: &str = "https://gis.spec085.test/mobile/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

/// One native session (grant + PKCE exchange) under a browser session.
async fn mint(pool: &DbPool, client: &native::Client, human: &VerifiedSession) -> native::Tokens {
    let code = native::issue_grant(pool, human, client, REDIRECT, CHALLENGE, Uuid::new_v4())
        .await
        .unwrap();
    native::exchange(pool, client, &code, REDIRECT, VERIFIER)
        .await
        .unwrap()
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
    let ctx = serde_json::json!({"tool": "spec085 integration test"});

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
        apply(&pool, &blocked, operator, &plan.plan_digest, &ctx).await,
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
        apply(&pool, &request, operator, &"0".repeat(64), &ctx).await,
        Err(MigrationError::DigestMismatch)
    ));
    let users_before = user_count(&pool).await;
    let receipt = apply(&pool, &request, operator, &plan.plan_digest, &ctx)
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

    // User B drops the old issuer link after migrating (existing self-service
    // unlink). Rolling back B's target link would leave no way back: refused.
    let source_b: Uuid = sqlx::query_scalar(
        "SELECT id FROM identity.identity_links WHERE user_id = $1 AND issuer = $2",
    )
    .bind(user_b)
    .bind(&source)
    .fetch_one(pool.inner())
    .await
    .unwrap();
    let mut tx = pool.inner().begin().await.unwrap();
    sqlx::query("SELECT set_config('openvietgis.actor_user_id', $1, true)")
        .bind(user_b.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let unlinked: String = sqlx::query_scalar("SELECT identity.unlink_identity($1, $2)")
        .bind(user_b)
        .bind(source_b)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(unlinked, "unlinked");

    // Rollback removes exactly the receipt's eligible links and their sessions.
    let report = rollback(&pool, &receipt, operator, &ctx).await.unwrap();
    assert_eq!(report.unlinked, 1);
    assert_eq!(report.source_link_missing.len(), 1);
    assert!(!report.complete());
    assert!(authenticate_session(&pool, &session_a).await.is_err());
    assert!(login(&pool, &target, "kd-a", false).await.is_err());
    assert_eq!(
        login(&pool, &source, "kc-a", false).await.unwrap().0,
        user_a
    );
    assert_eq!(
        login(&pool, &target, "kd-b", false).await.unwrap().0,
        user_b,
        "B keeps the only identity it has"
    );
    let repeat = rollback(&pool, &receipt, operator, &ctx).await.unwrap();
    assert_eq!(
        (
            repeat.unlinked,
            repeat.not_found.len(),
            repeat.source_link_missing.len()
        ),
        (0, 1, 1)
    );

    // An edited receipt cannot target the source issuer.
    let mut forged = receipt;
    forged.target_issuer = forged.source_issuer.clone();
    assert!(matches!(
        rollback(&pool, &forged, operator, &ctx).await,
        Err(MigrationError::Invalid(_))
    ));
    // Audit rows are platform-level; the runtime role cannot read them (RLS).
    // They are verified with the owner role in the qualification record.
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn rollback_rechecks_the_source_link_after_a_concurrent_unlink() {
    use std::time::Duration;

    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let run = Uuid::new_v4().simple().to_string();
    let source = format!("https://keycloak.spec085.test/realms/{run}");
    let target = format!("https://idm.spec085.test/oauth2/openid/{run}");
    let third = format!("https://backup.spec085.test/oauth2/openid/{run}");
    let ctx = serde_json::json!({"tool": "spec085 concurrent rollback test"});
    let (operator, _) = login(&pool, &source, "operator", true).await.unwrap();
    let original = complete_oidc_login(&pool, &claims(&source, "old-subject"), 3600, true)
        .await
        .unwrap_or_else(|_| panic!("source login fixture failed"));
    complete_oidc_link(
        &pool,
        original.user_id,
        original.session_id,
        &claims(&third, "third-subject"),
    )
    .await
    .unwrap_or_else(|_| panic!("third issuer link fixture failed"));
    let request = input(&source, &target, &[("old-subject", "new-subject")]);
    let plan = dry_run(&pool, &request).await.unwrap();
    let receipt = apply(&pool, &request, operator, &plan.plan_digest, &ctx)
        .await
        .unwrap();
    let migrated_link = receipt.linked[0].identity_link_id;
    let (_, target_session) = login(&pool, &target, "new-subject", false).await.unwrap();

    let mut source_unlink = pool.inner().begin().await.unwrap();
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *source_unlink)
        .await
        .unwrap();
    sqlx::query("SELECT set_config('openvietgis.actor_user_id', $1, true)")
        .bind(original.user_id.to_string())
        .execute(&mut *source_unlink)
        .await
        .unwrap();
    let outcome: String = sqlx::query_scalar("SELECT identity.unlink_identity($1, $2)")
        .bind(original.user_id)
        .bind(original.identity_link_id)
        .fetch_one(&mut *source_unlink)
        .await
        .unwrap();
    assert_eq!(outcome, "unlinked");

    let rollback_pool = pool.clone();
    let task =
        tokio::spawn(async move { rollback(&rollback_pool, &receipt, operator, &ctx).await });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker)
            .fetch_one(pool.inner())
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("rollback must wait for the concurrent unlink transaction");
    source_unlink.commit().await.unwrap();

    let report = task.await.unwrap().unwrap();
    assert_eq!(report.unlinked, 0);
    assert_eq!(report.source_link_missing, [migrated_link]);
    assert!(authenticate_session(&pool, &target_session).await.is_ok());
    assert_eq!(
        login(&pool, &third, "third-subject", false)
            .await
            .unwrap()
            .0,
        original.user_id,
    );
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn migration_blocks_an_ambiguous_already_linked_account() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let run = Uuid::new_v4().simple().to_string();
    let source = format!("https://keycloak.spec085.test/realms/{run}");
    let target = format!("https://idm.spec085.test/oauth2/openid/{run}");
    let ctx = serde_json::json!({"tool": "spec085 ambiguous identity test"});
    let (operator, _) = login(&pool, &source, "operator", true).await.unwrap();
    let original = complete_oidc_login(&pool, &claims(&source, "old-subject"), 3600, true)
        .await
        .unwrap_or_else(|_| panic!("source login fixture failed"));
    let request = input(&source, &target, &[("old-subject", "new-subject")]);
    let plan = dry_run(&pool, &request).await.unwrap();
    let receipt = apply(&pool, &request, operator, &plan.plan_digest, &ctx)
        .await
        .unwrap();
    assert_eq!(receipt.linked.len(), 1);

    // The existing self-service contract allows an explicit second link.
    complete_oidc_link(
        &pool,
        original.user_id,
        original.session_id,
        &claims(&target, "other-subject"),
    )
    .await
    .unwrap_or_else(|_| panic!("second target link fixture failed"));

    let blocked = dry_run(&pool, &request).await.unwrap();
    assert!(!blocked.ready);
    assert_eq!(blocked.counts.already_linked, 0);
    assert_eq!(blocked.counts.blocking_findings, 1);
    assert_eq!(blocked.findings[0].kind, "user_has_other_target_link");
    assert!(matches!(
        apply(&pool, &request, operator, &blocked.plan_digest, &ctx).await,
        Err(MigrationError::Blocked(_))
    ));
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn inactive_user_blocks_the_migration_plan() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let run = Uuid::new_v4().simple().to_string();
    let source = format!("https://keycloak.spec085.test/realms/{run}");
    let target = format!("https://idm.spec085.test/oauth2/openid/{run}");
    let (user, _) = login(&pool, &source, "kc-disabled", true).await.unwrap();
    sqlx::query("UPDATE identity.users SET status = 'disabled' WHERE id = $1")
        .bind(user)
        .execute(pool.inner())
        .await
        .unwrap();
    let plan = dry_run(&pool, &input(&source, &target, &[("kc-disabled", "kd-x")]))
        .await
        .unwrap();
    assert!(!plan.ready);
    assert_eq!(plan.findings[0].kind, "user_not_active");
    assert!(plan.to_link.is_empty());
}

/// HIGH-1 cutover: after `apply`, retiring the source issuer ends its browser
/// sessions, the Desktop/Mobile sessions minted from them and unused native
/// grants, durably (even while the old issuer is still configured), and keeps
/// the canonical user and the target-issuer sessions.
#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn retiring_the_source_issuer_ends_its_browser_and_native_sessions() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let run = Uuid::new_v4().simple().to_string();
    let source = format!("https://keycloak.spec085.test/realms/retire-{run}");
    let target = format!("https://idm.spec085.test/oauth2/openid/retire-{run}");
    let ctx = serde_json::json!({"tool": "spec085 retirement test"});
    let (operator, _) = login(&pool, &target, "operator", true).await.unwrap();
    let (user, old_session) = login(&pool, &source, "kc-user", true).await.unwrap();
    let request = input(&source, &target, &[("kc-user", "kd-user")]);
    let plan = dry_run(&pool, &request).await.unwrap();
    let receipt = apply(&pool, &request, operator, &plan.plan_digest, &ctx)
        .await
        .unwrap();
    let (same_user, new_session) = login(&pool, &target, "kd-user", false).await.unwrap();
    assert_eq!(same_user, user);

    // Both issuers still configured: native credentials from either parent work.
    let client = native::Client::reviewed(
        "https://gis.spec085.test",
        "openvietgis-mobile",
        "https://gis.spec085.test/mobile/callback",
    )
    .unwrap()
    .trusting([source.clone(), target.clone()])
    .unwrap();
    let old = authenticate_session(&pool, &old_session)
        .await
        .ok()
        .unwrap();
    let new = authenticate_session(&pool, &new_session)
        .await
        .ok()
        .unwrap();
    let old_native = mint(&pool, &client, &old).await;
    let new_native = mint(&pool, &client, &new).await;
    let pending = native::issue_grant(&pool, &old, &client, REDIRECT, CHALLENGE, Uuid::nil()).await;
    assert!(pending.is_err(), "nil device refused");
    let pending = native::issue_grant(&pool, &old, &client, REDIRECT, CHALLENGE, Uuid::new_v4())
        .await
        .unwrap();

    // Preview: same counts, nothing written.
    let preview = retire_source_sessions(&pool, &receipt, operator, &ctx, false)
        .await
        .unwrap();
    assert!(!preview.applied);
    assert_eq!(
        (
            preview.web_sessions,
            preview.native_sessions,
            preview.native_grants
        ),
        (1, 1, 1)
    );
    assert!(authenticate_session(&pool, &old_session).await.is_ok());
    assert!(native::authenticate(&pool, &client, &old_native.access)
        .await
        .is_ok());

    let retired = retire_source_sessions(&pool, &receipt, operator, &ctx, true)
        .await
        .unwrap();
    assert!(retired.applied);
    assert_eq!(
        (
            retired.web_sessions,
            retired.native_sessions,
            retired.native_grants
        ),
        (1, 1, 1)
    );
    // Old issuer: browser, native access, refresh and pending code all dead.
    assert!(authenticate_session(&pool, &old_session).await.is_err());
    assert!(native::authenticate(&pool, &client, &old_native.access)
        .await
        .is_err());
    assert!(native::rotate(&pool, &client, &old_native.refresh)
        .await
        .is_err());
    assert!(
        native::exchange(&pool, &client, &pending, REDIRECT, VERIFIER)
            .await
            .is_err()
    );
    // Target issuer: same canonical user, sessions untouched.
    assert_eq!(
        authenticate_session(&pool, &new_session)
            .await
            .ok()
            .unwrap()
            .user_id(),
        user
    );
    let actor = native::authenticate(&pool, &client, &new_native.access)
        .await
        .unwrap();
    assert_eq!(actor.user_id, user);
    // Idempotent, and an invalid receipt is refused. (The platform audit row is
    // written in the same transaction; RLS hides it from the runtime role.)
    let again = retire_source_sessions(&pool, &receipt, operator, &ctx, true)
        .await
        .unwrap();
    assert_eq!(
        (
            again.web_sessions,
            again.native_sessions,
            again.native_grants
        ),
        (0, 0, 0)
    );
    let mut forged = receipt;
    forged.source_issuer = forged.target_issuer.clone();
    assert!(matches!(
        retire_source_sessions(&pool, &forged, operator, &ctx, false).await,
        Err(MigrationError::Invalid(_))
    ));
    println!("PASS retired issuer: 1 browser, 1 native session, 1 grant revoked; user kept");
}
