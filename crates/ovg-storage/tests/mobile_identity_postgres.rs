//! Requires explicitly isolated fixture PostgreSQL database, restricted runtime role.
use ovg_core::timestamp::Duration;
use ovg_storage::{identity, mobile_identity as mobile, DbPool, DbPoolConfig};
use uuid::Uuid;
#[tokio::test]
#[ignore = "requires the isolated fixture database (spec073-wave4-identity runs it)"]
async fn grant_rotation_reuse_and_revocation() {
    let url =
        std::env::var("OVG_MOBILE_IDENTITY_TEST_DATABASE_URL").expect("isolated test DB required");
    let pool = DbPool::connect(&url, DbPoolConfig::default())
        .await
        .unwrap();
    let browser = "ovgs_11111111-1111-4111-8111-111111111111.fixture-secret";
    let h = identity::authenticate_session(&pool, browser)
        .await
        .ok()
        .expect("fixture web identity");
    // The fixture browser session was signed in through upstream issuer "fixture".
    let client = mobile::Client::reviewed(
        "https://gis.example.invalid",
        "mobile",
        "https://mobile.example.invalid/callback",
    )
    .unwrap()
    .trusting(["fixture"])
    .unwrap();
    let wrong = mobile::Client::reviewed(
        "https://other.example.invalid",
        "mobile",
        "https://mobile.example.invalid/callback",
    )
    .unwrap()
    .trusting(["fixture"])
    .unwrap();
    // Same API client after cutover: "fixture" is no longer a configured issuer.
    let retired = client
        .clone()
        .trusting(["https://idm.replacement.invalid"])
        .unwrap();
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let redirect = "https://mobile.example.invalid/callback";
    let device = Uuid::new_v4();
    assert!(mobile::issue_grant(
        &pool,
        &h,
        &client,
        "https://evil.invalid",
        challenge,
        device
    )
    .await
    .is_err());
    // A retired upstream issuer cannot mint a grant.
    assert!(matches!(
        mobile::issue_grant(&pool, &h, &retired, redirect, challenge, device).await,
        Err(mobile::Error::Revoked)
    ));
    let code = mobile::issue_grant(&pool, &h, &client, redirect, challenge, device)
        .await
        .unwrap();
    assert!(mobile::exchange(&pool, &wrong, &code, redirect, verifier)
        .await
        .is_err());
    // A code issued before cutover cannot be exchanged after it.
    assert!(mobile::exchange(&pool, &retired, &code, redirect, verifier)
        .await
        .is_err());
    // A wrong verifier burns the code (one guess for an intercepted code).
    assert!(mobile::exchange(&pool, &client, &code, redirect, "wrong")
        .await
        .is_err());
    assert!(mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .is_err());
    let code = mobile::issue_grant(&pool, &h, &client, redirect, challenge, device)
        .await
        .unwrap();
    let a = mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .unwrap();
    assert!(mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .is_err());
    let actor = mobile::authenticate(&pool, &client, &a.access)
        .await
        .unwrap();
    assert_eq!(actor.user_id, h.user_id());
    assert_eq!(actor.device_id, device);
    // Ten minutes of access, measured by the database clock that enforces it.
    let fresh = |left: Duration| left > Duration::minutes(9) && left <= Duration::minutes(10);
    assert!(fresh(actor.expires_in), "{:?}", actor.expires_in);
    // Issued tokens die with the issuer: neither access nor refresh survives cutover.
    assert!(mobile::authenticate(&pool, &retired, &a.access)
        .await
        .is_err());
    assert!(mobile::authenticate(&pool, &wrong, &a.access)
        .await
        .is_err());
    assert!(mobile::authenticate(&pool, &client, browser).await.is_err());
    assert!(mobile::authenticate(&pool, &client, &a.refresh)
        .await
        .is_err());
    assert!(identity::authenticate_session(&pool, &a.access)
        .await
        .is_err());
    assert!(matches!(
        mobile::rotate(&pool, &retired, &a.refresh).await,
        Err(mobile::Error::Revoked)
    ));
    // The failed retired-issuer rotation consumed nothing.
    let b = mobile::rotate(&pool, &client, &a.refresh).await.unwrap();
    assert!(mobile::authenticate(&pool, &client, &a.access)
        .await
        .is_err());
    let rotated = mobile::authenticate(&pool, &client, &b.access)
        .await
        .unwrap();
    // Rotation sets the new deadline on the database clock too.
    assert!(fresh(rotated.expires_in), "{:?}", rotated.expires_in);
    // Lease issuers read the same time left inside their own transaction.
    let mut tx = pool.inner().begin().await.unwrap();
    let left = mobile::authority_remaining_in_transaction(
        &mut tx,
        &client,
        &b.access,
        rotated.user_id,
        rotated.session_id,
    )
    .await
    .unwrap();
    assert!(matches!(left, Some(l) if fresh(l)), "{left:?}");
    let other = mobile::authority_remaining_in_transaction(
        &mut tx,
        &client,
        &b.access,
        rotated.user_id,
        Uuid::new_v4(),
    )
    .await
    .unwrap();
    assert!(other.is_none(), "{other:?}");
    tx.rollback().await.unwrap();
    assert!(matches!(
        mobile::rotate(&pool, &client, &a.refresh).await,
        Err(mobile::Error::Revoked)
    ));
    assert!(mobile::authenticate(&pool, &client, &b.access)
        .await
        .is_err());
    assert!(mobile::rotate(&pool, &client, &b.refresh).await.is_err());
    let code = mobile::issue_grant(&pool, &h, &client, redirect, challenge, device)
        .await
        .unwrap();
    let c = mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .unwrap();
    let (x, y) = tokio::join!(
        mobile::rotate(&pool, &client, &c.refresh),
        mobile::rotate(&pool, &client, &c.refresh)
    );
    assert!(x.is_ok() ^ y.is_ok());
    let winner = x.or(y).unwrap();
    assert!(mobile::authenticate(&pool, &client, &winner.access)
        .await
        .is_err());
    let code = mobile::issue_grant(&pool, &h, &client, redirect, challenge, device)
        .await
        .unwrap();
    let d = mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .unwrap();
    let actor = mobile::authenticate(&pool, &client, &d.access)
        .await
        .unwrap();
    mobile::revoke(&pool, &actor).await.unwrap();
    assert!(mobile::authenticate(&pool, &client, &d.access)
        .await
        .is_err());
    // Logout after the access token expired: the refresh token alone revokes.
    let code = mobile::issue_grant(&pool, &h, &client, redirect, challenge, device)
        .await
        .unwrap();
    let e = mobile::exchange(&pool, &client, &code, redirect, verifier)
        .await
        .unwrap();
    assert!(mobile::revoke_refresh(&pool, &wrong, &e.refresh)
        .await
        .is_ok());
    assert!(mobile::authenticate(&pool, &client, &e.access)
        .await
        .is_ok());
    mobile::revoke_refresh(&pool, &client, &e.refresh)
        .await
        .unwrap();
    assert!(mobile::authenticate(&pool, &client, &e.access)
        .await
        .is_err());
    assert!(mobile::rotate(&pool, &client, &e.refresh).await.is_err());
    // Repeat and unknown tokens answer the same; malformed input is rejected.
    mobile::revoke_refresh(&pool, &client, &e.refresh)
        .await
        .unwrap();
    assert!(matches!(
        mobile::revoke_refresh(&pool, &client, &e.access).await,
        Err(mobile::Error::Invalid)
    ));
    assert!(identity::authenticate_session(&pool, browser).await.is_ok());
}
