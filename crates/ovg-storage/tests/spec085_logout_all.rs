//! SPEC 085 Part A §1 multi-device logout on real PostgreSQL: every browser
//! session of the caller is revoked, another user's session is untouched.
//! Requires a disposable migrated database (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime@...
use ovg_storage::identity::{authenticate_session, complete_oidc_login, ExternalIdentityClaims};
use ovg_storage::tenancy::TenantTx;
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

async fn sign_in(pool: &DbPool, issuer: &str, subject: &str) -> (Uuid, Uuid, String) {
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

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn logout_all_revokes_every_session_of_the_caller_only() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let issuer = format!("https://idm.spec085.test/{}", Uuid::new_v4().simple());
    let (user, laptop, laptop_token) = sign_in(&pool, &issuer, "multi-device").await;
    let (same_user, _, phone_token) = sign_in(&pool, &issuer, "multi-device").await;
    assert_eq!(user, same_user);
    let (_, _, other_token) = sign_in(&pool, &issuer, "someone-else").await;

    let mut tx = TenantTx::begin(&pool, user, laptop, "SPEC085")
        .await
        .unwrap();
    let (browser, _native) = tx.revoke_all_sessions().await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(browser, 2);

    assert!(authenticate_session(&pool, &laptop_token).await.is_err());
    assert!(authenticate_session(&pool, &phone_token).await.is_err());
    assert!(authenticate_session(&pool, &other_token).await.is_ok());
    // A revoked session can no longer open a tenant transaction.
    assert!(TenantTx::begin(&pool, user, laptop, "SPEC085")
        .await
        .is_err());
}
